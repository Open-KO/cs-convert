use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    io::{self, ErrorKind},
};

use super::*;
use crate::index::{ClientIndex, FileClass, fold};
use ko_formats::tables::items::EXTENSION_TABLES;

#[test]
fn t_conv_02_51a_51f_51g_51h_stock_m4_readers() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED T-CONV-02 stock M4 readers (CS_KO_CLIENT_DIR unset)");
        return;
    };
    let index = ClientIndex::build(Path::new(&client))
        .unwrap_or_else(|error| panic!("stock client index failure ({:?})", error.kind()));
    check_stock_layouts(&index);
    check_stock_scenes(&index);
    check_stock_tables(&index);
}

fn check_stock_layouts(index: &ClientIndex) {
    let mut found = 0;
    let mut exact = 0;
    let mut obsolete = 0;
    let mut omitted_tooltip_tails = 0;
    let mut malformed_labels = 0;
    let mut type_counts = BTreeMap::<i32, usize>::new();
    let mut file_versions = BTreeMap::<i16, usize>::new();
    let mut node_versions = BTreeMap::<i16, usize>::new();
    for key in data_keys(index).filter(|&key| extension(key) == Some("uif")) {
        found += 1;
        let result = index
            .open(key)
            .and_then(|file| Layout::read_as(file, root_kind(key)));
        match result {
            Ok(layout) => {
                exact += 1;
                assert!(key != "chrselect/char_select.uif", "legacy UI parsed as current");
                *file_versions.entry(layout.root.version).or_default() += 1;
                if let Control::Tooltip {
                    omitted_tail: true, ..
                } = layout.root.control
                {
                    omitted_tooltip_tails += 1;
                }
                for node in layout.root.preorder() {
                    assert_eq!(node.version, layout.root.version);
                    malformed_labels += usize::from(matches!(
                        node.control,
                        Control::Text {
                            text_had_errors: true,
                            ..
                        }
                    ));
                    *type_counts.entry(node.control.type_code()).or_default() += 1;
                    *node_versions.entry(node.version).or_default() += 1;
                }
            }
            Err(error) if key == "chrselect/char_select.uif" && error.kind() == ErrorKind::InvalidData => {
                obsolete += 1;
                println!("T-CONV-02 obsolete layout diagnostic: {error}");
            }
            Err(error) => panic!("unexpected layout read failure: {error}"),
        }
    }
    // 51f §1.10 classifies all roots as windows, including the tooltip.
    *type_counts.entry(0).or_default() += type_counts.remove(&10).unwrap_or_default();
    let nodes = type_counts.values().sum::<usize>();
    println!("T-CONV-02 file versions {file_versions:?}; node versions {node_versions:?}");
    println!(
        "T-CONV-02 layouts {found} found, {exact} exact, {obsolete} obsolete, {nodes} nodes: {type_counts:?}"
    );
    println!(
        "T-CONV-02 known UI defects: {obsolete} obsolete layout refused, {omitted_tooltip_tails} omitted tooltip tail defaulted, {malformed_labels} labels with malformed CP949"
    );
    assert_eq!(
        (found, exact, obsolete, nodes, omitted_tooltip_tails),
        (278, 277, 1, 21_595, 1)
    );
    assert_eq!(file_versions, BTreeMap::from([(0, 3), (1, 153), (2, 121)]));
    assert_eq!(
        node_versions,
        BTreeMap::from([(0, 129), (1, 10_029), (2, 11_437)])
    );
    assert_eq!(
        type_counts,
        BTreeMap::from([
            (0, 609),
            (1, 1571),
            (2, 8),
            (3, 82),
            (4, 10_991),
            (5, 60),
            (6, 6470),
            (7, 69),
            (8, 73),
            (9, 1526),
            (14, 124),
            (15, 6),
            (16, 6),
        ])
    );
}

fn check_stock_scenes(index: &ClientIndex) {
    let mut cameras = 0;
    let mut select_cameras = 0;
    let mut legacy_cameras = 0;
    let mut lights = 0;
    let mut select_lights = 0;
    for key in data_keys(index) {
        match extension(key) {
            Some("n3camera") => match index.open(key).and_then(Camera::read) {
                Ok(camera) => {
                    cameras += 1;
                    if key.starts_with("chrselect/data/") {
                        select_cameras += 1;
                        let Some(RotationTrack::LookAt(aim)) = camera.rotation_track else {
                            panic!("expected a look-at track in a select camera");
                        };
                        let eye = camera
                            .eye_track
                            .expect("expected an eye track in a select camera");
                        assert_eq!(eye.keys.len(), aim.keys.len());
                        assert!((1..=180).contains(&eye.keys.len()));
                        assert_eq!((eye.keys_per_second, aim.keys_per_second), (30.0, 30.0));
                    }
                }
                Err(error) if key.starts_with("intro/") && error.kind() == ErrorKind::Unsupported => {
                    legacy_cameras += 1;
                }
                Err(error) => panic!("unexpected camera read failure: {error}"),
            },
            Some("n3light") => {
                stock_read(index, key, Light::read);
                lights += 1;
                select_lights += usize::from(key.starts_with("chrselect/"));
            }
            _ => {}
        }
    }
    println!(
        "T-CONV-02 cameras {cameras} exact, {select_cameras} select paths, {legacy_cameras} legacy declined. Lights {lights} exact, {select_lights} select lights."
    );
    println!("T-CONV-02 stock light inventory matches 51a §6; 51h §13 lists 15 select lights");
    assert_eq!(
        (cameras, select_cameras, legacy_cameras, lights, select_lights),
        (16, 14, 2, 18, 14)
    );
}

fn check_stock_tables(index: &ClientIndex) {
    let ui = stock_read(index, "data/uis_us.tbl", UiTable::read);
    assert_eq!((ui.rows_read(), ui.duplicate_rows, ui.trailing_bytes), (2, 0, 0));
    assert_eq!(ui.rows.iter().map(|row| row.nation).collect::<Vec<_>>(), [1, 2]);
    assert!(ui.rows.iter().all(|row| row.paths.len() == COLUMN_COUNT - 1));
    let missing = ui
        .rows
        .iter()
        .flat_map(|row| &row.paths)
        .filter(|path| {
            !path.is_empty()
                && index
                    .lookup(path)
                    .is_none_or(|file| file.class() != FileClass::Data)
        })
        .map(|path| fold(path))
        .collect::<BTreeSet<_>>();
    assert_eq!(missing.len(), 17);
    let texts = stock_read(index, "data/texts_us.tbl", TextTable::read);
    assert_eq!(
        (texts.rows_read(), texts.duplicate_rows, texts.trailing_bytes),
        (2013, 0, 0)
    );
    assert_eq!(texts.rows.iter().filter(|row| row.text.is_empty()).count(), 20);

    let creation = stock_read(index, "data/newchrvalue.tbl", CreationTable::read);
    assert_eq!(
        (
            creation.rows_read(),
            creation.duplicate_rows,
            creation.trailing_bytes
        ),
        (15, 0, 0)
    );
    // Legal race/class pairs from KOP-071, expressed in profile IDs.
    let expected = [
        (1, 101),
        (2, 102),
        (2, 104),
        (3, 103),
        (4, 103),
        (4, 104),
        (11, 201),
        (12, 201),
        (12, 202),
        (12, 203),
        (12, 204),
        (13, 201),
        (13, 202),
        (13, 203),
        (13, 204),
    ];
    assert!(
        creation
            .rows
            .iter()
            .map(|row| (row.race(), row.class()))
            .eq(expected)
    );

    let items = stock_read(index, "data/item_org_us.tbl", ItemBaseTable::read);
    let mut variants = 0;
    for set in 0..EXTENSION_TABLES {
        let table = stock_read(
            index,
            &format!("data/item_ext_{set}_us.tbl"),
            ItemExtensionTable::read,
        );
        assert_eq!((table.duplicate_rows, table.trailing_bytes), (0, 0));
        variants += table.rows_read();
    }
    let kept = items.kept_rows().count();
    println!(
        "T-CONV-02 tables: {COLUMN_COUNT} UI columns, {} UI rows, {} missing paths, {} text rows, {} creation keys, {} item bases ({kept} kept), {variants} variants.",
        ui.rows_read(),
        missing.len(),
        texts.rows_read(),
        creation.rows_read(),
        items.rows_read()
    );
    assert_eq!((items.duplicate_rows, items.trailing_bytes), (0, 0));
    assert_eq!((items.rows_read(), kept, variants), (1401, 1400, 11_450));
}

fn data_keys(index: &ClientIndex) -> impl Iterator<Item = &str> {
    index
        .files()
        .filter(|file| file.class() == FileClass::Data)
        .map(|file| file.key())
}

fn stock_read<T>(
    index: &ClientIndex,
    key: &str,
    read: impl FnOnce(crate::index::DataFile) -> io::Result<T>,
) -> T {
    index
        .open(key)
        .and_then(read)
        .unwrap_or_else(|error| panic!("stock data read failure: {error}"))
}

const CONTROLS: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/uif_read/controls.uif");
const TOOLTIP: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/uif_read/tooltip.uif");
const CAMERA: &[u8] =
    include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3camera_read/look-at.n3camera");
const QUAT_CAMERA: &[u8] =
    include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3camera_read/quaternion.n3camera");
const LIGHT: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3light_read/spot.n3light");
const UI_TABLE: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/tbl_read/ui.tbl");
const TEXT_TABLE: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/tbl_read/text.tbl");
const CREATION_TABLE: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/tbl_read/creation.tbl");
const BASE_TABLE: &[u8] = include_bytes!("../../../../ko-formats/src/effects/fixtures/item_org_us.tbl");
const EXTENSION_TABLE: &[u8] =
    include_bytes!("../../../../ko-formats/src/effects/fixtures/item_ext_7_us.tbl");

#[test]
fn t_conv_02_conv_002_map_124_m4_inspects_synthetic_reader_fields() {
    let root = tempfile::tempdir().unwrap();
    let dump = |filename, bytes| {
        let (code, output, diagnostic) = inspect_fixture(root.path(), filename, bytes);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&diagnostic));
        serde_json::from_slice::<Value>(&output).unwrap()
    };
    let ui = dump("Synthetic.UIF", CONTROLS);
    assert_eq!(ui["node_count"], 16);
    let root_node = &ui["root"];
    assert_eq!(root_node["region"], json!([-5, 3, 48, 63]));
    assert_eq!(root_node["style"], 0x8000_0000_u32);
    assert_eq!(root_node["open_sound"], "open.wav");
    assert_eq!(root_node["close_sound"], "");
    assert_eq!(root_node["texture_residency"], 2);
    let children = root_node["children"].as_array().unwrap();
    assert_eq!(
        children
            .iter()
            .map(|child| child["type_code"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5, 6, 6, 7, 8, 9, 14, 14, 15]
    );
    assert_eq!(children[1]["tail"]["click_rect"], json!([-3, 2, 20, 40]));
    assert_eq!(children[1]["tail"]["hover_sound"], "hover.wav");
    assert_eq!(children[2]["tail"]["click_sound"], "panel.wav");
    assert_eq!(children[4]["tail"]["texture"], "Art\\Synthetic.dxt");
    assert_eq!(children[4]["tail"]["uv"], json!([-0.5, 0.0, 1.25, 1.0]));
    assert_eq!(children[6]["tail"]["text"], "샘플");
    assert_eq!(children[6]["tail"]["font"]["flags"], 3);
    assert_eq!(children[6]["tail"]["line_spacing"], -2);
    assert_eq!(children[6]["texture_residency"], Value::Null);
    assert_eq!(children[7]["tail"]["line_spacing"], Value::Null);
    assert_eq!(children[7]["tail"]["font"], Value::Null);
    assert_eq!(children[9]["tail"]["typing_sound"], "type.wav");
    assert_eq!(children[10]["tail"]["kind"], 12);
    assert_eq!(children[11]["tail"]["font"]["bold"], -5);
    assert_eq!(children[12]["tail"]["font"], Value::Null);
    assert_eq!(children[13]["children"][0]["type_code"], 16);
    let tooltip = dump("Co_ToolTip_us.uif", TOOLTIP);
    assert_eq!(
        tooltip["root"]["tail"],
        json!({"click_sound": "", "omitted_tail": true})
    );

    let camera = dump("Synthetic.N3CAMERA", CAMERA);
    assert_eq!(camera["eye"], json!([2.0, 3.0, 4.0]));
    assert_eq!(camera["up"], json!([0.0, 1.0, 0.0]));
    assert_eq!(camera["eye_track"]["keys_per_second"], 24.0);
    assert_eq!(camera["rotation_track"]["kind"], "look_at");
    assert_eq!(
        camera["rotation_track"]["track"]["keys"],
        json!([[22.0, 3.0, 4.0]])
    );
    assert_eq!(
        camera["lens"],
        json!({"field_of_view": 1.25, "near_plane": 0.5, "far_plane": 64.0})
    );
    assert_eq!(camera["cached"]["viewport"]["width"], 480);
    assert_eq!(camera["cached"]["frustum"][23], 71.0);
    assert_eq!(camera["fog_enabled"], -1);
    let quaternion = dump("Quaternion.N3CAMERA", QUAT_CAMERA);
    assert_eq!(quaternion["rotation_track"]["kind"], "quaternion");

    let light = dump("Synthetic.N3LIGHT", LIGHT);
    assert_eq!(light["transform"]["position"], json!([2.0, 3.0, 4.0]));
    assert_eq!(light["position"], json!([7.0, 8.0, 9.0]));
    assert_eq!(light["diffuse"], json!([0.25, 0.5, 0.75, 1.0]));
    assert_eq!(light["light_type"], 2);
    assert_eq!(light["attenuation"], json!([1.0, 0.25, 0.125]));
    assert_eq!(light["outer_cone"], 1.0);
    assert_eq!(light["enabled"], -2);
    assert_eq!(light["slot"], 7);

    let ui_paths = dump("UIs_US.TBL", UI_TABLE);
    assert_eq!(ui_paths["columns"], 226);
    assert_eq!(ui_paths["rows"][0]["paths"][0], "Synthetic\\PANEL.UIF");
    assert_eq!(ui_paths["rows"][0]["paths"][224], "");
    let texts = dump("Texts_US.TBL", TEXT_TABLE);
    assert_eq!(texts["rows"][0]["id"], 12);
    assert_eq!(texts["rows"][1]["text"], "Synthetic “label”: %s\nnext");
    let creation = dump("NewChrValue.TBL", CREATION_TABLE);
    assert_eq!(creation["rows"][0]["stats"], json!([31, 32, 33, 34, 35]));
    assert_eq!(creation["rows"][0]["body_items"][9], 3011);
    let bases = dump("Item_Org_US.TBL", BASE_TABLE);
    assert_eq!(bases["columns"], 39);
    assert_eq!(bases["rows"][0]["variant_set"], 7);
    assert_eq!(bases["rows"][0]["required_stats"].as_array().unwrap().len(), 5);
    let variants = dump("Item_Ext_7_US.TBL", EXTENSION_TABLE);
    assert_eq!(variants["columns"], 53);
    assert_eq!(variants["rows"][0]["elemental_damage"], json!([3, 4, 5, 6]));
}

#[test]
fn t_conv_02_arch_121_m4_refuses_truncated_or_unsupported_records() {
    for n in 0..CONTROLS.len() {
        assert!(Layout::from_slice(&CONTROLS[..n]).is_err());
    }
    for n in 0..CAMERA.len() {
        assert!(Camera::from_slice(&CAMERA[..n]).is_err());
    }
    for n in 0..LIGHT.len() {
        assert!(Light::from_slice(&LIGHT[..n]).is_err());
    }
    let mut unsupported_version = TOOLTIP.to_vec();
    unsupported_version[6..8].copy_from_slice(&3_i16.to_le_bytes());
    assert!(Layout::from_slice(&unsupported_version).is_err());
    let mut runtime_icon = CONTROLS.to_vec();
    runtime_icon[8..12].copy_from_slice(&11_i32.to_le_bytes());
    assert!(Layout::from_slice(&runtime_icon).is_err());
    let mut partial_tooltip = TOOLTIP.to_vec();
    partial_tooltip.extend([0; 3]);
    assert!(Layout::from_slice_as(&partial_tooltip, RootKind::Tooltip).is_err());
    let mut full_tooltip = TOOLTIP.to_vec();
    full_tooltip.extend(3_i32.to_le_bytes());
    full_tooltip.extend(b"tap");
    let layout = Layout::from_slice_as(&full_tooltip, RootKind::Tooltip).unwrap();
    assert_eq!(
        layout.root.control,
        Control::Tooltip {
            click_sound: "tap".to_owned(),
            omitted_tail: false
        }
    );
    let mut invalid_slot = LIGHT.to_vec();
    let slot = invalid_slot.len() - 4;
    invalid_slot[slot..].copy_from_slice(&8_i32.to_le_bytes());
    assert!(Light::from_slice(&invalid_slot).is_err());
    assert!(TextTable::from_slice(CREATION_TABLE).is_err());
    assert!(CreationTable::from_slice(TEXT_TABLE).is_err());
    assert!(UiTable::from_slice(TEXT_TABLE).is_err());
    assert!(ItemBaseTable::from_slice(EXTENSION_TABLE).is_err());
    assert!(ItemExtensionTable::from_slice(BASE_TABLE).is_err());
}

fn inspect_fixture(root: &Path, filename: &str, bytes: &[u8]) -> (u8, Vec<u8>, Vec<u8>) {
    let file = root.join(filename);
    std::fs::write(&file, bytes).unwrap();
    let mut output = Vec::new();
    let mut diagnostic = Vec::new();
    let code = crate::cli::run(
        &crate::plugin::Registry::default(),
        ["cs-convert".as_ref(), "inspect".as_ref(), file.as_os_str()],
        &mut output,
        &mut diagnostic,
    );
    (code, output, diagnostic)
}
