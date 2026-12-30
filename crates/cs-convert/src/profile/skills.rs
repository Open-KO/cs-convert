//! KOP-040 and KOP-160 profile values, gated by the pinned schema.

use std::{collections::BTreeMap, ops::Range};

use cs_pack_core::{AssetKind, Role};
use cs_profile::ProfileSchema;
use toml::{Table, Value};

use crate::{
    asset::{Target, ValidatedAsset},
    cli::sound_table,
    plugin::FormatResult,
    report::{Deviation, MissingReason, MissingReference, Report},
    writer::Package,
};

pub(crate) const DEFAULT_RULES: &[&str] = &[
    "skill_known",
    "quest_done",
    "skill_flight_speed",
    "class_change_allowed",
];

pub(crate) const WAITING_INPUTS: &[&str] = &[
    "KOP-162 derive_stats: server dispatch of active statuses and post-derivation modifiers",
    "KOP-161/KOP-164 skill_damage: base_values.attack/cha, equipment charisma bonus, buff-10 charisma and all-element resistance",
    "KOP-166 skill_over_time: seeded RNG for harmful totals",
    "KOP-168 resurrect_vitals/resurrect_experience: server dispatch of the registered last_death view",
    "KOP-168 warp_home: server dispatch of the registered home views and seeded RNG",
    "KOP-169 status_repeat: same-slot list and incoming caster relation",
    "KOP-171 skill_reset_price: profile reset_discount and last-war winner for mode 1",
    "KOP-175/KOP-176 client/server checks: carried counts, equipment repairability, remembered buddy and siege-form flag",
    "KOP-175 skill_tooltip: literal and nested localization references in tooltip arguments",
];

pub(crate) const QUESTIONS: &[&str] = &[
    "KOP-168: use the current height for a HOME centre, whose view contains only horizontal coordinates.",
    "MAP-484: skill_pages uses stable ko_page_<id> keys and class eligibility from the matching trees.",
];

pub(crate) const DIFFERENCES: &[&str] = &[
    "KOP-164: use 0.3 for player spell spread, resolving the conflicting 0.2 in 51q §4.4's staff explanation.",
    "KOP-165: divide damage percent by 100 in real arithmetic, resolving 51q §4.3's single-precision 0.01.",
    "KOP-165: defer NPC invulnerability to the engine's mapped flag from MAP-252.",
    "KOP-167: a single-target buff pays mana once at CS fire.",
    "KOP-168: use MAP-514 metre coordinates for the opposing homeland.",
    "KOP-170: move the stock client lightning stun roll to the server.",
    "KOP-171: defer the class restriction to skill page data, which 51q §5.3 does not enforce.",
    "KOP-171: apply the final reset bracket at every level at least 60 and omit mode 1 until the last war winner is tracked.",
    "KOP-173: use engine cast scheduling for NPCs with zero cast time.",
    "KOP-176: return MAP-530 weapon refusals instead of dropping combo casts, and use the server's zero-durability mending test.",
    "MAP-506: auto-attack rows omit the absent launcher skill and buff-41 swaps described by 51n §3.8.",
];

fn split(
    schema: &ProfileSchema,
    prefix: &str,
    source: Table,
    waiting: &mut BTreeMap<String, Value>,
) -> Table {
    let mut accepted = Table::new();
    for (name, value) in source {
        let key = format!("{prefix}.{name}");
        if schema.entry(&key).is_some() {
            accepted.insert(name, value);
        } else if schema.is_group(&key)
            || matches!(
                key.as_str(),
                "skills.window"
                    | "skills.class_window"
                    | "skills.messages"
                    | "skills.points"
                    | "skills.reset"
                    | "skills.class"
                    | "hotkeys.window"
                    | "hotkeys.cooldown"
            )
        {
            let Value::Table(table) = value else {
                unreachable!("skills group must be a table")
            };
            let table = split(schema, &key, table, waiting);
            if !table.is_empty() {
                accepted.insert(name, Value::Table(table));
            }
        } else {
            waiting.insert(key, value);
        }
    }
    accepted
}

pub(crate) fn hotkey_frames() -> impl Iterator<Item = String> {
    cooldown_frames(0..3, "64shot").chain(cooldown_frames(0..12, "skill_up_fx_"))
}

fn cooldown_frames(frames: Range<u8>, prefix: &str) -> impl Iterator<Item = String> {
    frames.map(move |frame| format!("misc/recastobject/{prefix}{frame:04}.dxt"))
}

fn hotkey_media(package: &Package, hotkeys: &mut Table, report: Option<&mut Report>) -> FormatResult<()> {
    const SOUND: &str = "snd/ui_button1.wav";
    const LAYOUT: &str = "ui_us/co_hotkey_us.uif";
    let mut missing = Vec::new();
    let mut frames = |paths: &mut dyn Iterator<Item = String>| -> FormatResult<Vec<String>> {
        let mut converted = Vec::new();
        for path in paths {
            let id = Target::Texture.asset_id(&path)?;
            if package.asset(&id).is_some() {
                converted.push(id.to_string());
            } else {
                missing.push(path);
            }
        }
        Ok(converted)
    };
    let ready = frames(&mut cooldown_frames(0..3, "64shot"))?;
    let mouse = frames(&mut cooldown_frames(0..12, "skill_up_fx_"))?;
    let flash: Vec<_> = ready.into_iter().chain(mouse.iter().cloned()).collect();

    if !mouse.is_empty() {
        hotkeys.insert("mouse_frames".into(), mouse.into());
    }
    let cooldown = hotkeys
        .get_mut("cooldown")
        .and_then(Value::as_table_mut)
        .ok_or("missing hotkey cooldown settings")?;
    if !flash.is_empty() {
        cooldown.insert("flash_frames".into(), flash.into());
    }
    let ready_sound = sound_table::converted_id(package, &Target::Audio.asset_id(SOUND)?)?;
    if let Some(id) = ready_sound {
        cooldown.insert("ready_sound".into(), i64::from(id).into());
    }
    if let Some(report) = report.filter(|report| report.full_client)
        && package.asset(&Target::Layout.asset_id(LAYOUT)?).is_some()
    {
        if ready_sound.is_none() {
            report.deviations.push(Deviation {
                requirement: "MAP-502".into(),
                reason: format!("No converted MAP-171 sound row for {SOUND}; omitted ready_sound"),
                files: [sound_table::STOCK.into()].into(),
            });
        }
        for reference in missing {
            let reason = if report.errors.iter().any(|error| error.file == reference) {
                MissingReason::FailedToConvert
            } else {
                MissingReason::NotIndexed
            };
            report.missing_references.insert(MissingReference {
                file: Some(LAYOUT.into()),
                reference,
                reason,
            });
        }
    }
    Ok(())
}

pub(super) fn write_values(
    package: &mut Package,
    mut report: Option<&mut Report>,
    level_up: &[u32; 2],
) -> FormatResult<Vec<&'static str>> {
    let schema = cs_profile::engine::profile_schema()?;
    let mut source: BTreeMap<String, Table> = toml::from_str(super::rules::SKILL_VALUES_SOURCE)?;
    // MAP-504 (Q-2170): the class change plays the level-up pair the client has.
    if let Some(Value::Array(rows)) = source
        .get_mut("skills")
        .and_then(|skills| skills.get_mut("class_change_effects"))
    {
        for row in rows.iter_mut().filter_map(Value::as_table_mut) {
            let Some(effect) = row.get("effect").and_then(Value::as_integer) else {
                continue;
            };
            if let Some(index) = super::effects::LEVEL_UP
                .iter()
                .position(|id| i64::from(*id) == effect)
            {
                row.insert("effect".into(), i64::from(level_up[index]).into());
            }
        }
    }
    if let Some(Value::Table(window)) = source
        .get_mut("skills")
        .and_then(|skills| skills.get_mut("window"))
        && let Some(Value::String(icon)) = window.get("unknown_icon")
        && package.asset(&icon.parse()?).is_none()
    {
        window.remove("unknown_icon");
    }
    // MAP-504 (Q-2395): a marker row whose effect the client's effect table lacks is left out.
    if let Some(Value::Array(rows)) = source
        .get_mut("aim")
        .and_then(|aim| aim.get_mut("marker_effects"))
        && let Some(playable) = super::effects::playable(package)?
    {
        rows.retain(|row| {
            let Some(effect) = row.get("effect").and_then(Value::as_integer) else {
                return true;
            };
            let present = u32::try_from(effect).is_ok_and(&playable);
            if !present && let Some(report) = report.as_deref_mut() {
                report.warnings.insert(crate::report::Warning {
                    file: "profile/skills.toml".into(),
                    class: crate::report::WarningClass::Absent,
                    reason: format!(
                        "MAP-504: the client has no effect {effect}: its aim.marker_effects row is left out (Q-2395)"
                    ),
                });
            }
            present
        });
    }
    let mut hotkeys = source.remove("hotkeys").ok_or("missing hotkey settings")?;
    hotkey_media(package, &mut hotkeys, report)?;
    let mut hotkeys = split(&schema, "hotkeys", hotkeys, &mut BTreeMap::new());
    let mut aim = split(
        &schema,
        "aim",
        source.remove("aim").unwrap_or_default(),
        &mut BTreeMap::new(),
    );
    let mut groups = Vec::new();
    for (group, file, role) in [
        ("skills", "profile/skills.toml", Role::Both),
        ("npc", "profile/npc.toml", Role::Server),
        ("ko", "profile/ko.toml", Role::Server),
    ] {
        let mut values = split(
            &schema,
            group,
            source.remove(group).unwrap_or_default(),
            &mut BTreeMap::new(),
        );
        if group == "skills" {
            values.insert("hotkeys".into(), Value::Table(std::mem::take(&mut hotkeys)));
            if !aim.is_empty() {
                values.insert("aim".into(), Value::Table(std::mem::take(&mut aim)));
            }
        }
        if !values.is_empty() {
            if let Some(existing) = package.asset(&file.parse()?) {
                let mut merged: Table = toml::from_slice(&existing.bytes)?;
                merged.extend(values);
                package.replace(ValidatedAsset::toml(
                    file,
                    AssetKind::Profile,
                    existing.role,
                    &merged,
                )?)?;
            } else {
                package.add(vec![ValidatedAsset::toml(
                    file,
                    AssetKind::Profile,
                    role,
                    &values,
                )?])?;
            }
            groups.push(group);
        }
    }
    Ok(groups)
}

pub(crate) fn waiting() -> FormatResult<BTreeMap<String, Value>> {
    let schema = cs_profile::engine::profile_schema()?;
    let source: BTreeMap<String, Table> = toml::from_str(super::rules::SKILL_VALUES_SOURCE)?;
    let mut waiting = BTreeMap::new();
    for (group, values) in source {
        split(&schema, &group, values, &mut waiting);
    }
    Ok(waiting)
}

#[cfg(test)]
mod tests {
    // MAP-502 (Q-1265): the ready flash advances one frame per 1/60 s, the stock look at 60 frames per second, and
    // the engine schema accepts that value.
    #[test]
    fn map_502_flash_frame_time_is_one_sixtieth() {
        let values: toml::Table = toml::from_str(include_str!("skills.toml")).unwrap();
        let value = &values["hotkeys"]["cooldown"]["flash_frame_time"];
        assert!((value.as_float().unwrap() - 1.0 / 60.0).abs() < 1e-12);
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("hotkeys.cooldown.flash_frame_time")
            .unwrap()
            .ty
            .from_toml(value)
            .unwrap();
    }

    // SKC-043 (Q-2563): a placed skill has no sight test with KO; INP-066 (Q-2564): the click that places it clears
    // the target; SKS-050 (Q-2570): its point is taken in whole metres; INP-066 (Q-2580): its point follows the
    // cursor's moves only. Each is written once the pinned schema declares its key, and waits until then.
    #[test]
    fn skc_043_inp_066_sks_050_placed_skills_q_2563_q_2564_q_2570() {
        let file = "profile/skills.toml";
        let mut package = crate::writer::Package::default();
        super::write_values(&mut package, None, &crate::profile::effects::LEVEL_UP).unwrap();
        let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
        let profile = crate::profile::load_written(&["skills"], &[(file.to_owned(), bytes)]);
        let schema = cs_profile::engine::profile_schema().unwrap();
        let waiting = super::waiting().unwrap();
        for (key, value) in [
            ("skills.sight_ground", false),
            ("aim.cast_clears_target", true),
            ("skills.whole_point", true),
        ] {
            let declared = schema.entry(key).is_some();
            assert_eq!(profile.bool(key), declared.then_some(value), "{key}");
            assert_eq!(waiting.contains_key(key), !declared, "{key}");
        }
        let declared = schema.entry("aim.follow").is_some();
        assert_eq!(profile.str("aim.follow"), declared.then_some("cursor"));
        assert_eq!(waiting.contains_key("aim.follow"), !declared);
    }

    // MAP-504 (Q-2395 to Q-2397): the aim values, read back through the pinned loader; a marker row whose effect the
    // client's effect table lacks is left out and reported.
    #[test]
    fn map_504_aim_values_q_2395_to_q_2397() {
        use cs_profile::engine::skills_ui::{AimMarkerEffect, AimRetrigger, Options};
        let read = |package: &crate::writer::Package| {
            let file = "profile/skills.toml";
            let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
            crate::profile::load_written(&["skills"], &[(file.to_owned(), bytes)])
        };
        let mut package = crate::writer::Package::default();
        super::write_values(&mut package, None, &crate::profile::effects::LEVEL_UP).unwrap();
        let options = Options::from_profile(&read(&package));
        let rows = [
            AimMarkerEffect {
                nation: 1,
                effect: 10039,
            },
            AimMarkerEffect {
                nation: 2,
                effect: 10036,
            },
        ];
        assert_eq!(options.aim_marker_effects, rows);
        assert_eq!(options.aim_retrigger, AimRetrigger::Restart);
        assert_eq!(read(&package).bool("aim.ordinary_press"), Some(true));
        // These three are declared; a newer aim key may wait for the engine.
        let waiting = super::waiting().unwrap();
        for key in ["aim.marker_effects", "aim.retrigger", "aim.ordinary_press"] {
            assert!(!waiting.contains_key(key), "{key}");
        }

        let mut package = crate::writer::Package::default();
        let row = |id: i64| {
            super::Table::from_iter([
                ("id".into(), id.into()),
                ("effect".into(), "fx/e.cseffect".into()),
            ])
        };
        package
            .add(vec![
                super::ValidatedAsset::toml(
                    "tables/effects.toml",
                    super::AssetKind::Table,
                    super::Role::Client,
                    &super::Table::from_iter([(
                        "row".into(),
                        super::Value::Array(vec![super::Value::Table(row(10039))]),
                    )]),
                )
                .unwrap(),
            ])
            .unwrap();
        let mut report = super::Report::new(Default::default(), Default::default(), Default::default());
        super::write_values(
            &mut package,
            Some(&mut report),
            &crate::profile::effects::LEVEL_UP,
        )
        .unwrap();
        let options = Options::from_profile(&read(&package));
        assert_eq!(options.aim_marker_effects, rows[..1]);
        assert!(report.warnings.iter().any(|warning| {
            warning
                .reason
                .starts_with("MAP-504: the client has no effect 10036")
        }));
    }

    // MAP-502 (Q-1113): only the cast skill's slots show the cooldown pie, read back through the pinned loader.
    #[test]
    fn map_502_cooldown_pie_is_not_per_group_q_1113() {
        let mut package = crate::writer::Package::default();
        let groups = super::write_values(&mut package, None, &crate::profile::effects::LEVEL_UP).unwrap();
        assert!(groups.contains(&"skills"));
        let file = "profile/skills.toml";
        let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
        let profile = crate::profile::load_written(&["skills"], &[(file.to_owned(), bytes)]);
        assert_eq!(profile.bool("hotkeys.cooldown.per_group"), Some(false));
        assert!(crate::profile::is_written(&profile, "hotkeys.cooldown.per_group"));
    }

    // MAP-525 (SKS-035, Q-1605): the interruption roll follows strikes and flagged skills, read back through the pinned
    // loader as the declared enumeration (default `hp_loss`).
    #[test]
    fn map_525_interrupt_on_strikes_and_flagged_q_1605() {
        let mut package = crate::writer::Package::default();
        super::write_values(&mut package, None, &crate::profile::effects::LEVEL_UP).unwrap();
        let file = "profile/skills.toml";
        let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
        let profile = crate::profile::load_written(&["skills"], &[(file.to_owned(), bytes)]);
        assert_eq!(profile.str("skills.interrupt_on"), Some("strikes_and_flagged"));
        assert!(crate::profile::is_written(&profile, "skills.interrupt_on"));
        assert!(!super::waiting().unwrap().contains_key("skills.interrupt_on"));
    }

    // MAP-501 (the skill window's IDs and area kind), MAP-503 (the class window's IDs), MAP-504 (the class change
    // effects), MAP-506 (Q-1131: automatic archery by class and hand) and MAP-526 (missed weapon skills free their
    // cooldown), as written to the skills profile, each passing the engine's declared type.
    #[test]
    fn map_501_503_504_506_526_skill_profile_values() {
        let mut package = crate::writer::Package::default();
        super::write_values(&mut package, None, &crate::profile::effects::LEVEL_UP).unwrap();
        let written: toml::Table = toml::from_slice(
            &package
                .asset(&"profile/skills.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        // The skills value file holds its keys without the group prefix.
        let skills = &toml::Value::Table(written);
        let ids = skills["window"]["ids"].as_table().unwrap();
        let id = |key: &str| ids[key].as_str().unwrap_or_else(|| panic!("{key}"));
        assert_eq!(id("points_free"), "string_skillpoint");
        for p in 1..=8 {
            assert_eq!(id(&format!("page_points_{p}")), format!("string_{}", p - 1));
            assert_eq!(id(&format!("spend_{p}")), format!("btn_{}", p - 1));
        }
        assert_eq!(id("tab_0"), "btn_public");
        let groups = [
            "berserker",
            "hunter",
            "sorcerer",
            "shaman",
            "blade",
            "ranger",
            "mage",
            "cleric",
        ];
        for (index, group) in groups.iter().enumerate() {
            for n in 0..3 {
                assert_eq!(
                    id(&format!("tab_{}", index * 3 + n + 1)),
                    format!("btn_{group}{n}")
                );
            }
        }
        assert_eq!(id("tab_25"), "btn_master");
        assert_eq!(id("prev"), "btn_left");
        assert_eq!(id("next"), "btn_right");
        assert_eq!(id("page_number"), "string_page");
        assert_eq!(id("close"), "btn_close");
        for i in 0..6 {
            assert_eq!(id(&format!("slot_{i}")), i.to_string());
            assert_eq!(id(&format!("slot_name_{i}")), format!("string_list_{i}"));
        }
        let tips: Vec<_> = (0..6).map(|i| id(&format!("tip_{i}"))).collect();
        assert_eq!(
            tips,
            [
                "string_info",
                "string_skill_mp",
                "string_skill_point",
                "string_skill_item0",
                "string_skill_item1",
                "string_skill_item2"
            ]
        );
        assert_eq!(skills["window"]["slot_area_kind"].as_integer(), Some(7));
        let class_window: Vec<_> = ["message", "warning", "info", "ok", "cancel", "accept"]
            .map(|key| skills["class_window"]["ids"][key].as_str().unwrap())
            .into();
        assert_eq!(
            class_window,
            [
                "Text_Message",
                "Text_Waring",
                "Text_Info",
                "Btn_Ok",
                "Btn_Cancel",
                "Btn_Class"
            ]
        );
        let effects: Vec<_> = skills["class_change_effects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["nation"].as_integer().unwrap(),
                    row["effect"].as_integer().unwrap(),
                )
            })
            .collect();
        assert_eq!(effects, [(1, 30401), (2, 30402)]);
        let mut archery: Vec<_> = skills["auto_attack"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["classes"].clone(),
                    row["skill"].as_integer().unwrap(),
                    row["hand"].as_str().unwrap().to_owned(),
                    row["weapon_kinds"].clone(),
                )
            })
            .collect();
        archery.sort_by(|a, b| (a.1, &a.2).cmp(&(b.1, &b.2)));
        let mut expected = Vec::new();
        for class in [102_i64, 107, 108, 202, 207, 208] {
            expected.push((
                vec![class].into(),
                class * 1000 + 3,
                "left".to_owned(),
                vec![70, 80].into(),
            ));
            expected.push((
                vec![class].into(),
                class * 1000 + 3,
                "right".to_owned(),
                vec![71].into(),
            ));
        }
        assert_eq!(archery, expected);
        assert_eq!(skills["auto_attack_gap"].as_float(), Some(0.15));
        assert_eq!(skills["miss_resets_cooldown"].as_bool(), Some(false));
        assert_eq!(skills["cooldown_tolerance"].as_float(), Some(0.1));
        assert_eq!(skills["ground_flight_hits"].as_str(), Some("first"));
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (key, value) in [
            ("skills.window.ids", &skills["window"]["ids"]),
            (
                "skills.window.slot_area_kind",
                &skills["window"]["slot_area_kind"],
            ),
            ("skills.class_window.ids", &skills["class_window"]["ids"]),
            ("skills.class_change_effects", &skills["class_change_effects"]),
            ("skills.auto_attack", &skills["auto_attack"]),
            ("skills.auto_attack_gap", &skills["auto_attack_gap"]),
            ("skills.miss_resets_cooldown", &skills["miss_resets_cooldown"]),
            ("skills.cooldown_tolerance", &skills["cooldown_tolerance"]),
            ("skills.ground_flight_hits", &skills["ground_flight_hits"]),
        ] {
            schema.entry(key).unwrap().ty.from_toml(value).unwrap();
        }
    }
}
