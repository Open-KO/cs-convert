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

/// 51g §1.5.1: the item numbers from which the extension key takes the number's thousand millions.
const HIGH_ITEM: u32 = 1_000_000_000;

pub(crate) fn item_effects(
    base_items: &[ItemBaseEffects],
    extensions: &BTreeMap<u8, Vec<ItemExtensionEffects>>,
) -> (BTreeSet<u32>, BTreeSet<u32>) {
    let mut glows = BTreeSet::new();
    let mut hits = BTreeSet::new();
    for (_, base, ext) in hand_rows(base_items, extensions) {
        glows.extend(choose_glow(base, ext));
        hits.extend(ext.weapon_effect.checked_add(2));
    }
    (glows, hits)
}

/// 51e §4: a hand item number's effects, as its rows name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NamedEffect {
    /// The item number.
    pub(crate) item: u32,
    /// The glow 51e §4 chooses, from the base row's element effect or the extension row's effect; none for a staff with
    /// no fire, ice or lightning damage (Q-1896).
    pub(crate) glow: Option<u32>,
    /// The extension row's effect (X), the variant's `glow_effect` when its row is a glow (MAP-324).
    pub(crate) extension: u32,
}

/// 51e §4: the effects of every hand item number whose extension row names one (the rows [`item_effects`] reads).
pub(crate) fn named_effects(
    base_items: &[ItemBaseEffects],
    extensions: &BTreeMap<u8, Vec<ItemExtensionEffects>>,
) -> Vec<NamedEffect> {
    hand_rows(base_items, extensions)
        .filter(|(item, _, _)| *item != 0)
        .map(|(item, base, ext)| NamedEffect {
            item,
            glow: choose_glow(base, ext),
            extension: ext.weapon_effect,
        })
        .collect()
}

/// The hand items' extension rows that name a weapon effect, each with its item number (0 when it overflows) and base
/// row.
fn hand_rows<'a>(
    base_items: &'a [ItemBaseEffects],
    extensions: &'a BTreeMap<u8, Vec<ItemExtensionEffects>>,
) -> impl Iterator<Item = (u32, &'a ItemBaseEffects, &'a ItemExtensionEffects)> {
    base_items
        .iter()
        // Full item numbers use the low three digits for the extension key (51g §2.2).
        .filter(|base| base.item_id.is_multiple_of(1000) && base.wear_position % 100 <= 4)
        .filter_map(|base| Some((base, extensions.get(&base.extension_table)?)))
        .flat_map(|(base, rows)| {
            // 51g §1.5.1: an item number N reaches its row by the key N ÷ 10⁹ × 1000 + N mod 1000, so a base's rows
            // are those whose key ÷ 1000 is its number ÷ 10⁹ (below 10⁹, the keys under 1000).
            let block = base.item_id / HIGH_ITEM;
            rows.iter()
                .filter(move |row| {
                    row.extension_id / 1000 == block && row.variant_kind != 8 && row.weapon_effect != 0
                })
                .map(move |ext| {
                    let item = base.item_id.checked_add(ext.extension_id % 1000).unwrap_or(0);
                    (item, base, ext)
                })
        })
}

/// 51e §4: the glow of a hand item number whose extension row names effect X (non-zero). With an element effect E on its
/// base row, a staff (item class 110) takes E, E + 10 or E + 20 by its strongest of fire, ice and lightning damage, a tie
/// going to the earlier of the three, and no glow when all three are 0 (Q-1896); another item takes E when its extension
/// row names no base item. Otherwise the glow is X.
fn choose_glow(base: &ItemBaseEffects, ext: &ItemExtensionEffects) -> Option<u32> {
    let elemental = base.element_effect / 1000;
    if elemental == 0 {
        return Some(ext.weapon_effect);
    }
    if base.item_kind == 110 {
        let [fire, ice, lightning, _] = ext.elemental_damage;
        let offset = if [fire, ice, lightning] == [0; 3] {
            return None;
        } else if fire >= ice && fire >= lightning {
            0
        } else if ice >= lightning {
            10
        } else {
            20
        };
        Some(elemental + offset)
    } else if ext.owning_base_item == 0 {
        Some(elemental)
    } else {
        Some(ext.weapon_effect)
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

/// MAP-162: the asset ID of glow `id`.
pub(crate) fn asset_id(id: u32) -> FormatResult<AssetId> {
    Ok(format!("fx/glow/{id}.csglow").parse()?)
}

pub(crate) fn asset(
    id: u32,
    skin: &AssetId,
    tail: Option<&AssetId>,
    tail_count: u8,
    package: &Package,
) -> FormatResult<ValidatedAsset> {
    let id = asset_id(id)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 51g §1.5.1 with 51e §4: a base row at or above 10⁹ reaches the extension rows keyed (its number ÷ 10⁹) × 1000 +
    /// the variant, and one below 10⁹ those under 1000; both share one extension table here. Each item number gets the
    /// effect of its own row: the low base's 110,532,600 row 600's, the high base's 1,110,532,600 row 1600's.
    #[test]
    fn map_162_high_items_take_their_own_extension_rows() {
        let base = |item_id| ItemBaseEffects {
            item_id,
            extension_table: 5,
            item_kind: 70,
            wear_position: 1,
            element_effect: 0,
        };
        let row = |extension_id, weapon_effect| ItemExtensionEffects {
            extension_id,
            owning_base_item: 0,
            weapon_effect,
            variant_kind: 0,
            elemental_damage: [0; 4],
        };
        let bases = [base(110_532_000), base(1_110_532_000)];
        let extensions = BTreeMap::from([(5, vec![row(600, 100), row(1600, 200)])]);
        let named = named_effects(&bases, &extensions);
        let effect = |item, glow| NamedEffect {
            item,
            glow: Some(glow),
            extension: glow,
        };
        assert_eq!(named, [effect(110_532_600, 100), effect(1_110_532_600, 200)]);
        let (glows, hits) = item_effects(&bases, &extensions);
        assert_eq!(glows.into_iter().collect::<Vec<_>>(), [100, 200]);
        assert_eq!(hits.into_iter().collect::<Vec<_>>(), [102, 202]);
    }

    /// 51e §4 (Q-1896): a staff (item class 110) whose base row names element effect 900 and whose extension rows name
    /// effect 801 glows 900, 910 or 920 by its strongest of fire, ice and lightning damage, a tie going to the earlier
    /// (fire tied with ice: 900; ice tied with lightning above fire: 910), and has no glow when all three are 0, whatever
    /// its poison damage; its hit effect is still 803. A sword with element effect 811 and no element damage glows 811.
    /// The glow set holds no row for the staff without a glow.
    #[test]
    fn map_162_a_staff_glows_by_its_strongest_element_q_1896() {
        let base = |item_id, item_kind, element_effect| ItemBaseEffects {
            item_id,
            extension_table: 4,
            item_kind,
            wear_position: 1,
            element_effect,
        };
        let row = |extension_id, elemental_damage| ItemExtensionEffects {
            extension_id,
            owning_base_item: 0,
            weapon_effect: 801,
            variant_kind: 0,
            elemental_damage,
        };
        let bases = [base(210_005_000, 110, 900_000), base(210_006_000, 22, 811_000)];
        let rows = vec![
            row(1, [10, 10, 3, 0]),
            row(2, [5, 70, 9, 0]),
            row(3, [1, 2, 3, 0]),
            row(4, [0, 7, 7, 0]),
            row(5, [0, 0, 0, 64]),
        ];
        let extensions = BTreeMap::from([(4, rows)]);
        let glows: Vec<(u32, Option<u32>)> = named_effects(&bases, &extensions)
            .into_iter()
            .map(|named| {
                assert_eq!(named.extension, 801, "item {}", named.item);
                (named.item, named.glow)
            })
            .collect();
        assert_eq!(
            glows,
            [
                (210_005_001, Some(900)),
                (210_005_002, Some(910)),
                (210_005_003, Some(920)),
                (210_005_004, Some(910)),
                (210_005_005, None),
                (210_006_001, Some(811)),
                (210_006_002, Some(811)),
                (210_006_003, Some(811)),
                (210_006_004, Some(811)),
                (210_006_005, Some(811)),
            ]
        );
        let (glows, hits) = item_effects(&bases, &extensions);
        assert_eq!(glows.into_iter().collect::<Vec<_>>(), [811, 900, 910, 920]);
        assert_eq!(hits.into_iter().collect::<Vec<_>>(), [803]);

        // Only the staff without fire, ice or lightning damage: no glow at all, still its hit effect.
        let alone = BTreeMap::from([(4, vec![row(5, [0, 0, 0, 64])])]);
        let (glows, hits) = item_effects(&bases[..1], &alone);
        assert_eq!(
            (glows.len(), hits.into_iter().collect::<Vec<_>>()),
            (0, vec![803])
        );
    }
}
