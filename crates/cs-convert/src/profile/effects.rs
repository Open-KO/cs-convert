//! MAP-163 and MAP-165 effect values and the MAP-162 weapon visuals rule.

use std::collections::BTreeMap;

use cs_pack_core::{AssetKind, Role};
use serde::Serialize;

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
};

pub(crate) const EVENTS: [(&str, &[u32], &str); 4] = [
    ("level_up", &LEVEL_UP, "nation"),
    ("respawn", &[10020, 10019], "nation"),
    ("hit", &HIT, "random"),
    ("move_marker", &[30001], "first"),
];

/// MAP-163: the level-up effects by nation, also bound by MAP-504's class change.
pub(crate) const LEVEL_UP: [u32; 2] = [30401, 30402];

/// MAP-163 (Q-2170): the v1068 client's level-up pair, for a client whose effect table or tree lacks `LEVEL_UP`.
pub(crate) const OLDER_LEVEL_UP: [u32; 2] = [10012, 10018];

/// MAP-163 (Q-2170): the level-up pair a package can play: `LEVEL_UP` when its converted effect table has both rows
/// with their effect files, else `OLDER_LEVEL_UP`. A package without an effect table keeps `LEVEL_UP`.
pub(crate) fn level_up(package: &crate::writer::Package) -> FormatResult<&'static [u32; 2]> {
    Ok(match playable(package)? {
        Some(playable) if !LEVEL_UP.iter().all(|id| playable(*id)) => &OLDER_LEVEL_UP,
        _ => &LEVEL_UP,
    })
}

/// MAP-163: the stock pair every NPC strike and a player's first attack clip pick from (MAP-375).
pub(crate) const HIT: [u32; 2] = [10002, 10048];

/// MAP-163 (Q-2185): the v1068 client's single blood effect, for a client that lacks 10048.
pub(crate) const OLDER_HIT: [u32; 1] = [10002];

/// MAP-163 (Q-2185): the hit effects a package can play: `HIT` when its converted effect table has 10048 with its
/// effect file, else `OLDER_HIT`. A package without an effect table keeps `HIT`.
pub(crate) fn hit(package: &crate::writer::Package) -> FormatResult<&'static [u32]> {
    Ok(match playable(package)? {
        Some(playable) if !playable(HIT[1]) => &OLDER_HIT,
        _ => &HIT,
    })
}

/// Whether the package's converted effect table has a row with its effect file, by id; `None` without a table.
pub(crate) fn playable(package: &crate::writer::Package) -> FormatResult<Option<impl Fn(u32) -> bool>> {
    let Some(table) = package.asset(&"tables/effects.toml".parse()?) else {
        return Ok(None);
    };
    let table: toml::Table = toml::from_slice(&table.bytes)?;
    Ok(Some(move |id: u32| {
        table
            .get("row")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .any(|row| {
                row.get("id").and_then(toml::Value::as_integer) == Some(i64::from(id))
                    && row.get("effect").and_then(toml::Value::as_str).is_some()
            })
    }))
}

/// KOP-216 (FXR-098, Q-1714): the profile's own event that the graduation event's `effect` action starts.
pub(crate) const GRADUATION: &str = "graduation";

/// FXR-098 (Q-1714): the events the profile binds under names of its own, which only the server's `effect` event
/// action starts: KOP-216's graduation plays effect 20047.
pub(crate) const PROFILE_EVENTS: [(&str, &[u32]); 1] = [(GRADUATION, &[20047])];

/// Whether the engine release this converter is built against loads `PROFILE_EVENTS`; it turns on both their
/// bindings and the graduation event's `effect` action (`server::quests::graduation_event`). Release 0.1.3 loads an
/// `effects.events` entry under a name of the profile's own beside FXR-098's engine events (Q-1714, Q-1718), and its
/// `cs-pack` refuses an `effect` action that names an event the profile does not bind. The test
/// `fxr_098_profile_events_q_1714` fails when this no longer matches the engine's loader.
pub(crate) const PROFILE_EVENTS_LOADED: bool = true;

#[derive(Serialize)]
struct Effects {
    turn_quantum: f64,
    turn_degenerate: &'static str,
    random_steps: u32,
    spread_roll_unit: f64,
    empty_frame: &'static str,
    upright_double_roll: bool,
    pull_forward: &'static str,
    mesh_grow_clock: bool,
    shared_transparent_pass: bool,
    damage_numbers: bool,
    sweep_side: f64,
    target_source_joint: u32,
    homing_joint: u32,
    strike_point: &'static str,
    events: BTreeMap<&'static str, Event>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    motion: BTreeMap<&'static str, &'static str>,
}

#[derive(Serialize)]
struct Event {
    ids: &'static [u32],
    #[serde(skip_serializing_if = "Option::is_none")]
    choice: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    joint: Option<toml::Value>,
}

pub(super) fn values(
    quest_markers: bool,
    level_up: &'static [u32; 2],
    hit: &'static [u32],
) -> FormatResult<ValidatedAsset> {
    values_with(quest_markers, PROFILE_EVENTS_LOADED, level_up, hit)
}

/// The effect values, with `PROFILE_EVENTS` bound when `profile_events` is set.
fn values_with(
    quest_markers: bool,
    profile_events: bool,
    level_up: &'static [u32; 2],
    hit: &'static [u32],
) -> FormatResult<ValidatedAsset> {
    const MARKERS: [(&str, &[u32], &str); 3] = [
        ("quest_available", &[30501], "first"),
        ("quest_ready", &[30502], "first"),
        ("quest_active", &[30503], "first"),
    ];
    ValidatedAsset::toml(
        "profile/effects.toml",
        AssetKind::Profile,
        Role::Client,
        &Effects {
            turn_quantum: 0.0001,
            turn_degenerate: "negate",
            random_steps: 100,
            spread_roll_unit: 1.0,
            empty_frame: "untextured",
            upright_double_roll: true,
            pull_forward: "look_at",
            mesh_grow_clock: true,
            shared_transparent_pass: true,
            damage_numbers: false,
            sweep_side: -25.0,
            // MAP-165 (Q-1245, Q-1250, Q-1251): target effects start at the caster's joint 0, homing projectiles aim
            // at joint 0, and strikes land at the weapon.
            target_source_joint: 0,
            homing_joint: 0,
            strike_point: "weapon",
            // MAP-163 (Q-1253): row 10100 is the object-event failure effect, not a sweeping poison cloud, and
            // no converted request uses move kind 5, so no effect is bound to a motion.
            motion: BTreeMap::new(),
            events: EVENTS
                .into_iter()
                .chain(quest_markers.then_some(MARKERS).into_iter().flatten())
                .map(|(name, ids, choice)| {
                    let ids: &'static [u32] = match name {
                        "level_up" => level_up,
                        "hit" => hit,
                        _ => ids,
                    };
                    (name, ids, Some(choice))
                })
                // FXR-098: a profile event takes the first ID of its list, the default choice.
                .chain(
                    profile_events
                        .then_some(PROFILE_EVENTS)
                        .into_iter()
                        .flatten()
                        .map(|(name, ids)| (name, ids, None)),
                )
                .map(|(name, ids, choice)| {
                    // MAP-163, KOP-187 (FXR-098, Q-1247): `level_up` and `respawn` play at joint −1, the quest
                    // markers on the NPC's highest joint; the spec gives the other events no joint (the default
                    // −1).
                    let joint = match name {
                        "level_up" | "respawn" => Some((-1).into()),
                        name if name.starts_with("quest_") => Some("highest".into()),
                        _ => None,
                    };
                    (name, Event { ids, choice, joint })
                })
                .collect(),
        },
    )
}

pub(super) fn weapon_visuals() -> FormatResult<ValidatedAsset> {
    let script = include_str!("weapon_visuals.luau");
    ValidatedAsset::new(Asset {
        id: "profile/rules/weapon_visuals.luau".parse()?,
        kind: AssetKind::Script,
        role: Role::Both,
        bytes: script.as_bytes().to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MAP-163, MAP-504 (Q-2170): a converted effect table with both of 1534's level-up effects keeps them; one whose
    /// rows lack an effect file, or that lacks a row, takes the v1068 pair, for the event and the class change.
    #[test]
    fn map_163_q_2170_a_client_without_the_level_up_effects_takes_the_older_pair() {
        let package = |rows: &[(u32, bool)]| {
            let rows: Vec<toml::Table> = rows
                .iter()
                .map(|(id, file)| {
                    let mut row = toml::Table::from_iter([("id".into(), i64::from(*id).into())]);
                    if *file {
                        row.insert("effect".into(), format!("fx/e{id}.cseffect").into());
                    }
                    row
                })
                .collect();
            let mut package = crate::writer::Package::default();
            package
                .add(vec![
                    ValidatedAsset::toml(
                        "tables/effects.toml",
                        AssetKind::Table,
                        Role::Client,
                        &toml::Table::from_iter([("row".into(), toml::Value::try_from(rows).unwrap())]),
                    )
                    .unwrap(),
                ])
                .unwrap();
            package
        };
        assert_eq!(level_up(&crate::writer::Package::default()).unwrap(), &LEVEL_UP);
        let all = [(10012, true), (10018, true), (30401, true), (30402, true)];
        assert_eq!(level_up(&package(&all)).unwrap(), &LEVEL_UP);
        let no_files = [(10012, true), (10018, true), (30401, false), (30402, false)];
        assert_eq!(level_up(&package(&no_files)).unwrap(), &OLDER_LEVEL_UP);
        assert_eq!(level_up(&package(&all[..3])).unwrap(), &OLDER_LEVEL_UP);

        // MAP-163 (Q-2185): a client lacking 10048 takes the v1068 client's single blood effect for `hit`.
        assert_eq!(hit(&crate::writer::Package::default()).unwrap(), &HIT);
        assert_eq!(hit(&package(&[(10002, true), (10048, true)])).unwrap(), &HIT);
        assert_eq!(
            hit(&package(&[(10002, true), (10048, false)])).unwrap(),
            &OLDER_HIT
        );
        assert_eq!(hit(&package(&[(10002, true)])).unwrap(), &OLDER_HIT);
        let events: toml::Table = toml::from_slice(
            &values_with(false, false, &LEVEL_UP, &OLDER_HIT)
                .unwrap()
                .asset()
                .bytes,
        )
        .unwrap();
        assert_eq!(
            events["events"]["hit"]["ids"].as_array().unwrap(),
            &[10002.into()]
        );
        load(&values_with(false, false, &LEVEL_UP, &OLDER_HIT).unwrap()).unwrap();

        // The engine's profile loader takes the older pair.
        load(&values_with(false, false, &OLDER_LEVEL_UP, &HIT).unwrap()).unwrap();
        let events: toml::Table = toml::from_slice(
            &values_with(false, false, &OLDER_LEVEL_UP, &HIT)
                .unwrap()
                .asset()
                .bytes,
        )
        .unwrap();
        assert_eq!(
            events["events"]["level_up"]["ids"].as_array().unwrap(),
            &[10012.into(), 10018.into()]
        );

        let mut written = crate::writer::Package::default();
        crate::profile::skills::write_values(&mut written, None, &OLDER_LEVEL_UP).unwrap();
        let skills: toml::Table = toml::from_slice(
            &written
                .asset(&"profile/skills.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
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
        assert_eq!(effects, [(1, 10012), (2, 10018)]);
    }

    /// Loads a written `profile/effects.toml` alone through the pinned engine's profile loader.
    fn load(effects: &ValidatedAsset) -> Result<cs_profile::Profile, cs_profile::LoadError> {
        let manifest = format!(
            "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['effects']",
            cs_profile::PROFILE_API
        );
        let source = cs_profile::MemorySource::new()
            .with_deferred_references()
            .with(cs_profile::MANIFEST_ID, manifest.into_bytes())
            .with("profile/effects.toml", effects.asset().bytes.clone());
        cs_profile::Profile::load(
            &source,
            &cs_profile::engine::profile_schema().unwrap(),
            &cs_profile::engine::engine_tables().unwrap(),
        )
    }

    /// FXR-098 and KOP-216 (Q-1714, Q-1718): the profile binds its own event `graduation` to effect 20047, under a
    /// name that is not an engine event's. The pinned engine's profile loader takes it (`PROFILE_EVENTS_LOADED`), so
    /// the effect values a conversion writes load with `graduation` bound to 20047 (`[events.graduation] ids =
    /// [20047]`, the default choice and joint), and the loader lists it as the profile's own event, the name the
    /// graduation event's `effect` action must name.
    #[test]
    fn fxr_098_profile_events_q_1714() {
        let [(name, ids)] = PROFILE_EVENTS;
        assert_eq!((name, ids), ("graduation", &[20047][..]));
        assert!(
            !cs_profile::engine::effects::EVENTS.contains(&name)
                && cs_profile::engine::effects::is_profile_event_name(name)
        );
        // What a conversion writes loads, with or without the quest markers, and binds the graduation.
        for markers in [false, true] {
            let profile = load(&values(markers, &LEVEL_UP, &HIT).unwrap()).unwrap();
            let ids = profile.list("effects.events.graduation.ids").unwrap();
            assert_eq!(ids, [cs_profile::ProfileValue::Int(20047)]);
            assert_eq!(profile.str("effects.events.graduation.choice"), Some("first"));
            assert_eq!(profile.int("effects.events.graduation.joint"), Some(-1));
            assert_eq!(
                cs_profile::engine::effects::profile_events(&profile).collect::<Vec<_>>(),
                [GRADUATION]
            );
        }
        // The graduation event's `effect` action names that event, as engine 0.1.3's `cs-pack` requires of every
        // `effect` action (FXR-098, Q-1718).
        let event = crate::server::quests::graduation_event();
        let named: Vec<_> = event
            .actions
            .iter()
            .filter(|action| action.get("op").and_then(toml::Value::as_str) == Some("effect"))
            .filter_map(|action| action.get("event").and_then(toml::Value::as_str))
            .collect();
        assert_eq!(named, [GRADUATION]);
        // Without the binding, the values still load and name no event of the profile's own.
        let profile = load(&values_with(true, false, &LEVEL_UP, &HIT).unwrap()).unwrap();
        assert!(profile.list("effects.events.graduation.ids").is_none());
        assert_eq!(cs_profile::engine::effects::profile_events(&profile).count(), 0);
    }
}
