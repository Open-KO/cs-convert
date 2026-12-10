use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use cs_convert::{
    asset::Target,
    index::ClientIndex,
    verify::{
        dressing::{StockItems, appearance_part, available, model_path},
        load_item_profile,
    },
};
use cs_formats::{
    character::descriptor,
    table::{KeyRef, ScalarType, Table, Value as Cell},
};
use cs_pack_core::{BlobStore, Limits, PackageManifest};
use cs_profile::{
    MemorySource, Profile,
    engine::{self, items::CombineMode},
};
use cs_script::CompiledTables;
use cs_world::{
    items::{ItemAudience, ItemCatalog, ItemValue},
    looks::LooksTable,
};
use ko_formats::{
    tables::items::{ItemBase, ItemExtensionTable, VARIANT_DIVISOR},
    tbl::{Cell as StockCell, Table as StockTable},
    text::decode_cp949,
};
use serde_json::Value;

const PLAYER: &str = "data/upc_defaultlooks.tbl";
const NPC: &str = "data/npc_looks.tbl";
const SLOTS: [&str; 10] = [
    "upper", "lower", "face", "hands", "feet", "hair", "extra1", "extra2", "extra3", "extra4",
];
const REQUIREMENTS: [(&str, &str); 5] = [
    ("str", "req_str"),
    ("sta", "req_sta"),
    ("dex", "req_dex"),
    ("int", "req_int"),
    ("cha", "req_cha"),
];

pub(super) fn t_kop_02_t_kop_15_map_330_map_332_map_335(
    client: &Path,
    package: &Path,
    store: &Path,
    report: &Value,
    profile: &Profile,
    looks: &LooksTable,
) {
    let package = &package.canonicalize().unwrap();
    let manifest_hash = fs::read_to_string(store.join(concat!(
        "packages/ko1534.base/",
        env!("CARGO_PKG_VERSION"),
        ".manifest"
    )))
    .unwrap()
    .trim()
    .parse()
    .unwrap();
    let store = BlobStore::new(store, Limits::default());
    let manifest = PackageManifest::read(&store, manifest_hash).unwrap();
    let index = ClientIndex::build(client).unwrap();
    let released = released_items(&store, &manifest);
    let constants = "ko/constants";
    let constants_id = cs_profile::compiled_table_id(constants);
    let constants_asset = manifest
        .assets()
        .iter()
        .find(|asset| asset.id.as_str() == constants_id)
        .unwrap();
    let compiled = Table::from_bytes(&store.read_asset(constants_asset).unwrap()).unwrap();
    let items = load_item_profile(&released, CompiledTables::new().with(constants, compiled)).unwrap();
    assert!(!items.profile().rule_bindings().is_empty());
    assert_eq!(items.variant_divisor(), VARIANT_DIVISOR);
    assert!(items.missing_variant_uses_base());
    assert_eq!(
        items.profile().str(engine::items::START_EQUIPMENT),
        Some("none"),
        "KOP-104 (Q-1126): new characters start with nothing"
    );
    assert_eq!(items.requirements().len(), REQUIREMENTS.len());
    for (stat, column) in REQUIREMENTS {
        assert_eq!(items.requirements()[stat], column, "KOP-102 stat column");
        assert_eq!(
            items.combine_mode(column),
            Some(CombineMode::AddIfBase),
            "KOP-102 combine mode"
        );
    }
    assert_eq!(items.wear_overlays().len(), 2, "MAP-347 wear overlays");
    for (overlay, threshold) in items.wear_overlays().iter().zip([0.3, 0.7]) {
        assert_eq!(overlay.at_most, threshold, "MAP-347 wear threshold");
        assert!(
            manifest
                .assets()
                .iter()
                .any(|asset| asset.id.as_str() == overlay.texture),
            "MAP-347 released texture"
        );
    }
    assert!(!package.join("items/options.toml").exists());
    let catalog = ItemCatalog::open(items, &released, ItemAudience::Client).unwrap();

    raw_tables(&index, package, &store, &manifest, profile, report);
    assert_eq!(catalog.slots().iter().count(), 19, "T-KOP-15 slot table load");
    let stocks = Stocks {
        items: StockItems::read(&index).unwrap(),
        player: StockTable::read(index.open(PLAYER).unwrap()).unwrap(),
        npc: StockTable::read(index.open(NPC).unwrap()).unwrap(),
    };
    check_models(&index, package, &catalog, &stocks, report);
    map_331_combined_values(&catalog, &stocks);
    check_copied_sets(&stocks, report);
    check_looks_sources(package, looks, &stocks);
}

fn released_items(store: &BlobStore, manifest: &PackageManifest) -> MemorySource {
    let mut source = MemorySource::new().with_deferred_references();
    for asset in manifest.assets().iter().filter(|asset| {
        let id = asset.id.as_str();
        id.starts_with(cs_profile::PROFILE_PREFIX)
            || matches!(
                id,
                "tables/items.cstbl"
                    | "tables/item_variants.cstbl"
                    | "tables/item_looks.cstbl"
                    | "tables/equipment_slots.cstbl"
                    | "tables/effects.cstbl"
            )
    }) {
        source.insert(asset.id.as_str(), store.read_asset(asset).unwrap());
    }
    source
}

fn raw_tables(
    index: &ClientIndex,
    package: &Path,
    store: &BlobStore,
    manifest: &PackageManifest,
    profile: &Profile,
    report: &Value,
) {
    let read = |name: &str| {
        let id = cs_profile::compiled_table_id(name);
        let asset = manifest
            .assets()
            .iter()
            .find(|asset| asset.id.as_str() == id)
            .unwrap();
        Table::from_bytes(&store.read_asset(asset).unwrap()).unwrap()
    };
    let raw = report["raw_tables"].as_object().unwrap();
    let tables: BTreeMap<_, _> = raw
        .iter()
        .map(|(name, entry)| {
            let name = name.as_str();
            assert!(name.starts_with("ko/"));
            assert!(entry.get("table").is_none());
            assert!(package.join(format!("tables/{name}.toml")).is_file());
            assert!(package.join(cs_profile::schema_file_id(name)).is_file());
            assert!(
                profile
                    .manifest()
                    .unwrap()
                    .parts
                    .tables
                    .iter()
                    .any(|part| part == name)
            );
            let table = read(name);
            assert_eq!(profile.tables().schema(name).unwrap().hash(), table.schema_hash());
            (name, table)
        })
        .collect();
    let mut files = 0;
    for input in index.files().filter(|file| {
        let name = file.key();
        name.starts_with("data/")
            && name.ends_with(".tbl")
            && !matches!(
                name,
                "data/help_us.tbl"
                    | "data/cml.tbl"
                    | "data/mon.tbl"
                    | "data/quest_helper.tbl"
                    | "data/quest_npc_desc.tbl"
                    | "data/skill_magic_5.tbl"
                    | "data/slander_us.tbl" // 51g §3 is a word-filter list.
            )
    }) {
        let path = input.key();
        let stem = path.trim_start_matches("data/").trim_end_matches(".tbl");
        let name = stem.strip_suffix("_us").unwrap_or(stem);
        let stock = StockTable::read(index.open(path).unwrap()).unwrap();
        files += 1;
        assert_eq!(stock.duplicate_rows, 0, "T-KOP-02 stock source duplicates");
        if let Some(ext) = name.strip_prefix("item_ext_") {
            let ext: u64 = ext.parse().unwrap();
            let table = &tables["ko/item_ext"];
            assert_eq!(raw["ko/item_ext"]["files"], 43);
            let emitted: BTreeSet<_> = table
                .rows()
                .filter_map(|row| {
                    let KeyRef::U64(key) = row.key() else { return None };
                    (key >> 32 == ext).then_some(key as u32)
                })
                .collect();
            assert!(
                stock.rows.keys().copied().eq(emitted),
                "T-KOP-02 combined extension keys"
            );
        } else {
            let table = &tables[format!("ko/{name}").as_str()];
            assert_eq!(stock.rows.len(), table.len(), "T-KOP-02 row count for {name}");
            assert!(
                stock.rows.keys().all(|key| table.get(*key).is_some()),
                "T-KOP-02 raw keys"
            );
        }
    }
    assert_eq!((files, tables.len()), (94, 52), "T-KOP-02 table coverage");
    for (name, table) in &tables {
        for col in table.schema().columns() {
            let ScalarType::Ref { table: target, .. } = col.ty.item() else {
                continue;
            };
            let source_col = col.name.strip_suffix("_ref").unwrap();
            let unresolved: BTreeSet<_> = raw[*name]["unresolved"][source_col]
                .as_array()
                .into_iter()
                .flatten()
                .map(|entry| entry["row"].as_u64().unwrap())
                .collect();
            for row in table.rows() {
                if let Some(Cell::UInt(key)) = row.get(&col.name) {
                    assert!(
                        tables[target.as_str()].get(u32::try_from(key).unwrap()).is_some(),
                        "T-KOP-02 reference resolves"
                    );
                    continue;
                }
                if matches!(row.get(source_col), Some(Cell::UInt(1..) | Cell::Int(1..))) {
                    let key = match row.key() {
                        KeyRef::U32(key) => u64::from(key),
                        KeyRef::U64(key) => key,
                        _ => panic!("T-KOP-02 raw key type"),
                    };
                    assert!(
                        unresolved.contains(&key),
                        "T-KOP-02 unresolved reference is reported"
                    );
                }
            }
        }
    }
    for name in ["ko/exchange_quest", "ko/quest_content"] {
        assert_eq!(raw[name]["unused_table"], true);
    }
    println!(
        "T-KOP-02 passed for {files} inputs and {} raw tables",
        tables.len()
    );
}

struct Stocks {
    items: StockItems,
    player: StockTable,
    npc: StockTable,
}

fn check_models(index: &ClientIndex, package: &Path, catalog: &ItemCatalog, stocks: &Stocks, report: &Value) {
    let mut checked = 0;
    let bodies: BTreeSet<_> = stocks
        .player
        .rows
        .keys()
        .map(|&id| if id == 5 { 4 } else { id })
        .collect();
    // MAP-341 (Q-1572): the item kinds (number ÷ 1,000,000) each robe model serves.
    let mut robe_kinds: BTreeMap<_, BTreeSet<u32>> = BTreeMap::new();
    for base in stocks
        .items
        .base
        .kept_rows()
        .filter(|base| base.wear_position == 5 && base.robe == 1)
    {
        if let Some(model) = catalog.resolve(base.item_id).unwrap().model() {
            robe_kinds
                .entry(model)
                .or_default()
                .insert(base.item_id / 1_000_000);
        }
    }
    let mut targets = BTreeMap::new();
    for base in stocks.items.base.kept_rows() {
        let ids: BTreeSet<_> = stocks
            .items
            .variants
            .get(usize::from(base.extension_table))
            .into_iter()
            .flat_map(|table| &table.rows)
            .filter(|row| row.extension_id < VARIANT_DIVISOR)
            .map(|row| base.item_id + row.extension_id)
            .chain([base.item_id])
            .collect();
        if usize::from(base.extension_table) < stocks.items.variants.len()
            && let Some(missing) = (0..VARIANT_DIVISOR)
                .map(|offset| base.item_id + offset)
                .find(|id| !ids.contains(id))
        {
            let view = catalog.resolve(missing).unwrap();
            assert!(
                view.variant().is_none() && matches!(view.get("icon"), Some(ItemValue::Null)),
                "MAP-320 a missing extension keeps the base without an icon"
            );
        }
        for id in ids {
            let view = catalog.resolve(id).unwrap();
            let (_, variant) = stocks.items.resolve(id).unwrap();
            assert_eq!(view.base(), base.item_id, "MAP-330 client base resolution");
            assert_eq!(
                view.variant(),
                variant.map(|row| row.extension_id),
                "MAP-330 client variant resolution"
            );
            for (i, (_, column)) in REQUIREMENTS.iter().enumerate() {
                let base = i16::from(base.required_stats[i]);
                let expected = if base == 0 {
                    0
                } else {
                    base.saturating_add(variant.map_or(0, |row| row.required_stats[i]))
                };
                assert_eq!(
                    view.get(column),
                    Some(ItemValue::Int(i64::from(expected))),
                    "KOP-102 requirement"
                );
            }
            if base.wear_position > 9 {
                continue;
            }
            let hand = base.wear_position <= 4;
            let target = if hand { Target::Plug } else { Target::Part };
            for &body in &bodies {
                let expected = model_path(base, variant, body).and_then(|path| {
                    targets
                        .entry(path.clone())
                        .or_insert_with(|| {
                            let converted = available(package, target, &path);
                            assert_eq!(
                                index.lookup(&path).is_some(),
                                converted.is_some(),
                                "MAP-332 existing stock model asset is converted"
                            );
                            converted
                        })
                        .clone()
                });
                let look = view
                    .model()
                    .and_then(|model| catalog.item_look(model, u16::try_from(body).unwrap()));
                let actual = look
                    .as_ref()
                    .and_then(|look| if hand { look.plug } else { look.part });
                assert!(actual == expected.as_deref(), "MAP-332 stock model mapping");
                if let Some(look) = look {
                    // MAP-341 (Q-1572): no robe on body 4 hides, nor on bodies 12 and 13 one whose model serves
                    // only the exempt item kinds.
                    let exempt_only =
                        view.model()
                            .and_then(|model| robe_kinds.get(&model))
                            .is_some_and(|kinds| {
                                kinds
                                    .iter()
                                    .all(|kind| [266, 276, 567, 577, 967, 969].contains(kind))
                            });
                    let robe = base.wear_position == 5 && base.robe == 1;
                    assert_eq!(
                        look.hides.iter().any(|slot| slot == "lower"),
                        robe && body != 4 && !(matches!(body, 12 | 13) && exempt_only),
                        "MAP-341 robe hides"
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(
        report["items"]["base_rows"],
        stocks.items.base.kept_rows().count()
    );
    assert_eq!(
        report["items"]["variant_rows_read"],
        stocks
            .items
            .variants
            .iter()
            .map(ItemExtensionTable::rows_read)
            .sum::<usize>()
    );
    println!(
        "T-KOP-15 load, MAP-330 client model pairs and MAP-332 passed across {checked} model/body selections"
    );
}

fn check_copied_sets(stocks: &Stocks, report: &Value) {
    let sets: BTreeSet<_> = stocks
        .items
        .base
        .kept_rows()
        .filter(|row| (5..=9).contains(&row.wear_position))
        .filter_map(ItemBase::variant_set)
        .collect();
    let mut model = 0;
    let mut costume_only = 0;
    for set in sets {
        let rows = || {
            stocks.items.variants[usize::from(set)]
                .rows
                .iter()
                .filter(|row| row.extension_id < VARIANT_DIVISOR)
        };
        if rows().any(|row| row.model_resource != 0) {
            model += 1;
        } else if rows().any(|row| row.variant_kind == 8) {
            costume_only += 1;
        }
    }
    assert_eq!(model + costume_only, 5, "MAP-343 stock copy count");
    assert_eq!(report["items"]["copied_variant_sets"], model + costume_only);
    assert_eq!(report["items"]["copied_sets_with_model_override"], model);
    assert_eq!(report["items"]["copied_sets_for_costumes_only"], costume_only);
    assert_eq!(
        report["items"]["copied_set_causes"].as_array().map(Vec::len),
        Some(model + costume_only),
        "MAP-343 lists each copy and its cause"
    );
    println!("MAP-343 copied sets with non-zero column 6: {model}. Costume-only sets: {costume_only}.");
}

fn stock_text(row: &[StockCell], column: usize) -> std::borrow::Cow<'_, str> {
    decode_cp949(row[column - 1].string_bytes().unwrap()).unwrap()
}

fn check_looks_sources(package: &Path, looks: &LooksTable, stocks: &Stocks) {
    for (table, player) in [(&stocks.player, true), (&stocks.npc, false)] {
        for (&id, row) in &table.rows {
            let Some(look) = looks.get(id) else {
                continue;
            };
            if stock_text(row, 16).is_empty() {
                let asset = fs::read(package.join(look.character)).unwrap();
                let desc = descriptor::parse(&asset).unwrap();
                let skeleton_path = stock_text(row, 3);
                assert!(
                    desc.skeleton == Target::Skeleton.asset_id(&skeleton_path).unwrap().as_str(),
                    "MAP-335 skeleton source"
                );
                assert!(
                    desc.timeline == Target::Timeline.asset_id(&skeleton_path).unwrap().as_str(),
                    "MAP-335 timeline source"
                );
                let clips = available(package, Target::Clips, &stock_text(row, 4))
                    .unwrap_or_else(|| format!("looks/{id}.static.csclips"));
                assert!(desc.clips == clips, "MAP-335 animation source");
                for (i, slot) in SLOTS.iter().enumerate() {
                    let defaults = if player && matches!(*slot, "face" | "hair") {
                        None
                    } else {
                        available(package, Target::Part, &stock_text(row, 5 + i))
                    };
                    assert!(
                        desc.parts.get(*slot) == defaults.as_ref(),
                        "MAP-335 character part source"
                    );
                }
                assert!(
                    desc.collision == available(package, Target::Part, &stock_text(row, 15)),
                    "MAP-335 collision source"
                );
            }
            if player {
                for (column, pattern, max) in [(7, look.face_pattern, 4), (10, look.hair_pattern, 3)] {
                    let stem = stock_text(row, column);
                    if stem.is_empty() {
                        assert!(pattern.is_none(), "MAP-335 null appearance pattern");
                    } else {
                        for i in 0..max {
                            let expected =
                                appearance_part(package, &stem, i).expect("MAP-335 appearance asset");
                            assert!(
                                pattern.unwrap().replace("{nn}", &format!("{i:02}")) == expected,
                                "MAP-335 appearance source"
                            );
                        }
                    }
                }
            }
        }
    }
    println!("MAP-335 checked generated descriptor source links and player patterns");
}

fn number(value: Option<ItemValue<'_>>) -> Option<f64> {
    match value? {
        ItemValue::Int(n) => Some(n as f64),
        ItemValue::UInt(n) => Some(n as f64),
        ItemValue::F32(n) => Some(f64::from(n)),
        ItemValue::F64(n) => Some(n),
        _ => None,
    }
}

/// MAP-331: every (base, variant) pair's combined attack, defence, maximum durability, attack interval (× 100) and
/// price equal 51g §2.6 and §2.7's sums and products, and the name mode follows the variant kind. Only ids and
/// counts are printed.
fn map_331_combined_values(catalog: &ItemCatalog, stocks: &Stocks) {
    let mut mismatches: BTreeMap<&str, (usize, u32)> = BTreeMap::new();
    let mut miss = |field: &'static str, id: u32| {
        let entry = mismatches.entry(field).or_insert((0, id));
        entry.0 += 1;
    };
    let mut checked = 0;
    for base in stocks.items.base.kept_rows() {
        let Some(table) = stocks.items.variants.get(usize::from(base.extension_table)) else {
            continue;
        };
        for variant in table.rows.iter().filter(|row| row.extension_id < VARIANT_DIVISOR) {
            let id = base.item_id + variant.extension_id;
            let Some(view) = catalog.resolve(id) else {
                miss("resolves", id);
                continue;
            };
            let add = |a: i16, b: i16| f64::from(i32::from(a) + i32::from(b));
            for (field, expected) in [
                ("attack", add(base.damage, variant.damage)),
                ("defence", add(base.armour_class, variant.armour_class)),
                ("durability_max", add(base.durability.max(0), variant.durability)),
            ] {
                if number(view.get(field)) != Some(expected) {
                    miss(field, id);
                }
            }
            // MAP-322: the base interval is column 17 ÷ 100 s, clamped to 60 s; ITM-020 multiplies by the percent.
            let centis = f64::from(base.attack_interval.clamp(0, 6000))
                * f64::from(variant.attack_interval_percent)
                / 100.0;
            match number(view.get("attack_interval")) {
                Some(seconds) if (seconds * 100.0 - centis).abs() < 1e-3 => {}
                _ => miss("attack_interval", id),
            }
            let price = (f64::from(base.price.max(0)) * f64::from(variant.price_multiplier)).floor();
            if number(view.get("price")) != Some(price) {
                miss("price", id);
            }
            let replace = matches!(variant.variant_kind, 3 | 4 | 6 | 12);
            let mode = view
                .get("name_mode")
                .and_then(|value| value.as_enum().map(str::to_owned));
            if mode.as_deref() != Some(if replace { "replace" } else { "suffix" }) {
                miss("name_mode", id);
            }
            checked += 1;
        }
    }
    for (field, (count, first)) in &mismatches {
        println!("MAP-331 {field}: {count} pairs differ (first item number {first})");
    }
    assert!(
        mismatches.is_empty(),
        "MAP-331 combined values differ for {} fields",
        mismatches.len()
    );
    println!("PASSED MAP-331 combined values across {checked} base and variant pairs");
}
