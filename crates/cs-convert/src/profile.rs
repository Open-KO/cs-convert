//! The ko1534 profile manifest and values (KOP-001, KOP-040).

use cs_pack_core::{AssetKind, Role};
use cs_profile::MANIFEST_ID;
use cs_profile::engine::environment::{
    DEFAULT_DAY_LENGTH, DEFAULT_DAY_MAX, DEFAULT_INITIAL, DEFAULT_MONTH_MAX,
};
use serde::Serialize;

pub(crate) mod npc;

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
    writer::Package,
};

mod audio;
pub(crate) mod c7_tables;
pub(crate) mod controls;
pub(crate) mod cursors;
pub(crate) mod effects;
pub(crate) mod fonts;
pub(crate) mod front;
pub(crate) mod helper;
pub(crate) mod item_values;
pub(crate) mod items;
pub(crate) mod older_hud;
pub(crate) mod rules;
pub(crate) mod settings;
pub(crate) mod skill_tables;
pub(crate) mod skills;
mod stats;
pub(crate) mod war_zones;

/// CONV-072 (Q-2300): the steps of a whole client's conversion that read the window registry and skip themselves
/// without one, as the report names them.
pub(crate) const REGISTRY_STEPS: [&str; 4] = [
    "KOP-140: the settings, the in-world options page and the setup window",
    "KOP-090: the controls and key bindings",
    "MAP-411: the shop window titles",
    "the helper's window values and the sale board check",
];

/// The same, for the steps a server export adds.
pub(crate) const SERVER_REGISTRY_STEPS: [&str; 2] = [
    "the server profile's layout ID checks",
    "the clan windows' report",
];

/// Q-2025: whether the pinned engine's `repair_price` is signed, which it is from the change whose `items` declare
/// `server_durability` (Q-2024).
pub(crate) fn signed_repair_declared() -> FormatResult<bool> {
    Ok(cs_profile::engine::engine_tables()?
        .get("items")
        .is_some_and(|items| items.column("server_durability").is_some()))
}

#[cfg(test)]
mod tooltip_tests;

pub(crate) const PART_SLOTS: [&str; 10] = [
    "upper", "lower", FACE_SLOT, "hands", "feet", HAIR_SLOT, "extra1", "extra2", "extra3", "extra4",
];
pub(crate) const FACE_SLOT: &str = "face";
pub(crate) const HAIR_SLOT: &str = "hair";
pub(crate) const BIRD_SOUND: u32 = 1000;

#[derive(Serialize)]
struct Manifest<'a> {
    name: &'static str,
    version: &'static str,
    profile_api: String,
    parts: Parts<'a>,
}

#[derive(Serialize)]
struct Parts<'a> {
    values: Vec<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tables: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    rules: Vec<&'static str>,
}

#[derive(Serialize)]
struct Looks {
    part_slots: [&'static str; 10],
    face_slot: &'static str,
    hair_slot: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    wear_overlays: Vec<items::Overlay>,
}

#[derive(Serialize)]
struct Render {
    normalize_normals: bool,
    pixel_center_offset: f64,
    alpha_test: &'static str,
    filter: &'static str,
    mip_filter: &'static str,
    lod_bias: f64,
    pass_order: [&'static str; 5],
    transparent_max: u32,
}

#[derive(Serialize)]
struct Sky {
    panel_axis_quirk: bool,
    sun_cull_square: bool,
    star_size: f64,
    cloud_changes: &'static str,
}

#[derive(Serialize)]
struct Cull {
    shape_sphere_scale: &'static str,
}

#[derive(Serialize)]
struct Textures {
    reduce_min_side: u16,
}

#[derive(Serialize)]
struct Time {
    day_length: u32,
    scale: f64,
    day_max: u16,
    month_max: u16,
    initial: u32,
    start: TimeStart,
}

#[derive(Serialize)]
struct TimeStart {
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
}

#[derive(Serialize)]
struct Weather {
    transitions: &'static str,
    time_set_skips: bool,
    schedule_lookup: &'static str,
    fog: bool,
    scope: &'static str,
    timing: &'static str,
}

// KOP-062 (Q-802). Class coefficients are required when building from a server export.
fn check_class_coefficients(package: &Package) -> FormatResult<()> {
    #[derive(serde::Deserialize)]
    struct Rows<T> {
        row: Vec<T>,
    }

    #[derive(serde::Deserialize)]
    struct Class {
        id: u16,
    }

    #[derive(serde::Deserialize)]
    struct Coefficient {
        class: u16,
    }

    let Some(classes) = package.asset(&"tables/classes.toml".parse()?) else {
        return Ok(());
    };
    let Some(coefficients) = package.asset(&"tables/ko/coefficient.toml".parse()?) else {
        return Ok(());
    };
    let classes: Rows<Class> = toml::from_slice(&classes.bytes)?;
    let coefficients: Rows<Coefficient> = toml::from_slice(&coefficients.bytes)?;
    let ids: std::collections::BTreeSet<_> = coefficients.row.into_iter().map(|row| row.class).collect();
    let missing: Vec<_> = classes
        .row
        .into_iter()
        .map(|row| row.id)
        .filter(|id| !ids.contains(id))
        .collect();
    if !missing.is_empty() {
        return Err(format!("KOP-062: ko/coefficient lacks rows for classes {missing:?}").into());
    }
    Ok(())
}

// KOP-172 (Q-378, TBL-022): the eight offered base-to-first transitions of MAP-503 must be present and correct.
const OFFERED_CHANGES: [(u16, u16); 8] = [
    (101, 105),
    (102, 107),
    (103, 109),
    (104, 111),
    (201, 205),
    (202, 207),
    (203, 209),
    (204, 211),
];

fn check_class_changes(package: &Package) -> FormatResult<()> {
    #[derive(serde::Deserialize)]
    struct Rows {
        row: Vec<Change>,
    }

    #[derive(serde::Deserialize)]
    struct Change {
        from: u16,
        to: u16,
        #[serde(default)]
        level: u16,
        #[serde(default)]
        offered: bool,
        #[serde(default)]
        pages_reset: bool,
    }

    let Some(changes) = package.asset(&"tables/class_changes.toml".parse()?) else {
        return Ok(());
    };
    let changes: Rows = toml::from_slice(&changes.bytes)?;
    for (from, to) in OFFERED_CHANGES {
        let offered: Vec<_> = changes
            .row
            .iter()
            .filter(|row| row.from == from && row.offered)
            .collect();
        let correct = matches!(
            offered.as_slice(),
            [row] if row.to == to && row.level == 10 && !row.pages_reset
        );
        if !correct {
            return Err(format!(
                "KOP-172: class_changes needs exactly one offered transition {from} -> {to} at level 10 without a page reset"
            )
            .into());
        }
    }
    Ok(())
}

/// The folder of server-role profile files (PKG-034).
pub(crate) const WORLD_PREFIX: &str = "profile/world/";

/// KOP-330's sale board values split by file: BLS-050's server keys go to `profile/world/boards.toml` (role server),
/// the rest to `profile/boards.toml` (PKG-034, Q-1532).
pub(crate) fn sale_board_files() -> FormatResult<std::collections::BTreeMap<String, toml::Table>> {
    let schema = cs_profile::engine::profile_schema()?;
    let mut files = std::collections::BTreeMap::new();
    let board: toml::Table = toml::from_str(include_str!("profile/helper/sale_board.toml"))?;
    for (name, value) in crate::server::values::leaves(&schema, board) {
        crate::server::values::place(&schema, &mut files, &name, value)
            .ok_or_else(|| format!("KOP-330 key {name} is not declared by the pinned engine"))?;
    }
    Ok(files)
}

/// KOP-040's `ui` values. `ui.hide_all.restore` is the stock set the second Shift+C press shows (UIS-023, Q-1086).
const UI_VALUES: &str = r#"
copy_reverses_children = true
slider_classic_offset = true
ime_inline = false
[text]
wrap = "carry"
# Q-1371: the stock shadowed multi-line string loses its bold and italic.
shadow_multiline_regular = true
# Q-1369: the stock tag reader skips any tag it does not know.
[markup]
unknown = "hide"
[hide_all]
restore = [
    { window = "hp_bar" },
    { window = "task_bar" },
    { window = "buff_bar" },
    { window = "hotkeys" },
    { window = "chat" },
    { window = "info_box" },
    { window = "party", when = ["party_min:2"] },
    { window = "event_strip_premium" },
    { window = "event_strip_quest" },
    { window = "event_strip_notice" },
    { window = "top_notice" },
    { window = "durability" },
    { window = "war_timer" },
    { window = "target_bar", when = ["target"] },
    { window = "familiar_vitals", when = ["familiar"] },
    { window = "familiar_bar", when = ["familiar"] },
    { window = "quest_tracker" },
]
"#;

pub(crate) fn write(
    package: &mut Package,
    terrain: bool,
    zones: bool,
    effects: bool,
    mut report: Option<&mut crate::report::Report>,
) -> FormatResult<()> {
    check_class_coefficients(package)?;
    check_class_changes(package)?;
    // MAP-163 (Q-2170): a client without 1534's level-up effects takes the v1068 pair, for level-up and class change.
    let level_up = effects::level_up(package)?;
    if *level_up != effects::LEVEL_UP
        && let Some(report) = report.as_deref_mut()
    {
        for binding in ["effects.events.level_up", "skills.class_change_effects"] {
            report.warnings.insert(crate::report::Warning {
                file: "profile".into(),
                class: crate::report::WarningClass::Absent,
                reason: format!(
                    "MAP-163: the client has no effect {} or {}: {binding} takes {} and {} (Q-2170)",
                    effects::LEVEL_UP[0],
                    effects::LEVEL_UP[1],
                    level_up[0],
                    level_up[1]
                ),
            });
        }
    }
    // MAP-163 (Q-2185): a client without effect 10048 takes the v1068 client's single blood effect for `hit`.
    let hit = effects::hit(package)?;
    if *hit != effects::HIT
        && let Some(report) = report.as_deref_mut()
    {
        report.warnings.insert(crate::report::Warning {
            file: "profile".into(),
            class: crate::report::WarningClass::Absent,
            reason: format!(
                "MAP-163: the client has no effect {}: effects.events.hit takes {} (Q-2185)",
                effects::HIT[1],
                effects::OLDER_HIT[0]
            ),
        });
    }
    let skill_groups = skills::write_values(package, report.as_deref_mut(), level_up)?;
    let report = report.as_deref();
    let mut values = vec![
        "audio", "cull", "effects", "looks", "render", "sky", "textures", "time", "ui", "weather",
    ];
    if terrain {
        values.extend(["terrain", "water"]);
    }
    if zones {
        values.extend(crate::zone::table::VALUE_GROUPS);
    }
    // KOP-040 (Q-801): client and server rules read the same constants.
    let constants = "ko/constants";
    let schema = cs_formats::table::Schema::new(vec![
        cs_formats::table::ColumnDef::scalar("name", cs_formats::table::ScalarType::String { max_len: 64 })
            .key(),
        cs_formats::table::ColumnDef::scalar(
            "value",
            cs_formats::table::ScalarType::float(cs_formats::table::FloatType::F64),
        ),
    ])?;
    let signed_repair = signed_repair_declared()?;
    let rows: Vec<_> = rules::CONSTANTS
        .iter()
        .map(|&(_, name, value)| {
            let value = if name == rules::SIGNED_REPAIR {
                if signed_repair { 1.0 } else { 0.0 }
            } else {
                rules::constant_value(name, value)
            };
            toml::Table::from_iter([("name".into(), name.into()), ("value".into(), value.into())])
        })
        .collect();
    package.add(vec![
        crate::raw_table::extended_schema(constants, &schema, [])?,
        ValidatedAsset::toml(
            "tables/ko/constants.toml",
            AssetKind::Table,
            Role::Both,
            &toml::Table::from_iter([("row".into(), toml::Value::try_from(rows)?)]),
        )?,
    ])?;
    let mut tables: Vec<_> = report
        .into_iter()
        .flat_map(|report| report.raw_tables.keys())
        .cloned()
        .collect();
    tables.push(constants.to_owned());
    // CONV-062: the client version of a package converted from another version than 1534.
    if package
        .asset(&cs_profile::schema_file_id(crate::raw_table::CLIENT_VERSION).parse()?)
        .is_some()
    {
        tables.push(crate::raw_table::CLIENT_VERSION.to_owned());
    }
    // KOP-193: the stat reset rules read each race's start allocations.
    {
        use cs_formats::table::{ColumnDef, IntType, ScalarType};
        let u8_column = |name| ColumnDef::scalar(name, ScalarType::int(IntType::U8));
        let schema = cs_formats::table::Schema::new(
            // KOP-193 names a u8 `race` key; table keys are u32 (TBL-005), as in the other `ko/` tables.
            std::iter::once(ColumnDef::scalar("race", ScalarType::int(IntType::U32)).key())
                .chain(["str", "sta", "dex", "int", "cha"].map(u8_column))
                .collect(),
        )?;
        let rows: Vec<_> = rules::STAT_RESET_ROWS
            .iter()
            .map(|(race, values)| {
                let mut row = toml::Table::from_iter([("race".into(), i64::from(*race).into())]);
                for (stat, value) in ["str", "sta", "dex", "int", "cha"].into_iter().zip(values) {
                    row.insert(stat.into(), i64::from(*value).into());
                }
                row
            })
            .collect();
        package.add(vec![
            crate::raw_table::extended_schema(rules::STAT_RESET_TABLE, &schema, [])?,
            ValidatedAsset::toml(
                "tables/ko/stat_reset.toml",
                AssetKind::Table,
                Role::Server,
                &toml::Table::from_iter([("row".into(), toml::Value::try_from(rows)?)]),
            )?,
        ])?;
        tables.push(rules::STAT_RESET_TABLE.to_owned());
    }
    // CHA-010: an engine table, found by the packer without a profile schema (like `skills`).
    package.add(vec![stats::asset()?])?;
    // KOP-127: the set-piece index is generated data; raw_tables describes source files.
    // CONV-070: a later client's skeletal-plug items, for the character studio; CONV-066: the hand items' weapon
    // effects, for the character studio's run.
    for generated in [
        crate::raw_table::SET_PIECES,
        crate::raw_table::SET_BONUSES,
        crate::raw_table::SKELETAL_PLUGS,
        crate::raw_table::WEAPON_EFFECTS,
        crate::raw_table::LATER_UNUSABLE,
    ] {
        if package
            .asset(&cs_profile::schema_file_id(generated).parse()?)
            .is_some()
        {
            tables.push(generated.to_owned());
        }
    }
    let has_items = report.is_some_and(|report| report.items.is_some());
    if has_items {
        values.push("items");
        tables.push("item_variants".into());
    }
    if package
        .asset(&cs_profile::schema_file_id("items").parse()?)
        .is_some()
    {
        tables.push("items".into());
    }
    if has_items || report.is_some_and(|report| report.server.is_some()) {
        items::write_system_tables(package)?;
    }
    if zones {
        tables.extend(crate::zone::table::TABLES.iter().map(|name| (*name).to_owned()));
    }
    if package
        .asset(&cs_profile::engine::front::FRONT_FILE.parse()?)
        .is_some()
    {
        values.extend(["front", "anim", "strings"]);
    }
    if let Some(server) = report.and_then(|report| report.server.as_ref()) {
        for name in &server.tables {
            if package
                .asset(&cs_profile::schema_file_id(name).parse()?)
                .is_some()
            {
                tables.push(name.clone());
            }
        }
    }
    // KOP-123: the price rules read `ko/item_prices` on both sides, empty without a server export.
    let prices = crate::server::tables::ITEM_PRICES_TABLE;
    if has_items {
        if package
            .asset(&cs_profile::schema_file_id(prices).parse()?)
            .is_none()
        {
            crate::server::tables::write_empty_item_prices(package)?;
        }
        if !tables.iter().any(|name| name == prices) {
            tables.push(prices.to_owned());
        }
    }
    if package
        .asset(&cs_profile::schema_file_id("skill_effects").parse()?)
        .is_some()
    {
        tables.push("skill_effects".into());
    }
    // KOP-098 (Q-1106): the cast strike fractions `skill_timing` reads.
    if package
        .asset(&cs_profile::schema_file_id(skill_tables::CAST_STRIKE).parse()?)
        .is_some()
    {
        tables.push(skill_tables::CAST_STRIKE.into());
    }
    for &name in c7_tables::TABLES {
        if package
            .asset(&cs_profile::schema_file_id(name).parse()?)
            .is_some()
        {
            tables.push(name.into());
        }
    }
    tables.sort_unstable();

    if let Some(server) = report.and_then(|report| report.server.as_ref()) {
        values.extend(server.value_groups.iter().map(String::as_str));
    }
    let client_version = report
        .and_then(|report| report.versions.as_ref())
        .map_or_else(Default::default, |versions| versions.client);
    let item_groups = item_values::write(
        package,
        has_items,
        report.and_then(|report| report.server.as_ref()),
        client_version,
    )?;
    values.extend(item_groups.iter().map(String::as_str));
    let has_entities = package
        .asset(&cs_profile::engine::entities::FILE.parse()?)
        .is_some();
    if has_entities {
        values.extend(["entities", "lod"]);
    }
    values.extend(skill_groups);
    if package.asset(&cs_profile::engine::hud::FILE.parse()?).is_some() {
        values.extend(["hud", "helper_ui", "boards_ui"]);
    }
    if values.contains(&"boards_ui") || report.is_some_and(|report| report.server.is_some()) {
        for (file, board) in sale_board_files()? {
            let role = if file.starts_with(WORLD_PREFIX) {
                Role::Server
            } else {
                Role::Both
            };
            package.add(vec![ValidatedAsset::toml(
                &file,
                AssetKind::Profile,
                role,
                &board,
            )?])?;
        }
        values.push("boards");
    }
    if package.asset(&settings::JOURNAL_FILE.parse()?).is_some() {
        values.push("quests_party_ui");
    }
    values.sort_unstable();
    values.dedup();
    let registered_rules: Vec<_> = rules::all().filter(|rule| rule.registered()).collect();
    let mut rule_names: Vec<_> = registered_rules.iter().map(|rule| rule.name).collect();
    if effects {
        rule_names.push("weapon_visuals");
    }
    let manifest = Manifest {
        name: "ko1534",
        version: env!("CARGO_PKG_VERSION"),
        // ARCH-043: state the targeted API version (`PROFILE_API_TARGET`) and declare registered rules.
        profile_api: crate::PROFILE_API_TARGET.to_string(),
        parts: Parts {
            values,
            tables,
            rules: rule_names,
        },
    };
    let looks = Looks {
        part_slots: PART_SLOTS,
        face_slot: FACE_SLOT,
        hair_slot: HAIR_SLOT,
        wear_overlays: if has_items {
            items::wear_overlays(package)
        } else {
            Vec::new()
        },
    };
    let render = Render {
        normalize_normals: false,
        pixel_center_offset: 0.5,
        alpha_test: "greater 0",
        filter: "linear",
        mip_filter: "linear",
        lod_bias: -1.0,
        // MAP-165: queue effects before the shared transparent pass draws them.
        pass_order: ["opaque", "water", "effects", "transparent", "weather"],
        transparent_max: 2000,
    };
    let sky = Sky {
        // MAP-149: classic horizon panel facing and sun square culling.
        panel_axis_quirk: true,
        sun_cull_square: true,
        star_size: 1.0,
        // KOP-040, MAP-149 (ENV-044, Q-1306): cloud changes are selected by texture set.
        cloud_changes: "by_set",
    };
    // KOP-040 (MESH-045, Q-1385): the stock frustum test scales a shape's radius by its y scale only.
    let cull = Cull {
        shape_sphere_scale: "y",
    };
    // KOP-040, MAP-021 (TEX-012, Q-1210): the stock client reduces only textures whose sides are both at least 16.
    let textures = Textures { reduce_min_side: 16 };
    let time = Time {
        day_length: DEFAULT_DAY_LENGTH,
        scale: 10.0,
        day_max: DEFAULT_DAY_MAX,
        month_max: DEFAULT_MONTH_MAX,
        initial: DEFAULT_INITIAL,
        // KOP-192 (SVD-101, Q-1549): the export manifest's `timer` when present, else { 1, 1, 1, 0 }.
        start: report
            .and_then(|report| report.server.as_ref())
            .and_then(|server| server.time_start)
            .map_or(
                TimeStart {
                    year: 1,
                    month: 1,
                    day: 1,
                    hour: 0,
                },
                |[year, month, day, hour]| TimeStart {
                    year,
                    month,
                    day,
                    hour,
                },
            ),
    };
    let weather = Weather {
        transitions: "strict",
        // KOP-040, MAP-149 (ENV-034, Q-1307): a stock time set applies the weather-controlled changes too.
        time_set_skips: false,
        // KOP-040, MAP-304 (Q-1308, Q-1555): ENV-073's `ahead` reproduces the stock look-ahead helper (51d §16.3).
        schedule_lookup: "ahead",
        // MAP-149 (Q-1309): the stock weather draws leave the world's fog on.
        fog: true,
        scope: "world",
        timing: "game_hour",
    };
    let mut assets = vec![
        ValidatedAsset::toml(MANIFEST_ID, AssetKind::Profile, Role::Both, &manifest)?,
        audio::values()?,
        ValidatedAsset::toml("profile/cull.toml", AssetKind::Profile, Role::Client, &cull)?,
        ValidatedAsset::toml("profile/looks.toml", AssetKind::Profile, Role::Client, &looks)?,
        ValidatedAsset::toml("profile/render.toml", AssetKind::Profile, Role::Client, &render)?,
        effects::values(
            effects && report.is_some_and(|report| report.server.is_some()),
            level_up,
            hit,
        )?,
        ValidatedAsset::toml("profile/sky.toml", AssetKind::Profile, Role::Client, &sky)?,
        ValidatedAsset::toml(
            "profile/textures.toml",
            AssetKind::Profile,
            Role::Client,
            &textures,
        )?,
        ValidatedAsset::toml("profile/time.toml", AssetKind::Profile, Role::Both, &time)?,
        ValidatedAsset::toml(
            "profile/ui.toml",
            AssetKind::Profile,
            Role::Client,
            &toml::from_str::<toml::Table>(UI_VALUES)?,
        )?,
        ValidatedAsset::toml("profile/weather.toml", AssetKind::Profile, Role::Both, &weather)?,
    ];
    if has_entities {
        // MAP-357, KOP-111: the stock LOD tables; crowding weighted by detail (the stock sum of 4 − LOD, Q-1586) and
        // the own player drawn one LOD finer (51b §7.6, Q-1587).
        assets.push(ValidatedAsset::toml(
            "profile/lod.toml",
            AssetKind::Profile,
            Role::Client,
            &toml::from_str::<toml::Table>(
                "crowding = [30, 60, 100]\ncrowding_weight = \"detail\"\nown_finer = 1\nthresholds = [[6, 18, 32, 128], [4, 12, 21, 85], [2.66, 8, 14.21, 56.8], [1.77, 5.33, 9.48, 37.9]]",
            )?,
        )?);
    }
    for rule in registered_rules {
        assets.push(ValidatedAsset::new(Asset {
            id: rule.path.parse()?,
            kind: AssetKind::Script,
            role: rule.role(),
            bytes: rule.render().into_bytes(),
        })?);
    }
    if effects {
        assets.push(effects::weapon_visuals()?);
    }
    if terrain {
        #[derive(Serialize)]
        struct Water {
            pond_warmup_visible_only: bool,
        }
        assets.push(ValidatedAsset::toml(
            "profile/water.toml",
            AssetKind::Profile,
            Role::Both,
            &Water {
                pond_warmup_visible_only: true,
            },
        )?);
        // MAP-115: the stock client draws light maps only in the 3 × 3 patches around the camera.
        #[derive(Serialize)]
        struct Terrain {
            lightmap_radius: u32,
        }
        assets.push(ValidatedAsset::toml(
            "profile/terrain.toml",
            AssetKind::Profile,
            Role::Client,
            &Terrain { lightmap_radius: 1 },
        )?);
    }
    if zones {
        assets.extend(crate::zone::table::profile_assets()?);
    }
    package.add(assets)
}

/// Loads written value files through the pinned loader, as a profile whose manifest lists `groups`.
#[cfg(test)]
pub(crate) fn load_written(groups: &[&str], files: &[(String, Vec<u8>)]) -> cs_profile::Profile {
    let manifest = format!(
        "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = [{}]",
        cs_profile::PROFILE_API,
        groups
            .iter()
            .map(|group| format!("'{group}'"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let mut source = cs_profile::MemorySource::new()
        .with_deferred_references()
        .with(cs_profile::MANIFEST_ID, manifest.into_bytes());
    for (file, bytes) in files {
        source.insert(file, bytes.clone());
    }
    cs_profile::Profile::load(
        &source,
        &cs_profile::engine::profile_schema().unwrap(),
        &cs_profile::engine::engine_tables().unwrap(),
    )
    .unwrap()
}

/// Whether the loaded profile took `key` from a written file rather than from the schema default.
#[cfg(test)]
pub(crate) fn is_written(profile: &cs_profile::Profile, key: &str) -> bool {
    matches!(profile.origin(key), Some(cs_profile::Origin::File(_)))
}

/// A loaded profile value as TOML, so a test can state the values a requirement lists in TOML (durations in
/// seconds).
#[cfg(test)]
pub(crate) fn toml_value(value: &cs_profile::ProfileValue) -> toml::Value {
    use cs_profile::ProfileValue;
    match value {
        ProfileValue::Unset => toml::Value::String("<unset>".into()),
        ProfileValue::Bool(value) => (*value).into(),
        ProfileValue::Int(value) => (*value).into(),
        ProfileValue::Float(value) => (*value).into(),
        ProfileValue::Str(value) => value.clone().into(),
        ProfileValue::Duration(value) => value.as_secs_f64().into(),
        ProfileValue::List(values) => toml::Value::Array(values.iter().map(toml_value).collect()),
        ProfileValue::Record(fields) => toml::Value::Table(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), toml_value(value)))
                .collect(),
        ),
    }
}

/// Asserts that each `"key" = value` line of `expected` is the loaded profile's value of that key. Whole-number
/// floats and durations compare equal to integers.
#[cfg(test)]
pub(crate) fn assert_values(profile: &cs_profile::Profile, expected: &str) {
    fn normal(value: toml::Value) -> toml::Value {
        match value {
            toml::Value::Float(float) if float.fract() == 0.0 && float.abs() < 1e15 => {
                toml::Value::Integer(float as i64)
            }
            toml::Value::Array(values) => toml::Value::Array(values.into_iter().map(normal).collect()),
            toml::Value::Table(fields) => toml::Value::Table(
                fields
                    .into_iter()
                    .map(|(name, value)| (name, normal(value)))
                    .collect(),
            ),
            other => other,
        }
    }
    fn check(profile: &cs_profile::Profile, key: &str, value: toml::Value) {
        match (profile.get(key), value) {
            (Some(loaded), value) => assert_eq!(normal(toml_value(loaded)), normal(value), "{key}"),
            // A group of keys written as one table.
            (None, toml::Value::Table(fields)) => {
                for (name, value) in fields {
                    check(profile, &format!("{key}.{name}"), value);
                }
            }
            // A field of a key whose value is one record.
            (None, value) => {
                let mut parts: Vec<&str> = key.split('.').collect();
                let mut path = Vec::new();
                let loaded = loop {
                    path.insert(
                        0,
                        parts
                            .pop()
                            .unwrap_or_else(|| panic!("{key} is not a profile key")),
                    );
                    if let Some(loaded) = profile.get(&parts.join(".")) {
                        break toml_value(loaded);
                    }
                };
                let field = path
                    .iter()
                    .try_fold(&loaded, |value, name| value.get(name))
                    .unwrap_or_else(|| panic!("{key} is not written"));
                assert_eq!(normal(field.clone()), normal(value), "{key}");
            }
        }
    }
    let expected: toml::Table = toml::from_str(expected).unwrap();
    for (key, value) in expected {
        check(profile, &key, value);
    }
}

/// Asserts that each value of `expected` (TOML; dotted keys name nested tables) is the written table's value at
/// that path, for written values that the fixture cannot load whole. Whole-number floats compare equal to integers.
#[cfg(test)]
pub(crate) fn assert_written(written: &toml::Table, expected: &str) {
    fn normal(value: &toml::Value) -> toml::Value {
        match value {
            toml::Value::Float(float) if float.fract() == 0.0 && float.abs() < 1e15 => {
                toml::Value::Integer(*float as i64)
            }
            toml::Value::Array(values) => toml::Value::Array(values.iter().map(normal).collect()),
            toml::Value::Table(fields) => toml::Value::Table(
                fields
                    .iter()
                    .map(|(name, value)| (name.clone(), normal(value)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
    fn check(written: &toml::Table, path: &str, expected: &toml::Table) {
        for (name, value) in expected {
            let key = if path.is_empty() {
                name.clone()
            } else {
                format!("{path}.{name}")
            };
            let found = written
                .get(name)
                .unwrap_or_else(|| panic!("{key} is not written"));
            match (found, value) {
                (toml::Value::Table(found), toml::Value::Table(value)) => check(found, &key, value),
                (found, value) => assert_eq!(normal(found), normal(value), "{key}"),
            }
        }
    }
    check(written, "", &toml::from_str(expected).unwrap());
}

#[cfg(test)]
mod tests {
    /// KOP-111 (MAP-357): with the entity values written, `profile/lod.toml` holds the stock detail tables, crowding
    /// weighted by detail (Q-1586) and the own player one LOD finer (Q-1587), read back through the pinned loader.
    #[test]
    fn kop_111_lod_tables() {
        use cs_pack_core::{AssetKind, Role};
        let mut package = crate::writer::Package::default();
        let entities = crate::asset::ValidatedAsset::toml(
            cs_profile::engine::entities::FILE,
            AssetKind::Profile,
            Role::Client,
            &toml::Table::new(),
        )
        .unwrap();
        package.add(vec![entities]).unwrap();
        super::write(&mut package, false, false, false, None).unwrap();
        let asset = package.asset(&"profile/lod.toml".parse().unwrap()).unwrap();
        let profile = super::load_written(&["lod"], &[("profile/lod.toml".into(), asset.bytes.clone())]);
        super::assert_values(
            &profile,
            r#"
            "lod.crowding" = [30, 60, 100]
            "lod.crowding_weight" = "detail"
            "lod.own_finer" = 1
            "lod.thresholds" = [[6, 18, 32, 128], [4, 12, 21, 85], [2.66, 8, 14.21, 56.8], [1.77, 5.33, 9.48, 37.9]]
            "#,
        );
        use cs_profile::engine::entities::{CrowdingWeight, lod_crowding_weight, lod_own_finer};
        assert_eq!(lod_crowding_weight(&profile), CrowdingWeight::Detail);
        assert_eq!(lod_own_finer(&profile), 1);
    }

    /// KOP-001 (CONV-010, ARCH-043): `profile/profile.toml` names the profile `ko1534` at the converter's version and
    /// the profile API it targets, and declares only parts the package holds, read back by the pinned manifest reader. The
    /// package is `ko1534.base`.
    #[test]
    fn kop_001_manifest_names_ko1534_and_the_parts_present() {
        let mut package = crate::writer::Package::default();
        super::write(&mut package, false, false, false, None).unwrap();
        let asset = package.asset(&cs_profile::MANIFEST_ID.parse().unwrap()).unwrap();
        let manifest = cs_profile::Manifest::parse(&asset.bytes).unwrap();
        assert_eq!(manifest.name, "ko1534");
        assert_eq!(manifest.version.to_string(), env!("CARGO_PKG_VERSION"));
        assert_eq!(
            manifest.profile_api.to_string(),
            crate::PROFILE_API_TARGET.to_string()
        );
        assert!(manifest.parts.values.iter().any(|group| group == "ui"));
        for group in &manifest.parts.values {
            let file = cs_profile::value_file(group);
            assert!(package.asset(&file.parse().unwrap()).is_some(), "{group}: {file}");
        }
        assert!(manifest.parts.tables.iter().any(|table| table == "ko/constants"));
        for table in &manifest.parts.tables {
            let file = cs_profile::schema_file_id(table);
            assert!(package.asset(&file.parse().unwrap()).is_some(), "{table}: {file}");
        }
        let registered: Vec<_> = super::rules::all()
            .filter(|rule| rule.registered())
            .map(|rule| rule.name.to_owned())
            .collect();
        assert!(!registered.is_empty());
        let mut sorted = registered.clone();
        sorted.sort_unstable();
        assert_eq!(manifest.parts.rules, sorted);
        assert_eq!(crate::writer::PACKAGE_NAME, "ko1534.base");
    }

    /// KOP-040 keys (MAP-021, MAP-149, MAP-163; Q-1210, Q-1247, Q-1306, Q-1307, Q-1385,
    /// Q-1523): the declared keys are written, read back through the pinned loader.
    #[test]
    fn kop_040_base_keys_read_back_through_the_pinned_loader() {
        use cs_profile::ProfileValue;

        let mut package = crate::writer::Package::default();
        super::write(&mut package, false, false, false, None).unwrap();
        let groups = ["audio", "cull", "effects", "sky", "textures", "weather"];
        let files = |effects: Option<Vec<u8>>| -> Vec<(String, Vec<u8>)> {
            groups
                .iter()
                .map(|group| {
                    let file = format!("profile/{group}.toml");
                    let bytes = match (&effects, *group) {
                        (Some(bytes), "effects") => bytes.clone(),
                        _ => package.asset(&file.parse().unwrap()).unwrap().bytes.clone(),
                    };
                    (file, bytes)
                })
                .collect()
        };
        let profile = super::load_written(&groups, &files(None));
        assert_eq!(profile.bool("weather.time_set_skips"), Some(false));
        assert_eq!(profile.str("sky.cloud_changes"), Some("by_set"));
        assert_eq!(profile.str("cull.shape_sphere_scale"), Some("y"));
        assert_eq!(profile.int("textures.reduce_min_side"), Some(16));
        assert_eq!(profile.float("audio.ui_channel_gain"), Some(0.812));
        for event in ["level_up", "respawn"] {
            let key = format!("effects.events.{event}.joint");
            assert_eq!(profile.int(&key), Some(-1), "{key}");
            assert!(super::is_written(&profile, &key), "{key}");
        }
        // MAP-163: the spec gives `hit` and `move_marker` no joint.
        for event in ["hit", "move_marker"] {
            assert!(!super::is_written(
                &profile,
                &format!("effects.events.{event}.joint")
            ));
        }
        // KOP-187 (Q-1247): with the quest markers, each sits on the NPC's highest joint.
        let effects = super::effects::values(true, &super::effects::LEVEL_UP, &super::effects::HIT)
            .unwrap()
            .asset()
            .bytes
            .clone();
        let profile = super::load_written(&groups, &files(Some(effects)));
        for event in ["quest_available", "quest_ready", "quest_active"] {
            assert_eq!(
                profile.get(&format!("effects.events.{event}.joint")),
                Some(&ProfileValue::Str("highest".into())),
                "{event}"
            );
        }
    }

    /// KOP-192 (SVD-101, Q-1549): `time.start` is the export manifest's `timer` when it has one (`date` is the day;
    /// `weather` is not part of it), else { 1, 1, 1, 0 }. The manifest goes through the export reader and the written
    /// `profile/time.toml` through the pinned loader.
    #[test]
    fn kop_192_time_start_reads_the_manifest_timer_q_1549() {
        use ko_formats::server_export::{Manifest, ServerExport};

        let start = |manifest: &str| {
            let data = crate::server::ServerData::new(
                Default::default(),
                ServerExport {
                    manifest: Manifest::parse(manifest.as_bytes()).unwrap(),
                    tables: Default::default(),
                    maps: Vec::new(),
                    quests: Vec::new(),
                    unknown_files: Vec::new(),
                    accepted_not_read: Default::default(),
                    backup: None,
                    findings: Vec::new(),
                },
                crate::server::NpcHostility::Literal,
            );
            let mut report =
                crate::report::Report::new(Default::default(), Default::default(), Default::default());
            report.server = Some(data.report());
            let mut package = crate::writer::Package::default();
            super::write(&mut package, false, false, false, Some(&mut report)).unwrap();
            let time = package.asset(&"profile/time.toml".parse().unwrap()).unwrap();
            let manifest = format!(
                "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['time']",
                cs_profile::PROFILE_API
            );
            let source = cs_profile::MemorySource::new()
                .with(cs_profile::MANIFEST_ID, manifest)
                .with("profile/time.toml", time.bytes.clone());
            let profile = cs_profile::Profile::load(
                &source,
                &cs_profile::engine::profile_schema().unwrap(),
                &cs_profile::engine::engine_tables().unwrap(),
            )
            .unwrap();
            let Some(cs_profile::ProfileValue::Record(fields)) = profile.get("time.start") else {
                panic!("time.start is a record")
            };
            ["year", "month", "day", "hour"].map(|field| match fields.get(field) {
                Some(cs_profile::ProfileValue::Int(value)) => *value,
                other => panic!("{field}: {other:?}"),
            })
        };
        assert_eq!(start("format = 1"), [1, 1, 1, 0]);
        assert_eq!(
            start("format = 1\ntimer = { year = 1299, month = 12, date = 30, hour = 23, weather = 2 }"),
            [1299, 12, 30, 23]
        );
        assert_eq!(
            start("format = 1\ntimer = { year = 0, month = 0, date = 0, hour = 0, weather = 0 }"),
            [0, 0, 0, 0]
        );
    }

    /// KOP-040, MAP-304 (Q-1308, Q-1555): the written `profile/weather.toml` sets ENV-073's
    /// `weather.schedule_lookup` to `ahead`, read back through the pinned loader.
    #[test]
    fn map_304_weather_schedule_lookup_is_ahead_q_1555() {
        let mut package = crate::writer::Package::default();
        super::write(&mut package, false, false, false, None).unwrap();
        let weather = package.asset(&"profile/weather.toml".parse().unwrap()).unwrap();
        let manifest = format!(
            "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['weather']",
            cs_profile::PROFILE_API
        );
        let source = cs_profile::MemorySource::new()
            .with(cs_profile::MANIFEST_ID, manifest)
            .with("profile/weather.toml", weather.bytes.clone());
        let profile = cs_profile::Profile::load(
            &source,
            &cs_profile::engine::profile_schema().unwrap(),
            &cs_profile::engine::engine_tables().unwrap(),
        )
        .unwrap();
        assert_eq!(
            profile.str(cs_profile::engine::environment::SCHEDULE_LOOKUP),
            Some("ahead")
        );
        assert_eq!(
            profile.str(cs_profile::engine::environment::TRANSITIONS),
            Some("strict")
        );
    }

    /// TST-044 (Q-1532; BLS-050, PKG-034): KOP-330's sale board keys marked server are written to
    /// `profile/world/boards.toml`, the others to `profile/boards.toml`, and the pair loads; the old single file is
    /// refused by the pinned loader.
    #[test]
    fn bls_050_sale_board_server_keys_live_in_profile_world_q_1532() {
        let files = super::sale_board_files().unwrap();
        assert_eq!(
            files.keys().map(String::as_str).collect::<Vec<_>>(),
            ["profile/boards.toml", "profile/world/boards.toml"]
        );
        let keys = |file: &str| -> Vec<String> {
            files[file]["sale_board"]
                .as_table()
                .unwrap()
                .keys()
                .cloned()
                .collect()
        };
        assert_eq!(
            keys("profile/world/boards.toml"),
            ["anywhere", "lifetime", "per_character", "posts", "sweep"]
        );
        let shared = keys("profile/boards.toml");
        for key in ["anywhere", "lifetime", "per_character", "posts", "sweep"] {
            assert!(!shared.contains(&key.to_owned()), "{key}");
        }
        assert!(shared.contains(&"page_rows".to_owned()));

        let manifest = format!(
            "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['boards']",
            cs_profile::PROFILE_API
        );
        let load = |files: &[(&str, String)]| {
            let source = files.iter().fold(
                cs_profile::MemorySource::new().with(cs_profile::MANIFEST_ID, manifest.clone()),
                |source, (file, text)| source.with(*file, text.clone()),
            );
            cs_profile::Profile::load(
                &source,
                &cs_profile::engine::profile_schema().unwrap(),
                &cs_profile::engine::engine_tables().unwrap(),
            )
        };
        let split: Vec<_> = files
            .iter()
            .map(|(file, table)| (file.as_str(), toml::to_string(table).unwrap()))
            .collect();
        let profile = load(&split).unwrap();
        for (key, expected) in [
            ("sale_board.posts", 500),
            ("sale_board.per_character", 0),
            ("sale_board.lifetime", 36_000),
            ("sale_board.sweep", 300),
            ("sale_board.page_rows", 23),
        ] {
            assert_eq!(profile.int(key), Some(expected), "{key}");
        }
        assert_eq!(profile.bool("sale_board.anywhere"), Some(false));
        assert_eq!(
            profile.origin("sale_board.posts"),
            Some(&cs_profile::Origin::File("profile/world/boards.toml".into()))
        );
        let single = include_str!("profile/helper/sale_board.toml").to_owned();
        let error = load(&[("profile/boards.toml", single)]).unwrap_err().to_string();
        assert!(
            error.contains("profile key belongs in `profile/world/boards.toml`"),
            "{error}"
        );
    }

    // KOP-040, UIS-023 (Q-1086): the hide-all restore set loads with its conditions.
    #[test]
    fn kop_040_hide_all_restore() {
        let source = cs_profile::MemorySource::new()
            .with_deferred_references()
            .with(
                cs_profile::MANIFEST_ID,
                format!(
                    "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['ui']",
                    cs_profile::PROFILE_API
                )
                .into_bytes(),
            )
            .with("profile/ui.toml", super::UI_VALUES);
        let schema = cs_profile::engine::profile_schema().unwrap();
        let tables = cs_profile::engine::engine_tables().unwrap();
        let profile = cs_profile::Profile::load(&source, &schema, &tables).unwrap();
        let restore = cs_profile::engine::ui::hide_all_restore(&profile).expect("ui.hide_all.restore");
        let windows: Vec<_> = restore.iter().map(|row| row.window.as_str()).collect();
        assert_eq!(windows.len(), 17);
        assert_eq!(windows[0], "hp_bar");
        assert_eq!(windows[16], "quest_tracker");
        for (window, condition) in [
            ("party", "party_min"),
            ("target_bar", "target"),
            ("familiar_bar", "familiar"),
        ] {
            let row = restore.iter().find(|row| row.window == window).unwrap();
            let found = row.when.iter().map(|term| match term {
                cs_profile::engine::ui::RestoreCondition::PartyMin(2) => "party_min",
                cs_profile::engine::ui::RestoreCondition::Target => "target",
                cs_profile::engine::ui::RestoreCondition::Familiar => "familiar",
                _ => "other",
            });
            assert_eq!(found.collect::<Vec<_>>(), [condition], "{window}");
        }
    }

    /// MAP-099, MAP-165, MAP-172 and MAP-375 (KOP-040): the written effects, render and audio values read back
    /// through the pinned loader.
    #[test]
    fn map_099_165_172_375_effects_render_and_audio_values_read_back() {
        use cs_profile::ProfileValue;

        let mut package = crate::writer::Package::default();
        super::write(&mut package, false, false, false, None).unwrap();
        let groups = ["audio", "effects", "render"];
        let files: Vec<_> = groups
            .iter()
            .map(|group| {
                let file = format!("profile/{group}.toml");
                let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
                (file, bytes)
            })
            .collect();
        let profile = super::load_written(&groups, &files);
        let ints = |key: &str| -> Vec<i64> {
            profile
                .list(key)
                .unwrap_or_else(|| panic!("{key}"))
                .iter()
                .map(|value| match value {
                    ProfileValue::Int(value) => *value,
                    other => panic!("{key}: {other:?}"),
                })
                .collect()
        };
        let strs = |key: &str| -> Vec<String> {
            profile
                .list(key)
                .unwrap_or_else(|| panic!("{key}"))
                .iter()
                .map(|value| match value {
                    ProfileValue::Str(value) => value.clone(),
                    other => panic!("{key}: {other:?}"),
                })
                .collect()
        };
        // MAP-099: no instance limit is written (the default 4,096 bounds it); the stock value sets are drawn.
        assert_eq!(profile.int("effects.max_instances"), Some(4096));
        assert!(!super::is_written(&profile, "effects.max_instances"));
        assert_eq!(profile.int("effects.random_steps"), Some(100));
        assert_eq!(profile.float("effects.spread_roll_unit"), Some(1.0));
        // MAP-165.
        assert_eq!(profile.float("effects.turn_quantum"), Some(0.0001));
        assert_eq!(profile.str("effects.turn_degenerate"), Some("negate"));
        assert_eq!(profile.str("effects.empty_frame"), Some("untextured"));
        assert_eq!(profile.bool("effects.upright_double_roll"), Some(true));
        assert_eq!(profile.str("effects.pull_forward"), Some("look_at"));
        assert_eq!(profile.bool("effects.mesh_grow_clock"), Some(true));
        assert_eq!(profile.bool("effects.shared_transparent_pass"), Some(true));
        assert_eq!(profile.bool("effects.damage_numbers"), Some(false));
        assert_eq!(profile.float("effects.sweep_side"), Some(-25.0));
        assert_eq!(profile.int("effects.target_source_joint"), Some(0));
        assert_eq!(profile.int("effects.homing_joint"), Some(0));
        assert_eq!(profile.str("effects.strike_point"), Some("weapon"));
        assert_eq!(profile.int("render.transparent_max"), Some(2000));
        let passes = strs("render.pass_order");
        let position = |pass: &str| passes.iter().position(|name| name == pass).unwrap();
        assert!(position("effects") < position("transparent"), "{passes:?}");
        // MAP-375: every strike picks 10002 or 10048.
        assert_eq!(ints("effects.events.hit.ids"), [10002, 10048]);
        assert_eq!(profile.str("effects.events.hit.choice"), Some("random"));
        // MAP-172.
        for (key, value) in [
            ("audio.blow_sound", 100),
            ("audio.rain_sound", 201),
            ("audio.wind_sound", 200),
            ("audio.bird_sound", 1000),
            ("audio.defaults.effect_distance", 48),
        ] {
            assert_eq!(profile.int(key), Some(value), "{key}");
        }
        assert_eq!(profile.bool("audio.music_first_use_full_volume"), Some(true));
        assert_eq!(profile.bool("audio.battle_on_others_casts"), Some(true));
        assert_eq!(
            ints("audio.story_tracks"),
            [120001, 120002, 120003, 120004, 20034]
        );
        assert_eq!(
            cs_profile::engine::audio::town_suppressors(&profile).unwrap(),
            std::collections::BTreeMap::from([(1, vec![20004]), (2, vec![20005])])
        );
    }
}
