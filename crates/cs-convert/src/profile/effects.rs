//! MAP-163 and MAP-165 effect values and the MAP-162 weapon visuals rule.

use std::collections::BTreeMap;

use cs_pack_core::{AssetKind, Role};
use serde::Serialize;

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
};

pub(crate) const EVENTS: [(&str, &[u32], &str); 4] = [
    ("level_up", &[30401, 30402], "nation"),
    ("respawn", &[10020, 10019], "nation"),
    ("hit", &[10002, 10048], "random"),
    ("move_marker", &[30001], "first"),
];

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

pub(super) fn values(quest_markers: bool) -> FormatResult<ValidatedAsset> {
    values_with(quest_markers, PROFILE_EVENTS_LOADED)
}

/// The effect values, with `PROFILE_EVENTS` bound when `profile_events` is set.
fn values_with(quest_markers: bool, profile_events: bool) -> FormatResult<ValidatedAsset> {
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
                .map(|(name, ids, choice)| (name, ids, Some(choice)))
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
            let profile = load(&values(markers).unwrap()).unwrap();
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
        let profile = load(&values_with(true, false).unwrap()).unwrap();
        assert!(profile.list("effects.events.graduation.ids").is_none());
        assert_eq!(cs_profile::engine::effects::profile_events(&profile).count(), 0);
    }
}
