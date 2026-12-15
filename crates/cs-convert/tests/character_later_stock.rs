//! T-CONV-15 (CONV-070, Q-1864, Q-1866, Q-1867): the Character tab on a later client.
//!
//! - The clip tables of every later client under `CS_KO_CLIENTS_DIR` (`<version>/client`) are counted by how they read:
//!   51b §3.2's layout, framed (51b §5.6), a text file (not a clip table, Q-1873), or neither; the loose ones by the
//!   counts 51b §5.6 states (Q-1873).
//! - On the Steam client (`CS_KO_CLIENT_STEAM_DIR`, else `<CS_KO_CLIENTS_DIR>/usko-steam/client`): the character data
//!   converts in the client's own layouts; a rogue (the first race with a looks row whose class may wear the set) in
//!   the full rogue reverse set at +30 (258001030 to 258005030), the picker listing reverse +1 to +30, and the
//!   skeletal-plug bow at reverse +30 (1110532600) in the left hand dresses without the GPU: the five body parts with their
//!   reversed-item glows at the band 51b §8.1 gives grade 30 (steady, 2x); the bow as a skeletal plug (51b §5.6,
//!   CHR-035) carrying its inner character, with §5.6's clip map, glowing at the same band; the weapon's stance idle and
//!   an attack are among the clip slots; `cs-convert character` writes the `.glb` the tab writes, with the plug's
//!   character as a second armature (`armature:<slot>`), its node's `cs_character` and `cs_clip_map`, each animation's
//!   `cs_skeletal_clips`, the armour materials glowing steady and brightened (`cs_emissive`), and the bow's weapon
//!   effect (51e §4, CONV-069 C2), named by its extension row: a glow whose bundles are of the later versions (51e
//!   §1.11), converted on demand with its main and tail bundles, drawn on the plug's effect mesh, in the `.glb` as glow
//!   meshes with `cs_blend` and the tail's parts as `fx:` nodes; each bundle's unsettled fields are printed.
//!   Inner textures that do not open are printed by path.
//!
//! The files are written under `CS_CONVERT_CHECK_DIR` (else the test's temporary target folder), never into the client.
//! Each test skips, saying so, without its client. The viewport draw needs a GPU (or `CS_CONVERT_TEST_GPU=1`, which
//! makes a missing one an error), and the `.blend` half a Blender program named by `CS_BLENDER`; without them those
//! halves say SKIPPED. Only counts, numbers, asset IDs and times are printed, never the client's text.

use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use cs_convert::{
    index::ClientIndex,
    ko_formats::{later_clips, n3anim::AnimationTable},
    studio::{
        Cancel, SourceKind, Studio, Workspace,
        character::{
            CharacterData, CharacterModel, Dressed, Dresser, Equip, GlowBand, Look, blend, dressing_of,
            export, load_or_convert,
        },
    },
};
use cs_viewer::dressing::Origin;

fn say(line: &str) {
    writeln!(std::io::stdout().lock(), "{line}").unwrap();
}

/// The later clients' folders: `<CS_KO_CLIENTS_DIR>/<version>/client`, for the versions whose clip tables 51b §5.6
/// counts.
fn later_clients() -> Option<Vec<(&'static str, PathBuf)>> {
    let root = PathBuf::from(std::env::var_os("CS_KO_CLIENTS_DIR")?);
    Some(
        ["1534", "1861", "2145", "2613", "usko-steam"]
            .into_iter()
            .map(|version| (version, root.join(version).join("client")))
            .filter(|(_, client)| client.is_dir())
            .collect(),
    )
}

/// How a clip table reads.
#[derive(Debug, Default)]
struct ClipCounts {
    plain: usize,
    framed: usize,
    /// Text files named `.n3anim`, not clip tables (Q-1873: skipped and counted).
    text: usize,
    failed: BTreeMap<String, usize>,
}

impl ClipCounts {
    fn total(&self) -> usize {
        self.plain + self.framed + self.text + self.failed.values().sum::<usize>()
    }
}

/// 51b §5.6: every `.n3anim` of a client, loose and packed apart, by how it reads.
fn clip_counts(client: &Path) -> BTreeMap<&'static str, ClipCounts> {
    let index = ClientIndex::build(client).unwrap();
    let mut counts: BTreeMap<&'static str, ClipCounts> = BTreeMap::new();
    for file in index.files().filter(|file| file.key().ends_with(".n3anim")) {
        let place = if file.is_packed() { "packed" } else { "loose" };
        let entry = counts.entry(place).or_default();
        let mut bytes = Vec::new();
        index
            .open(file.key())
            .and_then(|mut opened| opened.read_to_end(&mut bytes))
            .unwrap();
        if bytes.first() == Some(&b'[') {
            entry.text += 1;
            continue;
        }
        match AnimationTable::from_slice(&bytes) {
            // A table of no clips reads either way; it counts as plain.
            Ok(table) if !table.clips.is_empty() && later_clips::read_framed(&bytes, bytes.len()).is_ok() => {
                entry.framed += 1;
            }
            Ok(_) => entry.plain += 1,
            // The reasons are the readers' own, which quote nothing of the file.
            Err(error) => *entry.failed.entry(error.to_string()).or_default() += 1,
        }
    }
    counts
}

#[test]
fn t_conv_15_the_later_clip_tables_read() {
    let Some(clients) = later_clients() else {
        return say("SKIPPED T-CONV-15 clip tables (CS_KO_CLIENTS_DIR)");
    };
    for (version, client) in clients {
        let counts = clip_counts(&client);
        for (place, counts) in &counts {
            let failed: usize = counts.failed.values().sum();
            say(&format!(
                "{version} {place}: {} files, {} framed, {} plain, {} text, {failed} failed {:?}",
                counts.total(),
                counts.framed,
                counts.plain,
                counts.text,
                counts.failed
            ));
        }
        // 51b §5.6 (Q-1873): 1534 has no framed table; from 1861 on nearly every loose one is framed, by the counts
        // the spec states (framed, files), and Steam's 12 others are text files, not clip tables, skipped and counted.
        let framed: usize = counts.values().map(|counts| counts.framed).sum();
        let loose = counts.get("loose");
        let stated = match version {
            "1861" => Some((274, 276)),
            "2145" => Some((437, 441)),
            "2613" => Some((474, 477)),
            "usko-steam" => Some((475, 489)),
            _ => None,
        };
        if version == "1534" {
            assert_eq!(framed, 0);
        } else if let (Some(stated), Some(loose)) = (stated, loose) {
            assert_eq!((loose.framed, loose.total()), stated, "{version}");
            if version == "usko-steam" {
                assert_eq!(loose.text, 12);
            }
        }
    }
}

/// The Steam client's folder: `CS_KO_CLIENT_STEAM_DIR` (T-CONV-15), else `<CS_KO_CLIENTS_DIR>/usko-steam/client`.
fn steam_client() -> Option<PathBuf> {
    std::env::var_os("CS_KO_CLIENT_STEAM_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("CS_KO_CLIENTS_DIR")
                .map(|root| PathBuf::from(root).join("usko-steam").join("client"))
        })
        .filter(|client| client.is_dir())
}

/// The character data of `client`, scanned as the studio scans it and converted as the Character tab converts it.
fn character_data(client: &Path, workspace: &Path) -> CharacterData {
    let mut studio = Studio::open(Workspace::open(workspace).unwrap());
    let registry = cs_convert::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, client).unwrap();
    let started = std::time::Instant::now();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    say(&format!("scanned in {:?}", started.elapsed()));
    let source = studio.source(&id).unwrap().clone();
    let scan = studio.scan_of(&id).unwrap().clone();
    let started = std::time::Instant::now();
    let data = load_or_convert(
        &registry,
        studio.workspace(),
        &source,
        &scan,
        None,
        Default::default(),
    )
    .unwrap();
    say(&format!(
        "converted the character data in {:?} (code {}, {} report lines, {} warnings)",
        started.elapsed(),
        data.code,
        data.report.len(),
        data.warnings.len()
    ));
    data
}

/// CONV-070 (Q-1866): the full rogue reverse set at +30, upper, lower, gloves, boots and helmet (base rows
/// 258001000 to 258005000, wear positions 5 to 9).
const REVERSE_SET_30: [u32; 5] = [258_001_030, 258_002_030, 258_003_030, 258_004_030, 258_005_030];
/// CONV-070: the skeletal-plug bow at reverse +30 (51b §5.6).
const SKELETAL_BOW_30: u32 = 1_110_532_600;

/// The slot key an item number is worn in: its base item's first equipment slot.
fn slot_of(model: &CharacterModel, number: u32) -> String {
    let base = model
        .base_of(number)
        .unwrap_or_else(|| panic!("item {number}: no base row"));
    let slot = base
        .slots
        .first()
        .unwrap_or_else(|| panic!("item {number}: no slot"));
    model
        .slots
        .iter()
        .find(|known| known.id == *slot)
        .unwrap()
        .key
        .clone()
}

#[test]
fn t_conv_15_a_rogue_in_a_reverse_set_dresses_from_the_steam_client() {
    let Some(client) = steam_client() else {
        return say("SKIPPED T-CONV-15 Steam dressing (CS_KO_CLIENT_STEAM_DIR or CS_KO_CLIENTS_DIR)");
    };
    let temp = tempfile::tempdir().unwrap();
    let data = character_data(&client, &temp.path().join("workspace"));
    assert_ne!(data.code, 2);
    let model = &data.model;
    let (skeletal, with_file) = model.skeletal_counts();
    say(&format!(
        "{} nations, {} races, {} classes, {} slots, {} items, {} variants, {skeletal} skeletal-plug items ({with_file} \
         with a plug file)",
        model.nations.len(),
        model.races.len(),
        model.classes.len(),
        model.slots.len(),
        model.items().len(),
        model.variant_count()
    ));

    // MAP-673 (Q-1872, Q-1874): the rule runs whatever the table's language tail, so on this client's tables too: the
    // untranslated (cp949) base and extension names it empties, by count and the first ids.
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.package.parent().unwrap().join("report.json")).unwrap())
            .unwrap();
    let mut reasons = Vec::new();
    let mut stack = vec![&report];
    while let Some(value) = stack.pop() {
        match value {
            serde_json::Value::String(text) if text.starts_with("MAP-673: ") => reasons.push(text.as_str()),
            serde_json::Value::Array(items) => stack.extend(items),
            serde_json::Value::Object(fields) => stack.extend(fields.values()),
            _ => {}
        }
    }
    let ids = |kind: &str| -> Vec<u32> {
        let mut ids: Vec<u32> = reasons
            .iter()
            .filter_map(|reason| reason.strip_prefix(&format!("MAP-673: {kind} ")))
            .filter_map(|rest| rest.split(':').next()?.parse().ok())
            .collect();
        ids.sort_unstable();
        ids
    };
    let (items, extensions) = (ids("item"), ids("extension"));
    say(&format!(
        "MAP-673: {} base names and {} extension names emptied (first ids {:?}, {:?})",
        items.len(),
        extensions.len(),
        &items[..items.len().min(5)],
        &extensions[..extensions.len().min(5)]
    ));

    // The set's pieces are worn by class requirement 8 (the rogue master classes) whatever the race: a rogue of
    // either nation whose race has a looks row.
    let first = model.base_of(REVERSE_SET_30[0]).unwrap();
    let (race, class) = model
        .races
        .iter()
        .flat_map(|race| {
            model
                .classes_of(race.id)
                .into_iter()
                .map(move |class| (race.id, class.id))
        })
        .find(|&(race, class)| model.may_wear(first, race, class) && model.looks_of(race, class).is_some())
        .expect("a race and class that may wear the reverse set");
    let body = model.body_of(race, class);
    say(&format!(
        "the rogue: race {race} class {class}, looks row {:?}, body {body}",
        model.looks_of(race, class)
    ));
    let mut look = Look::new(client.clone(), race, class);
    for number in REVERSE_SET_30 {
        let base = model.base_of(number).unwrap();
        assert!(model.may_wear(base, race, class), "{number}");
        assert!(
            model.has_model(number, body),
            "{number}: no model for body {body}"
        );
        // 51g §1.5.1: the upgrade picker lists the reverse grades +1 to +30, the item itself at +30. It lists every
        // row of the base row's table, as for any item with variants (CONV-066), so a table of several reverse lines
        // lists each grade once per line.
        let choices = model.variants_of(base, body);
        let grades: std::collections::BTreeSet<u8> =
            choices.iter().filter_map(|choice| choice.reverse).collect();
        assert_eq!(grades, (1..=30).collect(), "{number}");
        let own = choices.iter().find(|choice| choice.number == number).unwrap();
        assert_eq!(own.reverse, Some(30), "{number}");
        say(&format!(
            "{number}: {} reverse choices in its table, grades 1 to 30",
            choices.iter().filter(|choice| choice.reverse.is_some()).count()
        ));
        look.equip.push(Equip {
            slot: slot_of(model, number),
            item: number,
        });
    }
    say(&format!(
        "reverse set +30: {:?} in slots {:?}, each with reverse grades +1 to +30",
        REVERSE_SET_30,
        look.equip
            .iter()
            .map(|equip| equip.slot.as_str())
            .collect::<Vec<_>>()
    ));

    // The skeletal-plug bow at reverse +30, with its file, in the left hand (the profile's weapon kind of its
    // stance, with the right hand empty).
    let bow = model
        .skeletal_plug(SKELETAL_BOW_30)
        .expect("the bow is a skeletal plug");
    say(&format!(
        "bow {SKELETAL_BOW_30}: model {}, plug file {:?}",
        bow.model, bow.plug
    ));
    assert!(bow.plug.is_some(), "the bow's plug file");
    let base = model.base_of(SKELETAL_BOW_30).unwrap();
    assert!(model.may_wear(base, race, class));
    let own = model
        .variants_of(base, body)
        .into_iter()
        .find(|choice| choice.number == SKELETAL_BOW_30)
        .expect("the bow's +30 among its choices");
    assert_eq!(own.reverse, Some(30));
    let left = model.slot("left_hand").expect("the left hand slot");
    assert!(
        base.slots.contains(&left.id),
        "the bow is not worn in the left hand"
    );
    look.equip.push(Equip {
        slot: left.key.clone(),
        item: SKELETAL_BOW_30,
    });
    model.check(&look).unwrap();
    let registry = cs_convert::stock_registry().unwrap();
    let mut dresser = Dresser::of(&data);
    let started = Instant::now();
    let dressed = dresser
        .dress(
            &registry,
            &dressing_of(model, &look).unwrap(),
            true,
            Default::default(),
        )
        .unwrap();
    let elapsed = started.elapsed();
    let check = check_dir();
    std::fs::create_dir_all(&check).unwrap();
    let result = &dressed.result;
    say(&format!(
        "dressed with the bow in {elapsed:?}: {} parts, {} plugs, {} effects, {} visuals, {} empty, {} glows, {} skeletal \
         slots left empty, {} clip slots, stance {:?}",
        result.parts.len(),
        result.plugs.len(),
        result.effects.len(),
        result.visuals.len(),
        result.empty.len(),
        dressed.glows.len(),
        dressed.skeletal.len(),
        dressed.clip_slots.len(),
        dressed.stance
    ));
    // The five body parts, each with 51b §8.1's glow for grade 30: steady, 2x.
    for number in REVERSE_SET_30 {
        let from_item = |origin: &Origin| matches!(origin, Origin::Item { item, .. } if *item == number);
        let parts: Vec<&str> = result
            .parts
            .iter()
            .filter(|part| from_item(&part.origin) && part.in_package)
            .map(|part| part.asset.as_str())
            .collect();
        let glows: Vec<_> = dressed
            .glows
            .iter()
            .filter(|glow| glow.item.is_some_and(|(_, item)| item == number))
            .map(|glow| (glow.slot.as_str(), glow.band.label()))
            .collect();
        say(&format!("{number}: parts {parts:?}, glows {glows:?}"));
        assert!(!parts.is_empty(), "{number} shows no part");
        assert!(!glows.is_empty(), "{number} has no glow");
        assert!(
            dressed
                .glows
                .iter()
                .filter(|glow| glow.item.is_some_and(|(_, item)| item == number))
                .all(|glow| glow.band == GlowBand::Steady2x),
            "{number}"
        );
    }
    // CHR-035: the bow's plug carries its inner character, with 51b §5.6's clip map, in the package.
    let from_bow = |origin: &Origin| matches!(origin, Origin::Item { item, .. } if *item == SKELETAL_BOW_30);
    assert!(dressed.skeletal.is_empty());
    let plug = result
        .plugs
        .iter()
        .find(|plug| from_bow(&plug.origin))
        .expect("the bow's plug");
    let carried = plug.skeletal.as_ref().expect("the bow's plug is skeletal");
    say(&format!(
        "bow plug {} in slot {}, joint {:?}, in package {}: character {}, {} clip map rows",
        plug.asset,
        plug.slot,
        plug.joint,
        plug.in_package,
        carried.character,
        carried.clip_map.len()
    ));
    assert!(plug.in_package);
    assert_eq!(carried.clip_map, cs_convert::skeletal_plug::clip_map());
    let resolver = &dressed.export.resolver;
    let descriptor = cs_formats::character::plug::parse(&resolver.read(&plug.asset).unwrap()).unwrap();
    assert!(descriptor.is_skeletal());
    assert_eq!(resolver.get(&plug.asset).unwrap().entry().format, 4);
    let inner =
        cs_formats::character::descriptor::parse(&resolver.read(&carried.character).unwrap()).unwrap();
    let parts: Vec<&String> = inner.parts.values().collect();
    let missing: Vec<&&String> = parts
        .iter()
        .filter(|part| resolver.get(&part.parse().unwrap()).is_none())
        .collect();
    say(&format!(
        "inner character: skeleton {}, clips {}, {} parts ({} not in the package: {missing:?}), effect mesh {:?}",
        inner.skeleton,
        inner.clips,
        parts.len(),
        missing.len(),
        descriptor.effect_mesh
    ));
    assert!(resolver.get(&inner.clips.parse().unwrap()).is_some());
    assert!(!parts.is_empty() && missing.is_empty());
    // Version 7 textures are recognised, not decoded: those of the dressing are printed by path.
    let unopened: std::collections::BTreeSet<&str> = dressed
        .report
        .iter()
        .filter(|line| line.contains("version 7 texture"))
        .flat_map(|line| line.split(|c: char| c.is_whitespace() || c == ':' || c == ','))
        .filter(|word| word.to_ascii_lowercase().ends_with(".dxt"))
        .collect();
    say(&format!(
        "textures that do not open: {} {unopened:?}",
        unopened.len()
    ));
    // 51b §8.1: the bow glows at grade 30's band, as a plug.
    let glows: Vec<_> = dressed
        .glows
        .iter()
        .filter(|glow| glow.item.is_some_and(|(_, item)| item == SKELETAL_BOW_30))
        .map(|glow| (glow.slot.as_str(), glow.plug, glow.band.label()))
        .collect();
    say(&format!("bow glows {glows:?}"));
    assert!(
        dressed.glows.iter().any(|glow| glow.plug
            && glow.item.is_some_and(|(_, item)| item == SKELETAL_BOW_30)
            && glow.band == GlowBand::Steady2x),
        "the bow's glow"
    );
    let visual = result
        .visuals
        .iter()
        .find(|visual| from_bow(&visual.origin))
        .expect("the bow's visuals");
    say(&format!(
        "bow {SKELETAL_BOW_30}: glow effect {:?}, trail colour {:?}, hit effect {:?}",
        visual.glow_effect, visual.trail_colour, visual.hit_effect
    ));
    // 51e §4 (CONV-069 C2): the bow's rows name a glow; the dressing converts it with its main and tail bundles and
    // draws it (FXR-085) on the plug's effect mesh.
    let effect = dressed
        .effects
        .iter()
        .find(|effect| effect.item.1 == SKELETAL_BOW_30)
        .expect("the bow's rows name a weapon effect");
    say(&format!(
        "bow {SKELETAL_BOW_30}: weapon effect {} ({} row), drawn {:?}, glow {:?}{}",
        effect.effect,
        effect.named_by,
        effect.drawn,
        effect.glow,
        effect
            .nothing
            .as_ref()
            .map_or_else(String::new, |why| format!("; {why}"))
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
    // The extension row names the effect, and the client holds its bundle file.
    assert_eq!(effect.named_by, "extension");
    assert!(effect.bundles[0].file.is_some(), "{:?}", effect.bundles);
    // 51e §4, §1.11 (Q-1876): the effect table's row names a glow, drawn on the effect mesh, its main and tail
    // bundles converted with the dressing; their unsettled fields are warnings naming the bundle and the field.
    assert_eq!(visual.glow_effect, Some(effect.effect));
    assert!(effect.glow.is_some() && effect.nothing.is_none(), "{effect:?}");
    let rows: Vec<(&str, u32)> = effect
        .bundles
        .iter()
        .map(|bundle| (bundle.role, bundle.row))
        .collect();
    assert_eq!(rows, [("main", effect.effect), ("tail", effect.effect + 1)]);
    assert!(
        effect
            .bundles
            .iter()
            .all(|bundle| bundle.asset.is_some() && bundle.file.is_some()),
        "{:?}",
        effect.bundles
    );
    // 51e §1.11: each bundle's unsettled fields that hold anything but 0, which its conversion names as warnings.
    let index = ClientIndex::build(&client).unwrap();
    for bundle in &effect.bundles {
        let file = bundle.file.as_deref().unwrap();
        let stock = index
            .open(file)
            .and_then(cs_convert::ko_formats::effects::FxBundle::read)
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        let mut fields: BTreeMap<String, usize> = BTreeMap::new();
        for field in stock.unsettled() {
            let place = if field.part.is_some() { "part" } else { "bundle" };
            *fields.entry(format!("{place} {}", field.field)).or_default() += 1;
        }
        let versions: Vec<(u8, u8)> = stock
            .parts()
            .map(|part| (part.type_version, part.common.version))
            .collect();
        say(&format!(
            "{} row {} ({file}): bundle version {}, long life {}, parts (type version, common version) \
             {versions:?}, unsettled fields not 0 {fields:?}",
            bundle.role, bundle.row, stock.version, stock.long_life
        ));
    }

    // The weapon's stance idle and an attack of the same stance (51b §8.2), from the clip slots.
    let stance = dressed.stance.clone().expect("the bow's stance idle");
    let weapon = stance
        .trim_start_matches("stance_idle_")
        .trim_end_matches(|c: char| c.is_ascii_digit());
    let names: Vec<String> = dressed.clip_slots.iter().map(|slot| slot.name.clone()).collect();
    let attack = names
        .iter()
        .find(|name| name.starts_with("attack") && name.contains(&format!("_{weapon}")))
        .unwrap_or_else(|| panic!("no attack of the stance {stance}"))
        .clone();
    say(&format!("clips: {stance}, {attack} of {} slots", names.len()));
    // CHR-035 (51b §5.6): the plug's clip for each of them is the clip map's for the wearer's clip index (§8.2), the
    // clip-table index the slot plays, in the dressing as in the export.
    let index_of = |name: &str| {
        dressed
            .clip_slots
            .iter()
            .find(|slot| slot.name == name)
            .unwrap_or_else(|| panic!("no clip slot {name}"))
            .clip
    };
    let mapped = |index: usize| {
        let row = carried
            .clip_map
            .iter()
            .find(|row| row.covers(index))
            .unwrap_or_else(|| panic!("no clip map row covers {index}"));
        let cs_formats::character::plug::PlugClip::Index(clip) = row.slot else {
            panic!("a clip map row names its clip");
        };
        (clip, row.once)
    };
    let plays: Vec<(usize, (u32, bool))> = [&stance, &attack]
        .into_iter()
        .map(|name| (index_of(name), mapped(index_of(name))))
        .collect();
    say(&format!(
        "the plug's clips (wearer clip index, (plug clip, once)): {stance} {:?}, {attack} {:?}",
        plays[0], plays[1]
    ));
    let expected: Vec<(u32, bool)> = plays.iter().map(|(_, mapped)| *mapped).collect();

    // ENG-166: the tab's export and `cs-convert character`'s, the same bytes, with the glows.
    let clips = vec![stance.clone(), attack.clone()];
    look.clips.clone_from(&clips);
    let saved = temp.path().join("looks/rogue.toml");
    look.save(&saved).unwrap();
    let tab_glb = check.join("t-conv-15-tab.glb");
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
    check_glb(&tab_bytes, &clips, &plug.slot, &expected);
    let glb = check.join("t-conv-15-command.glb");
    let started = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("character")
        .arg(&saved)
        .arg("--out")
        .arg(&glb)
        .output()
        .unwrap();
    say(&format!(
        "cs-convert character: exit {:?} in {:?}",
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
        "the command's bytes differ from the tab's"
    );
    // ENG-166: one armature per skeletal plug besides the wearer's; the glowing materials the `.glb` notes.
    let skeletal = result.plugs.iter().filter(|plug| plug.skeletal.is_some()).count();
    let glows = glb_json(&tab_bytes)["materials"]
        .as_array()
        .map_or(0, |materials| {
            materials
                .iter()
                .filter(|material| material["extras"].get("cs_emissive").is_some())
                .count()
        });
    draw(dressed, &attack);
    blend_half(&tab_glb, skeletal, glows);
}

/// Where the stock files are written: `CS_CONVERT_CHECK_DIR`, else the test's temporary target folder.
fn check_dir() -> PathBuf {
    std::env::var_os("CS_CONVERT_CHECK_DIR").map_or_else(
        || Path::new(env!("CARGO_TARGET_TMPDIR")).join("character-later-check"),
        PathBuf::from,
    )
}

/// The JSON chunk of a `.glb`.
fn glb_json(bytes: &[u8]) -> serde_json::Value {
    assert_eq!(&bytes[..4], b"glTF");
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + length]).unwrap()
}

/// How many of a `.glb`'s weapon glow nodes (ENG-166's `glow:<slot>:...`) draw a mesh whose material says how it
/// blends (`cs_blend`).
fn glow_meshes(bytes: &[u8]) -> usize {
    let json = glb_json(bytes);
    let list = |key: &str| json[key].as_array().cloned().unwrap_or_default();
    let (meshes, materials) = (list("meshes"), list("materials"));
    list("nodes")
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
                .filter_map(|primitive| primitive["material"].as_u64())
                .any(|material| materials[material as usize]["extras"]["cs_blend"].is_string())
        })
        .count()
}

/// The `.glb`'s structure: the wearer's armature and the skeletal plug's in slot `slot` (`armature:<slot>`, ENG-166),
/// the plug's node naming its character and clip map, the armour's materials glowing steady and brightened
/// (`cs_emissive`, 51b §8.1 at grade 30), the weapon glow meshes with `cs_blend` and its tail's `fx:` nodes on the
/// skeletal plug's node (51e §4), and the clips as animations, in order, each with the plug's clip
/// (`cs_skeletal_clips`). Prints counts.
fn check_glb(bytes: &[u8], clips: &[String], slot: &str, plays: &[(u32, bool)]) {
    let json = glb_json(bytes);
    let list = |key: &str| json[key].as_array().cloned().unwrap_or_default();
    let materials = list("materials");
    let emissive: Vec<&serde_json::Value> = materials
        .iter()
        .filter_map(|material| material["extras"].get("cs_emissive"))
        .collect();
    let glows = glow_meshes(bytes);
    say(&format!(
        "glb: {} bytes, {} nodes, {} meshes, {} skins, {} materials ({} with cs_emissive, {} with cs_blend), {} \
         animations, {glows} glow mesh nodes",
        bytes.len(),
        list("nodes").len(),
        list("meshes").len(),
        list("skins").len(),
        materials.len(),
        emissive.len(),
        materials
            .iter()
            .filter(|material| material["extras"]["cs_blend"].is_string())
            .count(),
        list("animations").len()
    ));
    let skins = list("skins");
    assert_eq!(skins.len(), 2, "two armatures");
    assert_eq!(skins[1]["name"], format!("armature:{slot}"));
    let plug_nodes = list("nodes")
        .iter()
        .filter(|node| node["extras"]["cs_character"].is_string() && node["extras"]["cs_clip_map"].is_array())
        .count();
    say(&format!(
        "armatures {:?}, {plug_nodes} skeletal plug nodes",
        skins.iter().map(|skin| skin["name"].clone()).collect::<Vec<_>>()
    ));
    assert_eq!(plug_nodes, 1);
    for (animation, &(clip, once)) in list("animations").iter().zip(plays) {
        let carried = animation["extras"]["cs_skeletal_clips"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        say(&format!(
            "animation {}: cs_skeletal_clips {carried:?}",
            animation["name"]
        ));
        assert_eq!(
            carried,
            [serde_json::json!({ "slot": slot, "clip": clip, "once": once })],
            "{}",
            animation["name"]
        );
    }
    assert!(!emissive.is_empty());
    assert!(
        emissive
            .iter()
            .all(|row| row["mode"] == "steady" && row["brighten"] == true),
        "{emissive:?}"
    );
    assert!(glows > 0, "the weapon glow has no glow mesh with cs_blend");
    // The glow's layers and its tail's parts are children of the plug's node.
    let nodes = list("nodes");
    let plug = nodes
        .iter()
        .find(|node| node["extras"]["cs_character"].is_string())
        .unwrap();
    let children: Vec<&str> = plug["children"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|child| nodes.get(child.as_u64()? as usize)?["name"].as_str())
        .collect();
    let layers = children.iter().filter(|name| name.starts_with("glow:")).count();
    let fx = children.iter().filter(|name| name.starts_with("fx:")).count();
    say(&format!("on the plug: {layers} glow layers, {fx} fx: nodes"));
    assert!(layers > 0, "the glow's layers are on the plug");
    assert!(fx > 0, "the glow tail's parts are fx: nodes on the plug");
    let names: Vec<String> = list("animations")
        .iter()
        .map(|animation| animation["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, clips);
}

/// The `.blend` count (CONV-068) run in Blender on the saved `.blend`, after its first line, which sets the expected
/// armatures and glowing materials. A glowing material is one the export notes `cs_emissive` whose emission is wired to
/// its texture (the importer's Principled BSDF, or an Emission shader); the export has no glow mesh objects.
const BLEND_COUNT: &str = r#"
import bpy


def wired_to_texture(socket):
    todo, seen = [link.from_node for link in socket.links], set()
    while todo:
        node = todo.pop()
        if node.type == "TEX_IMAGE":
            return True
        if node.name not in seen:
            seen.add(node.name)
            todo.extend(link.from_node for put in node.inputs for link in put.links)
    return False


def glowing(material):
    if material is None or "cs_emissive" not in material.keys() or material.node_tree is None:
        return False
    sockets = [
        node.inputs[name]
        for node in material.node_tree.nodes
        if node.type in ("BSDF_PRINCIPLED", "EMISSION")
        for name in ("Emission Color", "Emission", "Color")
        if name in node.inputs and (node.type == "EMISSION") == (name == "Color")
    ]
    return any(wired_to_texture(socket) for socket in sockets)


armatures = [o for o in bpy.data.objects if o.type == "ARMATURE"]
meshes = [o for o in bpy.data.objects if o.type == "MESH" and o.name.split(":")[0] in ("part", "plug")]
glows = {
    slot.material.name
    for o in bpy.data.objects
    if o.type == "MESH"
    for slot in o.material_slots
    if glowing(slot.material)
}
print("cs-check", len(armatures), len(meshes), len(glows), len(bpy.data.actions))
if (
    len(armatures) != EXPECTED_ARMATURES
    or not meshes
    or len(glows) != EXPECTED_GLOWS
    or len(bpy.data.actions) < 2
):
    raise SystemExit(1)
"#;

/// The `.blend` half (CONV-068): with `CS_BLENDER`, the `.blend` is saved beside the `.glb` and opened again to count
/// its armatures (the wearer's and one per skeletal plug, `skeletal`, ENG-166), part and plug meshes, glowing
/// materials (`glows`, those the `.glb` notes `cs_emissive`) and actions; without it, SKIPPED.
fn blend_half(glb: &Path, skeletal: usize, glows: usize) {
    let Some(blender) = std::env::var_os("CS_BLENDER").map(PathBuf::from) else {
        return say("SKIPPED T-CONV-15 .blend half (CS_BLENDER)");
    };
    let started = Instant::now();
    let blend = blend::run_blender(&blender, glb, blend::TIMEOUT, &AtomicBool::new(false))
        .unwrap_or_else(|failure| panic!("{failure}"));
    say(&format!("saved {} in {:?}", blend.display(), started.elapsed()));
    let count = format!(
        "EXPECTED_ARMATURES = {}\nEXPECTED_GLOWS = {glows}\n{BLEND_COUNT}",
        1 + skeletal
    );
    let output = Command::new(&blender)
        .args(["-b", "--factory-startup", "--offline-mode"])
        .arg(&blend)
        .args(["--python-exit-code", "1", "--python-expr", &count])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text
        .lines()
        .find(|line| line.starts_with("cs-check"))
        .unwrap_or("cs-check: no count");
    say(&format!(
        "the .blend: {line} (armatures, meshes, glowing materials, actions; expected {} armatures, {glows} glowing)",
        1 + skeletal
    ));
    assert!(output.status.success(), "{line}");
}

/// The dressed character drawn off-screen, standing and attacking, when the machine has a GPU adapter (or with
/// `CS_CONVERT_TEST_GPU=1`, which makes a missing one an error); else SKIPPED.
fn draw(dressed: Dressed, attack: &str) {
    use cs_platform::window::PixelSize;
    use cs_render::{GpuDevice, OffscreenTarget, wgpu};
    use cs_viewer::{Subject, Viewport, ViewportState};

    let gpu = match GpuDevice::headless() {
        Ok(gpu) => gpu,
        Err(error) if std::env::var_os("CS_CONVERT_TEST_GPU").is_none() => {
            return say(&format!(
                "SKIPPED T-CONV-15 dressed character draw (no GPU adapter: {error})"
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
    let slots: Vec<String> = viewport
        .clip_slots()
        .iter()
        .map(|slot| slot.name.clone())
        .collect();
    assert!(slots.iter().any(|slot| slot == attack));
    let mut target = OffscreenTarget::with_device(&gpu, size, viewport.options()).unwrap();
    for clip in [dressed.dressing.clip.as_deref(), Some(attack)] {
        viewport.select_clip(clip).unwrap();
        viewport.set_playing(true).unwrap();
        viewport.update(Duration::from_millis(100)).unwrap();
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
    }
    say("drew the dressed rogue off-screen, standing and attacking");
}
