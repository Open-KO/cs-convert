//! What a scan records for each file (CONV-052) and the index kinds (CONV-053).

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// A file's parse status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Status {
    /// Its reader accepted it.
    Understood,
    /// Recognised, and not used, for the reason given.
    Unused { why: String },
    /// Not a kind the converter reads.
    Unknown,
    /// Its kind's reader refused it, for the reason given.
    Damaged { why: String },
}

/// CONV-052: why a file the converter's reference walk (CONV-012) does not reach is unused.
pub const NOT_REFERENCED: &str =
    "not referenced: no file or table the converter reads refers to it (CONV-012)";

impl Status {
    /// A file nothing refers to (CONV-052).
    pub fn not_referenced() -> Self {
        Self::Unused {
            why: NOT_REFERENCED.into(),
        }
    }

    pub fn is_not_referenced(&self) -> bool {
        matches!(self, Self::Unused { why } if why == NOT_REFERENCED)
    }

    pub fn kind(&self) -> StatusKind {
        match self {
            Self::Understood => StatusKind::Understood,
            Self::Unused { .. } => StatusKind::Unused,
            Self::Unknown => StatusKind::Unknown,
            Self::Damaged { .. } => StatusKind::Damaged,
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Understood => f.write_str("understood"),
            Self::Unused { why } => write!(f, "understood but unused: {why}"),
            Self::Unknown => f.write_str("unknown"),
            Self::Damaged { why } => write!(f, "damaged: {why}"),
        }
    }
}

/// A status without its reason, for filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusKind {
    Understood,
    Unused,
    Unknown,
    Damaged,
}

macro_rules! entry_kinds {
    ($($(#[$doc:meta])* $variant:ident = $name:literal,)*) => {
        /// An index entry's kind (CONV-053).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum EntryKind {
            $($(#[$doc])* $variant,)*
        }

        impl EntryKind {
            pub const ALL: &[Self] = &[$(Self::$variant),*];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }
        }

        impl FromStr for EntryKind {
            type Err = String;

            fn from_str(name: &str) -> Result<Self, String> {
                match name {
                    $($name => Ok(Self::$variant),)*
                    other => Err(format!("unknown index kind {other:?}")),
                }
            }
        }
    };
}

entry_kinds! {
    LayoutWindow = "layout_window",
    /// The UI table, which names every window's layout per nation.
    LayoutSet = "layout_set",
    Model = "model",
    CharacterLook = "character_look",
    Animation = "animation",
    /// The zone table and the files a zone reads.
    Zone = "zone",
    Terrain = "terrain",
    Effect = "effect",
    Texture = "texture",
    Sound = "sound",
    StringSet = "string_set",
    ItemTableRowGroup = "item_table_row_group",
    /// Another client table.
    ClientTable = "client_table",
    ServerTable = "server_table",
    /// A file of another kind the converter knows: programs, settings, fonts, scene lights and cameras, manifests,
    /// backups.
    Other = "other",
    Unknown = "unknown",
}

impl fmt::Display for EntryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One file of a source, as the scan found it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileRecord {
    /// Path relative to the source, lower case, `/` separators.
    pub path: String,
    pub size: u64,
    /// Modification time as seconds and nanoseconds since the Unix epoch, when the system gives one.
    pub modified: Option<(u64, u32)>,
    /// SHA-256 in lower-case hex; absent for files a scan never opens (programs, logs and settings, CONV-011).
    pub sha256: Option<String>,
    /// The stock format, as the converter names it (`uif`, `texture`, `tbl`, …), or `unknown`.
    pub format: String,
    pub kind: EntryKind,
    #[serde(flatten)]
    pub status: Status,
    /// A stock table's column types (51g §1), as their type codes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Vec<u32>>,
    /// A table's row keys, ascending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<i64>>,
    /// For a server `K_MONSTER` or `K_NPC` table, each template's number and its looks number (`sPid`), by number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looks: Option<Vec<(i64, i64)>>,
    /// A backup's tables, from its catalog alone (SVD-142).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<TableRecord>,
    /// CONV-065: the format variant the file's header shows (a pack's index form, a texture's version, a layout's
    /// node version, a table's container), for the formats whose variants detection reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

impl FileRecord {
    /// For a server table read from a CSV file, its table name.
    pub fn csv_table(&self) -> Option<&str> {
        (self.format == "csv").then(|| self.path.strip_suffix(".csv"))?
    }
}

/// A table of a database backup, described from its catalog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableRecord {
    pub name: String,
    #[serde(flatten)]
    pub status: Status,
    /// The catalog's row count.
    pub catalog_rows: i64,
    /// The row keys of a table a conversion reads, once the export reader has read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<i64>>,
    /// For `K_MONSTER` and `K_NPC`, each template's number and its looks number (`sPid`), by number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looks: Option<Vec<(i64, i64)>>,
    /// Its column names, in column order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<String>,
}
