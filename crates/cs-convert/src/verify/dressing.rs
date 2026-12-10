//! MAP-333 checks against the converted tables and stock source files.

use std::path::Path;

use cs_formats::{
    character::{
        Skeleton,
        descriptor::{self, JointRef},
    },
    table::{
        NoResolver, Table, Value as Cell,
        source::{SourceOptions, compile_with_schema},
    },
};
use cs_world::{
    items::{ItemAudience, ItemCatalog},
    looks::{Appearance, LookSource, LooksTable},
};
use ko_formats::{
    tables::{
        creation::CreationTable,
        items::{ItemBase, ItemBaseTable, ItemExtension, ItemExtensionTable, VARIANT_DIVISOR},
    },
    tbl::{Cell as StockCell, Table as StockTable},
    text::decode_cp949,
};

use super::{Package, Verification};
use crate::{asset::Target, index::ClientIndex, plugin::FormatResult};

pub(super) const CREATION: &str = "data/newchrvalue.tbl";
const PLAYER: &str = "data/upc_defaultlooks.tbl";
const SLOTS: [&str; 10] = [
    "upper", "lower", "face", "hands", "feet", "hair", "extra1", "extra2", "extra3", "extra4",
];

/// Stock item lookup shared with the MAP-332 model check.
pub struct StockItems {
    pub base: ItemBaseTable,
    pub variants: Vec<ItemExtensionTable>,
}

impl StockItems {
    pub fn read(index: &ClientIndex) -> FormatResult<Self> {
        let base = ItemBaseTable::read(index.open("data/item_org_us.tbl")?)?;
        let variants = (0..43)
            .map(|i| ItemExtensionTable::read(index.open(&format!("data/item_ext_{i}_us.tbl"))?))
            .collect::<Result<_, _>>()?;
        Ok(Self { base, variants })
    }

    pub fn resolve(&self, id: u32) -> Option<(&ItemBase, Option<&ItemExtension>)> {
        if id == 0 {
            return None;
        }
        let key = id / VARIANT_DIVISOR * VARIANT_DIVISOR;
        let base = &self.base.rows[self
            .base
            .rows
            .binary_search_by_key(&key, |row| row.item_id)
            .ok()?];
        let variant = match self.variants.get(usize::from(base.extension_table)) {
            Some(table) => table
                .rows
                .binary_search_by_key(&(id - key), |row| row.extension_id)
                .ok()
                .map(|i| &table.rows[i]),
            None if id == key => None,
            None => return None,
        };
        Some((base, variant))
    }
}

/// Independent decimal filename spelling from 51g §2.6.
pub fn model_path(base: &ItemBase, variant: Option<&ItemExtension>, body: u32) -> Option<String> {
    let mut resource = base.model_resource;
    let mut prefix = String::new();
    let suffix = match base.wear_position {
        0..=4 => {
            if let Some(variant) = variant {
                if variant.variant_kind == 8 {
                    return None;
                }
                if variant.model_resource != 0 {
                    resource = variant.model_resource;
                }
            }
            "n3cplug"
        }
        5..=9 if resource != 0 => {
            let prefix_number = if base.sale_kind == 2 {
                0
            } else {
                base.item_id / 10_000 % 100
            };
            if prefix_number != 0 {
                prefix = format!("{prefix_number:02}_");
            }
            resource = resource.checked_add(1000_u32.checked_mul(body)?)?;
            "n3cpart"
        }
        _ => return None,
    };
    if resource == 0 || resource >= 100_000_000 {
        return None;
    }
    let decimal = format!("{resource:08}");
    Some(format!(
        "item/{prefix}{}_{}_{}_{}.{suffix}",
        &decimal[..1],
        &decimal[1..5],
        &decimal[5..7],
        &decimal[7..]
    ))
}

pub fn available(package: &Path, target: Target, path: &str) -> Option<String> {
    let asset = target.asset_id(path).ok()?;
    super::read_file_exists(&package.join(asset.as_str())).then(|| asset.to_string())
}

pub fn appearance_part(package: &Path, stem: &str, number: u32) -> Option<String> {
    let (stem, ext) = stem.rsplit_once('.')?;
    available(package, Target::Part, &format!("{stem}{number:02}.{ext}"))
}

pub(super) fn check(index: &ClientIndex, package: &Package, result: &mut Verification) {
    result.record("MAP-333 dressed creation appearances", dressing(index, package));
}

fn dressing(index: &ClientIndex, package: &Package) -> FormatResult<usize> {
    let stock_items = StockItems::read(index)?;
    let stock_looks = StockTable::read(index.open(PLAYER)?)?;
    let stock_creation = CreationTable::read(index.open(CREATION)?)?;
    if stock_creation.rows.len() != 15 {
        return Err("expected 15 stock creation rows".into());
    }

    let mut source = package.profile_source()?;
    let profile = package.load_item_profile(&source)?;
    let tables = profile.profile().tables();
    for name in ["items", "item_variants", "item_looks"] {
        let id = cs_profile::compiled_table_id(name);
        source.insert(&id, package.read_id(&id)?);
    }
    // Compile the remaining authoring tables in memory through the engine's table compiler.
    for name in ["equipment_slots", "effects", "looks", "creation"] {
        let id = format!("tables/{name}.toml");
        if name == "effects" && !super::read_file_exists(&package.0.join(&id)) {
            continue;
        }
        let schema = tables
            .schema(name)
            .ok_or_else(|| format!("{id}: schema missing"))?;
        let compiled = compile_with_schema(
            schema,
            &id,
            &package.read_id(&id)?,
            &NoResolver,
            &SourceOptions::default(),
        )
        .map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        source.insert(cs_profile::compiled_table_id(name), compiled.bytes);
    }
    let looks = LooksTable::open_from(tables, &source)?;
    let table: Table = tables.open_from(&source, "creation")?;
    let catalog = ItemCatalog::open(profile, &source, ItemAudience::Client)?;

    let mut checked = 0;
    for creation in &stock_creation.rows {
        let look_id = if creation.race() == 4 && creation.class() == 103 {
            5
        } else {
            creation.race()
        };
        let look = looks.get(look_id).ok_or("creation looks row missing")?;
        let stock = stock_looks
            .rows
            .get(&look_id)
            .ok_or("stock creation looks row missing")?;
        let character = descriptor::parse(&package.read_id(look.character)?)?;
        let skeleton = Skeleton::from_slice(&package.read_id(&character.skeleton)?)?;
        let row = table.get(creation.key).ok_or("converted creation row missing")?;
        let mut parts = creation.body_items;
        parts[2] = 0;
        if row.get("right_hand") != Some(Cell::UInt(creation.right_hand.into()))
            || row.get("left_hand") != Some(Cell::UInt(creation.left_hand.into()))
            || row.get("parts") != Some(Cell::List(parts.map(|item| Cell::UInt(item.into())).into()))
        {
            return Err(format!("MAP-328 creation row {}: parts or hands differ", creation.key).into());
        }
        let worn: Vec<_> = [
            (5, creation.right_hand),
            (7, creation.left_hand),
            (4, parts[0]),
            (9, parts[1]),
            (11, parts[3]),
            (12, parts[4]),
            (1, parts[5]),
        ]
        .into_iter()
        .filter(|(_, item)| *item != 0)
        .collect();
        let part_item = |item| {
            let (base, variant) = stock_items.resolve(item)?;
            if !(5..=9).contains(&base.wear_position) {
                return None;
            }
            let path = model_path(base, variant, creation.race())?;
            Some((
                available(&package.0, Target::Part, &path)?,
                base.robe == 1 && base.wear_position == 5,
            ))
        };
        let equipped = parts.map(part_item);
        // MAP-341 (Q-1572): the stock client ignores the robe byte on body 4, and on bodies 12 and 13 for the
        // exempt item kinds (number ÷ 1,000,000).
        use crate::items::{ROBE_EXEMPT_BODY, ROBE_EXEMPT_KIND_BODIES, ROBE_EXEMPT_KINDS};
        let body = creation.race();
        let robe_exempt = body == ROBE_EXEMPT_BODY
            || (ROBE_EXEMPT_KIND_BODIES.contains(&body)
                && ROBE_EXEMPT_KINDS.contains(&(parts[0] / 1_000_000)));
        let robe = !robe_exempt && equipped[0].as_ref().is_some_and(|(_, robe)| *robe);
        let hands = [
            ("right", creation.right_hand, 19, 19),
            ("left", creation.left_hand, 20, 21),
        ]
        .map(|(slot, item, normal, shield)| -> FormatResult<_> {
            let asset = stock_items.resolve(item).and_then(|(base, variant)| {
                let path = model_path(base, variant, creation.race())?;
                Some((available(&package.0, Target::Plug, &path)?, base.item_kind == 60))
            });
            let plug = asset
                .map(|(asset, is_shield)| -> FormatResult<_> {
                    let column = if is_shield { shield } else { normal };
                    let Some(StockCell::I32(joint)) = stock.get(column - 1) else {
                        return Err("stock hand joint missing or invalid".into());
                    };
                    let joint = if slot == "right" && is_shield && *joint >= 2 {
                        joint - 2
                    } else {
                        *joint
                    };
                    Ok((asset, u32::try_from(joint).ok().map(JointRef::Index)))
                })
                .transpose()?;
            Ok((slot, plug))
        });
        let [right, left] = hands;
        let hands = [right?, left?];

        for face in 0..4 {
            for hair in 0..3 {
                let look_source = LookSource::Player {
                    race_class_look: Some(look_id),
                    appearance: Appearance {
                        face: Some(face),
                        hair: Some(hair),
                    },
                    form: None,
                };
                let dressed = looks
                    .dress(&catalog, look_source, &worn, &character, &skeleton)
                    .ok_or("creation look could not be dressed")?;
                for (i, slot) in SLOTS.iter().enumerate() {
                    let source = stock
                        .get(4 + i)
                        .and_then(StockCell::string_bytes)
                        .ok_or("stock looks part path missing or invalid")?;
                    let source = decode_cp949(source)?;
                    let default = match *slot {
                        "face" => appearance_part(&package.0, &source, face),
                        "hair" => appearance_part(&package.0, &source, hair),
                        _ => available(&package.0, Target::Part, &source),
                    };
                    let item = equipped
                        .get(i)
                        .and_then(|part| part.as_ref().map(|(asset, _)| asset));
                    let expected = match *slot {
                        "lower" if robe => None,
                        "upper" | "lower" | "hands" | "feet" | "hair" => item.or(default.as_ref()),
                        _ => default.as_ref(),
                    };
                    if dressed.parts.get(*slot) != expected {
                        return Err(format!(
                            "creation row {}, face {face}, hair {hair}: {slot} part differs",
                            creation.key
                        )
                        .into());
                    }
                }
                for (slot, expected) in &hands {
                    if dressed.plugs.get(*slot).map(|plug| (&plug.asset, &plug.joint))
                        != expected.as_ref().map(|(asset, joint)| (asset, joint))
                    {
                        return Err(
                            format!("creation row {}: {slot} plug or joint differs", creation.key).into(),
                        );
                    }
                }
                checked += 1;
            }
        }
    }
    Ok(checked)
}
