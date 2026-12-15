//! CONV-067: looks files. The Character tab's choices, saved as TOML: the client folder, the body (race and class,
//! face and hair numbers), the equipment by slot and the clips to export. A look is read strictly: an unknown format,
//! field, slot or a slot named twice is refused with the line that says why.

use std::{
    collections::BTreeSet,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

/// The looks file format this converter reads and writes.
pub const LOOK_FORMAT: u32 = 1;

/// One worn item: the slot's key (ITM-030) and the item number, variant included (ITM-001).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Equip {
    pub slot: String,
    pub item: u32,
}

/// A look (CONV-067).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// The client folder the look was made from.
    pub source: PathBuf,
    /// The race and class, by their rows' keys (GST-110); the looks row is theirs (GST-111).
    pub race: u16,
    pub class: u16,
    /// The face and hair numbers (GST-122).
    pub face: u8,
    pub hair: u8,
    /// The worn items, at most one per slot, in slot order when the studio saves them.
    pub equip: Vec<Equip>,
    /// The clip slots to export; empty: the clip shown (CONV-068).
    pub clips: Vec<String>,
}

/// Why a look was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookError {
    /// The file does not read, or is not TOML.
    Read(String),
    /// A `format` other than [`LOOK_FORMAT`], or none.
    Format(String),
    /// A field missing, unknown or of the wrong type.
    Field(String),
    /// A slot no equipment slot has.
    UnknownSlot(String),
    /// A slot named twice.
    DuplicateSlot(String),
    /// A clip named twice, or an empty clip name.
    Clip(String),
    /// Item number 0 (no item).
    NoItem(String),
    /// A look the source's character data cannot dress: an unknown race, class, pair, number or item.
    Source(String),
}

impl fmt::Display for LookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(why) | Self::Field(why) | Self::Source(why) => f.write_str(why),
            Self::Format(found) => write!(
                f,
                "format {found}: this cs-convert reads looks of format {LOOK_FORMAT}"
            ),
            Self::UnknownSlot(slot) => write!(
                f,
                "[[equip]] slot {slot:?} is not an equipment slot (one of: {})",
                slot_keys().join(", ")
            ),
            Self::DuplicateSlot(slot) => write!(f, "[[equip]] slot {slot:?} is named more than once"),
            Self::Clip(why) => write!(f, "clips: {why}"),
            Self::NoItem(slot) => write!(
                f,
                "[[equip]] slot {slot:?}: item 0 is no item; leave the slot out"
            ),
        }
    }
}

impl std::error::Error for LookError {}

/// The equipment slots' keys, in slot order.
pub fn slot_keys() -> Vec<&'static str> {
    crate::profile::items::slot_keys()
}

/// The file as written, in the order its fields are saved.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    source: String,
    race: u16,
    class: u16,
    #[serde(default)]
    face: u8,
    #[serde(default)]
    hair: u8,
    #[serde(default)]
    clips: Vec<String>,
    #[serde(default)]
    equip: Vec<Equip>,
}

impl Look {
    /// A look of `race` and `class` from `source`, with face and hair 0, nothing worn and the clip shown.
    pub fn new(source: PathBuf, race: u16, class: u16) -> Self {
        Self {
            source,
            race,
            class,
            face: 0,
            hair: 0,
            equip: Vec::new(),
            clips: Vec::new(),
        }
    }

    /// Reads a look from its text, strictly.
    pub fn parse(text: &str) -> Result<Self, LookError> {
        let table: toml::Table = toml::from_str(text).map_err(|error| LookError::Read(error.to_string()))?;
        match table.get("format") {
            Some(toml::Value::Integer(format)) if *format == i64::from(LOOK_FORMAT) => {}
            Some(toml::Value::Integer(format)) => return Err(LookError::Format(format.to_string())),
            Some(other) => return Err(LookError::Format(other.to_string())),
            None => return Err(LookError::Format("missing".into())),
        }
        let file: File = table
            .try_into()
            .map_err(|error: toml::de::Error| LookError::Field(error.message().to_owned()))?;
        let look = Self {
            source: PathBuf::from(file.source),
            race: file.race,
            class: file.class,
            face: file.face,
            hair: file.hair,
            equip: file.equip,
            clips: file.clips,
        };
        look.check_shape()?;
        Ok(look)
    }

    /// The rules a look holds whatever its source: known, distinct slots with an item, distinct named clips.
    pub fn check_shape(&self) -> Result<(), LookError> {
        let keys = slot_keys();
        let mut slots = BTreeSet::new();
        for equip in &self.equip {
            if !keys.contains(&equip.slot.as_str()) {
                return Err(LookError::UnknownSlot(equip.slot.clone()));
            }
            if !slots.insert(equip.slot.as_str()) {
                return Err(LookError::DuplicateSlot(equip.slot.clone()));
            }
            if equip.item == 0 {
                return Err(LookError::NoItem(equip.slot.clone()));
            }
        }
        let mut clips = BTreeSet::new();
        for clip in &self.clips {
            if clip.trim().is_empty() {
                return Err(LookError::Clip("a clip name is empty".into()));
            }
            if !clips.insert(clip.as_str()) {
                return Err(LookError::Clip(format!("{clip:?} is named more than once")));
            }
        }
        Ok(())
    }

    /// The look's text: the fields always in the same order, the items in the order given, so that one look always
    /// saves to the same bytes.
    pub fn to_toml(&self) -> Result<String, LookError> {
        self.check_shape()?;
        let source = self
            .source
            .to_str()
            .ok_or_else(|| {
                LookError::Field(format!(
                    "source {}: the path is not valid UTF-8",
                    self.source.display()
                ))
            })?
            .to_owned();
        let file = File {
            format: LOOK_FORMAT,
            source,
            race: self.race,
            class: self.class,
            face: self.face,
            hair: self.hair,
            clips: self.clips.clone(),
            equip: self.equip.clone(),
        };
        toml::to_string(&file).map_err(|error| LookError::Field(error.to_string()))
    }

    /// Reads the look at `path`.
    pub fn load(path: &Path) -> Result<Self, LookError> {
        let text = fs::read_to_string(path)
            .map_err(|error| LookError::Read(format!("{}: {error}", path.display())))?;
        Self::parse(&text)
    }

    /// Writes the look at `path`, making its folder; the folder may not be inside the look's source (CONV-050:
    /// nothing is written into a source).
    pub fn save(&self, path: &Path) -> Result<(), LookError> {
        let text = self.to_toml()?;
        let io = |error: io::Error| LookError::Read(format!("{}: {error}", path.display()));
        let folder = path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(folder).map_err(io)?;
        let folder = fs::canonicalize(folder).map_err(io)?;
        if let Ok(source) = fs::canonicalize(&self.source)
            && folder.starts_with(&source)
        {
            return Err(LookError::Read(format!(
                "{}: a look may not be saved inside its source {}",
                path.display(),
                source.display()
            )));
        }
        fs::write(path, text).map_err(io)
    }

    /// The item worn in the slot `key`.
    pub fn item(&self, key: &str) -> Option<u32> {
        self.equip
            .iter()
            .find(|equip| equip.slot == key)
            .map(|equip| equip.item)
    }
}
