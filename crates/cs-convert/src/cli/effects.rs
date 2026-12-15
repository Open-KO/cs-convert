//! Inspection adapters for stock effects (CONV-002).

use std::path::Path;

use ko_formats::{
    effects::{
        Emission, FxBundle, FxPart, FxPlug, FxSlot, FxTable, ItemBaseEffects, ItemExtensionEffects, PartData,
    },
    tbl::Table,
};
use serde_json::{Value, json};

use crate::{index::open_data_file, plugin::FormatResult};

macro_rules! fields {
    ($data:expr; $($field:ident),+ $(,)?) => {{
        let record = $data;
        json!({ $( stringify!($field): record.$field ),+ })
    }};
}

/// `adapted`: the table rewritten into the 1534 layout from another version's (CONV-061, CONV-070), read in place of
/// the file.
pub(super) fn inspect(key: &str, path: &Path, adapted: Option<&[u8]>) -> FormatResult<Option<Value>> {
    let open = || super::open_table(path, adapted);
    let value = match crate::index::extension(key) {
        Some("fxb") => bundle_value(&FxBundle::read(open_data_file(path)?)?),
        Some("n3fxplug") => plug_value(&FxPlug::read(open_data_file(path)?)?),
        Some("tbl") if key == "fx.tbl" => table_value(&FxTable::read(open()?)?),
        Some("tbl") if key == "item_org_us.tbl" => {
            let table = Table::read(open()?)?;
            item_table_value(
                &table,
                ItemBaseEffects::from_table(&table)?.iter().map(
                    |row| fields!(row; item_id, extension_table, item_kind, wear_position, element_effect),
                ),
            )
        }
        Some("tbl") if item_extension_table(key) => {
            let table = Table::read(open()?)?;
            item_table_value(&table, ItemExtensionEffects::from_table(&table)?.iter().map(|row| {
                fields!(row; extension_id, owning_base_item, weapon_effect, variant_kind, elemental_damage)
            }))
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn item_extension_table(key: &str) -> bool {
    let Some(number) = key
        .strip_prefix("item_ext_")
        .and_then(|name| name.strip_suffix("_us.tbl"))
    else {
        return false;
    };
    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
}

fn item_table_value(table: &Table, rows: impl Iterator<Item = Value>) -> Value {
    json!({
        "duplicate_rows": table.duplicate_rows, "trailing_bytes": table.trailing_bytes,
        "rows": rows.collect::<Vec<_>>(),
    })
}

fn part_value(part: &FxPart) -> Value {
    let mut common = fields!(&part.common;
        version, life, velocity, acceleration, spin_rate, on_ground, offset,
        texture_count, frames_per_second, texture_base, alpha_blend, source_blend,
        destination_blend, fade_out, fade_in, render_flags
    );
    common["loaded_life"] = json!(part.common.loaded_life());
    common["blink"] = json!(
        part.common
            .blink
            .as_ref()
            .map(|blink| fields!(blink; hide_time, show_time))
    );
    let (kind, data) = match &part.data {
        PartData::Particle(particle) => {
            let mut data = fields!(particle;
                max_particles, size_min, size_max, particle_life_min, particle_life_max, spawn_box_min,
                spawn_box_max, emit_interval, burst_count, emit_direction, particle_speed,
                particle_acceleration, particle_spin, particle_gravity, colour_keys, texture_spin,
                growth, no_distance_thinning, upright, thin_near, thin_far, later_grid
            );
            data["emission"] = match &particle.emission {
                Emission::None => json!({ "kind": "none" }),
                Emission::Spread { angle } => json!({ "kind": "spread", "angle": angle }),
                Emission::Gather { point } => json!({ "kind": "gather", "point": point }),
            };
            data["emitter_shape"] = json!(
                particle
                    .emitter_shape
                    .as_ref()
                    .map(|shape| fields!(shape; fps, shape))
            );
            ("particle", data)
        }
        PartData::Billboard(billboard) => (
            "billboard",
            fields!(billboard;
                board_count, width, height, loop_frames, camera_pull, upright, grow_rate,
                grow_acceleration, orientation, on_screen, turning, later_grid
            ),
        ),
        PartData::Mesh(mesh) => (
            "mesh",
            fields!(mesh;
                shape, uv_scroll, scroll_u, scroll_v, grow_rate, loop_frames, grow_acceleration,
                shape_fps, base_scale, loop_shape, face_camera, blink_fade
            ),
        ),
        PartData::GroundBoard(board) => (
            "ground_board",
            fields!(board;
                size_x, size_z, grow_x, grow_z, loop_frames, lift, on_objects
            ),
        ),
    };
    json!({
        "type": kind, "type_version": part.type_version, "start_time": part.start_time,
        "common": common, "data": data,
    })
}

pub(crate) fn bundle_value(bundle: &FxBundle) -> Value {
    let mut value = fields!(bundle;
        version, life, speed, depends_on_target_size, static_flag, quake_flag,
        quake_delay, consumed_bytes, trailing_bytes, trailing_non_zero
    );
    value["loaded_life"] = json!(bundle.loaded_life());
    // 51e §1.11: the later bundles' long life, and each unsettled field that holds anything but 0.
    value["long_life"] = json!(bundle.long_life);
    value["unsettled"] = json!(
        bundle
            .unsettled()
            .iter()
            .map(|field| json!({ "part": field.part, "field": field.field }))
            .collect::<Vec<_>>()
    );
    value["slots"] = json!(
        bundle
            .slots
            .iter()
            .map(|slot| match slot {
                FxSlot::Empty => Value::Null,
                FxSlot::Part(part) => part_value(part),
                FxSlot::Unknown(kind) => json!({ "unknown_type": kind }),
            })
            .collect::<Vec<_>>()
    );
    value
}

pub(crate) fn plug_value(plug: &FxPlug) -> Value {
    json!({
        "name": plug.name, "oversized_name": plug.oversized_name,
        "entries": plug.entries.iter().map(|entry| {
            let mut value = fields!(entry; name, oversized_name, bundle, joint, offset, direction, scale);
            value["behaviour"] = json!(entry.behaviour as i32);
            value
        }).collect::<Vec<_>>(),
    })
}

pub(crate) fn table_value(table: &FxTable) -> Value {
    json!({
        "duplicate_rows": table.duplicate_rows, "trailing_bytes": table.trailing_bytes,
        "rows": table.rows.iter().map(|row| {
            let mut value = fields!(row; id, description, bundle, sound_id, area_flag);
            value["bundle_reference"] = json!(row.bundle_reference());
            value
        }).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, env, fs, io};

    use super::*;
    use crate::{
        index::{ClientIndex, FileClass, extension, fold},
        plugin::Registry,
    };

    /// CONV-070: `inspect` reads a later client's base, extension and effect tables in their layouts, named with the
    /// client's tail, and says which layout it read and what it left out; a table in no known layout stops with a
    /// message naming the table and the column that cannot be settled.
    #[test]
    fn conv_070_inspect_reads_later_layouts_and_names_an_unsettled_column() {
        use ko_formats::tbl::{Cell, Column};

        let root = tempfile::tempdir().unwrap();
        let inspect = |name: &str, bytes: &[u8]| {
            let file = root.path().join(name);
            fs::write(&file, bytes).unwrap();
            let mut output = Vec::new();
            let mut diagnostic = Vec::new();
            let code = crate::cli::run(
                &Registry::default(),
                ["cs-convert".as_ref(), "inspect".as_ref(), file.as_os_str()],
                &mut output,
                &mut diagnostic,
            );
            (code, output, String::from_utf8_lossy(&diagnostic).into_owned())
        };
        // Every cell holds its column's number from 1; the key is 1000.
        let table = |layout: &str| {
            let columns = crate::studio::expand::layout(layout).unwrap();
            let row = columns
                .iter()
                .enumerate()
                .map(|(index, column)| {
                    let number = index + 1;
                    match column {
                        Column::U32 if index == 0 => Cell::U32(1000),
                        Column::U32 => Cell::U32(number as u32),
                        Column::I32 => Cell::I32(number as i32),
                        Column::I16 => Cell::I16(number as i16),
                        Column::U8 => Cell::U8(number as u8),
                        Column::I8 => Cell::I8(number as i8),
                        Column::String => Cell::String(format!("c{number}").into_bytes()),
                        other => panic!("{other:?}"),
                    }
                })
                .collect();
            crate::test_support::later_tbl(&columns, &[row])
        };
        let base_2613 = "u32 u8 s s u32 u8 4×u32 5×u8 5×i16 i32 i32 i16 u8 u32 u32 i8 i8 9×u8 i32 i16 u32 u8";
        let bytes = table(base_2613);
        let (code, output, diagnostic) = inspect("Item_Org_st.tbl", &bytes);
        assert_eq!(code, 0, "{diagnostic}");
        let base: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(base["rows"][0]["item_kind"], 11);
        assert_eq!(base["rows"][0]["wear_position"], 13);
        assert_eq!(base["rows"][0]["element_effect"], 26);
        assert_eq!(base["layout"]["version"], "2613");
        assert_eq!(base["layout"]["columns_absent"], json!([4, 27, 28, 39]));
        assert_eq!(base["layout"]["columns_left_out"], json!([4, 27, 28, 39, 41]));
        assert_eq!(base["layout"]["columns_named"], json!({"skeletal_plug": 40}));

        let bytes = table("u32 s u32 s u32 u32 u32 u8 14×i16 9×u8 13×i16 u32 u32 8×i16 u8 i16");
        let (code, output, diagnostic) = inspect("Item_Ext_44_us.tbl", &bytes);
        assert_eq!(code, 0, "{diagnostic}");
        let ext: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(ext["rows"][0]["weapon_effect"], 5);
        assert_eq!(ext["rows"][0]["elemental_damage"], json!([23, 24, 25, 26]));
        assert_eq!(ext["layout"]["columns_left_out"], json!([4, 17, 31, 55, 56]));

        let bytes = table("u32 s s u32 u8 u8");
        let (code, output, diagnostic) = inspect("fx.tbl", &bytes);
        assert_eq!(code, 0, "{diagnostic}");
        let fx: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(fx["rows"][0]["bundle"], "c3");
        assert_eq!(fx["rows"][0]["sound_id"], 4);

        // One column more than any known layout: the table and that column are named.
        let bytes = table(&format!("{base_2613} u8"));
        let (code, output, diagnostic) = inspect("Item_Org_us.tbl", &bytes);
        assert_ne!(code, 0);
        assert!(output.is_empty());
        assert!(
            diagnostic.contains("CONV-070: data/item_org_us.tbl: column 42 (type 2) cannot be settled"),
            "{diagnostic}"
        );
    }

    #[test]
    fn conv_002_inspects_stock_effect_layouts() {
        let root = tempfile::tempdir().unwrap();
        let dump = |name, bytes: &[u8]| -> Value {
            let file = root.path().join(name);
            fs::write(&file, bytes).unwrap();
            let mut output = Vec::new();
            let mut diagnostic = Vec::new();
            assert_eq!(
                crate::cli::run(
                    &Registry::default(),
                    ["cs-convert".as_ref(), "inspect".as_ref(), file.as_os_str()],
                    &mut output,
                    &mut diagnostic,
                ),
                0,
                "{}",
                String::from_utf8_lossy(&diagnostic),
            );
            serde_json::from_slice(&output).unwrap()
        };
        let bundle = dump(
            "Synthetic.FXB",
            include_bytes!("../../../ko-formats/fuzz/seed_corpus/fxb_read/v3-parts.fxb"),
        );
        assert_eq!(bundle["trailing_bytes"], b"synthetic tail".len());
        assert_eq!(bundle["slots"][0]["unknown_type"], -12);
        assert_eq!(
            bundle["slots"][1]["data"]["emission"]["point"],
            json!([1.0, 2.0, 3.0])
        );
        assert_eq!(bundle["slots"][3]["data"]["shape"], "Fx/Shapes/Mesh.N3Shape");

        let plug = dump(
            "Synthetic.N3FXPLUG",
            include_bytes!("../../../ko-formats/fuzz/seed_corpus/n3fxplug_read/named.n3fxplug"),
        );
        assert_eq!(plug["entries"][0]["bundle"], "Fx\\Sample.FXB");
        assert_eq!(plug["entries"][2]["behaviour"], 2);

        let fx = dump(
            "FX.TBL",
            include_bytes!("../../../ko-formats/src/effects/fixtures/fx.tbl"),
        );
        assert_eq!(fx["rows"][0]["description"], "효과");
        assert_eq!(fx["rows"][0]["sound_id"], -7);
        assert_eq!(fx["rows"][0]["bundle"], "FX/Sample.FXB ");
        assert_eq!(fx["rows"][0]["bundle_reference"], "FX/Sample.FXB");
        assert_eq!(fx["rows"][1]["bundle_reference"], Value::Null);
        assert_eq!(fx["rows"][2]["bundle_reference"], Value::Null);

        let base = dump(
            "Item_Org_us.tbl",
            include_bytes!("../../../ko-formats/src/effects/fixtures/item_org_us.tbl"),
        );
        assert_eq!(base["rows"][0]["item_kind"], 110);
        assert_eq!(base["rows"][0]["extension_table"], 7);
        assert_eq!(base["rows"][0]["element_effect"], 9_876_000);
        let ext = dump(
            "Item_Ext_7_us.tbl",
            include_bytes!("../../../ko-formats/src/effects/fixtures/item_ext_7_us.tbl"),
        );
        assert_eq!(ext["rows"][0]["owning_base_item"], 81_000);
        assert_eq!(ext["rows"][0]["weapon_effect"], 5678);
        assert_eq!(ext["rows"][0]["elemental_damage"], json!([3, 4, 5, 6]));
    }

    #[derive(Debug, Default)]
    struct Inventory {
        bundles: usize,
        bundles_parsed: usize,
        exact_bundles: usize,
        bundle_tail_bytes: Vec<usize>,
        slot_tables: [usize; 4],
        parts: [usize; 4],
        unknown_slots: usize,
        missing_frames: BTreeSet<String>,
        mesh_shapes: BTreeSet<String>,
        missing_shapes: BTreeSet<String>,
        plugs: usize,
        exact_plugs: usize,
        plug_entries: usize,
        missing_plug_bundles: usize,
    }

    #[test]
    fn t_conv_02_51e_51g_stock_effect_readers() {
        let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
            println!("SKIPPED T-CONV-02 51e/51g stock effect verification (CS_KO_CLIENT_DIR unset)");
            return;
        };
        let index = ClientIndex::build(Path::new(&client))
            .unwrap_or_else(|error| panic!("stock client index failure ({:?})", error.kind()));
        let mut counts = Inventory::default();
        let mut item_extensions = 0;
        let mut item_extension_rows = 0;
        for file in index.files().filter(|file| file.class() == FileClass::Data) {
            let key = file.key();
            match extension(key) {
                Some("fxb") if key.starts_with("fx/") => {
                    counts.bundles += 1;
                    match index.open(key).and_then(FxBundle::read) {
                        Ok(bundle) => counts.bundle(&index, &bundle),
                        Err(error) => eprintln!("bundle read failure ({:?})", error.kind()),
                    }
                }
                Some("n3fxplug") if key.starts_with("chr/") => {
                    counts.plugs += 1;
                    match index.open(key).and_then(FxPlug::read) {
                        Ok(plug) => {
                            counts.exact_plugs += 1;
                            counts.plug_entries += plug.entries.len();
                            counts.missing_plug_bundles += plug
                                .entries
                                .iter()
                                .filter(|entry| !has_file(&index, &entry.bundle, "fxb"))
                                .count();
                        }
                        Err(error) => eprintln!("plug read failure ({:?})", error.kind()),
                    }
                }
                Some("tbl") if key.strip_prefix("data/").is_some_and(item_extension_table) => {
                    item_extensions += 1;
                    let table = stock_table(&index, key, Table::read);
                    item_extension_rows += ItemExtensionEffects::from_table(&table)
                        .expect("project stock item extension columns")
                        .len();
                }
                _ => {}
            }
        }
        let fx = stock_table(&index, "data/fx.tbl", FxTable::read);
        let items = stock_table(&index, "data/item_org_us.tbl", Table::read);
        let item_rows = ItemBaseEffects::from_table(&items)
            .expect("project stock item base columns")
            .len();
        let descriptions_empty = fx.rows.iter().filter(|row| row.description.is_empty()).count();
        let area_flags = fx.rows.iter().filter(|row| row.area_flag == 1).count();
        let unusable_references = fx
            .rows
            .iter()
            .filter(|row| row.bundle_reference().is_none())
            .count();
        let missing_table_bundles = fx
            .rows
            .iter()
            .filter_map(|row| row.bundle_reference())
            .filter(|reference| !has_file(&index, reference, "fxb"))
            .count();

        println!(
            "T-CONV-02 51e bundles found {}, parsed {}, exact {}, tails {:?} bytes, unknown slots {}",
            counts.bundles,
            counts.bundles_parsed,
            counts.exact_bundles,
            counts.bundle_tail_bytes,
            counts.unknown_slots,
        );
        println!(
            "Slot tables (v3 full, v1 short, v2 short, v2 full) {:?}. Parts (particle, billboard, mesh, ground) {:?}.",
            counts.slot_tables, counts.parts,
        );
        println!(
            "Distinct mesh shapes {}, missing shape references {}, missing texture frames {}. Plugs found {}, exact {}, entries {}, missing bundles {}.",
            counts.mesh_shapes.len(),
            counts.missing_shapes.len(),
            counts.missing_frames.len(),
            counts.plugs,
            counts.exact_plugs,
            counts.plug_entries,
            counts.missing_plug_bundles,
        );
        println!(
            "51g effect rows {}, empty descriptions {}, area flags {}, unusable bundle references {}, missing bundle rows {}. Item base rows {item_rows}, extension tables {item_extensions}, extension rows {item_extension_rows}.",
            fx.rows.len(),
            descriptions_empty,
            area_flags,
            unusable_references,
            missing_table_bundles,
        );

        assert_eq!(
            (counts.bundles, counts.bundles_parsed, counts.exact_bundles),
            (541, 541, 540)
        );
        assert_eq!(counts.bundle_tail_bytes, [4480]);
        assert_eq!(counts.unknown_slots, 4);
        assert_eq!(counts.slot_tables, [310, 117, 113, 1]);
        assert_eq!(counts.parts.iter().sum::<usize>(), 1330);
        assert_eq!(counts.parts, [434, 426, 382, 88]);
        assert_eq!(counts.mesh_shapes.len(), 248);
        assert_eq!(counts.missing_shapes.len(), 0);
        assert_eq!(counts.missing_frames.len(), 18);
        assert_eq!(
            (counts.plugs, counts.exact_plugs, counts.plug_entries),
            (48, 48, 133)
        );
        assert_eq!(counts.missing_plug_bundles, 0);
        assert_eq!((fx.rows.len(), descriptions_empty, area_flags), (558, 248, 13));
        assert_eq!(unusable_references, 1);
        assert_eq!(
            (item_rows, item_extensions, item_extension_rows),
            (1401, 43, 11_450)
        );
    }

    fn stock_table<T>(
        index: &ClientIndex,
        key: &str,
        read: impl FnOnce(crate::index::DataFile) -> io::Result<T>,
    ) -> T {
        let result = index.open(key).and_then(read);
        result.unwrap_or_else(|error| panic!("stock table read failure ({:?})", error.kind()))
    }

    fn has_file(index: &ClientIndex, reference: &str, kind: &str) -> bool {
        let key = fold(reference);
        extension(&key) == Some(kind)
            && index
                .lookup(&key)
                .is_some_and(|file| file.class() == FileClass::Data)
    }

    impl Inventory {
        fn bundle(&mut self, index: &ClientIndex, bundle: &FxBundle) {
            self.bundles_parsed += 1;
            if bundle.trailing_bytes == 0 {
                self.exact_bundles += 1;
            } else {
                self.bundle_tail_bytes.push(bundle.trailing_bytes);
            }
            match (bundle.version, bundle.slots.len()) {
                (3, 26) => self.slot_tables[0] += 1,
                (1, 16) => self.slot_tables[1] += 1,
                (2, 16) => self.slot_tables[2] += 1,
                (2, 26) => self.slot_tables[3] += 1,
                _ => {}
            }
            self.unknown_slots += bundle
                .slots
                .iter()
                .filter(|slot| matches!(slot, FxSlot::Unknown(_)))
                .count();
            for part in bundle.parts() {
                match &part.data {
                    PartData::Particle(_) => self.parts[0] += 1,
                    PartData::Billboard(_) => self.parts[1] += 1,
                    PartData::Mesh(mesh) => {
                        self.parts[2] += 1;
                        self.mesh_shapes.insert(fold(&mesh.shape));
                    }
                    PartData::GroundBoard(_) => self.parts[3] += 1,
                }
                if let Some(shape) = part.data.shape_reference()
                    && !has_file(index, shape, "n3shape")
                {
                    self.missing_shapes.insert(fold(shape));
                }
                // The verification inventory supplies an upper bound below the
                // stock loader's limit, so a bad file cannot drive a huge scan.
                assert!(part.common.texture_count <= 20, "unexpected stock frame count");
                for frame in (0..part.common.texture_count).filter_map(|i| part.common.frame_reference(i)) {
                    if !has_file(index, &frame, "dxt") {
                        self.missing_frames.insert(fold(&frame));
                    }
                }
            }
        }
    }
}
