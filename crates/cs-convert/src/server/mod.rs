//! Conversion of the read-only server export (SVD-120).

#[cfg(test)]
mod approach;
mod c5;
mod c7;
pub(crate) mod clans;
pub(crate) mod companions;
pub(crate) mod contest;
pub(crate) mod events;
mod exchanges;
mod helper;
pub(crate) mod id_change;
pub(crate) mod island;
mod items;
pub(crate) mod lua_eval;
pub(crate) mod lua_quests;
pub(crate) mod lua_write;
pub(crate) mod power_ups;
pub(crate) mod premium;
pub(crate) use items::{item_table, resolves_item_number};
pub(crate) mod quests;
pub(crate) mod room_events;
mod siege;
mod surfaces;
pub(crate) mod tables;
mod templates;
/// A synthetic export with the required tables, for tests outside the server conversion.
#[cfg(test)]
pub(crate) use templates::menu_tests::export as test_export;
pub(crate) mod values;
pub(crate) mod war;
pub(crate) mod warp_texts;
pub(crate) mod zones;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use cs_formats::{terrain, zone::Zone};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::server_export::{Cell, Row, ServerExport, Severity, Table};
use serde::Serialize;

use crate::{
    asset::ValidatedAsset, index::ClientIndex, plugin::FormatResult, raw_table, report::Report,
    writer::Package,
};

/// KOP-183 (Q-1504): the quest-menu texts `quests.label_complete` and `nqp.quests.more` name (texts
/// 4230 and 4160), and NQS-048's `quests.label_npc_accept` and `quests.label_npc_decline` (texts 22 and 23, Q-1946);
/// an absent row is written empty and reported (MAP-499A).
const QUEST_CHOICE_LABELS: [&str; 4] = [
    "ko.quest_menu.4230",
    "ko.quest_menu.4160",
    "ko.quest_menu.22",
    "ko.quest_menu.23",
];

#[derive(Clone, Copy, Debug, Serialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NpcHostility {
    Peaceful,
    Literal,
}

pub(crate) struct ServerData {
    /// Root of the read-only export, for resolving classified map paths.
    pub(crate) root: PathBuf,
    /// Export after structural validation, row validation and duplicate selection.
    pub(crate) export: ServerExport,
    /// Policy used for NPC template aggression and attackability.
    pub(crate) hostility: NpcHostility,
    pub(crate) quest_random_rewards: quests::RandomRewards,
    pub(crate) councillor_entry: bool,
    /// Keys of templates successfully emitted in both engine tables.
    pub(crate) template_keys: BTreeSet<u32>,
    /// MAP-251 (Q-1235): templates whose stock look exists but has no usable character; their spawns are dropped.
    pub(crate) undrawable_templates: BTreeSet<u32>,
    pub(crate) neutral_town: bool,
    pub(crate) familiars_enabled: bool,
    pub(crate) stock_command_window: bool,
    pub(crate) preview_npcs: BTreeSet<u32>,
    pub(crate) fortune_npcs: BTreeSet<u32>,
    pub(crate) disguise_consume_opener: bool,
    pub(crate) rental_beginner_hours: u16,
    /// SVD-117 (Q-1332): the realm owner's rates file, read only when `--server-rates` names one.
    pub(crate) rates: Option<ko_formats::server_export::Rates>,
    /// SVD-145 (Q-1995): the other source the maps were taken from, and every zone's map; only with `--server-maps`.
    pub(crate) maps: Option<ko_formats::server_export::MapSubstitution>,
    /// MAP-909: the `--quest-scripts` files, by name in name order, with their bytes.
    pub(crate) quest_scripts: Vec<(String, Vec<u8>)>,
    /// The game's own wording found in the user's program files (`program_text`).
    pub(crate) program_texts: std::sync::Arc<crate::program_text::ProgramTexts>,
}

impl ServerData {
    pub(crate) fn new(root: PathBuf, export: ServerExport, hostility: NpcHostility) -> Self {
        Self {
            root,
            export,
            hostility,
            quest_random_rewards: quests::RandomRewards::Pick,
            councillor_entry: false,
            template_keys: BTreeSet::new(),
            undrawable_templates: BTreeSet::new(),
            neutral_town: false,
            familiars_enabled: true,
            stock_command_window: false,
            preview_npcs: BTreeSet::new(),
            fortune_npcs: BTreeSet::from([19005]),
            disguise_consume_opener: false,
            rental_beginner_hours: 24,
            rates: None,
            maps: None,
            quest_scripts: Vec::new(),
            program_texts: Default::default(),
        }
    }

    /// MAP-322 and MAP-482: type-5 kind 4 is a self-resurrection skill.
    /// MAP-322 (Q-1527): the `ITEM.Num` values whose shop group (`ITEM.SellingGroup`) is 231, which the stock server refuses to buy
    /// (code 7, 51p §3.4).
    pub(crate) fn unsellable_group_items(&self) -> BTreeSet<u32> {
        let Some(table) = self.export.tables.get("ITEM") else {
            return BTreeSet::new();
        };
        table
            .rows
            .iter()
            .filter(|row| integer(table, row, "SellingGroup") == 231)
            .filter_map(|row| u32::try_from(integer(table, row, "Num")).ok())
            .collect()
    }

    pub(crate) fn self_resurrection_skills(&self) -> BTreeSet<u32> {
        let (Some(main), Some(detail)) = (
            self.export.tables.get("MAGIC"),
            self.export.tables.get("MAGIC_TYPE5"),
        ) else {
            return BTreeSet::new();
        };
        let type_five: BTreeSet<_> = main
            .rows
            .iter()
            .filter(|row| integer(main, row, "Type1") == 5)
            .map(|row| integer(main, row, "MagicNum"))
            .collect();
        detail
            .rows
            .iter()
            .filter(|row| integer(detail, row, "Type") == 4)
            .map(|row| integer(detail, row, "iNum"))
            .filter(|skill| type_five.contains(skill))
            .filter_map(|skill| u32::try_from(skill).ok())
            .collect()
    }

    pub(crate) fn report(&self) -> ServerReport {
        let mut report = ServerReport {
            warp_texts: Vec::new(),
            warp_destinations: Vec::new(),
            lua_scripts: None,
            values_waiting: BTreeMap::new(),
            values_declared: BTreeMap::new(),
            room_dialogues: Vec::new(),
            clerks_bound: 0,
            exported: self.export.manifest.exported.clone(),
            hostility: self.hostility,
            quest_random_rewards: self.quest_random_rewards,
            councillor_entry: self.councillor_entry,
            familiars_enabled: self.familiars_enabled,
            stock_command_window: self.stock_command_window,
            disguise_consume_opener: self.disguise_consume_opener,
            rental_beginner_hours: self.rental_beginner_hours,
            findings: Vec::new(),
            c6_findings: Vec::new(),
            c7_rows: BTreeMap::new(),
            zones: None,
            absent_optional_tables: Vec::new(),
            accepted_not_read: self.export.accepted_not_read.clone(),
            unknown_files: self.export.unknown_files.clone(),
            not_converted: BTreeMap::from([
                (
                    ".smd heights and collision faces and their cell grid",
                    "SVD-121 uses the client terrain and collision",
                ),
                (
                    ".smd respawn areas outside the homelands",
                    "MAP-632 uses only homeland areas",
                ),
                (".smd objects of kinds 6, 8 and 9", "omitted by MAP-579"),
                // MAP-579: the listed items that no stock input the converter reads carries, so `not_convertible`
                // cannot count them.
                (
                    "quantity box (select kind 17, item 611111000)",
                    "not convertible (MAP-579); no stock input to count",
                ),
                (
                    "account-specific coupon eligibility and redemption history",
                    "not convertible (MAP-579); no stock input to count",
                ),
                (
                    "event timers and event entry (51r §2.7 0x5F)",
                    "not convertible (MAP-579); no stock input to count",
                ),
                (
                    "scheduled server events beyond the clock and weather (51r §4)",
                    "not convertible (MAP-579); no stock input to count",
                ),
                ("K_WARPINFO", "the stock server does not read it (51k §1.8)"),
                ("K_OBJECTEVENT", "the stock server does not read it (51k §1.9)"),
                (
                    "K_MONSTER and K_NPC strName, sAtk and byMoneyType",
                    "MAP-252 omits these columns",
                ),
                ("HOME second war point", "stock respawn does not use it (MAP-258)"),
                (
                    "world and login settings, notices and version table",
                    "realm and launcher configuration (MAP-264)",
                ),
                // MAP-887: the temple waves' leftovers, which nothing converts.
                (
                    "monster challenge script checks",
                    "the stock condition list names them, no script uses them (MAP-887)",
                ),
                (
                    "client event reply forms",
                    "nothing ties them to the temple waves (MAP-887, 51o §7.10)",
                ),
                (
                    "client extra war timers",
                    "nothing ties them to the temple waves (MAP-887, 51x §6.2)",
                ),
            ]),
            not_convertible: BTreeMap::new(),
            counts: self
                .export
                .tables
                .iter()
                .map(|(&name, table)| {
                    (
                        name,
                        TableCounts {
                            input_rows: table.input_rows,
                            kept_rows: table.rows.len(),
                            identical_duplicates: table.identical_duplicates,
                        },
                    )
                })
                .collect(),
            overlapping_ids: BTreeSet::new(),
            unused_templates: BTreeSet::new(),
            immobile_templates: BTreeSet::new(),
            small_marker_templates: 0,
            clamped_reach_templates: BTreeSet::new(),
            stock_symbol_caches_skipped: 0,
            c6_clan_windows: BTreeMap::new(),
            c6_clan_remaps: BTreeMap::new(),
            tables: BTreeSet::new(),
            quest_helper_rows: BTreeMap::new(),
            quest_variants: BTreeMap::new(),
            c6_client_rows: BTreeMap::new(),
            tables_waiting: BTreeMap::new(),
            service_recipe_counts: BTreeMap::new(),
            exchange_roulette: BTreeMap::new(),
            value_groups: BTreeSet::new(),
            profile_values: BTreeMap::new(),
            default_profile_values: BTreeMap::new(),
            missing_profile_keys: BTreeMap::new(),
            item_resolution: items::ItemResolution::default(),
            time_start: self.export.manifest.timer.map(|timer| {
                [
                    timer.year,
                    timer.month.into(),
                    timer.date.into(),
                    timer.hour.into(),
                ]
            }),
            rates_templates: None,
            level_curve: None,
            id_change: None,
            power_ups: Vec::new(),
        };
        for finding in &self.export.findings {
            if finding.reason.starts_with("optional table absent") {
                report.absent_optional_tables.push(finding.file.clone());
            }
            report.find(
                finding.severity,
                &finding.file,
                finding.line,
                finding.column.as_deref(),
                finding.reason.clone(),
            );
        }
        for &name in self.export.accepted_not_read.keys() {
            let reason = match name {
                "KNIGHTS_CAPE" => {
                    "stock does not read it; client Cloak.tbl supplies designs and prices (MAP-722)"
                }
                // MAP-887 (MAP-264).
                "EVENT_TRIGGER" => "stock does not start scripts from NPC talk (MAP-560)",
                "SERVER_RESOURCE" => {
                    "built-in texts use MAP-642; stock resource rows also feed temple announcements"
                }
                "MAGIC_TYPE9" => "stock does not load it; client Skill_Magic_9 supplies the data",
                _ => "stock does not read this export table (SVD-104)",
            };
            report.not_converted.entry(name).or_insert(reason);
        }
        report
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct ServerReport {
    /// 52 `[[warp]]` (Q-2288): the warps whose texts the strings writer resolves into English.
    #[serde(skip)]
    pub(crate) warp_texts: Vec<warp_texts::PendingWarp>,
    /// Q-2623: each written warp with a name, by zone then warp number: its zone, number, destination zone and name.
    #[serde(skip)]
    pub(crate) warp_destinations: Vec<(u16, u32, u16, String)>,
    /// MAP-909 to MAP-911: what the Lua quest scripts gave.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lua_scripts: Option<lua_quests::LuaReport>,
    /// KOP-346 to KOP-353: profile values the pinned schema does not declare, each with its value (the report's waiting
    /// profile keys).
    #[serde(skip)]
    pub(crate) values_waiting: BTreeMap<String, toml::Value>,
    /// Profile keys the pinned engine declares, with their values, for `values::write` to place (KOP-346 to KOP-353).
    #[serde(skip)]
    pub(crate) values_declared: BTreeMap<String, toml::Value>,
    /// KOP-354: the event captains' dialogues, for `room_events::write_dialogues`.
    #[serde(skip)]
    pub(crate) room_dialogues: Vec<toml::Value>,
    /// MAP-907: the stipend clerks given the clerk's dialogue.
    pub(crate) clerks_bound: usize,
    exported: Option<String>,
    hostility: NpcHostility,
    quest_random_rewards: quests::RandomRewards,
    councillor_entry: bool,
    familiars_enabled: bool,
    stock_command_window: bool,
    disguise_consume_opener: bool,
    rental_beginner_hours: u16,
    findings: Vec<Finding>,
    c6_findings: Vec<Finding>,
    c7_rows: BTreeMap<&'static str, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    zones: Option<zones::ZonesReport>,
    absent_optional_tables: Vec<PathBuf>,
    accepted_not_read: BTreeMap<&'static str, PathBuf>,
    /// SVD-105(2) (Q-2163): the source's files on none of SVD-105's lists, never opened.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unknown_files: Vec<PathBuf>,
    not_converted: BTreeMap<&'static str, &'static str>,
    /// MAP-579: the stock data that is not convertible, by count (`quests::write` adds the quest counts).
    pub(crate) not_convertible: BTreeMap<&'static str, usize>,
    counts: BTreeMap<&'static str, TableCounts>,
    overlapping_ids: BTreeSet<u32>,
    unused_templates: BTreeSet<u32>,
    immobile_templates: BTreeSet<u32>,
    small_marker_templates: usize,
    /// MAP-251 (Q-1561): templates whose `reach_radius` was clamped to 0–100 m.
    clamped_reach_templates: BTreeSet<u32>,
    stock_symbol_caches_skipped: usize,
    c6_clan_windows: BTreeMap<&'static str, usize>,
    c6_clan_remaps: BTreeMap<&'static str, &'static str>,
    pub(crate) tables: BTreeSet<String>,
    pub(crate) quest_helper_rows: BTreeMap<u32, Vec<i64>>,
    pub(crate) quest_variants: BTreeMap<u32, usize>,
    pub(crate) c6_client_rows: BTreeMap<&'static str, usize>,
    pub(crate) tables_waiting: BTreeMap<&'static str, &'static str>,
    service_recipe_counts: BTreeMap<&'static str, usize>,
    #[serde(skip)]
    pub(crate) exchange_roulette: BTreeMap<String, Vec<u32>>,
    pub(crate) value_groups: BTreeSet<String>,
    profile_values: BTreeMap<String, ValueSource>,
    default_profile_values: BTreeMap<String, ValueSource>,
    missing_profile_keys: BTreeMap<String, ValueSource>,
    item_resolution: items::ItemResolution,
    /// KOP-192 (SVD-101, Q-1549): the manifest's `timer` as `time.start`'s year, month, day and hour; absent
    /// without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) time_start: Option<[u32; 4]>,
    /// SVD-117: how many templates the rates file set; absent without `--server-rates`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rates_templates: Option<usize>,
    /// MAP-259 (Q-1331): where the level curve came from and the levels whose two sources differ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) level_curve: Option<tables::LevelCurve>,
    /// MAP-899 (Q-1933): the ID change's NPC and choice as bound, or why nothing was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) id_change: Option<id_change::IdChange>,
    /// MAP-899A (Q-2301): NPC 16085's power-up quests as bound, or why one was not.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) power_ups: Vec<power_ups::PowerUpQuest>,
}

#[derive(Debug, Serialize)]
struct ValueSource {
    value: toml::Value,
    source: &'static str,
}

#[derive(Debug, Serialize)]
struct TableCounts {
    input_rows: usize,
    kept_rows: usize,
    identical_duplicates: usize,
}

#[derive(Debug)]
struct Finding {
    severity: &'static str,
    file: PathBuf,
    line: usize,
    column: Option<String>,
    reason: String,
}

/// CONV-086: the codes of a server finding, by its severity.
pub(crate) const ROW_REFUSED: &str = "server_row_refused";
pub(crate) const ROW_ADJUSTED: &str = "server_row_adjusted";

impl Serialize for Finding {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("Finding", 7)?;
        state.serialize_field("severity", self.severity)?;
        state.serialize_field("file", &ko_formats::paths::slash(&self.file))?;
        state.serialize_field("line", &self.line)?;
        state.serialize_field("column", &self.column)?;
        let code = if self.severity == "error" {
            ROW_REFUSED
        } else {
            ROW_ADJUSTED
        };
        crate::codes::serialize_code(&mut state, code, &self.reason)?;
        state.serialize_field("reason", &self.reason)?;
        state.end()
    }
}

impl ServerReport {
    /// Whether the profile key is written, or is to be (the declared event room keys).
    pub(crate) fn writes(&self, key: &str) -> bool {
        self.values_declared.contains_key(key) || self.profile_values.contains_key(key)
    }

    fn c6_find(
        &mut self,
        severity: Severity,
        file: &Path,
        line: usize,
        column: Option<&str>,
        reason: impl Into<String>,
    ) {
        self.c6_findings.push(Finding {
            severity: match severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            },
            file: file.to_owned(),
            line,
            column: column.map(str::to_owned),
            reason: reason.into(),
        });
    }

    fn c6_row_warning(&mut self, table: &Table, row: &Row, column: &str, reason: &str) {
        self.c6_find(Severity::Warning, &table.file, row.line, Some(column), reason);
    }

    pub(crate) fn missing_c6_text(&mut self, id: u32, reason: &str) {
        self.c6_find(
            Severity::Warning,
            std::path::Path::new("data/texts_us.tbl"),
            0,
            None,
            format!("{reason} ko.text.{id}; written empty"),
        );
    }

    /// A client-table error found by the server conversion (MAP-549, Q-1567), listed with its findings.
    pub(crate) fn c6_error(&mut self, table: &str, reason: impl Into<String>) {
        self.c6_find(Severity::Error, std::path::Path::new(table), 0, None, reason);
    }

    pub(crate) fn has_errors(&self) -> bool {
        self.findings.iter().any(|finding| finding.severity == "error")
    }

    pub(crate) fn find(
        &mut self,
        severity: Severity,
        file: &Path,
        line: usize,
        column: Option<&str>,
        reason: impl Into<String>,
    ) {
        self.findings.push(Finding {
            severity: match severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            },
            file: file.to_owned(),
            line,
            column: column.map(str::to_owned),
            reason: reason.into(),
        });
    }

    fn row_warning(&mut self, table: &Table, row: &Row, column: &str, reason: impl Into<String>) {
        self.find(Severity::Warning, &table.file, row.line, Some(column), reason);
    }
}

pub(crate) fn convert(
    data: &mut ServerData,
    index: &ClientIndex,
    raw: &raw_table::Sources,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<BTreeMap<String, String>> {
    let report = report.server.as_mut().expect("server report initialized");
    // MAP-905: the island's monument templates, for a source without them whose client has zone 640.
    let client_has_island = crate::profile::skill_tables::package_rows(package, "zones")?
        .iter()
        .any(|row| row.get("id").and_then(toml::Value::as_integer) == Some(i64::from(island::ZONE)));
    island::supply_templates(&mut data.export, client_has_island, report);
    // MAP-904: the contest's monument and gate templates, for a source that lacks them.
    contest::supply_templates(&mut data.export, report);
    let engine = cs_profile::engine::engine_tables()?;
    let item_table = items::item_table(package, "items")?;
    let item_table = item_table.as_ref();
    let (drop_ids, recipes) = tables::write_drops(data, raw, report, package, &engine, item_table)?;
    items::report_waiting(&engine, report);
    items::report_item_resolution(data, package, item_table, report)?;
    let mut strings = templates::write(data, index, raw, report, package, &engine, &drop_ids)?;
    let zone_table_id: AssetId = "tables/zones.toml".parse()?;
    let mut zone_table = package
        .asset(&zone_table_id)
        .map(|asset| -> FormatResult<ClientZones> { Ok(toml::from_str(std::str::from_utf8(&asset.bytes)?)?) })
        .transpose()?
        .unwrap_or_default();
    let numbering = zones::ZoneNumbering::for_export(zone_table.row.iter().map(|row| row.id), &data.export);
    let mut dialogue = events::Dialogue::load(index)?;
    // MAP-552 (Q-2189): the item table is written before the zones' scripts convert.
    dialogue.read_stacks(package)?;
    dialogue.read_skills(package)?;
    // MAP-909 to MAP-911: the Lua quest scripts, evaluated and written, and the quests that use them; written once the
    // engine declares `quest_scripts.choose_event`, else counted.
    let mut lua_chosen = lua_quests::Chosen::default();
    let mut lua_events = Vec::new();
    if !data.quest_scripts.is_empty() {
        let exchange_table = exchanges::Exchange::all(data.export.tables.get("ITEM_EXCHANGE"));
        // MAP-911: the server's helper rows when it has them, else the client's.
        let (rows, rows_from) = match data.export.tables.get("QUEST_HELPER") {
            Some(table) => (quests::server_helper_rows(table), "server"),
            None => (quests::helper_rows(index)?, "client"),
        };
        let (mut lua, chosen) = lua_quests::convert(
            &data.quest_scripts,
            &dialogue,
            &rows,
            &exchange_table,
            &data.template_keys,
        );
        if !lua_quests::declared(&engine) {
            if !lua.quests_scripted.is_empty() {
                report
                    .tables_waiting
                    .insert("quest_scripts.choose_event", "MAP-911 (Q-2695)");
            }
        } else {
            match lua_quests::loaded(&chosen.events) {
                Ok(events) => {
                    lua.in_package = true;
                    lua_events = events;
                    lua_chosen = chosen;
                }
                Err(why) => report.find(
                    Severity::Error,
                    std::path::Path::new("quest scripts"),
                    0,
                    None,
                    format!("MAP-911: the scripts' events don't load, so none is written: {why}"),
                ),
            }
        }
        lua.helper_rows_from = rows_from;
        report.lua_scripts = Some(lua);
    }
    // MAP-905: flags 0–6's areas, where the island's monuments are placed.
    let island_areas = war::island_areas(index, package, &zone_table.row)?;
    let mut output = convert_zones(
        data,
        &numbering,
        &zone_table,
        package,
        &dialogue,
        &island_areas,
        lua_events,
    )?;
    // MAP-910: the scripts' events, their zone changes placed.
    let lua_events = std::mem::take(&mut output.global_events);
    object_npc_looks(&output.object_npc_templates, report, package)?;
    let clan_creation_available = output.zone_servers.keys().any(|&zone| zone < 100);
    // MAP-144 (Q-2099): stock 101's zone, before parts of `output` move out.
    let national_zone = output.war_zone(101);
    items::write_recipes(data, report, package, item_table, recipes, raw)?;
    items::write_companion_tables(&engine, clan_creation_available, package, report)?;
    strings.extend(dialogue.strings.clone());
    for key in QUEST_CHOICE_LABELS {
        strings.entry(key.into()).or_insert_with(|| {
            report.find(
                Severity::Warning,
                std::path::Path::new("data/Quest_Menu_us.tbl"),
                0,
                None,
                format!("MAP-499A missing text {key}"),
            );
            String::new()
        });
    }
    let mut quest_events = quests::write(
        index,
        data,
        &dialogue,
        &mut strings,
        package,
        report,
        &lua_chosen.choose_event,
    )?;
    // Q-2268: the events that open a quest giver's own talk after its list join the authored events.
    let talk_events = quests::bind_npcs(
        data,
        index,
        &output,
        &dialogue,
        quests::quest_portrait_declared(&engine),
        &mut strings,
        report,
        package,
    )?;
    quest_events.extend(talk_events);
    // MAP-911: the scripts' greetings replace the NPCs' talk, and their events join the global set.
    lua_quests::write_greetings(&lua_chosen.greetings, package, report)?;
    lua_quests::write_effect_events(package, &lua_chosen)?;
    quest_events.extend(lua_events);
    items::write_shops(data, raw, report, package, item_table)?;
    c5::write(data, report, package)?;
    clans::write(index, raw, &output, &mut strings, report, package)?;
    premium::write(package, report)?;
    war::write(
        data,
        index,
        &zone_table.row,
        &output,
        &mut strings,
        report,
        package,
    )?;
    // KOP-346 to KOP-353: the event rooms, as waiting profile keys.
    let exchange_rows = room_events::exchange_rows(data.export.tables.get("ITEM_EXCHANGE"));
    room_events::write(&numbering, &output, &exchange_rows, package, report)?;
    // KOP-355, KOP-356, MAP-904: the contest, as waiting profile keys.
    contest::write(
        &numbering,
        &output,
        data.export
            .tables
            .get("ITEM_EXCHANGE")
            .and_then(|table| exchanges::Exchange::row(table, contest::CRYSTAL_EXCHANGE))
            .as_ref(),
        &mut strings,
        package,
        report,
    )?;
    // MAP-903, ENT-084: the walkable looks lean open.
    surfaces::write_lean(package, report)?;
    tables::write_zone_roles(&output, report, package)?;
    tables::write(data, raw, &numbering, &output, report, package, &engine)?;
    for failure in &output.report.failed_maps {
        let severity = if failure
            .file
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("evt"))
        {
            Severity::Warning
        } else {
            Severity::Error
        };
        report.find(severity, &failure.file, 1, None, failure.reason.clone());
    }
    strings.extend(output.strings);
    report.warp_texts.extend(output.warp_texts.iter().cloned());
    for (&zone, server) in &output.zone_servers {
        let mut warps: Vec<_> = server.warps.iter().filter(|warp| warp.name.is_some()).collect();
        warps.sort_by_key(|warp| warp.id);
        report.warp_destinations.extend(
            warps
                .into_iter()
                .map(|warp| (zone, warp.id, warp.to_zone, warp.name.clone().unwrap_or_default())),
        );
    }
    for row in &mut zone_table.row {
        war::zone_columns(row, data.neutral_town);
        if let Ok(id) = u16::try_from(row.id)
            && output.zone_servers.contains_key(&id)
        {
            row.server = Some(format!("zones/{id}.cszsrv").parse()?);
        }
    }
    if !zone_table.row.is_empty() {
        package.replace(ValidatedAsset::toml(
            zone_table_id.as_str(),
            AssetKind::Table,
            Role::Both,
            &zone_table,
        )?)?;
    }
    package.add(
        output
            .assets
            .into_iter()
            .map(ValidatedAsset::new)
            .collect::<Result<_, _>>()?,
    )?;
    quests::add_events(package, quest_events)?;
    // KOP-354: the captains' dialogues join the global event set, before the exchange events they run are written.
    room_events::write_dialogues(std::mem::take(&mut report.room_dialogues), package, report)?;
    // MAP-907: the stipend clerks' dialogue and the replies of `ranking_pay`.
    premium::write_clerks(
        package,
        events::text_missing(&dialogue, premium::FIRST_REPLY_TEXT),
        !events::text_missing(&dialogue, "ko.quest_talk.4150"),
        report,
    )?;
    // CONV-076 (Q-2357): a server and a client that both hold quests, and none in the package, end with a warning.
    if let Some(why) = quests::none_converted(index, package, &events::quests_named(package)?)? {
        report.find(
            Severity::Warning,
            std::path::Path::new("tables/quests.toml"),
            0,
            None,
            format!("CONV-076 (Q-2357): this package has no quests: {why}"),
        );
    }
    // MAP-552 (Q-2074): the exchange events the scripts run, before the names they hold are checked.
    for (set, reason) in exchanges::write(data.export.tables.get("ITEM_EXCHANGE"), package)? {
        report.find(Severity::Warning, std::path::Path::new(&set), 0, None, reason);
    }
    for (set, reason) in events::drop_names_the_package_lacks(package)? {
        report.find(Severity::Warning, std::path::Path::new(&set), 0, None, reason);
    }
    c7::write(&numbering, national_zone, &data.preview_npcs, report, package)?;
    c7::bind_fortune_npcs(data, package, report)?;
    if output.report.id_index_waiting {
        report.tables_waiting.insert("spawn.id_index", "MAP-255 (Q-2014)");
    }
    count_not_convertible(&data.export, &output.report, report);
    report.zones = Some(output.report);
    values::write(
        helper::values(|zone| output.zone_servers.contains_key(&zone))?,
        report,
        package,
    )?;
    package.add(vec![world_weather()?])?;
    events::write_coupons(data, package, report)?;
    events::write_script_rules(package)?;
    report.findings.sort_by(|a, b| {
        (&a.file, a.line, &a.column, a.severity, &a.reason)
            .cmp(&(&b.file, b.line, &b.column, b.severity, &b.reason))
    });
    Ok(strings)
}

/// MAP-251, MAP-553 (Q-1610): a template spawned as an object NPC gets `look` null, as the stock client draws only
/// its zone object; it is no longer an unused template (MAP-253).
fn object_npc_looks(
    templates: &BTreeSet<u32>,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    if templates.is_empty() {
        return Ok(());
    }
    report.unused_templates.retain(|id| !templates.contains(id));
    let mut rows = crate::profile::skill_tables::package_rows(package, "npc_templates")?;
    for row in &mut rows {
        if row
            .get("id")
            .and_then(toml::Value::as_integer)
            .and_then(|id| u32::try_from(id).ok())
            .is_some_and(|id| templates.contains(&id))
        {
            row.remove("look");
        }
    }
    package.replace(ValidatedAsset::toml(
        "tables/npc_templates.toml",
        AssetKind::Table,
        Role::Both,
        &toml::Table::from_iter([(
            "row".to_owned(),
            toml::Value::Array(rows.into_iter().map(toml::Value::Table).collect()),
        )]),
    )?)
}

/// MAP-579: the export's trap tiles (`EVENT` rows of type 3, 51r §4.3, which the export reader skips with a finding
/// each) and the `.smd` objects of kinds 6, 8 and 9 (listed per map in the zones report), which are not convertible,
/// by count.
fn count_not_convertible(export: &ServerExport, zones: &zones::ZonesReport, report: &mut ServerReport) {
    let traps = export
        .findings
        .iter()
        .filter(|finding| finding.reason == ko_formats::server_export::TRAP_EVENT_SKIPPED)
        .count();
    let objects = zones
        .unconverted_map_objects
        .iter()
        .map(|objects| objects.count)
        .sum();
    report.not_convertible.extend([
        ("trap tiles (EVENT type 3)", traps),
        ("map objects of kinds 6, 8 and 9", objects),
    ]);
}

/// KOP-192's world weather (MAP-559): 10,201 hourly rolls, rain on r < 5 and fine otherwise, hazy above amount 70.
/// `weather.timing` is `game_hour`, so the file carries no `interval` (NQS-112, Q-1530).
const WORLD_WEATHER: &str = r#"format = 1

[weather]
presets = [
    { id = 2, weight = 505, intensity = [0, 100] },
    { id = 1, weight = 6816, intensity = [0, 0] },
    { id = 1, weight = 2880, intensity = [35, 50] },
]
"#;

fn world_weather() -> FormatResult<ValidatedAsset> {
    ValidatedAsset::new(crate::asset::Asset {
        id: cs_profile::engine::environment::WORLD_WEATHER_FILE.parse()?,
        kind: AssetKind::Profile,
        role: cs_profile::engine::environment::WORLD_WEATHER_ROLE,
        bytes: WORLD_WEATHER.as_bytes().to_vec(),
    })
}

#[derive(Default, serde::Deserialize, Serialize)]
struct ClientZones {
    row: Vec<ClientZoneRow>,
}

#[derive(serde::Deserialize, Serialize)]
struct ClientZoneRow {
    id: u32,
    zone: AssetId,
    #[serde(skip_serializing_if = "Option::is_none")]
    server: Option<AssetId>,
    #[serde(flatten)]
    columns: toml::Table,
}

fn convert_zones(
    data: &ServerData,
    numbering: &zones::ZoneNumbering,
    rows: &ClientZones,
    package: &Package,
    dialogue: &events::Dialogue,
    island_areas: &[Option<[f32; 4]>],
    global_events: Vec<cs_formats::events::Event>,
) -> FormatResult<zones::ZonesOutput> {
    let mut worlds = BTreeMap::new();
    let mut terrains = BTreeMap::new();
    for row in &rows.row {
        if worlds.contains_key(&row.zone) {
            continue;
        }
        let asset = package
            .asset(&row.zone)
            .ok_or("converted zone asset is missing")?;
        let world = Zone::from_slice(&asset.bytes)?;
        let terrain_id: AssetId = world.header.terrain.parse()?;
        if let std::collections::btree_map::Entry::Vacant(entry) = terrains.entry(terrain_id.clone())
            && let Some(asset) = package.asset(&terrain_id)
        {
            entry.insert(terrain::read(&asset.bytes)?);
        }
        worlds.insert(row.zone.clone(), (world, terrain_id));
    }
    let client_zones = rows
        .row
        .iter()
        .filter_map(|row| {
            let id = u16::try_from(row.id).ok()?;
            let (zone, terrain_id) = &worlds[&row.zone];
            Some((
                id,
                zones::ClientZoneData {
                    zone,
                    terrain: terrains.get(terrain_id)?,
                },
            ))
        })
        .collect();
    // MAP-251 (Q-1235): a template the stock client can't draw keeps no `K_NPCPOS` spawns.
    zones::convert(
        &data.export,
        numbering,
        &data.root,
        data.maps.as_ref(),
        &client_zones,
        &data.template_keys,
        &data.undrawable_templates,
        &zones::still_templates(package)?,
        dialogue,
        Some(package),
        island_areas,
        global_events,
    )
}

fn integer(table: &Table, row: &Row, column: &str) -> i32 {
    match table.cell(row, column).expect("export schema column") {
        Cell::Integer(value) => *value,
        _ => unreachable!("expected integer: {column}"),
    }
}

fn map_cell(value: &Cell) -> toml::Value {
    match value {
        Cell::Integer(value) => (*value).into(),
        Cell::Real(value) => (*value).into(),
        Cell::Text(value) => value.clone().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MAP-251, MAP-553 (Q-1610): a template spawned as an object NPC is written with `look` null (the anvil
    /// 105001 of the stock town); other templates keep theirs, and the object NPC is no longer an unused template.
    #[test]
    fn map_251_553_object_npc_templates_get_no_look_q_1610() {
        let server = tempfile::tempdir().unwrap();
        let mut data = ServerData::new(
            server.path().into(),
            templates::menu_tests::export(server.path(), &[(5001, 24), (7, 21)], &[]),
            NpcHostility::Literal,
        );
        let mut report = data.report();
        let mut package = Package::default();
        let row = |id: i64, look: i64| {
            toml::Table::from_iter([("id".to_owned(), id.into()), ("look".to_owned(), look.into())])
        };
        tables::write_source(
            "npc_templates",
            Role::Both,
            vec![row(100_007, 7), row(105_001, 5001)],
            &mut package,
            &mut report,
        )
        .unwrap();
        data.template_keys.extend([100_007, 105_001]);
        report.unused_templates = data.template_keys.clone();
        object_npc_looks(&BTreeSet::from([105_001]), &mut report, &mut package).unwrap();

        let rows = crate::profile::skill_tables::package_rows(&package, "npc_templates").unwrap();
        let look = |id: i64| {
            rows.iter()
                .find(|row| row["id"].as_integer() == Some(id))
                .unwrap()
                .get("look")
                .and_then(toml::Value::as_integer)
        };
        assert_eq!((look(100_007), look(105_001)), (Some(7), None));
        assert_eq!(report.unused_templates, BTreeSet::from([100_007]));
    }

    /// MAP-887: the report names the temple waves' unconverted leftovers (the script checks, the client's reply
    /// forms and its extra war timers), and `EVENT_TRIGGER` when the export holds it; without that table only the
    /// three fixed lines are written.
    #[test]
    fn map_887_temple_leftovers_are_reported_as_not_converted() {
        let report = |accepted: &[&'static str]| {
            let data = ServerData::new(
                PathBuf::new(),
                ServerExport {
                    manifest: Default::default(),
                    tables: Default::default(),
                    maps: Vec::new(),
                    quests: Vec::new(),
                    unknown_files: Vec::new(),
                    accepted_not_read: accepted
                        .iter()
                        .map(|&name| (name, PathBuf::from(format!("{name}.csv"))))
                        .collect(),
                    findings: Vec::new(),
                    backup: None,
                },
                NpcHostility::Literal,
            );
            serde_json::to_value(data.report()).unwrap()["not_converted"].clone()
        };
        let lines = [
            (
                "monster challenge script checks",
                "the stock condition list names them, no script uses them (MAP-887)",
            ),
            (
                "client event reply forms",
                "nothing ties them to the temple waves (MAP-887, 51o §7.10)",
            ),
            (
                "client extra war timers",
                "nothing ties them to the temple waves (MAP-887, 51x §6.2)",
            ),
        ];
        let without = report(&[]);
        let with = report(&["EVENT_TRIGGER"]);
        for (key, reason) in lines {
            assert_eq!(without[key], reason);
            assert_eq!(with[key], reason);
        }
        assert!(without.get("EVENT_TRIGGER").is_none());
        assert_eq!(
            with["EVENT_TRIGGER"],
            "stock does not start scripts from NPC talk (MAP-560)"
        );
    }

    /// TST-044 (Q-1530): KOP-192's world weather is written with MAP-559's presets and no `interval`, and loads with
    /// `weather.timing = game_hour`.
    #[test]
    fn kop_192_map_559_world_weather_without_interval_q_1530() {
        let validated = world_weather().unwrap();
        let asset = validated.asset();
        assert_eq!(
            asset.id.as_str(),
            cs_profile::engine::environment::WORLD_WEATHER_FILE
        );
        assert_eq!(asset.role, Role::Server);
        assert_eq!(asset.bytes, WORLD_WEATHER.as_bytes());
        let weather = cs_formats::zone_server::parse_world_weather(WORLD_WEATHER.as_bytes()).unwrap();
        assert_eq!(weather.interval, None);
        let presets: Vec<_> = weather
            .presets
            .iter()
            .map(|preset| (preset.id, preset.weight, preset.intensity))
            .collect();
        assert_eq!(
            presets,
            [
                (2, 505.0, [0.0, 100.0]),
                (1, 6_816.0, [0.0, 0.0]),
                (1, 2_880.0, [35.0, 50.0]),
            ]
        );
        assert_eq!(presets.iter().map(|preset| preset.1).sum::<f32>(), 10_201.0);

        let manifest = format!(
            "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['weather']",
            cs_profile::PROFILE_API
        );
        let source = cs_profile::MemorySource::new()
            .with(cs_profile::MANIFEST_ID, manifest.into_bytes())
            .with(
                "profile/weather.toml",
                "scope = \"world\"\ntiming = \"game_hour\"\n",
            )
            .with(cs_profile::engine::environment::WORLD_WEATHER_FILE, WORLD_WEATHER);
        let profile = cs_profile::Profile::load(
            &source,
            &cs_profile::engine::profile_schema().unwrap(),
            &cs_profile::engine::engine_tables().unwrap(),
        )
        .unwrap();
        assert_eq!(profile.str("weather.timing"), Some("game_hour"));
        assert_eq!(profile.world_weather(), Some(&weather));
    }

    // MAP-579 (51r §4.3): the export's trap tiles (`EVENT` rows of type 3) and the `.smd` objects of kinds 6, 8 and 9
    // are reported by count under `not_convertible`, beside the quest counts of `quests::write`; the listed items no
    // stock input carries are named under `not_converted`.
    #[test]
    fn map_579_trap_tiles_and_map_objects_are_reported_by_count() {
        let server = tempfile::tempdir().unwrap();
        let export = templates::menu_tests::export(
            server.path(),
            &[],
            &["1,2,1,21,100,100", "1,3,3,0,0,0", "2,4,3,0,0,0", "2,5,2,0,0,0"],
        );
        let data = ServerData::new(server.path().into(), export, NpcHostility::Literal);
        let mut report = data.report();
        let object = |map: &str, kind, count| zones::UnconvertedMapObject {
            map: map.into(),
            kind,
            count,
        };
        let zones = zones::ZonesReport {
            unconverted_map_objects: vec![
                object("a.smd", 6, 2),
                object("a.smd", 9, 1),
                object("b.smd", 8, 4),
            ],
            ..Default::default()
        };
        count_not_convertible(&data.export, &zones, &mut report);
        let json = serde_json::to_value(&report).unwrap();
        // The listed items with no stock input to count are named under `not_converted`.
        for item in [
            "quantity box (select kind 17, item 611111000)",
            "account-specific coupon eligibility and redemption history",
            "event timers and event entry (51r §2.7 0x5F)",
            "scheduled server events beyond the clock and weather (51r §4)",
        ] {
            assert_eq!(
                json["not_converted"][item],
                "not convertible (MAP-579); no stock input to count"
            );
            assert!(json["not_convertible"].get(item).is_none());
        }
        let counts = json["not_convertible"].clone();
        assert_eq!(
            counts,
            serde_json::json!({
                "trap tiles (EVENT type 3)": 2,
                "map objects of kinds 6, 8 and 9": 7,
            })
        );
    }
}
