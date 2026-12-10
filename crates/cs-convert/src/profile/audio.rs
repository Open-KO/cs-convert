//! ko1534 audio bindings (MAP-172).

use cs_pack_core::{AssetKind, Role};
use serde::Serialize;

use crate::{asset::ValidatedAsset, plugin::FormatResult};

// MAP-172 (Q-1216): AUD-043's one-shots live in the keys their rules name (`iwn.sounds`, `iwn.sound_money`,
// `iwn.sound_repair`, `skills.release_sounds`); there is no event-to-sound map, and the commander cries are not
// carried (MAP-174).

#[derive(Serialize)]
struct Audio {
    blow_sound: u32,
    rain_sound: u32,
    wind_sound: u32,
    bird_sound: u32,
    music_first_use_full_volume: bool,
    battle_on_others_casts: bool,
    max_distance: f64,
    pan: &'static str,
    rear_gain: f64,
    ui_channel_gain: f64,
    town_suppressors: [u32; 4],
    story_tracks: [u32; 5],
    defaults: Defaults,
}

#[derive(Serialize)]
struct Defaults {
    effect_distance: u32,
}

pub(super) fn values() -> FormatResult<ValidatedAsset> {
    ValidatedAsset::toml(
        "profile/audio.toml",
        AssetKind::Profile,
        Role::Client,
        &Audio {
            blow_sound: 100,
            rain_sound: 201,
            wind_sound: 200,
            bird_sound: super::BIRD_SOUND,
            music_first_use_full_volume: true,
            // KOP-040 (Q-1213): the stock client also starts battle music for another player's enemy-only cast.
            battle_on_others_casts: true,
            max_distance: 200.0,
            pan: "linear",
            rear_gain: 0.75,
            // KOP-040 (AUD-010, Q-1523): 0.5^0.3, the stock library's centred non-positional sample at volume 1.
            ui_channel_gain: 0.812,
            town_suppressors: [1, 20004, 2, 20005],
            story_tracks: [120001, 120002, 120003, 120004, 20034],
            defaults: Defaults { effect_distance: 48 },
        },
    )
}
