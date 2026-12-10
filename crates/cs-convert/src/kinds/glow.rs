//! MAP-162 weapon glow discovery and descriptors.

use std::{
    collections::{BTreeMap, BTreeSet},
    f32::consts::PI,
};

use cs_formats::effect::{self, PartKind, ReferenceScope};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::effects::{ItemBaseEffects, ItemExtensionEffects};
use serde::Serialize;

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
    writer::Package,
};

pub(crate) fn item_effects(
    base_items: &[ItemBaseEffects],
    extensions: &BTreeMap<u8, Vec<ItemExtensionEffects>>,
) -> (BTreeSet<u32>, BTreeSet<u32>) {
    let mut glows = BTreeSet::new();
    let mut hits = BTreeSet::new();
    for base in base_items {
        // Full item numbers use the low three digits for the extension key (51g §2.2).
        if !base.item_id.is_multiple_of(1000) || base.wear_position % 100 > 4 {
            continue;
        }
        let Some(rows) = extensions.get(&base.extension_table) else {
            continue;
        };
        for ext in rows
            .iter()
            .filter(|row| row.extension_id < 1000 && row.variant_kind != 8 && row.weapon_effect != 0)
        {
            glows.insert(choose_glow(base, ext));
            hits.extend(ext.weapon_effect.checked_add(2));
        }
    }
    (glows, hits)
}

fn choose_glow(base: &ItemBaseEffects, ext: &ItemExtensionEffects) -> u32 {
    let elemental = base.element_effect / 1000;
    if elemental == 0 {
        return ext.weapon_effect;
    }
    if base.item_kind == 110 {
        let [fire, ice, lightning, _] = ext.elemental_damage;
        let offset = if fire >= ice && fire >= lightning {
            0
        } else if ice >= lightning {
            10
        } else {
            20
        };
        elemental + offset
    } else if ext.owning_base_item == 0 {
        elemental
    } else {
        ext.weapon_effect
    }
}

#[derive(Serialize)]
struct Glow<'a> {
    effect: &'a AssetId,
    skin_part: u8,
    jitter_steps: u16,
    jitter_step: f32,
    pulse: Pulse,
    layer: [Layer; 3],
    tail: Tail<'a>,
}

#[derive(Serialize)]
struct Pulse {
    amplitude: f32,
    offset: f32,
    rate: f32,
}

#[derive(Serialize)]
struct Layer {
    yaw: f32,
    push: i8,
    frame_offset: u8,
}

#[derive(Serialize)]
struct Tail<'a> {
    effect: Option<&'a AssetId>,
    count: u8,
    scale: f32,
    region_start: [f32; 3],
    region_steps: u8,
    region_step: [f32; 3],
}

pub(crate) fn has_billboard(bytes: &[u8]) -> FormatResult<bool> {
    Ok(effect::read(bytes)?
        .parts
        .first()
        .is_some_and(|part| matches!(part.kind, PartKind::Billboard(_))))
}

pub(crate) fn asset(
    id: u32,
    skin: &AssetId,
    tail: Option<&AssetId>,
    tail_count: u8,
    package: &Package,
) -> FormatResult<ValidatedAsset> {
    let id: AssetId = format!("fx/glow/{id}.csglow").parse()?;
    let yaw = PI / 36.0;
    let glow = Glow {
        effect: skin,
        skin_part: 0,
        jitter_steps: 1000,
        jitter_step: 0.01,
        pulse: Pulse {
            amplitude: 0.07,
            offset: 0.035,
            rate: 1.2,
        },
        layer: [
            Layer {
                yaw: 0.0,
                push: 0,
                frame_offset: 0,
            },
            Layer {
                yaw,
                push: 1,
                frame_offset: 1,
            },
            Layer {
                yaw: -yaw,
                push: -1,
                frame_offset: 2,
            },
        ],
        tail: Tail {
            effect: tail,
            count: tail_count,
            scale: 0.7,
            region_start: [0.75, 0.25, 0.25],
            region_steps: 50,
            region_step: [-0.01, 0.01, 0.01],
        },
    };
    let bytes = toml::to_string(&glow)?.into_bytes();
    effect::glow::validate_with_refs(id.as_str(), &bytes, ReferenceScope::Release, |id| {
        let asset = package.asset(&id.parse().ok()?)?;
        Some(effect::Asset::Bundle(&asset.bytes))
    })?;
    ValidatedAsset::new(Asset {
        id,
        kind: AssetKind::Effect,
        role: Role::Client,
        bytes,
    })
}
