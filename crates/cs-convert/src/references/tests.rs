//! CONV-012 (Q-1567): the kinds rooted at the tables that name them, through the real pipeline.

use std::{collections::BTreeMap, fs};

use cs_pack_core::AssetId;
use ko_formats::{
    tbl::{Cell, Column},
    zones::ZONE_COLUMNS,
};

use crate::{
    asset::Target,
    index::ClientIndex,
    pipeline,
    plugin::Registry,
    report::{Report, RunOptions},
    writer::Package,
};

const LAYOUT: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/uif_read/controls.uif");
const PCM8: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/wav_read/pcm8-odd-chunks.wav");

/// A stock table (51g §1): column count, column types, row count and rows, encrypted as the client stores it.
fn table(columns: &[Column], rows: &[Vec<Cell>]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend((columns.len() as u32).to_le_bytes());
    for column in columns {
        bytes.extend((*column as u32).to_le_bytes());
    }
    bytes.extend((rows.len() as u32).to_le_bytes());
    for row in rows {
        assert_eq!(row.len(), columns.len());
        for cell in row {
            match cell {
                Cell::U8(value) => bytes.push(*value),
                Cell::I32(value) => bytes.extend(value.to_le_bytes()),
                Cell::U32(value) => bytes.extend(value.to_le_bytes()),
                Cell::F32(value) => bytes.extend(value.to_le_bytes()),
                Cell::String(text) => {
                    bytes.extend((text.len() as u32).to_le_bytes());
                    bytes.extend(text);
                }
                _ => unreachable!("cell type unused by these tables"),
            }
        }
    }
    let mut key = 0x0816_u16;
    for byte in &mut bytes {
        *byte ^= (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(*byte))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
    }
    bytes
}

fn text(value: &str) -> Cell {
    Cell::String(value.as_bytes().to_vec())
}

/// An `npc_looks.tbl` row (51g §2.10: key, 16 strings, 18 i32, 3 u8) with the given string columns (2 to 17) and
/// full opacity.
fn looks_table(id: u32, strings: &[(usize, &str)]) -> Vec<u8> {
    let columns: Vec<_> = [Column::U32]
        .into_iter()
        .chain([Column::String; 16])
        .chain([Column::I32; 18])
        .chain([Column::U8; 3])
        .collect();
    let row = std::iter::once(Cell::U32(id))
        .chain((2..=17).map(|column| {
            text(
                strings
                    .iter()
                    .find(|(named, _)| *named == column)
                    .map_or("", |(_, path)| path),
            )
        }))
        .chain((0..18).map(|_| Cell::I32(0)))
        .chain([Cell::U8(0), Cell::U8(100), Cell::U8(100)])
        .collect();
    table(&columns, &[row])
}

fn client(files: &[(&str, &[u8])]) -> (tempfile::TempDir, ClientIndex) {
    let directory = tempfile::tempdir().unwrap();
    for (path, bytes) in files {
        let file = directory.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    let index = ClientIndex::build(directory.path()).unwrap();
    (directory, index)
}

fn full_client(register: impl FnOnce(&mut Registry)) -> Registry {
    let mut registry = Registry::default();
    registry.cover_all_by_default();
    register(&mut registry);
    registry
}

/// A default full-client run converts the referenced file and lists the unreferenced one as unused without
/// converting it; `--all` converts both. No converted file names an asset the package lacks.
fn check_kind(
    index: &ClientIndex,
    registry: &Registry,
    kind: &str,
    referenced: (&str, AssetId),
    orphan: (&str, AssetId),
) -> Vec<(Package, Report)> {
    let mut runs = Vec::new();
    for all in [false, true] {
        let options = RunOptions {
            all,
            ..Default::default()
        };
        let (package, report) = pipeline::run(index, registry, None, options, None).unwrap();
        assert!(report.full_client);
        assert!(
            report.errors.is_empty(),
            "{kind}, all = {all}: {:?}",
            report.errors
        );
        assert!(package.asset(&referenced.1).is_some(), "{kind}, all = {all}");
        assert!(!report.unused_files.contains(referenced.0), "{kind}, all = {all}");
        assert!(report.unused_files.contains(orphan.0), "{kind}, all = {all}");
        if !all {
            // The walk alone, as the import studio's scan runs it, finds the same unused list.
            let walked = pipeline::unreferenced(index, registry, None, Default::default()).unwrap();
            assert_eq!(walked, report.unused_files, "{kind}");
        }
        assert_eq!(package.asset(&orphan.1).is_some(), all, "{kind}, all = {all}");
        let counts = &report.kinds[kind];
        assert_eq!(
            (counts.found, counts.converted),
            (2, if all { 2 } else { 1 }),
            "{kind}, all = {all}"
        );
        assert!(
            report.dangling_references.is_empty(),
            "{kind}, all = {all}: {:?}",
            report.dangling_references
        );
        runs.push((package, report));
    }
    runs
}

// CONV-012 (Q-1567): layouts are rooted at the UI table's columns; MAP-725's by-name exception
// `co_hotkey_us.uif`, in no column, is converted too, and is not reported as opened by fixed name.
#[test]
fn conv_012_layouts_are_rooted_at_the_ui_table_and_map_725_exceptions() {
    let columns: Vec<_> = [Column::U32]
        .into_iter()
        .chain(std::iter::repeat_n(Column::String, 225))
        .collect();
    let rows: Vec<Vec<Cell>> = [1_u32, 2]
        .into_iter()
        .map(|nation| {
            std::iter::once(Cell::U32(nation))
                .chain((2..=226).map(|column| {
                    text(if column == 108 {
                        "UI_us\\co_rookietip_us.uif"
                    } else {
                        ""
                    })
                }))
                .collect()
        })
        .collect();
    let ui_table = table(&columns, &rows);
    let (_directory, index) = client(&[
        ("data/uis_us.tbl", &ui_table),
        ("ui_us/co_rookietip_us.uif", LAYOUT),
        ("ui_us/co_orphan_us.uif", LAYOUT),
        ("ui_us/co_hotkey_us.uif", LAYOUT),
    ]);
    let registry = full_client(|registry| crate::layout::register(registry).unwrap());
    let layout = |path: &str| Target::Layout.asset_id(path).unwrap();
    let named = "ui_us/co_rookietip_us.uif";
    let orphan = "ui_us/co_orphan_us.uif";
    let hotkey = "ui_us/co_hotkey_us.uif";
    // `check_kind` counts two layouts; the exception is the third.
    for all in [false, true] {
        let options = RunOptions {
            all,
            ..Default::default()
        };
        let (package, report) = pipeline::run(&index, &registry, None, options, None).unwrap();
        assert!(report.errors.is_empty(), "all = {all}: {:?}", report.errors);
        assert!(package.asset(&layout(named)).is_some(), "all = {all}");
        assert!(package.asset(&layout(hotkey)).is_some(), "all = {all}");
        assert_eq!(package.asset(&layout(orphan)).is_some(), all, "all = {all}");
        assert!(!report.unused_files.contains(named) && !report.unused_files.contains(hotkey));
        assert!(report.unused_files.contains(orphan), "all = {all}");
        assert_eq!(
            report.kinds["uif"].converted,
            if all { 3 } else { 2 },
            "all = {all}"
        );
        assert!(report.opened_by_fixed_name.is_empty());
        assert!(
            report.dangling_references.is_empty(),
            "{:?}",
            report.dangling_references
        );
    }
}

/// One current-layout joint with a two-key position track (51b §2).
fn rig() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(4_i32.to_le_bytes());
    bytes.extend(b"root");
    for value in [0.0_f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend([2_i32, 0].into_iter().flat_map(i32::to_le_bytes));
    for value in [30.0_f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend([0_i32; 4].into_iter().flat_map(i32::to_le_bytes));
    bytes
}

/// A character naming `Demo\Rig.N3Joint` and nothing else (51b §1).
fn character() -> Vec<u8> {
    let string = |bytes: &mut Vec<u8>, text: &str| {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text.as_bytes());
    };
    let integers = |bytes: &mut Vec<u8>, values: &[i32]| {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    };
    let mut bytes = Vec::new();
    string(&mut bytes, "rigid");
    for value in [0.0_f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0] {
        bytes.extend(value.to_le_bytes());
    }
    integers(&mut bytes, &[0, 0, 0, 0, 0]);
    string(&mut bytes, "Demo\\Rig.N3Joint");
    integers(&mut bytes, &[0, 0]);
    string(&mut bytes, "");
    integers(&mut bytes, &[-1, -1, -1, -1]);
    string(&mut bytes, "");
    string(&mut bytes, "");
    bytes
}

// CONV-012 (Q-1567): character files are rooted at the looks tables' column 16 (MAP-327).
#[test]
fn conv_012_characters_are_rooted_at_the_looks_tables() {
    let looks = looks_table(301, &[(16, "Demo\\Named.N3Chr")]);
    let (rig, character) = (rig(), character());
    let (_directory, index) = client(&[
        ("data/npc_looks.tbl", &looks),
        ("demo/rig.n3joint", &rig),
        ("demo/named.n3chr", &character),
        ("demo/orphan.n3chr", &character),
    ]);
    let registry = full_client(|registry| {
        registry.register(crate::character::CharacterFormat).unwrap();
        registry.register(crate::skeleton::SkeletonFormat).unwrap();
        registry.register(crate::looks::LooksFormat).unwrap();
    });
    let id = |path: &str| Target::Character.asset_id(path).unwrap();
    check_kind(
        &index,
        &registry,
        "n3chr",
        ("demo/named.n3chr", id("demo/named.n3chr")),
        ("demo/orphan.n3chr", id("demo/orphan.n3chr")),
    );
}

/// A current-layout terrain of 8 × 8 patches (51c §2): flat, no tiles, no light maps, no water.
fn terrain() -> Vec<u8> {
    const SIDE: usize = 65;
    let mut bytes: Vec<u8> = [0_i32, 0, SIDE as i32]
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect();
    for _ in 0..SIDE * SIDE {
        bytes.extend(0.0_f32.to_le_bytes());
        // Both tile layers empty (`NO_TILE`).
        bytes.extend((1023_u32 << 11 | 1023 << 21).to_le_bytes());
    }
    // Patch bounds, the grass mask and the grass list name.
    bytes.extend(vec![0; 8 * 8 * 8 + SIDE * SIDE + 260]);
    // Tile count, embedded light maps, rivers (unnamed, version -1) and ponds (unnamed, version -1).
    bytes.extend([0_i32, 0, 0, -1, 0, -1].into_iter().flat_map(i32::to_le_bytes));
    bytes
}

// CONV-012 (Q-1567): terrains are rooted at the zone list: the zone-table rows' terrain files (MAP-130).
#[test]
fn conv_012_terrains_are_rooted_at_the_zone_list() {
    let row = ZONE_COLUMNS
        .into_iter()
        .enumerate()
        .map(|(i, column)| match (i, column) {
            (0, _) => Cell::U32(21),
            (1, _) => text("Zones\\Named.gtd "),
            (_, Column::String) => text(""),
            (_, Column::U32) => Cell::U32(0),
            (_, Column::I32) => Cell::I32(0),
            (_, Column::F32) => Cell::F32(0.0),
            _ => unreachable!(),
        })
        .collect();
    let zones = table(&ZONE_COLUMNS, &[row]);
    let terrain = terrain();
    let (_directory, index) = client(&[
        ("data/zones.tbl", &zones),
        ("zones/named.gtd", &terrain),
        ("zones/orphan.gtd", &terrain),
    ]);
    let registry = full_client(|registry| crate::terrain::register(registry).unwrap());
    let id = |path: &str| Target::Terrain.asset_id(path).unwrap();
    check_kind(
        &index,
        &registry,
        "gtd",
        ("zones/named.gtd", id("zones/named.gtd")),
        ("zones/orphan.gtd", id("zones/orphan.gtd")),
    );
}

// CONV-012 (Q-1567): sounds are rooted at the sound table. `Snd\ui_button1.wav`, which the stock client plays by
// path (MAP-171), is converted and reported as opened by fixed name.
#[test]
fn conv_012_sounds_are_rooted_at_the_sound_table_and_fixed_names_are_reported() {
    let sounds = table(
        &[Column::U32, Column::String, Column::I32, Column::I32],
        &[vec![
            Cell::U32(1),
            text("Snd\\Named.wav"),
            Cell::I32(1),
            Cell::I32(0),
        ]],
    );
    let (_directory, index) = client(&[
        ("data/sound.tbl", &sounds),
        ("snd/named.wav", PCM8),
        ("snd/orphan.wav", PCM8),
        ("snd/ui_button1.wav", PCM8),
    ]);
    let registry = full_client(|registry| crate::cli::audio::register_audio(registry).unwrap());
    let id = |path: &str| path.parse::<AssetId>().unwrap();
    for all in [false, true] {
        let options = RunOptions {
            all,
            ..Default::default()
        };
        let (package, report) = pipeline::run(&index, &registry, None, options, None).unwrap();
        assert!(report.errors.is_empty(), "all = {all}: {:?}", report.errors);
        assert!(package.asset(&id("snd/named.wav")).is_some(), "all = {all}");
        assert!(package.asset(&id("snd/ui_button1.wav")).is_some(), "all = {all}");
        assert_eq!(package.asset(&id("snd/orphan.wav")).is_some(), all, "all = {all}");
        assert!(!report.unused_files.contains("snd/named.wav"));
        assert!(!report.unused_files.contains("snd/ui_button1.wav"));
        assert!(report.unused_files.contains("snd/orphan.wav"), "all = {all}");
        assert_eq!(
            report.kinds["audio"].converted,
            if all { 3 } else { 2 },
            "all = {all}"
        );
        assert_eq!(
            report.opened_by_fixed_name,
            BTreeMap::from([("snd/ui_button1.wav".to_owned(), "MAP-171")])
        );
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["opened_by_fixed_name"]["snd/ui_button1.wav"], "MAP-171");
        assert!(
            report.dangling_references.is_empty(),
            "{:?}",
            report.dangling_references
        );
    }
}

/// A bundle (51e §2) of one kind-2 part that converts, with known defects (an unknown flag bit, a tail).
fn bundle() -> Vec<u8> {
    let floats = |bytes: &mut Vec<u8>, values: &[f32]| {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    };
    let mut bytes = 0_i32.to_le_bytes().to_vec();
    floats(&mut bytes, &[12.0, 3.0]);
    bytes.push(1);
    bytes.extend(2_u32.to_le_bytes());
    floats(&mut bytes, &[0.25]);
    bytes.extend([0, 2]);
    floats(&mut bytes, &[11.0]);
    bytes.push(2);
    floats(&mut bytes, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    bytes.push(1);
    floats(&mut bytes, &[10.0, 11.0, 12.0]);
    bytes.extend(1_u32.to_le_bytes());
    floats(&mut bytes, &[16.0]);
    let mut texture = [0; 260];
    texture[..8].copy_from_slice(b"fx/frame");
    bytes.extend(texture);
    bytes.extend(7_u32.to_le_bytes());
    bytes.extend(9_u32.to_le_bytes());
    floats(&mut bytes, &[0.5, 0.75]);
    bytes.extend(0x1fc7_u32.to_le_bytes());
    bytes.extend(1_u32.to_le_bytes());
    floats(&mut bytes, &[2.0, 3.0]);
    bytes.push(1);
    floats(&mut bytes, &[0.5]);
    // A type word without a payload, and a tail.
    bytes.extend(99_u32.to_le_bytes());
    bytes.extend([0; 6 * 4]);
    bytes.extend(b"synthetic tail");
    bytes
}

/// An effect plug (51e §3.2) hanging `Fx\Sample.fxb` on joint 9.
fn plug() -> Vec<u8> {
    let mut bytes = vec![0; 4];
    bytes.extend(1_i32.to_le_bytes());
    bytes.extend([0; 4]);
    let path = "Fx\\Sample.fxb";
    bytes.extend((path.len() as u32).to_le_bytes());
    bytes.extend(path.as_bytes());
    bytes.extend(9_i32.to_le_bytes());
    for value in [1.0_f32, 2.0, 3.0, 3.0, 2.0, 1.0, 0.5] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend((-1_i32).to_le_bytes());
    bytes
}

// CONV-012 (Q-1567): effect plugs are rooted at the looks tables' column 17 (MAP-327 `effect_plug`).
#[test]
fn conv_012_effect_plugs_are_rooted_at_the_looks_tables() {
    let looks = looks_table(301, &[(17, "Chr\\Named.n3fxplug")]);
    let (bundle, plug) = (bundle(), plug());
    let (_directory, index) = client(&[
        ("data/npc_looks.tbl", &looks),
        ("fx/sample.fxb", &bundle),
        ("chr/named.n3fxplug", &plug),
        ("chr/orphan.n3fxplug", &plug),
    ]);
    let registry = full_client(|registry| {
        crate::effect::register(registry).unwrap();
        registry.register(crate::looks::LooksFormat).unwrap();
    });
    let id = |path: &str| Target::EffectPlug.asset_id(path).unwrap();
    check_kind(
        &index,
        &registry,
        "n3fxplug",
        ("chr/named.n3fxplug", id("chr/named.n3fxplug")),
        ("chr/orphan.n3fxplug", id("chr/orphan.n3fxplug")),
    );
}

// CONV-012 (Q-1567): the check maps an unused stock file of a table-rooted kind to its asset ID, so a converted
// file naming the asset reports it as a dangling reference with its source.
#[test]
fn conv_012_check_follows_the_table_rooted_kinds() {
    let (_directory, index) = client(&[("snd/orphan.wav", PCM8), ("ui_us/co_orphan_us.uif", LAYOUT)]);
    let registry = full_client(|registry| {
        crate::cli::audio::register_audio(registry).unwrap();
        crate::layout::register(registry).unwrap();
    });
    let (mut package, mut report) =
        pipeline::run(&index, &registry, None, RunOptions::default(), None).unwrap();
    assert!(report.dangling_references.is_empty());
    let mut row = toml::Table::new();
    row.insert("sound".into(), "snd/orphan.opus".into());
    row.insert("layout".into(), "ui_us/co_orphan_us.cslayout".into());
    let source = toml::Table::from_iter([("row".to_owned(), toml::Value::Array(vec![row.into()]))]);
    package
        .add(vec![
            crate::asset::ValidatedAsset::toml(
                "tables/demo.toml",
                cs_pack_core::AssetKind::Table,
                cs_pack_core::Role::Client,
                &source,
            )
            .unwrap(),
        ])
        .unwrap();
    super::check(&package, &super::Lookups::default(), &mut report);
    let dangling: Vec<_> = report
        .dangling_references
        .iter()
        .map(|entry| (entry.asset.as_str(), entry.source.as_deref()))
        .collect();
    assert_eq!(
        dangling,
        [
            ("snd/orphan.opus", Some("snd/orphan.wav")),
            ("ui_us/co_orphan_us.cslayout", Some("ui_us/co_orphan_us.uif")),
        ]
    );
}
