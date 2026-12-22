use std::collections::{BTreeMap, BTreeSet};

use cs_formats::table::{ColumnType, InputValue, ScalarType};
use cs_pack_core::{AssetId, AssetKind, Role};
use cs_profile::engine::{self, zone};
use ko_formats::{
    tbl::{Cell, Table},
    zones::{MonsterList, ZoneRow},
};
use serde::{Deserialize, Serialize};
use toml::{Table as TomlTable, Value};

use crate::{
    asset::ValidatedAsset,
    index::ClientIndex,
    plugin::{ConversionContext, FormatResult},
    report::Report,
    texture::referenced_asset_id,
    writer::Package,
};

use super::{STOCK_TABLE, Sources, deviation, warn};

const SOURCE: &str = "tables/zones.toml";

#[derive(Serialize)]
struct Row {
    id: u32,
    name: String,
    label: String,
    minimap_label: Option<String>,
    zone: String,
    environment: String,
    minimap: Option<String>,
    vote_picture: Option<String>,
    view_factor: f64,
    sun_hour: Option<u8>,
    clock_lock: Option<u32>,
    clock_lock_date: Option<[u64; 3]>,
    weather_lock: Option<u8>,
    minimap_other_nations: bool,
    name_distance: f64,
    name_ranked_unlimited: bool,
    npc_collision: &'static str,
    music_town: Option<u32>,
    music_battle: Vec<u32>,
    preload: Vec<AssetId>,
    arrival_notice: bool,
    arrival_warp_list_only: bool,
    ko_free_for_all: bool,
}

#[derive(Deserialize)]
struct Looks {
    row: Vec<Look>,
}

#[derive(Deserialize)]
struct Look {
    id: u32,
    character: AssetId,
}

#[derive(Default, Serialize)]
pub(super) struct Rows<'a> {
    row: Vec<Row>,
    #[serde(skip)]
    sounds: Option<&'a BTreeSet<u32>>,
    #[serde(skip)]
    prototypes: [BTreeMap<u32, u32>; 2],
    #[serde(skip)]
    looks: BTreeMap<u32, AssetId>,
}

impl<'a> Rows<'a> {
    pub fn new(
        index: &ClientIndex,
        sources: &mut Sources,
        report: &mut Report,
        package: &Package,
        sounds: Option<&'a BTreeSet<u32>>,
    ) -> Self {
        let mut result = Self {
            sounds,
            ..Self::default()
        };
        let Some(looks) = "tables/looks.toml"
            .parse()
            .ok()
            .and_then(|id| package.asset(&id))
            .and_then(|asset| std::str::from_utf8(&asset.bytes).ok())
            .and_then(|text| toml::from_str::<Looks>(text).ok())
        else {
            return result;
        };
        result.looks = looks.row.into_iter().map(|row| (row.id, row.character)).collect();
        for (source, target) in ["data/mob_us.tbl", "data/npc_us.tbl"]
            .into_iter()
            .zip(&mut result.prototypes)
        {
            if let Some((_, table)) = sources.optional(index, report, STOCK_TABLE, source, Table::from_slice)
            {
                *target = table
                    .rows
                    .into_iter()
                    .filter_map(|(key, row)| match row.get(2) {
                        Some(Cell::U32(id)) => Some((key, *id)),
                        _ => None,
                    })
                    .collect();
            }
        }
        result
    }

    pub fn preload(&self, file: &str, list: &MonsterList, report: &mut Report) -> Vec<AssetId> {
        if self.looks.is_empty() && !list.ids.is_empty() {
            deviation(
                report,
                "MAP-141",
                file,
                "preload is empty because no converted looks table is available",
            );
            return Vec::new();
        }
        let mut seen = BTreeSet::new();
        let mut preload = Vec::new();
        for id in &list.ids {
            let Some(asset) = self
                .prototypes
                .iter()
                .find_map(|table| table.get(id))
                .and_then(|look| self.looks.get(look))
            else {
                warn(
                    report,
                    file,
                    format!("preload prototype {id} has no available looks asset"),
                );
                continue;
            };
            if seen.insert(asset) {
                if preload.len() == 256 {
                    warn(report, file, "preload truncated at 256 assets");
                    break;
                }
                preload.push(asset.clone());
            }
        }
        preload
    }

    pub fn push(
        &mut self,
        stock: &ZoneRow,
        zone: &str,
        environment: String,
        preload: Vec<AssetId>,
        context: &ConversionContext<'_>,
        report: &mut Report,
    ) -> FormatResult<()> {
        let id = stock.full_zone_id;
        let free_for_all = free_for_all(stock);
        let (banner, label) = zone_text_ids(id, free_for_all);
        let name = name_text(stock);
        let minimap = if stock.minimap_file.starts_with(' ') {
            None
        } else {
            referenced_asset_id(context, stock.minimap_file.trim_end_matches(' '), None)?
                .map(|id| id.to_string())
        };
        let clock_locked = id == 310;
        let mut music = |column, key| {
            let resolved = key != 0 && self.sounds.is_some_and(|sounds| sounds.contains(&key));
            report.count_references(column, usize::from(resolved), usize::from(!resolved));
            if key != 0 && !resolved {
                warn(
                    report,
                    STOCK_TABLE,
                    format!("MAP-130: zone row {id} {column} has no converted sound row for {key}"),
                );
            }
            resolved.then_some(key)
        };
        let music_town = music("zone.music_town", stock.town_music);
        let karus = music("zone.music_battle_karus", stock.field_music_karus);
        let other = music("zone.music_battle_other", stock.field_music_other);
        let music_battle = if karus.is_none() && other.is_none() {
            Vec::new()
        } else {
            // MAP-130 uses zero-based cols 17 and 19 (51g §2.5 cols 18 and 20).
            let other = other.unwrap_or_default();
            vec![other, karus.unwrap_or_default(), other]
        };
        self.row.push(Row {
            id,
            label: format!("ko.text.{label}"),
            minimap_label: minimap_label(id).map(|text| format!("ko.text.{text}")),
            name: format!("ko.text.{name}"),
            zone: zone.to_owned(),
            environment,
            vote_picture: matches!(id, 610 | 620 | 630 | 640)
                .then(|| minimap.clone())
                .flatten(),
            minimap,
            view_factor: f64::from(stock.view_distance_scale.clamp(0.2, 3.0)),
            sun_hour: (stock.fixed_sun_hour > 0)
                .then(|| u8::try_from(stock.fixed_sun_hour))
                .transpose()?,
            // MAP-132, Q-259: hold the time and date together.
            clock_lock: clock_locked.then_some(55_800),
            clock_lock_date: clock_locked.then_some([0, 0, 12]),
            // MAP-130: 51d §19.1's zones 31 and 87, and the stock server's fine weather in zones 32, 33 and 48
            // (KOP-192, Q-1549).
            weather_lock: (matches!(id, 310 | 870) || matches!(id / 10, 32 | 33 | 48)).then_some(1),
            minimap_other_nations: stock.show_enemy_players != 0,
            name_distance: if id == 320 { 33.0 } else { 48.0 },
            name_ranked_unlimited: stock.far_names != 0,
            npc_collision: if stock.npc_collision == 0 {
                "other_nation"
            } else {
                "all"
            },
            music_town,
            music_battle,
            preload,
            arrival_notice: banner.is_some(),
            arrival_warp_list_only: id == 710,
            ko_free_for_all: free_for_all,
        });
        deviation(
            report,
            "MAP-213",
            STOCK_TABLE,
            "zone names and labels use stock text IDs; the pinned packer cannot publish a string catalog",
        );
        if id == 480 {
            deviation(
                report,
                "MAP-143",
                STOCK_TABLE,
                "arena party exit on leaving all areas is deferred",
            );
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.row.len()
    }

    pub fn write(self, package: &mut Package) -> FormatResult<()> {
        package.add(vec![ValidatedAsset::toml(
            SOURCE,
            AssetKind::Table,
            Role::Both,
            &self,
        )?])
    }
}

/// MAP-213: a zone row's `name` text, the banner text, else the label text. MAP-549 (Q-1567) writes it again as the
/// alias `ko.zone.<full id>` the quest headings name, for every stock row (`Sources::load`), written or not.
pub(super) fn name_text(stock: &ZoneRow) -> u32 {
    let (banner, label) = zone_text_ids(stock.full_zone_id, free_for_all(stock));
    banner.unwrap_or(label)
}

/// MAP-213: zone 710 is the free-for-all zone when its check name reads `FreeZone`.
fn free_for_all(stock: &ZoneRow) -> bool {
    stock.full_zone_id == 710 && stock.zone_check_name == "FreeZone"
}

/// MAP-213 uses the full ID for the arrival banner and drops the sub-zone for the map label.
fn zone_text_ids(id: u32, free_for_all: bool) -> (Option<u32>, u32) {
    let banner = match id {
        110 | 120 => 11600,
        310 => 11601,
        330 => 11602,
        320 => 11603,
        510 | 520 | 530 | 540 | 550 => 11604 + (id - 510) / 10,
        610 | 620 | 630 => 11609 + (id - 610) / 10,
        480 => 11612,
        640 => 11627,
        720 => 11620,
        710 if free_for_all => 11620,
        710 => 11621,
        _ => 0,
    };
    let label = match id / 10 * 10 {
        10 => 11901,
        20 => 11902,
        30 => 11624,
        40 => 11625,
        110 => 11908,
        120 => 11909,
        210 => 11903,
        300 => 11904,
        480 => 11612,
        610 => 11905,
        620 => 11906,
        630 => 11907,
        640 => 13016,
        710 => 11911,
        720 => 11910,
        810 => 12901,
        840 => 11630,
        _ => 11900,
    };
    ((banner != 0).then_some(banner), label)
}

/// MAP-213 (Q-1340): the stock minimap reuses the home zones' names in 110 and 120; every other row shows `label`.
fn minimap_label(id: u32) -> Option<u32> {
    match id / 10 * 10 {
        110 => Some(11901),
        120 => Some(11902),
        _ => None,
    }
}

pub(crate) const VALUE_GROUPS: &[&str] = &["areas", "arrival", "collision", "flags", "objects", "zone"];
pub(crate) const TABLES: &[&str] = &[zone::ZONES];

/// WRN-052, MAP-149 (Q-1989): values a pinned engine may not declare yet. Each is written when the pinned schema declares
/// it; the loader refuses an undeclared key, so until an engine release declares it, it waits with its value (`waiting`).
const HELD: [(&str, &str); 1] = [("objects.effect_clock", "drawn")];

/// The held values the pinned schema does not declare, for the report's waiting profile keys.
pub(crate) fn waiting() -> FormatResult<BTreeMap<String, Value>> {
    let schema = engine::profile_schema()?;
    Ok(HELD
        .into_iter()
        .filter(|(key, _)| schema.entry(key).is_none())
        .map(|(key, value)| (key.to_owned(), Value::String(value.into())))
        .collect())
}

pub(crate) fn profile_assets() -> FormatResult<Vec<ValidatedAsset>> {
    let schema = engine::profile_schema()?;
    let mut assets = Vec::new();
    for (group, pairs) in [
        (
            "areas",
            vec![
                ("stop_effect", Value::Integer(30011)),
                ("notice_colour", yellow()),
            ],
        ),
        (
            "arrival",
            vec![("angle_step", Value::Float(-std::f64::consts::FRAC_PI_6))],
        ),
        ("collision", vec![("step_up", Value::String("0.5".into()))]),
        ("flags", vec![("pass", Value::String("objects".into()))]),
        (
            "objects",
            vec![(
                "cell_range",
                Value::Array(
                    ["exclusive_high", "exclusive_low"]
                        .map(|side| Value::String(side.into()))
                        .into(),
                ),
            )],
        ),
        (
            "zone",
            vec![
                ("arrival_notice_colour", yellow()),
                // KOP-040, ZON-093: loading time counts toward the notice.
                ("arrival_notice_clock", Value::String("zone_change".into())),
            ],
        ),
    ] {
        let mut values: TomlTable = pairs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        for (key, value) in HELD {
            if let Some((held_group, field)) = key.split_once('.')
                && held_group == group
                && schema.entry(key).is_some()
            {
                values.insert(field.to_owned(), Value::String(value.into()));
            }
        }
        assets.push(ValidatedAsset::toml(
            &format!("profile/{group}.toml"),
            AssetKind::Profile,
            Role::Both,
            &values,
        )?);
    }
    assets.push(ValidatedAsset::toml(
        &cs_profile::schema_file_id(zone::ZONES),
        AssetKind::Profile,
        Role::Both,
        &profile_schema()?,
    )?);
    Ok(assets)
}

fn yellow() -> Value {
    Value::Integer(0xff00_ffff)
}

// Extend the pinned schema programmatically so the profile cannot drift from the engine column types.
fn profile_schema() -> FormatResult<TomlTable> {
    let engine = engine::engine_tables()?;
    let schema = engine.get(zone::ZONES).ok_or("missing engine zones schema")?;
    let mut columns = Vec::new();
    for def in schema.columns() {
        let mut column = TomlTable::new();
        column.insert("name".into(), Value::String(def.name.clone()));
        column.insert("type".into(), Value::String(def.ty.to_string()));
        if def.key {
            column.insert("key".into(), Value::Boolean(true));
        }
        if def.nullable {
            column.insert("nullable".into(), Value::Boolean(true));
        }
        if let Some(value) = &def.default {
            column.insert("default".into(), default_value(value)?);
        }
        if let ColumnType::List { max_items, .. } = def.ty {
            column.insert("max_items".into(), Value::Integer(max_items.into()));
        }
        match def.ty.item() {
            ScalarType::Int { min, max, .. } => {
                for (name, value) in [("min", min), ("max", max)] {
                    if let Some(value) = value {
                        column.insert(name.into(), Value::Integer((*value).try_into()?));
                    }
                }
            }
            ScalarType::Float { min, max, .. } => {
                for (name, value) in [("min", min), ("max", max)] {
                    if let Some(value) = value {
                        column.insert(name.into(), Value::Float(*value));
                    }
                }
            }
            ScalarType::Asset { kinds } => insert_names(&mut column, "kinds", kinds),
            ScalarType::Enum { values } => insert_names(&mut column, "values", values),
            ScalarType::Ref { table, key_type } => {
                column.insert("table".into(), Value::String(table.clone()));
                column.insert("key_type".into(), Value::String(key_type.name().to_owned()));
            }
            ScalarType::Bool | ScalarType::Text => {}
            _ => return Err("unsupported column type in engine zones schema".into()),
        }
        columns.push(Value::Table(column));
    }
    columns.push(Value::Table(
        [
            ("name".to_owned(), Value::String("ko_free_for_all".into())),
            ("type".to_owned(), Value::String("bool".into())),
            ("default".to_owned(), Value::Boolean(false)),
        ]
        .into_iter()
        .collect(),
    ));
    Ok([("column".to_owned(), Value::Array(columns))]
        .into_iter()
        .collect())
}

fn insert_names(column: &mut TomlTable, name: &str, values: &[String]) {
    column.insert(
        name.into(),
        Value::Array(values.iter().cloned().map(Value::String).collect()),
    );
}

fn default_value(value: &InputValue) -> FormatResult<Value> {
    Ok(match value {
        InputValue::Bool(value) => Value::Boolean(*value),
        InputValue::Int(value) => Value::Integer((*value).try_into()?),
        InputValue::Float(value) => Value::Float(*value),
        InputValue::Str(value) => Value::String(value.clone()),
        InputValue::List(list) => Value::Array(list.iter().map(default_value).collect::<FormatResult<_>>()?),
        InputValue::Null => return Err("engine zones schema has a null column default".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WRN-052, MAP-149 (Q-1989): `objects.effect_clock` is written `drawn` when the pinned engine declares it, and
    /// otherwise left out and reported as waiting with its value.
    #[test]
    fn map_149_effect_clock_drawn_q_1989() {
        let assets = profile_assets().unwrap();
        let objects = assets
            .iter()
            .map(ValidatedAsset::asset)
            .find(|asset| asset.id.as_str() == "profile/objects.toml")
            .unwrap();
        let objects: TomlTable = toml::from_str(std::str::from_utf8(&objects.bytes).unwrap()).unwrap();
        let waiting = waiting().unwrap();
        let key = "objects.effect_clock";
        match engine::profile_schema().unwrap().entry(key) {
            Some(entry) => {
                let written = objects.get("effect_clock").unwrap();
                assert_eq!(written, &Value::String("drawn".into()));
                entry.ty.from_toml(written).unwrap();
                assert!(!waiting.contains_key(key));
            }
            None => {
                assert_eq!(objects.get("effect_clock"), None);
                assert_eq!(waiting.get(key), Some(&Value::String("drawn".into())));
            }
        }
        // The existing value is unchanged.
        assert!(objects.contains_key("cell_range"));
    }

    /// MAP-130 (KOP-192, Q-1549): `weather_lock` is preset 1 on the rows of zone numbers 31, 32, 33, 48 and 87, and
    /// null elsewhere. A synthetic `Zones.tbl` (51g §1, §2.5) goes through the stock reader and the table writer.
    #[test]
    fn map_130_kop_192_weather_lock_zones_q_1549() {
        let stock = zones_table(&[210, 310, 320, 330, 340, 480, 870]);
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let mut package = Package::default();
        write_rows(&stock, &context, &mut report, &mut package);
        let asset = package.asset(&SOURCE.parse().unwrap()).unwrap();
        let table: TomlTable = toml::from_str(std::str::from_utf8(&asset.bytes).unwrap()).unwrap();
        let locks: Vec<_> = table["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["id"].as_integer().unwrap(),
                    row.get("weather_lock").and_then(Value::as_integer),
                )
            })
            .collect();
        assert_eq!(
            locks,
            [
                (210, None),
                (310, Some(1)),
                (320, Some(1)),
                (330, Some(1)),
                (340, None),
                (480, Some(1)),
                (870, Some(1)),
            ]
        );
    }

    // TST-044 (Q-1567): MAP-549's quest heading titles. Zone 110 has a banner (11600), 210 only a label (11903) and
    // 850 only the default label (11900): each stock zone row's `ko.zone.<full id>` alias carries the text its MAP-213
    // `name` names, also for a row left out for its missing terrain (all three here, through `Sources::load`), and
    // headings 11, 21 and 85 resolve to them. Every other heading names a zone with no row, an error each.
    #[test]
    fn map_549_quest_heading_titles_are_the_zone_name_aliases_q_1567() {
        use crate::server::{NpcHostility, ServerData};
        use ko_formats::server_export::ServerExport;

        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        let texts = "data/texts_us.tbl";
        let path = directory.path().join(texts);
        let rows = [
            (11600, "Synthetic banner"),
            (11900, "Synthetic other label"),
            (11903, "Synthetic label"),
            (11908, "Synthetic unused label"),
        ];
        // 51g §1: column count, column types (u32, string), row count, rows.
        let mut bytes: Vec<_> = [2_u32, 6, 7, rows.len() as u32]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        for (id, text) in rows {
            bytes.extend(u32::to_le_bytes(id));
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.bytes());
        }
        std::fs::write(&path, obfuscate(bytes)).unwrap();
        std::fs::write(directory.path().join(STOCK_TABLE), zones_bytes(&[110, 210, 850])).unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let parsed = BTreeMap::from([(
            texts.to_owned(),
            crate::plugin::RegisteredFormat::read(
                &crate::strings::StringsFormat,
                texts,
                std::fs::File::open(path).unwrap().into(),
            )
            .unwrap(),
        )]);
        let context = ConversionContext {
            index: &index,
            parsed: &parsed,
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let export = ServerExport {
            manifest: Default::default(),
            tables: Default::default(),
            maps: Vec::new(),
            quests: Vec::new(),
            unknown_files: Vec::new(),
            accepted_not_read: Default::default(),
            backup: None,
            findings: Vec::new(),
        };
        report.server = Some(ServerData::new(Default::default(), export, NpcHostility::Literal).report());
        let sources = Sources::load(&index, &mut report);
        assert!(sources.rows.is_empty());
        for id in [110, 210, 850] {
            let omitted = format!("zone row {id} omitted: required gtd file is absent");
            assert!(
                report
                    .warnings
                    .iter()
                    .any(|warning| warning.reason.starts_with(&omitted)),
                "{id}"
            );
        }
        // The rows' own `name` column, as if their terrain were present.
        let mut package = Package::default();
        write_rows(&zones_table(&[110, 210]), &context, &mut report, &mut package);
        crate::strings::write(
            &context,
            Default::default(),
            false,
            Default::default(),
            &mut report,
            &mut package,
        )
        .unwrap();

        let asset = package.asset(&SOURCE.parse().unwrap()).unwrap();
        let table: TomlTable = toml::from_str(std::str::from_utf8(&asset.bytes).unwrap()).unwrap();
        let names: Vec<_> = table["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["id"].as_integer().unwrap(), row["name"].as_str().unwrap()))
            .collect();
        assert_eq!(names, [(110, "ko.text.11600"), (210, "ko.text.11903")]);
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let ko = cs_formats::strings::parse_source("en", "ko", &asset.bytes).unwrap();
        assert_eq!(ko.get("ko.zone.110"), Some("Synthetic banner"));
        assert_eq!(ko.get("ko.zone.210"), Some("Synthetic label"));
        assert_eq!(ko.get("ko.zone.850"), Some("Synthetic other label"));
        let titles: BTreeMap<_, _> = crate::profile::npc::headings()
            .into_iter()
            .map(|heading| {
                let title = heading["title"].as_str().unwrap().to_owned();
                (heading["id"].as_integer().unwrap(), title)
            })
            .collect();
        assert_eq!(ko.get(&titles[&11]), Some("Synthetic banner"));
        assert_eq!(ko.get(&titles[&21]), Some("Synthetic label"));
        assert_eq!(ko.get(&titles[&85]), Some("Synthetic other label"));

        let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
        let errors: Vec<_> = server["c6_findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|finding| finding["severity"] == "error")
            .map(|finding| finding["reason"].as_str().unwrap().to_owned())
            .collect();
        let expected: Vec<_> = titles
            .iter()
            .filter(|(id, _)| !matches!(id, 11 | 21 | 85))
            .map(|(id, title)| {
                format!("MAP-549 (Q-1567): quest heading {id} names {title}, which has no name text")
            })
            .collect();
        assert_eq!(errors.len(), 23);
        assert_eq!(
            errors.iter().collect::<BTreeSet<_>>(),
            expected.iter().collect::<BTreeSet<_>>()
        );
    }

    /// The zone rows of `stock` through the table writer.
    fn write_rows(
        stock: &ko_formats::zones::ZonesTable,
        context: &ConversionContext<'_>,
        report: &mut Report,
        package: &mut Package,
    ) {
        let mut rows = Rows::default();
        for row in &stock.rows {
            rows.push(
                row,
                "zones/sample.cszone",
                "zones/sample.csenv".into(),
                Vec::new(),
                context,
                report,
            )
            .unwrap();
        }
        rows.write(package).unwrap();
    }

    /// A synthetic `Zones.tbl` (51g §1, §2.5) of `ids` through the stock reader: a terrain file the client lacks, the
    /// check name `sample`, every other column zero, each other string a lone space (no file), each float 1.
    fn zones_table(ids: &[u32]) -> ko_formats::zones::ZonesTable {
        ko_formats::zones::ZonesTable::from_slice(&zones_bytes(ids)).unwrap()
    }

    /// MAP-141: each preload id is looked up in the monster table, then the NPC table; the assets of the looks rows
    /// they name are listed once each, and ids without an available looks asset are skipped. Without a converted
    /// looks table the list is empty and reported. The tables go through the stock readers.
    #[test]
    fn map_141_preload_looks_up_monsters_then_npcs() {
        use crate::test_support::{Client, tbl, text};
        use ko_formats::{tbl::Column, zones::MonsterList};

        let prototypes = |rows: &[(u32, u32)]| {
            let rows: Vec<_> = rows
                .iter()
                .map(|&(id, looks)| vec![Cell::U32(id), text("synthetic"), Cell::U32(looks)])
                .collect();
            tbl(&[Column::U32, Column::String, Column::U32], &rows)
        };
        let client = Client::new();
        client.file("data/mob_us.tbl", prototypes(&[(100, 7), (101, 7), (102, 999)]));
        client.file("data/npc_us.tbl", prototypes(&[(100, 8), (200, 8)]));
        let index = client.index();
        let mut bytes: Vec<u8> = [1_u32, 5].into_iter().flat_map(u32::to_le_bytes).collect();
        bytes.extend(
            [100_u32, 101, 200, 102, 300]
                .into_iter()
                .flat_map(u32::to_le_bytes),
        );
        let list = MonsterList::from_slice(&bytes).unwrap();
        let looks = TomlTable::from_iter([(
            "row".into(),
            toml::Value::try_from(
                [(7, "looks/7.cschr"), (8, "looks/8.cschr")].map(|(id, character)| {
                    BTreeMap::from([("id", toml::Value::from(id)), ("character", character.into())])
                }),
            )
            .unwrap(),
        )]);
        let mut package = Package::default();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let mut sources = Sources::default();
        let rows = Rows::new(&index, &mut sources, &mut report, &package, None);
        assert!(rows.preload("fixture.mob", &list, &mut report).is_empty());
        assert!(report.deviations.iter().any(|deviation| {
            deviation.requirement == "MAP-141"
                && deviation.reason == "preload is empty because no converted looks table is available"
        }));

        package
            .add(vec![
                ValidatedAsset::toml("tables/looks.toml", AssetKind::Table, Role::Both, &looks).unwrap(),
            ])
            .unwrap();
        let rows = Rows::new(&index, &mut sources, &mut report, &package, None);
        let preload = rows.preload("fixture.mob", &list, &mut report);
        assert_eq!(
            preload.iter().map(AssetId::as_str).collect::<Vec<_>>(),
            ["looks/7.cschr", "looks/8.cschr"]
        );
        for id in [102, 300] {
            let reason = format!("preload prototype {id} has no available looks asset");
            assert!(
                report.warnings.iter().any(|warning| warning.reason == reason),
                "{id}"
            );
        }
    }

    /// The bytes of `zones_table`'s file.
    fn zones_bytes(ids: &[u32]) -> Vec<u8> {
        use ko_formats::{tbl::Column, zones::ZONE_COLUMNS};

        let mut bytes: Vec<u8> = (ZONE_COLUMNS.len() as u32).to_le_bytes().into();
        for column in ZONE_COLUMNS {
            bytes.extend((column as u32).to_le_bytes());
        }
        bytes.extend((ids.len() as u32).to_le_bytes());
        for &id in ids {
            bytes.extend(id.to_le_bytes());
            for (index, column) in ZONE_COLUMNS.iter().enumerate().skip(1) {
                let text: &[u8] = match index {
                    1 => b"fixture/missing.gtd",
                    2 => b"sample",
                    // A lone space: no file (the minimap column reads it as none).
                    _ => b" ",
                };
                match column {
                    Column::String => {
                        bytes.extend((text.len() as u32).to_le_bytes());
                        bytes.extend(text);
                    }
                    Column::F32 => bytes.extend(1.0_f32.to_le_bytes()),
                    _ => bytes.extend([0; 4]),
                }
            }
        }
        obfuscate(bytes)
    }

    /// 51g §1's table obfuscation.
    fn obfuscate(mut bytes: Vec<u8>) -> Vec<u8> {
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

    /// MAP-716: only zone 710's row has `arrival_warp_list_only`; a synthetic `Zones.tbl` through the table writer.
    #[test]
    fn map_716_arrival_warp_list_only_in_710() {
        let stock = zones_table(&[210, 700, 710, 720]);
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let mut package = Package::default();
        write_rows(&stock, &context, &mut report, &mut package);
        let asset = package.asset(&SOURCE.parse().unwrap()).unwrap();
        let table: TomlTable = toml::from_str(std::str::from_utf8(&asset.bytes).unwrap()).unwrap();
        let flags: Vec<_> = table["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["id"].as_integer().unwrap(),
                    row["arrival_warp_list_only"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(flags, [(210, false), (700, false), (710, true), (720, false)]);
    }
}
