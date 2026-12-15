//! T-CONV-10 (CONV-056): the studio's previews of a layout window, the HUD, a character, a zone and (S2, CONV-059) an
//! effect and a front-end screen, from synthetic clients.
//!
//! Each preview converts with `convert`'s own code and its `--only` scope into a folder package in the workspace;
//! the package opens as the viewer opens a folder package, its runtime profile loads, and the subject it is asked
//! for is in it. With a GPU adapter each subject is then loaded in the engine's viewport and captured headless: its
//! frame is drawn into an off-screen target and read back. The layout window's capture is compared with the capture
//! of the same package packed into an unsigned release, which is what `cs-viewer --render-layouts` reads; the
//! comparison goes through the viewer library, since `--render-layouts` is reachable only from the `cs-viewer`
//! program. Without an adapter the captures are skipped and say so; `CS_CONVERT_TEST_GPU=1` makes a missing adapter
//! a failure. On Windows they run only with `CS_CONVERT_TEST_GPU=1`.

#[allow(dead_code)]
mod character_fixture;
mod front_fixture;
#[path = "common/program.rs"]
mod program;
mod skeleton_support;
mod zone_fixture;

use std::{
    fs,
    io::Write,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use cs_convert::studio::{
    Cancel, Entry, SourceKind, Studio, Workspace,
    preview::{self, PreviewRequest, PreviewScope, PreviewSubject},
};
use cs_engine::assets::RuntimeProfile;
use cs_formats::layout::registry;
use cs_pack_core::Limits;
use cs_platform::window::PixelSize;
use cs_render::{GpuDevice, OffscreenTarget, RgbaImage, wgpu};
use cs_viewer::{
    Look, Subject, Viewport, ViewportConfig, ViewportState,
    package::{OpenedPackage, ProgressSink, open_folder_with, open_unsigned},
    viewport::Clip,
};
use ko_formats::{tables::uis::COLUMN_COUNT, zones::Layout};

const CONTROLS: &[u8] = include_bytes!("../../ko-formats/fuzz/seed_corpus/uif_read/controls.uif");
const TOOLTIP: &[u8] = include_bytes!("../../ko-formats/fuzz/seed_corpus/uif_read/tooltip.uif");
/// The UI table's columns (51g, one-based): the chat and info box windows (HUD roles), the login window and the
/// message box (neither a HUD role).
const CHAT: usize = 4;
const INFO_BOX: usize = 5;
const LOGIN: usize = 119;
const MESSAGE_BOX: usize = 27;
const STEP: Duration = Duration::from_millis(33);
/// The longest a capture waits for its subject's background load.
const LOAD: Duration = Duration::from_secs(60);

fn write(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    character_fixture::write(root, path, bytes);
}

/// A stock UI resource table (51g §1, §2.4) whose two nation rows name `paths` (one-based column, path).
fn ui_table(paths: &[(usize, &str)]) -> Vec<u8> {
    let mut bytes: Vec<u8> = std::iter::once(COLUMN_COUNT as u32)
        .chain(std::iter::once(6))
        .chain(std::iter::repeat_n(7, COLUMN_COUNT - 1))
        .chain(std::iter::once(2))
        .flat_map(u32::to_le_bytes)
        .collect();
    for nation in [1_u32, 2] {
        bytes.extend(nation.to_le_bytes());
        for column in 2..=COLUMN_COUNT {
            let path = paths
                .iter()
                .find(|(named, _)| *named == column)
                .map_or("", |(_, path)| path);
            bytes.extend((path.len() as u32).to_le_bytes());
            bytes.extend(path.bytes());
        }
    }
    encrypt(&mut bytes);
    bytes
}

/// An `npc_looks.tbl` (51g §2.10) whose rows name whole characters, the roots of the character kind (CONV-012).
fn looks_table(characters: &[&str]) -> Vec<u8> {
    let mut bytes = 38_u32.to_le_bytes().to_vec();
    for code in [6_u32].into_iter().chain([7; 16]).chain([5; 18]).chain([2; 3]) {
        bytes.extend(code.to_le_bytes());
    }
    bytes.extend((characters.len() as u32).to_le_bytes());
    for (id, character) in (301_u32..).zip(characters) {
        bytes.extend(id.to_le_bytes());
        for column in 2..=17 {
            let text = if column == 16 { character } else { "" };
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.as_bytes());
        }
        bytes.extend([0_u8; 18 * 4]);
        bytes.extend([0, 100, 100]);
    }
    encrypt(&mut bytes);
    bytes
}

/// One layout node record (51f §1.2.1), version 1: its children (each with its type code), then `tail`.
fn uif_node(id: &str, region: [i32; 4], children: &[(i32, Vec<u8>)], tail: &[u8]) -> Vec<u8> {
    let string = |bytes: &mut Vec<u8>, text: &str| {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text.bytes());
    };
    let mut bytes = Vec::new();
    string(&mut bytes, "");
    bytes.extend((children.len() as i16).to_le_bytes());
    bytes.extend(1_i16.to_le_bytes());
    for (kind, child) in children {
        bytes.extend(kind.to_le_bytes());
        bytes.extend(child);
    }
    string(&mut bytes, id);
    bytes.extend(region.into_iter().flat_map(i32::to_le_bytes));
    // The drag rectangle, the style (no flag) and the role index.
    bytes.extend([0; 16 + 8]);
    for _ in 0..3 {
        string(&mut bytes, "");
    }
    bytes.extend(tail);
    bytes
}

/// A login layout that draws something: a window covered by one image of a client texture (T-CONV-10's capture
/// checks that the layout drew). The fuzz seeds draw nothing: a bare window, or controls without images or fonts.
fn login_layout(texture: &str) -> Vec<u8> {
    let mut image = (texture.len() as i32).to_le_bytes().to_vec();
    image.extend(texture.bytes());
    image.extend(
        [0.0_f32, 0.0, 1.0, 1.0, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    let picture = uif_node("picture", [0, 0, 64, 48], &[], &image);
    uif_node("login", [0, 0, 64, 48], &[(4, picture)], &[])
}

/// The stock table cipher (51g §1).
fn encrypt(bytes: &mut [u8]) {
    let mut key = 0x0816_u16;
    for byte in bytes {
        *byte ^= (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(*byte))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
    }
}

/// A synthetic client with four layouts registered by the UI table, two characters rooted at the looks table, a
/// texture nothing refers to, and the zone fixture's zones.
fn client(root: &Path) {
    write(
        root,
        "Data/uis_us.tbl",
        ui_table(&[
            (CHAT, "UI_us\\co_chat_us.uif"),
            (INFO_BOX, "UI_us\\co_info_us.uif"),
            (LOGIN, "UI_us\\co_login_us.uif"),
            (MESSAGE_BOX, "UI_us\\co_message_us.uif"),
        ]),
    );
    // The previewed layouts differ: identical files are one index entry.
    write(root, "UI_us/co_chat_us.uif", CONTROLS);
    write(root, "UI_us/co_info_us.uif", CONTROLS);
    write(root, "UI_us/co_login_us.uif", login_layout("UI_us\\login.dxt"));
    write(root, "UI_us/login.dxt", character_fixture::dxt());
    write(root, "UI_us/co_message_us.uif", TOOLTIP);

    write(
        root,
        "Demo/Animated.N3Chr",
        character_fixture::character("Demo\\Moves.N3Anim"),
    );
    let mut rig = Vec::new();
    for (name, position, children) in [
        (&b"root"[..], [0.0; 3], 2),
        (&b"first"[..], [1.0, 0.0, 2.0], 0),
        (&b"second"[..], [2.0, 0.5, -1.0], 0),
    ] {
        skeleton_support::joint(
            &mut rig,
            skeleton_support::Joint {
                name,
                position,
                children,
                ..Default::default()
            },
            &[
                skeleton_support::track(30.0, &[position, [0.0; 3]]),
                skeleton_support::empty(),
                skeleton_support::empty(),
                skeleton_support::empty(),
            ],
        );
    }
    write(root, "Demo/Rig.N3Joint", rig);
    let mut moves = 1i32.to_le_bytes().to_vec();
    skeleton_support::clip(
        &mut moves,
        [0.0, 1.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        0,
        [0.0; 2],
        b"pose",
    );
    write(root, "Demo/Moves.N3Anim", moves);
    write(root, "Demo/Body.N3CPart", character_fixture::part());
    write(root, "Demo/Body.N3CSkins", character_fixture::skins());
    write(root, "Demo/Hull.N3CSkin", character_fixture::skin(false));
    write(
        root,
        "Demo/Grip.N3CPlug",
        character_fixture::plug("Demo\\Held.N3PMesh", true),
    );
    write(root, "Demo/Held.N3PMesh", character_fixture::progressive());
    write(root, "Demo/Base.DXT", character_fixture::dxt());
    write(root, "Demo/Alternate.DXT", character_fixture::dxt());
    write(
        root,
        "Demo/Second.N3Chr",
        character_fixture::character("Demo\\Second.N3Anim"),
    );
    write(
        root,
        "Demo/Second.N3Anim",
        fs::read(root.join("Demo/Moves.N3Anim")).unwrap(),
    );
    write(root, "Demo/Stray.DXT", character_fixture::dxt());
    write(
        root,
        "Data/NPC_Looks.tbl",
        looks_table(&["Demo\\Animated.N3Chr", "Demo\\Second.N3Chr"]),
    );

    let placement = zone_fixture::placement(Layout::Current);
    let shape = {
        let placed = ko_formats::zones::ObjectPlacement::from_slice(&placement).unwrap();
        placement[placed.objects[0].shape_bytes.clone()].to_vec()
    };
    for (file, bytes) in [
        ("data/Zones.tbl", zone_fixture::conversion_table()),
        ("data/Sound.tbl", zone_fixture::sound_table(&[5, 6, 8, 9])),
        ("fixture/sample.gtd", zone_fixture::conversion_terrain()),
        ("fixture/sample.opd", placement.clone()),
        ("fixture/sample.opdext", zone_fixture::conversion_extra()),
        ("fixture/sample.opdsub", zone_fixture::effects(Layout::Current)),
        ("fixture/flame.fxb", zone_fixture::empty_bundle()),
        ("FX/Spark.fxb", zone_fixture::billboard_bundle("FX\\Spark")),
        ("FX/Spark0000.dxt", zone_fixture::dxt()),
        ("FX/Other0000.dxt", zone_fixture::dxt()),
        ("fixture/sample.n3sky", zone_fixture::sky()),
        ("fixture/sample.glo", zone_fixture::lights()),
        ("fixture/conversion.flag", zone_fixture::conversion_flags()),
        ("fixture/minimap.dxt", zone_fixture::dxt()),
        ("misc/flag/fabric.dxt", zone_fixture::dxt()),
        ("fixture/sample.n3shape", shape),
    ] {
        write(root, file, bytes);
    }
    // The sky file's textures and the weather's, so the zone's environment converts (MAP-180).
    for path in [ko_formats::zones::SNOW_TEXTURE]
        .into_iter()
        .chain(ko_formats::zones::PETAL_TEXTURES)
    {
        write(root, path, zone_fixture::dxt());
    }
    for i in 0..10 {
        write(root, &format!("fixture/texture-{i}.tga"), zone_fixture::tga());
    }
    program::write_program(root);
}

fn entry<'a>(entries: &'a [Entry], name: &str) -> &'a Entry {
    entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no index entry {name}"))
}

/// A converted preview: its package, opened as the viewer opens a folder package, with its profile loaded.
struct Converted {
    package: std::path::PathBuf,
    opened: OpenedPackage,
    profile: RuntimeProfile,
    subject: Subject,
}

fn convert(studio: &Studio, request: &PreviewRequest) -> Converted {
    convert_with(studio, request).0
}

/// As [`convert`], with the preview's own record (what it says beside the subject).
fn convert_with(studio: &Studio, request: &PreviewRequest) -> (Converted, preview::Preview) {
    convert_allowing(studio, request, |_| false)
}

/// As [`convert_with`], where a run with errors is accepted when `allowed` takes every one of its report lines.
fn convert_allowing(
    studio: &Studio,
    request: &PreviewRequest,
    allowed: impl Fn(&str) -> bool,
) -> (Converted, preview::Preview) {
    let registry = cs_convert::stock_registry().unwrap();
    let preview = preview::convert(&registry, studio.workspace(), request);
    assert!(
        preview.shown(),
        "{}: {:?} {:?}",
        request.title,
        preview.subject,
        preview.report
    );
    let accepted = preview.code == 1 && preview.report.iter().all(|line| allowed(line));
    assert!(
        preview.code == 0 || accepted,
        "{}: exit code {}: {:?}",
        request.title,
        preview.code,
        preview.report
    );
    let package = preview.package.clone().unwrap();
    assert!(
        package.starts_with(studio.workspace().dir().join("previews")),
        "{}",
        package.display()
    );
    // The folder's build reports to a sink of the test's own, as the studio's own load does (`preview::open_package`),
    // so nothing reaches standard error.
    let sink = Arc::new(Warnings::default());
    let opened = open_folder_with(
        &package,
        Limits::default(),
        Some(Arc::clone(&sink) as Arc<dyn ProgressSink>),
    )
    .unwrap();
    // A preview converts only its subject, so the strings the profile's roles name for the rest of the client (the
    // settings messages, the front end's, the HUD's and the like) are not in its package: every one is reported missing.
    // Those are expected here and dropped; any other warning is not.
    let warnings = sink.0.lock().unwrap_or_else(PoisonError::into_inner);
    let unexpected: Vec<_> = warnings
        .iter()
        .filter(|warning| !warning.contains(": missing string "))
        .collect();
    assert!(unexpected.is_empty(), "{}: {unexpected:?}", request.title);
    drop(warnings);
    let profile = RuntimeProfile::load(&opened.resolver, &[]).unwrap();
    let subject = preview.subject.clone().unwrap();
    (
        Converted {
            package,
            opened,
            profile,
            subject,
        },
        preview,
    )
}

/// The warnings a folder's build gives, held instead of printed.
#[derive(Default)]
struct Warnings(Mutex<Vec<String>>);

impl ProgressSink for Warnings {
    fn diagnostic(&self, message: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message.to_owned());
    }
}

/// The environment asset the converted zones table gives zone `id`.
fn environment_of(package: &Path, id: u32) -> String {
    let zones: toml::Table =
        toml::from_str(&fs::read_to_string(package.join("tables/zones.toml")).unwrap()).unwrap();
    zones["row"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"].as_integer() == Some(i64::from(id)))
        .and_then(|row| row.get("environment")?.as_str())
        .unwrap_or_else(|| panic!("zone {id} has no environment"))
        .to_owned()
}

/// Every file of a package, by its path in it.
fn files(package: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = vec![package.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(package).unwrap().to_string_lossy();
                files.push(name.replace('\\', "/"));
            }
        }
    }
    files.sort();
    files
}

/// The stems of the layouts a package holds (the converted `.uif` files).
fn layouts(package: &Path) -> Vec<String> {
    let mut stems: Vec<String> = files(package)
        .iter()
        .filter_map(|file| {
            let name = file.rsplit('/').next()?;
            name.starts_with("co_")
                .then(|| name.split('.').next().unwrap_or(name).to_owned())
        })
        .collect();
    stems.dedup();
    stems
}

fn window_registry(converted: &Converted) -> registry::WindowRegistry {
    registry::read(&fs::read(converted.package.join(registry::ASSET_ID)).unwrap()).unwrap()
}

#[test]
fn t_conv_10_previews_of_a_layout_the_hud_a_character_a_zone_and_an_effect() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("client");
    client(&root);
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = cs_convert::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, &root).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    studio.choose_client(&id).unwrap();
    let index = studio.index();
    let entries = index.entries();
    let before = fs::read_dir(&root).unwrap().count();

    // Q-1816: a preview converts its entry and what that refers to, not every file of the kind.
    // A layout window: its layout, with the UI table that registers it and the texts, and no other layout.
    let request = PreviewRequest::for_entry(&studio, entry(entries, "ui_us/co_login_us.uif")).unwrap();
    assert_eq!(request.only, ["uif", "ui_table", "strings"]);
    assert_eq!(request.scope, PreviewScope::Entry("ui_us/co_login_us.uif".into()));
    let layout = convert(&studio, &request);
    let Subject::LayoutWindow { window, .. } = &layout.subject else {
        panic!("{:?}", layout.subject);
    };
    assert_eq!(window, "login");
    assert!(window_registry(&layout).contains_key("login"));
    assert_eq!(layouts(&layout.package), ["co_login_us"]);
    // With the image the layout draws: the capture below checks that it drew.
    let converted = files(&layout.package);
    assert!(
        converted.iter().any(|file| file.starts_with("ui_us/login.")),
        "{converted:?}"
    );
    assert!(!layout.package.join("demo").exists() && !layout.package.join("zones").exists());
    // The scope is the studio's own: `convert --only` with the same kinds still converts every layout.
    let whole = temp.path().join("whole");
    let code = cs_convert::cli::run(
        &registry,
        request.convert_args(&whole),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(code, 0);
    assert_eq!(
        layouts(&whole.join("ko1534.base")),
        ["co_chat_us", "co_info_us", "co_login_us", "co_message_us"]
    );

    // The HUD, from the HUD feature: the registry holds the chat window, a HUD role.
    let request = PreviewRequest::for_feature(&studio, "hud").unwrap();
    assert_eq!(request.subject, PreviewSubject::Hud);
    let hud = convert(&studio, &request);
    assert!(matches!(hud.subject, Subject::HudSet { .. }));
    assert_eq!(layouts(&hud.package), ["co_chat_us", "co_info_us"]);
    assert!(
        window_registry(&hud)
            .get("chat")
            .is_some_and(|window| !window.template)
    );

    // A character with its skeleton, clips, parts, plugs and textures, and not the other character or the stray
    // texture; and the same character posed by its first clip.
    let request = PreviewRequest::for_entry(&studio, entry(entries, "demo/animated.n3chr")).unwrap();
    let character = convert(&studio, &request);
    let Subject::Character(look) = &character.subject else {
        panic!("{:?}", character.subject);
    };
    assert_eq!(look.character.as_str(), "demo/animated.cschr");
    assert!(character.opened.resolver.get(&look.character).is_some());
    let converted = files(&character.package);
    for stem in [
        "demo/animated.cschr",
        "demo/rig.",
        "demo/moves.",
        "demo/body.",
        "demo/grip.",
        "demo/base.",
    ] {
        assert!(
            converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }
    for stem in ["demo/second.", "demo/stray."] {
        assert!(
            !converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }
    let posed = Subject::Character(Look {
        clip: Some(Clip::Index(0)),
        ..look.clone()
    });

    // A part: the engine's viewport draws a part only on a character, so it is shown alone on the first character
    // file that wears it, with that character's skeleton and clips, its other parts emptied and its plugs hidden.
    let request = PreviewRequest::for_entry(&studio, entry(entries, "demo/body.n3cpart")).unwrap();
    assert!(matches!(
        request.subject,
        PreviewSubject::Part { character: None, .. }
    ));
    let (part, part_preview) = convert_with(&studio, &request);
    assert_eq!(part_preview.worn_by.as_deref(), Some("demo/animated.n3chr"));
    let Subject::Character(worn) = &part.subject else {
        panic!("{:?}", part.subject);
    };
    assert_eq!(worn.character.as_str(), "demo/animated.cschr");
    assert!(worn.parts.iter().all(|(_, part)| part.is_none()), "{worn:?}");
    // The fixture's character wears the part and one plug (its other part file is missing).
    assert!(!worn.plugs.is_empty(), "{worn:?}");
    assert!(worn.plugs.iter().all(|(_, shown)| !shown), "{worn:?}");
    let converted = files(&part.package);
    for stem in ["demo/body.", "demo/rig.", "demo/animated."] {
        assert!(
            converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }
    for stem in ["demo/second.", "demo/stray."] {
        assert!(
            !converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }

    // A model: a progressive mesh as authored, with no character.
    let request = PreviewRequest::for_entry(&studio, entry(entries, "demo/held.n3pmesh")).unwrap();
    let model = convert(&studio, &request);
    let Subject::Model(mesh) = &model.subject else {
        panic!("{:?}", model.subject);
    };
    assert!(model.opened.resolver.get(mesh).is_some());
    let converted = files(&model.package);
    assert!(converted.iter().any(|file| file.starts_with("demo/held.")));
    for stem in ["demo/animated.", "demo/body.", "demo/rig."] {
        assert!(
            !converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }

    // A zone, from the zones table, at the table's first zone. The zones table converts its zones together, so the
    // zone preview takes the zone kinds whole.
    let request = PreviewRequest::for_feature(&studio, "zones").unwrap();
    let zone = convert(&studio, &request);
    let Subject::Zone { id, .. } = &zone.subject else {
        panic!("{:?}", zone.subject);
    };
    assert_eq!(preview::zone_ids(&zone.package).unwrap().first(), Some(id));
    assert!(
        cs_engine::scene::zones_for_release(&zone.opened.resolver, &zone.profile)
            .unwrap()
            .is_some()
    );
    // The zone's environment, from the sky file the zones table names, is in the package (the viewport's world load
    // needs it).
    let environment = environment_of(&zone.package, *id);
    assert!(
        zone.opened.resolver.get(&environment.parse().unwrap()).is_some(),
        "{environment}: {:?}",
        files(&zone.package)
    );

    // An effect (S2): the bundle and the frame it draws, as an effect subject; not the zone's bundle, the other
    // frame or any other kind's file.
    let request = PreviewRequest::for_entry(&studio, entry(entries, "fx/spark.fxb")).unwrap();
    assert_eq!(request.scope, PreviewScope::Entry("fx/spark.fxb".into()));
    let effect = convert(&studio, &request);
    let Subject::Effect(id) = &effect.subject else {
        panic!("{:?}", effect.subject);
    };
    assert_eq!(id.as_str(), "fx/spark.cseffect");
    assert!(effect.opened.resolver.get(id).is_some());
    let converted = files(&effect.package);
    assert!(
        converted.iter().any(|file| file.starts_with("fx/spark0000.")),
        "{converted:?}"
    );
    for stem in ["fx/other", "fixture/", "demo/", "ui_us/"] {
        assert!(
            !converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }

    // Nothing was written into the client.
    assert_eq!(fs::read_dir(&root).unwrap().count(), before);
    assert!(!root.join("ko1534.base").exists());

    // A front-end screen (S2), from a second client with a minimal front end: the front end converts as its profile
    // is written, and the preview shows its first screen, then each other one, from the same package.
    let front_root = temp.path().join("front");
    front_fixture::write(&front_root);
    program::write_program(&front_root);
    let mut front_studio = Studio::open(Workspace::open(&temp.path().join("front-workspace")).unwrap());
    let front_id = front_studio.add_source(SourceKind::Client, &front_root).unwrap();
    front_studio
        .scan(&registry, &mut |_| {}, &Cancel::default())
        .unwrap();
    front_studio.choose_client(&front_id).unwrap();
    let request = PreviewRequest::for_feature(&front_studio, "front_end").unwrap();
    assert_eq!(request.scope, PreviewScope::Front);
    assert!(request.only.is_empty());
    // A run without `--only` reads the client's program for its texts (MAP-129); the synthetic program is not one.
    let (front, front_preview) = convert_allowing(&front_studio, &request, |line| {
        line.starts_with("knightonline.exe: read: MAP-129")
    });
    assert_eq!(
        front_preview.screens,
        ["splash", "login", "nation_select", "character_select", "loading"]
    );
    assert_eq!(
        front.subject,
        Subject::FrontScreen {
            screen: "splash".into(),
            set: None,
            ui_scale: None,
        }
    );
    let login = Subject::FrontScreen {
        screen: "login".into(),
        set: None,
        ui_scale: None,
    };
    assert_eq!(
        preview::resolve(
            &front.package,
            &PreviewSubject::FrontScreen {
                screen: Some("login".into())
            }
        ),
        Ok(login.clone())
    );
    assert!(
        front
            .profile
            .profile
            .structured_file(cs_profile::engine::front::LOADING_FILE)
            .is_some()
    );
    let converted = files(&front.package);
    let picture = converted
        .iter()
        .find(|file| file.starts_with("ui_us/front."))
        .unwrap_or_else(|| panic!("{converted:?}"));
    // The screens' picture is opaque, as the captures below need: the UI blends a picture's alpha by its own alpha,
    // so over the captures' transparent clear a nearly transparent picture leaves no alpha at all.
    let bytes = fs::read(front.package.join(picture)).unwrap();
    let texture = cs_formats::texture::read(&bytes).unwrap();
    assert_eq!(
        texture.info().payload,
        cs_formats::texture::Payload::Native(cs_formats::texture::PixelFormat::Bgra8)
    );
    for level in texture.levels() {
        assert!(
            level.stored_bytes.chunks(4).all(|texel| texel[3] == u8::MAX),
            "{picture}: a texel is not opaque"
        );
    }

    // The same layout package, packed into an unsigned release as `cs-pack` would.
    let store = temp.path().join("store");
    let built = cs_pack::build_package(&cs_pack::BuildOptions::new(&layout.package, &store)).unwrap();
    cs_pack::compose_release(&cs_pack::ReleaseOptions::new(
        &store,
        "preview-realm".parse().unwrap(),
        "live".parse().unwrap(),
        1.try_into().unwrap(),
        cs_pack::time::OffsetDateTime::UNIX_EPOCH,
        vec![built.package],
    ))
    .unwrap();
    let released = open_unsigned(&store, "live".parse().unwrap(), Limits::default()).unwrap();
    let registry_id = registry::ASSET_ID.parse().unwrap();
    assert_eq!(
        released.resolver.read(&registry_id).unwrap(),
        layout.opened.resolver.read(&registry_id).unwrap()
    );

    let Some(gpu) = gpu() else {
        return;
    };
    let size = PixelSize::new(1024, 768);
    let layout_subject = layout.subject.clone();
    let folder = capture(&gpu, layout.opened, &layout_subject, size);
    let release = capture(&gpu, released, &layout_subject, size);
    assert_eq!(
        folder, release,
        "the layout preview differs from the released package's"
    );
    assert!(
        folder.rgba.chunks(4).any(|pixel| pixel[3] != 0),
        "the layout drew nothing"
    );
    capture(&gpu, hud.opened, &hud.subject, size);
    capture(&gpu, character.opened.clone(), &character.subject, size);
    capture(&gpu, character.opened, &posed, size);
    capture(&gpu, part.opened, &part.subject, size);
    capture(&gpu, model.opened, &model.subject, size);
    capture(&gpu, zone.opened, &zone.subject, size);
    capture(&gpu, effect.opened, &effect.subject, size);
    for subject in [&front.subject, &login] {
        let screen = capture(&gpu, front.opened.clone(), subject, size);
        assert!(
            screen.rgba.chunks(4).any(|pixel| pixel[3] != 0),
            "the front-end screen drew nothing: {subject:?}"
        );
    }
}

/// The headless GPU device, or `None` (the captures are skipped) when the machine has no adapter. On Windows the
/// captures run only with `CS_CONVERT_TEST_GPU` set: there a machine without a GPU still offers a software adapter,
/// which is not what these captures are checked against.
fn gpu() -> Option<GpuDevice> {
    if cfg!(windows) && std::env::var_os("CS_CONVERT_TEST_GPU").is_none() {
        writeln!(
            std::io::stdout().lock(),
            "SKIPPED T-CONV-10 viewport captures (Windows, CS_CONVERT_TEST_GPU unset)"
        )
        .unwrap();
        return None;
    }
    match GpuDevice::headless() {
        Ok(gpu) => Some(gpu),
        Err(error) if std::env::var_os("CS_CONVERT_TEST_GPU").is_none() => {
            // Straight to the output, past the test harness's capture, as the other optional tests do.
            writeln!(
                std::io::stdout().lock(),
                "SKIPPED T-CONV-10 viewport captures (no GPU adapter: {error})"
            )
            .unwrap();
            None
        }
        Err(error) => panic!("CS_CONVERT_TEST_GPU is set but there is no GPU adapter: {error}"),
    }
}

/// Loads `subject` in a viewport and captures one frame headless: the frame is drawn into an off-screen target with
/// the viewport's render options and read back.
fn capture(gpu: &GpuDevice, opened: OpenedPackage, subject: &Subject, size: PixelSize) -> RgbaImage {
    let config = ViewportConfig::new(opened, wgpu::TextureFormat::Rgba8UnormSrgb).unwrap();
    let mut viewport = Viewport::new(gpu, config).unwrap();
    viewport.set_resolution(size);
    viewport.set_subject(subject.clone());
    // The subject loads on the viewport's loader thread.
    assert_eq!(viewport.wait_ready(LOAD), &ViewportState::Ready, "{subject:?}");
    viewport.update(STEP).unwrap();
    let frame = viewport.prepare_frame().unwrap();
    let mut target = OffscreenTarget::with_device(gpu, size, viewport.options()).unwrap();
    target
        .render(wgpu::Color::TRANSPARENT, |pass| frame.draw(pass))
        .unwrap();
    assert_eq!(
        viewport.state(),
        &ViewportState::Ready,
        "{subject:?} after a draw"
    );
    target.read_back().unwrap()
}

/// A stock table (51g §1) of `columns` (the first a `u32` key, the rest strings) with one row per entry of `rows`.
fn string_table(columns: usize, rows: &[(u32, &[(usize, &str)])]) -> Vec<u8> {
    let mut bytes: Vec<u8> = std::iter::once(columns as u32)
        .chain(std::iter::once(6))
        .chain(std::iter::repeat_n(7, columns - 1))
        .chain(std::iter::once(rows.len() as u32))
        .flat_map(u32::to_le_bytes)
        .collect();
    for (key, cells) in rows {
        bytes.extend(key.to_le_bytes());
        for column in 2..=columns {
            let text = cells
                .iter()
                .find(|(named, _)| *named == column)
                .map_or("", |(_, text)| text);
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.bytes());
        }
    }
    encrypt(&mut bytes);
    bytes
}

/// `convert --only uif,ui_table,strings` of `client` into `out`, with `extra` options: the exit code and the report.
fn convert_layouts(client: &Path, out: &Path, extra: &[&str]) -> (u8, serde_json::Value) {
    let registry = cs_convert::stock_registry().unwrap();
    let mut args = vec![
        "cs-convert".to_owned(),
        "convert".into(),
        "--client".into(),
        client.display().to_string(),
        "--out".into(),
        out.display().to_string(),
        "--only".into(),
        "uif,ui_table,strings".into(),
    ];
    args.extend(extra.iter().map(|arg| (*arg).to_owned()));
    let code = cs_convert::cli::run(&registry, args, &mut Vec::new(), &mut Vec::new());
    let report = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    (code, report)
}

/// The report's error lines for `file`.
fn errors_of<'a>(report: &'a serde_json::Value, file: &str) -> Vec<&'a str> {
    report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|error| error["file"] == file)
        .filter_map(|error| error["reason"].as_str())
        .collect()
}

/// CONV-060 (Q-1853): a client whose tables carry the tail `_en` reads its UI table and texts with that tail, and the
/// report names it; `--client-tail` overrides it, and the UI table then looked for is named with what the client has.
#[test]
fn conv_060_a_client_with_its_own_tail_converts_its_ui_table_and_texts() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("client");
    write(
        &root,
        "Data/UIs_en.tbl",
        ui_table(&[(LOGIN, "UI_en\\co_login_en.uif")]),
    );
    write(
        &root,
        "Data/Texts_en.tbl",
        string_table(2, &[(1, &[(2, "first")]), (2, &[(2, "second")])]),
    );
    write(&root, "UI_en/co_login_en.uif", TOOLTIP);
    program::write_program(&root);

    let out = temp.path().join("tailed");
    let (code, report) = convert_layouts(&root, &out, &[]);
    assert_eq!(code, 0, "{:#}", report["errors"]);
    assert_eq!(report["client_tail"]["tail"], "_en");
    assert_eq!(report["client_tail"]["found"], serde_json::json!(["_en"]));
    assert!(report["client_tail"].get("given").is_none());
    assert_eq!(report["kinds"]["ui_table"]["converted"], 1);
    assert_eq!(report["string_rows"]["text_rows"], 2);
    let windows =
        registry::read(&fs::read(out.join("ko1534.base").join(registry::ASSET_ID)).unwrap()).unwrap();
    assert!(windows.get("login").is_some_and(|window| window.layout.is_some()));

    // The stock tail, given: the UI table looked for is missing, and the report names it and what the client has.
    let out = temp.path().join("given");
    let (code, report) = convert_layouts(&root, &out, &["--client-tail", "us"]);
    assert_eq!(code, 1);
    assert_eq!(report["client_tail"]["tail"], "_us");
    assert_eq!(report["client_tail"]["given"], true);
    let errors = errors_of(&report, "data/uis_us.tbl");
    assert_eq!(errors.len(), 1, "{:#}", report["errors"]);
    assert!(
        errors[0].contains("no window registry")
            && errors[0].contains("missing")
            && errors[0].contains("data/uis_en.tbl"),
        "{}",
        errors[0]
    );
    assert!(!out.join("ko1534.base").join(registry::ASSET_ID).exists());
}

/// CONV-056 (Q-1853): a client whose UI table has another version's column count gets no window registry; a layout
/// preview then shows the layout alone, through a preview-only one-window registry, and says why, and the HUD
/// preview fails naming the reason. A client with no UI table at all reports that by name.
#[test]
fn conv_056_a_layout_without_a_window_registry_is_shown_alone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("client");
    // 145 columns: the key and 144 layout paths, where the 1534 layout has 226.
    write(
        &root,
        "Data/UIs_us.tbl",
        string_table(
            145,
            &[
                (1, &[(LOGIN - 100, "UI_us\\co_login_us.uif")]),
                (2, &[(LOGIN - 100, "UI_us\\co_login_us.uif")]),
            ],
        ),
    );
    write(&root, "UI_us/co_login_us.uif", TOOLTIP);
    program::write_program(&root);
    let mut studio = Studio::open(Workspace::open(&temp.path().join("workspace")).unwrap());
    let registry = cs_convert::stock_registry().unwrap();
    let id = studio.add_source(SourceKind::Client, &root).unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
    studio.choose_client(&id).unwrap();
    assert_eq!(studio.scan_of(&id).unwrap().tail.as_deref(), Some("_us"));
    let index = studio.index();
    let entries = index.entries();

    let request = PreviewRequest::for_entry(&studio, entry(entries, "ui_us/co_login_us.uif")).unwrap();
    let PreviewSubject::Layout { layout } = request.subject.clone() else {
        panic!("{:?}", request.subject);
    };
    let preview = preview::convert(&registry, studio.workspace(), &request);
    assert!(preview.shown(), "{:?} {:?}", preview.subject, preview.report);
    let why = preview.alone().expect("the layout is shown alone").to_owned();
    assert!(
        why.starts_with("data/uis_us.tbl: read: CONV-056: no window registry")
            && why.contains("145 columns")
            && why.contains("226"),
        "{why}"
    );
    assert!(preview.report.contains(&why), "{:?}", preview.report);
    // One line per cause (Q-1855): the CONV-056 line takes the place of the general column check's line.
    let table_lines: Vec<_> = preview
        .report
        .iter()
        .filter(|line| line.starts_with("data/uis_us.tbl:"))
        .collect();
    assert_eq!(table_lines, [&why], "{:?}", preview.report);
    let Ok(Subject::LayoutWindow { window, .. }) = &preview.subject else {
        panic!("{:?}", preview.subject);
    };
    assert_eq!(window, "co_login_us");
    let package = preview.package.clone().unwrap();
    let windows = registry::read(&fs::read(package.join(registry::ASSET_ID)).unwrap()).unwrap();
    assert_eq!(windows.len(), 1);
    let shown = &windows["co_login_us"];
    assert_eq!(shown.layout, Some(registry::WindowLayout::Shared(layout)));
    assert_eq!(shown.place, registry::Placement::File);
    assert!(!shown.template && shown.styles.is_empty());
    // The package opens as the viewer opens one, with its profile.
    preview::open_package(&package, &mut Vec::new()).unwrap();

    // The HUD needs the roles: it fails, naming the reason.
    let request = PreviewRequest::for_feature(&studio, "hud").unwrap();
    let hud = preview::convert(&registry, studio.workspace(), &request);
    assert!(!hud.shown() && hud.alone().is_none());
    let failed = hud.subject.unwrap_err();
    assert!(
        failed.starts_with("The conversion wrote no window registry: data/uis_us.tbl: read: CONV-056"),
        "{failed}"
    );

    // No UI table at all: the report names the one looked for.
    fs::remove_file(root.join("Data/UIs_us.tbl")).unwrap();
    let (code, report) = convert_layouts(&root, &temp.path().join("none"), &[]);
    assert_eq!(code, 1);
    assert_eq!(report["client_tail"]["found"], serde_json::json!([]));
    let errors = errors_of(&report, "data/uis_us.tbl");
    assert!(
        errors.len() == 1
            && errors[0].contains("missing")
            && errors[0].contains("the client has no UIs table"),
        "{:#}",
        report["errors"]
    );
}
