//! T-CONV-14 on the 1534 client (CONV-066 to CONV-068, ENG-165, ENG-166): the Character tab's data converts once from
//! the scanned client, the model lists for a Karus warrior (race 1, class 101) at least one wearable helmet, upper,
//! lower, gloves and boots and a two-handed sword (kind 22) with variants; a look with them saves, loads and checks
//! against the data; it dresses with the engine's shared dresser (ENG-165) without the GPU, its items' assets converted
//! on demand, every chosen item drawn from the package and the clip on the two-handed sword's stance. The sword is
//! chosen by rule (CONV-069 C2, 51e §4): of the swords with variants, in the model's order, at the highest variant with
//! a model whose rows name a glow, the first whose dressing draws that glow on its plug's effect mesh; the dressing
//! converts the glow's bundles with the other files and names each with its client file. Before that, the profile's
//! `weapon_visuals` rule runs over every item number through the engine's own item views and script host (MAP-162,
//! Q-1883), and fails on none. With its stance idle and an
//! attack clip it exports as ENG-166's `.glb`, the tab's way and with `cs-convert character` on the saved look: the
//! same bytes, twice, holding one armature, the five body parts skinned to it, the sword on its hand joint, the sword's
//! glow as emissive meshes with `cs_blend` and its tail's parts as `fx:` nodes on the plug, and the two clips as
//! animations. The files are written under
//! `CS_CONVERT_CHECK_DIR` (else the test's temporary target folder), never into the client. Skips, saying so, without
//! `CS_KO_CLIENT_DIR`.
//!
//! The dressed character's viewport draw needs a GPU: with an adapter (or with `CS_CONVERT_TEST_GPU=1`, which makes
//! a missing one an error) one frame is drawn off-screen with each clip; without one that half says SKIPPED. The
//! `.blend` half needs a Blender program named by `CS_BLENDER` (never installed or downloaded here): it saves the
//! `.blend` and opens it again to count its armature, meshes and actions; without it that half says SKIPPED. Only
//! counts, numbers, asset IDs and times are printed, never the client's text.

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use cs_convert::studio::{
    Cancel, SourceKind, Studio, Workspace,
    character::{
        DressBase, Dressed, Dresser, Equip, ItemFilter, Look, blend, dress_dir, dressing_of, export,
        load_or_convert,
    },
};
use cs_platform::window::PixelSize;
use cs_render::{GpuDevice, OffscreenTarget, wgpu};
use cs_viewer::{Subject, Viewport, ViewportState, dressing::Origin};

/// How many swords the rule tries before it fails.
const MAX_SWORDS_TRIED: usize = 8;

fn say(line: &str) {
    writeln!(std::io::stdout().lock(), "{line}").unwrap();
}

#[test]
fn t_conv_14_a_karus_warrior_can_be_dressed_from_the_1534_client() {
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        return say("SKIPPED T-CONV-14 character data on the 1534 client (CS_KO_CLIENT_DIR)");
    };
    let temp = tempfile::tempdir().unwrap();
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = cs_convert::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    let source = studio.source(&id).unwrap().clone();
    let scan = studio.scan_of(&id).unwrap().clone();
    let started = Instant::now();
    let mut data = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    say(&format!(
        "converted the character data in {:?} (code {})",
        started.elapsed(),
        data.code
    ));
    // Q-1859: the run takes the front-end profile, so it is no error and its names are the client's.
    assert_eq!(data.code, 0, "{} report lines", data.report.len());
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    for nation in &data.model.nations {
        assert!(
            !nation.name.is_empty() && !nation.name.starts_with('['),
            "nation {}",
            nation.id
        );
    }
    let started = Instant::now();
    let again = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    assert!(again.reused && again.key == data.key);
    say(&format!("read it back in {:?}", started.elapsed()));
    // MAP-162 (Q-1883): the converter's run of the profile's `weapon_visuals` rule over every item number, on the
    // dressing view the dresser then takes; the items it fails on are listed by number.
    let started = Instant::now();
    let base = DressBase::open(&data.package, &dress_dir(&data)).unwrap();
    let run = base.weapon_visuals_run(data.model.item_numbers());
    say(&format!(
        "weapon_visuals rule over {} items in {:?}: scripted {}, {} with visuals, failed on {} {:?}, not run on {}",
        run.items,
        started.elapsed(),
        run.scripted,
        run.visuals.len(),
        run.failed.len(),
        run.failed,
        run.not_run.len()
    ));
    assert!(run.scripted && run.items > 0);
    assert!(run.failed.is_empty() && run.not_run.is_empty());
    data.dressing = Some(Arc::new(base));
    let model = &data.model;
    say(&format!(
        "{} nations, {} races, {} classes, {} slots, {} items, {} variants",
        model.nations.len(),
        model.races.len(),
        model.classes.len(),
        model.slots.len(),
        model.items().len(),
        model.variant_count()
    ));

    let (race, class) = (1, 101);
    assert_eq!(model.race(race).unwrap().nation, 1);
    assert!(model.allowed(race, class));
    // Q-1859: the master classes are offered after the base classes.
    let classes = model.classes_of(race);
    let masters = classes.iter().filter(|class| class.line.is_some()).count();
    say(&format!(
        "race {race}: {} classes offered, {masters} of them master classes",
        classes.len()
    ));
    assert!(masters > 0);
    assert!(
        classes
            .iter()
            .skip(classes.len() - masters)
            .all(|class| class.line.is_some())
    );
    // Q-1859: the back slot (the client's cloak slot) and what it offers.
    let back = model.slots.iter().find(|slot| slot.is_back()).unwrap();
    let all = ItemFilter {
        all: true,
        ..ItemFilter::default()
    };
    say(&format!(
        "back slot {} ({}): {} items offered",
        back.id,
        back.key,
        model.items_for(back.id, &all).len()
    ));
    let body = model.body_of(race, class);
    say(&format!(
        "race {race} class {class}: looks row {:?}, body {body}",
        model.looks_of(race, class)
    ));
    let warrior = ItemFilter {
        body: Some((race, class)),
        ..ItemFilter::default()
    };
    let mut look = Look::new(client.clone(), race, class);
    for key in ["head", "upper", "lower", "hands", "feet"] {
        let slot = model.slot(key).unwrap();
        let items = model.items_for(slot.id, &warrior);
        let with_model: Vec<u32> = items
            .iter()
            .filter(|item| model.has_model(item.id, body))
            .map(|item| item.id)
            .collect();
        say(&format!(
            "{key}: {} may wear, {} with a model; first {:?}",
            items.len(),
            with_model.len(),
            with_model.first()
        ));
        let item = *with_model
            .first()
            .unwrap_or_else(|| panic!("no {key} for race {race} class {class}"));
        look.equip.push(Equip {
            slot: key.into(),
            item,
        });
    }
    let right = model.slot("right_hand").unwrap();
    let swords: Vec<_> = model
        .items_for(right.id, &warrior)
        .into_iter()
        .filter(|item| item.kind == 22)
        .collect();
    let with_variants: Vec<_> = swords
        .iter()
        .map(|sword| (sword.id, model.variants_of(sword, body)))
        .filter(|(_, variants)| variants.len() > 1)
        .collect();
    say(&format!(
        "right_hand kind 22: {} may wear, {} with variants",
        swords.len(),
        with_variants.len()
    ));
    // CONV-069 C2 (51e §4): each sword's highest variant with a model whose rows name a glow, in the model's order.
    let glowing: Vec<_> = with_variants
        .iter()
        .filter_map(|(sword, variants)| {
            let variant = variants
                .iter()
                .rev()
                .find(|variant| variant.has_model && variant.effect.is_some())?;
            Some((*sword, variants.len(), variant.clone()))
        })
        .collect();
    say(&format!(
        "right_hand kind 22: {} with a variant whose rows name a glow",
        glowing.len()
    ));
    let mut dresser = Dresser::of(&data);
    let mut chosen = None;
    for (sword, count, variant) in glowing.iter().take(MAX_SWORDS_TRIED) {
        let mut candidate = look.clone();
        candidate.equip.push(Equip {
            slot: "right_hand".into(),
            item: variant.number,
        });
        model.check(&candidate).unwrap();
        // ENG-165 without the GPU: the look dresses, its items' assets converted on demand.
        let dressing = dressing_of(model, &candidate).unwrap();
        let started = Instant::now();
        let dressed = dresser
            .dress(&registry, &dressing, true, Default::default())
            .unwrap();
        let took = started.elapsed();
        let effect = dressed
            .effects
            .iter()
            .find(|effect| effect.item.1 == variant.number)
            .cloned();
        say(&format!(
            "sword {sword}: {count} variants, variant {} (+{}) names glow {:?}: drawn {:?}, glow {:?}, drawn whole: {}",
            variant.number,
            variant.upgrade,
            variant.effect,
            effect.as_ref().and_then(|effect| effect.drawn),
            effect.as_ref().and_then(|effect| effect.glow.clone()),
            effect.as_ref().is_some_and(|effect| effect.nothing.is_none())
        ));
        if let Some(effect) = effect.filter(|effect| effect.glow.is_some() && effect.nothing.is_none()) {
            chosen = Some((candidate, dressing, dressed, took, effect));
            break;
        }
    }
    let (chosen_look, dressing, dressed, took, effect) =
        chosen.expect("a two-handed sword whose rows name a glow its dressing draws");
    look = chosen_look;
    let saved = temp.path().join("looks/warrior.toml");
    look.save(&saved).unwrap();
    assert_eq!(Look::load(&saved).unwrap(), look);
    say(&format!(
        "dressed looks row {} in {took:?}: {} client files converted on demand, {} report lines",
        dressing.looks,
        dressed.converted.len(),
        dressed.report.len()
    ));
    // The glow, its bundles and their client files, as "What was used" lists them.
    say(&format!(
        "weapon effect {} ({} row), drawn {:?}, glow {:?}",
        effect.effect, effect.named_by, effect.drawn, effect.glow
    ));
    for bundle in &effect.bundles {
        say(&format!(
            "  {} row {}: {:?} from {:?}{}",
            bundle.role,
            bundle.row,
            bundle.asset,
            bundle.file,
            bundle
                .missing
                .as_ref()
                .map_or_else(String::new, |why| format!(" ({why})"))
        ));
    }
    let main = &effect.bundles[0];
    assert!(main.asset.is_some() && main.file.is_some(), "{main:?}");
    let result = &dressed.result;
    say(&format!(
        "{} parts, {} plugs, {} effects, {} visuals, {} empty, {} clip slots, stance {:?}",
        result.parts.len(),
        result.plugs.len(),
        result.effects.len(),
        result.visuals.len(),
        result.empty.len(),
        dressed.clip_slots.len(),
        dressed.stance
    ));
    for equip in &look.equip {
        let slot = model.slot(&equip.slot).unwrap().id;
        let from_item = |origin: &Origin| {
            *origin
                == Origin::Item {
                    slot,
                    item: equip.item,
                }
        };
        let parts: Vec<_> = result
            .parts
            .iter()
            .filter(|part| from_item(&part.origin))
            .collect();
        let plugs: Vec<_> = result
            .plugs
            .iter()
            .filter(|plug| from_item(&plug.origin))
            .collect();
        say(&format!(
            "{} {}: parts {:?}, plugs {:?}",
            equip.slot,
            equip.item,
            parts.iter().map(|part| part.asset.as_str()).collect::<Vec<_>>(),
            plugs.iter().map(|plug| plug.asset.as_str()).collect::<Vec<_>>()
        ));
        assert!(
            !parts.is_empty() || !plugs.is_empty(),
            "{} shows nothing",
            equip.slot
        );
        assert!(parts.iter().all(|part| part.in_package) && plugs.iter().all(|plug| plug.in_package));
    }
    assert!(!dressed.converted.is_empty());
    assert_eq!(dressed.dressing.clip, dressed.stance);
    assert!(
        dressed
            .stance
            .as_deref()
            .is_some_and(|stance| stance.starts_with("stance_idle_")),
        "{:?}",
        dressed.stance
    );
    let again = dresser
        .dress(&registry, &dressing, true, Default::default())
        .unwrap();
    assert!(again.converted.is_empty() && again.config.is_none());
    // ENG-166: the stance idle and an attack clip of the same weapon.
    let stance = dressed.stance.clone().unwrap();
    let weapon = stance
        .trim_start_matches("stance_idle_")
        .trim_end_matches(|c: char| c.is_ascii_digit());
    let names: Vec<String> = dressed.clip_slots.iter().map(|slot| slot.name.clone()).collect();
    let attack = names
        .iter()
        .find(|name| name.starts_with("attack") && name.contains(&format!("_{weapon}")))
        .or_else(|| names.iter().find(|name| name.starts_with("attack")))
        .unwrap()
        .clone();
    say(&format!("clips exported: {stance}, {attack}"));
    let clips = vec![stance.clone(), attack.clone()];
    look.clips.clone_from(&clips);
    look.save(&saved).unwrap();
    let check = check_dir();
    std::fs::create_dir_all(&check).unwrap();
    let tab_glb = check.join("t-conv-14-tab.glb");
    let started = Instant::now();
    let bytes = export::write_glb(
        dressed.export.clone(),
        export::request(&dressed.dressing, clips.clone()),
        &tab_glb,
        &AtomicBool::new(false),
    )
    .unwrap();
    say(&format!(
        "the tab's export: {bytes} bytes in {:?}",
        started.elapsed()
    ));
    let tab_bytes = std::fs::read(&tab_glb).unwrap();
    check_glb(&tab_bytes, &dressed, &look, model, &clips);
    let result = dressed.result.clone();
    draw(dressed, &attack);

    // CONV-068: `cs-convert character` with the saved look writes the same bytes, twice.
    for run in ["first", "second"] {
        let glb = check.join(format!("t-conv-14-command-{run}.glb"));
        let started = Instant::now();
        let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
            .arg("character")
            .arg(&saved)
            .arg("--out")
            .arg(&glb)
            .output()
            .unwrap();
        say(&format!(
            "cs-convert character ({run}): exit {:?} in {:?}",
            output.status.code(),
            started.elapsed()
        ));
        assert_eq!(
            output.status.code(),
            Some(0),
            "{} stderr bytes",
            output.stderr.len()
        );
        assert!(
            std::fs::read(&glb).unwrap() == tab_bytes,
            "the {run} run's bytes differ from the tab's"
        );
    }
    say(&format!(
        "{} parts and {} plugs dressed; the .glb is {}",
        result.parts.len(),
        result.plugs.len(),
        tab_glb.display()
    ));
    blend_half(&tab_glb);
}

/// Where the stock files are written: `CS_CONVERT_CHECK_DIR`, else the test's temporary target folder.
fn check_dir() -> PathBuf {
    std::env::var_os("CS_CONVERT_CHECK_DIR").map_or_else(
        || Path::new(env!("CARGO_TARGET_TMPDIR")).join("character-studio-check"),
        PathBuf::from,
    )
}

/// The `.glb`'s structure (T-CONV-14): one skin (the armature), each of the five body items' parts a skinned mesh
/// node of it, the sword's plug a node under one of its joints, and the clips as animations, in order. Prints counts.
fn check_glb(
    bytes: &[u8],
    dressed: &Dressed,
    look: &Look,
    model: &cs_convert::studio::character::CharacterModel,
    clips: &[String],
) {
    assert_eq!(&bytes[..4], b"glTF");
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + length]).unwrap();
    let list = |key: &str| json[key].as_array().cloned().unwrap_or_default();
    let (nodes, skins, animations) = (list("nodes"), list("skins"), list("animations"));
    say(&format!(
        "glb: {} bytes, {} nodes, {} meshes, {} skins, {} materials, {} animations",
        bytes.len(),
        nodes.len(),
        list("meshes").len(),
        skins.len(),
        list("materials").len(),
        animations.len()
    ));
    assert_eq!(skins.len(), 1, "one armature");
    let joints: Vec<u64> = skins[0]["joints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|joint| joint.as_u64().unwrap())
        .collect();
    let named = |prefix: &str, asset: &str| {
        nodes
            .iter()
            .position(|node| {
                node["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with(prefix) && name.ends_with(&format!(":{asset}")))
            })
            .unwrap_or_else(|| panic!("no {prefix} node for {asset}"))
    };
    let mut parts = 0;
    for equip in look.equip.iter().filter(|equip| equip.slot != "right_hand") {
        let slot = model.slot(&equip.slot).unwrap().id;
        for part in dressed.result.parts.iter().filter(|part| {
            part.origin
                == cs_viewer::dressing::Origin::Item {
                    slot,
                    item: equip.item,
                }
        }) {
            let node = &nodes[named("part:", part.asset.as_str())];
            assert_eq!(
                node["skin"].as_u64(),
                Some(0),
                "{} skinned to the armature",
                part.asset
            );
            assert!(node["mesh"].is_u64());
            parts += 1;
        }
    }
    assert!(parts >= 5, "{parts} body parts");
    let sword = model.slot("right_hand").unwrap().id;
    let plug = dressed
        .result
        .plugs
        .iter()
        .find(|plug| matches!(plug.origin, cs_viewer::dressing::Origin::Item { slot, .. } if slot == sword))
        .unwrap();
    let at = named("plug:", plug.asset.as_str()) as u64;
    let parent = nodes
        .iter()
        .position(|node| {
            node["children"]
                .as_array()
                .is_some_and(|children| children.iter().any(|child| child.as_u64() == Some(at)))
        })
        .unwrap() as u64;
    assert!(
        joints.contains(&parent),
        "the sword hangs on a joint of the armature"
    );
    let names: Vec<&str> = animations
        .iter()
        .map(|animation| animation["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, clips);
    // CONV-069 C2 (ENG-166): the sword's glow layers under its plug, drawing emissive meshes with `cs_blend`, and the
    // glow tail's parts as `fx:` nodes on the plug.
    let (meshes, materials) = (list("meshes"), list("materials"));
    let children: Vec<&serde_json::Value> = nodes[at as usize]["children"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|child| nodes.get(child.as_u64()? as usize))
        .collect();
    let child_names = |prefix: &str| {
        children
            .iter()
            .filter(|node| node["name"].as_str().is_some_and(|name| name.starts_with(prefix)))
            .count()
    };
    let glow_meshes = nodes
        .iter()
        .filter(|node| {
            node["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("glow:"))
        })
        .filter_map(|node| node["mesh"].as_u64())
        .filter(|mesh| {
            meshes[*mesh as usize]["primitives"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|primitive| materials.get(primitive["material"].as_u64()? as usize))
                .any(|material| {
                    material["extras"]["cs_blend"].is_string() && material["emissiveFactor"].is_array()
                })
        })
        .count();
    let glow_layers = child_names("glow:");
    let fx_nodes = child_names("fx:");
    say(&format!(
        "{parts} body parts skinned, the sword on joint node {parent}, {glow_layers} glow layers and {fx_nodes} fx: \
         nodes on it, {glow_meshes} glow meshes with cs_blend, {} animations",
        names.len()
    ));
    assert!(glow_layers > 0, "the sword's glow layers are on its plug");
    assert!(glow_meshes > 0, "the glow draws emissive meshes with cs_blend");
    assert!(fx_nodes > 0, "the glow tail's parts are fx: nodes on the plug");
}

/// The `.blend` half (CONV-068): with `CS_BLENDER`, the `.blend` is saved beside the `.glb`, then opened again with
/// the same Blender to count its armatures, its part, plug and cloak meshes (by ENG-166's node names, so the
/// importer's own bone-shape helper is not counted) and its actions; without it, SKIPPED.
fn blend_half(glb: &Path) {
    let Some(blender) = std::env::var_os("CS_BLENDER").map(PathBuf::from) else {
        return say("SKIPPED T-CONV-14 .blend half (CS_BLENDER)");
    };
    let started = Instant::now();
    let blend = blend::run_blender(&blender, glb, blend::TIMEOUT, &AtomicBool::new(false))
        .unwrap_or_else(|failure| panic!("{failure}"));
    say(&format!("saved {} in {:?}", blend.display(), started.elapsed()));
    let count = "import bpy\n\
                 armatures = [o for o in bpy.data.objects if o.type == 'ARMATURE']\n\
                 meshes = [o for o in bpy.data.objects if o.type == 'MESH' and o.name.split(':')[0] in ('part', 'plug', 'cloak')]\n\
                 print('cs-check', len(armatures), len(meshes), len(bpy.data.actions))\n\
                 if len(armatures) != 1 or not meshes or len(bpy.data.actions) < 2:\n    raise SystemExit(1)\n";
    let output = Command::new(&blender)
        .args(["-b", "--factory-startup", "--offline-mode"])
        .arg(&blend)
        .args(["--python-exit-code", "1", "--python-expr", count])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text
        .lines()
        .find(|line| line.starts_with("cs-check"))
        .unwrap_or("cs-check: no count");
    say(&format!("the .blend: {line} (armatures, meshes, actions)"));
    assert!(output.status.success(), "{line}");
}

/// The dressed character drawn off-screen in a viewport, as the tab's preview side draws it, when the machine has a
/// GPU adapter: it loads, has the clip slots and the result the dresser gave, and draws something with its stance
/// and with the attack clip.
fn draw(dressed: Dressed, attack: &str) {
    let gpu = match GpuDevice::headless() {
        Ok(gpu) => gpu,
        Err(error) if std::env::var_os("CS_CONVERT_TEST_GPU").is_none() => {
            return say(&format!(
                "SKIPPED T-CONV-14 dressed character draw (no GPU adapter: {error})"
            ));
        }
        Err(error) => panic!("CS_CONVERT_TEST_GPU is set but there is no GPU adapter: {error}"),
    };
    let mut config = *dressed.config.expect("the first dressing opens its package");
    config.target_format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut viewport = Viewport::new(&gpu, config).unwrap();
    let size = PixelSize::new(320, 240);
    viewport.set_resolution(size);
    viewport.set_subject(Subject::Dressed(dressed.dressing.clone()));
    assert_eq!(
        viewport.wait_ready(Duration::from_secs(120)),
        &ViewportState::Ready
    );
    assert_eq!(viewport.dressing(), Some(&dressed.result));
    let slots: Vec<_> = viewport
        .clip_slots()
        .iter()
        .map(|slot| slot.name.clone())
        .collect();
    assert_eq!(
        slots,
        dressed
            .clip_slots
            .iter()
            .map(|slot| slot.name.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(viewport.clip_status().unwrap().slot, dressed.dressing.clip);
    viewport.update(Duration::from_millis(33)).unwrap();
    let frame = viewport.prepare_frame().unwrap();
    let mut target = OffscreenTarget::with_device(&gpu, size, viewport.options()).unwrap();
    target
        .render(wgpu::Color::TRANSPARENT, |pass| frame.draw(pass))
        .unwrap();
    let image = target.read_back().unwrap();
    assert!(image.rgba.chunks(4).any(|pixel| pixel[3] != 0));
    // The attack, played.
    viewport.select_clip(Some(attack)).unwrap();
    viewport.set_playing(true).unwrap();
    viewport.update(Duration::from_millis(100)).unwrap();
    assert_eq!(viewport.clip_status().unwrap().slot.as_deref(), Some(attack));
    let frame = viewport.prepare_frame().unwrap();
    target
        .render(wgpu::Color::TRANSPARENT, |pass| frame.draw(pass))
        .unwrap();
    assert!(
        target
            .read_back()
            .unwrap()
            .rgba
            .chunks(4)
            .any(|pixel| pixel[3] != 0)
    );
    say("drew the dressed character off-screen, standing and attacking");
}

/// Q-1859 on the 1534 client with its server export (MAP-320): the character data taken with the server source lists
/// the server's own items too, each marked as having no client row. Skips, saying so, without `CS_KO_CLIENT_DIR` and
/// `CS_KO_SERVER_DIR`.
#[test]
fn t_conv_14_the_server_sources_items_are_listed() {
    let (Some(client), Some(server)) = (
        std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from),
        std::env::var_os("CS_KO_SERVER_DIR").map(PathBuf::from),
    ) else {
        return say("SKIPPED T-CONV-14 server items (CS_KO_CLIENT_DIR and CS_KO_SERVER_DIR)");
    };
    let temp = tempfile::tempdir().unwrap();
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = cs_convert::stock_registry().unwrap();
    let client_id = studio.add_source(SourceKind::Client, &client).unwrap();
    let server_id = studio.add_source(SourceKind::Server, &server).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    let source = studio.source(&client_id).unwrap().clone();
    let scan = studio.scan_of(&client_id).unwrap().clone();
    let server_scan = studio.scan_of(&server_id).unwrap().clone();
    let alone = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    let started = Instant::now();
    let with = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        Some(&server_scan),
        Default::default(),
    )
    .unwrap();
    assert_ne!(with.key, alone.key);
    let server_only: Vec<u32> = with
        .model
        .items()
        .iter()
        .filter(|item| item.server_only)
        .map(|item| item.id)
        .collect();
    let listed = with
        .model
        .items()
        .iter()
        .filter(|item| item.server_only && !item.slots.is_empty())
        .count();
    say(&format!(
        "with the server: converted in {:?} (code {}, {} report lines); {} items against {} alone, {} without a \
         client row ({listed} in an equipment slot): {server_only:?}",
        started.elapsed(),
        with.code,
        with.report.len(),
        with.model.items().len(),
        alone.model.items().len(),
        server_only.len()
    ));
    assert_eq!(with.model.items().len() - alone.model.items().len(), 17);
    assert_eq!(server_only.len(), 17);
    assert!(alone.model.items().iter().all(|item| !item.server_only));
}
