//! CONV-051: the sources a studio works from.

use std::{fmt, path::PathBuf};

use serde::{Deserialize, Serialize};

/// A client folder or a server source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// A client folder.
    Client,
    /// A server source: a CSV export folder, or a folder or file holding the database's full backup (54 SVD-140).
    Server,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Server => "server",
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One source, named by an id unique in its studio or recipe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub kind: SourceKind,
    pub path: PathBuf,
}

/// A source id: 1 to 64 lower-case ASCII letters, digits, `-` or `_`.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

/// The version a scan settles for a source (CONV-052): a known version, or unknown, never a guess.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Version {
    Ko1534,
    Ko1298,
    #[default]
    Unknown,
}

impl Version {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ko1534 => "ko1534",
            Self::Ko1298 => "ko1298",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
