//! CONV-066: a look dressed as ENG-165's dressed subject. The dressing reads a folder package that holds the
//! source's character data (its tables whole, the bodies) and each chosen item's assets, converted on demand as
//! CONV-056's previews convert theirs: only the files the dressing names that the package lacks.
//!
//! [`Dresser`] does it with the engine's shared dresser ([`cs_viewer::dress`]), which needs no GPU: it dresses the
//! look with the package it has, converts the client files of the parts, plugs and effect plugs the dressing names
//! but the package lacks into a new folder that holds the earlier package and them, and dresses the look again with
//! that package. The Character tab runs it on its worker ([`DressWorker`]), never on the window's thread (CONV-050);
//! `cs-convert character` and the tests run it directly. ENG-166's `.glb` writer takes the same dressing.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use cs_engine::assets::{RuntimeProfile, ScriptedWeaponVisuals, WEAPON_VISUALS};
use cs_pack::ProgressSink;
use cs_pack_core::{AssetId, Resolver, Role};
use cs_profile::engine::entities::{WeaponKind, weapon_kinds};
use cs_profile::engine::items::{Emissive, EmissiveMode};
use cs_render::wgpu;
use cs_script::ScriptHost;
use cs_viewer::{
    Dressing, ExportPackage, ViewportConfig, ViewportError,
    dressing::{ClipSlot, DressingResult, DressingTables, Origin},
    package::{OpenedPackage, PackageOrigin},
};
use cs_world::effects::glow::WeaponVisuals;
use cs_world::items::outfit::{Outfit, OutfitHand};

use ko_formats::tables::items::VARIANT_DIVISOR;

use super::{
    CharacterData, CharacterModel, Look, LookError, SkeletalPlug, WeaponEffect, effects::EffectData,
};
use crate::{
    asset::{Target, with_extension},
    cli::pack::Warnings,
    index::ClientIndex,
    plugin::Registry,
    profile::skill_tables::STANCE_IDLE,
    sharing::{Gate, Sharing, limit_beside_preview},
    studio::preview,
};

/// The dressing of a look's choices (ENG-165): its looks row by the body's (race, class) (GST-111), its face and hair
/// numbers and its items by equipment slot ID (ITM-030). The clip stays unset: see [`Dressed::dressing`].
pub fn dressing_of(model: &CharacterModel, look: &Look) -> Result<Dressing, LookError> {
    let looks = model
        .looks_of(look.race, look.class)
        .ok_or_else(|| LookError::Source(super::model::no_looks_row(look.race, look.class)))?;
    let mut dressing = Dressing::new(looks);
    dressing.face = Some(u32::from(look.face));
    dressing.hair = Some(u32::from(look.hair));
    for equip in &look.equip {
        let slot = model
            .slot(&equip.slot)
            .ok_or_else(|| LookError::UnknownSlot(equip.slot.clone()))?;
        dressing.equipment.push((slot.id, equip.item));
    }
    Ok(dressing)
}

/// 51b §8.1's reversed-item glow (ITM-087) band: how the emissive light moves (a pulse or steady) and whether the
/// texture stage doubles it (2x).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlowBand {
    /// g ≤ 4 (0 included): a pulse, `modulate`.
    Pulse1x,
    /// 5 ≤ g ≤ 10: steady, `modulate`.
    Steady1x,
    /// 11 ≤ g ≤ 20: a pulse, `modulate2x`.
    Pulse2x,
    /// g ≥ 21: steady, `modulate2x`.
    Steady2x,
}

impl GlowBand {
    /// The band of the `items.emissive` row the dresser chose.
    pub fn of(emissive: Emissive) -> Self {
        match (emissive.mode, emissive.brighten) {
            (EmissiveMode::Pulse, false) => Self::Pulse1x,
            (EmissiveMode::Steady, false) => Self::Steady1x,
            (EmissiveMode::Pulse, true) => Self::Pulse2x,
            (EmissiveMode::Steady, true) => Self::Steady2x,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pulse1x => "pulse 1x",
            Self::Steady1x => "steady 1x",
            Self::Pulse2x => "pulse 2x",
            Self::Steady2x => "steady 2x",
        }
    }
}

/// A worn part's or hand plug's reversed-item glow (51b §8.1, ITM-087), as the dresser chose it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glow {
    /// The part slot (`upper`, `lower`, ...), or the plug slot (`right`, `left`) of a hand plug.
    pub slot: String,
    /// Whether `slot` is a plug slot.
    pub plug: bool,
    /// The equipment slot and the item number worn there that gave it.
    pub item: Option<(u8, u32)>,
    pub band: GlowBand,
}

/// The glows of a dressed outfit: each worn part's, then each hand plug's.
fn glows(outfit: &Outfit, dressing: &Dressing, result: &DressingResult) -> Vec<Glow> {
    let worn = |slot: u8| {
        dressing
            .equipment
            .iter()
            .rev()
            .find(|(id, _)| *id == slot)
            .map(|(id, item)| (*id, *item))
    };
    let parts = outfit.worn_parts.iter().filter_map(|(slot, part)| {
        Some(Glow {
            slot: slot.clone(),
            plug: false,
            item: worn(part.slot),
            band: GlowBand::of(part.emissive?),
        })
    });
    let plugs = outfit.plugs.iter().filter_map(|(slot, plug)| {
        let item = result.plug(slot).and_then(|chosen| match chosen.origin {
            Origin::Item { slot, item } => Some((slot, item)),
            _ => None,
        });
        Some(Glow {
            slot: slot.clone(),
            plug: true,
            item,
            band: GlowBand::of(plug.emissive?),
        })
    });
    parts.chain(plugs).collect()
}

/// CONV-070 (51b §5.6): an item of the look that loads a skeletal plug the client has no file for, which the dressing
/// leaves out: its hand draws nothing, as in the stock client. One with its file is dressed (CHR-035).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkeletalSlot {
    /// The equipment slot.
    pub slot: u8,
    /// The item number worn.
    pub item: u32,
    pub plug: SkeletalPlug,
}

impl SkeletalSlot {
    /// Why the slot shows nothing.
    pub fn reason(&self) -> String {
        self.plug.reason(self.item).unwrap_or_default()
    }
}

/// The dressing without the items that load a skeletal plug the client has no file for (`skeletal`, by item number:
/// base rows and their variants that override the model, Q-1873), and those items.
fn without_skeletal(
    dressing: &Dressing,
    skeletal: &BTreeMap<u32, SkeletalPlug>,
) -> (Dressing, Vec<SkeletalSlot>) {
    let mut kept = dressing.clone();
    let mut left = Vec::new();
    kept.equipment.retain(|&(slot, item)| {
        let base = item - item % VARIANT_DIVISOR;
        match super::model::skeletal_of(skeletal, item, base).filter(|plug| plug.plug.is_none()) {
            Some(plug) => {
                left.push(SkeletalSlot {
                    slot,
                    item,
                    plug: plug.clone(),
                });
                false
            }
            None => true,
        }
    });
    (kept, left)
}

/// Why a look did not dress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DressError {
    /// The source cannot dress the look: the package lacks its looks row or the row's character (ENG-165's
    /// `ViewportError::Missing`). `cs-convert character` exits 2 (CONV-068, Q-1859).
    Undressable(String),
    /// Converting, opening or reading failed, or the dressing was cancelled. `cs-convert character` exits 1.
    Failed(String),
}

impl std::fmt::Display for DressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Undressable(why) | Self::Failed(why) => f.write_str(why),
        }
    }
}

impl From<String> for DressError {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

/// A dressed look, as the tab shows it and the export writes it.
pub struct Dressed {
    /// The dressing, with the clip slot to show: the one asked for, else the weapon's stance (see
    /// [`Dressed::stance`]).
    pub dressing: Dressing,
    /// The folder package it was dressed with: the character data's dressing view (see [`DressBase`]), which takes
    /// the items' assets as they are converted.
    pub package: PathBuf,
    /// That package for a viewport, when it is not the package dressed with before: the dresser's first dressing, or
    /// one that added assets (see [`Dressed::replaces`]).
    pub config: Option<Box<ViewportConfig>>,
    /// Whether [`Dressed::config`] is the package dressed with before with assets added, so that a viewport showing
    /// it takes the new package in place (`Viewport::replace_package`) rather than starting afresh.
    pub replaces: bool,
    /// What the dressing used and why a slot shows nothing (ENG-165).
    pub result: DressingResult,
    /// The reversed-item glows of the worn parts and hand plugs (51b §8.1, ITM-087).
    pub glows: Vec<Glow>,
    /// The weapon effects the hand items' rows name (51e §4): what each draws and from which files, or why nothing.
    pub effects: Vec<WeaponEffect>,
    /// CONV-070 (51b §5.6): the look's items that load a skeletal plug the client has no file for, left out of the
    /// dressing, with why.
    pub skeletal: Vec<SkeletalSlot>,
    /// The clip slots the body has.
    pub clip_slots: Vec<ClipSlot>,
    /// The weapon's stance idle A (51b §8.2) as a clip slot, when the body has it.
    pub stance: Option<String>,
    /// The client file each asset of the result was converted from, by asset ID, where the client has one.
    pub sources: BTreeMap<String, String>,
    /// The client files converted on demand for this dressing (none when the package had every asset).
    pub converted: Vec<String>,
    /// That conversion's report lines, then [`Dressed::warnings`].
    pub report: Vec<String>,
    /// The warnings of the package's build and its profile's load (ENG-164), as `warning: <message>`, that matter to
    /// a character, which draws no text: a missing string is not one of them. None is printed.
    pub warnings: Vec<String>,
    /// The package it was dressed with, as ENG-166's export reads it: the tab and `cs-convert character` export the
    /// same look from the same package, so their bytes are the same.
    pub export: ExportPackage,
}

/// A package opened for dressing: its folder, resolver, runtime profile and dressing tables.
#[derive(Clone)]
struct Opened {
    package: PathBuf,
    resolver: Arc<Resolver>,
    profile: Arc<RuntimeProfile>,
    tables: Arc<DressingTables>,
}

impl Opened {
    /// Opens the folder package `package` for dressing, its load's warnings (ENG-164) added to `warnings`.
    fn open(package: &Path, warnings: &mut Vec<String>) -> Result<Self, String> {
        let config = preview::open_package(package, warnings)?;
        let resolver = Arc::clone(&config.package.resolver);
        let profile = config
            .profile
            .ok_or_else(|| "the package's profile did not load".to_owned())?;
        let tables = DressingTables::open(&resolver, &profile)
            .map_err(|error| format!("the package's looks and item tables do not open: {error}"))?;
        Ok(Self {
            package: package.to_owned(),
            resolver,
            profile: Arc::new(profile),
            tables: Arc::new(tables),
        })
    }

    /// The package for a viewport, with the profile already loaded.
    fn config(&self) -> Result<ViewportConfig, String> {
        let package = OpenedPackage {
            origin: PackageOrigin::Folder(self.package.clone()),
            resolver: Arc::clone(&self.resolver),
        };
        let mut config = ViewportConfig::new(package, wgpu::TextureFormat::Rgba8UnormSrgb)
            .map_err(|error| format!("The viewport settings do not load: {error}"))?;
        config.profile = Some((*self.profile).clone());
        Ok(config)
    }

    fn dress(&self, dressing: &Dressing) -> Result<cs_viewer::dressing::Dressed, DressError> {
        cs_viewer::dress(&self.resolver, &self.profile, &self.tables, dressing).map_err(|error| {
            let why = format!("the look does not dress: {error}");
            match error {
                ViewportError::Missing(_) => DressError::Undressable(why),
                _ => DressError::Failed(why),
            }
        })
    }

    fn has(&self, asset: &AssetId) -> bool {
        self.resolver.get(asset).is_some()
    }

    /// This package with the assets of the folder package `items` that it lacks, compiled alone, without compiling
    /// this package again; the resolver, profile and tables are shared. `None` when `items` does not compile alone
    /// (its load's warnings are added to `warnings` either way).
    fn with_items(&self, items: &Path, warnings: &mut Vec<String>) -> Option<Self> {
        let sink = Arc::new(Warnings::default());
        let compiled = cs_pack::load_folder_with(
            items,
            None,
            &cs_pack::cs_pack_core::Limits::default(),
            &cs_viewer::package::supported_formats(),
            Some(Arc::clone(&sink) as Arc<dyn ProgressSink>),
        );
        warnings.extend(sink.take());
        let compiled = compiled.ok()?;
        let supported = cs_viewer::package::supported_formats();
        let mut added: Option<Resolver> = None;
        for asset in compiled.assets_for(Role::Both) {
            let entry = asset.entry();
            let view = added.as_ref().unwrap_or(&self.resolver);
            if view.get(&entry.id).is_some() {
                continue;
            }
            let bytes = compiled.read(&entry.id).ok()?;
            added = Some(view.with_asset(entry.clone(), bytes, &supported)?.ok()?);
        }
        Some(Self {
            resolver: added.map_or_else(|| Arc::clone(&self.resolver), Arc::new),
            ..self.clone()
        })
    }
}

/// The warnings of a package's load (ENG-164) that matter to a dressed character, which draws no text: all but a
/// missing string.
fn noted_warnings(warnings: Vec<String>) -> Vec<String> {
    warnings
        .into_iter()
        .filter(|warning| !warning.contains(": missing string "))
        .collect()
}

/// CONV-066: the character data opened for dressing, once per data. The character data package holds its tables
/// whole (see [`super::data`]); its dressing view is a folder of links to every file but the stock profile's raw
/// tables (KOP-010's `ko/` tables, the bulk of its bytes), which neither the dresser, the viewport nor the export
/// reads. The view is compiled once; each dressing then compiles only the items' assets it converts and adds them
/// (see [`Dresser`]). The Character tab's data worker opens it with the data, so that the first dressing need not.
pub struct DressBase {
    opened: Opened,
    /// The warnings opening it gave (ENG-164), for the first dressing's report.
    warnings: Vec<String>,
}

impl std::fmt::Debug for DressBase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DressBase")
            .field("package", &self.opened.package)
            .field("warnings", &self.warnings.len())
            .finish_non_exhaustive()
    }
}

impl DressBase {
    /// Makes the dressing view of the character data package `data` in a new folder under `root` and opens it. The
    /// dresser that takes it removes the older folders there.
    pub fn open(data: &Path, root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|error| format!("cannot make {}: {error}", root.display()))?;
        let folder = tempfile::Builder::new()
            .prefix("view-")
            .tempdir_in(root)
            .map_err(|error| format!("cannot make a folder in {}: {error}", root.display()))?
            .keep();
        let package = folder.join(crate::writer::PACKAGE_NAME);
        link_tree(data, &package, &raw_tables())
            .map_err(|error| format!("cannot make the dressing view of {}: {error}", data.display()))?;
        let mut warnings = Vec::new();
        let opened = Opened::open(&package, &mut warnings)?;
        Ok(Self { opened, warnings })
    }

    /// The view's folder package.
    pub fn package(&self) -> &Path {
        &self.opened.package
    }

    /// MAP-162 (Q-1883, T-CONV-14): the profile's `weapon_visuals` rule (FXR-086) run over the item numbers `numbers`
    /// with the engine's own item views and script host, as the dresser runs it, saying for which items it failed.
    /// Numbers that resolve to no item are skipped.
    pub fn weapon_visuals_run(&self, numbers: impl IntoIterator<Item = u32>) -> RuleRun {
        let host = self.opened.profile.rules.as_ref();
        let rule = ScriptedWeaponVisuals::bind(host);
        let items = self.opened.tables.items();
        let mut run = RuleRun {
            scripted: rule.is_some(),
            ..RuleRun::default()
        };
        for number in numbers {
            let Some(item) = items.resolve(number) else {
                continue;
            };
            run.items += 1;
            let (Some(rule), Some(host)) = (rule.as_ref(), host) else {
                continue;
            };
            let disabled =
                |host: &Mutex<ScriptHost>| host.lock().map_or(true, |host| host.is_disabled(WEAPON_VISUALS));
            if disabled(host) {
                run.not_run.push(number);
                continue;
            }
            // ARCH-052: a call the host could not use leaves a failure counted (a success clears it); a result the
            // engine cannot map comes back as none. Either way the dresser takes the item's columns.
            let visuals = rule.weapon_visuals(item);
            let failed = host
                .lock()
                .map_or(true, |host| host.consecutive_failures(WEAPON_VISUALS) > 0);
            match visuals {
                Some(visuals) if !failed => {
                    if visuals != WeaponVisuals::default() {
                        run.visuals.insert(number, visuals);
                    }
                }
                _ => run.failed.push(number),
            }
        }
        run
    }
}

/// What [`DressBase::weapon_visuals_run`] found (MAP-162, T-CONV-14).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleRun {
    /// Whether the profile scripts `weapon_visuals`; without a script nothing runs and the items' columns are used.
    pub scripted: bool,
    /// How many item numbers resolved to an item.
    pub items: usize,
    /// The items on which the rule failed (ARCH-052: they take their own columns), in the order run.
    pub failed: Vec<u32>,
    /// The items left after the host disabled the rule for failing too often in a row (ARCH-052).
    pub not_run: Vec<u32>,
    /// The rule's result for each item it gave anything for.
    pub visuals: BTreeMap<u32, WeaponVisuals>,
}

/// The folder, inside a package, of the stock profile's raw tables (KOP-010), as the package holds their sources.
pub(super) fn raw_tables() -> PathBuf {
    let id = cs_profile::compiled_table_id(&format!("{}/x", crate::raw_table::NAMESPACE));
    Path::new(&id).parent().map(Path::to_owned).unwrap_or_default()
}

/// The client's files by the stem of the asset IDs they convert to (CONV-020): an asset's client file is the one of
/// its stem whose extension converts to the asset's.
struct ClientFiles {
    by_stem: BTreeMap<String, Vec<String>>,
    index: ClientIndex,
}

/// The stock extensions each target converts from, for the assets a dressing names.
const SOURCES: [(Target, &[&str]); 9] = [
    (Target::Part, &["n3cpart"]),
    (Target::SkeletalPlug, &["n3chrplug"]),
    (Target::Plug, &["n3cplug", "n3cplug_cloak"]),
    (Target::EffectPlug, &["n3fxplug"]),
    (Target::Effect, &["fxb"]),
    (Target::Character, &["n3chr"]),
    (Target::Skeleton, &["n3joint"]),
    (Target::Timeline, &["n3joint"]),
    (Target::Clips, &["n3anim"]),
];

impl ClientFiles {
    fn read(client: &Path) -> Result<Self, String> {
        let index = ClientIndex::build(client)
            .map_err(|error| format!("cannot read the client folder {}: {error}", client.display()))?;
        let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in index.files() {
            let key = file.key();
            if let Ok(id) = with_extension(key, "x")
                && let Some(stem) = id.as_str().strip_suffix(".x")
            {
                files.entry(stem.to_owned()).or_default().push(key.to_owned());
            }
        }
        Ok(Self {
            by_stem: files,
            index,
        })
    }

    /// Whether the client holds the file `path` names (as a table names it: any case, either separator).
    fn holds(&self, path: &str) -> bool {
        self.index.lookup(path).is_some()
    }

    /// The client file `asset` converts from, if the client has it.
    fn source(&self, asset: &str) -> Option<&str> {
        SOURCES.iter().find_map(|(target, extensions)| {
            let stem = asset.strip_suffix(&format!(".{}", target.extension()))?;
            self.by_stem.get(stem)?.iter().map(String::as_str).find(|key| {
                key.rsplit_once('.')
                    .is_some_and(|(_, extension)| extensions.contains(&extension))
            })
        })
    }
}

/// Every asset a dressing result names: its parts, plugs and effect plugs.
fn named(result: &DressingResult) -> impl Iterator<Item = &AssetId> {
    result
        .parts
        .iter()
        .map(|part| &part.asset)
        .chain(result.plugs.iter().map(|plug| &plug.asset))
        .chain(result.effects.iter().map(|effect| &effect.asset))
}

/// The weapon kind a player's hands give (ENT-056, cs-world's rule): the first of the profile's weapon kinds whose
/// right and left lists hold the hands' item kinds (an empty list: an empty hand; no list: any) and whose least
/// weight the right hand's item reaches; else `none`.
fn weapon_kind<'a>(kinds: &'a [WeaponKind], right: &OutfitHand, left: &OutfitHand) -> &'a str {
    let fits = |classes: Option<&[u16]>, item: Option<u16>| {
        classes.is_none_or(|classes| item.map_or(classes.is_empty(), |kind| classes.contains(&kind)))
    };
    kinds
        .iter()
        .find(|kind| {
            fits(kind.right.as_deref(), right.kind)
                && fits(kind.left.as_deref(), left.kind)
                && kind
                    .min_weight
                    .is_none_or(|least| right.weight.is_some_and(|weight| weight >= least))
        })
        .map_or("none", |kind| kind.name.as_str())
}

/// The weapon's stance idle A (51b §8.2) among `slots`: the converter binds it as `stance_idle` for each weapon kind.
fn stance(profile: &RuntimeProfile, outfit: &Outfit, slots: &[ClipSlot]) -> Option<String> {
    let kinds = weapon_kinds(&profile.profile);
    let name = format!(
        "{STANCE_IDLE}_{}_0",
        weapon_kind(&kinds, &outfit.right, &outfit.left)
    );
    slots.iter().any(|slot| slot.name == name).then_some(name)
}

/// Dresses looks for one source's character data, converting the items' assets as they are first needed. It opens
/// the data's dressing view once ([`DressBase`]); a dressing that needs assets the package lacks converts their client
/// files alone, compiles them alone and adds them to the package it holds, which the next dressings share, so that
/// neither the data's tables nor the package compile again (CONV-066).
pub struct Dresser {
    /// The character data's folder package (see [`super::data`]).
    data: PathBuf,
    /// The client folder it was converted from.
    client: PathBuf,
    /// Where the dressing view and the folders of items' assets go.
    root: PathBuf,
    files: Option<ClientFiles>,
    /// CONV-070 (51b §5.6): the data's skeletal-plug items, by item number, read at the first dressing.
    skeletal: Option<BTreeMap<u32, SkeletalPlug>>,
    /// The data's effect table and the effects its hand items name (51e §4, §5.1), read at the first dressing.
    effects: Option<EffectData>,
    /// The dressing view opened already, if any, taken at the first dressing.
    base: Option<Arc<DressBase>>,
    current: Option<Opened>,
}

impl Dresser {
    /// A dresser of the character data package `data` of the client folder `client`, whose folders go under `root`.
    pub fn new(data: PathBuf, client: PathBuf, root: PathBuf) -> Self {
        Self {
            data,
            client,
            root,
            files: None,
            skeletal: None,
            effects: None,
            base: None,
            current: None,
        }
    }

    /// A dresser of the tab's character data, whose folders go beside it ([`dress_dir`]), starting from its dressing
    /// view when the data worker opened it.
    pub fn of(data: &CharacterData) -> Self {
        let mut dresser = Self::new(data.package.clone(), data.source.path.clone(), dress_dir(data));
        dresser.base.clone_from(&data.dressing);
        dresser
    }

    /// Dresses `dressing`, converting first what it needs that the package lacks. A dressing without a clip shows
    /// the weapon's stance when `stance_default` is set (CONV-066), else the rest pose. An item that loads a skeletal
    /// plug the client has no file for (51b §5.6) is left out, with why ([`Dressed::skeletal`]).
    pub fn dress(
        &mut self,
        registry: &Registry,
        dressing: &Dressing,
        stance_default: bool,
        sharing: Sharing,
    ) -> Result<Dressed, DressError> {
        if self.skeletal.is_none() {
            let read = super::model::skeletal_plugs(&self.data)
                .map_err(|error| format!("the character data's skeletal plugs do not read: {error}"))?;
            self.skeletal = Some(read);
        }
        if self.effects.is_none() {
            let read = EffectData::read(&self.data)
                .map_err(|error| format!("the character data's effects do not read: {error}"))?;
            self.effects = Some(read);
        }
        let (dressing, skeletal) = without_skeletal(dressing, self.skeletal.as_ref().expect("read above"));
        let dressing = &dressing;
        let mut changed = false;
        let mut replaces = false;
        let mut warnings = Vec::new();
        if self.current.is_none() {
            let base = match self.base.take() {
                Some(base) => base,
                None => Arc::new(DressBase::open(&self.data, &self.root)?),
            };
            warnings.extend(base.warnings.iter().cloned());
            if let Some(folder) = base.opened.package.parent() {
                clear_older(&self.root, folder);
            }
            self.current = Some(base.opened.clone());
            changed = true;
        }
        let mut first = self.opened()?.dress(dressing)?;
        if self.files.is_none() {
            self.files = Some(ClientFiles::read(&self.client)?);
        }
        let files = self.files.as_ref().expect("read above");
        let opened = self.opened()?;
        let missing: BTreeSet<String> = named(&first.result)
            .filter(|asset| !opened.has(asset))
            .filter_map(|asset| files.source(asset.as_str()).map(str::to_owned))
            .collect();
        // 51e §4 (MAP-162): the glows the hands draw convert with their bundles, with the other files.
        let glows = self
            .effects
            .as_ref()
            .expect("read above")
            .glows_to_convert(&first.result, |asset| {
                asset.parse().is_ok_and(|id: AssetId| opened.has(&id))
            });
        let mut report = Vec::new();
        if !missing.is_empty() || !glows.is_empty() {
            let cancel = sharing.cancel.clone();
            let (items, lines) = self.convert(registry, &missing, &glows, sharing)?;
            report = lines;
            let folder = items.parent().unwrap_or(&items).to_owned();
            if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                let _ = fs::remove_dir_all(&folder);
                return Err(DressError::Failed(CANCELLED.into()));
            }
            let opened = self.opened()?;
            let added = if items.is_dir() {
                let added = opened.with_items(&items, &mut warnings);
                merge(&items, &opened.package).map_err(|error| {
                    format!("cannot add the items' assets to the dressing's package: {error}")
                })?;
                match added {
                    Some(added) => added,
                    // Assets that do not compile alone: the whole package compiles again, with them.
                    None => Opened::open(&opened.package, &mut warnings)?,
                }
            } else {
                opened.clone()
            };
            let _ = fs::remove_dir_all(&folder);
            replaces = !changed;
            changed = true;
            self.current = Some(added);
            first = self.opened()?.dress(dressing)?;
        }
        let opened = self.opened()?;
        let stance = stance(&opened.profile, &first.outfit, &first.clip_slots);
        let mut dressing = dressing.clone();
        if dressing.clip.is_none() && stance_default {
            dressing.clip.clone_from(&stance);
        }
        let files = self.files.as_ref().expect("read above");
        let sources = named(&first.result)
            .filter_map(|asset| {
                files
                    .source(asset.as_str())
                    .map(|source| (asset.to_string(), source.to_owned()))
            })
            .collect();
        let config = if changed {
            Some(Box::new(opened.config()?))
        } else {
            None
        };
        let warnings = noted_warnings(warnings);
        report.extend(warnings.iter().cloned());
        let effects = self.effects.as_ref().expect("read above").weapon_effects(
            &first.result,
            &opened.resolver,
            |asset| files.source(asset).map(str::to_owned),
            |path| files.holds(path),
        );
        // The glows' bundle files count among the files converted.
        let mut converted = missing;
        converted.extend(
            effects
                .iter()
                .filter(|effect| effect.drawn.is_some_and(|id| glows.contains(&id)))
                .flat_map(|effect| &effect.bundles)
                .filter_map(|bundle| bundle.file.clone()),
        );
        let glows = self::glows(&first.outfit, &dressing, &first.result);
        Ok(Dressed {
            dressing,
            package: opened.package.clone(),
            config,
            replaces,
            glows,
            effects,
            skeletal,
            result: first.result,
            clip_slots: first.clip_slots,
            stance,
            sources,
            converted: converted.into_iter().collect(),
            report,
            warnings,
            export: ExportPackage {
                resolver: Arc::clone(&opened.resolver),
                profile: Arc::clone(&opened.profile),
                tables: Some(Arc::clone(&opened.tables)),
            },
        })
    }

    fn opened(&self) -> Result<&Opened, String> {
        self.current
            .as_ref()
            .ok_or_else(|| "no package is open".to_owned())
    }

    /// Converts the client files `entries` (with what they refer to) and the weapon glows `glows` (their bundles and
    /// descriptors, MAP-162) into a new folder, their own files only (no tables or profile). Returns the folder package
    /// they were written to and the conversion's report lines.
    fn convert(
        &self,
        registry: &Registry,
        entries: &BTreeSet<String>,
        glows: &BTreeSet<u32>,
        sharing: Sharing,
    ) -> Result<(PathBuf, Vec<String>), String> {
        fs::create_dir_all(&self.root)
            .map_err(|error| format!("cannot make {}: {error}", self.root.display()))?;
        let folder = tempfile::Builder::new()
            .prefix("dress-")
            .tempdir_in(&self.root)
            .map_err(|error| format!("cannot make a folder in {}: {error}", self.root.display()))?
            .keep();
        let args: Vec<std::ffi::OsString> = vec![
            "cs-convert".into(),
            "convert".into(),
            "--client".into(),
            self.client.clone().into(),
            "--out".into(),
            folder.clone().into(),
        ];
        let scope = crate::pipeline::Scope {
            entries: entries.clone(),
            hud: false,
            context: Vec::new(),
            files_only: true,
            front: false,
            glows: glows.clone(),
        };
        let result = crate::cli::convert_scoped(registry, args, Some(scope), sharing);
        let mut report = preview::report_lines(&folder.join("report.json"));
        if let Err((_, error)) = result {
            report.push(error.to_string());
        }
        Ok((folder.join(crate::writer::PACKAGE_NAME), report))
    }
}

/// Removes the folders in `root` made before the folder `keep`: earlier dressing views and folders a stopped
/// dressing left. A newer one is another dresser's.
fn clear_older(root: &Path, keep: &Path) {
    let made = |path: &Path| fs::metadata(path).and_then(|meta| meta.modified()).ok();
    let (Some(kept), Ok(entries)) = (made(keep), fs::read_dir(root)) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path != keep && made(&path).is_some_and(|time| time < kept) {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

/// What a cancelled dressing answers.
const CANCELLED: &str = "cancelled";

/// Links (or, across devices, copies) every file of `from` into the new folder `to`, but those in the folder `except`
/// (relative to `from`).
fn link_tree(from: &Path, to: &Path, except: &Path) -> io::Result<()> {
    fn walk(from: &Path, to: &Path, at: &Path, except: &Path) -> io::Result<()> {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let relative = at.join(entry.file_name());
            if relative == except {
                continue;
            }
            let target = to.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), &target, &relative, except)?;
            } else if fs::hard_link(entry.path(), &target).is_err() {
                fs::copy(entry.path(), &target)?;
            }
        }
        Ok(())
    }
    walk(from, to, Path::new(""), except)
}

/// Adds the files of the package `from` that `to` lacks, and the kind and role lists of its `package.toml`.
fn merge(from: &Path, to: &Path) -> io::Result<()> {
    fn walk(from: &Path, to: &Path, top: bool) -> io::Result<()> {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let target = to.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), &target, false)?;
            } else if top && entry.file_name() == "package.toml" {
                merge_descriptor(&entry.path(), &target)?;
            } else if !target.exists() && fs::hard_link(entry.path(), &target).is_err() {
                fs::copy(entry.path(), &target)?;
            }
        }
        Ok(())
    }
    walk(from, to, true)
}

/// Adds the `[kinds]` and `[roles]` lists of the package descriptor `from` to `to`'s, writing a new file (`to` may be
/// a link to another package's).
fn merge_descriptor(from: &Path, to: &Path) -> io::Result<()> {
    let invalid = |error: toml::de::Error| io::Error::new(io::ErrorKind::InvalidData, error);
    let added: toml::Table = toml::from_str(&fs::read_to_string(from)?).map_err(invalid)?;
    let mut descriptor: toml::Table = toml::from_str(&fs::read_to_string(to)?).map_err(invalid)?;
    for section in ["kinds", "roles"] {
        let Some(toml::Value::Table(lists)) = added.get(section) else {
            continue;
        };
        let into = descriptor
            .entry(section)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        let Some(into) = into.as_table_mut() else {
            continue;
        };
        for (name, list) in lists {
            let ids: BTreeSet<String> = into
                .get(name)
                .and_then(toml::Value::as_array)
                .into_iter()
                .chain(list.as_array())
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect();
            into.insert(
                name.clone(),
                toml::Value::Array(ids.iter().cloned().map(toml::Value::String).collect()),
            );
        }
    }
    let text =
        toml::to_string(&descriptor).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    fs::remove_file(to)?;
    fs::write(to, text)
}

/// The folder a source's dressings keep their packages in: beside its character data.
pub fn dress_dir(data: &CharacterData) -> PathBuf {
    data.package
        .parent()
        .map_or_else(|| data.package.join("dress"), |dir| dir.join("dress"))
}

/// What the Character tab asks its dressing worker for.
#[derive(Clone, Debug)]
pub struct DressRequest {
    pub data: Arc<CharacterData>,
    pub dressing: Dressing,
    /// Show the weapon's stance when the dressing names no clip.
    pub stance_default: bool,
}

/// The dressing worker's answer.
pub struct DressFinished {
    pub id: u64,
    pub outcome: Result<Box<Dressed>, String>,
    pub took: Duration,
}

struct Job {
    id: u64,
    request: DressRequest,
    cancel: Arc<AtomicBool>,
}

/// CONV-050: the Character tab's dressing worker. The newest request wins (an older one converting is cancelled at
/// its next batch); while it converts, the scan pool's gate is lowered as a preview lowers it. It keeps one
/// [`Dresser`] for the data it was asked for last.
pub struct DressWorker {
    jobs: Option<mpsc::Sender<Job>>,
    results: mpsc::Receiver<DressFinished>,
    current: Option<(u64, Arc<AtomicBool>)>,
    next: u64,
    handle: Option<JoinHandle<()>>,
}

impl DressWorker {
    pub fn start(registry: Arc<Registry>, scan_gate: Arc<Gate>, cores: usize) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, results) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("cs-convert character dressing".into())
            .spawn(move || {
                // The dresser of the data asked for last.
                let mut dresser: Option<(Arc<CharacterData>, Dresser)> = None;
                while let Ok(mut job) = inbox.recv() {
                    while let Ok(newer) = inbox.try_recv() {
                        let _ = outbox.send(DressFinished {
                            id: job.id,
                            outcome: Err(CANCELLED.into()),
                            took: Duration::ZERO,
                        });
                        job = newer;
                    }
                    let started = Instant::now();
                    let outcome = if job.cancel.load(Ordering::Relaxed) {
                        Err(CANCELLED.into())
                    } else {
                        let data = &job.request.data;
                        if dresser
                            .as_ref()
                            .is_none_or(|(known, _)| !Arc::ptr_eq(known, data))
                        {
                            dresser = Some((Arc::clone(data), Dresser::of(data)));
                        }
                        scan_gate.set_limit(limit_beside_preview(cores));
                        let sharing = Sharing {
                            gate: None,
                            cancel: Some(Arc::clone(&job.cancel)),
                        };
                        // A dressing that panics is answered as failed and the worker starts afresh: the window never
                        // waits for an answer that cannot come.
                        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            dresser
                                .as_mut()
                                .expect("made above")
                                .1
                                .dress(
                                    &registry,
                                    &job.request.dressing,
                                    job.request.stance_default,
                                    sharing,
                                )
                                .map_err(|error| error.to_string())
                        }))
                        .unwrap_or_else(|_| {
                            dresser = None;
                            Err("the dressing worker stopped".into())
                        });
                        scan_gate.set_limit(cores);
                        outcome.map(Box::new)
                    };
                    let finished = DressFinished {
                        id: job.id,
                        outcome,
                        took: started.elapsed(),
                    };
                    if outbox.send(finished).is_err() {
                        break;
                    }
                }
            })
            .expect("the dressing thread starts");
        Self {
            jobs: Some(jobs),
            results,
            current: None,
            next: 0,
            handle: Some(handle),
        }
    }

    /// Asks for a dressing; a request still running is cancelled. Returns the request's number.
    pub fn request(&mut self, request: DressRequest) -> u64 {
        self.cancel();
        self.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.current = Some((self.next, Arc::clone(&cancel)));
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job {
                id: self.next,
                request,
                cancel,
            });
        }
        self.next
    }

    /// Cancels the newest request.
    pub fn cancel(&self) {
        if let Some((_, cancel)) = &self.current {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Forgets the newest request: its answer, when it comes, is dropped.
    pub fn forget(&mut self) {
        self.cancel();
        self.current = None;
    }

    /// Whether the newest request is still waiting for its answer.
    pub fn busy(&self) -> bool {
        self.current.is_some()
    }

    /// The newest request's answer, once it is there; older answers are dropped. Never waits.
    pub fn poll(&mut self) -> Option<DressFinished> {
        while let Ok(finished) = self.results.try_recv() {
            if let Some(answer) = self.take(finished) {
                return Some(answer);
            }
        }
        None
    }

    fn take(&mut self, finished: DressFinished) -> Option<DressFinished> {
        let newest = self.current.as_ref().is_some_and(|(id, _)| *id == finished.id);
        newest.then(|| {
            self.current = None;
            finished
        })
    }
}

impl Drop for DressWorker {
    fn drop(&mut self) {
        self.cancel();
        self.jobs = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Whether a worker's answer is a cancelled request's.
pub fn cancelled(outcome: &Result<Box<Dressed>, String>) -> bool {
    matches!(outcome, Err(why) if why == CANCELLED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conv_066_a_weapon_kind_is_the_first_the_hands_fit() {
        let kind = |name: &str, right: Option<Vec<u16>>, left: Option<Vec<u16>>, min_weight| WeaponKind {
            name: name.into(),
            right,
            left,
            min_weight,
        };
        let kinds = [
            kind("dual", Some(vec![21]), Some(vec![21]), None),
            kind("sword_heavy", Some(vec![21]), None, Some(50)),
            kind("sword", Some(vec![21]), None, None),
            kind("sword_2h", Some(vec![22]), None, None),
            kind("fist", Some(vec![]), Some(vec![]), None),
        ];
        let (mut right, mut left) = (OutfitHand::default(), OutfitHand::default());
        assert_eq!(weapon_kind(&kinds, &right, &left), "fist");
        right.kind = Some(22);
        assert_eq!(weapon_kind(&kinds, &right, &left), "sword_2h");
        right.kind = Some(21);
        right.weight = Some(30);
        assert_eq!(weapon_kind(&kinds, &right, &left), "sword");
        right.weight = Some(50);
        assert_eq!(weapon_kind(&kinds, &right, &left), "sword_heavy");
        left.kind = Some(21);
        assert_eq!(weapon_kind(&kinds, &right, &left), "dual");
        right.kind = Some(99);
        assert_eq!(weapon_kind(&kinds, &right, &left), "none");
    }
}
