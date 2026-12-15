//! CONV-066: what the Character tab picks from, read from the source's converted character data: the players' races
//! and classes (GST-110, GST-111), their face and hair numbers (GST-119), the equipment slots (ITM-030) with the items
//! each holds (ITM-010), who may wear them (ITM-040's race and class), their variants (ITM-020) and whether this
//! client has their model (ITM-060, ITM-061).
//!
//! Every name shown comes from the converted tables and texts; a text the package lacks shows as its key.
//!
//! Q-1859's readings: the classes offered are every class the race can reach, master classes included, base classes
//! first; a look's race and class resolve to the looks row the create screen would use, and a pair without one is
//! invalid; the back slot is ITM-076's `back` slot, the client's cloak slot whatever its role column says, and clan
//! cloaks (which need a clan) are not offered there; with a server source, its items are listed too, each one the
//! client has no row for marked so.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use cs_formats::{
    strings::{self, StringTable},
    table::{KeyRef, Table, Value},
};
use serde::Deserialize;

use super::look::Look;
use crate::{plugin::FormatResult, profile::items::CLOAK_SLOT, strings::LANGUAGE};

/// A nation (GST-110).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nation {
    pub id: u8,
    pub name: String,
}

/// A race (GST-110).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Race {
    pub id: u16,
    pub nation: u8,
    pub name: String,
    pub default_class: u16,
    /// The race's looks row (GST-111's fallback); 0 for none.
    pub looks: u32,
    /// Face numbers 0 to `face_count` − 1 and hair numbers 0 to `hair_count` − 1, as create offers them (GST-119).
    pub face_count: u8,
    pub hair_count: u8,
}

/// A class (GST-110).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    pub id: u16,
    /// `None`: any nation.
    pub nation: Option<u8>,
    pub name: String,
    /// The class whose line it belongs to; `None`: its own.
    pub line: Option<u16>,
}

impl Class {
    /// The class's line (GST-111): its `line`, or itself.
    pub fn line(&self) -> u16 {
        self.line.unwrap_or(self.id)
    }
}

/// An equipment slot (ITM-030).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub id: u8,
    pub key: String,
    /// `right_hand`, `left_hand`, `body`, `back`, `costume` or `other` (ITM-030).
    pub role: String,
}

impl Slot {
    /// Whether this is ITM-076's `back` slot (Q-1859): a slot of role `back`, or the client's cloak slot whatever its
    /// role column says.
    pub fn is_back(&self) -> bool {
        self.role == "back" || self.key == CLOAK_SLOT
    }

    /// The slot's name as the tab lists it: its key, the back slot labelled as such.
    pub fn label(&self) -> String {
        if self.is_back() && self.key != "back" {
            format!("back ({})", self.key)
        } else {
            self.key.clone()
        }
    }
}

/// A base item (ITM-010), as the tab lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: u32,
    pub name: String,
    /// The name in lower case, for the search.
    search: String,
    pub slots: Vec<u8>,
    pub blocks: Vec<u8>,
    /// Empty: any.
    pub races: Vec<u16>,
    pub classes: Vec<u16>,
    pub variant_set: Option<u16>,
    pub model: Option<u32>,
    /// The game-defined kind number (ITM-010 `kind`).
    pub kind: u16,
    /// A server source's item the client has no base row for (MAP-320): listed with that note (Q-1859).
    pub server_only: bool,
}

/// A variant row (ITM-020).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Variant {
    upgrade: u8,
    /// 51g §1.5.1: a reverse row's grade (attribute 11 or 12; its grade column mod 100, MAP-323's `ko_glow`).
    reverse: Option<u8>,
    model: Option<u32>,
    name: Option<String>,
    replace: bool,
}

/// An item looks row's part and plug (ITM-060).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemLook {
    pub part: Option<String>,
    pub plug: Option<String>,
}

/// One entry of an item's upgrade picker: an item number, variant included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantChoice {
    /// The item number.
    pub number: u32,
    /// The variant number (ITM-001).
    pub variant: u32,
    /// The combined upgrade level (ITM-020); 0 for the base alone.
    pub upgrade: u8,
    /// 51g §1.5.1: the grade of a reverse row (attribute 11 or 12), from its grade column: the picker lists it as
    /// that grade, whatever `upgrade` says (a unique line's attribute-12 rows show no suffix in the client).
    pub reverse: Option<u8>,
    /// The shown name (ITM-028).
    pub name: String,
    /// Whether this client has the variant's model for the body.
    pub has_model: bool,
    /// 51e §4: the glow the item number's rows name (from the base row's element effect or the extension row's
    /// effect), when they name one.
    pub effect: Option<u32>,
}

/// 51b §5.6 (CONV-070): a later client's hand item that loads a skeletal plug, with the client's `.n3chrplug` for its
/// model when it has one: the base row's model, or the model a variant overrides it with (Q-1873).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkeletalPlug {
    /// The base item's number.
    pub item: u32,
    pub model: u32,
    /// The client file, `None` when no `.n3chrplug` names the model.
    pub plug: Option<String>,
}

impl SkeletalPlug {
    /// The client file a skeletal plug of this model would be.
    pub fn file(&self) -> String {
        crate::raw_table::skeletal_plug_file(self.model)
    }

    /// Why the hand shows nothing, for a flagged item the client has no plug file for: it draws nothing, as the stock
    /// client's failed plug load (51b §5.6, Q-1867). `None` when the client has the file: the hand carries the plug's
    /// character (CHR-035).
    pub fn reason(&self, item: u32) -> Option<String> {
        self.plug.is_none().then(|| {
            format!(
                "skeletal plug: the client has no {}, so the hand draws nothing, as in the stock client (51b §5.6, \
                 item {item})",
                self.file()
            )
        })
    }
}

/// 51b §5.6 (Q-1873): the skeletal plug of item number `number`, of base row `base`, in `skeletal` (by item number):
/// the variant's own row when it overrides the model, else the base row's.
pub(crate) fn skeletal_of(
    skeletal: &BTreeMap<u32, SkeletalPlug>,
    number: u32,
    base: u32,
) -> Option<&SkeletalPlug> {
    skeletal.get(&number).or_else(|| skeletal.get(&base))
}

#[derive(Deserialize)]
struct SkeletalRow {
    id: u32,
    /// The base row's key; absent (0) in a table written before variants had rows.
    #[serde(default)]
    base: u32,
    model: u32,
    #[serde(default)]
    plug: String,
}

/// CONV-070 (51b §5.6): the skeletal-plug items of a converted package's `ko/skeletal_plugs` table, by item number:
/// each flagged base row, and each variant of one that overrides its model (Q-1873); empty when it has none (every
/// client but a later one).
/// A row of `ko/weapon_effects` (51e §4): its glow is absent when 51e §4 chooses none (Q-1896).
#[derive(Deserialize)]
struct EffectRow {
    id: u32,
    glow: Option<u32>,
}

pub(crate) fn skeletal_plugs(package: &Path) -> FormatResult<BTreeMap<u32, SkeletalPlug>> {
    Ok(rows::<SkeletalRow>(package, crate::raw_table::SKELETAL_PLUGS)?
        .into_iter()
        .map(|row| {
            (
                row.id,
                SkeletalPlug {
                    item: if row.base == 0 { row.id } else { row.base },
                    model: row.model,
                    plug: (!row.plug.is_empty()).then_some(row.plug),
                },
            )
        })
        .collect())
}

/// What the item list of a slot shows: a search, and whether every item is listed or only those the body may wear.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemFilter {
    /// Part of the name (any case) or of the number; empty: every item.
    pub search: String,
    /// The race and class whose may-wear rule filters the list (ITM-040); `None`: no body chosen.
    pub body: Option<(u16, u16)>,
    /// List every item of the slot, whoever may wear it.
    pub all: bool,
}

/// The source's character data as the tab picks from it (CONV-066).
#[derive(Clone, Debug, Default)]
pub struct CharacterModel {
    /// ITM-001's D: 0 without variants.
    pub divisor: u32,
    /// Whether a missing variant row resolves to its base (`items.missing_variant = base`, ITM-002).
    missing_variant_is_base: bool,
    pub nations: Vec<Nation>,
    pub races: Vec<Race>,
    pub classes: Vec<Class>,
    /// The allowed (race, class) pairs: the `creation` rows (GST-110).
    pairs: BTreeSet<(u16, u16)>,
    /// `race_looks`: (race, line) to looks row (GST-111).
    race_looks: BTreeMap<(u16, u16), u32>,
    /// Each looks row's body type (ITM-050).
    bodies: BTreeMap<u32, u16>,
    pub slots: Vec<Slot>,
    /// Base items by number.
    items: Vec<Item>,
    variants: BTreeMap<u32, Variant>,
    item_looks: BTreeMap<(u32, u16), ItemLook>,
    /// The upgraded-name format, `items.name_upgrade` (ITM-028), as converted.
    name_upgrade: Option<String>,
    /// The item looks models of the clan cloaks and grade plugs (MAP-723): they need a clan, so the back slot does
    /// not offer an item that wears one (Q-1859).
    clan_models: BTreeSet<u32>,
    /// CONV-070 (51b §5.6): the skeletal-plug items, by item number: base rows and their overriding variants.
    skeletal: BTreeMap<u32, SkeletalPlug>,
    /// 51e §4: the glow each hand item number's rows name (`ko/weapon_effects`).
    effects: BTreeMap<u32, u32>,
}

#[derive(Deserialize)]
struct Rows<T> {
    #[serde(default = "Vec::new")]
    row: Vec<T>,
}

#[derive(Deserialize)]
struct NationRow {
    id: u8,
    name: String,
}

#[derive(Deserialize)]
struct RaceRow {
    id: u16,
    nation: u8,
    name: String,
    default_class: u16,
    #[serde(default)]
    looks: u32,
    #[serde(default = "one")]
    face_count: u8,
    #[serde(default)]
    hair_count: u8,
}

fn one() -> u8 {
    1
}

#[derive(Deserialize)]
struct ClassRow {
    id: u16,
    nation: Option<u8>,
    name: String,
    line: Option<u16>,
}

#[derive(Deserialize)]
struct CreationRow {
    race: u16,
    class: u16,
}

#[derive(Deserialize)]
struct RaceLooksRow {
    race: u16,
    line: u16,
    looks: u32,
}

#[derive(Deserialize)]
struct LooksRow {
    id: u32,
    #[serde(default)]
    body: u16,
}

#[derive(Deserialize)]
struct SlotRow {
    id: u8,
    key: String,
    #[serde(default = "other")]
    role: String,
}

fn other() -> String {
    "other".into()
}

#[derive(Deserialize)]
struct ItemsProfile {
    #[serde(default)]
    variant_divisor: u32,
    #[serde(default)]
    missing_variant: Option<String>,
}

/// The texts of a package, by namespace.
struct Texts(BTreeMap<String, StringTable>);

impl Texts {
    fn read(package: &Path) -> FormatResult<Self> {
        let mut tables = BTreeMap::new();
        let dir = package.join("strings").join(LANGUAGE);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Self(tables)),
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let path = entry?.path();
            let Some(namespace) = path
                .extension()
                .filter(|extension| *extension == "toml")
                .and_then(|_| path.file_stem())
                .and_then(|stem| stem.to_str())
            else {
                continue;
            };
            let table = strings::parse_source(LANGUAGE, namespace, &fs::read(&path)?)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            tables.insert(namespace.to_owned(), table);
        }
        Ok(Self(tables))
    }

    /// The text of `id`; a text the package lacks shows as its key in brackets, as the client shows it (STR-001).
    fn text(&self, id: &str) -> String {
        let namespace = id.split('.').next().unwrap_or(id);
        self.0
            .get(namespace)
            .and_then(|table| table.get(id))
            .map_or_else(|| format!("[{id}]"), str::to_owned)
    }

    fn find(&self, id: &str) -> Option<&str> {
        let namespace = id.split('.').next().unwrap_or(id);
        self.0.get(namespace).and_then(|table| table.get(id))
    }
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

fn compiled(package: &Path, name: &str) -> FormatResult<Option<Table>> {
    let id = cs_profile::compiled_table_id(name);
    match fs::read(package.join(&id)) {
        Ok(bytes) => Ok(Some(
            Table::from_bytes(&bytes).map_err(|error| format!("{id}: {error:?}"))?,
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{id}: {error}").into()),
    }
}

fn key(key: KeyRef<'_>) -> Option<u32> {
    match key {
        KeyRef::U32(key) => Some(key),
        _ => None,
    }
}

fn uint(value: Option<Value<'_>>) -> Option<u64> {
    match value? {
        Value::UInt(value) => Some(value),
        Value::Int(value) => u64::try_from(value).ok(),
        _ => None,
    }
}

fn uints<T: TryFrom<u64>>(value: Option<Value<'_>>) -> Vec<T> {
    match value {
        Some(Value::List(values)) => values
            .into_iter()
            .filter_map(|value| uint(Some(value)))
            .filter_map(|value| T::try_from(value).ok())
            .collect(),
        _ => Vec::new(),
    }
}

fn text_id(value: Option<Value<'_>>) -> Option<String> {
    match value? {
        Value::Text(id) | Value::Str(id) => Some(id.to_owned()),
        _ => None,
    }
}

fn asset(value: Option<Value<'_>>) -> Option<String> {
    match value? {
        Value::Asset(id) | Value::Str(id) => Some(id.to_owned()),
        _ => None,
    }
}

impl CharacterModel {
    /// Reads the model from a converted folder package. Off the window's thread: it reads files (CONV-050).
    pub fn read(package: &Path) -> FormatResult<Self> {
        let texts = Texts::read(package)?;
        let profile: ItemsProfile = match fs::read_to_string(package.join("profile/items.toml")) {
            Ok(text) => toml::from_str(&text).map_err(|error| format!("profile/items.toml: {error}"))?,
            Err(_) => ItemsProfile {
                variant_divisor: 0,
                missing_variant: None,
            },
        };
        let nations = rows::<NationRow>(package, "nations")?
            .into_iter()
            .map(|row| Nation {
                id: row.id,
                name: texts.text(&row.name),
            })
            .collect();
        let races = rows::<RaceRow>(package, "races")?
            .into_iter()
            .map(|row| Race {
                id: row.id,
                nation: row.nation,
                name: texts.text(&row.name),
                default_class: row.default_class,
                looks: row.looks,
                face_count: row.face_count,
                hair_count: row.hair_count,
            })
            .collect();
        let classes = rows::<ClassRow>(package, "classes")?
            .into_iter()
            .map(|row| Class {
                id: row.id,
                nation: row.nation,
                name: texts.text(&row.name),
                line: row.line,
            })
            .collect();
        let pairs = rows::<CreationRow>(package, "creation")?
            .into_iter()
            .map(|row| (row.race, row.class))
            .collect();
        let race_looks = rows::<RaceLooksRow>(package, "race_looks")?
            .into_iter()
            .map(|row| ((row.race, row.line), row.looks))
            .collect();
        let bodies = rows::<LooksRow>(package, "looks")?
            .into_iter()
            .map(|row| (row.id, row.body))
            .collect();
        let mut slots: Vec<Slot> = rows::<SlotRow>(package, "equipment_slots")?
            .into_iter()
            .map(|row| Slot {
                id: row.id,
                key: row.key,
                role: row.role,
            })
            .collect();
        slots.sort_by_key(|slot| slot.id);

        let mut items = Vec::new();
        if let Some(table) = compiled(package, "items")? {
            for row in table.rows() {
                let Some(id) = key(row.key()) else { continue };
                let name = text_id(row.get("name")).map_or_else(String::new, |id| texts.text(&id));
                items.push(Item {
                    id,
                    search: name.to_lowercase(),
                    name,
                    slots: uints(row.get("slots")),
                    blocks: uints(row.get("blocks")),
                    races: uints(row.get("races")),
                    classes: uints(row.get("classes")),
                    variant_set: uint(row.get("variant_set")).and_then(|set| u16::try_from(set).ok()),
                    model: uint(row.get("model")).and_then(|model| u32::try_from(model).ok()),
                    kind: uint(row.get("kind"))
                        .and_then(|kind| u16::try_from(kind).ok())
                        .unwrap_or(0),
                    server_only: false,
                });
            }
        }
        items.sort_by_key(|item| item.id);
        let mut variants = BTreeMap::new();
        if let Some(table) = compiled(package, "item_variants")? {
            for row in table.rows() {
                let Some(id) = key(row.key()) else { continue };
                let replace = matches!(row.get("name_mode"), Some(Value::Enum { name: "replace", .. }));
                // 51g §1.5.1, MAP-323: attribute (`rarity`) 11 or 12 is a reverse row; `ko_glow` is its grade.
                let reverse = matches!(uint(row.get("rarity")), Some(11 | 12))
                    .then(|| uint(row.get("ko_glow")).and_then(|grade| u8::try_from(grade).ok()))
                    .flatten();
                variants.insert(
                    id,
                    Variant {
                        reverse,
                        upgrade: uint(row.get("upgrade"))
                            .and_then(|upgrade| u8::try_from(upgrade).ok())
                            .unwrap_or(0),
                        model: uint(row.get("model")).and_then(|model| u32::try_from(model).ok()),
                        name: text_id(row.get("name")).map(|id| texts.text(&id)),
                        replace,
                    },
                );
            }
        }
        let mut item_looks = BTreeMap::new();
        if let Some(table) = compiled(package, "item_looks")? {
            for row in table.rows() {
                let (Some(model), Some(body)) = (uint(row.get("model")), uint(row.get("body"))) else {
                    continue;
                };
                let (Ok(model), Ok(body)) = (u32::try_from(model), u16::try_from(body)) else {
                    continue;
                };
                item_looks.insert(
                    (model, body),
                    ItemLook {
                        part: asset(row.get("part")),
                        plug: asset(row.get("plug")),
                    },
                );
            }
        }
        Ok(Self {
            divisor: profile.variant_divisor,
            missing_variant_is_base: profile.missing_variant.as_deref() == Some("base"),
            nations,
            races,
            classes,
            pairs,
            race_looks,
            bodies,
            slots,
            items,
            variants,
            item_looks,
            name_upgrade: texts.find("items.name_upgrade").map(str::to_owned),
            clan_models: crate::server::clans::clan_plugs()
                .map(|(model, _, _)| model)
                .collect(),
            skeletal: skeletal_plugs(package)?,
            effects: rows::<EffectRow>(package, crate::raw_table::WEAPON_EFFECTS)?
                .into_iter()
                .filter_map(|row| Some((row.id, row.glow?)))
                .collect(),
        })
    }

    /// CONV-070 (51b §5.6): the skeletal plug an item number loads, if its base item is one: its variant's, when the
    /// variant overrides the model (Q-1873), else its base item's.
    pub fn skeletal_plug(&self, number: u32) -> Option<&SkeletalPlug> {
        skeletal_of(&self.skeletal, number, self.base_of(number)?.id)
    }

    /// How many skeletal-plug items (base rows) the data holds, and how many of them the client has a plug file for.
    pub fn skeletal_counts(&self) -> (usize, usize) {
        let bases = || {
            self.skeletal
                .iter()
                .filter(|(number, plug)| **number == plug.item)
        };
        (
            bases().count(),
            bases().filter(|(_, plug)| plug.plug.is_some()).count(),
        )
    }

    /// Marks the items whose base row the client lacks (MAP-320: an item number's row is the number less its
    /// variant, N − (N mod 1000)), given the client's base table's row keys: the server source's own items.
    pub fn mark_server_items(&mut self, client_rows: &[i64]) {
        for item in &mut self.items {
            item.server_only = client_rows.binary_search(&i64::from(item.id)).is_err();
        }
    }

    /// Whether the item wears a clan cloak's or a clan grade's model (MAP-723), which needs a clan.
    pub fn is_clan_cloak(&self, item: &Item) -> bool {
        item.model.is_some_and(|model| self.clan_models.contains(&model))
    }

    pub fn race(&self, id: u16) -> Option<&Race> {
        self.races.iter().find(|race| race.id == id)
    }

    pub fn class(&self, id: u16) -> Option<&Class> {
        self.classes.iter().find(|class| class.id == id)
    }

    pub fn nation(&self, id: u8) -> Option<&Nation> {
        self.nations.iter().find(|nation| nation.id == id)
    }

    pub fn slot(&self, key: &str) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.key == key)
    }

    /// The races of a nation, in table order.
    pub fn races_of(&self, nation: u8) -> impl Iterator<Item = &Race> {
        self.races.iter().filter(move |race| race.nation == nation)
    }

    /// The classes a race may be: those of its nation (or of any) whose line has a `creation` row with the race
    /// (GST-110), so a class's master classes come with it (Q-1859: they wear different items). The base classes
    /// come first, then the master classes, each in table order.
    pub fn classes_of(&self, race: u16) -> Vec<&Class> {
        let Some(nation) = self.race(race).map(|race| race.nation) else {
            return Vec::new();
        };
        let mut classes: Vec<&Class> = self
            .classes
            .iter()
            .filter(|class| class.nation.is_none_or(|own| own == nation))
            .filter(|class| self.pairs.contains(&(race, class.line())))
            .collect();
        classes.sort_by_key(|class| class.line.is_some_and(|line| line != class.id));
        classes
    }

    /// Whether the race may be the class (see [`Self::classes_of`]).
    pub fn allowed(&self, race: u16, class: u16) -> bool {
        self.classes_of(race).iter().any(|known| known.id == class)
    }

    /// The looks row of a race and class (GST-111), the row the create screen would use (Q-1859); `None` for none.
    pub fn looks_of(&self, race: u16, class: u16) -> Option<u32> {
        let line = self.class(class).map_or(class, Class::line);
        self.race_looks
            .get(&(race, line))
            .copied()
            .or_else(|| self.race(race).map(|race| race.looks))
            .filter(|looks| *looks != 0)
    }

    /// The body type items are looked up with for a race and class (ITM-050 `body`); 0 when its looks row has none.
    pub fn body_of(&self, race: u16, class: u16) -> u16 {
        self.looks_of(race, class)
            .and_then(|looks| self.bodies.get(&looks).copied())
            .unwrap_or(0)
    }

    /// How many variant rows the data holds (ITM-020).
    pub fn variant_count(&self) -> usize {
        self.variants.len()
    }

    /// Every base item, by number.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Every item number the data knows (ITM-001, ITM-002): each base item's own number, then its variants' numbers,
    /// in order.
    pub fn item_numbers(&self) -> Vec<u32> {
        let mut numbers = Vec::new();
        for item in &self.items {
            numbers.push(item.id);
            let (Some(set), true) = (item.variant_set, self.divisor > 0) else {
                continue;
            };
            let Some(first) = u32::from(set).checked_mul(self.divisor) else {
                continue;
            };
            numbers.extend(
                self.variants
                    .range(first.saturating_add(1)..first.saturating_add(self.divisor))
                    .filter_map(|(key, _)| item.id.checked_add(key - first)),
            );
        }
        numbers.retain(|&number| self.known(number));
        numbers
    }

    /// The base item of an item number (ITM-001).
    pub fn base_of(&self, number: u32) -> Option<&Item> {
        let base = if self.divisor > 0 {
            number - number % self.divisor
        } else {
            number
        };
        self.items
            .binary_search_by_key(&base, |item| item.id)
            .ok()
            .map(|at| &self.items[at])
    }

    /// The variant number of an item number (ITM-001); 0 without variants.
    fn variant_number(&self, number: u32) -> u32 {
        if self.divisor > 0 {
            number % self.divisor
        } else {
            0
        }
    }

    /// An item number's base and variant row (ITM-001, ITM-002); `None` when it is unknown.
    fn resolve(&self, number: u32) -> Option<(&Item, Option<&Variant>)> {
        let item = self.base_of(number)?;
        if self.divisor == 0 {
            return Some((item, None));
        }
        let variant = self.variant_number(number);
        let Some(set) = item.variant_set else {
            return (variant == 0).then_some((item, None));
        };
        let key = u32::from(set).checked_mul(self.divisor)?.checked_add(variant)?;
        match self.variants.get(&key) {
            Some(row) => Some((item, Some(row))),
            None if self.missing_variant_is_base => Some((item, None)),
            None => None,
        }
    }

    /// Whether an item number is known (ITM-002).
    pub fn known(&self, number: u32) -> bool {
        self.resolve(number).is_some()
    }

    /// The shown name of an item number (ITM-028), with the converted upgraded-name format.
    pub fn name_of(&self, number: u32) -> Option<String> {
        let (item, variant) = self.resolve(number)?;
        let name = match variant {
            Some(Variant {
                name: Some(name),
                replace: true,
                ..
            }) => name.clone(),
            _ => item.name.clone(),
        };
        let upgrade = variant.map_or(0, |variant| variant.upgrade);
        Some(match (&self.name_upgrade, upgrade) {
            (Some(format), 1..) => format
                .replace("{name}", &name)
                .replace("{upgrade}", &upgrade.to_string()),
            _ => name,
        })
    }

    /// The model number of an item number: the variant's when it has one, else the base's (ITM-020 `override`).
    pub fn model_of(&self, number: u32) -> Option<u32> {
        let (item, variant) = self.resolve(number)?;
        variant.and_then(|variant| variant.model).or(item.model)
    }

    /// The item looks row of an item number for a body (ITM-061): the row of its model and the body, else of its
    /// model and body 0.
    pub fn item_look(&self, number: u32, body: u16) -> Option<&ItemLook> {
        let model = self.model_of(number)?;
        self.item_looks
            .get(&(model, body))
            .or_else(|| self.item_looks.get(&(model, 0)))
    }

    /// Whether this client has the model of an item number for a body.
    pub fn has_model(&self, number: u32, body: u16) -> bool {
        self.item_look(number, body).is_some()
    }

    /// Whether the body may wear the item by its race and class (ITM-040: an empty list is any).
    pub fn may_wear(&self, item: &Item, race: u16, class: u16) -> bool {
        (item.races.is_empty() || item.races.contains(&race))
            && (item.classes.is_empty() || item.classes.contains(&class))
    }

    /// The items of a slot that the filter lets through, by number.
    pub fn items_for(&self, slot: u8, filter: &ItemFilter) -> Vec<&Item> {
        let search = filter.search.trim().to_lowercase();
        let back = self.slots.iter().any(|known| known.id == slot && known.is_back());
        self.items
            .iter()
            .filter(|item| item.slots.contains(&slot))
            .filter(|item| !(back && self.is_clan_cloak(item)))
            .filter(|item| {
                filter.all
                    || filter
                        .body
                        .is_none_or(|(race, class)| self.may_wear(item, race, class))
            })
            .filter(|item| {
                search.is_empty() || item.search.contains(&search) || item.id.to_string().contains(&search)
            })
            .collect()
    }

    /// The variants the tables hold for an item (ITM-020), `+0` first and then by upgrade level and number; empty for
    /// an item without variants.
    pub fn variants_of(&self, item: &Item, body: u16) -> Vec<VariantChoice> {
        let (Some(set), true) = (item.variant_set, self.divisor > 0) else {
            return Vec::new();
        };
        let Some(first) = u32::from(set).checked_mul(self.divisor) else {
            return Vec::new();
        };
        let last = first.saturating_add(self.divisor);
        let mut choices: Vec<VariantChoice> = self
            .variants
            .range(first..last)
            .map(|(key, row)| (key - first, row.upgrade, row.reverse))
            .chain(
                (!self.variants.contains_key(&first) && self.missing_variant_is_base).then_some((0, 0, None)),
            )
            .filter_map(|(variant, upgrade, reverse)| {
                let number = item.id.checked_add(variant)?;
                Some(VariantChoice {
                    number,
                    variant,
                    upgrade,
                    reverse,
                    name: self.name_of(number)?,
                    has_model: self.has_model(number, body),
                    effect: self.effects.get(&number).copied(),
                })
            })
            .collect();
        // 51g §1.5.1: a reverse row is listed at its grade.
        choices.sort_by_key(|choice| (choice.reverse.unwrap_or(choice.upgrade), choice.variant));
        choices
    }

    /// Checks a look against the source's data: a race and class it may be, face and hair numbers create offers, and
    /// known items each worn in a slot it may be worn in.
    pub fn check(&self, look: &Look) -> Result<(), super::LookError> {
        use super::LookError::Source;
        look.check_shape()?;
        let race = self
            .race(look.race)
            .ok_or_else(|| Source(format!("race {}: the source has no such race", look.race)))?;
        if self.class(look.class).is_none() {
            return Err(Source(format!(
                "class {}: the source has no such class",
                look.class
            )));
        }
        if !self.allowed(look.race, look.class) {
            return Err(Source(format!(
                "race {} may not be class {} (no creation row for its line)",
                look.race, look.class
            )));
        }
        if self.looks_of(look.race, look.class).is_none() {
            return Err(Source(no_looks_row(look.race, look.class)));
        }
        if look.face >= race.face_count.max(1) {
            return Err(Source(format!(
                "face {}: race {} offers faces 0 to {}",
                look.face,
                look.race,
                race.face_count.max(1) - 1
            )));
        }
        if look.hair > 0 && look.hair >= race.hair_count {
            return Err(Source(format!(
                "hair {}: race {} offers {}",
                look.hair,
                look.race,
                crate::studio::counted(usize::from(race.hair_count), "hair number", "hair numbers")
            )));
        }
        for equip in &look.equip {
            let slot = self
                .slot(&equip.slot)
                .ok_or_else(|| Source(format!("slot {:?}: the source has no such slot", equip.slot)))?;
            let item = self
                .base_of(equip.item)
                .filter(|_| self.known(equip.item))
                .ok_or_else(|| Source(format!("item {}: the source has no such item", equip.item)))?;
            if !item.slots.contains(&slot.id) {
                return Err(Source(format!(
                    "item {} is not worn in the slot {:?}",
                    equip.item, equip.slot
                )));
            }
        }
        Ok(())
    }
}

/// Why a look whose race and class have no looks row is invalid (Q-1859).
pub(crate) fn no_looks_row(race: u16, class: u16) -> String {
    format!(
        "race {race} class {class}: the client has no looks row for the pair (GST-111), so the look is invalid"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(id: u16, line: Option<u16>) -> Class {
        Class {
            id,
            nation: Some(1),
            name: format!("class {id}"),
            line,
        }
    }

    /// A model of race 1 (nation 1) that may be class 101's line, without a looks row of its own.
    fn model() -> CharacterModel {
        CharacterModel {
            races: vec![Race {
                id: 1,
                nation: 1,
                name: "race 1".into(),
                default_class: 101,
                looks: 0,
                face_count: 1,
                hair_count: 1,
            }],
            // A master class listed before its base class, and another nation's class.
            classes: vec![class(105, Some(101)), class(101, None), class(201, None)],
            pairs: [(1, 101)].into(),
            ..CharacterModel::default()
        }
    }

    /// Q-1859: the class picker offers the master classes of the race's lines too, base classes first.
    #[test]
    fn conv_066_master_classes_are_offered_after_the_base_classes() {
        let model = model();
        let ids: Vec<u16> = model.classes_of(1).iter().map(|class| class.id).collect();
        assert_eq!(ids, [101, 105]);
        assert!(model.allowed(1, 105));
    }

    /// CONV-067 (Q-1859): a race and class the create screen has no looks row for make the look invalid; with the
    /// race's own row the same look checks.
    #[test]
    fn conv_067_a_pair_without_a_looks_row_is_invalid() {
        let mut model = model();
        let look = Look::new("/clients/synthetic".into(), 1, 105);
        let error = model.check(&look).unwrap_err().to_string();
        assert!(
            error.contains("no looks row") && error.contains("invalid"),
            "{error}"
        );
        model.race_looks.insert((1, 101), 7);
        model.check(&look).unwrap();
        assert_eq!(model.looks_of(1, 105), Some(7));
    }

    /// MAP-673 (Q-1872): a replace-mode variant without a name (an untranslated one is written so) is listed with
    /// its base item's name; a named one with its own.
    #[test]
    fn conv_066_a_replace_variant_without_a_name_shows_the_base_name() {
        let mut model = model();
        model.divisor = 1000;
        model.items = vec![Item {
            id: 135_550_000,
            name: "Base".into(),
            search: "base".into(),
            slots: vec![1],
            blocks: Vec::new(),
            races: Vec::new(),
            classes: Vec::new(),
            variant_set: Some(4),
            model: None,
            kind: 0,
            server_only: false,
        }];
        let variant = |name: Option<&str>| Variant {
            upgrade: 0,
            model: None,
            name: name.map(str::to_owned),
            replace: true,
            reverse: None,
        };
        model.variants = [(4_260, variant(None)), (4_261, variant(Some("Own")))].into();
        let names: Vec<(u32, String)> = model
            .variants_of(&model.items[0], 1)
            .into_iter()
            .map(|choice| (choice.number, choice.name))
            .collect();
        assert_eq!(
            names,
            [(135_550_260, "Base".to_owned()), (135_550_261, "Own".to_owned())]
        );
    }

    /// Q-1859: the client's cloak slot is the back slot, whatever its role column says, and lists its items but those
    /// that wear a clan cloak's model; the server's items the client has no row for are marked.
    #[test]
    fn conv_066_the_back_slot_offers_no_clan_cloak() {
        let mut model = model();
        model.slots = vec![
            Slot {
                id: 14,
                key: CLOAK_SLOT.into(),
                role: "other".into(),
            },
            Slot {
                id: 6,
                key: "belt".into(),
                role: "other".into(),
            },
        ];
        model.clan_models = crate::server::clans::clan_plugs()
            .map(|(model, _, _)| model)
            .collect();
        let item = |id: u32, model: u32| Item {
            id,
            name: String::new(),
            search: String::new(),
            slots: vec![14],
            blocks: Vec::new(),
            races: Vec::new(),
            classes: Vec::new(),
            variant_set: None,
            model: Some(model),
            kind: 0,
            server_only: false,
        };
        model.items = vec![item(1_000, 20_100_300), item(2_000, 200_000_001)];
        assert!(model.slots[0].is_back() && !model.slots[1].is_back());
        assert_eq!(model.slots[0].label(), format!("back ({CLOAK_SLOT})"));
        let listed: Vec<u32> = model
            .items_for(14, &ItemFilter::default())
            .iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(listed, [1_000]);
        model.mark_server_items(&[1_000]);
        assert_eq!(
            model
                .items()
                .iter()
                .map(|item| item.server_only)
                .collect::<Vec<_>>(),
            [false, true]
        );
    }
}
