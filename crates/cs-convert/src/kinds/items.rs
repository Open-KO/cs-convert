//! Client item tables, models and strings (MAP-320–326, MAP-328 and KOP-100–106).

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::table::{ColumnDef, IntType, NoResolver, RowInput, ScalarType, Schema, TableBuilder};
use cs_pack_core::{AssetId, AssetKind, Role};
use cs_profile::engine::{
    self,
    items::{ITEM_VARIANTS, ITEMS},
};
use ko_formats::{
    tables::{
        creation::CreationTable,
        items::{ItemBase, ItemBaseTable, ItemExtension, ItemExtensionTable, VARIANT_DIVISOR},
    },
    tbl::{Cell, Table},
};
use serde::{Deserialize, Serialize};

use crate::{
    asset::{Asset, Target, ValidatedAsset, compiled_table_id},
    plugin::{ConversionContext, FormatResult},
    profile::items as profile,
    raw_table::{self, Sources},
    report::{Deviation, MissingReason, MissingReference, Report, Warning, WarningClass},
    strings::{escape_braces, rewrite_markup},
    texture::referenced_asset_id,
    writer::Package,
};

#[path = "items/creation.rs"]
mod creation;
pub(crate) use creation::{class_ids, class_line};

const BASE_FILE: &str = "data/item_org_us.tbl";
/// MAP-322 (Q-2009): the `items` column for the weight the server counts toward carried weight.
const CARRY_WEIGHT: &str = "carry_weight";
const SERVER_DURABILITY: &str = "server_durability";
/// KOP-361: each premium item, the kind it gives and for how many days.
const PREMIUM_ITEMS: [(u32, u8, u16); 3] = [(800_037_000, 2, 30), (800_038_000, 2, 30), (800_080_000, 3, 30)];
const RESOURCE_LIMIT: u32 = 100_000_000;

/// 51g §1.5.1 (Q-1866, Q-1867): item numbers from 10⁹ on reach their extension row by the key
/// N ÷ 10⁹ × 1000 + N mod 1000, in their base row's table.
const HIGH_ITEM: u32 = 1_000_000_000;

/// 51g §1.5.1: the variant row of key `key` in the extension table `set`. The engine resolves an item number N by its
/// base row's variant set s and N mod 1000 (ITM-001), so a key k of 1000 or more, reached by the numbers of
/// N ÷ 10⁹ = k ÷ 1000, is the row of set `set` + 1000 × (k ÷ 1000), which [`variant_set`] gives the base rows of those
/// numbers. Keys below 1000 keep set `set`. `None` for a key no item number reaches (k ÷ 1000 above u32's 4).
fn variant_id(set: u8, key: u32) -> Option<u32> {
    let high = key / VARIANT_DIVISOR;
    (high <= u32::MAX / HIGH_ITEM)
        .then(|| (u32::from(set) + VARIANT_DIVISOR * high) * VARIANT_DIVISOR + key % VARIANT_DIVISOR)
}

/// 51g §1.5.1: the variant set of a base row of number `id` naming the extension table `set` (see [`variant_id`]).
fn variant_set(id: u32, set: u8) -> u16 {
    // At most 255 + 1000 × 4, within u16.
    (u32::from(set) + VARIANT_DIVISOR * (id / HIGH_ITEM)) as u16
}

/// 51g §1.5.1 (Q-1867): the extension table a base row names, as its variant set's table: the tables 1534 has, and
/// any further table the client ships (2145 and later ship 43 and 44). A row naming a table the client does not ship
/// keeps it when 1534 has it, and is reported either way.
pub(crate) fn base_table(row: &ItemBase, shipped: &BTreeSet<u8>) -> Option<u8> {
    row.variant_set().or_else(|| {
        shipped
            .contains(&row.extension_table)
            .then_some(row.extension_table)
    })
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Counts {
    base_rows_read: usize,
    base_rows: usize,
    variant_rows_read: usize,
    variant_rows: usize,
    item_looks_rows: usize,
    missing_parts: BTreeSet<String>,
    missing_plugs: BTreeSet<String>,
    invalid_variant_sets: usize,
    /// 51g §1.5.1 (Q-1867): base rows naming an extension table the client does not ship, by row key.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    unshipped_extension_tables: BTreeSet<u32>,
    /// MAP-324 (Q-968): variant rows no weapon or shield references, whose glow and trail are left null.
    unweaponed_visual_rows: usize,
    copied_variant_sets: usize,
    copied_sets_with_model_override: usize,
    /// MAP-343: each copied set and its copy.
    copied_set_causes: Vec<String>,
    /// MAP-341 (Q-1572): robe rows on body 4, and on bodies 12 and 13 of exempt item kinds only, written without
    /// `hides`.
    robe_rows_exempt_body_4: usize,
    robe_rows_exempt_bodies_12_13: usize,
    /// MAP-341 (Q-1572): robe rows on bodies 12 and 13 whose model serves exempt and non-exempt item kinds; they
    /// keep `hides`.
    robe_rows_mixed: Vec<String>,
    unreachable_base_rows: usize,
    /// MAP-322 (Q-1527): export `ITEM` numbers in shop group 231, and the converted base items given `no_sell` for it.
    unsellable_group_export_items: usize,
    unsellable_group_items: usize,
    /// MAP-322 (Q-2009): base items given a `carry_weight`, the server's `ITEM.Weight` where it differs from column 19.
    #[serde(skip_serializing_if = "is_zero")]
    carry_weight_items: usize,
    /// MAP-322 (Q-2024): base items given a `server_durability`, the server's `ITEM.Duration` where it differs from
    /// column 20.
    #[serde(skip_serializing_if = "is_zero")]
    server_durability_items: usize,
    skipped_variant_rows: usize,
    invalid_model_resources: usize,
    unknown_creation_items: BTreeSet<u32>,
    default_clothing_known: usize,
    creation_rows: usize,
    /// CONV-070 (Q-1873): creation rows of a race the stock profile does not have (a later client's), left out, by key.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    creation_rows_unknown_race: Vec<u32>,
    /// MAP-344 (Q-1878, Q-1882): the costume bases' effect plugs named on their `items` rows, and the plug files that
    /// do not exist (counted, not warned).
    #[serde(skip_serializing_if = "is_zero")]
    costume_effect_plugs: usize,
    #[serde(skip_serializing_if = "is_zero")]
    costume_effect_plugs_missing: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Default)]
pub(crate) struct Text {
    pub(crate) ko: BTreeMap<String, String>,
    pub(crate) items: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct Rows<T> {
    row: Vec<T>,
}

#[derive(Serialize)]
struct Base {
    id: u32,
    name: String,
    description: Option<String>,
    icon: Option<AssetId>,
    category: &'static str,
    kind: u8,
    familiar: &'static str,
    familiar_kind: Option<u16>,
    familiar_food: u16,
    variant_set: Option<u16>,
    model: Option<u32>,
    /// MAP-344 (Q-1878, Q-1882): a costume base's effect plugs, `_1` and `_2` of its column 7, gated.
    #[serde(skip_serializing_if = "Option::is_none")]
    effect_plug: Option<AssetId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effect_plug_left: Option<AssetId>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    effect_plug_gated: bool,
    slots: &'static [u8],
    blocks: &'static [u8],
    grade: u8,
    stack_max: u32,
    wear: &'static str,
    capacity: u16,
    use_dead: bool,
    ko_hotkey_type: bool,
    /// MAP-162 profile column (Q-1883): the base row's element effect (column 26), whose ÷ 1000 the `weapon_visuals`
    /// rule reads as the elemental glow; 0 = none.
    ko_element_effect: u32,
    #[serde(flatten)]
    item_fields: BTreeMap<&'static str, i32>,
    weight: i16,
    /// MAP-322 (Q-2009): written only when the engine's `items` schema declares the column.
    #[serde(skip_serializing_if = "Option::is_none")]
    carry_weight: Option<u32>,
    price: i32,
    durability_max: i16,
    /// MAP-322 (Q-2024): written only when the engine's `items` schema declares the column.
    #[serde(skip_serializing_if = "Option::is_none")]
    server_durability: Option<u32>,
    /// KOP-361 (PRM-011): the premium kind and days using the item gives, with `ko.premium` `accounts` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    premium_kind: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    premium_days: Option<u16>,
    races: Vec<u8>,
    classes: Vec<u16>,
    level_min: i8,
    level_max: i8,
    attack: i16,
    defence: i16,
    attack_interval: f64,
    reach: f64,
    swing_sound: Option<u32>,
    struck_sound: Option<u32>,
    use_skill: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    use_consume: Option<u32>,
    flags: BTreeSet<&'static str>,
    #[serde(flatten)]
    requirements: BTreeMap<&'static str, i16>,
}

#[derive(Clone, Default, Serialize)]
struct Variant {
    id: u32,
    name: Option<String>,
    name_mode: &'static str,
    upgrade: u32,
    rarity: u8,
    grade: u8,
    icon: Option<AssetId>,
    model: Option<u32>,
    attack: i16,
    defence: i16,
    durability_max: i16,
    level_min: i16,
    level_max: i16,
    interval_percent: i16,
    ko_ext_int: i16,
    ko_owner: u32,
    ko_rank: i32,
    ko_title: i32,
    /// MAP-323 profile column (ITM-087, Q-1582): the reversed-item glow step that `items.emissive` tests.
    ko_glow: u8,
    /// MAP-162 profile columns (Q-1883) for the `weapon_visuals` rule: the extension row's fire, ice, lightning and
    /// poison damage (columns 22 to 25).
    ko_fire_damage: u8,
    ko_ice_damage: u8,
    ko_lightning_damage: u8,
    ko_poison_damage: u8,
    price_factor: f64,
    glow_effect: Option<u32>,
    trail_colour: Option<[u8; 4]>,
    hit_effect: Option<u32>,
    #[serde(flatten)]
    requirements: BTreeMap<&'static str, i16>,
}

#[derive(Serialize)]
struct Look {
    id: u32,
    model: u32,
    body: u32,
    part: Option<AssetId>,
    plug: Option<AssetId>,
    hides: &'static [&'static str],
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct PartModel {
    prefix: u32,
    resource: u32,
    robe: bool,
}

/// MAP-326 (Q-2611): the body piece a wear position dresses, 5 to 9; the costume pieces 105 to 109 count as 5 to 9, as
/// the stock client takes the position modulo 100. The costume hands, 100 to 104, are none.
fn body_piece(wear_position: u8) -> Option<u8> {
    match wear_position {
        5..=9 => Some(wear_position),
        105..=109 => Some(wear_position - 100),
        _ => None,
    }
}

impl PartModel {
    fn of(row: &ItemBase) -> Option<Self> {
        let piece = body_piece(row.wear_position)?;
        // MAP-326 (Q-2634): any model number names a file; nine digits give a two-digit first group.
        (row.model_resource != 0).then_some(Self {
            prefix: if row.sale_kind == 2 {
                0
            } else {
                row.item_id / 10_000 % 100
            },
            resource: row.model_resource,
            robe: row.robe == 1 && piece == 5,
        })
    }

    fn path(self, body: u32) -> Option<String> {
        let resource = model_digits(self.resource.checked_add(body.checked_mul(1000)?)?);
        let prefix = if self.prefix == 0 {
            String::new()
        } else {
            format!("{:02}_", self.prefix)
        };
        Some(format!("item/{prefix}{resource}.n3cpart"))
    }
}

/// MAP-341 (Q-1572): for nation-2 characters the stock client ignores the robe byte of items whose number ÷ 1,000,000
/// is one of these.
pub(crate) const ROBE_EXEMPT_KINDS: [u32; 6] = [266, 276, 567, 577, 967, 969];
/// MAP-341 (Q-1572): the only body looks rows 4 and 5 share; no robe row on it hides.
pub(crate) const ROBE_EXEMPT_BODY: u32 = 4;
/// MAP-341 (Q-1572): the bodies on which robe rows of only `ROBE_EXEMPT_KINDS` hide nothing.
pub(crate) const ROBE_EXEMPT_KIND_BODIES: [u32; 2] = [12, 13];

/// MAP-341 (Q-1572): the item kinds (number ÷ 1,000,000) of the base rows each robe model serves.
type RobeKinds = BTreeMap<PartModel, BTreeSet<u32>>;

/// MAP-326: the distinct (P, R, r) triples of body items and their model numbers, in order; with MAP-341's item kinds
/// of each robe triple (Q-1572).
/// The numbers made for the body models skip `taken`, the numbers hand models use (MAP-326, Q-2634).
fn part_models(base: &ItemBaseTable, taken: &BTreeSet<u32>) -> (BTreeMap<PartModel, u32>, RobeKinds) {
    let mut kinds = RobeKinds::new();
    for row in base.kept_rows() {
        if let Some(model) = PartModel::of(row) {
            let entry = kinds.entry(model).or_default();
            if model.robe {
                entry.insert(row.item_id / 1_000_000);
            }
        }
    }
    let numbers = (RESOURCE_LIMIT + 1..).filter(|number| !taken.contains(number));
    let parts = kinds.keys().copied().zip(numbers).collect();
    kinds.retain(|model, _| model.robe);
    (parts, kinds)
}

/// How MAP-341 (Q-1572) writes one `item_looks` row's `hides`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RobeLook {
    /// Not a robe: no `hides`.
    None,
    /// A robe that hides the lower body.
    Hides,
    /// A robe the stock client ignores here: no `hides`.
    Exempt,
    /// A robe model serving exempt and non-exempt item kinds on bodies 12 or 13: reported, keeps `hides`.
    Mixed,
}

impl RobeLook {
    fn of(model: PartModel, body: u32, kinds: &RobeKinds) -> Self {
        if !model.robe {
            return Self::None;
        }
        if body == ROBE_EXEMPT_BODY {
            return Self::Exempt;
        }
        if !ROBE_EXEMPT_KIND_BODIES.contains(&body) {
            return Self::Hides;
        }
        let kinds = kinds.get(&model).into_iter().flatten();
        let (exempt, other): (Vec<u32>, Vec<u32>) = kinds.partition(|kind| ROBE_EXEMPT_KINDS.contains(kind));
        match (exempt.is_empty(), other.is_empty()) {
            (true, _) => Self::Hides,
            (false, true) => Self::Exempt,
            (false, false) => Self::Mixed,
        }
    }

    fn hides(self) -> &'static [&'static str] {
        match self {
            Self::Hides | Self::Mixed => &["lower"],
            Self::None | Self::Exempt => &[],
        }
    }

    /// Counts the row in the report's MAP-341 figures.
    fn record(self, counts: &mut Counts, model: u32, body: u32, kinds: Option<&BTreeSet<u32>>) {
        match self {
            Self::Exempt if body == ROBE_EXEMPT_BODY => counts.robe_rows_exempt_body_4 += 1,
            Self::Exempt => counts.robe_rows_exempt_bodies_12_13 += 1,
            Self::Mixed => {
                let kinds = kinds
                    .into_iter()
                    .flatten()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                counts
                    .robe_rows_mixed
                    .push(format!("model {model} body {body}: item kinds {kinds}"));
            }
            Self::None | Self::Hides => {}
        }
    }
}

/// MAP-344: the effect plug `Chr\A_BBBB_CC_D_<hand>.n3fxplug` of a costume's resource digits (51g §2.6).
fn costume_plug_file(digits: &str, hand: u8) -> String {
    format!("chr/{digits}_{hand}.n3fxplug")
}

/// MAP-326 (Q-2634): a model number's digit groups, `A_BBBB_CC_D` with A = R divided by 10,000,000, unlimited (at least one
/// digit), as the stock client prints it: nine digits give a two-digit first group.
fn model_digits(resource: u32) -> String {
    format!(
        "{}_{:04}_{:02}_{}",
        resource / 10_000_000,
        resource / 1000 % 10_000,
        resource / 10 % 100,
        resource % 10,
    )
}

/// MAP-326 (Q-2634): whether a hand model's number is one of MAP-723's fixed cloak and clan-grade models.
fn clan_model(resource: u32) -> bool {
    crate::server::clans::clan_plugs().any(|(model, ..)| model == resource)
}

fn digits(resource: u32) -> Option<String> {
    (resource < RESOURCE_LIMIT).then(|| {
        format!(
            "{}_{:04}_{:02}_{}",
            resource / 10_000_000,
            resource / 1000 % 10_000,
            resource / 10 % 100,
            resource % 10,
        )
    })
}

/// MAP-322: an icon resource's digit groups. A later client's nine-digit number has a two-digit first group (Q-2350).
/// MAP-322 (CONV-076, Q-2621): the client file of a 1534 item icon resource.
pub(crate) fn icon_file(resource: u32) -> Option<String> {
    icon_digits(resource, false).map(|digits| format!("ui/itemicon_{digits}.dxt"))
}

fn icon_digits(resource: u32, later: bool) -> Option<String> {
    digits(resource).or_else(|| {
        (later && resource < RESOURCE_LIMIT * 10).then(|| {
            format!(
                "{:02}_{:04}_{:02}_{}",
                resource / 10_000_000,
                resource / 1000 % 10_000,
                resource / 10 % 100,
                resource % 10,
            )
        })
    })
}

struct Conversion<'a, 'b> {
    context: &'a ConversionContext<'a>,
    package: &'b Package,
    report: &'b mut Report,
    counts: Counts,
    text: Text,
    sounds: Option<&'a BTreeSet<u32>>,
    resurrection_skills: &'a BTreeSet<u32>,
    /// MAP-322 (Q-1527): export items in shop group 231; empty without the server export.
    unsellable_group: &'a BTreeSet<u32>,
    /// MAP-322 (Q-1477): the skills of the stock resurrection-window test, when the server data sets `use_dead`.
    stock_resurrection_skills: Option<BTreeSet<u32>>,
    hotkey_skills: BTreeSet<u32>,
    /// MAP-508, MAP-537 (Q-197): the continuance skills (main column 15 = 240), whose items are consumed on use;
    /// empty with `--ko-continuance stock`.
    continuance_skills: BTreeSet<u32>,
    effects: EffectReferences,
    hands: BTreeSet<u32>,
    /// CONV-070 (51b §5.6): the base items that load a skeletal plug, with their models.
    skeletal: BTreeMap<u32, u32>,
    /// 51b §5.6 (Q-1873): the models the variants of those items override theirs with, which stay skeletal plugs.
    skeletal_variants: BTreeSet<u32>,
    /// The models of the skeletal-plug items and variants converted, whose looks rows name a skeletal plug.
    skeletal_hands: BTreeSet<u32>,
    /// 51g §1.5.1 (Q-1867): the extension tables the client ships.
    shipped: BTreeSet<u8>,
    /// MAP-673 (Q-1872): the client base rows whose own name is untranslated, each with the name written in its
    /// place: the server source's plain-text `strName` for the item, else empty.
    untranslated: BTreeMap<u32, String>,
}

pub(crate) fn write(
    sources: &Sources,
    context: &ConversionContext<'_>,
    sounds: Option<&BTreeSet<u32>>,
    server: Option<&crate::server::ServerData>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<Text> {
    let engine = engine::engine_tables()?;
    write_for(&engine, sources, context, sounds, server, report, package)
}

/// [`write`] against the engine tables `engine`.
fn write_for(
    engine: &cs_profile::EngineTables,
    sources: &Sources,
    context: &ConversionContext<'_>,
    sounds: Option<&BTreeSet<u32>>,
    server: Option<&crate::server::ServerData>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<Text> {
    let Some(base) = sources.table(raw_table::BASE) else {
        return Ok(Text::default());
    };
    let base = ItemBaseTable::from_table(base)?;
    // MAP-326 (Q-2634): the hand models' numbers, which the body models' numbers skip.
    let mut taken: BTreeSet<u32> = base
        .kept_rows()
        .chain(
            server
                .into_iter()
                .flat_map(crate::server::companions::server_items)
                .collect::<Vec<_>>()
                .iter(),
        )
        .filter(|row| row.wear_position <= 4)
        .map(|row| row.model_resource)
        .collect();
    for (_, table) in sources.extensions() {
        taken.extend(
            ItemExtensionTable::from_table(table)?
                .rows
                .iter()
                .map(|row| row.model_resource),
        );
    }
    let (parts, robe_kinds) = part_models(&base, &taken);
    let shipped: BTreeSet<u8> = sources.extensions().iter().map(|(set, _)| *set).collect();
    let hand_sets: BTreeSet<_> = base
        .kept_rows()
        .filter(|row| row.wear_position <= 4)
        .filter_map(|row| base_table(row, &shipped))
        .collect();
    // MAP-343: the sets body items use, the costume body pieces included (Q-2611).
    let body_sets: BTreeSet<_> = base
        .kept_rows()
        .filter(|row| body_piece(row.wear_position).is_some())
        .filter_map(|row| base_table(row, &shipped))
        .collect();

    let resurrection_skills =
        server.map_or_else(BTreeSet::new, crate::server::ServerData::self_resurrection_skills);
    let unsellable_group =
        server.map_or_else(BTreeSet::new, crate::server::ServerData::unsellable_group_items);
    let untranslated_bases: BTreeSet<u32> = base
        .rows
        .iter()
        .filter(|row| untranslated(&row.name))
        .map(|row| row.item_id)
        .collect();
    let server_names = server.map_or_else(BTreeMap::new, |server| {
        crate::server::companions::item_names(server, &untranslated_bases)
    });
    let untranslated_bases = untranslated_bases
        .into_iter()
        .map(|id| {
            let name = server_names
                .get(&id)
                .filter(|name| plain_text(name))
                .map_or_else(String::new, |name| (*name).to_owned());
            (id, name)
        })
        .collect();
    let mut conversion = Conversion {
        context,
        package,
        report,
        counts: Counts {
            base_rows_read: base.rows_read(),
            unsellable_group_export_items: unsellable_group.len(),
            ..Counts::default()
        },
        text: Text::default(),
        sounds,
        resurrection_skills: &resurrection_skills,
        unsellable_group: &unsellable_group,
        stock_resurrection_skills: server.map(|_| {
            sources
                .table("skill_magic_main")
                .into_iter()
                .flat_map(|table| &table.rows)
                .filter(|(id, row)| stock_resurrection_skill(**id, row.get(14)))
                .map(|(&id, _)| id)
                .collect()
        }),
        // MAP-407: detail type 6 or pair (0, 1) can be placed on a hotkey.
        continuance_skills: continuance_skills(sources, context),
        hotkey_skills: sources
            .table("skill_magic_main")
            .into_iter()
            .flat_map(|table| &table.rows)
            .filter_map(|(&id, row)| match (row.get(26), row.get(27)) {
                (Some(Cell::U32(6)), _)
                | (_, Some(Cell::U32(6)))
                | (Some(Cell::U32(0)), Some(Cell::U32(1))) => Some(id),
                _ => None,
            })
            .collect(),
        effects: EffectReferences::from_package(package)?,
        hands: BTreeSet::new(),
        skeletal: sources
            .skeletal()
            .iter()
            .filter(|plug| !plug.is_variant())
            .map(|plug| (plug.item, plug.model))
            .collect(),
        skeletal_variants: sources
            .skeletal()
            .iter()
            .filter(|plug| plug.is_variant())
            .map(|plug| plug.model)
            .collect(),
        skeletal_hands: BTreeSet::new(),
        shipped,
        untranslated: untranslated_bases,
    };
    let mut variants = Vec::new();
    let mut copied = BTreeSet::new();
    for (set, table) in sources.extensions() {
        let extension = ItemExtensionTable::from_table(table)?;
        conversion.counts.variant_rows_read += extension.rows_read();
        let file = format!("data/item_ext_{set}_us.tbl");
        let start = variants.len();
        let mut has_model_override = false;
        for row in &extension.rows {
            if variant_id(*set, row.extension_id).is_none() {
                conversion.counts.skipped_variant_rows += 1;
                conversion.warn(
                    &file,
                    format!("MAP-323: extension key {} out of range", row.extension_id),
                );
                continue;
            }
            has_model_override |= row.model_resource != 0;
            let variant = conversion.variant(&file, *set, row, hand_sets.contains(set))?;
            variants.push(variant);
        }
        // A body item sharing a set with a model override keeps its base part (MAP-326, MAP-343). A costume row
        // has no model (MAP-344) and causes no copy (Q-2610).
        if body_sets.contains(set) && has_model_override {
            copied.insert(*set);
            conversion.counts.copied_sets_with_model_override += 1;
            conversion
                .counts
                .copied_set_causes
                .push(format!("set {set} as {}: column 6", u64::from(*set) + 100));
            variants.extend(
                variants[start..]
                    .iter()
                    .cloned()
                    .map(|mut row| {
                        row.id += 100 * VARIANT_DIVISOR;
                        row.model = None;
                        row
                    })
                    .collect::<Vec<_>>(),
            );
        }
    }
    variants.sort_unstable_by_key(|row| row.id);
    // MAP-410: each set row's name (column 2) is the string `ko.set.<id>.name` of `ko/set_bonuses`.
    for (&id, fields) in sources
        .table("set_item")
        .map(|table| &table.rows)
        .into_iter()
        .flatten()
    {
        if let Some(Cell::String(name)) = fields.get(1) {
            let name = ko_formats::text::decode_cp949_lossy(name);
            insert_text(&mut conversion.text.ko, raw_table::set_name_id(id), text(&name));
        }
    }
    // MAP-322 (Q-2009): with server data, a client row's `carry_weight` is the server's `ITEM.Weight` where it differs
    // from column 19; written once the engine's `items` schema declares the column, else reported as waiting.
    let server_weights = server.map_or_else(BTreeMap::new, crate::server::companions::item_weights);
    let carry_declared = engine
        .get(ITEMS)
        .is_some_and(|schema| schema.column(CARRY_WEIGHT).is_some());
    // MAP-322 (Q-2024): likewise `server_durability`, the server's `ITEM.Duration` where it differs from column 20.
    let server_durations = server.map_or_else(BTreeMap::new, crate::server::companions::item_durations);
    let durability_declared = engine
        .get(ITEMS)
        .is_some_and(|schema| schema.column(SERVER_DURABILITY).is_some());
    let mut bases = Vec::new();
    for row in &base.rows {
        if !row.has_reachable_key() {
            conversion.counts.unreachable_base_rows += 1;
            continue;
        }
        let mut item = conversion.base(row, &parts, &copied)?;
        if let Some(&weight) = server_weights
            .get(&row.item_id)
            .filter(|&&weight| weight != i32::from(row.weight))
        {
            if carry_declared {
                item.carry_weight = Some(conversion.carry_weight(row.item_id, weight));
            } else {
                conversion
                    .report
                    .tables_waiting
                    .insert("items.carry_weight", "MAP-322 (Q-2009)");
            }
        }
        if let Some(&duration) = server_durations
            .get(&row.item_id)
            .filter(|&&duration| duration != i32::from(row.durability))
        {
            if durability_declared {
                item.server_durability = Some(conversion.server_durability(row.item_id, duration));
            } else {
                conversion
                    .report
                    .tables_waiting
                    .insert("items.server_durability", "MAP-322 (Q-2024)");
            }
        }
        bases.push(item);
    }
    let mut familiar_ids = BTreeMap::new();
    if let Some(server) = server {
        use crate::server::companions;
        let known: BTreeSet<_> = bases.iter().map(|row| row.id).collect();
        for item in companions::server_items(server) {
            if matches!(item.item_kind, 151 | 152)
                && let Some(kind) = companions::familiar_id(item.item_id)
            {
                familiar_ids.insert(item.item_id, kind);
            }
            if !known.contains(&item.item_id) {
                bases.push(conversion.base(&item, &parts, &copied)?);
            }
        }
    }
    // KOP-361 (our reading of the names and help text): with `ko.premium` `accounts`, the three premium items give
    // their kind for 30 days, where the engine's `items` declare the columns.
    let premium_declared = engine.get(ITEMS).is_some_and(|schema| {
        schema.column("premium_kind").is_some() && schema.column("premium_days").is_some()
    });
    if premium_declared && crate::profile::rules::constant_value("ko.premium", 1.0) == 2.0 {
        for item in &mut bases {
            if let Some(&(_, kind, days)) = PREMIUM_ITEMS.iter().find(|&&(id, ..)| id == item.id) {
                item.premium_kind = Some(kind);
                item.premium_days = Some(days);
            }
        }
    }
    let kinds: BTreeSet<_> = familiar_ids.values().copied().collect();
    for item in &mut bases {
        item.familiar_kind = match item.kind {
            150 => match item.id {
                600001000 if kinds.contains(&1) => Some(1),
                600002000 if kinds.contains(&2) => Some(2),
                600003000 if kinds.contains(&3) => Some(3),
                _ => None,
            },
            151 | 152 => familiar_ids.get(&item.id).copied(),
            _ => None,
        };
    }
    // MAP-324 (Q-968): a variant row that no `weapon` or `shield` item references has null `glow_effect` and
    // `trail_colour` (FXR-086 draws them on weapons only); the report counts those rows.
    let weapon_sets: BTreeSet<u32> = bases
        .iter()
        .filter(|row| matches!(row.category, "weapon" | "shield"))
        .filter_map(|row| row.variant_set.map(u32::from))
        .collect();
    conversion.counts.unweaponed_visual_rows = strip_unweaponed_visuals(&mut variants, &weapon_sets);
    let bodies = player_bodies(sources.table("upc_defaultlooks"));
    let looks = conversion.looks(&parts, &robe_kinds, &bodies)?;
    conversion.counts.base_rows = bases.len();
    conversion.counts.variant_rows = variants.len();
    conversion.counts.copied_variant_sets = copied.len();
    conversion.counts.item_looks_rows = looks.len();

    let variant_ids = variants.iter().map(|row| row.id).collect::<BTreeSet<_>>();
    let base_sets = bases
        .iter()
        .map(|row| (row.id, row.variant_set))
        .collect::<BTreeMap<_, _>>();
    // MAP-349 lists the class defaults by their first full number. Only their existence is reported.
    conversion.counts.default_clothing_known = [206_001_001, 246_001_001, 266_001_001, 286_001_001]
        .into_iter()
        .filter(|id| resolves(*id, &base_sets, &variant_ids).is_some_and(|(_, variant)| variant))
        .count();

    let base_schema = item_schema(engine, ITEMS)?;
    let variant_schema = item_schema(engine, ITEM_VARIANTS)?;
    let looks_schema = engine
        .get("item_looks")
        .ok_or("missing engine item_looks schema")?;
    let mut assets = vec![
        compile_items(ITEMS, Role::Both, &asset_schema(&base_schema)?, bases)?,
        compile_items(
            ITEM_VARIANTS,
            Role::Both,
            &asset_schema(&variant_schema)?,
            variants,
        )?,
        compile_items("item_looks", Role::Client, looks_schema, looks)?,
        base_schema,
        variant_schema,
    ];
    if let Some(table) = sources.table(raw_table::CREATION) {
        let mut creation = CreationTable::from_table(table)?;
        for (race, classes) in creation::by_class(&mut creation) {
            conversion.warn(
                "data/newchrvalue.tbl",
                format!(
                    "MAP-195 (Q-2133): creation row {race} is keyed by race alone and stands for classes {classes:?}"
                ),
            );
        }
        for row in &creation.rows {
            for id in [row.right_hand, row.left_hand].into_iter().chain(row.body_items) {
                if id != 0 && resolves(id, &base_sets, &variant_ids).is_none() {
                    conversion.counts.unknown_creation_items.insert(id);
                }
            }
        }
        conversion.counts.creation_rows = creation.rows.len();
        conversion.counts.creation_rows_unknown_race = creation::unknown_races(&creation);
        assets.extend(creation::write(
            &creation,
            &mut conversion.text.ko,
            conversion.package,
        )?);
    }
    conversion
        .text
        .items
        .insert("items.name_upgrade".into(), "{name}(+{upgrade})".into());
    conversion.record_deviations();
    conversion.report.items = Some(conversion.counts);
    let entries = conversion.text;
    package.add(assets)?;
    profile::write(package)?;
    Ok(entries)
}

/// CONV-012: the stock files `write` looks up by asset ID, followed as references from the item tables: the icons
/// of the base and extension rows (MAP-322, column `icon_resource`), the hand plugs and body parts of their models
/// (MAP-326, column `model_resource` with the player bodies of `upc_defaultlooks`) and the cloak plugs (MAP-723).
pub(crate) fn references(
    sources: &Sources,
    server: Option<&crate::server::ServerData>,
) -> FormatResult<BTreeSet<String>> {
    let mut paths = BTreeSet::new();
    let Some(base) = sources.table(raw_table::BASE) else {
        return Ok(paths);
    };
    let base = ItemBaseTable::from_table(base)?;
    let shipped: BTreeSet<u8> = sources.extensions().iter().map(|(set, _)| *set).collect();
    let hand_sets: BTreeSet<_> = base
        .kept_rows()
        .filter(|row| row.wear_position <= 4)
        .filter_map(|row| base_table(row, &shipped))
        .collect();
    let mut icons = BTreeSet::new();
    let mut hands = BTreeSet::new();
    let known: BTreeSet<_> = base.kept_rows().map(|row| row.item_id).collect();
    let server_items: Vec<_> = server
        .into_iter()
        .flat_map(crate::server::companions::server_items)
        .filter(|item| !known.contains(&item.item_id))
        .collect();
    let skeletal: BTreeSet<u32> = sources.skeletal().iter().map(|plug| plug.item).collect();
    // 51b §5.6 (Q-1873): the models of the skeletal-plug items' overriding variants load a `.n3chrplug`, not a rigid plug.
    let skeletal_models: BTreeSet<u32> = sources
        .skeletal()
        .iter()
        .filter(|plug| plug.is_variant())
        .map(|plug| plug.model)
        .collect();
    for row in base.kept_rows().chain(&server_items) {
        icons.insert(row.icon_resource);
        if !clan_model(row.model_resource)
            && row.wear_position <= 4
            && row.model_resource != 0
            && !skeletal.contains(&row.item_id)
        {
            hands.insert(row.model_resource);
        }
    }
    // CONV-012 (Q-1567), MAP-344 (Q-1882): a costume base (wear position 100 and above) names the effect plugs
    // `Chr\A_BBBB_CC_D_<1|2>.n3fxplug` of its column 7 (51g §2.6) on its `items` row.
    let costumes: BTreeSet<u32> = base
        .kept_rows()
        .chain(&server_items)
        .filter(|row| row.wear_position >= 100 && row.model_resource != 0)
        .map(|row| row.model_resource)
        .collect();
    for (set, table) in sources.extensions() {
        for row in ItemExtensionTable::from_table(table)?.rows {
            if variant_id(*set, row.extension_id).is_none() {
                continue;
            }
            icons.insert(row.icon_resource);
            if row.variant_kind != 8
                && !clan_model(row.model_resource)
                && row.model_resource != 0
                && hand_sets.contains(set)
                && !skeletal_models.contains(&row.model_resource)
            {
                hands.insert(row.model_resource);
            }
        }
    }
    paths.extend(
        icons
            .into_iter()
            .filter(|&icon| icon != 0)
            .filter_map(digits)
            .map(|digits| format!("ui/itemicon_{digits}.dxt")),
    );
    paths.extend(
        hands
            .into_iter()
            .map(model_digits)
            .map(|digits| format!("item/{digits}.n3cplug")),
    );
    // CONV-070 (51b §5.6): the skeletal plugs the client has for its flagged hand items and their overriding variants.
    paths.extend(sources.skeletal().iter().filter_map(|plug| plug.plug.clone()));
    paths.extend(
        costumes
            .into_iter()
            .filter_map(digits)
            .flat_map(|digits| [1, 2].map(|hand| costume_plug_file(&digits, hand))),
    );
    let bodies = player_bodies(sources.table("upc_defaultlooks"));
    for model in base
        .kept_rows()
        .filter_map(PartModel::of)
        .collect::<BTreeSet<_>>()
    {
        paths.extend(bodies.iter().filter_map(|&body| model.path(body)));
    }
    paths.extend(crate::server::clans::clan_plugs().map(|(_, _, path)| path));
    Ok(paths)
}

fn player_bodies(looks: Option<&Table>) -> BTreeSet<u32> {
    looks
        .into_iter()
        .flat_map(|table| table.rows.keys())
        .map(|&id| if id == 5 { 4 } else { id })
        .filter(|id| matches!(id, 1..=4 | 11..=13))
        .collect()
}

fn resolves(id: u32, base: &BTreeMap<u32, Option<u16>>, variants: &BTreeSet<u32>) -> Option<(u32, bool)> {
    let extension = id % VARIANT_DIVISOR;
    let base_id = id - extension;
    let variant = match *base.get(&base_id)? {
        Some(set) => variants.contains(&(u32::from(set) * VARIANT_DIVISOR + extension)),
        None if extension == 0 => false,
        None => return None,
    };
    Some((base_id, variant))
}

fn table_asset<T: Serialize>(name: &str, role: Role, row: Vec<T>) -> FormatResult<ValidatedAsset> {
    ValidatedAsset::toml(
        &format!("tables/{name}.toml"),
        AssetKind::Table,
        role,
        &Rows { row },
    )
}

pub(crate) fn item_schema(engine: &cs_profile::EngineTables, name: &str) -> FormatResult<ValidatedAsset> {
    let schema = engine
        .get(name)
        .ok_or_else(|| format!("missing engine {name} schema"))?;
    let fields: &[&str] = if name == "items" {
        &[
            "ko_wear",
            "ko_wear_raw",
            "ko_stack",
            "ko_sale",
            "ko_race",
            "ko_class",
            "ko_rank",
            "ko_title",
            "ko_base_int",
            "ko_family",
            "ko_shop_group",
            "ko_marker",
            "ko_shop_slot",
            "ko_np_price",
            "ko_group",
        ]
    } else {
        &["ko_ext_int", "ko_rank", "ko_title"]
    };
    let extra = if name == "items" {
        ColumnDef::scalar("ko_hotkey_type", ScalarType::Bool).with_default(false)
    } else {
        ColumnDef::scalar("ko_owner", ScalarType::int(IntType::U32)).with_default(0u32)
    };
    raw_table::extended_schema(
        name,
        schema,
        profile::STAT_COLUMNS
            .map(|column| ColumnDef::scalar(column, ScalarType::int(IntType::I16)).with_default(0i16))
            .into_iter()
            .chain(
                fields
                    .iter()
                    .map(|field| ColumnDef::scalar(field, ScalarType::int(IntType::I32)).with_default(0i32)),
            )
            .chain([extra])
            .chain((name == "items").then(|| {
                ColumnDef::scalar("ko_familiar_level", ScalarType::int(IntType::U16)).with_default(0u16)
            }))
            .chain(
                (name != "items")
                    .then(|| ColumnDef::scalar("ko_glow", ScalarType::int(IntType::U8)).with_default(0u8)),
            )
            // MAP-162 (Q-1883): the columns the `weapon_visuals` rule reads beside the engine's.
            .chain((name == "items").then(|| {
                ColumnDef::scalar("ko_element_effect", ScalarType::int(IntType::U32)).with_default(0u32)
            }))
            .chain(
                (name != "items")
                    .then_some([
                        "ko_fire_damage",
                        "ko_ice_damage",
                        "ko_lightning_damage",
                        "ko_poison_damage",
                    ])
                    .into_iter()
                    .flatten()
                    .map(|column| ColumnDef::scalar(column, ScalarType::int(IntType::U8)).with_default(0u8)),
            ),
    )
}

fn asset_schema(asset: &ValidatedAsset) -> FormatResult<Schema> {
    Ok(Schema::from_toml(std::str::from_utf8(&asset.asset().bytes)?)?)
}

pub(crate) fn compile_items<T: Serialize>(
    name: &str,
    role: Role,
    schema: &Schema,
    rows: Vec<T>,
) -> FormatResult<ValidatedAsset> {
    let mut builder = TableBuilder::new(schema).with_name(name);
    for (i, fields) in rows.into_iter().enumerate() {
        let mut row = RowInput::new(i);
        for (name, value) in toml::Table::try_from(fields)? {
            row.push(name, raw_table::source_value(value)?, None);
        }
        builder.push_row(row);
    }
    let compiled = builder
        .finish(&NoResolver)
        .map_err(|error| format!("{name}: {error:?}"))?;
    ValidatedAsset::new(Asset {
        id: compiled_table_id(name)?,
        kind: AssetKind::Table,
        role,
        bytes: compiled.into_bytes(),
    })
}

#[derive(Default)]
struct EffectReferences {
    glows: BTreeMap<u32, bool>,
}

impl EffectReferences {
    fn from_package(package: &Package) -> FormatResult<Self> {
        #[derive(Deserialize)]
        struct EffectTable {
            row: Vec<EffectRow>,
        }
        #[derive(Deserialize)]
        struct EffectRow {
            id: u32,
            effect: Option<AssetId>,
        }

        let Some(asset) = package.asset(&"tables/effects.toml".parse()?) else {
            return Ok(Self::default());
        };
        let table: EffectTable = toml::from_slice(&asset.bytes)?;
        Ok(Self {
            glows: table
                .row
                .into_iter()
                .map(|row| {
                    (
                        row.id,
                        row.effect
                            .is_some_and(|asset| asset.as_str().ends_with(".csglow")),
                    )
                })
                .collect(),
        })
    }
}

fn requirements(values: [i16; 5]) -> BTreeMap<&'static str, i16> {
    profile::STAT_COLUMNS.into_iter().zip(values).collect()
}

pub(crate) fn category(row: &ItemBase) -> &'static str {
    if row.item_id / RESOURCE_LIMIT == 9 {
        return "currency";
    }
    match row.item_kind {
        11..=52 | 70 | 71 | 80 | 100 | 110 | 130 => "weapon",
        60 => "shield",
        120 => "ammunition",
        91..=96 => "accessory",
        97 | 98 => "consumable",
        210 | 220 | 230 | 240 => "armour",
        _ => "other",
    }
}

/// MAP-322 (Q-1477): the stock client offers its resurrection window for an item whose skill is in 480000–489999,
/// other than 480004, and targets the player (Skill_Magic_Main column 15 = 1; 51j §12.2).
/// MAP-508, MAP-537 (Q-197): the skills whose main column 15 is 240. By default the item that uses one gets
/// `use_consume` 1; `--ko-continuance stock` writes it without (none here).
fn continuance_skills(sources: &Sources, context: &ConversionContext<'_>) -> BTreeSet<u32> {
    if matches!(
        context.options.ko_continuance,
        Some(crate::report::Continuance::Stock)
    ) {
        return BTreeSet::new();
    }
    sources
        .table("skill_magic_main")
        .into_iter()
        .flat_map(|table| &table.rows)
        .filter(|(_, row)| {
            matches!(
                row.get(14),
                Some(Cell::U32(240) | Cell::I32(240) | Cell::I16(240) | Cell::U16(240) | Cell::U8(240))
            )
        })
        .map(|(&id, _)| id)
        .collect()
}

fn stock_resurrection_skill(id: u32, target: Option<&Cell>) -> bool {
    let target = match target {
        Some(Cell::I32(value)) => i64::from(*value),
        Some(Cell::U32(value)) => i64::from(*value),
        Some(Cell::I16(value)) => i64::from(*value),
        Some(Cell::U8(value)) => i64::from(*value),
        _ => return false,
    };
    (480_000..=489_999).contains(&id) && id != 480_004 && target == 1
}

/// MAP-322 `flags` from the base row: column 14 (race) = 20, column 22 (sale kind) = 2, key ÷ 100,000,000 = 9 and
/// column 11 (kind) = 160. The stock server keeps a worn-out sale-kind-2 item, so it gets `no_repair` only (Q-1421);
/// the stock sale check refuses item numbers above 900,000,000 and the stock client refuses kind 160 (Q-1412).
/// MAP-407's destroy refusal adds `no_destroy` to kind 160. Variants carry no flags (MAP-323, Q-1412).
fn base_flags(id: u32, race: u8, sale_kind: i32, kind: u8) -> BTreeSet<&'static str> {
    let mut flags = BTreeSet::new();
    if race == 20 {
        flags.extend(["no_trade", "no_sell"]);
    }
    if sale_kind == 2 {
        flags.insert("no_repair");
    }
    if id / RESOURCE_LIMIT == 9 {
        flags.extend(["no_trade", "no_store", "no_sell"]);
    }
    if kind == 160 {
        flags.extend(["no_mail", "no_sell", "no_destroy"]);
    }
    flags
}

/// MAP-673 (Q-1872): "an item or extension name in a `_us` (or other non-Korean) table whose bytes are cp949
/// double-byte text (the stock US client shows it as Latin-1 garbage, MAP-325) is likewise mapped empty and listed in
/// the report." The name was read as Windows-1252 (MAP-325), which maps each byte to one character, so its own bytes
/// are tested. Names that are valid Latin text are untouched. It holds whatever tail the tables are read with
/// (CONV-060): 51g §1.1 names no tail as Korean, and MAP-325 reads every tail's names as Windows-1252. MAP-325
/// (Q-2285): the name must hold cp949 letters; one whose only double-byte characters are punctuation pairs is
/// translated text, written with its signs.
pub(crate) fn untranslated(name: &str) -> bool {
    ko_formats::text::encode_windows1252(name)
        .is_some_and(|bytes| ko_formats::text::holds_cp949_letters(&bytes))
}

/// MAP-673 (Q-1872): a server `strName` "in plain text": not empty, and text the client's code page holds (Windows-1252,
/// MAP-325) that is not itself cp949 double-byte text.
pub(crate) fn plain_text(name: &str) -> bool {
    !name.is_empty()
        && ko_formats::text::encode_windows1252(name)
            .is_some_and(|bytes| !ko_formats::text::is_cp949_double_byte_text(&bytes))
}

/// An item text as written; MAP-325 (Q-2285): with its cp949 punctuation read as signs, once MAP-673 has seen its bytes.
fn text(value: &str) -> String {
    escape_braces(&rewrite_markup(&ko_formats::text::western_signs(value)))
        .replace("<selfname>", "{selfname}")
}

fn insert_text(entries: &mut BTreeMap<String, String>, id: String, value: String) -> String {
    entries.insert(id.clone(), value);
    id
}

impl Conversion<'_, '_> {
    fn base(
        &mut self,
        row: &ItemBase,
        parts: &BTreeMap<PartModel, u32>,
        copied: &BTreeSet<u8>,
    ) -> FormatResult<Base> {
        let id = row.item_id;
        let mut flags = base_flags(id, row.race, row.sale_kind, row.item_kind);
        // MAP-322 (Q-1527): with the server export, shop group 231 is never bought.
        if self.unsellable_group.contains(&id) {
            flags.insert("no_sell");
            self.counts.unsellable_group_items += 1;
        }
        let use_dead = self.resurrection_skills.contains(&row.use_skill);
        if self
            .stock_resurrection_skills
            .as_ref()
            .is_some_and(|stock| use_dead != stock.contains(&row.use_skill))
        {
            self.warn(
                BASE_FILE,
                format!(
                    "MAP-322 (Q-1477): item {id} use_dead {use_dead} differs from the stock resurrection-window test \
                     (skill {})",
                    row.use_skill
                ),
            );
        }
        let table = base_table(row, &self.shipped);
        let variant_set = table.map(|set| {
            variant_set(id, set)
                + if body_piece(row.wear_position).is_some() && copied.contains(&set) {
                    100
                } else {
                    0
                }
        });
        // 51g §1.5.1 (Q-1867): a client's extension tables are those it ships; a row naming another is reported.
        if table.is_some_and(|set| !self.shipped.contains(&set)) && !self.shipped.is_empty() {
            self.counts.unshipped_extension_tables.insert(id);
            self.warn(
                BASE_FILE,
                format!(
                    "51g §1.5.1: item {id} names extension table {}, which the client does not ship",
                    row.extension_table,
                ),
            );
        }
        if variant_set.is_none() {
            self.counts.invalid_variant_sets += 1;
            self.warn(
                BASE_FILE,
                format!(
                    "MAP-342: item {id} names an invalid extension index {}",
                    row.extension_table,
                ),
            );
        }
        let model = if let Some(&model) = self.skeletal.get(&id) {
            // 51b §5.6: a skeletal plug's file is named by the model's digits, whatever its size.
            self.skeletal_hands.insert(model);
            Some(model)
        } else if row.wear_position <= 4 && clan_model(row.model_resource) {
            self.invalid_model(BASE_FILE, id);
            None
        } else if row.wear_position <= 4 && row.model_resource != 0 {
            self.hands.insert(row.model_resource);
            Some(row.model_resource)
        } else {
            PartModel::of(row).and_then(|model| parts.get(&model).copied())
        };
        for (column, changed) in [
            ("price", row.price < 0),
            ("weight", row.weight < 0),
            ("attack_interval", !(0..=6000).contains(&row.attack_interval)),
            ("reach", !(0..=1000).contains(&row.reach)),
        ] {
            if changed {
                self.warn(
                    BASE_FILE,
                    format!("MAP-322: item {id} {column} clamped to schema range"),
                );
            }
        }

        let (slots, blocks) = profile::wear_slots(row.wear_position);
        let familiar_helper = matches!(row.element_effect, 252 | 253) && matches!(row.item_kind, 171 | 255);
        if id == SUPPLY_ITEM_700016000 {
            // KOP-267: supply item 700016000 has no effect; a row that would give it one is reported.
            let effects: Vec<_> = [
                (row.use_skill != 0, "a use skill"),
                (row.item_kind == 170, "the loot supply kind 170"),
                (matches!(row.item_kind, 150..=153), "a familiar or egg kind"),
                (familiar_helper, "a familiar service helper marker"),
            ]
            .into_iter()
            .filter_map(|(found, effect)| found.then_some(effect))
            .collect();
            if !effects.is_empty() {
                self.warn(
                    BASE_FILE,
                    format!(
                        "KOP-267: supply item {id} should have no effect, but its row has {}",
                        effects.join(", ")
                    ),
                );
            }
        }
        // MAP-673 (Q-1872): an untranslated name is mapped empty; it takes the server source's plain-text `strName`
        // for the item when there is one, else it stays empty. Either way it is reported.
        let name = match self.untranslated.get(&id).cloned() {
            Some(name) => {
                let written = if name.is_empty() {
                    "written empty"
                } else {
                    "written with the server's strName"
                };
                self.warn(
                    BASE_FILE,
                    format!("MAP-673: item {id}: untranslated cp949 name; {written}"),
                );
                name
            }
            None => row.name.clone(),
        };
        let [effect_plug, effect_plug_left] = self.costume_plugs(row)?;
        Ok(Base {
            id,
            name: insert_text(&mut self.text.ko, format!("ko.item.{id}.name"), text(&name)),
            description: (!row.description.is_empty()).then(|| {
                insert_text(
                    &mut self.text.ko,
                    format!("ko.item.{id}.desc"),
                    text(&row.description.replace('|', "\n")),
                )
            }),
            icon: self.icon(BASE_FILE, row.icon_resource)?,
            category: category(row),
            kind: row.item_kind,
            familiar: match row.item_kind {
                150 => "egg",
                151..=153 => "familiar",
                _ => "none",
            },
            familiar_kind: None,
            familiar_food: crate::server::companions::food(row.item_kind, id),
            variant_set,
            model,
            effect_plug_gated: effect_plug.is_some() || effect_plug_left.is_some(),
            effect_plug,
            effect_plug_left,
            slots,
            blocks,
            grade: row.grade,
            stack_max: if row.stacking == 0 { 1 } else { 9999 },
            // KOP-122: select wear events by the stock wear position.
            wear: match row.wear_position {
                0 | 1 | 3 | 4 => "attack",
                2 | 5..=9 => "defence",
                _ => "none",
            },
            capacity: if row.wear_position == 25 { 12 } else { 0 },
            use_dead,
            ko_hotkey_type: self.hotkey_skills.contains(&row.use_skill),
            ko_element_effect: row.element_effect,
            item_fields: BTreeMap::from([
                ("ko_wear", i32::from(row.wear_position % 100)),
                ("ko_wear_raw", i32::from(row.wear_position)),
                ("ko_stack", i32::from(row.stacking)),
                ("ko_sale", row.sale_kind),
                ("ko_race", i32::from(row.race)),
                ("ko_class", i32::from(row.class)),
                ("ko_rank", i32::from(row.rank)),
                ("ko_title", i32::from(row.title)),
                ("ko_base_int", i32::from(row.required_stats[3])),
                ("ko_family", i32::try_from(id / RESOURCE_LIMIT)?),
                ("ko_shop_group", i32::from(row.shop_group)),
                ("ko_marker", i32::try_from(row.element_effect % 1000)?),
                ("ko_shop_slot", i32::from(row.fixed_shop_slot)),
                ("ko_np_price", row.national_point_price),
                ("ko_group", i32::from(row.item_kind / 10)),
                (
                    "ko_familiar_level",
                    if familiar_helper {
                        i32::from(row.level_min.max(0))
                    } else {
                        0
                    },
                ),
            ]),
            weight: row.weight.max(0),
            carry_weight: None,
            price: row.price.max(0),
            durability_max: row.durability.max(0),
            server_durability: None,
            premium_kind: None,
            premium_days: None,
            races: [row.race]
                .into_iter()
                .filter(|race| matches!(race, 1..=4 | 11..=13))
                .collect(),
            classes: profile::class_ids(row.class),
            level_min: if familiar_helper { 0 } else { row.level_min.max(0) },
            level_max: row.level_max.max(0),
            attack: row.damage,
            defence: row.armour_class,
            attack_interval: f64::from(row.attack_interval.clamp(0, 6000)) / 100.0,
            reach: f64::from(row.reach.clamp(0, 1000)) / 10.0,
            swing_sound: self.reference(BASE_FILE, "items.swing_sound", row.attack_sound, self.sounds),
            struck_sound: self.reference(BASE_FILE, "items.struck_sound", row.struck_sound, self.sounds),
            use_skill: (row.use_skill != 0).then_some(row.use_skill),
            use_consume: (row.use_skill != 0 && self.continuance_skills.contains(&row.use_skill))
                .then_some(1),
            flags,
            requirements: requirements(row.required_stats.map(i16::from)),
        })
    }

    /// MAP-322 (Q-2009): item `id`'s `carry_weight` from its server weight; negative → 0, reported, as for `weight`.
    fn carry_weight(&mut self, id: u32, weight: i32) -> u32 {
        if weight < 0 {
            self.warn(
                BASE_FILE,
                format!("MAP-322: item {id} carry_weight clamped to schema range"),
            );
        }
        self.counts.carry_weight_items += 1;
        weight.max(0).unsigned_abs()
    }

    /// MAP-322 (Q-2024): item `id`'s `server_durability` from its server duration; negative → 0, reported.
    fn server_durability(&mut self, id: u32, duration: i32) -> u32 {
        if duration < 0 {
            self.warn(
                BASE_FILE,
                format!("MAP-322: item {id} server_durability clamped to schema range"),
            );
        }
        self.counts.server_durability_items += 1;
        duration.max(0).unsigned_abs()
    }

    fn variant(&mut self, file: &str, set: u8, row: &ItemExtension, hand: bool) -> FormatResult<Variant> {
        let id = variant_id(set, row.extension_id).ok_or("MAP-323: extension key out of range")?;
        // MAP-344 (Q-2609): a costume variant's model is null, so the item has its base's model.
        let model = if row.variant_kind == 8 {
            None
        } else if row.model_resource != 0 && self.skeletal_variants.contains(&row.model_resource) {
            // 51b §5.6 (Q-1873): a variant of a skeletal-plug item that overrides its model stays skeletal, of the
            // `.n3chrplug` that names the overridden model, whatever its size.
            self.skeletal_hands.insert(row.model_resource);
            Some(row.model_resource)
        } else if hand && clan_model(row.model_resource) {
            self.invalid_model(file, id);
            None
        } else if row.model_resource != 0 {
            if hand {
                self.hands.insert(row.model_resource);
            }
            Some(row.model_resource)
        } else {
            None
        };
        // The engine schema uses unsigned durability and levels, and a bounded nonnegative
        // price factor and interval. The raw tables preserve signed stock cells.
        for (column, changed) in [
            ("durability_max", row.durability < 0),
            ("level", row.level < 0),
            ("price_factor", !(0..=1000).contains(&row.price_multiplier)),
            (
                "interval_percent",
                !(0..=10_000).contains(&row.attack_interval_percent),
            ),
        ] {
            if changed {
                self.warn(
                    file,
                    format!("MAP-323: extension {id} {column} clamped to schema range"),
                );
            }
        }
        let modulo = id % 10;
        let min_element = if matches!(row.variant_kind, 4 | 6 | 11 | 12) {
            1
        } else {
            64
        };
        let trail_colour = row
            .elemental_damage
            .into_iter()
            .zip([
                [255, 255, 0, 255],
                [180, 200, 255, 255],
                [30, 150, 240, 255],
                [255, 0, 255, 255],
            ])
            .find_map(|(damage, colour)| (damage >= min_element).then_some(colour));
        // MAP-673 (Q-1872): an untranslated name is mapped empty, so the row has no name, and a replace-mode row shows
        // its base item's name, as an extension without a name does.
        let untranslated = untranslated(&row.name);
        if untranslated {
            self.warn(
                file,
                format!("MAP-673: extension {id}: untranslated cp949 name; written without a name"),
            );
        }
        Ok(Variant {
            id,
            name: (!row.name.is_empty() && !untranslated)
                .then(|| insert_text(&mut self.text.ko, format!("ko.itemext.{id}"), text(&row.name))),
            name_mode: if matches!(row.variant_kind, 3 | 4 | 6 | 12) {
                "replace"
            } else {
                "suffix"
            },
            // MAP-323, MAP-348 and KOP-103 (Q-1549, Q-1581): the stock client adds no `(+n)` suffix for extension
            // attributes 3, 4, 6, 7, 8 and 12, so their `upgrade` is 0; reversed rows (attribute 11) show column 44
            // mod 100, where 0 is no suffix.
            upgrade: if matches!(row.variant_kind, 3 | 4 | 6 | 7 | 8 | 12) {
                0
            } else if row.variant_kind == 11 {
                row.skill_or_grade % 100
            } else if modulo == 0 && row.variant_kind != 0 {
                10
            } else {
                modulo
            },
            rarity: row.variant_kind,
            grade: row.grade_addend,
            model,
            icon: self.icon(file, row.icon_resource)?,
            attack: row.damage,
            defence: row.armour_class,
            durability_max: row.durability.max(0),
            level_min: row.level.max(0),
            level_max: row.level.max(0),
            interval_percent: row.attack_interval_percent.clamp(0, 10_000),
            // KOP-139 item 11 (Q-1109): the extension's own intelligence requirement, A of `int_need`.
            ko_ext_int: row.required_stats[3],
            ko_owner: row.owning_base_item,
            ko_rank: i32::from(row.rank),
            ko_title: i32::from(row.title),
            // MAP-323 (ITM-087, Q-1582): column 44 mod 100 on reversed rows (attribute 11 or 12), else 0.
            ko_glow: if matches!(row.variant_kind, 11 | 12) {
                (row.skill_or_grade % 100) as u8
            } else {
                0
            },
            ko_fire_damage: row.elemental_damage[0],
            ko_ice_damage: row.elemental_damage[1],
            ko_lightning_damage: row.elemental_damage[2],
            ko_poison_damage: row.elemental_damage[3],
            price_factor: f64::from(row.price_multiplier.clamp(0, 1000)),
            glow_effect: self.effect_reference(file, "item_variants.glow_effect", row.weapon_effect, true),
            trail_colour,
            hit_effect: match row.weapon_effect {
                0 => None,
                effect => match effect.checked_add(2) {
                    Some(hit) => self.effect_reference(file, "item_variants.hit_effect", hit, false),
                    None => {
                        self.warn(file, format!("MAP-324: extension {id} hit effect overflows u32"));
                        None
                    }
                },
            },
            requirements: requirements(row.required_stats),
        })
    }

    fn icon(&mut self, file: &str, resource: u32) -> FormatResult<Option<AssetId>> {
        if resource == 0 {
            return Ok(None);
        }
        let later = self
            .report
            .versions
            .as_ref()
            .is_some_and(crate::version::VersionReport::later_without_rules);
        let Some(digits) = icon_digits(resource, later) else {
            self.warn(
                file,
                format!("MAP-322: icon resource {resource} has too many digits"),
            );
            return Ok(None);
        };
        let path = format!("ui/itemicon_{digits}.dxt");
        if let Some(id) = referenced_asset_id(self.context, &path, None)?
            && self.package.asset(&id).is_some()
        {
            return Ok(Some(id));
        }
        self.unavailable(file, &path);
        Ok(None)
    }

    /// MAP-344 (Q-1878, Q-1882): a costume base's (wear position 100 and above) effect plugs, `_1` (the costume panel's
    /// right hand) and `_2` (its left), the `Chr\A_BBBB_CC_D_<1|2>.n3fxplug` of its column 7 (51g §2.6) converted by
    /// MAP-160. A file that does not exist leaves its column null and is counted, not warned.
    fn costume_plugs(&mut self, row: &ItemBase) -> FormatResult<[Option<AssetId>; 2]> {
        let mut plugs = [None, None];
        if row.wear_position < 100 || row.model_resource == 0 {
            return Ok(plugs);
        }
        let digits = model_digits(row.model_resource);
        for (plug, hand) in plugs.iter_mut().zip([1, 2]) {
            let path = costume_plug_file(&digits, hand);
            let id = Target::EffectPlug.asset_id(&path)?;
            if self.holds(&id, &path) {
                *plug = Some(id);
                self.counts.costume_effect_plugs += 1;
            } else {
                self.counts.costume_effect_plugs_missing += 1;
            }
        }
        Ok(plugs)
    }

    /// Whether an item looks row names `asset`, converted from the client file `path`: when the asset converted, or, in
    /// the character tab's run (CONV-066), when the client holds the file.
    fn holds(&self, asset: &AssetId, path: &str) -> bool {
        self.package.asset(asset).is_some()
            || crate::pipeline::looks_on_demand(self.context.options)
                && self.context.index.lookup(path).is_some()
    }

    fn looks(
        &mut self,
        parts: &BTreeMap<PartModel, u32>,
        robe_kinds: &RobeKinds,
        bodies: &BTreeSet<u32>,
    ) -> FormatResult<Vec<Look>> {
        let mut rows = Vec::new();
        // CONV-070 (51b §5.6): a skeletal-plug item's model names its `.n3chrplug`; one the client lacks is listed
        // with the missing plugs, and its hand draws nothing, as in the stock client.
        for &model in &self.skeletal_hands {
            let path = crate::raw_table::skeletal_plug_file(model);
            let plug = Target::SkeletalPlug.asset_id(&path)?;
            if self.holds(&plug, &path) {
                rows.push(Look {
                    id: 0,
                    model,
                    body: 0,
                    part: None,
                    plug: Some(plug),
                    hides: &[],
                });
            } else {
                self.counts.missing_plugs.insert(path);
            }
        }
        for &model in self.hands.difference(&self.skeletal_hands) {
            let path = format!("item/{}.n3cplug", model_digits(model));
            let plug = Target::Plug.asset_id(&path)?;
            if self.holds(&plug, &path) {
                rows.push(Look {
                    id: 0,
                    model,
                    body: 0,
                    part: None,
                    plug: Some(plug),
                    hides: &[],
                });
            } else {
                self.counts.missing_plugs.insert(path);
            }
        }
        for (&part_model, &model) in parts {
            for &body in bodies {
                let Some(path) = part_model.path(body) else {
                    self.invalid_model(BASE_FILE, model);
                    continue;
                };
                let part = Target::Part.asset_id(&path)?;
                if self.holds(&part, &path) {
                    // MAP-341 (Q-1572): robes hide the lower body except the stock exceptions.
                    let robe = RobeLook::of(part_model, body, robe_kinds);
                    robe.record(&mut self.counts, model, body, robe_kinds.get(&part_model));
                    rows.push(Look {
                        id: 0,
                        model,
                        body,
                        part: Some(part),
                        plug: None,
                        hides: robe.hides(),
                    });
                } else {
                    self.counts.missing_parts.insert(path);
                }
            }
        }
        for (model, body, path) in crate::server::clans::clan_plugs() {
            let plug = Target::Plug.asset_id(&path)?;
            if self.holds(&plug, &path) {
                rows.push(Look {
                    id: 0,
                    model,
                    body,
                    part: None,
                    plug: Some(plug),
                    hides: &[],
                });
            } else if self.report.full_client {
                self.counts.missing_plugs.insert(path);
            }
        }
        rows.sort_unstable_by_key(|row| (row.model, row.body));
        for (id, row) in (1..).zip(&mut rows) {
            row.id = id;
        }
        Ok(rows)
    }

    fn effect_reference(&mut self, file: &str, field: &'static str, id: u32, glow: bool) -> Option<u32> {
        let resolved = id != 0 && self.effects.glows.get(&id) == Some(&glow);
        self.report
            .count_references(field, usize::from(resolved), usize::from(!resolved));
        if id != 0 && !resolved {
            self.warn(
                file,
                format!("MAP-324: {field} has no compatible effect row for {id}"),
            );
        }
        resolved.then_some(id)
    }

    fn reference(
        &mut self,
        file: &str,
        field: &'static str,
        id: u32,
        keys: Option<&BTreeSet<u32>>,
    ) -> Option<u32> {
        let resolved = id != 0 && keys.is_some_and(|keys| keys.contains(&id));
        self.report
            .count_references(field, usize::from(resolved), usize::from(!resolved));
        if id != 0 && !resolved {
            self.warn(file, format!("{field}: missing table reference {id}"));
        }
        resolved.then_some(id)
    }

    fn unavailable(&mut self, file: &str, path: &str) {
        let reason = if self.context.index.lookup(path).is_some() {
            MissingReason::FailedToConvert
        } else {
            MissingReason::NotIndexed
        };
        self.report.missing_references.insert(MissingReference {
            file: Some(file.into()),
            reference: path.into(),
            reason,
        });
    }

    fn invalid_model(&mut self, file: &str, row: u32) {
        self.counts.invalid_model_resources += 1;
        self.warn(
            file,
            format!("MAP-326 (Q-2634): row {row} model number is one of the fixed cloak models; model null"),
        );
    }

    fn warn(&mut self, file: &str, reason: String) {
        self.report.warnings.insert(Warning {
            file: file.into(),
            class: WarningClass::KnownDefect,
            reason,
        });
    }

    fn record_deviations(&mut self) {
        let counts = &self.counts;
        let missing = counts
            .missing_parts
            .iter()
            .chain(&counts.missing_plugs)
            .cloned()
            .collect::<BTreeSet<_>>();
        let overlays = profile::wear_overlays(self.package).len();
        for (number, reason, files) in [
            (340, format!("Omitted {} unreachable engine base keys; retained in ko/item_org", counts.unreachable_base_rows), BTreeSet::new()),
            (341, format!("Robes hide the lower part except the stock exceptions (Q-1572): {} robe rows on body 4 and {} of exempt item kinds on bodies 12 and 13 have no hides; {} rows on bodies 12 and 13 whose model serves exempt and non-exempt item kinds keep hides and are listed", counts.robe_rows_exempt_body_4, counts.robe_rows_exempt_bodies_12_13, counts.robe_rows_mixed.len()), counts.robe_rows_mixed.iter().cloned().collect()),
            (324, format!("Null glow_effect and trail_colour on {} variant rows no weapon or shield references (Q-968)", counts.unweaponed_visual_rows), BTreeSet::new()),
            (342, format!("Null variant sets for {} invalid extension indices", counts.invalid_variant_sets), BTreeSet::new()),
            (343, format!("Copied {} variant sets with a non-zero column 6 to preserve body models; costume rows cause no copy (Q-2610); each copy is listed", counts.copied_variant_sets), counts.copied_set_causes.iter().cloned().collect()),
            (344, "Costume slots 15–18 and costume variant model null; effect-plug assets are converted separately".into(), BTreeSet::new()),
            (345, "Stackable items cap at 9999".into(), BTreeSet::new()),
            (346, format!("Omitted unresolved item looks for {} part paths and {} plug paths", counts.missing_parts.len(), counts.missing_plugs.len()), missing),
            (347, format!("{overlays} durability overlay textures and thresholds in profile/looks.toml"), BTreeSet::new()),
            (348, "Plain variants ending in 0 have no upgrade suffix; other variants ending in 0 have upgrade 10".into(), BTreeSet::new()),
            (349, format!("{} fixed default clothing items resolve with their variant; empty slots use looks defaults", counts.default_clothing_known), BTreeSet::new()),
        ] {
            self.report.deviations.push(Deviation { requirement: format!("MAP-{number}"), reason, files });
        }
    }
}

/// KOP-267: supply item 700016000, which has no effect.
const SUPPLY_ITEM_700016000: u32 = 700_016_000;

/// MAP-324 (Q-968): clears the weapon visuals of variant rows outside `weapon_sets`; returns how many rows had any.
fn strip_unweaponed_visuals(variants: &mut [Variant], weapon_sets: &BTreeSet<u32>) -> usize {
    let mut stripped = 0;
    for row in variants {
        if weapon_sets.contains(&(row.id / VARIANT_DIVISOR)) {
            continue;
        }
        if row.glow_effect.is_some() || row.trail_colour.is_some() {
            row.glow_effect = None;
            row.trail_colour = None;
            stripped += 1;
        }
    }
    stripped
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MAP-322 (Q-2350): an icon number of a later client may have nine digits, the first group two of them; any
    /// other client's stays at eight, and a tenth digit is too many for either.
    #[test]
    fn map_322_a_later_clients_nine_digit_icon_number() {
        assert_eq!(icon_digits(211_335_200, true).as_deref(), Some("21_1335_20_0"));
        assert_eq!(icon_digits(211_335_200, false), None);
        assert_eq!(icon_digits(20_100_100, true).as_deref(), Some("2_0100_10_0"));
        assert_eq!(icon_digits(1_000_000_000, true), None);
    }

    /// MAP-332: the model files the dressed assets come from are those 51g §2.6 names: resource R as
    /// `A_BBBB_CC_D`, `Item\A_BBBB_CC_D.n3cplug` for hand items, and for body parts R plus the race offset, with
    /// the `PP_` prefix only when P is not 0 (51g §2.6's example: 20100100 on a nation-2 man, +12000).
    #[test]
    fn map_332_model_file_names() {
        assert_eq!(model_digits(20_100_100), "2_0100_10_0");
        assert_eq!(model_digits(1_234_567), "0_1234_56_7");
        let model = |prefix| PartModel {
            prefix,
            resource: 20_100_100,
            robe: false,
        };
        assert_eq!(model(0).path(12).as_deref(), Some("item/2_0112_10_0.n3cpart"));
        assert_eq!(model(3).path(12).as_deref(), Some("item/03_2_0112_10_0.n3cpart"));
        assert_eq!(model(0).path(1).as_deref(), Some("item/2_0101_10_0.n3cpart"));
    }

    #[test]
    fn map_324_q_968_visuals_only_on_weapon_sets() {
        let row = |id: u32| Variant {
            id,
            glow_effect: Some(7),
            trail_colour: Some([255, 255, 0, 255]),
            hit_effect: Some(9),
            ..Variant::default()
        };
        let mut variants = vec![
            row(3 * VARIANT_DIVISOR + 1),
            row(4 * VARIANT_DIVISOR + 1),
            Variant::default(),
        ];
        assert_eq!(strip_unweaponed_visuals(&mut variants, &BTreeSet::from([3])), 1);
        assert_eq!(variants[0].glow_effect, Some(7));
        assert_eq!(variants[0].trail_colour, Some([255, 255, 0, 255]));
        assert_eq!(variants[1].glow_effect, None);
        assert_eq!(variants[1].trail_colour, None);
        // MAP-324 leaves `hit_effect` alone.
        assert_eq!(variants[1].hit_effect, Some(9));
    }

    // TST-044 (Q-1477): the stock resurrection-window test MAP-322's `use_dead` report compares with.
    #[test]
    fn map_322_stock_resurrection_window_test_q_1477() {
        assert!(stock_resurrection_skill(480_001, Some(&Cell::I32(1))));
        assert!(!stock_resurrection_skill(480_004, Some(&Cell::I32(1))));
        assert!(!stock_resurrection_skill(480_001, Some(&Cell::I32(2))));
        assert!(!stock_resurrection_skill(490_001, Some(&Cell::I32(1))));
        assert!(!stock_resurrection_skill(480_001, None));
    }

    // TST-044 (Q-1412, Q-1421): MAP-322's flags sell nothing above 900,000,000 nor of kind 160, and sale kind 2
    // keeps a worn-out item (no `break_at_zero`).
    #[test]
    fn map_322_sale_flags_q_1412_q_1421() {
        let flags = |id, race, sale_kind, kind| {
            base_flags(id, race, sale_kind, kind)
                .into_iter()
                .collect::<Vec<_>>()
        };
        assert_eq!(flags(110_110_001, 0, 2, 11), ["no_repair"]);
        assert_eq!(flags(910_001_000, 0, 0, 0), ["no_sell", "no_store", "no_trade"]);
        assert_eq!(
            flags(810_000_000, 0, 0, 160),
            ["no_destroy", "no_mail", "no_sell"]
        );
        assert_eq!(flags(110_110_001, 20, 0, 11), ["no_sell", "no_trade"]);
        assert!(flags(110_110_001, 0, 0, 11).is_empty());
    }

    /// CONV-012 (Q-1567), MAP-344 (Q-1882): a costume base (wear position 100 and above) names the effect plugs
    /// `Chr\A_BBBB_CC_D_<1|2>.n3fxplug` of its column 7 (51g §2.6), whatever its set's rows hold; a body base on the
    /// same set and a costume extension's column 6 name none. Synthetic `item_org` and `item_ext` tables (51g §1,
    /// §2.6, §2.7) go through the stock readers.
    #[test]
    fn conv_012_map_344_costume_bases_name_their_effect_plugs() {
        use crate::test_support::{ITEM_BASE, ITEM_EXTENSION, sparse_tbl};

        let client = crate::test_support::Client::new();
        // Bases (column 1) of sets 4 and 5 (column 2) with resource numbers (column 7) and wear positions (column 13).
        client
            .file(
                BASE_FILE,
                sparse_tbl(
                    &ITEM_BASE,
                    &[
                        &[(1, 1_000), (2, 4), (7, 50_860_000), (13, 100)],
                        &[(1, 2_000), (2, 4), (7, 50_860_001), (13, 5)],
                        &[(1, 3_000), (2, 5), (7, 50_860_003), (13, 105)],
                    ],
                ),
            )
            // Set 4: a costume row with a model number of its own (column 6), which names no plug.
            .file(
                "data/item_ext_4_us.tbl",
                sparse_tbl(&ITEM_EXTENSION, &[&[(1, 1), (6, 50_860_009), (8, 8)]]),
            )
            .file(
                "data/item_ext_5_us.tbl",
                sparse_tbl(&ITEM_EXTENSION, &[&[(1, 1)]]),
            );
        let index = client.index();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let sources = Sources::load(&index, &mut report);
        let plugs: Vec<_> = references(&sources, None)
            .unwrap()
            .into_iter()
            .filter(|path| path.ends_with(".n3fxplug"))
            .collect();
        assert_eq!(
            plugs,
            [
                "chr/5_0860_00_0_1.n3fxplug",
                "chr/5_0860_00_0_2.n3fxplug",
                "chr/5_0860_00_3_1.n3fxplug",
                "chr/5_0860_00_3_2.n3fxplug",
            ]
        );
    }

    /// MAP-344 (Q-1878, Q-1882): a costume base's `items` row names its converted `_1` plug as `effect_plug` and its
    /// `_2` plug as `effect_plug_left`, gated; a plug file the client lacks leaves its column null and is counted, not
    /// warned; a costume base without either file is not gated; a body base on the same set and every variant row
    /// name none. A default run over synthetic stock tables and effect plugs (51e §3.2), through the compiled tables.
    #[test]
    fn map_344_costume_bases_name_their_effect_plugs_q_1882() {
        use crate::test_support::{ITEM_BASE, ITEM_EXTENSION, convert, fx_bundle, sparse_tbl};

        let sized = |text: &str| {
            let mut bytes = (text.len() as i32).to_le_bytes().to_vec();
            bytes.extend(text.as_bytes());
            bytes
        };
        // An effect plug (51e §3.2) of one entry hanging `Fx\Board.fxb` on joint 9.
        let mut plug = sized("plug name");
        plug.extend(1_i32.to_le_bytes());
        plug.extend(sized("entry name"));
        plug.extend(sized("Fx\\Board.fxb"));
        plug.extend(9_i32.to_le_bytes());
        plug.extend(
            [1.0_f32, 2.0, 3.0, 3.0, 2.0, 1.0, 0.5]
                .iter()
                .flat_map(|v| v.to_le_bytes()),
        );
        plug.extend((-1_i32).to_le_bytes());
        let client = crate::test_support::Client::new();
        client
            .file(
                BASE_FILE,
                sparse_tbl(
                    &ITEM_BASE,
                    &[
                        &[(1, 1_000), (2, 4), (7, 50_860_000), (13, 100)],
                        &[(1, 2_000), (2, 4), (7, 50_860_000), (13, 5)],
                        &[(1, 3_000), (2, 4), (7, 50_860_003), (13, 100)],
                        &[(1, 4_000), (2, 4), (7, 50_860_004), (13, 108)],
                    ],
                ),
            )
            .file(
                "data/item_ext_4_us.tbl",
                sparse_tbl(&ITEM_EXTENSION, &[&[(1, 1), (8, 8)]]),
            )
            .file("chr/5_0860_00_0_1.n3fxplug", &plug)
            .file("chr/5_0860_00_0_2.n3fxplug", &plug)
            .file("chr/5_0860_00_3_1.n3fxplug", &plug)
            .file("fx/board.fxb", fx_bundle(2, 0, 5));
        let (package, report) = convert(&client);
        let plugs = |name: &str| -> BTreeMap<u32, (Option<String>, Option<String>, bool)> {
            let asset = package.asset(&compiled_table_id(name).unwrap()).unwrap();
            let table = cs_formats::table::Table::from_bytes(&asset.bytes).unwrap();
            let asset = |value: Option<cs_formats::table::Value<'_>>| match value {
                Some(cs_formats::table::Value::Asset(id)) => Some(id.to_owned()),
                Some(cs_formats::table::Value::Null) | None => None,
                Some(other) => panic!("{other:?}"),
            };
            table
                .rows()
                .map(|row| {
                    let cs_formats::table::KeyRef::U32(id) = row.key() else {
                        panic!("key type")
                    };
                    let gated = match row.get("effect_plug_gated") {
                        Some(cs_formats::table::Value::Bool(gated)) => gated,
                        other => panic!("{other:?}"),
                    };
                    (
                        id,
                        (
                            asset(row.get("effect_plug")),
                            asset(row.get("effect_plug_left")),
                            gated,
                        ),
                    )
                })
                .collect()
        };
        let id = |hand: &str| Some(format!("chr/5_0860_00_{hand}.csfxplug"));
        assert_eq!(
            plugs(ITEMS),
            BTreeMap::from([
                (1_000, (id("0_1"), id("0_2"), true)),
                (2_000, (None, None, false)),
                (3_000, (id("3_1"), None, true)),
                (4_000, (None, None, false)),
            ])
        );
        // Set 4 alone: its costume row causes no copy for the body base (MAP-343, Q-2610).
        assert_eq!(
            plugs(ITEM_VARIANTS),
            BTreeMap::from([(4_001, (None, None, false))])
        );
        let sets = package.asset(&compiled_table_id(ITEMS).unwrap()).unwrap();
        let sets = cs_formats::table::Table::from_bytes(&sets.bytes).unwrap();
        let body = sets
            .rows()
            .find(|row| row.key() == cs_formats::table::KeyRef::U32(2_000))
            .unwrap();
        assert_eq!(
            format!("{:?}", body.get("variant_set")),
            format!("{:?}", Some(cs_formats::table::Value::UInt(4)))
        );
        // Q-2609: the costume row has no model of its own.
        let asset = package.asset(&compiled_table_id(ITEM_VARIANTS).unwrap()).unwrap();
        let variants = cs_formats::table::Table::from_bytes(&asset.bytes).unwrap();
        for row in variants.rows() {
            assert!(
                matches!(row.get("model"), Some(cs_formats::table::Value::Null) | None),
                "{:?}: {:?}",
                row.key(),
                row.get("model")
            );
        }
        let counts = report.items.as_ref().unwrap();
        assert_eq!(
            (counts.costume_effect_plugs, counts.costume_effect_plugs_missing),
            (3, 3)
        );
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.file.contains("n3fxplug") && !warning.reason.contains("MAP-344")),
            "{:#?}",
            report.warnings
        );
    }

    /// MAP-323, MAP-348 and KOP-103 (Q-1549, Q-1581): `upgrade` is 0 for extension attributes 3, 4, 6, 7, 8 and
    /// 12, whatever the key; reversed rows (attribute 11) take column 44 mod 100 (0 = no suffix); the other rows keep
    /// k mod 10 with 0 read as 10 except on plain rows, whatever column 44 holds. Synthetic `item_org` and
    /// `item_ext` tables (51g §1, §2.6, §2.7) go through the stock readers and the compiled table writer.
    #[test]
    fn map_323_348_kop_103_upgrade_suffix_by_attribute_q_1549_q_1581() {
        use ko_formats::tbl::Column::{self, I8, I16, I32, String, U8, U32};

        const BASE: [Column; 39] = [
            U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16,
            I16, I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
        ];
        const EXTENSION: [Column; 53] = [
            U32, String, U32, String, U32, U32, U32, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16,
            I16, I16, I16, U8, U8, U8, U8, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16,
            I16, I16, I16, I16, U32, U32, I16, I16, I16, I16, I16, I16, I16, I16,
        ];
        // (extension key, column 8, column 44, expected `upgrade`).
        let rows = [
            (1_u32, 0_u8, 0_u32, 1_u32),
            (10, 0, 0, 0),
            (3, 1, 0, 3),
            (20, 1, 0, 10),
            (5, 1, 77, 5),
            (33, 3, 0, 0),
            (261, 3, 0, 0),
            (14, 4, 0, 0),
            (40, 4, 0, 0),
            (25, 5, 0, 5),
            (16, 6, 0, 0),
            (17, 7, 0, 0),
            (18, 8, 0, 0),
            (11, 11, 111, 11),
            (45, 11, 25, 25),
            (31, 11, 0, 0),
            (60, 11, 1300, 0),
            (22, 12, 0, 0),
            (50, 12, 0, 0),
        ];
        let table = |columns: &[Column], rows: &[(u32, u8, u32)]| {
            let mut bytes: Vec<u8> = (columns.len() as u32).to_le_bytes().into();
            for column in columns {
                bytes.extend((*column as u32).to_le_bytes());
            }
            bytes.extend((rows.len() as u32).to_le_bytes());
            for &(id, kind, grade) in rows {
                bytes.extend(id.to_le_bytes());
                for (index, column) in columns.iter().enumerate().skip(1) {
                    match column {
                        // Column 8 (index 7) is the extension attribute and column 44 (index 43) its grade.
                        U8 if index == 7 => bytes.push(kind),
                        U32 if index == 43 => bytes.extend(grade.to_le_bytes()),
                        I8 | U8 => bytes.push(0),
                        I16 => bytes.extend([0; 2]),
                        _ => bytes.extend([0; 4]),
                    }
                }
            }
            let mut key = 0x0816_u16;
            for byte in &mut bytes {
                *byte ^= (key >> 8) as u8;
                key = key
                    .wrapping_add(u16::from(*byte))
                    .wrapping_mul(0x6081)
                    .wrapping_add(0x1608);
            }
            bytes
        };
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        std::fs::write(directory.path().join(BASE_FILE), table(&BASE, &[])).unwrap();
        std::fs::write(
            directory.path().join("data/item_ext_0_us.tbl"),
            table(&EXTENSION, &rows.map(|(id, kind, grade, _)| (id, kind, grade))),
        )
        .unwrap();
        let index = crate::index::ClientIndex::build(directory.path()).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let sources = Sources::load(&index, &mut report);
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut package = Package::default();
        write(&sources, &context, None, None, &mut report, &mut package).unwrap();
        let asset = package.asset(&compiled_table_id(ITEM_VARIANTS).unwrap()).unwrap();
        let compiled = cs_formats::table::Table::from_bytes(&asset.bytes).unwrap();
        let mut upgrades = BTreeMap::new();
        for row in compiled.rows() {
            let cs_formats::table::KeyRef::U32(id) = row.key() else {
                panic!("variant key type")
            };
            let Some(cs_formats::table::Value::UInt(upgrade)) = row.get("upgrade") else {
                panic!("variant {id} upgrade type")
            };
            upgrades.insert(id, upgrade);
        }
        assert_eq!(upgrades.len(), rows.len());
        for (id, kind, grade, upgrade) in rows {
            assert_eq!(
                upgrades[&id],
                u64::from(upgrade),
                "key {id} attribute {kind} column 44 {grade}"
            );
        }
    }

    /// A conversion's item texts, variant names by key and MAP-673 report reasons.
    type Map673Names = (
        BTreeMap<String, String>,
        BTreeMap<u32, Option<String>>,
        Vec<String>,
    );

    /// Two cp949 Hangul syllables, and a Latin name that is not cp949 ("Caf", byte e9, " blade").
    const KOREAN: &[u8] = &[0xb0, 0xa1, 0xb3, 0xaa];
    const LATIN: &[u8] = &[0x43, 0x61, 0x66, 0xe9, 0x20, 0x62, 0x6c, 0x61, 0x64, 0x65];
    /// MAP-325 (Q-2285): a Western name whose only double-byte characters are a cp949 punctuation pair.
    const SIGNED: &[u8] = b"Synthetic\xa1\xafs blade";

    /// MAP-673 (Q-1872) fixture: synthetic stock tables (51g §2.6, §2.7) and, `with_server`, a synthetic server export
    /// (SVD-100), through the stock readers and `write`. Bases 1000, 2000 and 3000 of set 4 have untranslated names,
    /// 4000 a Latin one; extensions 260 (untranslated) and 261 (Latin) are replace-mode (attribute 4). The export
    /// names item 1000 in plain text and 3000 in Korean, and has no row 2000.
    /// A stock row of `columns`: the given 1-based cells, the others 0 or empty.
    fn stock_row(
        columns: &[ko_formats::tbl::Column],
        cells: Vec<(usize, ko_formats::tbl::Cell)>,
    ) -> Vec<ko_formats::tbl::Cell> {
        use ko_formats::tbl::{Cell, Column};

        let mut cells: BTreeMap<usize, Cell> = cells.into_iter().collect();
        columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                cells.remove(&(index + 1)).unwrap_or(match column {
                    Column::I8 => Cell::I8(0),
                    Column::U8 => Cell::U8(0),
                    Column::I16 => Cell::I16(0),
                    Column::U16 => Cell::U16(0),
                    Column::I32 => Cell::I32(0),
                    Column::U32 => Cell::U32(0),
                    Column::String => Cell::String(Vec::new()),
                    Column::F32 => Cell::F32(0.0),
                    Column::F64 => Cell::F64(0.0),
                    Column::I64 => Cell::I64(0),
                })
            })
            .collect()
    }

    /// A synthetic server export (SVD-100) in cp949 with the required tables of the server tests' export and `ITEM`
    /// rows of `Num`, `strName` and `Weight`, the other `ITEM` columns 0. The folder lives as long as the data.
    fn synthetic_server(items: &[(u32, &[u8], i16)]) -> (tempfile::TempDir, crate::server::ServerData) {
        synthetic_server_with(items, &BTreeMap::new())
    }

    /// `synthetic_server`, with `ITEM.Duration` from `durations` (0 for the others).
    fn synthetic_server_with(
        items: &[(u32, &[u8], i16)],
        durations: &BTreeMap<u32, i32>,
    ) -> (tempfile::TempDir, crate::server::ServerData) {
        use crate::server::{NpcHostility, ServerData};
        use ko_formats::server_export::ServerExport;

        let server = tempfile::tempdir().unwrap();
        crate::server::test_export(server.path(), &[], &[]);
        std::fs::write(
            server.path().join("export.toml"),
            "format = 1\nencoding = \"cp949\"\n",
        )
        .unwrap();
        let mut csv = b"Num,strName,Kind,Slot,Damage,Delay,Range,Duration,Ac,Hitrate,Evasionrate,FireDamage,\
            IceDamage,LightningDamage,PoisonDamage,HPDrain,MPDamage,MPDrain,MirrorDamage,StrB,StaB,DexB,IntelB,MaxHpB,\
            MaxMpB,Weight\n"
            .to_vec();
        for &(id, name, weight) in items {
            csv.extend(format!("{id},").as_bytes());
            csv.extend(name);
            // Kind, Slot, Damage, Delay and Range, then Duration, then the 17 columns before Weight.
            let duration = durations.get(&id).copied().unwrap_or(0);
            csv.extend(format!(",0,0,0,0,0,{duration},0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,").as_bytes());
            csv.extend(format!("{weight}\n").as_bytes());
        }
        std::fs::write(server.path().join("ITEM.csv"), csv).unwrap();
        let data = ServerData::new(
            server.path().to_owned(),
            ServerExport::open(server.path(), None).unwrap(),
            NpcHostility::Literal,
        );
        (server, data)
    }

    /// `write_for` over the client folder `client` against `engine`, with `server`: the report, package and texts.
    fn write_client(
        engine: &cs_profile::EngineTables,
        client: &std::path::Path,
        server: Option<&crate::server::ServerData>,
    ) -> (Report, Package, Text) {
        let index = crate::index::ClientIndex::build(client).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let sources = Sources::load(&index, &mut report);
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut package = Package::default();
        let text = write_for(
            engine,
            &sources,
            &context,
            None,
            server,
            &mut report,
            &mut package,
        )
        .unwrap();
        (report, package, text)
    }

    fn map_673_names(with_server: bool) -> Map673Names {
        use ko_formats::tbl::Cell;

        use crate::{
            server::ServerData,
            test_support::{ITEM_BASE, ITEM_EXTENSION, tbl},
        };

        let row = stock_row;
        // Bases (column 1 key, 2 extension table, 3 name) of set 4: 1000, 2000 and 3000 untranslated, 4000 Latin.
        let base = |id: u32, name: &[u8]| {
            row(
                &ITEM_BASE,
                vec![
                    (1, Cell::U32(id)),
                    (2, Cell::U8(4)),
                    (3, Cell::String(name.to_vec())),
                ],
            )
        };
        // Extensions (column 1 key, 2 name, 8 attribute): 260 untranslated and 261 Latin, both replace-mode (4).
        let extension = |id: u32, name: &[u8]| {
            row(
                &ITEM_EXTENSION,
                vec![
                    (1, Cell::U32(id)),
                    (2, Cell::String(name.to_vec())),
                    (8, Cell::U8(4)),
                ],
            )
        };
        let client = tempfile::tempdir().unwrap();
        std::fs::create_dir(client.path().join("data")).unwrap();
        std::fs::write(
            client.path().join(BASE_FILE),
            tbl(
                &ITEM_BASE,
                &[
                    base(1_000, KOREAN),
                    base(2_000, KOREAN),
                    base(3_000, KOREAN),
                    base(4_000, LATIN),
                    base(5_000, SIGNED),
                ],
            ),
        )
        .unwrap();
        std::fs::write(
            client.path().join("data/item_ext_4_us.tbl"),
            tbl(&ITEM_EXTENSION, &[extension(260, KOREAN), extension(261, LATIN)]),
        )
        .unwrap();
        // The server export (cp949): item 1000 named in plain text, 3000 in Korean, 2000 absent.
        let (_folder, server) = synthetic_server(&[(1_000, b"Server name", 0), (3_000, KOREAN, 0)]);

        let engine = engine::engine_tables().unwrap();
        let run = |server: Option<&ServerData>| -> Map673Names {
            let (report, package, text) = write_client(&engine, client.path(), server);
            let asset = package.asset(&compiled_table_id(ITEM_VARIANTS).unwrap()).unwrap();
            let variants = cs_formats::table::Table::from_bytes(&asset.bytes).unwrap();
            let names: BTreeMap<u32, Option<String>> = variants
                .rows()
                .map(|row| {
                    let cs_formats::table::KeyRef::U32(id) = row.key() else {
                        panic!("variant key type")
                    };
                    let name = match row.get("name") {
                        Some(cs_formats::table::Value::Text(name) | cs_formats::table::Value::Str(name)) => {
                            Some(name.to_owned())
                        }
                        _ => None,
                    };
                    (id, name)
                })
                .collect();
            let reasons: Vec<String> = report
                .warnings
                .iter()
                .map(|warning| warning.reason.clone())
                .filter(|reason| reason.starts_with("MAP-673"))
                .collect();
            (text.ko, names, reasons)
        };
        run(with_server.then_some(&server))
    }

    /// MAP-325 (Q-2285): a name whose only cp949 is a punctuation pair is translated text: it is written with its sign
    /// and is not reported as untranslated (MAP-673).
    #[test]
    fn map_325_q_2285_a_name_with_a_punctuation_pair_is_written_with_its_sign() {
        let (text, _, reasons) = map_673_names(false);
        assert!(
            text.values().any(|name| name == "Synthetic\u{2019}s blade"),
            "the signed name is written"
        );
        assert!(
            !reasons.iter().any(|reason| reason.contains("5000")),
            "{reasons:?}"
        );
    }

    fn latin() -> String {
        ko_formats::text::decode_windows1252(LATIN).into_owned()
    }

    /// MAP-673 (Q-1872): an untranslated replace-mode extension name is mapped empty, so the row has no name and shows
    /// its base item's name, as an extension without a name does; the report lists it.
    #[test]
    fn map_673_an_untranslated_extension_has_no_name_q_1872() {
        let (texts, variants, reasons) = map_673_names(false);
        assert_eq!(variants[&4_260], None);
        assert!(!texts.contains_key("ko.itemext.4260"));
        assert!(
            reasons.contains(
                &"MAP-673: extension 4260: untranslated cp949 name; written without a name".to_owned()
            ),
            "{reasons:?}"
        );
    }

    /// MAP-673 (Q-1872): an untranslated base name takes the server source's `strName` for the item when it is plain
    /// text; the report lists it.
    #[test]
    fn map_673_an_untranslated_base_takes_the_server_name_q_1872() {
        let (texts, _, reasons) = map_673_names(true);
        assert_eq!(texts["ko.item.1000.name"], "Server name");
        assert!(
            reasons.contains(
                &"MAP-673: item 1000: untranslated cp949 name; written with the server's strName".to_owned()
            ),
            "{reasons:?}"
        );
    }

    /// MAP-673 (Q-1872): an untranslated base name without a plain-text server name stays empty and is reported:
    /// without a server source, without the item's row in it, or with a Korean `strName`.
    #[test]
    fn map_673_an_untranslated_base_without_a_server_name_is_empty_q_1872() {
        let (texts, _, reasons) = map_673_names(true);
        assert_eq!(texts["ko.item.2000.name"], "");
        assert_eq!(texts["ko.item.3000.name"], "");
        assert_eq!(
            reasons,
            [
                "MAP-673: extension 4260: untranslated cp949 name; written without a name",
                "MAP-673: item 1000: untranslated cp949 name; written with the server's strName",
                "MAP-673: item 2000: untranslated cp949 name; written empty",
                "MAP-673: item 3000: untranslated cp949 name; written empty",
            ]
        );
        let (texts, _, reasons) = map_673_names(false);
        assert_eq!(texts["ko.item.1000.name"], "");
        assert_eq!(reasons.len(), 4, "{reasons:?}");
    }

    /// MAP-673 (Q-1872): names that are valid Latin text are untouched, on the base and the extension.
    #[test]
    fn map_673_latin_names_are_untouched_q_1872() {
        let (texts, variants, reasons) = map_673_names(true);
        assert_eq!(texts["ko.item.4000.name"], latin());
        assert_eq!(variants[&4_261].as_deref(), Some("ko.itemext.4261"));
        assert_eq!(texts["ko.itemext.4261"], latin());
        assert!(
            !reasons
                .iter()
                .any(|reason| reason.contains("4000") || reason.contains("4261")),
            "{reasons:?}"
        );
    }

    /// MAP-322 (Q-2009) fixture: synthetic client bases (51g §2.6, column 19 the weight) 1000 (weight 20), 2000 (30),
    /// 3000 (5) and 4000 (7), and, `with_server`, a synthetic export whose `ITEM.Weight` is 10 for 1000, 30 for 2000
    /// and −3 for 4000, with no row 3000. `declared` converts against the engine tables with `items.carry_weight`
    /// (u32, nullable) added as Q-2009 states it; otherwise against the pinned engine's. Returns each item's
    /// `carry_weight` (`None` for null or no such column), whether the compiled `items` table has the column, the
    /// report and the table's bytes.
    fn map_322_carry_weights(
        with_server: bool,
        declared: bool,
    ) -> (BTreeMap<u32, Option<u64>>, bool, Report, Vec<u8>) {
        use ko_formats::tbl::Cell;

        use crate::test_support::{ITEM_BASE, tbl};

        let base = |id: u32, weight: i16| {
            stock_row(
                &ITEM_BASE,
                vec![
                    (1, Cell::U32(id)),
                    (2, Cell::U8(4)),
                    (3, Cell::String(b"Sample".to_vec())),
                    (19, Cell::I16(weight)),
                ],
            )
        };
        let client = tempfile::tempdir().unwrap();
        std::fs::create_dir(client.path().join("data")).unwrap();
        std::fs::write(
            client.path().join(BASE_FILE),
            tbl(
                &ITEM_BASE,
                &[base(1_000, 20), base(2_000, 30), base(3_000, 5), base(4_000, 7)],
            ),
        )
        .unwrap();
        let (_folder, server) = synthetic_server(&[(1_000, b"", 10), (2_000, b"", 30), (4_000, b"", -3)]);
        let mut engine = engine::engine_tables().unwrap();
        if declared && engine.get(ITEMS).unwrap().column(CARRY_WEIGHT).is_none() {
            let items = engine.get(ITEMS).unwrap();
            let key = items.columns()[items.key_indices()[0]].clone();
            let column = ColumnDef::scalar(CARRY_WEIGHT, ScalarType::int(IntType::U32)).nullable();
            engine
                .declare(ITEMS, Schema::new(vec![key, column]).unwrap())
                .unwrap();
        }
        let (report, package, _) = write_client(&engine, client.path(), with_server.then_some(&server));
        let bytes = package
            .asset(&compiled_table_id(ITEMS).unwrap())
            .unwrap()
            .bytes
            .clone();
        let compiled = cs_formats::table::Table::from_bytes(&bytes).unwrap();
        let has_column = compiled.schema().column(CARRY_WEIGHT).is_some();
        let weights = [1_000, 2_000, 3_000, 4_000]
            .into_iter()
            .map(|id: u32| {
                let row = compiled.get(id).unwrap_or_else(|| panic!("item {id}"));
                let weight = match row.get(CARRY_WEIGHT) {
                    Some(cs_formats::table::Value::UInt(weight)) => Some(weight),
                    None | Some(cs_formats::table::Value::Null) => None,
                    other => panic!("item {id} carry_weight {other:?}"),
                };
                (id, weight)
            })
            .collect();
        (weights, has_column, report, bytes)
    }

    fn carry_weight_reasons(report: &Report) -> Vec<String> {
        report
            .warnings
            .iter()
            .map(|warning| warning.reason.clone())
            .filter(|reason| reason.contains("carry_weight"))
            .collect()
    }

    /// MAP-322 (Q-2009): with server data and an engine whose `items` declare `carry_weight`, an item whose server
    /// `ITEM.Weight` differs from column 19 gets it as `carry_weight` (a negative one as 0, reported, as for
    /// `weight`); an item whose server weight equals column 19, or that has no server row, gets null. The report
    /// counts the items given one and lists nothing waiting.
    #[test]
    fn map_322_carry_weight_where_the_server_weight_differs_q_2009() {
        let (weights, has_column, report, _) = map_322_carry_weights(true, true);
        assert!(has_column);
        assert_eq!(
            weights,
            BTreeMap::from([(1_000, Some(10)), (2_000, None), (3_000, None), (4_000, Some(0))])
        );
        assert_eq!(report.items.as_ref().unwrap().carry_weight_items, 2);
        assert_eq!(
            carry_weight_reasons(&report),
            ["MAP-322: item 4000 carry_weight clamped to schema range"]
        );
        assert!(!report.tables_waiting.contains_key("items.carry_weight"));
    }

    /// MAP-322 (Q-2009): without server data every `carry_weight` is null, nothing is counted and nothing waits, where
    /// the same client rows with the server data give item 1000 one.
    #[test]
    fn map_322_carry_weight_null_without_server_data_q_2009() {
        assert_eq!(map_322_carry_weights(true, true).0[&1_000], Some(10));
        let (weights, has_column, report, _) = map_322_carry_weights(false, true);
        assert!(has_column);
        assert!(weights.values().all(Option::is_none), "{weights:?}");
        assert_eq!(report.items.as_ref().unwrap().carry_weight_items, 0);
        assert!(carry_weight_reasons(&report).is_empty());
        assert!(report.tables_waiting.is_empty(), "{:?}", report.tables_waiting);
    }

    /// MAP-322 (Q-2009): on an engine whose `items` do not declare `carry_weight` (the pinned engine until it does),
    /// the table is what it is without server data and the report lists `items.carry_weight` as waiting, only when
    /// the server data has an item to give one.
    #[test]
    fn map_322_carry_weight_waits_for_the_engine_column_q_2009() {
        if engine::engine_tables()
            .unwrap()
            .get(ITEMS)
            .unwrap()
            .column(CARRY_WEIGHT)
            .is_some()
        {
            return;
        }
        let (weights, has_column, report, with_server) = map_322_carry_weights(true, false);
        assert!(!has_column);
        assert!(weights.values().all(Option::is_none), "{weights:?}");
        assert_eq!(report.items.as_ref().unwrap().carry_weight_items, 0);
        assert!(carry_weight_reasons(&report).is_empty());
        assert_eq!(
            report.tables_waiting,
            BTreeMap::from([("items.carry_weight", "MAP-322 (Q-2009)")])
        );
        let (_, _, report, without_server) = map_322_carry_weights(false, false);
        assert_eq!(with_server, without_server);
        assert!(report.tables_waiting.is_empty(), "{:?}", report.tables_waiting);
    }

    /// MAP-322 (Q-2024) fixture: synthetic client bases (51g §2.6, column 20 the durability) 1000 (10000), 2000
    /// (5000) and 3000 (800), and a synthetic export whose `ITEM.Duration` is 14000 for 1000, 5000 for 2000 and −1
    /// for 4000, with no row 3000. `declared` converts against the engine tables with `items.server_durability` (u32,
    /// nullable) added as Q-2024 states it; otherwise against the pinned engine's. Returns each item's
    /// `server_durability` (`None` for null or no such column), whether the compiled table has the column, and the
    /// report.
    fn map_322_server_durabilities(declared: bool) -> (BTreeMap<u32, Option<u64>>, bool, Report) {
        use ko_formats::tbl::Cell;

        use crate::test_support::{ITEM_BASE, tbl};

        let base = |id: u32, durability: i16| {
            stock_row(
                &ITEM_BASE,
                vec![
                    (1, Cell::U32(id)),
                    (2, Cell::U8(4)),
                    (3, Cell::String(b"Sample".to_vec())),
                    (20, Cell::I16(durability)),
                ],
            )
        };
        let client = tempfile::tempdir().unwrap();
        std::fs::create_dir(client.path().join("data")).unwrap();
        std::fs::write(
            client.path().join(BASE_FILE),
            tbl(
                &ITEM_BASE,
                &[
                    base(1_000, 10_000),
                    base(2_000, 5_000),
                    base(3_000, 800),
                    base(4_000, 900),
                ],
            ),
        )
        .unwrap();
        let (_folder, server) = synthetic_server_with(
            &[(1_000, b"", 0), (2_000, b"", 0), (4_000, b"", 0)],
            &BTreeMap::from([(1_000, 14_000), (2_000, 5_000), (4_000, -1)]),
        );
        let mut engine = engine::engine_tables().unwrap();
        if declared && engine.get(ITEMS).unwrap().column(SERVER_DURABILITY).is_none() {
            let items = engine.get(ITEMS).unwrap();
            let key = items.columns()[items.key_indices()[0]].clone();
            let column = ColumnDef::scalar(SERVER_DURABILITY, ScalarType::int(IntType::U32)).nullable();
            engine
                .declare(ITEMS, Schema::new(vec![key, column]).unwrap())
                .unwrap();
        }
        let (report, package, _) = write_client(&engine, client.path(), Some(&server));
        let bytes = package
            .asset(&compiled_table_id(ITEMS).unwrap())
            .unwrap()
            .bytes
            .clone();
        let compiled = cs_formats::table::Table::from_bytes(&bytes).unwrap();
        let has_column = compiled.schema().column(SERVER_DURABILITY).is_some();
        let durabilities = [1_000, 2_000, 3_000, 4_000]
            .into_iter()
            .map(|id: u32| {
                let row = compiled.get(id).unwrap_or_else(|| panic!("item {id}"));
                let durability = match row.get(SERVER_DURABILITY) {
                    Some(cs_formats::table::Value::UInt(durability)) => Some(durability),
                    None | Some(cs_formats::table::Value::Null) => None,
                    other => panic!("item {id} server_durability {other:?}"),
                };
                (id, durability)
            })
            .collect();
        (durabilities, has_column, report)
    }

    /// MAP-322 (Q-2024): with an engine whose `items` declare `server_durability`, an item whose server
    /// `ITEM.Duration` differs from column 20 gets it (as 140410000's 14000 against 10000; a negative one as 0,
    /// reported); an item whose durations agree, or with no server row, gets null, and nothing waits. On an engine
    /// without the column, nothing is written and the report lists `items.server_durability` as waiting.
    #[test]
    fn map_322_server_durability_where_the_server_duration_differs_q_2024() {
        let (durabilities, has_column, report) = map_322_server_durabilities(true);
        assert!(has_column);
        assert_eq!(
            durabilities,
            BTreeMap::from([
                (1_000, Some(14_000)),
                (2_000, None),
                (3_000, None),
                (4_000, Some(0))
            ])
        );
        assert_eq!(report.items.as_ref().unwrap().server_durability_items, 2);
        let reasons: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.contains("server_durability"))
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(
            reasons,
            ["MAP-322: item 4000 server_durability clamped to schema range"]
        );
        assert!(!report.tables_waiting.contains_key("items.server_durability"));
        if engine::engine_tables()
            .unwrap()
            .get(ITEMS)
            .unwrap()
            .column(SERVER_DURABILITY)
            .is_none()
        {
            let (durabilities, has_column, report) = map_322_server_durabilities(false);
            assert!(!has_column);
            assert!(durabilities.values().all(Option::is_none), "{durabilities:?}");
            assert_eq!(report.items.as_ref().unwrap().server_durability_items, 0);
            assert_eq!(
                report.tables_waiting.get("items.server_durability"),
                Some(&"MAP-322 (Q-2024)")
            );
        }
    }

    /// A stock base item table (51g §2.6) holding `rows` of (id, kind, wear position, use skill), encrypted as the
    /// client keeps it; every other column is 0 or empty.
    fn item_org(rows: &[(u32, u8, u8, u32)]) -> Vec<u8> {
        use ko_formats::tbl::Column::{self, I8, I16, I32, String, U8, U32};

        const BASE: [Column; 39] = [
            U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16,
            I16, I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
        ];
        let mut bytes: Vec<u8> = (BASE.len() as u32).to_le_bytes().into();
        for column in BASE {
            bytes.extend((column as u32).to_le_bytes());
        }
        bytes.extend((rows.len() as u32).to_le_bytes());
        for &(id, kind, wear, use_skill) in rows {
            bytes.extend(id.to_le_bytes());
            for (index, column) in BASE.iter().enumerate().skip(1) {
                match column {
                    // Column 11 is the item kind, 13 the wear position, 25 the use skill.
                    U8 if index == 10 => bytes.push(kind),
                    U8 if index == 12 => bytes.push(wear),
                    U32 if index == 24 => bytes.extend(use_skill.to_le_bytes()),
                    I8 | U8 => bytes.push(0),
                    I16 => bytes.extend([0; 2]),
                    _ => bytes.extend([0; 4]),
                }
            }
        }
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

    /// MAP-508, MAP-537 (Q-197): an item whose use skill has main column 15 = 240 is written with `use_consume` 1,
    /// through the stock reader and the compiled items table; an item of another skill is not, and
    /// `--ko-continuance stock` writes neither.
    #[test]
    fn map_508_continuance_item_is_consumed() {
        use cs_formats::table::Value;

        let consumed = |options: &crate::report::RunOptions| {
            let directory = tempfile::tempdir().unwrap();
            std::fs::create_dir(directory.path().join("data")).unwrap();
            std::fs::write(
                directory.path().join(BASE_FILE),
                item_org(&[(800_022_000, 0, 0, 500_039), (800_023_000, 0, 0, 101_010)]),
            )
            .unwrap();
            let index = crate::index::ClientIndex::build(directory.path()).unwrap();
            let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
            let mut sources = Sources::load(&index, &mut report);
            let main = |id: u32, moral: u32| {
                let mut row: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
                row[0] = Cell::U32(id);
                row[14] = Cell::U32(moral);
                (id, row)
            };
            sources.insert_fixture(
                "skill_magic_main",
                ko_formats::tbl::Table {
                    columns: vec![ko_formats::tbl::Column::I32; 33],
                    rows: BTreeMap::from([main(500_039, 240), main(101_010, 7)]),
                    row_order: Vec::new(),
                    duplicate_rows: 0,
                    trailing_bytes: 0,
                },
            );
            let context = ConversionContext {
                index: &index,
                parsed: &BTreeMap::new(),
                texture_uses: &BTreeMap::new(),
                options,
                package: None,
                unresolved: None,
            };
            let mut package = Package::default();
            write(&sources, &context, None, None, &mut report, &mut package).unwrap();
            let items = crate::server::item_table(&package, ITEMS).unwrap().unwrap();
            [800_022_000_u32, 800_023_000].map(|id| match items.get(id).unwrap().get("use_consume") {
                Some(Value::UInt(count)) => count,
                other => panic!("{id}: use_consume {other:?}"),
            })
        };
        assert_eq!(consumed(&crate::report::RunOptions::default()), [1, 0]);
        assert_eq!(
            consumed(&crate::report::RunOptions {
                ko_continuance: Some(crate::report::Continuance::Stock),
                ..Default::default()
            }),
            [0, 0]
        );
    }

    /// KOP-267: supply item 700016000 has no effect. A synthetic `item_org` row (51g §2.6) through the
    /// stock table reader passes as the stock row is (kind 174, no skill) and is reported with a use skill or the
    /// loot supply's kind.
    #[test]
    fn kop_267_supply_item_has_no_effect() {
        let warnings = |kind: u8, use_skill: u32| {
            let directory = tempfile::tempdir().unwrap();
            std::fs::create_dir(directory.path().join("data")).unwrap();
            std::fs::write(
                directory.path().join(BASE_FILE),
                item_org(&[(SUPPLY_ITEM_700016000, kind, 26, use_skill)]),
            )
            .unwrap();
            let index = crate::index::ClientIndex::build(directory.path()).unwrap();
            let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
            let sources = Sources::load(&index, &mut report);
            let context = ConversionContext {
                index: &index,
                parsed: &BTreeMap::new(),
                texture_uses: &BTreeMap::new(),
                options: &Default::default(),
                package: None,
                unresolved: None,
            };
            let mut package = Package::default();
            write(&sources, &context, None, None, &mut report, &mut package).unwrap();
            report
                .warnings
                .into_iter()
                .filter(|warning| warning.reason.starts_with("KOP-267"))
                .map(|warning| (warning.file, warning.reason))
                .collect::<Vec<_>>()
        };
        let reported = |effect: &str| {
            vec![(
                BASE_FILE.to_owned(),
                format!("KOP-267: supply item 700016000 should have no effect, but its row has {effect}"),
            )]
        };
        assert_eq!(warnings(174, 0), []);
        assert_eq!(warnings(174, 301_009), reported("a use skill"));
        assert_eq!(warnings(170, 0), reported("the loot supply kind 170"));
    }

    /// MAP-443 (Q2): stack kind 2 is written as any stack: synthetic `item_org` rows (51g §2.6) with column 24 = 0,
    /// 1, 2 and 3 go through the stock reader and the compiled table writer; 1, 2 and 3 get the same stack limit and
    /// flags, 0 a limit of 1.
    #[test]
    fn map_443_stack_kind_2_is_any_stack() {
        use ko_formats::tbl::Column::{self, I8, I16, I32, String, U8, U32};

        const BASE: [Column; 39] = [
            U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16,
            I16, I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
        ];
        let rows = [(1_000_u32, 0_u8), (2_000, 1), (3_000, 2), (4_000, 3)];
        let mut bytes: Vec<u8> = (BASE.len() as u32).to_le_bytes().into();
        for column in BASE {
            bytes.extend((column as u32).to_le_bytes());
        }
        bytes.extend((rows.len() as u32).to_le_bytes());
        for (id, stacking) in rows {
            bytes.extend(id.to_le_bytes());
            for (index, column) in BASE.iter().enumerate().skip(1) {
                match column {
                    // Column 2 (index 1) is the extension set: none. Column 24 (index 23) is the stack kind.
                    U8 if index == 1 => bytes.push(255),
                    U8 if index == 23 => bytes.push(stacking),
                    I8 | U8 => bytes.push(0),
                    I16 => bytes.extend([0; 2]),
                    _ => bytes.extend([0; 4]),
                }
            }
        }
        let mut key = 0x0816_u16;
        for byte in &mut bytes {
            *byte ^= (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(*byte))
                .wrapping_mul(0x6081)
                .wrapping_add(0x1608);
        }
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        std::fs::write(directory.path().join(BASE_FILE), bytes).unwrap();
        let index = crate::index::ClientIndex::build(directory.path()).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let sources = Sources::load(&index, &mut report);
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut package = Package::default();
        write(&sources, &context, None, None, &mut report, &mut package).unwrap();
        let asset = package.asset(&compiled_table_id(ITEMS).unwrap()).unwrap();
        let compiled = cs_formats::table::Table::from_bytes(&asset.bytes).unwrap();
        let row = |id: u32| compiled.get(id).unwrap_or_else(|| panic!("item {id}"));
        let stack_max = |id: u32| match row(id).get("stack_max") {
            Some(cs_formats::table::Value::UInt(value)) => value,
            other => panic!("item {id} stack_max {other:?}"),
        };
        assert_eq!(stack_max(1_000), 1);
        for id in [2_000, 3_000, 4_000] {
            assert_eq!(stack_max(id), 9999, "item {id}");
            assert_eq!(
                format!("{:?}", row(id).get("flags")),
                format!("{:?}", row(2_000).get("flags")),
                "item {id}"
            );
        }
        assert_eq!(row(3_000).get("ko_stack"), Some(cs_formats::table::Value::Int(2)));
    }

    /// MAP-341 (Q-1572): no robe row on body 4 hides; on bodies 12 and 13 a robe model serving only item kinds 266,
    /// 276, 567, 577, 967 or 969 hides nothing, one serving no such kind hides, and one serving both is reported and
    /// keeps `hides`; every other robe row hides. Synthetic `item_org` and `upc_defaultlooks` tables (51g §1, §2.6)
    /// go through the stock readers.
    #[test]
    fn map_341_robe_exceptions_q_1572() {
        use ko_formats::tbl::Column::{self, I8, I16, I32, String, U8, U32};

        const BASE: [Column; 39] = [
            U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16,
            I16, I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
        ];
        // Rows of (column, value) cells, 1-based; the others are 0 or empty.
        let table = |columns: &[Column], rows: &[&[(usize, u32)]]| {
            let mut bytes: Vec<u8> = (columns.len() as u32).to_le_bytes().into();
            for column in columns {
                bytes.extend((*column as u32).to_le_bytes());
            }
            bytes.extend((rows.len() as u32).to_le_bytes());
            for cells in rows {
                for (index, column) in columns.iter().enumerate() {
                    let value = cells
                        .iter()
                        .find(|(named, _)| *named == index + 1)
                        .map_or(0, |(_, value)| *value);
                    match column {
                        I8 | U8 => bytes.push(u8::try_from(value).unwrap()),
                        I16 => bytes.extend([0; 2]),
                        _ => bytes.extend(value.to_le_bytes()),
                    }
                }
            }
            let mut key = 0x0816_u16;
            for byte in &mut bytes {
                *byte ^= (key >> 8) as u8;
                key = key
                    .wrapping_add(u16::from(*byte))
                    .wrapping_mul(0x6081)
                    .wrapping_add(0x1608);
            }
            bytes
        };
        // Body items (column 13 = 5) by number (column 1), resource (column 7) and robe byte (column 12).
        let robe = |id: u32, resource: u32, robe: u32| [(1, id), (7, resource), (12, robe), (13, 5)];
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        std::fs::write(
            directory.path().join(BASE_FILE),
            table(
                &BASE,
                &[
                    // An exempt item kind only.
                    &robe(266_001_000, 1_000, 1),
                    // A non-exempt item kind only.
                    &robe(206_001_000, 2_000, 1),
                    // One model serving an exempt and a non-exempt kind.
                    &robe(567_002_000, 3_000, 1),
                    &robe(207_002_000, 3_000, 1),
                    // An exempt kind without the robe byte.
                    &robe(276_003_000, 4_000, 0),
                ],
            ),
        )
        .unwrap();
        // Player looks rows 1, 5 (body 4), 11, 12 and 13.
        let looks_columns = [U32; 38];
        std::fs::write(
            directory.path().join("data/upc_defaultlooks.tbl"),
            table(
                &looks_columns,
                &[&[(1, 1)], &[(1, 5)], &[(1, 11)], &[(1, 12)], &[(1, 13)]],
            ),
        )
        .unwrap();
        let index = crate::index::ClientIndex::build(directory.path()).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let sources = Sources::load(&index, &mut report);
        let base = ItemBaseTable::from_table(sources.table(raw_table::BASE).unwrap()).unwrap();
        let bodies = player_bodies(sources.table("upc_defaultlooks"));
        assert_eq!(bodies, BTreeSet::from([1, 4, 11, 12, 13]));
        let (parts, kinds) = part_models(&base, &BTreeSet::new());
        // MAP-326 (Q-2634): a number a hand model takes is skipped, and every body model still gets one.
        let (shifted, _) = part_models(&base, &BTreeSet::from([RESOURCE_LIMIT + 1]));
        assert_eq!(shifted.len(), parts.len());
        assert!(shifted.values().all(|&number| number != RESOURCE_LIMIT + 1));
        assert!(parts.is_empty() || parts.values().any(|&number| number == RESOURCE_LIMIT + 1));
        let mut counts = Counts::default();
        let mut hides = BTreeMap::new();
        for (&part_model, &model) in &parts {
            for &body in &bodies {
                let look = RobeLook::of(part_model, body, &kinds);
                look.record(&mut counts, model, body, kinds.get(&part_model));
                hides.insert((part_model.resource, body), !look.hides().is_empty());
            }
        }
        // The bodies on which each resource's row hides.
        let hiding = |resource: u32| {
            hides
                .range((resource, 0)..(resource + 1, 0))
                .filter(|&(_, &hidden)| hidden)
                .map(|((_, body), _)| *body)
                .collect::<Vec<_>>()
        };
        assert_eq!(hiding(1_000), [1, 11]);
        assert_eq!(hiding(2_000), [1, 11, 12, 13]);
        assert_eq!(hiding(3_000), [1, 11, 12, 13]);
        assert_eq!(hiding(4_000), [0_u32; 0]);
        assert_eq!(counts.robe_rows_exempt_body_4, 3);
        assert_eq!(counts.robe_rows_exempt_bodies_12_13, 2);
        let mixed = parts[&PartModel {
            prefix: 0,
            resource: 3_000,
            robe: true,
        }];
        assert_eq!(
            counts.robe_rows_mixed,
            [12, 13].map(|body| format!("model {mixed} body {body}: item kinds 207, 567"))
        );
    }

    /// MAP-343: a set a body item names, holding a row with a model of its own (column 6), is copied as set n + 100
    /// without `model` and the body item points at the copy; the hand item of that set and the body item of a set
    /// without one keep theirs; the report gives the copy and its cause. MAP-346: a body part file that is absent
    /// gives no `item_looks` row and is listed; the hand plug present gives one. MAP-347: `looks.wear_overlays`
    /// carries the converted dust texture only (the other is absent). Synthetic stock tables and files through the
    /// stock readers and a run in process.
    #[test]
    fn map_343_346_347_set_copies_missing_looks_and_wear_overlays() {
        use cs_formats::table::{KeyRef, Table, Value};

        use crate::{
            test_support::{
                Client, ITEM_BASE, ITEM_EXTENSION, character_fixture as fixture, convert, sparse_tbl,
            },
            zone::zone_fixture,
        };

        let client = Client::new();
        // Base rows: 1 number, 2 set, 7 model resource, 11 kind, 13 wear position (1 a hand, 5 a body part).
        client.file(
            BASE_FILE,
            sparse_tbl(
                &ITEM_BASE,
                &[
                    &[(1, 110_001_000), (2, 4), (7, 50_860_000), (11, 11), (13, 1)],
                    &[(1, 206_001_000), (2, 4), (7, 20_100_100), (11, 21), (13, 5)],
                    &[(1, 206_002_000), (2, 5), (7, 20_100_200), (11, 21), (13, 5)],
                ],
            ),
        );
        // Set 4: extension 1 with model 50,860,003 (column 6); set 5: a plain extension 1.
        client
            .file(
                "data/item_ext_4_us.tbl",
                sparse_tbl(&ITEM_EXTENSION, &[&[(1, 1), (6, 50_860_003)]]),
            )
            .file(
                "data/item_ext_5_us.tbl",
                sparse_tbl(&ITEM_EXTENSION, &[&[(1, 1)]]),
            );
        // Player looks row 1 (body 1, 51g §2.10).
        client.file(
            "data/upc_defaultlooks.tbl",
            sparse_tbl(&[ko_formats::tbl::Column::U32; 38], &[&[(1, 1)]]),
        );
        // The hand item's plug and mesh; no body part file; one of the two dust textures.
        client
            .file(
                "item/5_0860_00_0.n3cplug",
                fixture::plug("Demo\\Held.N3PMesh", false),
            )
            .file("demo/held.n3pmesh", fixture::progressive())
            .file("misc/dust_hard.dxt", zone_fixture::dxt());
        let (package, report) = convert(&client);

        let table = |name: &str| {
            Table::from_bytes(&package.asset(&compiled_table_id(name).unwrap()).unwrap().bytes).unwrap()
        };
        let key = |row: &cs_formats::table::RowRef<'_>| match row.key() {
            KeyRef::U32(id) => id,
            key => panic!("key {key:?}"),
        };
        let items = table(ITEMS);
        let sets: BTreeMap<_, _> = items
            .rows()
            .map(|row| (key(&row), format!("{:?}", row.get("variant_set").unwrap())))
            .collect();
        let set = |n: u32| format!("{:?}", Value::UInt(n.into()));
        assert_eq!(sets[&110_001_000], set(4));
        assert_eq!(sets[&206_001_000], set(104));
        assert_eq!(sets[&206_002_000], set(5));
        let variants = table(ITEM_VARIANTS);
        let models: BTreeMap<_, _> = variants
            .rows()
            .map(|row| (key(&row), format!("{:?}", row.get("model").unwrap())))
            .collect();
        let none = format!("{:?}", Value::Null);
        assert_ne!(models[&(4 * VARIANT_DIVISOR + 1)], none);
        assert_eq!(models[&(104 * VARIANT_DIVISOR + 1)], none);
        assert!(!models.contains_key(&(105 * VARIANT_DIVISOR + 1)));
        let deviation = |number: u32| {
            report
                .deviations
                .iter()
                .find(|deviation| deviation.requirement == format!("MAP-{number}"))
                .unwrap()
        };
        assert_eq!(
            deviation(343).files,
            BTreeSet::from(["set 4 as 104: column 6".to_owned()])
        );

        let looks = table("item_looks");
        let models: Vec<_> = looks
            .rows()
            .map(|row| format!("{:?}", row.get("model").unwrap()))
            .collect();
        assert_eq!(models, [format!("{:?}", Value::UInt(50_860_000))]);
        assert!(deviation(346).files.contains("item/2_0101_10_0.n3cpart"));
        assert!(deviation(346).files.contains("item/2_0101_20_0.n3cpart"));

        let profile: toml::Table = toml::from_slice(
            &package
                .asset(&"profile/looks.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let overlays = profile["wear_overlays"].as_array().unwrap();
        assert_eq!(overlays.len(), 1);
        assert_eq!(overlays[0]["texture"].as_str(), Some("misc/dust_hard.ktx2"));
        assert_eq!(overlays[0]["at_most"].as_float(), Some(0.3));
    }

    /// MAP-326 (Q-2611): a costume body piece (wear position 105 to 109) gets a model number and an `item_looks` row
    /// for each body with a part file, as the body piece of its position modulo 100; a costume hand piece (100 to 104)
    /// gets none. Synthetic stock tables and files through the stock readers and a run in process.
    #[test]
    fn map_326_q_2611_costume_body_pieces_have_models_and_looks() {
        use cs_formats::table::{KeyRef, Table, Value};

        use crate::test_support::{
            Client, ITEM_BASE, ITEM_EXTENSION, character_fixture as fixture, convert, sparse_tbl,
        };

        let client = Client::new();
        // Base rows: 1 number, 2 set, 7 model resource, 11 kind, 13 wear position.
        client.file(
            BASE_FILE,
            sparse_tbl(
                &ITEM_BASE,
                &[
                    &[(1, 506_001_000), (2, 4), (7, 20_100_100), (11, 21), (13, 105)],
                    &[(1, 507_001_000), (2, 4), (7, 20_100_200), (11, 21), (13, 100)],
                ],
            ),
        );
        // Set 4: a costume row and a row with a model of its own (column 6).
        client.file(
            "data/item_ext_4_us.tbl",
            sparse_tbl(&ITEM_EXTENSION, &[&[(1, 1), (8, 8)], &[(1, 2), (6, 50_860_003)]]),
        );
        // Player looks rows 1 and 2 (bodies 1 and 2, 51g §2.10); a part file for body 1 only.
        client.file(
            "data/upc_defaultlooks.tbl",
            sparse_tbl(&[ko_formats::tbl::Column::U32; 38], &[&[(1, 1)], &[(1, 2)]]),
        );
        client
            .file("item/2_0101_10_0.n3cpart", fixture::part())
            .file("demo/body.n3cskins", fixture::skins())
            .file("demo/base.dxt", fixture::dxt())
            .file("demo/alternate.dxt", fixture::dxt());
        let (package, report) = convert(&client);
        let table = |name: &str| {
            Table::from_bytes(&package.asset(&compiled_table_id(name).unwrap()).unwrap().bytes).unwrap()
        };
        let items = table(ITEMS);
        let model = |id: u32| format!("{:?}", items.get(KeyRef::U32(id)).unwrap().get("model"));
        assert_eq!(
            model(506_001_000),
            format!("{:?}", Some(Value::UInt(100_000_001)))
        );
        assert_eq!(model(507_001_000), format!("{:?}", Some(Value::Null)));
        // MAP-343: the body piece points at set 4's copy without models, the hand piece at set 4.
        let set = |id: u32| format!("{:?}", items.get(KeyRef::U32(id)).unwrap().get("variant_set"));
        assert_eq!(set(506_001_000), format!("{:?}", Some(Value::UInt(104))));
        assert_eq!(set(507_001_000), format!("{:?}", Some(Value::UInt(4))));
        let looks = table("item_looks");
        let rows: Vec<_> = looks
            .rows()
            .map(|row| {
                (
                    format!("{:?}", row.get("model")),
                    format!("{:?}", row.get("body")),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [(
                format!("{:?}", Some(Value::UInt(100_000_001))),
                format!("{:?}", Some(Value::UInt(1)))
            )]
        );
        // Body 2's part file is missing and listed (MAP-346); the hand piece names no part.
        let missing = &report
            .deviations
            .iter()
            .find(|deviation| deviation.requirement == "MAP-346")
            .unwrap()
            .files;
        assert!(missing.contains("item/2_0102_10_0.n3cpart"), "{missing:?}");
        assert!(
            missing
                .iter()
                .all(|file| !file.contains("2_0101_20_0") && !file.contains("2_0102_20_0")),
            "{missing:?}"
        );
    }

    /// MAP-331: for each (base, variant) pair, the pinned item catalog's combined `attack`, `defence`,
    /// `durability_max`, `attack_interval` (× 100, exact) and `price` equal 51g §2.6 and §2.7's sums and products,
    /// and the name mode is the extension's name for kinds 3, 4, 6 and 12 and the suffix otherwise. Synthetic stock
    /// tables through the stock readers, a run in process, the written package loaded by the pinned item catalog.
    #[test]
    fn map_331_combined_values_through_the_pinned_item_catalog() {
        use cs_world::items::{ItemAudience, ItemCatalog, ItemValue};

        use crate::test_support::{Client, ITEM_BASE, ITEM_EXTENSION, convert, sparse_tbl};

        let client = Client::new();
        // Base 110,001,000 of set 0 (51g §2.6): 11 kind, 13 wear, 16 damage, 17 interval (1/100 s), 20 durability,
        // 21 price, 23 defence.
        client.file(
            BASE_FILE,
            sparse_tbl(
                &ITEM_BASE,
                &[&[
                    (1, 110_001_000),
                    (11, 11),
                    (13, 1),
                    (16, 30),
                    (17, 125),
                    (20, -5),
                    (21, 333),
                    (23, 4),
                ]],
            ),
        );
        // Extensions (51g §2.7): 8 kind, 9 damage, 10 interval percent, 13 durability, 14 price multiplier,
        // 15 defence.
        let extension =
            |id: i64, kind: i64, damage: i64, percent: i64, durability: i64, price: i64, defence: i64| {
                vec![
                    (1, id),
                    (8, kind),
                    (9, damage),
                    (10, percent),
                    (13, durability),
                    (14, price),
                    (15, defence),
                ]
            };
        let rows = [
            extension(0, 0, 0, 100, 0, 1, 0),
            extension(1, 3, 7, 90, 20, 3, -2),
            extension(2, 1, -4, 110, 10, 2, 6),
        ];
        let rows: Vec<&[(usize, i64)]> = rows.iter().map(Vec::as_slice).collect();
        client.file("data/item_ext_0_us.tbl", sparse_tbl(&ITEM_EXTENSION, &rows));
        let (package, _) = convert(&client);
        // The package as cs-pack's authoring load sees it (references deferred until tables are compiled).
        let mut source = cs_profile::MemorySource::new().with_deferred_references();
        for id in package.ids() {
            source.insert(id.as_str(), package.asset(id).unwrap().bytes.clone());
        }
        let profile = crate::verify::load_item_profile(&source, Default::default()).unwrap();
        // The slot table compiled in memory through the engine's table compiler, as cs-pack does.
        let id = "tables/equipment_slots.toml";
        let compiled = cs_formats::table::compile_with_schema(
            profile.profile().tables().schema("equipment_slots").unwrap(),
            id,
            &package.asset(&id.parse().unwrap()).unwrap().bytes,
            &cs_formats::table::NoResolver,
            &Default::default(),
        )
        .unwrap();
        source.insert(cs_profile::compiled_table_id("equipment_slots"), compiled.bytes);
        let catalog = ItemCatalog::open(profile, &source, ItemAudience::Server).unwrap();
        let number = |value: Option<ItemValue<'_>>| match value {
            Some(ItemValue::Int(n)) => n as f64,
            Some(ItemValue::UInt(n)) => n as f64,
            Some(ItemValue::F32(n)) => f64::from(n),
            Some(ItemValue::F64(n)) => n,
            value => panic!("{value:?}"),
        };
        // (extension, attack, defence, durability_max, attack interval × 100, price, name mode): durability is
        // max(base, 0) + extension, the interval base ÷ 100 s × percent, the price ⌊base × multiplier⌋.
        for (ext, attack, defence, durability, centis, price, mode) in [
            (0, 30.0, 4.0, 0.0, 125.0, 333.0, "suffix"),
            (1, 37.0, 2.0, 20.0, 112.5, 999.0, "replace"),
            (2, 26.0, 10.0, 10.0, 137.5, 666.0, "suffix"),
        ] {
            let view = catalog.resolve(110_001_000 + ext).unwrap();
            assert_eq!(number(view.get("attack")), attack, "{ext}");
            assert_eq!(number(view.get("defence")), defence, "{ext}");
            assert_eq!(number(view.get("durability_max")), durability, "{ext}");
            assert!(
                (number(view.get("attack_interval")) * 100.0 - centis).abs() < 1e-3,
                "{ext}"
            );
            assert_eq!(number(view.get("price")), price, "{ext}");
            assert_eq!(
                view.get("name_mode")
                    .and_then(|value| value.as_enum().map(str::to_owned))
                    .as_deref(),
                Some(mode),
                "{ext}"
            );
        }
    }

    /// MAP-323 (ITM-087, Q-1582): the profile column `ko_glow` is column 44 mod 100 on reversed rows (attribute 11
    /// or 12) and 0 on others; 53 §12's four `items.emissive` rows compile on the combined item view with the default
    /// timing, and each variant lights by the first row that holds (steps ≤ 4 pulse, ≤ 10 steady, ≤ 20 pulse
    /// brightened, else steady brightened; nothing below attribute 11). Synthetic stock tables through the stock
    /// readers, a run in process, the written package loaded by the pinned item profile and catalog.
    #[test]
    fn map_323_itm_087_ko_glow_and_emissive_rows_q_1582() {
        use cs_profile::engine::items::{Emissive, EmissiveMode, EmissiveTiming};
        use cs_world::items::{ItemAudience, ItemCatalog, emissive::choose};

        use crate::test_support::{Client, ITEM_BASE, ITEM_EXTENSION, convert, sparse_tbl};

        let client = Client::new();
        client.file(
            BASE_FILE,
            sparse_tbl(&ITEM_BASE, &[&[(1, 110_001_000), (11, 11), (13, 1)]]),
        );
        let pulse = |brighten| Emissive {
            mode: EmissiveMode::Pulse,
            brighten,
        };
        let steady = |brighten| Emissive {
            mode: EmissiveMode::Steady,
            brighten,
        };
        // (extension, column 8, column 44, `ko_glow`, the emissive row's result).
        let rows = [
            (1, 11, 103, 3, Some(pulse(false))),
            (2, 11, 7, 7, Some(steady(false))),
            (3, 12, 15, 15, Some(pulse(true))),
            (4, 12, 1150, 50, Some(steady(true))),
            (5, 11, 0, 0, Some(pulse(false))),
            (6, 11, 10, 10, Some(steady(false))),
            (7, 12, 20, 20, Some(pulse(true))),
            (8, 1, 3, 0, None),
            (9, 3, 15, 0, None),
        ];
        let sparse: Vec<Vec<(usize, i64)>> = rows
            .iter()
            .map(|&(id, kind, grade, ..)| vec![(1, id), (8, kind), (44, grade)])
            .collect();
        let sparse: Vec<&[(usize, i64)]> = sparse.iter().map(Vec::as_slice).collect();
        client.file("data/item_ext_0_us.tbl", sparse_tbl(&ITEM_EXTENSION, &sparse));
        let (package, _) = convert(&client);

        let variants = cs_formats::table::Table::from_bytes(
            &package
                .asset(&compiled_table_id(ITEM_VARIANTS).unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        for &(id, kind, grade, glow, _) in &rows {
            let row = variants.get(id as u32).unwrap();
            assert_eq!(
                row.get("ko_glow"),
                Some(cs_formats::table::Value::UInt(glow)),
                "extension {id} attribute {kind} column 44 {grade}"
            );
        }

        let mut source = cs_profile::MemorySource::new().with_deferred_references();
        for id in package.ids() {
            source.insert(id.as_str(), package.asset(id).unwrap().bytes.clone());
        }
        let profile = crate::verify::load_item_profile(&source, Default::default()).unwrap();
        assert_eq!(
            profile
                .emissive()
                .iter()
                .map(|row| row.emissive)
                .collect::<Vec<_>>(),
            [pulse(false), steady(false), pulse(true), steady(true)]
        );
        assert_eq!(profile.emissive_timing(), EmissiveTiming::default());
        assert!(!crate::profile::is_written(
            profile.profile(),
            cs_profile::engine::items::EMISSIVE_TIMING
        ));
        let emissive = profile.emissive().to_vec();
        let id = "tables/equipment_slots.toml";
        let compiled = cs_formats::table::compile_with_schema(
            profile.profile().tables().schema("equipment_slots").unwrap(),
            id,
            &package.asset(&id.parse().unwrap()).unwrap().bytes,
            &cs_formats::table::NoResolver,
            &Default::default(),
        )
        .unwrap();
        source.insert(cs_profile::compiled_table_id("equipment_slots"), compiled.bytes);
        let catalog = ItemCatalog::open(profile, &source, ItemAudience::Server).unwrap();
        for (id, kind, grade, _, expected) in rows {
            let view = catalog.resolve(110_001_000 + id as u32).unwrap();
            assert_eq!(
                choose(&emissive, view),
                expected,
                "extension {id} attribute {kind} column 44 {grade}"
            );
        }
    }

    /// 51g §1.5.1 (Q-1866, Q-1867) on a later client's tables, synthetic, through the stock readers and a run in
    /// process: the extension tables are those the client ships (0, 37 and 44 here), so a base row naming 44 has
    /// variant set 44; a base row naming 40, which is not shipped, is reported. Whether a row glows is the row's own:
    /// any attribute 11 or 12 row on any table (here 0 and 44) glows by g = grade mod 100 (g ≤ 4 pulse 1x, 5 to 10
    /// steady 1x, 11 to 20 pulse 2x, from 21 steady 2x; grade 0 pulses 1x); attribute 4 on table 37 does not. An item
    /// number N from 10⁹ on reaches the key N ÷ 10⁹ × 1000 + N mod 1000 of its base row's table: 1110044501 is key
    /// 1501 of table 44, not key 501, which 110044501 reaches.
    #[test]
    fn conv_070_later_extension_tables_keys_and_glow_bands() {
        use cs_profile::engine::items::{Emissive, EmissiveMode};
        use cs_world::items::{ItemAudience, ItemCatalog, emissive::choose};

        use crate::test_support::{Client, ITEM_BASE, ITEM_EXTENSION, convert, sparse_tbl};

        let client = Client::new();
        // (item number, column 2's table); column 11 kind 11, column 13 wear position 1.
        let bases = [
            (110_001_000, 0),
            (258_001_000, 37),
            (110_044_000, 44),
            (1_110_044_000, 44),
            (120_040_000, 40),
        ];
        let base_rows: Vec<Vec<(usize, i64)>> = bases
            .iter()
            .map(|&(id, table)| vec![(1, id), (2, table), (11, 11), (13, 1)])
            .collect();
        let base_rows: Vec<&[(usize, i64)]> = base_rows.iter().map(Vec::as_slice).collect();
        client.file(BASE_FILE, sparse_tbl(&ITEM_BASE, &base_rows));
        let pulse = |brighten| Emissive {
            mode: EmissiveMode::Pulse,
            brighten,
        };
        let steady = |brighten| Emissive {
            mode: EmissiveMode::Steady,
            brighten,
        };
        // (table, key, column 8, column 44, the item number that reaches it, the emissive row's result).
        let rows = [
            (0, 1, 12, 0, 110_001_001, Some(pulse(false))),
            (0, 2, 11, 100, 110_001_002, Some(pulse(false))),
            (37, 30, 4, 30, 258_001_030, None),
            (37, 31, 11, 21, 258_001_031, Some(steady(true))),
            (44, 4, 11, 4, 110_044_004, Some(pulse(false))),
            (44, 5, 11, 5, 110_044_005, Some(steady(false))),
            (44, 10, 12, 10, 110_044_010, Some(steady(false))),
            (44, 11, 11, 11, 110_044_011, Some(pulse(true))),
            (44, 20, 12, 220, 110_044_020, Some(pulse(true))),
            (44, 21, 11, 21, 110_044_021, Some(steady(true))),
            (44, 30, 11, 1130, 110_044_030, Some(steady(true))),
            (44, 501, 1, 0, 110_044_501, None),
            (44, 1501, 12, 1130, 1_110_044_501, Some(steady(true))),
            (44, 1504, 11, 104, 1_110_044_504, Some(pulse(false))),
        ];
        for table in [0, 37, 44] {
            let sparse: Vec<Vec<(usize, i64)>> = rows
                .iter()
                .filter(|row| row.0 == table)
                .map(|&(_, key, kind, grade, ..)| vec![(1, key), (8, kind), (44, grade)])
                .collect();
            let sparse: Vec<&[(usize, i64)]> = sparse.iter().map(Vec::as_slice).collect();
            client.file(
                &format!("data/item_ext_{table}_us.tbl"),
                sparse_tbl(&ITEM_EXTENSION, &sparse),
            );
        }
        let (package, report) = convert(&client);

        let counts = report.items.as_ref().unwrap();
        assert_eq!(counts.unshipped_extension_tables, BTreeSet::from([120_040_000]));
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("item 120040000 names extension table 40")),
            "{:?}",
            report.warnings
        );
        let compiled = |name| {
            cs_formats::table::Table::from_bytes(
                &package.asset(&compiled_table_id(name).unwrap()).unwrap().bytes,
            )
            .unwrap()
        };
        let items = compiled(ITEMS);
        for (id, set) in [
            (110_001_000, 0),
            (258_001_000, 37),
            (110_044_000, 44),
            (1_110_044_000, 1044),
        ] {
            assert_eq!(
                items.get(id).unwrap().get("variant_set"),
                Some(cs_formats::table::Value::UInt(set)),
                "{id}"
            );
        }
        let variants = compiled(ITEM_VARIANTS);
        assert!(variants.get(44_501).is_some() && variants.get(1_044_501).is_some());

        let mut source = cs_profile::MemorySource::new().with_deferred_references();
        for id in package.ids() {
            source.insert(id.as_str(), package.asset(id).unwrap().bytes.clone());
        }
        let profile = crate::verify::load_item_profile(&source, Default::default()).unwrap();
        let emissive = profile.emissive().to_vec();
        let id = "tables/equipment_slots.toml";
        let slots = cs_formats::table::compile_with_schema(
            profile.profile().tables().schema("equipment_slots").unwrap(),
            id,
            &package.asset(&id.parse().unwrap()).unwrap().bytes,
            &cs_formats::table::NoResolver,
            &Default::default(),
        )
        .unwrap();
        source.insert(cs_profile::compiled_table_id("equipment_slots"), slots.bytes);
        let catalog = ItemCatalog::open(profile, &source, ItemAudience::Server).unwrap();
        for (table, key, kind, grade, number, expected) in rows {
            let view = catalog
                .resolve(number)
                .unwrap_or_else(|| panic!("{number} does not resolve"));
            assert_eq!(
                choose(&emissive, view),
                expected,
                "table {table} key {key} attribute {kind} column 44 {grade}: item {number}"
            );
        }
    }

    /// MAP-326 (Q-2634): a model number of nine digits names its file with a two-digit first group, for plugs and
    /// parts alike; only a body offset that overflows names none. The numbers made for body models skip those hand
    /// models use, and a hand model on one of MAP-723's fixed numbers is known as such.
    #[test]
    fn map_326_q_2634_nine_digit_models_take_a_two_digit_group() {
        assert_eq!(model_digits(1_234_567), "0_1234_56_7");
        assert_eq!(model_digits(123_456_789), "12_3456_78_9");
        let model = PartModel {
            prefix: 7,
            resource: 99_999_001,
            robe: false,
        };
        assert_eq!(model.path(1).as_deref(), Some("item/07_10_0000_00_1.n3cpart"));
        assert!(model.path(u32::MAX).is_none());
        assert!(clan_model(200_000_001) && !clan_model(123_456_789));
        // The icons keep their own rule (Q-2350): a 1534 icon of nine digits names no file.
        assert!(digits(RESOURCE_LIMIT).is_none());
    }

    /// MAP-321: an `Item_Org` row → an `items` row keyed by column 1, `variant_set` = column 2 (0 to 42); MAP-340: a
    /// key that is not a multiple of 1000 is not converted; MAP-342: extension index 43 → `variant_set` null, reported;
    /// MAP-235: `reach` = column 18 ÷ 10; MAP-345: a stacking item caps at 9999; MAP-325: the name, the description
    /// (`|` as a line break) and the extension name become `ko.item.<id>.name`, `ko.item.<id>.desc` and
    /// `ko.itemext.<id>`; MAP-349: the default clothing items that resolve are reported. Synthetic `item_org` and
    /// `item_ext` tables (51g §1, §2.6, §2.7) through the stock readers and the compiled table writer.
    #[test]
    fn map_235_321_325_340_342_345_349_base_rows() {
        use ko_formats::tbl::Column::{self, I8, I16, I32, String, U8, U32};

        use crate::test_support::{tbl, text as cell_text};

        const BASE: [Column; 39] = [
            U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16,
            I16, I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
        ];
        const EXTENSION: [Column; 53] = [
            U32, String, U32, String, U32, U32, U32, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16,
            I16, I16, I16, U8, U8, U8, U8, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16,
            I16, I16, I16, I16, U32, U32, I16, I16, I16, I16, I16, I16, I16, I16,
        ];
        // A row of zero or empty cells with the given (1-based column, cell) values.
        let row = |columns: &[Column], mut cells: Vec<(usize, Cell)>| -> Vec<Cell> {
            columns
                .iter()
                .enumerate()
                .map(|(index, column)| {
                    cells
                        .iter()
                        .position(|(named, _)| *named == index + 1)
                        .map(|at| cells.swap_remove(at).1)
                        .unwrap_or_else(|| match column {
                            I8 => Cell::I8(0),
                            U8 => Cell::U8(0),
                            I16 => Cell::I16(0),
                            I32 => Cell::I32(0),
                            U32 => Cell::U32(0),
                            _ => cell_text(""),
                        })
                })
                .collect()
        };
        let bases = [
            row(
                &BASE,
                vec![
                    (1, Cell::U32(1_000)),
                    (2, Cell::U8(7)),
                    (3, cell_text("Synthetic blade")),
                    (4, cell_text("First|second")),
                    (18, Cell::I16(15)),
                ],
            ),
            row(
                &BASE,
                vec![
                    (1, Cell::U32(2_000)),
                    (2, Cell::U8(43)),
                    (3, cell_text("Synthetic stack")),
                    (24, Cell::U8(1)),
                ],
            ),
            row(
                &BASE,
                vec![
                    (1, Cell::U32(389_047_500)),
                    (3, cell_text("Synthetic unreachable")),
                ],
            ),
            // MAP-349: a default clothing base whose variant 1 exists.
            row(
                &BASE,
                vec![
                    (1, Cell::U32(206_001_000)),
                    (2, Cell::U8(7)),
                    (3, cell_text("Synthetic default")),
                ],
            ),
        ];
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        std::fs::write(directory.path().join(BASE_FILE), tbl(&BASE, &bases)).unwrap();
        std::fs::write(
            directory.path().join("data/item_ext_7_us.tbl"),
            tbl(
                &EXTENSION,
                &[
                    row(&EXTENSION, vec![(1, Cell::U32(1))]),
                    row(
                        &EXTENSION,
                        vec![(1, Cell::U32(3)), (2, cell_text("Synthetic edge"))],
                    ),
                ],
            ),
        )
        .unwrap();
        let index = crate::index::ClientIndex::build(directory.path()).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let sources = Sources::load(&index, &mut report);
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut package = Package::default();
        let text = write(&sources, &context, None, None, &mut report, &mut package).unwrap();
        let asset = package.asset(&compiled_table_id(ITEMS).unwrap()).unwrap();
        let compiled = cs_formats::table::Table::from_bytes(&asset.bytes).unwrap();
        let mut rows = BTreeMap::new();
        for row in compiled.rows() {
            let cs_formats::table::KeyRef::U32(id) = row.key() else {
                panic!("item key type")
            };
            let field = |name: &str| format!("{:?}", row.get(name).unwrap());
            rows.insert(id, [field("variant_set"), field("reach"), field("stack_max")]);
        }
        use cs_formats::table::Value;
        let debug = |value: Value<'_>| format!("{value:?}");
        assert_eq!(
            rows.keys().copied().collect::<Vec<_>>(),
            [1_000, 2_000, 206_001_000]
        );
        assert_eq!(
            rows[&1_000],
            [
                debug(Value::UInt(7)),
                debug(Value::F32(1.5)),
                debug(Value::UInt(1))
            ]
        );
        assert_eq!(rows[&2_000][0], debug(Value::Null));
        assert_eq!(rows[&2_000][2], debug(Value::UInt(9999)));
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason == "MAP-342: item 2000 names an invalid extension index 43")
        );
        assert_eq!(text.ko["ko.item.1000.name"], "Synthetic blade");
        assert_eq!(text.ko["ko.item.1000.desc"], "First\nsecond");
        assert_eq!(text.ko["ko.itemext.7003"], "Synthetic edge");
        assert!(!text.ko.contains_key("ko.item.389047500.name"));
        // MAP-349: whether the default clothing items exist is reported; 206001001 resolves, the other three do not.
        let default_clothing = report
            .deviations
            .iter()
            .find(|deviation| deviation.requirement == "MAP-349")
            .unwrap();
        assert!(
            default_clothing
                .reason
                .starts_with("1 fixed default clothing items resolve")
        );
    }
}
