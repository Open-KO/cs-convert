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

const BASE_FILE: &str = "data/item_org_us.tbl";
const RESOURCE_LIMIT: u32 = 100_000_000;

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
    /// MAP-324 (Q-968): variant rows no weapon or shield references, whose glow and trail are left null.
    unweaponed_visual_rows: usize,
    copied_variant_sets: usize,
    copied_sets_with_model_override: usize,
    copied_sets_for_costumes_only: usize,
    /// MAP-343: each copied set, its copy and what caused the copy.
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
    skipped_variant_rows: usize,
    invalid_model_resources: usize,
    unknown_creation_items: BTreeSet<u32>,
    default_clothing_known: usize,
    creation_rows: usize,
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
    slots: &'static [u8],
    blocks: &'static [u8],
    grade: u8,
    stack_max: u32,
    wear: &'static str,
    capacity: u16,
    use_dead: bool,
    ko_hotkey_type: bool,
    #[serde(flatten)]
    item_fields: BTreeMap<&'static str, i32>,
    weight: i16,
    price: i32,
    durability_max: i16,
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

impl PartModel {
    fn of(row: &ItemBase) -> Option<Self> {
        ((5..=9).contains(&row.wear_position) && (1..RESOURCE_LIMIT).contains(&row.model_resource)).then_some(
            Self {
                prefix: if row.sale_kind == 2 {
                    0
                } else {
                    row.item_id / 10_000 % 100
                },
                resource: row.model_resource,
                robe: row.robe == 1 && row.wear_position == 5,
            },
        )
    }

    fn path(self, body: u32) -> Option<String> {
        let resource = digits(self.resource.checked_add(body.checked_mul(1000)?)?)?;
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
fn part_models(base: &ItemBaseTable) -> (BTreeMap<PartModel, u32>, RobeKinds) {
    let mut kinds = RobeKinds::new();
    for row in base.kept_rows() {
        if let Some(model) = PartModel::of(row) {
            let entry = kinds.entry(model).or_default();
            if model.robe {
                entry.insert(row.item_id / 1_000_000);
            }
        }
    }
    let parts = kinds.keys().copied().zip(RESOURCE_LIMIT + 1..).collect();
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
    effects: EffectReferences,
    hands: BTreeSet<u32>,
}

pub(crate) fn write(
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
    let (parts, robe_kinds) = part_models(&base);
    let hand_sets: BTreeSet<_> = base
        .kept_rows()
        .filter(|row| row.wear_position <= 4)
        .filter_map(ItemBase::variant_set)
        .collect();
    let body_sets: BTreeSet<_> = base
        .kept_rows()
        .filter(|row| (5..=9).contains(&row.wear_position))
        .filter_map(ItemBase::variant_set)
        .collect();

    let resurrection_skills =
        server.map_or_else(BTreeSet::new, crate::server::ServerData::self_resurrection_skills);
    let unsellable_group =
        server.map_or_else(BTreeSet::new, crate::server::ServerData::unsellable_group_items);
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
    };
    let mut variants = Vec::new();
    let mut copied = BTreeSet::new();
    for (set, table) in sources.extensions() {
        let extension = ItemExtensionTable::from_table(table)?;
        conversion.counts.variant_rows_read += extension.rows_read();
        let file = format!("data/item_ext_{set}_us.tbl");
        let start = variants.len();
        let mut has_model_override = false;
        let mut has_costume = false;
        for row in &extension.rows {
            if row.extension_id >= VARIANT_DIVISOR {
                conversion.counts.skipped_variant_rows += 1;
                conversion.warn(
                    &file,
                    format!("MAP-323: extension key {} out of range", row.extension_id),
                );
                continue;
            }
            has_model_override |= row.model_resource != 0;
            has_costume |= row.variant_kind == 8;
            let variant = conversion.variant(&file, *set, row, hand_sets.contains(set))?;
            variants.push(variant);
        }
        // A costume variant's explicit model 0 is also an override. A body item sharing
        // that set still needs its base part (MAP-326, MAP-343 and MAP-344).
        if body_sets.contains(set) && (has_model_override || has_costume) {
            copied.insert(*set);
            conversion.counts.copied_sets_with_model_override += usize::from(has_model_override);
            conversion.counts.copied_sets_for_costumes_only += usize::from(!has_model_override);
            let cause = match (has_model_override, has_costume) {
                (true, true) => "column 6 and a costume row",
                (true, false) => "column 6",
                _ => "a costume row",
            };
            conversion
                .counts
                .copied_set_causes
                .push(format!("set {set} as {}: {cause}", u64::from(*set) + 100));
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
    let mut bases = Vec::new();
    for row in &base.rows {
        if !row.has_reachable_key() {
            conversion.counts.unreachable_base_rows += 1;
            continue;
        }
        bases.push(conversion.base(row, &parts, &copied)?);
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

    let engine = engine::engine_tables()?;
    let base_schema = item_schema(&engine, ITEMS)?;
    let variant_schema = item_schema(&engine, ITEM_VARIANTS)?;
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
        let creation = CreationTable::from_table(table)?;
        for row in &creation.rows {
            for id in [row.right_hand, row.left_hand].into_iter().chain(row.body_items) {
                if id != 0 && resolves(id, &base_sets, &variant_ids).is_none() {
                    conversion.counts.unknown_creation_items.insert(id);
                }
            }
        }
        conversion.counts.creation_rows = creation.rows.len();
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
    let hand_sets: BTreeSet<_> = base
        .kept_rows()
        .filter(|row| row.wear_position <= 4)
        .filter_map(ItemBase::variant_set)
        .collect();
    let mut icons = BTreeSet::new();
    let mut hands = BTreeSet::new();
    let known: BTreeSet<_> = base.kept_rows().map(|row| row.item_id).collect();
    let server_items: Vec<_> = server
        .into_iter()
        .flat_map(crate::server::companions::server_items)
        .filter(|item| !known.contains(&item.item_id))
        .collect();
    for row in base.kept_rows().chain(&server_items) {
        icons.insert(row.icon_resource);
        if row.model_resource < RESOURCE_LIMIT && row.wear_position <= 4 && row.model_resource != 0 {
            hands.insert(row.model_resource);
        }
    }
    // CONV-012 (Q-1567), MAP-344: a costume extension (column 8 = 8) names the effect plugs
    // `Chr\A_BBBB_CC_D_<1|2>.n3fxplug` of its resource number: the extension's model number when not 0, else the
    // base row's column 7 (51g §2.6).
    let mut costumes = BTreeSet::new();
    for (set, table) in sources.extensions() {
        for row in ItemExtensionTable::from_table(table)?.rows {
            if row.extension_id >= VARIANT_DIVISOR {
                continue;
            }
            if row.variant_kind == 8 {
                costumes.extend(
                    base.kept_rows()
                        .chain(&server_items)
                        .filter(|base| base.variant_set() == Some(*set))
                        .map(|base| match row.model_resource {
                            0 => base.model_resource,
                            model => model,
                        }),
                );
            }
            icons.insert(row.icon_resource);
            if row.variant_kind != 8
                && row.model_resource < RESOURCE_LIMIT
                && row.model_resource != 0
                && hand_sets.contains(set)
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
            .filter_map(digits)
            .map(|digits| format!("item/{digits}.n3cplug")),
    );
    paths.extend(
        costumes
            .into_iter()
            .filter_map(digits)
            .flat_map(|digits| [1, 2].map(|slot| format!("chr/{digits}_{slot}.n3fxplug"))),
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
            ),
    )
}

fn asset_schema(asset: &ValidatedAsset) -> FormatResult<Schema> {
    Ok(Schema::from_toml(std::str::from_utf8(&asset.asset().bytes)?)?)
}

fn compile_items<T: Serialize>(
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

fn text(value: &str) -> String {
    escape_braces(&rewrite_markup(value)).replace("<selfname>", "{selfname}")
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
        let variant_set = row.variant_set().map(|set| {
            u16::from(set)
                + if (5..=9).contains(&row.wear_position) && copied.contains(&set) {
                    100
                } else {
                    0
                }
        });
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
        let model = if row.model_resource >= RESOURCE_LIMIT {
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
        Ok(Base {
            id,
            name: insert_text(&mut self.text.ko, format!("ko.item.{id}.name"), text(&row.name)),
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
            price: row.price.max(0),
            durability_max: row.durability.max(0),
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
            flags,
            requirements: requirements(row.required_stats.map(i16::from)),
        })
    }

    fn variant(&mut self, file: &str, set: u8, row: &ItemExtension, hand: bool) -> FormatResult<Variant> {
        let id = u32::from(set) * VARIANT_DIVISOR + row.extension_id;
        let model = if row.variant_kind == 8 {
            Some(0)
        } else if row.model_resource >= RESOURCE_LIMIT {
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
        Ok(Variant {
            id,
            name: (!row.name.is_empty())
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
        let Some(digits) = digits(resource) else {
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

    fn looks(
        &mut self,
        parts: &BTreeMap<PartModel, u32>,
        robe_kinds: &RobeKinds,
        bodies: &BTreeSet<u32>,
    ) -> FormatResult<Vec<Look>> {
        let mut rows = Vec::new();
        for &model in &self.hands {
            let Some(digits) = digits(model) else { continue };
            let path = format!("item/{digits}.n3cplug");
            let plug = Target::Plug.asset_id(&path)?;
            if self.package.asset(&plug).is_some() {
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
                if self.package.asset(&part).is_some() {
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
            if self.package.asset(&plug).is_some() {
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
            format!("MAP-326: row {row} model resource has too many digits"),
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
            (343, format!("Copied {} variant sets to preserve body models. {} have a non-zero column 6 and {} are copied only for costume rows (column 8 = 8); each copy and its cause is listed", counts.copied_variant_sets, counts.copied_sets_with_model_override, counts.copied_sets_for_costumes_only), counts.copied_set_causes.iter().cloned().collect()),
            (344, "Costume slots 15–18 and costume variant model 0; effect-plug assets are converted separately".into(), BTreeSet::new()),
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

    /// MAP-332: the model files the dressed assets come from are those 51g §2.6 names: resource R as
    /// `A_BBBB_CC_D`, `Item\A_BBBB_CC_D.n3cplug` for hand items, and for body parts R plus the race offset, with
    /// the `PP_` prefix only when P is not 0 (51g §2.6's example: 20100100 on a nation-2 man, +12000).
    #[test]
    fn map_332_model_file_names() {
        assert_eq!(digits(20_100_100).as_deref(), Some("2_0100_10_0"));
        assert_eq!(digits(1_234_567).as_deref(), Some("0_1234_56_7"));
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

    /// CONV-012 (Q-1567), MAP-344: a costume extension (column 8 = 8) names the effect plugs
    /// `Chr\A_BBBB_CC_D_<1|2>.n3fxplug` of its resource number, its column 6 or else the base row's column 7 (51g
    /// §2.6); an ordinary extension names none. Synthetic `item_org` and `item_ext` tables (51g §1, §2.6, §2.7) go
    /// through the stock readers.
    #[test]
    fn conv_012_map_344_costume_extensions_name_their_effect_plugs() {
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
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        // Base rows of sets 4 and 5 (column 2) with resource numbers 50,860,000 and 50,860,001 (column 7).
        std::fs::write(
            directory.path().join(BASE_FILE),
            table(
                &BASE,
                &[
                    &[(1, 1_000), (2, 4), (7, 50_860_000)],
                    &[(1, 2_000), (2, 5), (7, 50_860_001)],
                ],
            ),
        )
        .unwrap();
        // Set 4: a costume without a model number of its own, and one with 50,860,003 (column 6).
        std::fs::write(
            directory.path().join("data/item_ext_4_us.tbl"),
            table(
                &EXTENSION,
                &[&[(1, 1), (8, 8)], &[(1, 2), (6, 50_860_003), (8, 8)]],
            ),
        )
        .unwrap();
        // Set 5: an ordinary extension.
        std::fs::write(
            directory.path().join("data/item_ext_5_us.tbl"),
            table(&EXTENSION, &[&[(1, 1)]]),
        )
        .unwrap();
        let index = crate::index::ClientIndex::build(directory.path()).unwrap();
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

    /// KOP-267: supply item 700016000 has no effect. A synthetic `item_org` row (51g §2.6) through the
    /// stock table reader passes as the stock row is (kind 174, no skill) and is reported with a use skill or the
    /// loot supply's kind.
    #[test]
    fn kop_267_supply_item_has_no_effect() {
        use ko_formats::tbl::Column::{self, I8, I16, I32, String, U8, U32};

        const BASE: [Column; 39] = [
            U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16,
            I16, I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
        ];
        let warnings = |kind: u8, use_skill: u32| {
            let mut bytes: Vec<u8> = (BASE.len() as u32).to_le_bytes().into();
            for column in BASE {
                bytes.extend((column as u32).to_le_bytes());
            }
            bytes.extend(1_u32.to_le_bytes());
            bytes.extend(SUPPLY_ITEM_700016000.to_le_bytes());
            for (index, column) in BASE.iter().enumerate().skip(1) {
                match column {
                    // Column 11 is the item kind, 13 the wear position (26), 25 the use skill.
                    U8 if index == 10 => bytes.push(kind),
                    U8 if index == 12 => bytes.push(26),
                    U32 if index == 24 => bytes.extend(use_skill.to_le_bytes()),
                    I8 | U8 => bytes.push(0),
                    I16 => bytes.extend([0; 2]),
                    _ => bytes.extend([0; 4]),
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
        let (parts, kinds) = part_models(&base);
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

    #[test]
    fn map_326_t_conv_03_model_digits_reject_overflow() {
        assert_eq!(digits(1_234_567).as_deref(), Some("0_1234_56_7"));
        let model = PartModel {
            prefix: 7,
            resource: 99_999_001,
            robe: false,
        };
        assert!(model.path(1).is_none());
        assert!(model.path(u32::MAX).is_none());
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
