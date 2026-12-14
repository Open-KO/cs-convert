//! T-CONV-10 (CONV-056): the studio's previews of a layout window, the HUD, a character and a zone, from a synthetic
//! client.
//!
//! Each preview converts with `convert`'s own code and its `--only` scope into a folder package in the workspace;
//! the package opens as the viewer opens a folder package, its runtime profile loads, and the subject it is asked
//! for is in it. With a GPU adapter each subject is then loaded in the engine's viewport and captured headless: its
//! frame is drawn into an off-screen target and read back. The layout window's capture is compared with the capture
//! of the same package packed into an unsigned release, which is what `cs-viewer --render-layouts` reads; the
//! comparison goes through the viewer library, since `--render-layouts` is reachable only from the `cs-viewer`
//! program. Without an adapter the captures are skipped and say so; `CS_CONVERT_TEST_GPU=1` makes a missing adapter
//! a failure.

#[allow(dead_code)]
mod character_fixture;
#[path = "common/program.rs"]
mod program;
mod skeleton_support;
mod zone_fixture;

use std::{fs, io::Write, path::Path, time::Duration};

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
    package::{OpenedPackage, open_folder, open_unsigned},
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
    write(root, "UI_us/co_login_us.uif", TOOLTIP);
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
        ("fixture/sample.n3sky", zone_fixture::sky()),
        ("fixture/sample.glo", zone_fixture::lights()),
        ("fixture/conversion.flag", zone_fixture::conversion_flags()),
        ("fixture/minimap.dxt", zone_fixture::dxt()),
        ("misc/flag/fabric.dxt", zone_fixture::dxt()),
        ("fixture/sample.n3shape", shape),
    ] {
        write(root, file, bytes);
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
    let registry = cs_convert::stock_registry().unwrap();
    let preview = preview::convert(&registry, studio.workspace(), request);
    assert!(
        preview.shown(),
        "{}: {:?} {:?}",
        request.title,
        preview.subject,
        preview.report
    );
    assert_eq!(preview.code, 0, "{}: {:?}", request.title, preview.report);
    let package = preview.package.unwrap();
    assert!(
        package.starts_with(studio.workspace().dir().join("previews")),
        "{}",
        package.display()
    );
    let opened = open_folder(&package, Limits::default()).unwrap();
    let profile = RuntimeProfile::load(&opened.resolver, &[]).unwrap();
    Converted {
        package,
        opened,
        profile,
        subject: preview.subject.unwrap(),
    }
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
fn t_conv_10_previews_of_a_layout_the_hud_a_character_and_a_zone() {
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

    // A model: the part with its skin and textures, and no character.
    let request = PreviewRequest::for_entry(&studio, entry(entries, "demo/body.n3cpart")).unwrap();
    let model = convert(&studio, &request);
    let Subject::Model(part) = &model.subject else {
        panic!("{:?}", model.subject);
    };
    assert!(model.opened.resolver.get(part).is_some());
    let converted = files(&model.package);
    assert!(converted.iter().any(|file| file.starts_with("demo/body.")));
    for stem in [
        "demo/animated.",
        "demo/second.",
        "demo/rig.",
        "demo/grip.",
        "demo/stray.",
    ] {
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

    // Effects and front-end screens have no preview in S1; nothing was written into the client.
    assert!(PreviewRequest::for_entry(&studio, entry(entries, "fixture/flame.fxb")).is_err());
    assert!(PreviewRequest::for_feature(&studio, "front_end").is_err());
    assert_eq!(fs::read_dir(&root).unwrap().count(), before);
    assert!(!root.join("ko1534.base").exists());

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
    capture(&gpu, model.opened, &model.subject, size);
    capture(&gpu, zone.opened, &zone.subject, size);
}

/// The headless GPU device, or `None` (the captures are skipped) when the machine has no adapter.
fn gpu() -> Option<GpuDevice> {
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
