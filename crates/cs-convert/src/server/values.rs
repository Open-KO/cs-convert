//! KOP-040 server profile settings supported by the pinned engine.

use std::collections::BTreeMap;

use cs_pack_core::{AssetKind, Role};
use toml::{Table, Value};

use super::{ServerReport, ValueSource};
use crate::{plugin::FormatResult, writer::Package};

const VALUES: &str = r#"
[characters]
delete = false
# KOP-104 (Q-1126): the stock creation gives no items.
start_equipment = "none"
# CHA-011 (Q-1841): positions in metres, written as floats so every server reads them.
start = [
  { nation = 1, zone = 210, position = [817.0, -511.0] },
  { nation = 2, zone = 210, position = [817.0, -511.0] },
]

[npc]
think_interval = 0.1
activity_region = 48
activity_refresh = 10
day_start = 5
day_end = 21
move_on_failed_chase = true
reserve_chase_slots = true
step_time = 1.5
reach_truncate = true
reach_less_radius = true
ranged_reach = 30
# WLD-060 (Q-1455): the stock monster program holds every height as 0.
distance = "horizontal"
# WLD-061 (Q-1456): the stock leash tests the chase point.
leash_from = "chase_point"
give_up = "stand"
return_heal = false
ignore_protected = true
guard_players_first = true
search_scope = "region_block"
search_pick = "farthest"
search_filter_late = true
forget_on_empty_search = true
assist_search_regions = true
ranged_vs_npc = false
count_npc_overkill = true
corpse_time = 0
talk_action = 20
[emote]
allowed = [1, 2, 3, 11, 12, 13]
[wander]
needs_search_range = true
origin = "cycle"
direction = "quadrant"
quadrant = [1, -1]
# WLD-054 (Q-1458): routes over walkable tiles only from outside the spawn area.
route = "outside_area"
[regen]
interval = 5
npc_interval = 10
# KOP-066 (WLD-098, Q-2008): the stock server ticks only when a client message arrives, and an idle stock client sends
# its alive packet every 10 s.
check = "client"
alive_interval = 10
[combat]
player_radius = 1.0
protect_own_nation = false
reach_slack = 1.0
# WLD-081 (Q-1125): the stock server reports the target's HP after every strike and skill hit, and its poll reply
# carries no change.
target_hp_push = true
target_hp_reply_change = "zero"
[spawn]
respawn_min = 15
respawn_substitute = 30
min_span = 2
whole_metres = true
placement_tries = 500
[level]
experience_mode = "per_level"
single_step = true
cap_at_row = true
skip_pending_rewards = true
max = 80
can_lose = true
lose_min = 6
[respawn]
sources = ["saved_bind", "table", "start"]
protect_time = 15
# WLD-097 (Q-1468): the stock server also protects a player entering the game or arriving in another zone.
protect_on = ["respawn", "enter", "zone_change"]
[stats]
hp_floor = 5
[chat]
say_range = 32
shout_scope = "interest"
shout_mp_percent = 20
[gm]
# KOP-097 (GM-002, Q-1585): the stock client draws a game master only after VIEW, so a session starts invisible.
start_invisible = true
"#;

// KOP-040 names these stock values as engine defaults.
const DEFAULTS: &str = r#"
[wander]
player_radius = 100
offset_min = 3
offset_max = 7
return_every = 3
max_from_home = 50
cut_to = 40
max_goal = 100
[npc]
chase_slots = 8
chase_gap = 2
melee_reach = 3
react_fight_factor = 2
ignore_gm = true
damage_list_size = 5
heal_threshold = 0.9
[leash]
search_extra = 2
react_extra = 10
react_max = 100
[combat]
radius_share = 0.5
gm_immune = true
[level]
refill = true
[regen]
pause_protected = true
"#;

pub(crate) fn leaves(schema: &cs_profile::ProfileSchema, values: Table) -> Vec<(String, Value)> {
    let mut result = Vec::new();
    let mut pending: Vec<_> = values.into_iter().collect();
    while let Some((key, value)) = pending.pop() {
        if schema.entry(&key).is_none()
            && let Value::Table(fields) = value
        {
            pending.extend(
                fields
                    .into_iter()
                    .map(|(name, value)| (format!("{key}.{name}"), value)),
            );
        } else {
            result.push((key, value));
        }
    }
    result
}

/// Puts a declared key's value into the profile file its schema entry names, under its path in that file, and returns
/// its value group; `None` for an undeclared key. A split group's server-marked keys name their `profile/world/` file
/// (PKG-034, Q-1532).
pub(crate) fn place<'a>(
    schema: &'a cs_profile::ProfileSchema,
    files: &mut BTreeMap<String, Table>,
    name: &str,
    value: Value,
) -> Option<&'a str> {
    let entry = schema.entry(name)?;
    let group = entry.group();
    let field = name
        .strip_prefix(group)
        .and_then(|suffix| suffix.strip_prefix('.'))
        .unwrap_or(name);
    let mut table = files.entry(entry.file()).or_default();
    let mut parts = field.split('.').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_some() {
            table = table
                .entry(part.to_owned())
                .or_insert_with(|| Value::Table(Table::new()))
                .as_table_mut()
                .expect("profile group");
        } else {
            table.insert(part.to_owned(), value.clone());
        }
    }
    Some(group)
}

/// KOP-191 (KOP-040, WAR-005): with the war rules' `nation_homes` table converted, `invaded_home` follows
/// `saved_bind` in `respawn.sources`.
fn add_invaded_home(values: &mut Table) {
    let sources = values["respawn"]["sources"]
        .as_array_mut()
        .expect("respawn sources");
    let after = sources
        .iter()
        .position(|source| source.as_str() == Some("saved_bind"))
        .map_or(0, |at| at + 1);
    sources.insert(after, "invaded_home".into());
}

/// Removes `position` from every `characters.start` row, so the server places a new character at its zone's own start.
fn drop_start_positions(values: &mut Table) {
    if let Some(rows) = values
        .get_mut("characters")
        .and_then(|characters| characters.get_mut("start"))
        .and_then(Value::as_array_mut)
    {
        for row in rows.iter_mut().filter_map(Value::as_table_mut) {
            row.remove("position");
        }
    }
}

pub(super) fn write(
    helper_values: Table,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    write_declared(
        &cs_profile::engine::profile_schema()?,
        helper_values,
        report,
        package,
    )
}

/// [`write`] against `schema`: the keys it declares are written, the others reported as missing.
fn write_declared(
    schema: &cs_profile::ProfileSchema,
    helper_values: Table,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    let mut files = BTreeMap::<String, Table>::new();
    for (key, value) in leaves(schema, toml::from_str(DEFAULTS)?) {
        let source = ValueSource {
            value,
            source: "KOP-040 stock engine default",
        };
        if schema.entry(&key).is_some() {
            report.default_profile_values.insert(key, source);
        } else {
            report.missing_profile_keys.insert(key, source);
        }
    }
    let mut quest_values: Table = toml::from_str(include_str!("quests_party.toml"))?;
    quest_values["ko"]["scripts"]["councillor_entry"] = report.councillor_entry.into();
    super::quests::beginner_values(&mut quest_values, package)?;
    let has_nations = package.asset(&"tables/nations.toml".parse()?).is_some();
    let mut values: Table = toml::from_str(VALUES)?;
    // CONV-062: `characters.start`'s positions are the 1534 map's. A client of another version has its own map for the
    // zone (1.298's zone 210 is 512 m wide, so 817 m is off it), so its characters start at the zone's own start.
    if package
        .asset(&cs_profile::schema_file_id(crate::raw_table::CLIENT_VERSION).parse()?)
        .is_some()
    {
        drop_start_positions(&mut values);
    }
    if package.asset(&"tables/nation_homes.toml".parse()?).is_some() {
        add_invaded_home(&mut values);
    }
    for (name, value) in leaves(schema, values)
        .into_iter()
        .chain(leaves(schema, quest_values))
        .chain(leaves(schema, helper_values))
        .chain(leaves(schema, crate::profile::npc::values(has_nations)?))
    {
        let source = match name.as_str() {
            "level.max" => "MAP-315, stock LEVEL_UP cap",
            "regen.check" | "regen.alive_interval" => "KOP-066 (Q-2008)",
            "npc.talk_action" => "KOP-113",
            "town.points" | "town.sources" => "MAP-719",
            "recommend.cooldown" => "KOP-246",
            "entities.quest_state_bits" => "KOP-216",
            "events.on_level" | "events.on_login" if value != Value::Integer(0) => "KOP-216",
            name if name.starts_with("town.") => "KOP-245",
            name if [
                "quests.",
                "events.",
                "dialogue.",
                "party.",
                "board.",
                "object.",
                "warp.",
                "ko.",
                "nqp.",
            ]
            .iter()
            .any(|prefix| name.starts_with(prefix)) =>
            {
                "KOP-180–191"
            }
            _ => "KOP-040",
        };
        if let Some(group) = place(schema, &mut files, &name, value.clone()) {
            report.value_groups.insert(group.to_owned());
            report.profile_values.insert(name, ValueSource { value, source });
        } else {
            report
                .missing_profile_keys
                .insert(name, ValueSource { value, source });
        }
    }
    // KOP-346 to KOP-353: the event rooms' keys the pinned engine declares.
    for (name, value) in std::mem::take(&mut report.values_declared) {
        let source = ValueSource {
            value: value.clone(),
            source: "KOP-346 to KOP-353",
        };
        if let Some(group) = place(schema, &mut files, &name, value) {
            report.value_groups.insert(group.to_owned());
            report.profile_values.insert(name, source);
        } else {
            report.missing_profile_keys.insert(name, source);
        }
    }
    for (file, values) in files {
        let role = match file.as_str() {
            "profile/npc.toml" | "profile/quests_party.toml" => Role::Both,
            // The client reads these server files' keys too: INP-064's approach clamp `combat.radius_share`,
            // `combat.reach_slack`, `combat.player_radius` and `combat.approach_margin`; the HUD experience bar's
            // `level.experience_mode` (HUD-181, WLD-094); and `level.max`, the fallback of the party level band.
            "profile/combat.toml" | "profile/level.toml" => Role::Both,
            // The helper conversion also writes client values to this file.
            "profile/ui/quests_party.toml" => Role::Client,
            // KOP-216: `entities.quest_state_bits` joins the entity profile the client conversion writes; the file
            // keeps its role, and the server reads it with the rest of the profile.
            cs_profile::engine::entities::FILE => Role::Client,
            _ => Role::Server,
        };
        package.merge_toml(&file, AssetKind::Profile, role, &values)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// KOP-191 (KOP-040, WAR-005): `respawn.sources` gains `invaded_home` after `saved_bind` only when the war
    /// rules' `nation_homes` table is in the package; both lists pass the pinned engine's declaration.
    #[test]
    fn kop_191_invaded_home_follows_saved_bind_with_war_rules() {
        use crate::{
            asset::ValidatedAsset,
            server::{NpcHostility, ServerData},
        };
        use ko_formats::server_export::ServerExport;

        let sources = |war: bool| {
            let data = ServerData::new(
                Default::default(),
                ServerExport {
                    manifest: Default::default(),
                    tables: Default::default(),
                    maps: Vec::new(),
                    quests: Vec::new(),
                    unknown_files: Vec::new(),
                    accepted_not_read: Default::default(),
                    backup: None,
                    findings: Vec::new(),
                },
                NpcHostility::Literal,
            );
            let mut package = Package::default();
            if war {
                let homes = Table::from_iter([("row".into(), Value::Array(Vec::new()))]);
                package
                    .add(vec![
                        ValidatedAsset::toml(
                            "tables/nation_homes.toml",
                            AssetKind::Table,
                            Role::Server,
                            &homes,
                        )
                        .unwrap(),
                    ])
                    .unwrap();
            }
            let mut report = data.report();
            write(Table::new(), &mut report, &mut package).unwrap();
            let schema = cs_profile::engine::profile_schema().unwrap();
            let entry = schema.entry("respawn.sources").unwrap();
            let file = package.asset(&entry.file().parse().unwrap()).unwrap();
            let written: Table = toml::from_str(std::str::from_utf8(&file.bytes).unwrap()).unwrap();
            let value = &written["sources"];
            entry.ty.from_toml(value).unwrap();
            assert_eq!(report.profile_values["respawn.sources"].value, *value);
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|source| source.as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(sources(false), ["saved_bind", "table", "start"]);
        assert_eq!(sources(true), ["saved_bind", "invaded_home", "table", "start"]);
    }

    /// CONV-062: another version's client keeps the start zone but drops the 1534 map's position.
    #[test]
    fn conv_062_another_version_starts_at_the_zone_start() {
        let mut values: Table = toml::from_str(VALUES).unwrap();
        super::drop_start_positions(&mut values);
        let start = values["characters"]["start"].as_array().unwrap();
        assert_eq!(start.len(), 2);
        for row in start {
            assert!(row.get("position").is_none(), "{row}");
            assert_eq!(row["zone"].as_integer(), Some(210));
        }
    }

    /// CHA-011 (Q-1841): start positions are metres written as floats, which every server reads.
    #[test]
    fn cha_011_start_positions_are_float_metres_q_1841() {
        let values: Table = toml::from_str(VALUES).unwrap();
        let start = values["characters"]["start"].as_array().unwrap();
        assert_eq!(start.len(), 2);
        for row in start {
            let position = row["position"].as_array().unwrap();
            assert_eq!(position.len(), 2);
            assert!(position.iter().all(Value::is_float), "{row}");
            assert_eq!(position[0].as_float(), Some(817.0));
            assert_eq!(position[1].as_float(), Some(-511.0));
        }
    }

    /// KOP-097 (GM-002, Q-1585): the server profile's `gm.start_invisible` is true; MAP-554 (Q-1613): a bind out of
    /// reach prints text 1002 in 0xffff8080 (`nqp.object.far`). Both written by the server value writer into the
    /// files the schema names and read back through the pinned loader (defaults false and empty).
    #[test]
    fn kop_097_map_554_gm_start_invisible_and_object_far_q_1585_q_1613() {
        use crate::server::{NpcHostility, ServerData};
        use ko_formats::server_export::ServerExport;

        let data = ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: Default::default(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            NpcHostility::Literal,
        );
        let mut package = Package::default();
        let mut report = data.report();
        write(Table::new(), &mut report, &mut package).unwrap();
        assert!(report.value_groups.contains("gm"));
        let gm = package.asset(&"profile/gm.toml".parse().unwrap()).unwrap();
        assert_eq!(gm.role, Role::Server);
        // INP-064, WLD-094: the server files whose keys the client reads too reach both.
        for file in ["profile/combat.toml", "profile/level.toml"] {
            assert_eq!(
                package.asset(&file.parse().unwrap()).unwrap().role,
                Role::Both,
                "{file}"
            );
        }
        let files: Vec<_> = ["profile/gm.toml", "profile/ui/quests_party.toml"]
            .into_iter()
            .map(|file| {
                let asset = package.asset(&file.parse().unwrap()).unwrap();
                (file.to_owned(), asset.bytes.clone())
            })
            .collect();
        let profile = crate::profile::load_written(&["gm", "quests_party_ui"], &files);
        crate::profile::assert_values(
            &profile,
            r#"
            "gm.start_invisible" = true
            "nqp.object.far" = [{ kind = 0, text = "ko.text.1002", colour = 0xffff8080 }]
            "#,
        );
        for key in ["gm.start_invisible", "nqp.object.far"] {
            assert!(crate::profile::is_written(&profile, key), "{key}");
            assert!(!report.missing_profile_keys.contains_key(key), "{key}");
        }
    }

    /// NQS-048 (Q-1946): the 1534 NPC offer's accept and decline labels, quest menu texts 22 and 23.
    const NPC_OFFER_LABELS: [(&str, &str); 2] = [
        ("quests.label_npc_accept", "ko.quest_menu.22"),
        ("quests.label_npc_decline", "ko.quest_menu.23"),
    ];

    // NQS-048 (Q-1946): the quest values set `quests.label_npc_accept` and `quests.label_npc_decline` to quest menu
    // texts 22 and 23, and the server strings guarantee both texts (MAP-499A). The writer puts each in the shared
    // quests file when the pinned schema declares it, passing its declared type; otherwise it leaves it waiting,
    // reported with its value, and writes neither.
    #[test]
    fn nqs_048_npc_offer_labels_q_1946() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let quests: Table = toml::from_str(include_str!("quests_party.toml")).unwrap();
        let (report, package) = written_values();
        let shared: Table = toml::from_slice(
            &package
                .asset(&"profile/quests_party.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        for (key, text) in NPC_OFFER_LABELS {
            let field = key.strip_prefix("quests.").unwrap();
            let expected = Value::from(text);
            assert_eq!(quests["quests"].get(field), Some(&expected), "{key}");
            assert!(super::super::QUEST_CHOICE_LABELS.contains(&text), "{key}");
            let written = shared["quests"].get(field);
            if let Some(entry) = schema.entry(key) {
                entry.ty.from_toml(&expected).unwrap();
                assert_eq!(written, Some(&expected), "{key}");
                assert!(!report.missing_profile_keys.contains_key(key), "{key}");
            } else {
                assert_eq!(written, None, "{key}");
                let waiting = &report.missing_profile_keys[key];
                assert_eq!(waiting.value, expected, "{key}");
                assert_eq!(waiting.source, "KOP-180–191", "{key}");
            }
        }
        // The automatic offer's labels (NQS-051) are unchanged.
        assert_eq!(
            shared["quests"]["label_accept"].as_str(),
            Some("ko.ui.quest_viewer.btn_accept")
        );
        assert_eq!(
            shared["quests"]["label_decline"].as_str(),
            Some("ko.ui.quest_viewer.btn_close")
        );
    }

    // NQS-048 (Q-1946): the server value writer writes both labels to the shared quests file, and they read back
    // through the pinned loader from the file it wrote. Expected to fail at the pinned engine, which declares neither
    // key (the writer then leaves them waiting), until the engine release that declares them.
    #[test]
    fn nqs_048_npc_offer_labels_read_back_q_1946() {
        let (report, package) = written_values();
        for (key, _) in NPC_OFFER_LABELS {
            assert!(report.profile_values.contains_key(key), "{key}");
        }
        let file = "profile/quests_party.toml";
        let asset = package.asset(&file.parse().unwrap()).unwrap();
        let profile =
            crate::profile::load_written(&["quests_party"], &[(file.to_owned(), asset.bytes.clone())]);
        crate::profile::assert_values(
            &profile,
            r#"
            "quests.label_npc_accept" = "ko.quest_menu.22"
            "quests.label_npc_decline" = "ko.quest_menu.23"
            "#,
        );
        for (key, _) in NPC_OFFER_LABELS {
            assert!(crate::profile::is_written(&profile, key), "{key}");
        }
    }

    /// MAP-315 (KOP-040, Q-120): the level table's last row is the cap, at most one level per experience change and
    /// experience capped at the last row, each a registered key.
    #[test]
    fn map_315_level_80_rules() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let values: BTreeMap<_, _> = leaves(&schema, toml::from_str(VALUES).unwrap())
            .into_iter()
            .collect();
        for (key, expected) in [
            ("level.max", Value::Integer(80)),
            ("level.single_step", Value::Boolean(true)),
            ("level.cap_at_row", Value::Boolean(true)),
        ] {
            assert!(schema.entry(key).is_some(), "{key} is not registered");
            assert_eq!(values.get(key), Some(&expected), "{key}");
        }
    }

    /// KOP-040 rows that need engine declarations (Q-1125, Q-1126): each is registered and
    /// written with the spec's value.
    #[test]
    fn kop_040_audit_server_keys_are_registered_and_written() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let values: BTreeMap<_, _> = leaves(&schema, toml::from_str(VALUES).unwrap())
            .into_iter()
            .collect();
        for (key, expected) in [
            ("combat.target_hp_push", Value::Boolean(true)),
            ("combat.target_hp_reply_change", Value::String("zero".into())),
            ("characters.start_equipment", Value::String("none".into())),
        ] {
            assert!(schema.entry(key).is_some(), "{key} is not registered");
            assert_eq!(values.get(key), Some(&expected), "{key}");
        }
    }

    /// TST-044 (Q-1440, Q-1441, Q-1455, Q-1456, Q-1458, Q-1468): KOP-040, KOP-125 and KOP-186 keys the
    /// pinned engine declares, written with the spec's value into the file the schema names.
    #[test]
    fn kop_040_125_186_declared_keys_are_written() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let mut files = BTreeMap::new();
        let mut values = BTreeMap::new();
        for (name, value) in leaves(&schema, toml::from_str(VALUES).unwrap())
            .into_iter()
            .chain(leaves(
                &schema,
                toml::from_str(include_str!("quests_party.toml")).unwrap(),
            ))
            .chain(leaves(
                &schema,
                toml::from_str(include_str!("../profile/item_values.toml")).unwrap(),
            ))
        {
            if place(&schema, &mut files, &name, value.clone()).is_some() {
                values.insert(name, value);
            }
        }
        let strings = |list: &[&str]| Value::Array(list.iter().map(|&s| Value::from(s)).collect());
        for (key, expected) in [
            ("npc.distance", Value::from("horizontal")),
            ("npc.leash_from", Value::from("chase_point")),
            ("wander.route", Value::from("outside_area")),
            (
                "respawn.protect_on",
                strings(&["respawn", "enter", "zone_change"]),
            ),
            ("party.reserve_invites", Value::Boolean(false)),
            ("ground.party_range_from", Value::from("taker")),
        ] {
            let entry = schema
                .entry(key)
                .unwrap_or_else(|| panic!("{key} is not registered"));
            assert_eq!(values.get(key), Some(&expected), "{key}");
            entry.ty.from_toml(&expected).unwrap();
            let (section, field) = key.rsplit_once('.').unwrap();
            let file = &files[&entry.file()];
            let written = file
                .get(section)
                .and_then(Value::as_table)
                .and_then(|table| table.get(field))
                .or_else(|| file.get(field));
            assert_eq!(written, Some(&expected), "{key} in {}", entry.file());
        }
    }

    /// TST-044 (Q-1498, Q-1500, Q-1505, Q-1508): KOP-187's marker, guide and tracker keys and the viewer's
    /// `national_points` reward icon, read back from the quests and party UI file the schema names with the spec's
    /// values; each passes the engine's declared type.
    #[test]
    fn kop_187_audit4_quest_ui_keys_q_1498_q_1500_q_1505_q_1508() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let mut files = BTreeMap::new();
        for (name, value) in leaves(&schema, crate::profile::npc::values(true).unwrap()) {
            place(&schema, &mut files, &name, value);
        }
        let nqp = &files["profile/ui/quests_party.toml"]["nqp"];
        for (key, expected) in [
            ("nqp.markers.hide_zero_experience_at", Value::Integer(1)),
            ("nqp.guide.title_opens_viewer", Value::Boolean(false)),
            ("nqp.tracker.full_colour", Value::Integer(0xffff_6600)),
        ] {
            let entry = schema
                .entry(key)
                .unwrap_or_else(|| panic!("{key} is not registered"));
            assert_eq!(entry.file(), "profile/ui/quests_party.toml", "{key}");
            let (section, field) = key.strip_prefix("nqp.").unwrap().split_once('.').unwrap();
            assert_eq!(nqp[section].get(field), Some(&expected), "{key}");
            entry.ty.from_toml(&expected).unwrap();
        }
        let icons = &nqp["viewer"]["reward_icons"];
        assert_eq!(icons["national_points"].as_integer(), Some(900_002_000));
        assert_eq!(icons["money"].as_integer(), Some(900_000_000));
        assert_eq!(icons["experience"].as_integer(), Some(900_001_000));
        assert_eq!(icons.as_table().map(Table::len), Some(3));
        schema
            .entry("nqp.viewer.reward_icons")
            .unwrap()
            .ty
            .from_toml(icons)
            .unwrap();
    }

    /// KOP-191 (Q-1574): `object.range` is 10 m, the stock server's horizontal check from the record, registered
    /// and written with the spec's value.
    #[test]
    fn kop_191_object_range_is_10_m_q_1574() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let values: BTreeMap<_, _> = leaves(
            &schema,
            toml::from_str(include_str!("quests_party.toml")).unwrap(),
        )
        .into_iter()
        .collect();
        let entry = schema.entry("object.range").expect("object.range is registered");
        assert_eq!(values.get("object.range"), Some(&Value::Integer(10)));
        entry.ty.from_toml(&Value::Integer(10)).unwrap();
    }

    /// TST-044 (Q-1140, Q-1142): KOP-183's quest list and offer keys, registered and written with the spec's value.
    #[test]
    fn kop_183_quest_list_and_offer_keys() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let values: BTreeMap<_, _> = leaves(
            &schema,
            toml::from_str(include_str!("quests_party.toml")).unwrap(),
        )
        .into_iter()
        .collect();
        let requires: Value =
            toml::from_str::<Table>("v = { quest = 500, status = \"done\" }").unwrap()["v"].clone();
        for (key, expected) in [
            ("quests.npc_list_done", Value::Boolean(false)),
            ("quests.offer_requires", requires),
        ] {
            let entry = schema
                .entry(key)
                .unwrap_or_else(|| panic!("{key} is not registered"));
            assert_eq!(values.get(key), Some(&expected), "{key}");
            entry.ty.from_toml(&expected).unwrap();
        }
    }

    // MAP-563 (NQS-023), MAP-569, MAP-575, MAP-576 and MAP-577 (KOP-186, KOP-190, KOP-191): bounded event runs, the
    // full 12-row board page, the required warp price, party zone changes and leader hand-over, and dormant adverts;
    // each registered and passing its declared type.
    #[test]
    fn map_563_569_575_576_577_quest_and_party_values() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let values: BTreeMap<_, _> = leaves(
            &schema,
            toml::from_str(include_str!("quests_party.toml")).unwrap(),
        )
        .into_iter()
        .collect();
        for (key, expected) in [
            ("events.max_depth", Value::Integer(16)),
            ("events.max_steps", Value::Integer(1024)),
            ("board.page_size", Value::Integer(12)),
            ("warp.price_mode", Value::from("required")),
            ("party.zone_change", Value::from("leave")),
            ("party.leader_leaves", Value::from("promote")),
            ("party.disconnect_grace", Value::Integer(0)),
            ("board.advert_interval", Value::Integer(0)),
        ] {
            let entry = schema
                .entry(key)
                .unwrap_or_else(|| panic!("{key} is not registered"));
            assert_eq!(values.get(key), Some(&expected), "{key}");
            entry.ty.from_toml(&expected).unwrap();
        }
    }

    /// KOP-186 (51r §1, 51o §4; Q-1441): the party values of the quest and party source the writer splits by key.
    #[test]
    fn kop_186_party_values() {
        crate::profile::assert_written(
            &toml::from_str(include_str!("quests_party.toml")).unwrap(),
            r#"
            party.max_size = 8
            party.members_invite = false
            party.anyone_disbands = false
            party.invite_timeout = 60
            party.reserve_invites = false
            party.invite_interval = 1
            party.leader_leaves = "promote"
            party.zone_change = "leave"
            party.disconnect_grace = 0
            party.vitals_interval = 0.2
            party.positions_interval = 0
            party.chat_scope = "world"
            party.loot_modes = []
            "#,
        );
    }

    /// KOP-113: emote numbers are the stock social-animation numbers, NPC casts and heals keep action 0 (the
    /// engine's default, not written) and NPC talk plays action 20.
    #[test]
    fn kop_113_action_numbers() {
        let values: Table = toml::from_str(VALUES).unwrap();
        crate::profile::assert_written(
            &values,
            r#"
            emote.allowed = [1, 2, 3, 11, 12, 13]
            npc.talk_action = 20
            "#,
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["cast_action", "heal_action"] {
            assert!(values["npc"].get(key).is_none(), "{key}");
            let entry = schema.entry(&format!("npc.{key}")).unwrap();
            assert_eq!(entry.default, cs_profile::ProfileValue::Int(0), "{key}");
        }
    }

    /// The server value writer's output and report over an empty export, with the files it wrote.
    fn written_values() -> (ServerReport, Package) {
        written_values_for(&cs_profile::engine::profile_schema().unwrap())
    }

    /// The server value writer's report and package against `schema`.
    fn written_values_for(schema: &cs_profile::ProfileSchema) -> (ServerReport, Package) {
        use crate::server::{NpcHostility, ServerData};
        use ko_formats::server_export::ServerExport;

        let data = ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: Default::default(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            NpcHostility::Literal,
        );
        let mut package = Package::default();
        let mut report = data.report();
        write_declared(schema, Table::new(), &mut report, &mut package).unwrap();
        (report, package)
    }

    /// NQP-044's viewer key for a one-choice dialogue's Close (Q-1939).
    const DIALOGUE_CLOSE: &str = "nqp.viewer.dialogue_close";

    /// NQP-044 (53, Q-1939): the ko1534 values set `nqp.viewer.dialogue_close` true. The server value writer puts it in
    /// the file the pinned schema names, passing its declared type, when the schema declares it; otherwise it leaves
    /// it waiting with its value (reported among the missing profile keys) and writes no such key.
    #[test]
    fn nqp_044_viewer_dialogue_close_q_1939() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let values: BTreeMap<_, _> = leaves(&schema, crate::profile::npc::values(true).unwrap())
            .into_iter()
            .collect();
        assert_eq!(values.get(DIALOGUE_CLOSE), Some(&Value::Boolean(true)));
        let (report, package) = written_values();
        let viewer = |file: &str| {
            package.asset(&file.parse().unwrap()).and_then(|asset| {
                let table: Table = toml::from_slice(&asset.bytes).unwrap();
                table.get("nqp")?.get("viewer")?.as_table().cloned()
            })
        };
        if let Some(entry) = schema.entry(DIALOGUE_CLOSE) {
            entry.ty.from_toml(&Value::Boolean(true)).unwrap();
            assert!(!report.missing_profile_keys.contains_key(DIALOGUE_CLOSE));
            assert_eq!(
                viewer(&entry.file()).unwrap().get("dialogue_close"),
                Some(&Value::Boolean(true))
            );
        } else {
            let waiting = &report.missing_profile_keys[DIALOGUE_CLOSE];
            assert_eq!(waiting.value, Value::Boolean(true));
            assert_eq!(waiting.source, "KOP-180–191");
            assert!(!report.profile_values.contains_key(DIALOGUE_CLOSE));
            let file = "profile/ui/quests_party.toml";
            let written = viewer(file).unwrap();
            assert!(written.get("dialogue_close").is_none(), "{written:?}");
            // The rest of the viewer group is written as before.
            assert!(written.contains_key("reward_icons"), "{written:?}");
        }
    }

    /// NQP-044 (53, Q-1939): `nqp.viewer.dialogue_close` is written by the server value writer and read back as true
    /// through the pinned loader from the file it wrote. Expected to fail at the pinned engine, which declares no such
    /// key (the writer then leaves it waiting), until the engine release that declares it.
    #[test]
    fn nqp_044_viewer_dialogue_close_reads_back_q_1939() {
        let (report, package) = written_values();
        assert!(report.profile_values.contains_key(DIALOGUE_CLOSE));
        let file = "profile/ui/quests_party.toml";
        let asset = package.asset(&file.parse().unwrap()).unwrap();
        let profile =
            crate::profile::load_written(&["quests_party_ui"], &[(file.to_owned(), asset.bytes.clone())]);
        crate::profile::assert_values(&profile, r#""nqp.viewer.dialogue_close" = true"#);
        assert!(crate::profile::is_written(&profile, DIALOGUE_CLOSE));
    }

    /// KOP-066's player regeneration timing (WLD-098, Q-2008).
    const REGEN_TIMING: [&str; 2] = ["regen.check", "regen.alive_interval"];

    fn regen_timing_values() -> [Value; 2] {
        [Value::from("client"), Value::Integer(10)]
    }

    /// KOP-066 (WLD-098, Q-2008): the ko1534 values set `regen.check` = `client` and `regen.alive_interval` = 10 beside
    /// `regen.interval` = 5. A schema that does not declare them (the pinned engine's) leaves both waiting with their
    /// values among the missing profile keys and writes neither.
    #[test]
    fn kop_066_regen_check_waits_until_declared_q_2008() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let (report, package) = written_values();
        let regen = schema.entry("regen.interval").unwrap().file();
        let written: Table =
            toml::from_slice(&package.asset(&regen.parse().unwrap()).unwrap().bytes).unwrap();
        assert_eq!(written["interval"], Value::Integer(5), "{written}");
        for (key, expected) in REGEN_TIMING.into_iter().zip(regen_timing_values()) {
            if schema.entry(key).is_some() {
                assert_eq!(report.profile_values[key].value, expected, "{key}");
                continue;
            }
            let waiting = &report.missing_profile_keys[key];
            assert_eq!(waiting.value, expected, "{key}");
            assert_eq!(waiting.source, "KOP-066 (Q-2008)", "{key}");
            assert!(!report.profile_values.contains_key(key), "{key}");
            let field = key.strip_prefix("regen.").unwrap();
            assert!(written.get(field).is_none(), "{written}");
        }
    }

    /// KOP-066 (WLD-098, Q-2008): once the schema declares `regen.check` (`timer` or `client`) and
    /// `regen.alive_interval` (1–60 s), as WLD-098 states them, the writer puts both in the regen group's file, each
    /// passing its declared type, and reports neither as missing.
    #[test]
    fn kop_066_regen_check_written_when_declared_q_2008() {
        use cs_profile::{Entry, ValueType};

        let mut schema = cs_profile::engine::profile_schema().unwrap();
        if schema.entry(REGEN_TIMING[0]).is_none() {
            schema
                .register(Entry::constant(
                    REGEN_TIMING[0],
                    ValueType::enumeration(&["timer", "client"]),
                    "timer",
                    "When a player's regeneration ticks.",
                ))
                .unwrap();
        }
        if schema.entry(REGEN_TIMING[1]).is_none() {
            schema
                .register(Entry::constant(
                    REGEN_TIMING[1],
                    ValueType::float(1.0, 60.0),
                    10.0,
                    "Seconds between modelled client alive messages.",
                ))
                .unwrap();
        }
        let (report, package) = written_values_for(&schema);
        for (key, expected) in REGEN_TIMING.into_iter().zip(regen_timing_values()) {
            let entry = schema.entry(key).unwrap();
            let file: Table =
                toml::from_slice(&package.asset(&entry.file().parse().unwrap()).unwrap().bytes).unwrap();
            let field = key.strip_prefix("regen.").unwrap();
            let written = &file[field];
            assert_eq!(*written, expected, "{key}");
            entry.ty.from_toml(written).unwrap();
            assert!(!report.missing_profile_keys.contains_key(key), "{key}");
            assert_eq!(report.profile_values[key].source, "KOP-066 (Q-2008)", "{key}");
        }
    }
}
