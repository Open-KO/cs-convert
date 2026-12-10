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
    choice: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    joint: Option<toml::Value>,
}

pub(super) fn values(quest_markers: bool) -> FormatResult<ValidatedAsset> {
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
                    // MAP-163, KOP-187 (FXR-098, Q-1247): `level_up` and `respawn` play at joint −1, the quest
                    // markers on the NPC's highest joint; the spec gives the other events no joint.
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
