//! CONV-066, CONV-069 C2 (51e §4, §5.1): the weapon effects of a dressing. The character data holds the effect table
//! (51e §5.1) with every bundle the client has named but not converted, and the weapon effect each hand item's rows
//! name (`ko/weapon_effects`); a dressing converts the glows its hands draw (MAP-162: the main bundle, the tail bundle
//! and the glow descriptor) with its other files, and says for each hand item that names an effect what it draws and
//! from which files, or why it draws nothing.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use cs_formats::effect::GLOW_SUFFIX;
use cs_pack_core::{AssetId, Resolver};
use cs_viewer::dressing::{DressingResult, Hand, Origin};
use serde::Deserialize;

use crate::plugin::FormatResult;

/// The weapon effect a worn hand item's rows name (51e §4), as the dressing draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeaponEffect {
    pub hand: Hand,
    /// The equipment slot and the item number worn there.
    pub item: (u8, u32),
    /// The effect number the item's rows name: the glow 51e §4 chooses, an effect table row (51e §5.1); when 51e §4
    /// chooses none (Q-1896), the glow the dressing gives, which [`Self::nothing`] says is not 51e §4's.
    pub effect: u32,
    /// Which row names it: `item` (the base row's element effect) or `extension` (the extension row's effect).
    pub named_by: &'static str,
    /// The glow the dressing gives the hand (the profile's `weapon_visuals` rule, FXR-086, or the item's `glow_effect`
    /// when the rule gives no result), when it gives one. Whether it draws is the dressing's own finding (FXR-085,
    /// Q-1877): see [`Self::nothing`].
    pub drawn: Option<u32>,
    /// The glow descriptor drawn on the weapon plug's effect mesh (FXR-085, MAP-162), when the package has it.
    pub glow: Option<String>,
    /// The main bundle (the drawn row's, else row `effect`'s), then the tail bundle (the next row's) when the glow has
    /// one.
    pub bundles: Vec<EffectBundle>,
    /// Why the effect draws nothing, or not as its rows name it, when it does not: also a glow the dressing lists as
    /// one that cannot load (`DressingResult::unloadable_glows`, FXR-085, Q-1877).
    pub nothing: Option<String>,
}

/// One of a weapon effect's bundles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectBundle {
    /// The effect table row.
    pub row: u32,
    /// `main` or `tail` (51e §4).
    pub role: &'static str,
    /// The converted bundle, when the package has it.
    pub asset: Option<String>,
    /// The client file it converts from, when the client has it.
    pub file: Option<String>,
    /// Why it is not drawn, when it is not.
    pub missing: Option<String>,
}

#[derive(Deserialize)]
struct Rows<T> {
    #[serde(default = "Vec::new")]
    row: Vec<T>,
}

/// A row of `ko/weapon_effects` (51e §4): its glow is absent when 51e §4 chooses none (Q-1896).
#[derive(Deserialize)]
struct NamedRow {
    id: u32,
    glow: Option<u32>,
    extension: u32,
}

#[derive(Deserialize)]
struct EffectRow {
    id: u32,
    effect: Option<String>,
}

#[derive(Deserialize)]
struct ClientRow {
    effect_id: u32,
    #[serde(default)]
    bundle: String,
}

fn rows<T: for<'de> Deserialize<'de>>(package: &Path, name: &str) -> FormatResult<Vec<T>> {
    let path = package.join("tables").join(format!("{name}.toml"));
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("tables/{name}.toml: {error}").into()),
    };
    let rows: Rows<T> = toml::from_str(&text).map_err(|error| format!("tables/{name}.toml: {error}"))?;
    Ok(rows.row)
}

/// The character data's effects (CONV-066), read once per dresser.
#[derive(Debug, Default)]
pub(super) struct EffectData {
    /// The glow 51e §4 chooses (none for a staff with no fire, ice or lightning damage, Q-1896) and the extension row's
    /// effect, by hand item number (`ko/weapon_effects`).
    named: BTreeMap<u32, (Option<u32>, u32)>,
    /// The effect table's rows (51e §5.1) and the asset each names, if any.
    rows: BTreeMap<u32, Option<String>>,
    /// The bundle file each row of the client's effect table names (`ko/fx`), as it names it.
    files: BTreeMap<u32, String>,
}

impl EffectData {
    /// The effects of the character data package `package`.
    pub(super) fn read(package: &Path) -> FormatResult<Self> {
        Ok(Self {
            named: rows::<NamedRow>(package, crate::raw_table::WEAPON_EFFECTS)?
                .into_iter()
                .map(|row| (row.id, (row.glow, row.extension)))
                .collect(),
            rows: rows::<EffectRow>(package, crate::effects_table::KIND)?
                .into_iter()
                .map(|row| (row.id, row.effect))
                .collect(),
            files: rows::<ClientRow>(package, "ko/fx")?
                .into_iter()
                .map(|row| (row.effect_id, row.bundle))
                .collect(),
        })
    }

    /// The glow row `id` names (MAP-162), if it names one.
    fn glow(&self, id: u32) -> Option<&str> {
        self.rows
            .get(&id)?
            .as_deref()
            .filter(|asset| asset.ends_with(GLOW_SUFFIX))
    }

    /// The bundle file row `row` of the client's effect table names, if any.
    fn file(&self, row: u32) -> Option<&str> {
        self.files
            .get(&row)
            .map(|file| file.trim_end_matches(' '))
            .filter(|file| !file.is_empty())
    }

    /// The glows the hands of `result` draw (their effect table rows) whose descriptor the package lacks (`has`): a
    /// dressing converts them with its other files.
    pub(super) fn glows_to_convert(
        &self,
        result: &DressingResult,
        has: impl Fn(&str) -> bool,
    ) -> BTreeSet<u32> {
        result
            .visuals
            .iter()
            .filter_map(|visual| visual.glow_effect)
            .filter(|&id| self.glow(id).is_some_and(|asset| !has(asset)))
            .collect()
    }

    /// The weapon effect of each hand of `result` whose worn item names one (51e §4), with the package's assets
    /// (`resolver`), the client file each converts from (`source`, by asset ID) and whether the client holds a file
    /// (`holds`, by the path the effect table gives).
    pub(super) fn weapon_effects(
        &self,
        result: &DressingResult,
        resolver: &Resolver,
        source: impl Fn(&str) -> Option<String>,
        holds: impl Fn(&str) -> bool,
    ) -> Vec<WeaponEffect> {
        let has = |asset: &str| {
            asset
                .parse::<AssetId>()
                .is_ok_and(|id| resolver.get(&id).is_some())
        };
        let mut effects = Vec::new();
        for visual in &result.visuals {
            let Origin::Item { slot, item } = visual.origin else {
                continue;
            };
            let drawn = visual.glow_effect;
            // FXR-085 (Q-1877): the dressing's own finding that the hand's glow cannot load, and why.
            let unloadable = result
                .unloadable_glows
                .iter()
                .find(|glow| glow.hand == visual.hand && Some(glow.glow_effect) == drawn)
                .map(|glow| {
                    format!(
                        "glow {} cannot load ({}: {}), so the plug draws without it",
                        glow.glow_effect, glow.asset, glow.reason
                    )
                });
            let (chosen, extension) = match (self.named.get(&item), drawn) {
                (Some(&(glow, extension)), _) => (glow, extension),
                (None, Some(drawn)) => (Some(drawn), drawn),
                (None, None) => continue,
            };
            // 51e §4 (Q-1896): a staff with no fire, ice or lightning damage names no glow; when the dressing gives
            // none either, the hand has no weapon effect to list, else the glow it gives is listed as not 51e §4's.
            let Some(effect) = chosen.or(drawn) else {
                continue;
            };
            let bundle =
                |row: u32, role: &'static str, asset: Option<String>, missing: Option<String>| EffectBundle {
                    row,
                    role,
                    file: asset
                        .as_deref()
                        .and_then(&source)
                        .or_else(|| self.file(row).filter(|file| holds(file)).map(str::to_owned)),
                    asset,
                    missing,
                };
            let mut weapon = WeaponEffect {
                hand: visual.hand,
                item: (slot, item),
                effect,
                named_by: if effect == extension { "extension" } else { "item" },
                drawn,
                glow: None,
                bundles: Vec::new(),
                nothing: None,
            };
            match drawn.and_then(|id| Some((id, self.glow(id)?))) {
                Some((id, glow)) if has(glow) => {
                    let descriptor = glow
                        .parse::<AssetId>()
                        .ok()
                        .and_then(|asset| resolver.read(&asset).ok())
                        .and_then(|bytes| cs_formats::effect::glow::parse(glow, &bytes).ok());
                    weapon.glow = Some(glow.to_owned());
                    if let Some(descriptor) = descriptor {
                        weapon
                            .bundles
                            .push(bundle(id, "main", Some(descriptor.effect.clone()), None));
                        let tail = id.saturating_add(1);
                        let carried = descriptor
                            .tail
                            .effect
                            .clone()
                            .filter(|_| descriptor.tail.count > 0);
                        let missing = carried.is_none().then(|| self.why_not(tail, None, &holds));
                        weapon.bundles.push(bundle(tail, "tail", carried, missing));
                    }
                    let mut why: Vec<String> = plug_without_mesh(resolver, visual.plug.as_ref())
                        .into_iter()
                        .chain(unloadable)
                        .collect();
                    // The dresser runs the profile's weapon_visuals rule (FXR-086), or the item's columns when the rule
                    // gives no result (ARCH-052); a glow other than 51e §4's is listed.
                    if chosen.is_none() {
                        why.push(format!(
                            "51e §4 chooses no glow (no fire, ice or lightning damage); the dressing gives glow {id}"
                        ));
                    } else if id != effect {
                        why.push(format!(
                            "51e §4 chooses glow {effect} from the {} row; the dressing gives glow {id}",
                            weapon.named_by
                        ));
                    }
                    weapon.nothing = (!why.is_empty()).then(|| why.join("; "));
                }
                Some((id, _)) => {
                    weapon.bundles.push(bundle(id, "main", None, None));
                    weapon.nothing = Some(unloadable.unwrap_or_else(|| {
                        format!("glow {id} did not convert, so nothing is drawn; see the report")
                    }));
                }
                None => {
                    let why = self.why_not(effect, Some(weapon.named_by), &holds);
                    weapon
                        .bundles
                        .push(bundle(effect, "main", None, Some(why.clone())));
                    weapon.nothing = Some(match unloadable {
                        Some(glow) => format!("{why}: {glow}"),
                        None => format!("{why}, so nothing is drawn"),
                    });
                }
            }
            effects.push(weapon);
        }
        effects
    }

    /// Why row `row`'s bundle is not drawn: the table lacks the row, the row names no bundle, the client lacks its file,
    /// or (for a main bundle, `named_by` the row that names it) the dressing gives the hand no glow (FXR-086), or the
    /// row names no glow because its bundle does not read or its first part is no billboard
    /// (51e §4, MAP-162).
    fn why_not(&self, row: u32, named_by: Option<&str>, holds: impl Fn(&str) -> bool) -> String {
        let main = named_by.is_some();
        let Some(asset) = self.rows.get(&row) else {
            return format!("the effect table has no row {row}");
        };
        match (self.file(row), asset) {
            (None, _) => format!("effect row {row} names no bundle"),
            (Some(file), _) if !holds(file) => format!("the client has no {file} (effect row {row})"),
            (Some(_), Some(asset)) if main && asset.ends_with(GLOW_SUFFIX) => {
                format!("the dressing gives the hand no glow {row} (FXR-086)")
            }
            (Some(file), _) if main => format!(
                "effect row {row} names no glow: its bundle {file} does not read as one whose first part is a \
                 billboard (51e §4, MAP-162; the character data's report says why)"
            ),
            (Some(file), _) => format!("{file} (effect row {row}) did not convert"),
        }
    }
}

/// Why a glow on the hand's plug `plug` draws nothing: no plug, or a plug without an effect mesh (51b §5.4).
fn plug_without_mesh(resolver: &Resolver, plug: Option<&AssetId>) -> Option<String> {
    let Some(plug) = plug else {
        return Some("the hand shows no plug, so the glow draws nothing".to_owned());
    };
    let descriptor = resolver
        .read(plug)
        .ok()
        .and_then(|bytes| cs_formats::character::plug::parse(&bytes).ok());
    match descriptor {
        Some(descriptor) if descriptor.effect_mesh.is_none() => Some(format!(
            "the plug {plug} has no effect mesh (51b §5.4), so the glow draws nothing"
        )),
        _ => None,
    }
}
