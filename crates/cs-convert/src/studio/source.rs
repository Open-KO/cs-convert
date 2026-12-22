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
    Ko1264,
    Ko1268,
    Ko1453,
    Ko1097,
    /// CONV-065 (Q-2135): the later clients, told apart by their fingerprints and converted as ko1534 until their
    /// layouts are settled for conversion.
    Ko1705,
    Ko1861,
    Ko2145,
    Ko2613,
    #[serde(rename = "usko-steam")]
    UskoSteam,
    #[default]
    Unknown,
}

impl Version {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ko1534 => "ko1534",
            Self::Ko1298 => "ko1298",
            Self::Ko1264 => "ko1264",
            Self::Ko1268 => "ko1268",
            Self::Ko1453 => "ko1453",
            Self::Ko1097 => "ko1097",
            Self::Ko1705 => "ko1705",
            Self::Ko1861 => "ko1861",
            Self::Ko2145 => "ko2145",
            Self::Ko2613 => "ko2613",
            Self::UskoSteam => "usko-steam",
            Self::Unknown => "unknown",
        }
    }

    /// The version named `id` (its [`Version::as_str`]), if any.
    pub fn from_id(id: &str) -> Option<Self> {
        [
            Self::Ko1534,
            Self::Ko1298,
            Self::Ko1264,
            Self::Ko1268,
            Self::Ko1453,
            Self::Ko1097,
            Self::Ko1705,
            Self::Ko1861,
            Self::Ko2145,
            Self::Ko2613,
            Self::UskoSteam,
            Self::Unknown,
        ]
        .into_iter()
        .find(|version| version.as_str() == id)
    }

    /// The version a source of this version converts as: itself when `convert` reads it, else ko1534, the profile's
    /// own (an unknown client, CONV-060, and a later one, CONV-065).
    pub fn converts_as(self) -> Self {
        match self {
            Self::Ko1534 | Self::Ko1298 | Self::Ko1264 | Self::Ko1268 | Self::Ko1453 | Self::Ko1097 => self,
            _ => Self::Ko1534,
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
