//! CONV-060 to CONV-063: the client versions `convert` reads, how a version is settled, and each version's table
//! layouts and known defects.
//!
//! A version is settled from the studio's fingerprints (`studio/fingerprints.toml`): the file set and the column
//! types of the start-up tables. `--client-version` overrides it; an override a fingerprint contradicts is a
//! warning. Every version converts under the `ko1534` profile's rules: a table whose layout differs from 1534 is
//! rewritten into the 1534 layout when the client is indexed (`ClientIndex::set_version`), so every reader reads the
//! 1534 layout. Each such layout and its evidence is described in `docs/versions/<version>.md`.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::Read,
};

use ko_formats::{
    server_ini::{MAX_BYTES, version_files_text},
    tbl::{self, Column, Fill},
};
use serde::Serialize;

use crate::{index::ClientIndex, studio::Version};

/// A client version `convert` knows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum ClientVersion {
    /// The 1534 client (the profile's own version).
    #[default]
    Ko1534,
    /// The 1.298 US client.
    Ko1298,
    /// The 1.264 US client.
    Ko1264,
    /// The 1.268 client (`_en` tables; Q-2155).
    Ko1268,
    /// The 1.453 US client (Q-2155).
    Ko1453,
    /// The 1.097 client.
    Ko1097,
}

impl ClientVersion {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ko1534 => "ko1534",
            Self::Ko1298 => "ko1298",
            Self::Ko1264 => "ko1264",
            Self::Ko1268 => "ko1268",
            Self::Ko1453 => "ko1453",
            Self::Ko1097 => "ko1097",
        }
    }

    pub(crate) fn from_studio(version: Version) -> Option<Self> {
        match version {
            Version::Ko1534 => Some(Self::Ko1534),
            Version::Ko1298 => Some(Self::Ko1298),
            Version::Ko1264 => Some(Self::Ko1264),
            Version::Ko1268 => Some(Self::Ko1268),
            Version::Ko1453 => Some(Self::Ko1453),
            Version::Ko1097 => Some(Self::Ko1097),
            Version::Ko1705
            | Version::Ko1861
            | Version::Ko2145
            | Version::Ko2613
            | Version::UskoSteam
            | Version::Unknown => None,
        }
    }

    /// CONV-061: the tables whose layout in this version differs from 1534.
    pub(crate) fn tables(self) -> &'static [VersionTable] {
        match self {
            Self::Ko1534 => &[],
            Self::Ko1298 => KO1298_TABLES,
            Self::Ko1264 => KO1264_TABLES,
            Self::Ko1268 => KO1268_TABLES,
            Self::Ko1453 => KO1453_TABLES,
            Self::Ko1097 => KO1097_TABLES,
        }
    }

    /// CONV-063: stock files damaged in this version as shipped, each with the reason the report gives.
    pub(crate) fn known_defect(self, key: &str) -> Option<&'static str> {
        let defects: &[(&str, &str)] = match self {
            Self::Ko1534 | Self::Ko1453 => &[],
            Self::Ko1298 => KO1298_DEFECTS,
            Self::Ko1264 => KO1264_DEFECTS,
            Self::Ko1268 => KO1268_DEFECTS,
            Self::Ko1097 => KO1097_DEFECTS,
        };
        defects
            .iter()
            .find(|(file, _)| *file == key)
            .map(|(_, reason)| *reason)
    }
}

impl fmt::Display for ClientVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// CONV-061: one table whose layout in a version differs from 1534, and where each 1534 column takes its cells.
pub(crate) struct VersionTable {
    /// The client-relative path, in lower case.
    pub(crate) file: &'static str,
    /// The version's own layout, in 51g §2.1's notation.
    pub(crate) layout: &'static str,
    /// The 1534 layout of a table the 1534 fingerprint does not hold (it is not a start-up table, 51g §2.13).
    pub(crate) target: Option<&'static str>,
    /// The 1534 columns (from 0) taken from the version's column of the same index.
    pub(crate) same: std::ops::Range<usize>,
    /// Further 1534 columns, each taken from the version's column given.
    pub(crate) moved: &'static [(usize, usize)],
    /// 1534 columns with no counterpart, each derived from the version's column given (`docs/versions`).
    pub(crate) derived: &'static [(usize, usize)],
    /// Further runs of 1534 columns, each taken from the version's columns from the index given on.
    pub(crate) shifted: &'static [(std::ops::Range<usize>, usize)],
    /// CONV-070: integer columns 1534 lacks that the spec names (51g §1.5.1, 51b §5.6), each by name and the version's
    /// column: settled from its type and position, kept beside the 1534 layout, not left out.
    pub(crate) named: &'static [(&'static str, usize)],
    /// Q-2114: what the version's key is multiplied by to give the 1534 key (1: the same key).
    pub(crate) key_times: u32,
}

/// How a version's table becomes the 1534 layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Adaptation {
    pub(crate) source: Vec<Column>,
    pub(crate) target: Vec<Column>,
    pub(crate) fill: Vec<Fill>,
    /// 1534 columns with no counterpart and no derivation: written as the type's zero, and null in `ko/` tables.
    pub(crate) absent: Vec<usize>,
    /// 1534 columns with no counterpart, derived from another column.
    pub(crate) derived: Vec<usize>,
    /// The version's columns no 1534 column takes and the spec does not name (CONV-070: those that cannot be aligned
    /// are left out).
    pub(crate) left_out: Vec<usize>,
    /// The version's named columns (`VersionTable::named`).
    pub(crate) named: Vec<(&'static str, usize)>,
}

impl VersionTable {
    pub(crate) fn adaptation(&self) -> Result<Adaptation, String> {
        let source = crate::studio::expand::layout(self.layout)?;
        let target: Vec<Column> = match self.target {
            Some(target) => crate::studio::expand::layout(target)?,
            None => crate::studio::detect::fingerprints()
                .iter()
                .find(|fingerprint| fingerprint.version == Version::Ko1534)
                .and_then(|fingerprint| fingerprint.tables.get(self.file))
                .ok_or_else(|| format!("{}: no 1534 layout", self.file))?
                .iter()
                .map(|code| column(*code))
                .collect::<Result<_, _>>()?,
        };
        let mut fill = vec![Fill::Zero; target.len()];
        for index in self.same.clone() {
            fill[index] = Fill::Column(index);
        }
        for (run, from) in self.shifted {
            for (offset, to) in run.clone().enumerate() {
                fill[to] = Fill::Column(from + offset);
            }
        }
        for &(to, from) in self.moved.iter().chain(self.derived) {
            fill[to] = Fill::Column(from);
        }
        // CONV-070: an integer column whose type differs from the 1534 column's converts to it.
        for (to, fill) in fill.iter_mut().enumerate() {
            if let Fill::Column(from) = *fill {
                let (found, wanted) = (*source.get(from).ok_or("column outside the layout")?, target[to]);
                if found != wanted {
                    if !(found.is_integer() && wanted.is_integer()) {
                        return Err(format!("{}: column {from} cannot become column {to}", self.file));
                    }
                    *fill = Fill::Convert(from);
                }
            }
        }
        // Q-2114: a version keyed by another number takes its key times the factor.
        if self.key_times != 1 {
            fill[0] = Fill::Times(0, self.key_times);
        }
        let derived = self.derived.iter().map(|(to, _)| *to).collect();
        let absent = (0..target.len())
            .filter(|index| fill[*index] == Fill::Zero)
            .collect();
        for (name, column) in self.named {
            if !source.get(*column).is_some_and(|column| column.is_integer()) {
                return Err(format!("{}: {name} is not an integer column", self.file));
            }
        }
        let left_out = (0..source.len())
            .filter(|index| {
                !fill
                    .iter()
                    .any(|fill| {
                        matches!(fill, Fill::Column(from) | Fill::Convert(from) | Fill::Times(from, _) if from == index)
                    })
                    && !self.named.iter().any(|(_, column)| column == index)
            })
            .collect();
        Ok(Adaptation {
            source,
            target,
            fill,
            absent,
            derived,
            left_out,
            named: self.named.to_vec(),
        })
    }

    /// The client files the entry stands for: its path, or each path of its `{m..n}` pattern.
    pub(crate) fn files(&self) -> Vec<String> {
        crate::studio::expand::names(self.file).unwrap_or_default()
    }
}

fn column(code: u32) -> Result<Column, String> {
    Ok(match code {
        1 => Column::I8,
        2 => Column::U8,
        3 => Column::I16,
        4 => Column::U16,
        5 => Column::I32,
        6 => Column::U32,
        7 => Column::String,
        8 => Column::F32,
        9 => Column::F64,
        10 => Column::I64,
        _ => return Err(format!("unknown column type {code}")),
    })
}

/// 51g §2.9: no clan-point price (5) and no cloak class (6).
const KO1298_CLOAK: VersionTable = VersionTable {
    file: "data/cloak.tbl",
    layout: "u32 s u32 u32 u8",
    target: None,
    same: 0..5,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};
/// 51g §2.23: no portrait (2) and no sound (3).
const KO1298_QUEST_TALK: VersionTable = VersionTable {
    file: "data/quest_talk_us.tbl",
    layout: "u32 s",
    target: None,
    same: 0..2,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};
/// 51g §2.13: no allowed nation (28).
const KO1298_SKILL_MAGIC_6: VersionTable = VersionTable {
    file: "data/skill_magic_6.tbl",
    layout: "u32 s s 17×i32 u8 u32 u32 u32 u32 u8 u32 u32",
    target: Some("u32 s s 17×i32 u8 u32 u32 u32 u32 u8 u32 u32 i32"),
    same: 0..28,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};
/// 51g §2.12: no pet auto-use flag (30) and no skill level (31); the icon number (32) is the skill ID (0).
const KO1298_SKILL_MAGIC_MAIN: VersionTable = VersionTable {
    file: "data/skill_magic_main_us.tbl",
    layout: "u32 3×s 15×i32 u32 u32 i32 i32 f32 f32 i32 u32 u32 i32 i32",
    target: None,
    same: 0..30,
    moved: &[],
    derived: &[(32, 0)],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.6: no national-point price (37) and no fixed shop slot (38).
const KO1298_ITEM_ORG: VersionTable = VersionTable {
    file: "data/item_org_us.tbl",
    layout: "u32 u8 s s u32 u8 4×u32 5×u8 5×i16 i32 i32 i16 u8 u32 u32 i8 i8 9×u8",
    target: None,
    same: 0..37,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// CONV-061: the 1.298 layouts (`docs/versions/ko1298.md` gives the evidence for each). Column numbers are from 0.
const KO1298_TABLES: &[VersionTable] = &[
    KO1298_CLOAK,
    KO1298_ITEM_ORG,
    KO1298_QUEST_TALK,
    KO1298_SKILL_MAGIC_6,
    KO1298_SKILL_MAGIC_MAIN,
    // 51g §2.4: windows 0–143 as in 1534, the last column is 1534's 153; the rest are absent.
    VersionTable {
        file: "data/uis_us.tbl",
        layout: "u32 144×s",
        target: None,
        same: 0..144,
        moved: &[(153, 144)],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
    // 51g §2.5: no monster preload list (24).
    VersionTable {
        file: "data/zones.tbl",
        layout: "u32 8×s i32 i32 s s i32 s f32 s 4×u32 s i32 s",
        target: None,
        same: 0..24,
        moved: &[],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
];

/// 1534's columns 0–3: no column 4 (1.264, 1.097).
const KO1264_FX: VersionTable = VersionTable {
    file: "data/fx.tbl",
    layout: "u32 s s i32",
    target: None,
    same: 0..4,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

// 1.298's columns 0–35: no 1.298 column 36 (1534's 36) and, as 1.298, no 37 or 38.
const KO1264_ITEM_ORG: VersionTable = VersionTable {
    file: "data/item_org_us.tbl",
    layout: "u32 u8 s s u32 u8 4×u32 5×u8 5×i16 i32 i32 i16 u8 u32 u32 i8 i8 8×u8",
    target: None,
    same: 0..36,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

// 1534's columns, column 5 a u8 (0 in every row) where 1534 has an i32.
const KO1264_SKILL_MAGIC_9: VersionTable = VersionTable {
    file: "data/skill_magic_9.tbl",
    layout: "u32 s s 7×u8 i32 3×u8",
    target: Some("u32 s s u8 u8 i32 4×u8 i32 3×u8"),
    same: 0..14,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

// 1.298's columns without the extended collision file (1534's 6); as 1.298, no monster preload list (24).
const KO1264_ZONES: VersionTable = VersionTable {
    file: "data/zones.tbl",
    layout: "u32 7×s i32 i32 s s i32 s f32 s 4×u32 s i32 s",
    target: None,
    same: 0..6,
    moved: &[],
    derived: &[],
    shifted: &[(7..24, 6)],
    named: &[],
    key_times: 1,
};

/// CONV-061: the 1.264 layouts (`docs/versions/ko1264.md` gives the evidence for each). Each was settled from the
/// table's column types and by aligning its columns with 1.298's or 1534's on rows both clients hold. Column numbers
/// are from 0.
const KO1264_TABLES: &[VersionTable] = &[
    KO1298_CLOAK,
    KO1264_ITEM_ORG,
    KO1264_FX,
    KO1298_QUEST_TALK,
    KO1298_SKILL_MAGIC_6,
    KO1264_SKILL_MAGIC_9,
    KO1298_SKILL_MAGIC_MAIN,
    // 1.298's windows 0–130; the rest are absent.
    VersionTable {
        file: "data/uis_us.tbl",
        layout: "u32 130×s",
        target: None,
        same: 0..131,
        moved: &[],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
    KO1264_ZONES,
];

/// CONV-061 (Q-2155): the 1.268 layouts. Every table but the window table has 1.264's layout (`docs/versions/ko1268.md`).
const KO1268_TABLES: &[VersionTable] = &[
    KO1298_CLOAK,
    KO1264_ITEM_ORG,
    KO1264_FX,
    KO1298_QUEST_TALK,
    KO1298_SKILL_MAGIC_6,
    KO1264_SKILL_MAGIC_9,
    KO1298_SKILL_MAGIC_MAIN,
    // 1.264's windows 0–116 (by stem, the same layouts); the rest are absent.
    VersionTable {
        file: "data/uis_us.tbl",
        layout: "u32 116×s",
        target: None,
        same: 0..117,
        moved: &[],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
    KO1264_ZONES,
];

/// CONV-061 (Q-2155): the 1.453 layouts (`docs/versions/ko1453.md` gives the evidence for each), settled from the
/// column types and by comparing each column, cell by cell, with 1534's on the rows both clients hold. Column numbers
/// are from 0.
const KO1453_TABLES: &[VersionTable] = &[
    KO1298_CLOAK,
    KO1298_ITEM_ORG,
    // 1534's 0–2; 3–6 absent.
    VersionTable {
        file: "data/npc_us.tbl",
        layout: "u32 s u32",
        target: None,
        same: 0..3,
        moved: &[],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
    // 1534's 0–11; 12–13 absent.
    VersionTable {
        file: "data/quest_npc_desc_us.tbl",
        layout: "2×u32 2×u8 i32 u8 2×s u32 s 2×i32",
        target: None,
        same: 0..12,
        moved: &[],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
    // 1534's 0; 1.453's 1–4 are 1534's 2, 3, 6 and 7, its 5–8 1534's 8–11 and its 9–21 1534's 13–25; 1, 4, 5, 12 and 26 absent.
    VersionTable {
        file: "data/seed_msg_us.tbl",
        layout: "u32 4×u8 i32 3×u8 2×u32 s u8 s u32 s u32 i32 u32 u8 i16 i32",
        target: None,
        same: 0..1,
        moved: &[(2, 1), (3, 2), (6, 3), (7, 4)],
        derived: &[],
        shifted: &[(8..12, 5), (13..26, 9)],
        named: &[],
        key_times: 1,
    },
    // 1534's 0–17; 1.453's 18–30 are 1534's 23–35; 18–22 absent.
    VersionTable {
        file: "data/set_item_us.tbl",
        layout: "u32 s 16×i16 13×u8",
        target: None,
        same: 0..18,
        moved: &[],
        derived: &[],
        shifted: &[(23..36, 18)],
        named: &[],
        key_times: 1,
    },
    // 1534's 0–30; as 1.298, the skill level (32) is the key and 31 is absent.
    VersionTable {
        file: "data/skill_magic_main_us.tbl",
        layout: "u32 3×s 15×i32 2×u32 2×i32 2×f32 i32 2×u32 2×i32 u32",
        target: None,
        same: 0..31,
        moved: &[],
        derived: &[(32, 0)],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
    // Windows 0–197 as in 1534 (every column by stem); the rest are absent.
    VersionTable {
        file: "data/uis_us.tbl",
        layout: "u32 197×s",
        target: None,
        same: 0..198,
        moved: &[],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
];

/// CONV-061: the 1.097 layouts (`docs/versions/ko1097.md` gives the evidence for each). Each was settled from the
/// table's column types and by aligning its columns with 1.264's on rows both clients hold; a column that aligns
/// with none is left out, never guessed. The keys are the `_us` names the index gives 1.097's untailed tables.
/// Column numbers are from 0.
const KO1097_TABLES: &[VersionTable] = &[
    // 1534's 0–1; 1.097's 2–3 are 1534's 3–4 and its 4–49 1534's 7–52; 2, 5 and 6 absent.
    VersionTable {
        file: "data/item_ext_{0..23}_us.tbl",
        layout: "u32 s s u32 u8 13×i16 9×u8 13×i16 u32 u32 8×i16",
        target: Some("u32 s u32 s 3×u32 u8 13×i16 9×u8 13×i16 2×u32 8×i16"),
        same: 0..2,
        moved: &[],
        derived: &[],
        shifted: &[(3..5, 2), (7..53, 4)],
        named: &[],
        key_times: 1,
    },
    // 1534's 0–3; 1.097's 4–18 are 1534's 6–20, 20–24 its 22–26 and 25–32 its 28–35; 1.097's 19 aligns with no column (left out).
    VersionTable {
        file: "data/item_org_us.tbl",
        layout: "u32 u8 s s 4×u32 5×u8 5×i16 i32 i32 i16 u8 u32 u32 i8 8×u8",
        target: None,
        same: 0..4,
        moved: &[],
        derived: &[],
        shifted: &[(6..21, 4), (22..27, 20), (28..36, 25)],
        named: &[],
        key_times: 1,
    },
    KO1264_FX,
    KO1298_QUEST_TALK,
    // 1534's 0–7; 8–19 absent.
    VersionTable {
        file: "data/newchrvalue.tbl",
        layout: "u32 s 6×i32",
        target: Some("u32 s 6×i32 12×u32"),
        same: 0..8,
        moved: &[],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
    // 1534's columns 0–10; 1.097's 11–25 are 1534's 18–32; 11–17 and 33–37 absent.
    VersionTable {
        file: "data/npc_looks.tbl",
        layout: "u32 10×s 15×i32",
        target: None,
        same: 0..11,
        moved: &[],
        derived: &[],
        shifted: &[(18..33, 11)],
        named: &[],
        key_times: 1,
    },
    // 1534's 0–2; 1.097's 3–4 are 1534's 4–5; 3 absent.
    VersionTable {
        file: "data/skill_magic_2.tbl",
        layout: "u32 4×i32",
        target: Some("u32 5×i32"),
        same: 0..3,
        moved: &[],
        derived: &[],
        shifted: &[(4..6, 3)],
        named: &[],
        key_times: 1,
    },
    // 1534's 0; 1.097's 1–5 are 1534's 2–6; 1 absent.
    VersionTable {
        file: "data/skill_magic_3.tbl",
        layout: "u32 5×i32",
        target: Some("u32 6×i32"),
        same: 0..1,
        moved: &[],
        derived: &[],
        shifted: &[(2..7, 1)],
        named: &[],
        key_times: 1,
    },
    // 1534's 0–1; 1.097's 2–7 are 1534's 3–8, 8–9 its 10–11 and 10–20 its 14–24; 2, 9, 12, 13 and 25 absent.
    VersionTable {
        file: "data/skill_magic_4.tbl",
        layout: "u32 20×i32",
        target: Some("u32 25×i32"),
        same: 0..2,
        moved: &[],
        derived: &[],
        shifted: &[(3..9, 2), (10..12, 8), (14..25, 10)],
        named: &[],
        key_times: 1,
    },
    // 1534's 0–23; 1.097's 24–27 are 1534's 25–28; as 1.298, the icon number (32) is the skill ID (0).
    VersionTable {
        file: "data/skill_magic_main_us.tbl",
        layout: "u32 3×s 15×i32 u32 u32 i32 i32 f32 i32 u32 u32 i32",
        target: None,
        same: 0..24,
        moved: &[],
        derived: &[(32, 0)],
        shifted: &[(25..29, 24)],
        named: &[],
        key_times: 1,
    },
    // Windows 0–19, 21 and 23–50 as in 1534; 1.097's 51–57 are 1534's 52–58. 1.097's 20 and 22 name layouts that match no 1.264 window (left out).
    VersionTable {
        file: "data/uis_us.tbl",
        layout: "u32 57×s",
        target: None,
        same: 0..20,
        moved: &[],
        derived: &[],
        shifted: &[(21..22, 21), (23..51, 23), (52..59, 51)],
        named: &[],
        key_times: 1,
    },
    // 1534's columns 0–10; 1.097's 11–25 are 1534's 18–32; 11–17 and 33–37 absent.
    VersionTable {
        file: "data/upc_defaultlooks.tbl",
        layout: "u32 10×s 15×i32",
        target: None,
        same: 0..11,
        moved: &[],
        derived: &[],
        shifted: &[(18..33, 11)],
        named: &[],
        key_times: 1,
    },
    // Q-2114: keyed by K, the zone's ID K × 10. 1534's 0–1; 1.097's 2–4 are 1534's 3–5 and 5–14 its 7–16, as
    // 1.264's columns align on rows both hold (key × 10); 2, 6 and 17–24 absent.
    VersionTable {
        file: "data/zones.tbl",
        layout: "u32 6×s i32 i32 s s i32 s f32 s",
        target: None,
        same: 0..2,
        moved: &[],
        derived: &[],
        shifted: &[(3..6, 2), (7..17, 5)],
        named: &[],
        key_times: 10,
    },
];

/// CONV-063: the 1.264 client ships the same damaged effect file as 1.298.
const KO1264_DEFECTS: &[(&str, &str)] = &[(
    "fx/ice_target1_1.fxb",
    "CONV-063: damaged in the ko1264 client as shipped (ends early); not converted",
)];

/// CONV-063: the 1.268 client ships the same damaged icy target effect as 1.264 (it ends early).
const KO1268_DEFECTS: &[(&str, &str)] = &[(
    "fx/ice_target1_1.fxb",
    "CONV-063: damaged in the ko1268 client as shipped (ends early); not converted",
)];

/// CONV-063: the 1.097 client's damaged effect files: its copy of the icy target effect also ends early, and its
/// death effect names a mesh shape (`fx/object/30116man_deatha/`) the client does not ship.
const KO1097_DEFECTS: &[(&str, &str)] = &[
    (
        "fx/ice_target1_1.fxb",
        "CONV-063: damaged in the ko1097 client as shipped (ends early); not converted",
    ),
    (
        "fx/man_death.fxb",
        "CONV-063: names a mesh shape the ko1097 client does not ship; not converted",
    ),
];

/// CONV-070 (Q-1864): the table layouts of a later client (51g §1.5), which the character studio reads; `convert`
/// and `build` do not. A later client stays unknown under CONV-060 and converts as `ko1534`; for the studio, its
/// tables are rewritten into the 1534 layout as a version's are (`ClientIndex::set_later`). Each layout was settled
/// from the table's column types and by aligning its columns with 1534's on rows both clients hold; a column that
/// does not align is left out, never guessed. `docs/versions/<version>.md` gives the evidence for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum LaterLayouts {
    /// The 1861 client.
    Ko1861,
    /// The 2145 client.
    Ko2145,
    /// The 2613 client, and the Steam client, whose tables have the same layouts and align the same way.
    Ko2613,
}

impl LaterLayouts {
    pub const ALL: [Self; 3] = [Self::Ko1861, Self::Ko2145, Self::Ko2613];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ko1861 => "1861",
            Self::Ko2145 => "2145",
            Self::Ko2613 => "2613",
        }
    }

    /// The tables whose layout differs from 1534, or whose columns do not all align with 1534's.
    pub(crate) fn tables(self) -> &'static [VersionTable] {
        match self {
            Self::Ko1861 => KO1861_TABLES,
            Self::Ko2145 => KO2145_TABLES,
            Self::Ko2613 => KO2613_TABLES,
        }
    }

    /// The later layouts a client's tables have: the first set each of whose tables with a layout of its own (not
    /// 1534's) has it in the client, where the client holds it, with at least one held. A file the set gives more
    /// than one layout (Q-2315: the quest helper's two widths) has any one of them. `None` for a client of another
    /// version.
    pub fn detect(index: &ClientIndex) -> Option<Self> {
        Self::ALL.into_iter().find(|layouts| {
            let mut held = false;
            let layouts_of = |file: &str| -> Vec<Vec<Column>> {
                layouts
                    .tables()
                    .iter()
                    .filter(|table| table.files().iter().any(|own| own.as_str() == file))
                    .filter_map(|table| table.adaptation().ok())
                    .map(|adaptation| adaptation.source)
                    .collect()
            };
            let all = layouts.tables().iter().all(|table| {
                let Ok(adaptation) = table.adaptation() else {
                    return false;
                };
                if adaptation.source == adaptation.target {
                    return true;
                }
                table.files().iter().all(|file| match header(index, file) {
                    None => true,
                    Some(found) => {
                        held = true;
                        found.is_ok_and(|found| {
                            found == adaptation.source || layouts_of(file).contains(&found)
                        })
                    }
                })
            });
            all && held
        })
    }
}

impl fmt::Display for LaterLayouts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The column types of the client's table `file` (a stock name reads the client's tail): `None` without the file.
fn header(index: &ClientIndex, file: &str) -> Option<Result<Vec<Column>, String>> {
    let found = index.lookup(file)?;
    let mut bytes = Vec::new();
    Some(
        index
            .open_stored(found)
            .and_then(|mut opened| opened.read_to_end(&mut bytes))
            .and_then(|_| tbl::columns(&bytes))
            .map_err(|error| error.to_string()),
    )
}

/// 51g §2.6 and §2.7: the 1534 layout of every extension table, which also stands for the later clients' tables 43
/// and 44, which 1534 does not have.
const EXTENSION_1534: &str = "u32 s u32 s u32 u32 u32 u8 13×i16 9×u8 13×i16 u32 u32 8×i16";
/// 51g §2.11: the 1534 layout of the new character values.
const CREATION_1534: &str = "u32 s 6×i32 12×u32";

/// CONV-070: the 1861 layouts (`docs/versions/ko1861.md`). Column numbers are from 0. Its new character values
/// and texts have 1534's layouts and every column aligns, so they are read as they are.
const KO1861_TABLES: &[VersionTable] = &[
    // 51g §2.6: no description (3), minimum and maximum level (26, 27) or fixed shop slot (38) align; the
    // version's 3, 26, 27 and 38 are left out.
    VersionTable {
        file: "data/item_org_us.tbl",
        layout: "u32 u8 s s u32 u8 4×u32 5×u8 5×i16 i32 i32 i16 u8 u32 u32 i8 i8 9×u8 i32 u8",
        target: None,
        same: 0..3,
        moved: &[],
        derived: &[],
        shifted: &[(4..26, 4), (28..38, 28)],
        named: &[],
        key_times: 1,
    },
    // 51g §2.7: every 1534 column aligns; the version's 53 and 54 are new and left out.
    VersionTable {
        file: "data/item_ext_{0..42}_us.tbl",
        layout: "u32 s u32 s u32 u32 u32 u8 13×i16 9×u8 13×i16 u32 u32 8×i16 u8 u8",
        target: Some(EXTENSION_1534),
        same: 0..53,
        moved: &[],
        derived: &[],
        shifted: &[],
        named: &[],
        key_times: 1,
    },
    LATER_LOOKS,
    // 51g §2.18: 1534's layout; the name (1) does not align.
    VersionTable {
        file: "data/fx.tbl",
        layout: "u32 s s i32 u8",
        target: None,
        same: 0..1,
        moved: &[],
        derived: &[],
        shifted: &[(2..5, 2)],
        named: &[],
        key_times: 1,
    },
];

/// CONV-070: the 2145 layouts (`docs/versions/ko2145.md`). Column numbers are from 0. Its texts have 1534's layout
/// and every column aligns, so they are read as they are.
const KO2145_TABLES: &[VersionTable] = &[
    // 51g §2.6: as 1861's; the version's 3, 26, 27 and 38 are left out and its 39 is 51b §5.6's skeletal-plug flag.
    VersionTable {
        file: "data/item_org_us.tbl",
        layout: "u32 u8 s s u32 u8 4×u32 5×u8 5×i16 i32 i32 i16 u8 u32 u32 i8 i8 9×u8 i32 i16 u32",
        target: None,
        same: 0..3,
        moved: &[],
        derived: &[],
        shifted: &[(4..26, 4), (28..38, 28)],
        named: &[(SKELETAL_PLUG, 39)],
        key_times: 1,
    },
    ZONES_2145,
    LATER_EXTENSIONS,
    LATER_LOOKS,
    LATER_NPC_LOOKS,
    LATER_CREATION,
    LATER_EFFECTS,
];

/// 51b §5.6: the later `Item_Org` column whose non-zero value makes a hand item load a skeletal plug (2145's column
/// 40).
pub const SKELETAL_PLUG: &str = "skeletal_plug";
/// MAP-198F (Q-2433): the later monster table's column of target bar frames (HUD-052A).
pub const TARGET_FRAME: &str = "target_frame";

/// CONV-070: the 2613 layouts, which the Steam client's tables also have (`docs/versions/ko2613.md`,
/// `docs/versions/usko-steam.md`). Column numbers are from 0. As 2145's but for the base table and the zone
/// table, which each have one more column.
const KO2613_TABLES: &[VersionTable] = &[
    // 51g §2.6: as 2145's; the version's 3, 26, 27, 38 and 40 are left out and its 39 is the skeletal-plug flag.
    VersionTable {
        file: "data/item_org_us.tbl",
        layout: "u32 u8 s s u32 u8 4×u32 5×u8 5×i16 i32 i32 i16 u8 u32 u32 i8 i8 9×u8 i32 i16 u32 u8",
        target: None,
        same: 0..3,
        moved: &[],
        derived: &[],
        shifted: &[(4..26, 4), (28..38, 28)],
        named: &[(SKELETAL_PLUG, 39)],
        key_times: 1,
    },
    ZONES_2613,
    LATER_EXTENSIONS,
    LATER_LOOKS,
    LATER_NPC_LOOKS,
    LATER_CREATION,
    LATER_EFFECTS,
    SKILLS_2613,
    SKILL_DETAILS_1_2613,
    SKILL_DETAILS_4_2613,
    CLOAKS_2613,
    EXCHANGES_2613,
    KILL_GROUPS_2613,
    SETS_2613,
    QUEST_HELPER_2613,
    QUEST_HELPER_2613_WIDE,
    QUEST_GUIDE_2613,
    MAP_FINDER_2613,
    NPC_SHOUTS_2613,
    MOBS_2613,
    DISGUISES_2613,
];

/// Q-2135, Q-2332 (`docs/versions/later-uis-columns.tsv`): 2613's window table, with 1534's 225 window columns in
/// place and the version's 226 to 375 left out. It is not one of the version's tables: a later base registers no
/// windows of its own (CONV-072, Q-2300), and only MAP-198D reads it, for the windows it takes from the client.
pub(crate) const UIS_2613: VersionTable = VersionTable {
    file: "data/uis_us.tbl",
    layout: "u32 375×s",
    target: None,
    same: 0..226,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.5 (Q-2295): 1534's zone table with the high-dynamic-range sky after the sky (the version's 9) and the
/// navigation mesh at the end (26); both are left out.
const ZONES_2145: VersionTable = VersionTable {
    file: "data/zones.tbl",
    layout: "u32 9×s i32 i32 s s i32 s f32 s 4×u32 s i32 s s s",
    target: None,
    same: 0..9,
    moved: &[],
    derived: &[],
    shifted: &[(9..25, 10)],
    named: &[],
    key_times: 1,
};

/// 51g §2.5 (Q-2295): 2145's zone table with one more integer (the version's 27), whose meaning is unknown; it is
/// left out.
const ZONES_2613: VersionTable = VersionTable {
    file: "data/zones.tbl",
    layout: "u32 9×s i32 i32 s s i32 s f32 s 4×u32 s i32 s s s i32",
    ..ZONES_2145
};

/// 51g §2.7: the version's 16 is new; 1534's designer note (3) and grade addend (29) do not align, and the
/// version's 3, 16, 30, 54 and 55 are left out. The attribute (7) and 51g §1.5.1's grade (the version's 44) are
/// 1534's 7 and 43. Tables 43 and 44 have the same layout.
const LATER_EXTENSIONS: VersionTable = VersionTable {
    file: "data/item_ext_{0..44}_us.tbl",
    layout: EXTENSION_LATER,
    target: Some(EXTENSION_1534),
    same: 0..3,
    moved: &[],
    derived: &[],
    shifted: &[(4..16, 4), (16..29, 17), (30..53, 31)],
    named: &[],
    key_times: 1,
};

/// 51g §2.10: 1534's layout; the label (1) and three sound numbers (23, 24, 27) do not align.
const LATER_LOOKS: VersionTable = VersionTable {
    file: "data/upc_defaultlooks.tbl",
    layout: "u32 16×s 18×i32 3×u8",
    target: None,
    same: 0..1,
    moved: &[],
    derived: &[],
    shifted: &[(2..23, 2), (25..27, 25), (28..38, 28)],
    named: &[],
    key_times: 1,
};

/// 51g §2.10 (Q-2298): 2145's, 2613's and the Steam client's NPC looks are 1534's 38 columns and a flag of unknown
/// meaning (the version's 38), which is left out.
const LATER_NPC_LOOKS: VersionTable = VersionTable {
    file: "data/npc_looks.tbl",
    layout: "u32 16×s 18×i32 4×u8",
    target: None,
    same: 0..38,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.11: 1534's layout; the starting items (8 to 11, 13 to 15) do not align, the face entry (12) and the four
/// extra entries (16 to 19) do.
const LATER_CREATION: VersionTable = VersionTable {
    file: "data/newchrvalue.tbl",
    layout: CREATION_1534,
    target: Some(CREATION_1534),
    same: 0..8,
    moved: &[(12, 12)],
    derived: &[],
    shifted: &[(16..20, 16)],
    named: &[],
    key_times: 1,
};

/// 51g §2.18: the sound number (3) is a `u32`, converted to 1534's `i32`; the name (1) does not align and the
/// version's 1 and 5 are left out.
const LATER_EFFECTS: VersionTable = VersionTable {
    file: "data/fx.tbl",
    layout: "u32 s s u32 u8 u8",
    target: None,
    same: 0..1,
    moved: &[],
    derived: &[],
    shifted: &[(2..5, 2)],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the version's 20 (0–100), 26 (always 0), 36 (0–5), 37 (10, 5 or 2) and 38 (0–9) are added,
/// of unknown meaning, and left out.
const SKILLS_2613: VersionTable = VersionTable {
    file: "data/skill_magic_main_us.tbl",
    layout: "u32 3×s 15×i32 i16 2×u32 2×i32 f32 u8 f32 i32 2×u32 2×i32 u32 i32 u32 2×u8 i32",
    target: None,
    same: 0..19,
    moved: &[],
    derived: &[],
    shifted: &[(19..24, 20), (24..33, 26)],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the unused column (1534's 11) is the version's 13; the version's 11 (always 150) and 12 (0, or
/// 171) are added and left out.
const SKILL_DETAILS_1_2613: VersionTable = VersionTable {
    file: "data/skill_magic_1.tbl",
    layout: "u32 13×i32",
    target: Some("u32 11×i32"),
    same: 0..11,
    moved: &[(11, 13)],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the version's 26 (0–100) is added and left out.
const SKILL_DETAILS_4_2613: VersionTable = VersionTable {
    file: "data/skill_magic_4.tbl",
    layout: "u32 26×i32",
    target: Some("u32 25×i32"),
    same: 0..26,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the clan points (5) are an `i32`; the version's 7 (text), 8 (1–3) and 9 (0 or 1) are added
/// and left out.
const CLOAKS_2613: VersionTable = VersionTable {
    file: "data/cloak.tbl",
    layout: "u32 s 2×u32 u8 i32 u8 s 2×u8",
    target: None,
    same: 0..7,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the version's 2 (0 but in 3 rows) is added and left out.
const EXCHANGES_2613: VersionTable = VersionTable {
    file: "data/item_exchange_us.tbl",
    layout: "u32 u8 2×u32 i32 u32 i32 u32 i32 u32 i32 u32 i32 u32 i32 u32 i32 u32 i32 u32 i32 u32 i32 4×u32",
    target: None,
    same: 0..2,
    moved: &[],
    derived: &[],
    shifted: &[(2..26, 3)],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): after each monster of a group a value 0–3, never set without its monster, is added and left
/// out; group g's monster k is the version's 1 + 9g + 2k and its count 9 + 9g (from 0).
const KILL_GROUPS_2613: VersionTable = VersionTable {
    file: "data/quest_monster_exchange_us.tbl",
    layout: "u32 36×i32",
    target: None,
    same: 0..2,
    moved: &[
        (2, 3),
        (3, 5),
        (4, 7),
        (5, 9),
        (6, 10),
        (7, 12),
        (8, 14),
        (9, 16),
        (10, 18),
        (11, 19),
        (12, 21),
        (13, 23),
        (14, 25),
        (15, 27),
        (16, 28),
        (17, 30),
        (18, 32),
        (19, 34),
        (20, 36),
    ],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the version's 23 (0–5000), 24 (0–10), 25 (0–30) and 26 (0–3) are added and left out.
const SETS_2613: VersionTable = VersionTable {
    file: "data/set_item_us.tbl",
    layout: "u32 s 25×i16 13×u8",
    target: None,
    same: 0..23,
    moved: &[],
    derived: &[],
    shifted: &[(23..36, 27)],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the experience (3) is an `i64`; the version's 4 (0–1357) and 19 (0 or 1) are added and left
/// out.
const QUEST_HELPER_2613: VersionTable = VersionTable {
    file: "data/quest_helper_us.tbl",
    layout: "u32 2×u8 i64 u32 4×u8 2×i32 u8 2×i32 2×u32 s 2×i32 u8",
    target: None,
    same: 0..4,
    moved: &[],
    derived: &[],
    shifted: &[(4..18, 5)],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the quest helper in 21 columns (the Steam client's, read in place of the tailed table it lacks,
/// Q-2298; a second table of 2613's) has one more `i32` (the version's 5), added and left out.
const QUEST_HELPER_2613_WIDE: VersionTable = VersionTable {
    layout: "u32 2×u8 i64 u32 i32 4×u8 2×i32 u8 2×i32 2×u32 s 2×i32 u8",
    shifted: &[(4..18, 6)],
    ..QUEST_HELPER_2613
};

/// 51g §2.35A (Q-2315): the version's 1 (0 or 1) is added and left out.
const QUEST_GUIDE_2613: VersionTable = VersionTable {
    file: "data/quest_guide_us.tbl",
    layout: "u32 u8 2×i32 3×s",
    target: None,
    same: 0..1,
    moved: &[],
    derived: &[],
    shifted: &[(1..6, 2)],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the version's 3 (0–120000), 8 (0–2) and 9 (text) are added and left out.
const MAP_FINDER_2613: VersionTable = VersionTable {
    file: "data/npcmopmap_info_us.tbl",
    layout: "4×u32 2×i32 s 2×u8 s",
    target: None,
    same: 0..3,
    moved: &[],
    derived: &[],
    shifted: &[(3..7, 4)],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the text is the version's 5; its 1 to 4 are added and left out.
const NPC_SHOUTS_2613: VersionTable = VersionTable {
    file: "data/npc_shout_us.tbl",
    layout: "u32 i32 u32 i16 u8 s",
    target: None,
    same: 0..1,
    moved: &[(1, 5)],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the unique flag (3) is a `u8`; the version's 4 (0–4) and 5 (1–200) are added and left out.
/// MAP-198F (Q-2433): 4 is the target bar's frame, kept by name.
const MOBS_2613: VersionTable = VersionTable {
    file: "data/mob_us.tbl",
    layout: "u32 s u32 2×u8 i32",
    target: None,
    same: 0..4,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[(TARGET_FRAME, 4)],
    key_times: 1,
};

/// 51g §2.35A (Q-2315): the version's 7 (0, 2 or 3) is added and left out.
const DISGUISES_2613: VersionTable = VersionTable {
    file: "data/disguisering_us.tbl",
    layout: "u32 s i32 2×u32 u8 s u8",
    target: None,
    same: 0..7,
    moved: &[],
    derived: &[],
    shifted: &[],
    named: &[],
    key_times: 1,
};

/// 51g §2.7: the extension layout from 2145 on.
const EXTENSION_LATER: &str = "u32 s u32 s u32 u32 u32 u8 14×i16 9×u8 13×i16 u32 u32 8×i16 u8 i16";

/// CONV-063: files damaged in the 1.298 client as shipped.
const KO1298_DEFECTS: &[(&str, &str)] = &[(
    "fx/ice_target1_1.fxb",
    "CONV-063: damaged in the ko1298 client as shipped (ends early); not converted",
)];

/// CONV-062: the 1.298 hot-key bar (UIs column 18, `ka_hotkey`/`el_hotkey`), mapped by meaning onto the 1534
/// bar's bindings (MAP-502; the evidence is in `docs/versions/ko1298.md`). It is one bar at the window's root: the
/// slot areas `0`–`7`, the key labels `10`–`17` beside them and the counts `0`–`7` over their lower edge, as in
/// 1534's vertical group. It has no slot images and no page number.
pub(crate) const KO1298_HOTKEY_SLOTS: [&str; 8] = ["0", "1", "2", "3", "4", "5", "6", "7"];
pub(crate) const KO1298_HOTKEY_NAMES: [&str; 8] = ["10", "11", "12", "13", "14", "15", "16", "17"];
/// 1534 hot-key controls the 1.298 bar has no counterpart for: the slot images, the page number and the layout switch.
pub(crate) const KO1298_HOTKEY_UNMAPPED: [&str; 10] = [
    "img0",
    "img1",
    "img2",
    "img3",
    "img4",
    "img5",
    "img6",
    "img7",
    "strpage0",
    "btn_change",
];

/// CONV-062 (Q-1836): HUD windows whose 1534 UI-table column the 1.298 table lacks (it ends at column 145), drawn
/// from the 1.298 window of the same role: the HP bar from the state bar (column 6, `ka_`/`el_statebar`) and the
/// task bar from the command bar (column 3, `ka_`/`el_cmd`). The evidence is in `docs/versions/ko1298.md`.
const KO1298_WINDOW_COLUMNS: [(&str, usize); 4] = [
    ("hp_bar", 6),
    ("task_bar", 3),
    // CONV-071 (Q-2070): the 1.298 NPC dialogue windows, `co_QuestMenu` and `co_QuestTalk`.
    ("npc_dialogue_menu", 50),
    ("npc_dialogue", 51),
];

/// MAP-198A: the layout stems of each older front-end window (51h; a tail such as `_us` may follow).
pub(crate) const OLDER_FRONT_STEMS: [(&str, &[&str]); 4] = [
    ("login", &["co_login"]),
    ("character_create", &["ka_charactercreate", "el_charactercreate"]),
    ("character_select", &["ka_characterselect", "el_characterselect"]),
    ("nation_select", &["co_nationselect"]),
];

/// MAP-198A (Q-2129, Q-2132): the screen roles of an older front-end window mapped by meaning onto its own controls
/// (window, role, and the control paths it may have, the first its layouts have taken: 1.097's nation window is flat,
/// 1.264's groups each nation's controls), in place of the 1534 profile's paths. A role not listed keeps its 1534 path, and is
/// turned off and reported when the older window has no such control (CONV-062). The older create window has the
/// 1534 window's controls without their groups; the older select window's start and create are GST-104A's
/// `select_or_create` (`OLDER_FRONT_VALUES`, set wherever the select window is older), and the older login's world
/// list is its list control (GST-052A).
pub(crate) const OLDER_FRONT_ROLES: &[(&str, &str, &[&str])] = &[
    ("login", "submit", &["Group_LogIn/Btn_Login"]),
    ("login", "register", &["Group_LogIn/btn_join"]),
    ("login", "connect", &["Group_ServerList/Btn_Connect"]),
    ("login", "world_list", &["Group_ServerList/List_Server"]),
    ("character_create", "race_button.1", &["btn_race_ka_at"]),
    ("character_create", "race_button.2", &["btn_race_ka_tu"]),
    ("character_create", "race_button.3", &["btn_race_ka_wt"]),
    ("character_create", "race_button.4", &["btn_race_ka_pt"]),
    ("character_create", "race_button.11", &["btn_race_el_ba"]),
    ("character_create", "race_button.12", &["btn_race_el_rm"]),
    ("character_create", "race_button.13", &["btn_race_el_rf"]),
    ("character_create", "description", &["text_desc"]),
    ("character_create", "create", &["btn_create"]),
    ("character_create", "cancel", &["btn_cancel"]),
    ("character_create", "class_button.1", &["btn_class_warrior"]),
    ("character_create", "class_button.2", &["btn_class_rogue"]),
    ("character_create", "class_button.3", &["btn_class_mage"]),
    ("character_create", "class_button.4", &["btn_class_priest"]),
    ("character_create", "class_disabled.1", &["img_warrior"]),
    ("character_create", "class_disabled.2", &["img_rogue"]),
    ("character_create", "class_disabled.3", &["img_mage"]),
    ("character_create", "class_disabled.4", &["img_priest"]),
    ("character_create", "stat_value.{key}", &["text_{key}"]),
    ("character_create", "stat_area.{key}", &["area_{key}"]),
    ("character_create", "stat_plain.{key}", &["{key}_01"]),
    ("character_create", "stat_favoured.{key}", &["{key}_02"]),
    ("character_create", "stat_down.{key}", &["btn_{key}_left"]),
    ("character_create", "stat_up.{key}", &["btn_{key}_right"]),
    ("character_create", "points", &["text_bonus"]),
    ("character_create", "face_prev", &["btn_face_left"]),
    ("character_create", "face_next", &["btn_face_right"]),
    ("character_create", "hair_prev", &["btn_hair_left"]),
    ("character_create", "hair_next", &["btn_hair_right"]),
    ("character_create", "name", &["edit_name"]),
    ("character_select", "delete", &["bt_delete"]),
    ("character_select", "exit", &["bt_exit"]),
    ("character_select", "back", &["bt_back"]),
    ("character_select", "left", &["bt_left"]),
    ("character_select", "right", &["bt_right"]),
    ("character_select", "name", &["text00"]),
    (
        "nation_select",
        "nation_button.1",
        &["bt_karus", "nation_karus/btn_karus_selection"],
    ),
    (
        "nation_select",
        "nation_button.2",
        &["bt_elmo", "nation_elmo/btn_elmo_selection"],
    ),
    (
        "nation_select",
        "nation_text.1",
        &["nation_karus/text_karus_notice"],
    ),
    (
        "nation_select",
        "nation_text.2",
        &["nation_elmo/text_elmo_notice"],
    ),
];

/// MAP-198A (Q-2129): the bindings an older front-end screen cannot run without; one left without its control is an
/// error naming it. The select window's `start` is not required where the pinned schema declares GST-104A's
/// `select_or_create`, which the older profiles set.
pub(crate) const OLDER_FRONT_REQUIRED: [(&str, &str); 4] = [
    ("login", "account"),
    ("login", "password"),
    ("character_create", "create"),
    ("character_select", "start"),
];

/// MAP-198A: whether a layout stem (the file name in lower case, without folder or extension) is one of `stems`, an
/// older front-end window's: the stem itself or it with a tail such as `_us` (not the login intro's `_intro`).
pub(crate) fn is_older_front_stem(stems: &[&str], stem: &str) -> bool {
    stems.iter().any(|older| {
        stem == *older
            || stem
                .strip_prefix(older)
                .is_some_and(|tail| tail.starts_with('_') && !tail.starts_with("_intro"))
    })
}

/// MAP-198A (Q-2129, Q-2131, Q-2156): the column of the client's own UI table holding a front-end window's older
/// layout, found by its stem (`OLDER_FRONT_STEMS`; in 1534's table `co_login` 1, `ka_`/`el_charactercreate` 23,
/// `ka_`/`el_characterselect` 24 and `co_nationselect` 55 in 51h's numbering, an older table may hold it elsewhere),
/// in this crate's one-based column numbers: the first column whose layout in either nation row has one of them.
pub(crate) fn older_front_column(window: &str, rows: &[ko_formats::tables::uis::UiRow]) -> Option<usize> {
    let (_, stems) = OLDER_FRONT_STEMS.iter().find(|(name, _)| *name == window)?;
    let width = rows.iter().map(|row| row.paths.len()).max()?;
    (2..width + 2).find(|&column| {
        rows.iter().any(|row| {
            row.path(column).is_some_and(|path| {
                let file = path
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(path)
                    .to_ascii_lowercase();
                let stem = file.strip_suffix(".uif").unwrap_or(&file);
                is_older_front_stem(stems, stem)
            })
        })
    })
}

/// MAP-198 (Q-2185): whether the version's program loads every window from the player's nation's row of the UI table,
/// in game (the v1068-era clients), rather than some windows from one fixed row as 1534 does. Its front end draws the
/// shared create and select windows when it ships them (MAP-198, Q-2257).
pub(crate) fn loads_windows_by_nation(version: ClientVersion) -> bool {
    matches!(
        version,
        ClientVersion::Ko1298 | ClientVersion::Ko1264 | ClientVersion::Ko1268 | ClientVersion::Ko1097
    )
}

/// KOP-030 (Q-2287): whether the version's program asks for a text's point size as a negative height, so the size is
/// the em and a line feed the font's own cell height (51f §2.3), rather than 1534's cell reading.
pub(crate) fn sizes_text_by_em(version: ClientVersion) -> bool {
    matches!(version, ClientVersion::Ko1298 | ClientVersion::Ko1264)
}

/// The registry windows a version draws from another UI-table column than the window's 1534 column, each with it.
pub(crate) fn window_columns(version: ClientVersion) -> &'static [(&'static str, usize)] {
    match version {
        ClientVersion::Ko1534 | ClientVersion::Ko1453 => &[],
        // Q-2142: 1.097's adapted table holds the same columns in 1534's numbering.
        ClientVersion::Ko1298 | ClientVersion::Ko1264 | ClientVersion::Ko1268 | ClientVersion::Ko1097 => {
            &KO1298_WINDOW_COLUMNS
        }
    }
}

/// HUD-032 (Q-1961): the debug texts the 1.298 state bars (the HP bar's layouts, `ka_`/`el_statebar`) carry with no
/// role: the version, the frame rate and the clock (two texts of that ID). No binding maps them, and the stock 1.298
/// frame shows none of them, so they are written hidden (MAP-210, LAY-002). The world list's row arrows, which the stock
/// 1.298 client never shows (GST-059, Q-2263).
const KO1298_START_HIDDEN: &[(&str, &[&str])] = &[
    ("ka_login_intro_us.uif", KO1298_ROW_ARROWS),
    ("el_login_intro_us.uif", KO1298_ROW_ARROWS),
    (
        "ka_statebar_us.uif",
        &["Text_Version", "string_fps", "SystemTime"],
    ),
    (
        "el_statebar_us.uif",
        &["Text_Version", "string_fps", "SystemTime"],
    ),
];

/// GST-059 (Q-2263): one arrow image per row of the 1.298 world list (`Group_ServerList_01`).
const KO1298_ROW_ARROWS: &[&str] = &[
    "img_arrow1",
    "img_arrow2",
    "img_arrow3",
    "img_arrow4",
    "img_arrow5",
    "img_arrow6",
    "img_arrow7",
    "img_arrow8",
    "img_arrow9",
    "img_arrow10",
    "img_arrow11",
    "img_arrow12",
    "img_arrow13",
    "img_arrow14",
    "img_arrow15",
    "img_arrow16",
    "img_arrow17",
    "img_arrow18",
    "img_arrow19",
    "img_arrow20",
];

/// HUD-032 (Q-2142): the 1.097 state bars, named without a tail, carry only the version text of 1.298's three.
const KO1097_START_HIDDEN: &[(&str, &[&str])] = &[
    ("ka_statebar.uif", &["Text_Version"]),
    ("el_statebar.uif", &["Text_Version"]),
    // CONV-071A (Q-2144): the second specialisation's button and text of the class change.
    ("co_changeclass.uif", &["Btn_Class1", "Text_info1"]),
];

/// The layout controls (stock file name, control IDs) a version writes hidden besides MAP-210's.
/// The tail of a version's own layout file names, where 1534 has `_us`: 1.268's are `_en` (`ka_inventory_en.uif`).
fn layout_tail(version: ClientVersion) -> &'static str {
    match version {
        ClientVersion::Ko1268 => "_en",
        _ => crate::index::STOCK_TAIL,
    }
}

/// Whether a layout `file` name (without folder) is the stock layout a rule names, `rule`, as the version names its
/// layouts: the name itself, or a `_us` name under the version's own tail (1.268's `_en`).
pub(crate) fn names_layout(version: ClientVersion, rule: &str, file: &str) -> bool {
    file.eq_ignore_ascii_case(rule)
        || rule.strip_suffix("_us.uif").is_some_and(|stem| {
            let tail = layout_tail(version);
            tail != crate::index::STOCK_TAIL && file.eq_ignore_ascii_case(&format!("{stem}{tail}.uif"))
        })
}

pub(crate) fn start_hidden(version: ClientVersion) -> &'static [(&'static str, &'static [&'static str])] {
    match version {
        ClientVersion::Ko1534 | ClientVersion::Ko1453 => &[],
        ClientVersion::Ko1298 | ClientVersion::Ko1264 | ClientVersion::Ko1268 => KO1298_START_HIDDEN,
        ClientVersion::Ko1097 => KO1097_START_HIDDEN,
    }
}

/// An unnamed text control a version's layout holds where another layout of the same window names it, named by
/// meaning in the converted layout (CONV-062, as MAP-742 names `text_msg`).
pub(crate) struct UnnamedText {
    /// The stock layout file the rule applies to.
    pub(crate) file: &'static str,
    /// The ID of the control's parent.
    pub(crate) parent: &'static str,
    /// The IDs of siblings the parent must also hold.
    pub(crate) siblings: &'static [&'static str],
    /// The ID the control is given.
    pub(crate) name: &'static str,
}

/// CONV-062 (Q-1963): the 1.298 nation-1 inventory's destroy question is an unnamed text under `area_samma`, beside
/// the destroy panel's image and buttons; the nation-2 inventory names it `string_Destroy`.
const KO1298_UNNAMED_TEXTS: &[UnnamedText] = &[UnnamedText {
    file: "ka_inventory_us.uif",
    parent: "area_samma",
    siblings: &["img_Destroy", "btn_Destroy_ok", "btn_Destroy_cancel"],
    name: "string_Destroy",
}];

/// Q-2142: the 1.097 nation-1 inventory holds the same unnamed destroy question, in a file named without a tail.
const KO1097_UNNAMED_TEXTS: &[UnnamedText] = &[UnnamedText {
    file: "ka_inventory.uif",
    parent: "area_samma",
    siblings: &["img_Destroy", "btn_Destroy_ok", "btn_Destroy_cancel"],
    name: "string_Destroy",
}];

/// The unnamed text controls a version names in its converted layouts.
pub(crate) fn unnamed_texts(version: ClientVersion) -> &'static [UnnamedText] {
    match version {
        ClientVersion::Ko1534 | ClientVersion::Ko1453 => &[],
        ClientVersion::Ko1298 | ClientVersion::Ko1264 | ClientVersion::Ko1268 => KO1298_UNNAMED_TEXTS,
        ClientVersion::Ko1097 => KO1097_UNNAMED_TEXTS,
    }
}

/// CONV-062 (GST-059, Q-1948): the 1.298 login screen's server list is flat, one row window `server_{n}` per server,
/// so a group's name is the row's text `List_Server`, not the row window, and its first world's load is the row's
/// cumulative gauge, the images `1` to `12`. The evidence is in `docs/versions/ko1298.md`.
const KO1298_SCREEN_ROLES: &[(&str, &str, &str)] = &[
    (
        "login",
        "group_name.{n}",
        "Group_ServerList_01/server_{n}/List_Server",
    ),
    (
        "login",
        "group_gauge.{n}.{m}",
        "Group_ServerList_01/server_{n}/{m}",
    ),
];

/// The front-end screen roles (window, role, control path) a version maps onto its own controls in place of the
/// 1534 profile's paths.
pub(crate) fn screen_roles(version: ClientVersion) -> &'static [(&'static str, &'static str, &'static str)] {
    match version {
        ClientVersion::Ko1534
        | ClientVersion::Ko1264
        | ClientVersion::Ko1268
        | ClientVersion::Ko1453
        | ClientVersion::Ko1097 => &[],
        ClientVersion::Ko1298 => KO1298_SCREEN_ROLES,
    }
}

/// CONV-062 (Q-2263): the 1.298 creation panels come in from the sides opposite to 1534's (class from the left, race from
/// the right), with the profile default's margins and pacing; race stays the lead (GST-111). `None` keeps the default.
pub(crate) fn create_slide(version: ClientVersion) -> Option<&'static str> {
    match version {
        ClientVersion::Ko1298 => Some(
            "groups = [\n\
             { group = 'class_group', from = 'left', margin = 50, pace = 'own' },\n\
             { group = 'race_group', from = 'right', margin = 50, pace = 'own' },\n\
             { group = 'name_group', from = 'bottom', margin = 30, pace = 'with:class_group' },\n\
             ]",
        ),
        _ => None,
    }
}

/// CONV-062 (GST-052, Q-1949): the 1.298 client draws its 1024 × 768 front scene unscaled and centred, with the account
/// panel and the server list each centred in it.
/// GST-050A (Q-2263): its worlds sorted lightest first. GST-054A (Q-2264): its first notice in the last box.
const KO1298_FRONT_VALUES: &[(&str, FrontValue)] = &[
    ("front.login.centre_panels", FrontValue::Switch(true)),
    ("front.world_list.order", FrontValue::Word("population")),
    ("front.notice.first_last", FrontValue::Switch(true)),
];

/// MAP-198A (Q-2132): an older select window starts the slot's character, or opens create on an empty slot, from a
/// click in its start region (GST-104A).
pub(crate) const OLDER_FRONT_VALUES: &[(&str, FrontValue)] =
    &[("front.select.select_or_create", FrontValue::Switch(true))];

/// GST-050A (Q-2263): an older login's list control sorts its worlds lightest first, as the v1068 client does.
pub(crate) const OLDER_LOGIN_VALUES: &[(&str, FrontValue)] =
    &[("front.world_list.order", FrontValue::Word("population"))];

/// A front value MAP-198B writes: a switch, a word or a string ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrontValue {
    Switch(bool),
    Word(&'static str),
}

impl FrontValue {
    pub(crate) fn to_value(self) -> toml::Value {
        match self {
            Self::Switch(on) => toml::Value::Boolean(on),
            Self::Word(word) => toml::Value::String(word.to_owned()),
        }
    }
}

/// MAP-198B (Q-2258 to Q-2262): the form an older front-end window (MAP-198A) is drawn in when its layouts have the
/// named controls, as the stock 1.264 client draws it: the front values that turn the form on, the roles it binds
/// whatever the form (an empty path leaves a role unbound), and the roles that serve the form alone. A form is written
/// whole or not at all: its values and its roles `with_form` only once the pinned engine declares every one of them,
/// so that no engine gets half a form (Q-2265).
#[derive(Debug)]
pub(crate) struct OlderForm {
    pub(crate) window: &'static str,
    pub(crate) controls: &'static [&'static str],
    pub(crate) values: &'static [(&'static str, FrontValue)],
    pub(crate) roles: &'static [(&'static str, &'static str)],
    pub(crate) with_form: &'static [(&'static str, &'static str)],
}

pub(crate) static OLDER_FORMS: [OlderForm; 4] = [
    // GST-052B: the classic login. Q-2265: each notice window holds one pair, read with n = 1; an engine without the
    // classic form would put several notices into one text.
    OlderForm {
        window: "login",
        controls: &["Group_ServerList", "Group_LogIn"],
        values: &[("front.login.form", FrontValue::Word("classic"))],
        roles: &[("notice.{k}", "Group_Notice_{k}")],
        with_form: &[
            ("world_panel", "Group_ServerList"),
            ("rights", "Text_Rights"),
            ("notice_title.{k}.{n}", "Group_Notice_{k}/text_notice_name"),
            ("notice_body.{k}.{n}", "Group_Notice_{k}/text_notice"),
        ],
    },
    // GST-071A: one page per nation.
    OlderForm {
        window: "nation_select",
        controls: &["nation_karus", "nation_elmo"],
        values: &[("front.nation.pages", FrontValue::Switch(true))],
        roles: &[],
        with_form: &[
            ("page.1", "nation_karus"),
            ("page.2", "nation_elmo"),
            ("next.1", "nation_karus/btn_karus_next"),
            ("next.2", "nation_elmo/btn_elmo_next"),
            ("back.1", "nation_karus/btn_karus_close"),
            ("back.2", "nation_elmo/btn_elmo_close"),
        ],
    },
    // GST-100A and GST-092A: the select window's corners and one information text.
    OlderForm {
        window: "character_select",
        controls: &["text00"],
        values: &[
            ("front.select.form", FrontValue::Word("corners")),
            ("front.select.info", FrontValue::Word("ko.text.1201")),
            ("front.select.empty_hint", FrontValue::Word("ko.text.1202")),
        ],
        roles: &[],
        with_form: &[("info", "text00")],
    },
    // GST-114A: create as its own screen. The favoured stat labels are the layout's own whatever the form; the plain
    // label is drawn beneath and always shows.
    OlderForm {
        window: "character_create",
        controls: &["area_character"],
        values: &[("front.create.form", FrontValue::Word("screen"))],
        roles: &[("stat_favoured.{key}", "img_{key}"), ("stat_plain.{key}", "")],
        with_form: &[("preview_area", "area_character")],
    },
];

/// MAP-198B (Q-2262): the nations' `create_text` with the create screen's form (`OLDER_FORMS`).
pub(crate) const OLDER_CREATE_TEXTS: [(u8, &str); 2] = [(1, "ko.text.6124"), (2, "ko.text.6125")];

/// The front-end profile values (key, value) a version sets in place of the profile's defaults.
pub(crate) fn front_values(version: ClientVersion) -> &'static [(&'static str, FrontValue)] {
    match version {
        ClientVersion::Ko1534 | ClientVersion::Ko1453 => &[],
        // MAP-198A (Q-2195): the older select window's values follow the window, not the version.
        ClientVersion::Ko1264 | ClientVersion::Ko1268 | ClientVersion::Ko1097 => &[],
        ClientVersion::Ko1298 => KO1298_FRONT_VALUES,
    }
}

/// One axis of a version's screen-anchor offset (MAP-126), taken from another registry window's converted layout:
/// the root rect of its nation-1 layout when it has one per nation, as the registry's one place serves every nation.
/// A window without a converted layout gives 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnchorSpan {
    /// 0.
    None,
    /// Up by the window's root height: the anchored window's bottom sits on the top of that bottom-anchored window.
    Above(&'static str),
    /// Down by the window's root height: the anchored window's top sits under that top-anchored window.
    Below(&'static str),
    /// Right to the window's root right x: beside that window, which keeps its layout's own x at the left edge.
    RightOf(&'static str),
}

/// MAP-126. Q-1950: the 1.298 task bar (the command bar, a fixed 1024-wide root with none of HUD-031's stretch
/// controls) is anchored at the bottom, centred, offset 0: the 1.298 client keeps it 1024 wide and centres it at the
/// bottom at any width. Q-1956: the windows the 1534 registry anchors after the task bar are anchored to the screen
/// instead, keeping their 1024 × 768 positions from the left and bottom (or top) edges. `chat` and `info_box` sit at
/// the bottom left just above the bar's height, the info box beside the chat window (x 0 and about 540); the vertical
/// `hotkeys` bar sits at the top left, under the status block (`hp_bar`). Each left-edge anchor also keeps its own
/// layout's x (Q-1777).
const KO1298_WINDOW_ANCHORS: [(&str, &str, [AnchorSpan; 2]); 4] = [
    ("task_bar", "bottom", [AnchorSpan::None, AnchorSpan::None]),
    (
        "chat",
        "bottom-left",
        [AnchorSpan::None, AnchorSpan::Above("task_bar")],
    ),
    (
        "info_box",
        "bottom-left",
        [AnchorSpan::RightOf("chat"), AnchorSpan::Above("task_bar")],
    ),
    (
        "hotkeys",
        "top-left",
        [AnchorSpan::None, AnchorSpan::Below("hp_bar")],
    ),
];

/// The LAY-041 screen anchor (edge, and the offset's x and y spans) a version gives a registry window in place of its
/// 1534 placement, if any.
pub(crate) fn window_anchor(version: ClientVersion, window: &str) -> Option<(&'static str, [AnchorSpan; 2])> {
    let anchors: &[(&str, &str, [AnchorSpan; 2])] = match version {
        ClientVersion::Ko1534 | ClientVersion::Ko1453 => &[],
        // Q-2142: 1.097's HUD windows are 1.298's, drawn from the same columns.
        ClientVersion::Ko1298 | ClientVersion::Ko1264 | ClientVersion::Ko1268 | ClientVersion::Ko1097 => {
            &KO1298_WINDOW_ANCHORS
        }
    };
    anchors
        .iter()
        .find(|(name, _, _)| *name == window)
        .map(|&(_, edge, spans)| (edge, spans))
}

/// The UI-table column a version draws a registry window from when it is not the window's 1534 column.
pub(crate) fn window_column(version: ClientVersion, window: &str) -> Option<usize> {
    window_columns(version)
        .iter()
        .find(|(name, _)| *name == window)
        .map(|(_, column)| *column)
}

/// The `hotkeys.window.layouts` value of a version whose hot-key bar differs from 1534's, if any.
pub(crate) fn hotkey_layouts(version: ClientVersion) -> Option<toml::Value> {
    // Q-2142: 1.097's hot-key bar has 1.298's controls.
    if !matches!(
        version,
        ClientVersion::Ko1298 | ClientVersion::Ko1264 | ClientVersion::Ko1268 | ClientVersion::Ko1097
    ) {
        return None;
    }
    let list = |ids: &[&str]| toml::Value::Array(ids.iter().map(|id| (*id).into()).collect());
    // The page control has no 1.298 counterpart; the binding names 1534's, which the bar lacks (a warning).
    Some(toml::Value::Array(vec![toml::Value::Table(
        toml::Table::from_iter([
            ("slots".to_owned(), list(&KO1298_HOTKEY_SLOTS)),
            ("icons".to_owned(), list(&[])),
            ("names".to_owned(), list(&KO1298_HOTKEY_NAMES)),
            ("counts".to_owned(), list(&KO1298_HOTKEY_SLOTS)),
            ("page".to_owned(), "strpage0".into()),
        ]),
    )]))
}

/// CONV-061: a table file whose header has another known version's layout of that table, rewritten into the 1534
/// layout; `None` for any other file. The studio reads each file before the source's version is settled.
pub(crate) fn adapt_any(key: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    adapt_known(key, bytes).map(|adapted| adapted.bytes)
}

/// A table rewritten into the 1534 layout from the layout its header shows (`adapt_known`).
pub(crate) struct Adapted {
    pub(crate) bytes: Vec<u8>,
    /// The version whose layout it has: `ko1298`, or a later client's layouts (`1861`, `2145`, `2613`).
    pub(crate) layout: String,
    pub(crate) adaptation: Adaptation,
}

/// The versions older than 1534 with layouts of their own (CONV-061).
const OLDER: [ClientVersion; 5] = [
    ClientVersion::Ko1298,
    ClientVersion::Ko1264,
    ClientVersion::Ko1268,
    ClientVersion::Ko1453,
    ClientVersion::Ko1097,
];

/// Every known layout of another version than 1534 a header can tell apart: the 1.298 layouts, and the later
/// layouts (CONV-070) other than 1534's own column list, which the header alone cannot tell from 1534's table.
fn known_layouts() -> impl Iterator<Item = (String, &'static VersionTable)> {
    let older = OLDER.into_iter().flat_map(|version| {
        version
            .tables()
            .iter()
            .map(move |table| (version.to_string(), table))
    });
    let later = LaterLayouts::ALL.into_iter().flat_map(|layouts| {
        layouts
            .tables()
            .iter()
            .filter(|table| {
                table
                    .adaptation()
                    .is_ok_and(|adaptation| adaptation.source != adaptation.target)
            })
            .map(move |table| (layouts.to_string(), table))
    });
    older.chain(later)
}

/// CONV-061, CONV-070: `adapt_any` with the layout it read and how: the table `key` (its stock name) rewritten from
/// the known layout its header has.
pub(crate) fn adapt_known(key: &str, bytes: &[u8]) -> Option<Adapted> {
    let mut tables = known_layouts()
        .filter(|(_, table)| table.files().iter().any(|file| file == key))
        .peekable();
    tables.peek()?;
    let found = tbl::columns(bytes).ok()?;
    tables
        .filter_map(|(layout, table)| Some((layout, table.adaptation().ok()?)))
        .find(|(_, adaptation)| adaptation.source == found)
        .and_then(|(layout, adaptation)| {
            let bytes = tbl::adapt(bytes, &adaptation.source, &adaptation.target, &adaptation.fill).ok()?;
            Some(Adapted {
                bytes,
                layout,
                adaptation,
            })
        })
}

/// CONV-070: why the table `key` (its stock name), of the columns `found`, cannot be read, when it is one of the
/// tables the later layouts cover and its columns are neither 1534's nor any known version's: the table and the first
/// column no known layout of it has at that place. `None` when a known layout reads it.
pub(crate) fn unsettled(key: &str, found: &[Column]) -> Option<String> {
    let covered: Vec<Vec<Column>> = OLDER
        .map(ClientVersion::tables)
        .into_iter()
        .chain(LaterLayouts::ALL.map(LaterLayouts::tables))
        .flatten()
        .filter(|table| table.files().iter().any(|file| file == key))
        .filter_map(|table| table.adaptation().ok())
        .flat_map(|adaptation| [adaptation.source, adaptation.target])
        .collect();
    let later = LaterLayouts::ALL
        .into_iter()
        .flat_map(LaterLayouts::tables)
        .any(|table| table.files().iter().any(|file| file == key));
    if !later || covered.iter().any(|layout| layout == found) {
        return None;
    }
    let settled = covered
        .iter()
        .map(|layout| layout.iter().zip(found).take_while(|(a, b)| a == b).count())
        .max()
        .unwrap_or(0);
    let column = match found.get(settled) {
        Some(column) => format!("column {} (type {})", settled + 1, *column as u32),
        None => format!("the end after column {settled}"),
    };
    Some(format!(
        "CONV-070: {key}: {column} cannot be settled: the table's {} columns have no known layout \
         (1534's, 1.298's or a later client's)",
        found.len()
    ))
}

/// CONV-060, CONV-064: the version a server database's schema shape shows, from its catalog's tables and their
/// columns: `ko1298` when it has the shape of the 1.298 server's database, else `ko1534`. The 1.298 shape, from the
/// two stock databases' catalogs: `MAGIC_TYPE4` holds `ExpPct`, `MAGIC_TYPE6` has no `Nation`, and there is no
/// `K_WARPINFO` and no `K_OBJECTEVENT` (`docs/versions/ko1298.md`).
pub(crate) fn server_version<'a, C: IntoIterator<Item = &'a str>>(
    tables: impl IntoIterator<Item = (&'a str, C)>,
) -> ClientVersion {
    let tables: BTreeMap<String, Vec<String>> = tables
        .into_iter()
        .map(|(name, columns)| {
            (
                name.to_ascii_uppercase(),
                columns.into_iter().map(str::to_ascii_lowercase).collect(),
            )
        })
        .collect();
    let has = |table: &str, column: &str| {
        tables
            .get(table)
            .is_some_and(|columns| columns.iter().any(|c| c == column))
    };
    let ko1298 = has("MAGIC_TYPE4", "exppct")
        && tables.contains_key("MAGIC_TYPE6")
        && !has("MAGIC_TYPE6", "nation")
        && !tables.contains_key("K_WARPINFO")
        && !tables.contains_key("K_OBJECTEVENT");
    if ko1298 {
        ClientVersion::Ko1298
    } else {
        ClientVersion::Ko1534
    }
}

/// CONV-060 (Q-1852): the client's own build, the `Files` value under `[Version]` in its root `Server.ini`, read as
/// text. It is the client's claim: it is shown beside the version and never decides anything. `None` without the file
/// or the value; nothing else of the file is kept.
pub(crate) fn client_says(index: &ClientIndex) -> Option<String> {
    let mut bytes = Vec::new();
    index
        .open_server_version()
        .ok()?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    version_files_text(&bytes).ok().flatten()
}

/// CONV-060 (Q-1852): a client's version as the studio shows it: the detected version with the client's own build
/// beside it, and for an unknown client the version it converts as: `unknown (client says 1861), converts as
/// ko1534`, `ko1298 (client says 1299)`. Without a build, the version alone.
pub(crate) fn version_line(detected: Version, says: Option<&str>) -> String {
    match (detected, says) {
        (version, None) => version.to_string(),
        (version, Some(says)) if version.converts_as() != version => {
            format!(
                "{version} (client says {says}), converts as {}",
                ClientVersion::Ko1534
            )
        }
        (version, Some(says)) => format!("{version} (client says {says})"),
    }
}

/// CONV-060: the version the fingerprints settle for a client, or why none matches.
pub(crate) fn detect(index: &ClientIndex) -> Result<ClientVersion, String> {
    let mut first_miss = None;
    for fingerprint in crate::studio::detect::fingerprints() {
        let Some(version) = ClientVersion::from_studio(fingerprint.version) else {
            continue;
        };
        match miss(index, &fingerprint.files, &fingerprint.tables) {
            None => return Ok(version),
            Some(miss) => {
                first_miss.get_or_insert(format!("not {version}: {miss}"));
            }
        }
    }
    Err(first_miss.unwrap_or_else(|| "no fingerprint matches".into()))
}

/// Whether a report's `client_detected` names no version `convert` reads in its own layouts: an unknown client
/// (CONV-060) or a later one (CONV-065), which convert as ko1534.
pub(crate) fn converted_as_assumed(detected: &str) -> bool {
    Version::from_id(detected).is_none_or(|version| version.converts_as() != version)
}

/// CONV-065 (Q-2135): the later client whose fingerprint the client matches, if any: one `convert` reads as ko1534.
pub(crate) fn detect_later(index: &ClientIndex) -> Option<Version> {
    crate::studio::detect::fingerprints()
        .iter()
        .filter(|fingerprint| {
            fingerprint.version != Version::Unknown
                && ClientVersion::from_studio(fingerprint.version).is_none()
        })
        .find(|fingerprint| miss(index, &fingerprint.files, &fingerprint.tables).is_none())
        .map(|fingerprint| fingerprint.version)
}

/// CONV-060: settles the client version `convert` reads (`--client-version`, else the detected version, else
/// ko1534, the profile's own) and sets the index to it. Returns what the report records, `None` for a ko1534 client
/// no option overrides, whose report stays as it was.
pub(crate) fn settle(
    index: &mut ClientIndex,
    client: Option<ClientVersion>,
    server: Option<ClientVersion>,
    server_detected: Option<ClientVersion>,
) -> Option<VersionReport> {
    let detected = detect(index);
    let used = client.or(detected.as_ref().ok().copied()).unwrap_or_default();
    index.set_version(used);
    if used == ClientVersion::Ko1534
        && detected.is_ok()
        && client.is_none()
        && server.is_none()
        && server_detected.is_none_or(|version| version == ClientVersion::Ko1534)
    {
        return None;
    }
    let mut warnings = Vec::new();
    // CONV-065 (Q-2135): a later client is named, and converts as ko1534 until its layouts are settled.
    let later = detected.is_err().then(|| detect_later(index)).flatten();
    // CONV-060 (Q-1830): a client matching no fingerprint converts as ko1534, and the report says it was assumed.
    match (client, &detected, later) {
        (None, Err(_), Some(later)) => warnings.push(format!(
            "the client is {later}, which converts as ko1534 until its layouts are settled (CONV-065)"
        )),
        (None, Err(miss), None) => warnings.push(format!(
            "no fingerprint matches the client ({miss}); converted as ko1534, an assumed version"
        )),
        _ => {}
    }
    if let Some(forced) = client {
        match &detected {
            Ok(found) if *found != forced => warnings.push(format!(
                "--client-version {forced}: the client's fingerprints match {found}; reading it as {forced}"
            )),
            Err(miss) => warnings.push(format!(
                "--client-version {forced}: no fingerprint matches the client ({miss}); reading it as {forced}"
            )),
            Ok(_) => {}
        }
    }
    // CONV-064: the server data's tables are read by name, in one layout for every version; the version names the
    // schema the data has (`server_version`), or the option's.
    if let (Some(forced), Some(found)) = (server, server_detected)
        && forced != found
    {
        warnings.push(format!(
            "--server-version {forced}: the server data's schema matches {found}; recording it as {forced}"
        ));
    }
    let server_used = server_detected.map(|found| server.unwrap_or(found));
    let names = |table: &VersionTable, columns: &dyn Fn(&crate::index::AdaptedTable) -> &Vec<usize>| {
        let adapted = index.adapted(table.file)?;
        let names = crate::raw_table::column_names(table.file)?;
        let list: Vec<String> = columns(adapted)
            .iter()
            .map(|column| {
                names
                    .get(*column)
                    .cloned()
                    .unwrap_or_else(|| format!("column {column}"))
            })
            .collect();
        (!list.is_empty()).then(|| (table.file.to_owned(), list))
    };
    let columns_absent = used
        .tables()
        .iter()
        .filter_map(|table| names(table, &|adapted| &adapted.absent))
        .collect();
    let columns_derived = used
        .tables()
        .iter()
        .filter_map(|table| names(table, &|adapted| &adapted.derived))
        .collect();
    // CONV-065: what a client of no known version is made of.
    let formats = if detected.is_err() {
        crate::formats::found(index)
    } else {
        BTreeMap::new()
    };
    Some(VersionReport {
        client: used,
        client_detected: match (&detected, later) {
            (Ok(version), _) => version.as_str(),
            (Err(_), Some(later)) => later.as_str(),
            (Err(_), None) => "unknown",
        }
        .to_owned(),
        client_detail: detected.err().filter(|_| later.is_none()),
        client_says: client_says(index),
        server: server_used,
        server_detected: server_detected.map(|version| version.as_str().to_owned()),
        columns_absent,
        columns_derived,
        hud: None,
        screen_roles_mapped: BTreeMap::new(),
        screen_roles_waiting: BTreeMap::new(),
        screen_roles_off: BTreeMap::new(),
        splash_groups_off: BTreeSet::new(),
        select_scenes_absent: BTreeSet::new(),
        look: None,
        select_rigs_absent: BTreeSet::new(),
        effects_dropped: BTreeSet::new(),
        formats,
        later: None,
        warnings,
    })
}

fn miss(index: &ClientIndex, files: &[String], tables: &BTreeMap<String, Vec<u32>>) -> Option<String> {
    if let Some(file) = files.iter().find(|file| index.lookup(file).is_none()) {
        return Some(format!("{file} is missing"));
    }
    for (file, layout) in tables {
        let Some(found) = index.lookup(file) else {
            return Some(format!("{file} is missing"));
        };
        let read = |limit: u64| {
            let mut bytes = Vec::new();
            index
                .open_stored(found)
                .and_then(|opened| opened.take(limit).read_to_end(&mut bytes))
                .and_then(|_| tbl::columns(&bytes))
        };
        // The 1534 header is in the first bytes; a later container (51g §1.5) unwraps only whole, within the table
        // reader's limit.
        match read(4 + 4 * 1024).or_else(|_| read(16 << 20)) {
            Err(_) => return Some(format!("{file} is not a readable table")),
            Ok(columns)
                if columns
                    .iter()
                    .map(|column| *column as u32)
                    .ne(layout.iter().copied()) =>
            {
                return Some(format!(
                    "{file} has {} columns of other types than the fingerprint's {}",
                    columns.len(),
                    layout.len()
                ));
            }
            Ok(_) => {}
        }
    }
    None
}

/// What the report records of the versions used (CONV-060).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct VersionReport {
    pub(crate) client: ClientVersion,
    /// The version the fingerprints settled, `unknown` when none matched.
    pub(crate) client_detected: String,
    /// Why no fingerprint matched, when none did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) client_detail: Option<String>,
    /// CONV-060 (Q-1852): the client's own build from its `Server.ini`, shown beside the version as its claim.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) client_says: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) server: Option<ClientVersion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) server_detected: Option<String>,
    /// CONV-061: per table, the 1534 columns the version lacks (null in its `ko/` table) and those derived.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) columns_absent: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) columns_derived: BTreeMap<String, Vec<String>>,
    /// CONV-062 (Q-1836): the HUD windows left out, the controls mapped or turned off and the features turned off.
    #[serde(skip_serializing_if = "Option::is_none", flatten)]
    pub(crate) hud: Option<crate::profile::older_hud::HudReport>,
    /// CONV-062 (Q-1948): per front-end screen, each role mapped onto the version's own control, with its path.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) screen_roles_mapped: BTreeMap<String, BTreeMap<String, String>>,
    /// CONV-062 (Q-1948): per front-end screen, each role the version maps that the pinned engine does not declare,
    /// with the path it waits to be written with.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) screen_roles_waiting: BTreeMap<String, BTreeMap<String, String>>,
    /// CONV-062 (Q-1840): per front-end screen, each role turned off because no layout of the screen has its path.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) screen_roles_off: BTreeMap<String, BTreeSet<String>>,
    /// CONV-062 (Q-1840): each splash group left out because the splash window lacks it.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) splash_groups_off: BTreeSet<String>,
    /// CONV-062 (Q-1836): each skill effect left out because its target is missing in the client: `<skill> <order>`.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) effects_dropped: BTreeSet<String>,
    /// CONV-062 (Q-2111): the select scenes left out because the client has no zone row for either.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) select_scenes_absent: BTreeSet<String>,
    /// CONV-075: the version each look layer took, when either took another client's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) look: Option<LookVersions>,
    /// CONV-062 (Q-2113): the select rigs left out with the select scenes.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) select_rigs_absent: BTreeSet<String>,
    /// CONV-065: for a client no fingerprint matches, the formats found, each with its file count.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) formats: BTreeMap<String, usize>,
    /// CONV-070: for a run on a later client, the layouts its tables were read in and, per table, the 1534 columns it
    /// lacks and its own columns left out (Q-2295).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) later: Option<LaterReport>,
    /// Override warnings, moved into the report's warnings.
    #[serde(skip)]
    pub(crate) warnings: Vec<String>,
}

impl VersionReport {
    /// CONV-065 (Q-2163): whether the client was detected as a later version without rules of its own (2145, the
    /// Steam client), which converts as ko1534.
    pub(crate) fn later_without_rules(&self) -> bool {
        later_without_rules(&self.client_detected)
    }
}

/// CONV-065 (Q-2163): whether the version `id` is a later version without rules of its own.
pub(crate) fn later_without_rules(id: &str) -> bool {
    Version::from_id(id)
        .is_some_and(|version| version != Version::Unknown && ClientVersion::from_studio(version).is_none())
}

/// CONV-075: the version the `front_end` and the `hud` layer each took.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct LookVersions {
    pub(crate) front_end: ClientVersion,
    pub(crate) hud: ClientVersion,
    /// CONV-072 (Q-2300): the windows are ko1534's over a base detected as a later version, a stopgap until later
    /// clients have layouts of their own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) stopgap: bool,
}

/// CONV-070: what the character studio's run on a later client reports of its layouts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct LaterReport {
    pub(crate) layouts: LaterLayouts,
    pub(crate) tables: BTreeMap<String, crate::index::AdaptedColumns>,
    /// CONV-060 (Q-2298): each untailed table read in place of a tailed one the client lacks, with the stock name it
    /// stands in for.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) stand_ins: BTreeMap<String, String>,
    /// CONV-076 (Q-2357): where its quest set came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) quests: Option<QuestReport>,
}

/// CONV-076 (Q-2357): where a later base's quest set came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct QuestReport {
    /// `hud client` (the `hud` look's source), `quest client` (`--quest-client`) or `none`.
    pub(crate) source: &'static str,
    /// Why there is none, when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
    /// How many of the set's twelve tables the source holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tables: Option<usize>,
    /// Where the pictures the set names were found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pictures: Option<crate::index::QuestPictures>,
    /// Q-2621: the items the base lacks that the quest source gives it, each once with its quests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) items: Vec<crate::raw_table::QuestItem>,
    /// Q-2621: why the source gives no items, when it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) items_refused: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::Path};

    /// Q-2155: a rule naming a `_us` layout applies to 1.268's `_en` layout of that name, and only for 1.268.
    #[test]
    fn q_2155_rules_name_1268s_en_layouts() {
        assert!(names_layout(
            ClientVersion::Ko1268,
            "ka_inventory_us.uif",
            "ka_inventory_en.uif"
        ));
        assert!(names_layout(
            ClientVersion::Ko1268,
            "ka_inventory_us.uif",
            "KA_Inventory_us.uif"
        ));
        assert!(!names_layout(
            ClientVersion::Ko1264,
            "ka_inventory_us.uif",
            "ka_inventory_en.uif"
        ));
        assert!(!names_layout(
            ClientVersion::Ko1268,
            "ka_inventory.uif",
            "ka_inventory_en.uif"
        ));
        assert!(!names_layout(
            ClientVersion::Ko1268,
            "ka_inventory_us.uif",
            "el_inventory_en.uif"
        ));
    }

    /// MAP-198A (Q-2156): an older front-end window is found by its stem in the client's own UI table, wherever the
    /// table holds it, with a tail such as `_us` or `_en`; the login intro is not the login, and a missing stem is no
    /// column.
    #[test]
    fn map_198a_older_front_windows_are_found_by_stem_q_2156() {
        let row = |nation, paths: &[&str]| ko_formats::tables::uis::UiRow {
            nation,
            paths: paths.iter().map(|path| path.to_string()).collect(),
        };
        let rows = [
            row(
                1,
                &[
                    "UI\\co_login_intro_en.uif",
                    "",
                    "UI\\Co_Login_en.uif",
                    "ui\\ka_characterselect.uif",
                ],
            ),
            row(
                2,
                &[
                    "UI\\co_login_intro_en.uif",
                    "",
                    "UI\\Co_Login_en.uif",
                    "ui\\el_characterselect.uif",
                ],
            ),
        ];
        assert_eq!(older_front_column("login", &rows), Some(4));
        assert_eq!(older_front_column("character_select", &rows), Some(5));
        assert_eq!(older_front_column("nation_select", &rows), None);
        assert_eq!(older_front_column("hp_bar", &rows), None);
    }

    use ko_formats::tbl::{Cell, Table};

    use super::*;
    use crate::{
        report::{Report, RunOptions},
        test_support::{sparse_tbl, tbl, write_program},
        writer::Package,
    };

    /// A synthetic client holding the program and every table of `version`'s fingerprint, each with one row keyed 1.
    fn fingerprinted(root: &Path, version: Version) {
        write_program(root);
        let fingerprint = crate::studio::detect::fingerprints()
            .iter()
            .find(|fingerprint| fingerprint.version == version)
            .unwrap();
        for (file, layout) in &fingerprint.tables {
            let columns: Vec<Column> = layout.iter().map(|code| column(*code).unwrap()).collect();
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, sparse_tbl(&columns, &[&[(1, 1)]])).unwrap();
        }
    }

    /// CONV-060: each version's synthetic client is detected as that version, and only its own fingerprint matches.
    #[test]
    fn conv_060_each_fingerprint_matches_only_its_own_version() {
        let versions = [
            Version::Ko1534,
            Version::Ko1298,
            Version::Ko1264,
            Version::Ko1268,
            Version::Ko1453,
            Version::Ko1097,
        ];
        for version in versions {
            let root = tempfile::tempdir().unwrap();
            fingerprinted(root.path(), version);
            let index = ClientIndex::build(root.path()).unwrap();
            assert_eq!(
                detect(&index),
                Ok(ClientVersion::from_studio(version).unwrap()),
                "{version}"
            );
            for other in versions.into_iter().filter(|&other| other != version) {
                let fingerprint = crate::studio::detect::fingerprints()
                    .iter()
                    .find(|fingerprint| fingerprint.version == other)
                    .unwrap();
                assert!(
                    miss(&index, &fingerprint.files, &fingerprint.tables).is_some(),
                    "a {version} client matches {other}"
                );
            }
        }
    }

    /// CONV-065 (Q-2135): each later client's synthetic client matches its own fingerprint only, converts as ko1534,
    /// and its report names it, with a warning that it converts as ko1534 in place of the assumed-version one.
    #[test]
    fn conv_065_later_clients_are_named_and_convert_as_1534() {
        let later = [
            Version::Ko1705,
            Version::Ko1861,
            Version::Ko2145,
            Version::Ko2613,
            Version::UskoSteam,
        ];
        let every: Vec<_> = crate::studio::detect::fingerprints()
            .iter()
            .map(|fingerprint| fingerprint.version)
            .collect();
        for version in later {
            let root = tempfile::tempdir().unwrap();
            fingerprinted(root.path(), version);
            let mut index = ClientIndex::build(root.path()).unwrap();
            assert!(detect(&index).is_err(), "{version}");
            assert_eq!(detect_later(&index), Some(version));
            for other in every.iter().filter(|&&other| other != version) {
                let fingerprint = crate::studio::detect::fingerprints()
                    .iter()
                    .find(|fingerprint| fingerprint.version == *other)
                    .unwrap();
                assert!(
                    miss(&index, &fingerprint.files, &fingerprint.tables).is_some(),
                    "a {version} client matches {other}"
                );
            }
            let report = settle(&mut index, None, None, None).unwrap();
            assert_eq!(
                (report.client, report.client_detected.as_str()),
                (ClientVersion::Ko1534, version.as_str())
            );
            assert!(report.client_detail.is_none());
            assert!(converted_as_assumed(&report.client_detected));
            assert!(report.warnings.iter().any(|warning| {
                warning == &format!("the client is {version}, which converts as ko1534 until its layouts are settled (CONV-065)")
            }));
            assert!(
                !report
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("assumed version"))
            );
            assert_eq!(version.converts_as(), Version::Ko1534);
            assert_eq!(Version::from_id(version.as_str()), Some(version));
        }
        assert!(!converted_as_assumed("ko1298"));
        assert!(converted_as_assumed("unknown"));
    }

    /// CONV-065 (Q-2163): in a client detected as a later version without rules of its own, a file its reader refuses
    /// is unknown (not yet supported), not failed, and the run exits 0; in a 1534 client the same file fails.
    #[test]
    fn conv_065_q_2163_a_later_clients_refused_files_are_unknown() {
        for (version, code) in [(Version::Ko2145, 0), (Version::Ko1534, 1)] {
            let temp = tempfile::tempdir().unwrap();
            let (client, out) = (temp.path().join("client"), temp.path().join("out"));
            fingerprinted(&client, version);
            std::fs::create_dir_all(client.join("ui")).unwrap();
            std::fs::write(client.join("ui/broken.dxt"), b"not a texture").unwrap();
            let args = [
                "cs-convert",
                "convert",
                "--client",
                client.to_str().unwrap(),
                "--out",
                out.to_str().unwrap(),
            ]
            .into_iter()
            .map(std::ffi::OsString::from)
            .chain(["--all", "--only", "texture", "--jobs", "1"].map(Into::into));
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            let exit = crate::cli::run(&crate::test_support::registry(), args, &mut stdout, &mut stderr);
            assert_eq!(exit, code, "{version}: {}", String::from_utf8_lossy(&stderr));
            let report: serde_json::Value =
                serde_json::from_slice(&std::fs::read(out.join("report.json")).unwrap()).unwrap();
            let refused = |list: &str| {
                report[list].as_array().map_or(0, |entries| {
                    entries
                        .iter()
                        .filter(|entry| entry["file"] == "ui/broken.dxt")
                        .count()
                })
            };
            let texture = &report["kinds"]["texture"];
            if version == Version::Ko2145 {
                assert_eq!((refused("unknown_files"), refused("errors")), (1, 0));
                assert_eq!(
                    (&texture["unknown"], &texture["failed"]),
                    (&serde_json::json!(1), &serde_json::json!(0))
                );
            } else {
                assert_eq!((refused("unknown_files"), refused("errors")), (0, 1));
                assert!(texture.get("unknown").is_none());
                assert_eq!(texture["failed"], 1);
            }
        }
    }

    /// CONV-065 (Q-2216): a client detected as a later version whose later layouts do not read (1.705) still gets
    /// the profile's catalog of classes, which its forms name; a 1534 client without a skill table does not.
    #[test]
    fn conv_065_q_2216_a_later_version_keeps_the_classes() {
        for (version, written) in [(Version::Ko1705, true), (Version::Ko1534, false)] {
            let temp = tempfile::tempdir().unwrap();
            let (client, out) = (temp.path().join("client"), temp.path().join("out"));
            fingerprinted(&client, version);
            let args = ["cs-convert", "convert", "--client"]
                .map(std::ffi::OsString::from)
                .into_iter()
                .chain([
                    client.into_os_string(),
                    "--out".into(),
                    out.clone().into_os_string(),
                ])
                .chain(["--jobs", "1"].map(Into::into));
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            crate::cli::run(&crate::test_support::registry(), args, &mut stdout, &mut stderr);
            let report: serde_json::Value =
                serde_json::from_slice(&std::fs::read(out.join("report.json")).unwrap()).unwrap();
            if written {
                assert_eq!(report["versions"]["client_detected"], version.to_string());
                assert!(
                    report["versions"].get("later").is_none(),
                    "{}",
                    report["versions"]
                );
            }
            let classes = out.join(crate::writer::PACKAGE_NAME).join("tables/classes.toml");
            assert_eq!(classes.is_file(), written, "{version}");
        }
    }

    /// CONV-065 (Q-2163, Q-2216): in a whole run of a later client, a table in another layout than its reader's is
    /// unknown (not yet supported), not damaged, named by the client's own file; in a 1534 client the same table fails
    /// at the read stage.
    #[test]
    fn conv_065_q_2216_a_later_clients_wrong_layout_table_is_unknown() {
        // The Steam client's tables carry its own tail; its refusal names the file as it is (Q-2217).
        for (version, table) in [
            (Version::Ko2145, "data/item_ext_9_us.tbl"),
            (Version::UskoSteam, "data/item_ext_9_st.tbl"),
            (Version::Ko1534, "data/item_ext_9_us.tbl"),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let (client, out) = (temp.path().join("client"), temp.path().join("out"));
            fingerprinted(&client, version);
            let wrong_layout = sparse_tbl(&[Column::U32, Column::U32], &[&[(1, 1)]]);
            std::fs::write(client.join(table), wrong_layout).unwrap();
            let args = ["cs-convert", "convert", "--client"]
                .map(std::ffi::OsString::from)
                .into_iter()
                .chain([
                    client.into_os_string(),
                    "--out".into(),
                    out.clone().into_os_string(),
                ])
                .chain(["--jobs", "1"].map(Into::into));
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            crate::cli::run(&crate::test_support::registry(), args, &mut stdout, &mut stderr);
            let report: serde_json::Value =
                serde_json::from_slice(&std::fs::read(out.join("report.json")).unwrap()).unwrap();
            let listed = |list: &str| {
                report[list].as_array().map_or(0, |entries| {
                    entries.iter().filter(|entry| entry["file"] == table).count()
                })
            };
            let expected = if version == Version::Ko1534 {
                (0, 1)
            } else {
                (1, 0)
            };
            assert_eq!(
                (listed("unknown_files"), listed("errors")),
                expected,
                "{version}: {}",
                report["errors"]
            );
        }
    }

    #[test]
    fn conv_060_fingerprints_settle_the_version_and_a_contradicting_option_warns() {
        let old = tempfile::tempdir().unwrap();
        fingerprinted(old.path(), Version::Ko1298);
        let current = tempfile::tempdir().unwrap();
        fingerprinted(current.path(), Version::Ko1534);
        let mut old = ClientIndex::build(old.path()).unwrap();
        let mut current = ClientIndex::build(current.path()).unwrap();
        assert_eq!(detect(&old), Ok(ClientVersion::Ko1298));
        assert_eq!(detect(&current), Ok(ClientVersion::Ko1534));

        // A 1534 client read as detected keeps its report as it was.
        assert_eq!(settle(&mut current, None, None, None), None);
        assert_eq!(current.version(), ClientVersion::Ko1534);
        let found = settle(&mut old, None, None, None).unwrap();
        assert_eq!(found.client, ClientVersion::Ko1298);
        assert_eq!(found.client_detected, "ko1298");
        assert!(found.warnings.is_empty());
        assert_eq!(old.version(), ClientVersion::Ko1298);
        assert_eq!(
            found.columns_absent["data/cloak.tbl"],
            ["clan_points", "cloak_class"]
        );
        assert_eq!(
            found.columns_derived["data/skill_magic_main_us.tbl"],
            ["icon_number"]
        );

        // An option the files contradict is a warning, and the option is used.
        let forced = settle(&mut old, Some(ClientVersion::Ko1534), None, None).unwrap();
        assert_eq!(forced.client, ClientVersion::Ko1534);
        assert_eq!(forced.warnings.len(), 1);
        assert_eq!(old.version(), ClientVersion::Ko1534);
        let forced = settle(
            &mut current,
            Some(ClientVersion::Ko1298),
            None,
            Some(ClientVersion::Ko1534),
        )
        .unwrap();
        assert_eq!(forced.warnings.len(), 1);
        assert_eq!(forced.server, Some(ClientVersion::Ko1534));

        // A client matching no fingerprint is unknown, naming the first miss, and is read as ko1534 with a warning
        // that says the version was assumed.
        let empty = tempfile::tempdir().unwrap();
        let mut empty = ClientIndex::build(empty.path()).unwrap();
        assert!(
            detect(&empty)
                .unwrap_err()
                .contains("knightonline.exe is missing")
        );
        let assumed = settle(&mut empty, None, None, None).unwrap();
        assert_eq!(assumed.client, ClientVersion::Ko1534);
        assert_eq!(assumed.client_detected, "unknown");
        assert!(assumed.warnings[0].contains("assumed"), "{:?}", assumed.warnings);
        assert_eq!(empty.version(), ClientVersion::Ko1534);
    }

    /// CONV-060 (Q-1852): the client's own build is read from a synthetic `Server.ini` as text and shown beside the
    /// version; a missing file and a missing value each show the version alone, and the build never decides the
    /// version.
    #[test]
    fn conv_060_the_clients_own_build_shows_beside_the_version() {
        let old = tempfile::tempdir().unwrap();
        fingerprinted(old.path(), Version::Ko1298);
        std::fs::write(
            old.path().join("Server.ini"),
            "[Server]\r\nIP0=example.invalid\r\n[Version]\r\nFiles=1299\r\n",
        )
        .unwrap();
        let mut index = ClientIndex::build(old.path()).unwrap();
        assert_eq!(client_says(&index).as_deref(), Some("1299"));
        let report = settle(&mut index, None, None, None).unwrap();
        assert_eq!(report.client_says.as_deref(), Some("1299"));
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["client_says"], "1299");
        assert!(!json.to_string().contains("example.invalid"));
        assert_eq!(
            version_line(Version::Ko1298, report.client_says.as_deref()),
            "ko1298 (client says 1299)"
        );

        // A build that names a later client decides nothing: an unknown client still converts as ko1534.
        let unknown = tempfile::tempdir().unwrap();
        std::fs::write(unknown.path().join("Server.ini"), "[Version]\nFiles=1861\n").unwrap();
        let mut index = ClientIndex::build(unknown.path()).unwrap();
        let report = settle(&mut index, None, None, None).unwrap();
        assert_eq!(
            (report.client, report.client_detected.as_str()),
            (ClientVersion::Ko1534, "unknown")
        );
        assert_eq!(
            version_line(Version::Unknown, report.client_says.as_deref()),
            "unknown (client says 1861), converts as ko1534"
        );

        // No file, and a file without the value: the version alone, and no field in the report.
        let bare = tempfile::tempdir().unwrap();
        fingerprinted(bare.path(), Version::Ko1298);
        let mut index = ClientIndex::build(bare.path()).unwrap();
        let report = settle(&mut index, None, None, None).unwrap();
        assert_eq!(report.client_says, None);
        assert!(
            serde_json::to_value(&report)
                .unwrap()
                .get("client_says")
                .is_none()
        );
        assert_eq!(version_line(Version::Ko1298, None), "ko1298");
        std::fs::write(bare.path().join("Server.ini"), "[Version]\nOther=3\n").unwrap();
        let index = ClientIndex::build(bare.path()).unwrap();
        assert_eq!(client_says(&index), None);
        assert_eq!(version_line(Version::Unknown, None), "unknown");
    }

    /// CONV-065: a later client is unknown, converts as ko1534 with the assumption reported, and the report counts
    /// the formats found: its packs by form, its textures, layouts and tables by version or container.
    #[test]
    fn conv_065_a_later_client_reports_its_formats_and_converts_as_ko1534() {
        use crate::test_support::{
            PackForm, later_container_table, pack, version_3_layout, version_7_texture,
        };

        let client = tempfile::tempdir().unwrap();
        fingerprinted(client.path(), Version::Ko1534);
        std::fs::write(client.path().join("data/zones.tbl"), later_container_table()).unwrap();
        pack(
            client.path(),
            "UI",
            PackForm::B,
            &[
                ("co_later.uif", &version_3_layout()),
                ("locked.dxt", &version_7_texture()),
            ],
        );
        let mut index = ClientIndex::build(client.path()).unwrap();
        let assumed = settle(&mut index, None, None, None).unwrap();
        assert_eq!(
            (assumed.client, assumed.client_detected.as_str()),
            (ClientVersion::Ko1534, "unknown")
        );
        assert!(assumed.warnings[0].contains("assumed"), "{:?}", assumed.warnings);
        let tables = crate::studio::detect::fingerprints()[0].tables.len();
        assert_eq!(
            assumed.formats,
            [
                ("layout node version 3", 1),
                ("pack index form B", 1),
                ("table container 51g §1.2", tables - 1),
                ("table container 51g §1.5", 1),
                ("texture version 7", 1),
            ]
            .map(|(label, count)| (label.to_owned(), count))
            .into()
        );
        // A client a fingerprint matches carries no such list.
        let known = tempfile::tempdir().unwrap();
        fingerprinted(known.path(), Version::Ko1298);
        let mut index = ClientIndex::build(known.path()).unwrap();
        assert!(settle(&mut index, None, None, None).unwrap().formats.is_empty());
    }

    /// CONV-064: the server database's version by its schema shape.
    #[test]
    fn conv_064_the_server_schema_shape_names_its_version() {
        let ko1298 = [
            ("MAGIC_TYPE4", vec!["iNum", "ExpPct"]),
            ("magic_type6", vec!["iNum"]),
            ("K_MONSTER", vec!["sSid"]),
        ];
        let version = |tables: &[(&str, Vec<&str>)]| {
            server_version(
                tables
                    .iter()
                    .map(|(name, columns)| (*name, columns.iter().copied())),
            )
        };
        assert_eq!(version(&ko1298), ClientVersion::Ko1298);
        let mut ko1534 = ko1298.to_vec();
        ko1534[1].1.push("Nation");
        assert_eq!(version(&ko1534), ClientVersion::Ko1534);
        let mut warps = ko1298.to_vec();
        warps.push(("K_WARPINFO", vec!["WarpID"]));
        assert_eq!(version(&warps), ClientVersion::Ko1534);
        assert_eq!(version(&[]), ClientVersion::Ko1534);
    }

    /// CONV-061: a 1.298 table reads in the 1534 layout: its columns where they are, the absent 1534 columns as zero
    /// for the converter's steps and null in the `ko/` table, the derived icon number from the skill ID. A table in
    /// another layout than the version's is refused naming the layout.
    #[test]
    fn conv_061_a_ko1298_table_reads_in_the_1534_layout() {
        let client = tempfile::tempdir().unwrap();
        let data = client.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let cloak = crate::studio::expand::layout("u32 s u32 u32 u8").unwrap();
        std::fs::write(
            data.join("cloak.tbl"),
            tbl(
                &cloak,
                &[vec![
                    Cell::U32(101),
                    Cell::String(b"a".to_vec()),
                    Cell::U32(5),
                    Cell::U32(0),
                    Cell::U8(2),
                ]],
            ),
        )
        .unwrap();
        let skills = crate::studio::expand::layout(KO1298_TABLES[4].layout).unwrap();
        std::fs::write(
            data.join("skill_magic_main_us.tbl"),
            sparse_tbl(&skills, &[&[(1, 101_001), (16, 7)]]),
        )
        .unwrap();
        let zones = crate::studio::expand::layout("u32 8×s i32 i32 s s i32 s f32 s 4×u32 s i32 s s").unwrap();
        std::fs::write(data.join("zones.tbl"), sparse_tbl(&zones, &[&[(1, 10)]])).unwrap();
        let mut index = ClientIndex::build(client.path()).unwrap();
        index.set_version(ClientVersion::Ko1298);

        let read = |key: &str| Table::read(index.open(key).unwrap()).unwrap();
        let table = read("data/cloak.tbl");
        assert_eq!(table.columns.len(), 7);
        assert_eq!(
            table.rows[&101],
            [
                Cell::U32(101),
                Cell::String(b"a".to_vec()),
                Cell::U32(5),
                Cell::U32(0),
                Cell::U8(2),
                Cell::U32(0),
                Cell::U8(0),
            ]
        );
        let table = read("data/skill_magic_main_us.tbl");
        assert_eq!(table.columns.len(), 33);
        assert_eq!(table.rows[&101_001][15], Cell::I32(7));
        assert_eq!(table.rows[&101_001][32], Cell::U32(101_001));
        // A zone table in the 1534 layout is not the 1.298 layout.
        let refused = index.open("data/zones.tbl").unwrap_err();
        assert!(refused.to_string().contains("KOP-010"), "{refused}");

        let mut report = Report::new(RunOptions::default(), Default::default(), BTreeMap::new());
        let sources = crate::raw_table::Sources::load(&index, &mut report);
        let errors: BTreeSet<_> = report.errors.iter().map(|error| error.file.as_str()).collect();
        assert_eq!(errors, BTreeSet::from(["data/zones.tbl"]));
        let mut package = Package::default();
        sources.write(&mut report, &mut package).unwrap();
        let asset = |id: &str| {
            let bytes = &package.asset(&id.parse().unwrap()).unwrap().bytes;
            toml::from_slice::<toml::Table>(bytes).unwrap()
        };
        let rows = asset("tables/ko/cloak.toml");
        let row = rows["row"][0].as_table().unwrap();
        assert_eq!(row["gold_price"].as_integer(), Some(5));
        assert!(!row.contains_key("clan_points") && !row.contains_key("cloak_class"));
        let schema = asset(&cs_profile::schema_file_id("ko/cloak"));
        let nullable: Vec<_> = schema["column"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|column| column.get("nullable").and_then(toml::Value::as_bool) == Some(true))
            .filter_map(|column| column["name"].as_str())
            .filter(|name| !name.ends_with("_ref"))
            .collect();
        assert_eq!(nullable, ["clan_points", "cloak_class"]);
        let skills = asset("tables/ko/skill_magic_main.toml");
        assert_eq!(skills["row"][0]["icon_number"].as_integer(), Some(101_001));
        // CONV-062: the package records the client version.
        let client = asset("tables/ko/client.toml");
        assert_eq!(client["row"][0]["client_version"].as_str(), Some("ko1298"));
    }

    /// CONV-063: a file damaged in the client's version as shipped is a warning, not an error; in another version
    /// the same file fails.
    #[test]
    fn conv_063_a_known_defect_of_the_version_is_a_warning() {
        let client = tempfile::tempdir().unwrap();
        std::fs::create_dir(client.path().join("fx")).unwrap();
        std::fs::write(client.path().join("fx/ice_target1_1.fxb"), b"FXB").unwrap();
        let mut registry = crate::plugin::Registry::default();
        crate::effect::register(&mut registry).unwrap();
        for version in [ClientVersion::Ko1298, ClientVersion::Ko1534] {
            let mut index = ClientIndex::build(client.path()).unwrap();
            index.set_version(version);
            let options = RunOptions {
                all: true,
                ..RunOptions::default()
            };
            let (_, report) = crate::pipeline::run(&index, &registry, None, options, None).unwrap();
            let warned = report.warnings.iter().any(|warning| {
                warning.file == "fx/ice_target1_1.fxb" && warning.reason.starts_with("CONV-063")
            });
            let failed = report
                .errors
                .iter()
                .any(|error| error.file == "fx/ice_target1_1.fxb");
            assert_eq!(
                (warned, failed),
                (version == ClientVersion::Ko1298, version == ClientVersion::Ko1534)
            );
        }
    }

    #[test]
    fn conv_061_every_ko1298_layout_maps_onto_the_1534_layout() {
        for table in ClientVersion::Ko1298.tables() {
            let adaptation = table.adaptation().unwrap_or_else(|error| panic!("{error}"));
            for (to, fill) in adaptation.fill.iter().enumerate() {
                if let Fill::Column(from) = fill {
                    assert_eq!(
                        adaptation.source[*from], adaptation.target[to],
                        "{}: column {to} takes column {from} of another type",
                        table.file
                    );
                }
            }
            assert!(
                adaptation.source.len() < adaptation.target.len(),
                "{}",
                table.file
            );
        }
        let uis = KO1298_TABLES
            .iter()
            .find(|table| table.file == "data/uis_us.tbl")
            .unwrap();
        let adaptation = uis.adaptation().unwrap();
        assert_eq!(adaptation.source.len(), 145);
        assert_eq!(adaptation.target.len(), 226);
        assert_eq!(adaptation.fill[153], Fill::Column(144));
        assert_eq!(adaptation.absent.len(), 226 - 145);
    }

    /// CONV-061: the 1.264 layouts (`docs/versions/ko1264.md`), each settled by aligning its columns with 1.298's or
    /// 1534's on rows both hold; four are 1.298's own layouts.
    #[test]
    fn conv_061_every_ko1264_layout_maps_onto_the_1534_layout() {
        let table = |file: &str| {
            ClientVersion::Ko1264
                .tables()
                .iter()
                .find(|table| table.file == file)
                .unwrap_or_else(|| panic!("{file}"))
                .adaptation()
                .unwrap_or_else(|error| panic!("{error}"))
        };
        for table in ClientVersion::Ko1264.tables() {
            let adaptation = table.adaptation().unwrap_or_else(|error| panic!("{error}"));
            assert!(
                adaptation.source.len() <= adaptation.target.len(),
                "{}",
                table.file
            );
            assert!(adaptation.left_out.is_empty(), "{}", table.file);
        }
        // Zones: 1.298's columns without 1534's extended collision file (6); the monster preload list (24) absent.
        let zones = table("data/zones.tbl");
        assert_eq!(zones.source.len(), 23);
        assert_eq!(zones.fill[5], Fill::Column(5));
        assert_eq!(zones.fill[7], Fill::Column(6));
        assert_eq!(zones.fill[23], Fill::Column(22));
        assert_eq!(zones.absent, vec![6, 24]);
        let uis = table("data/uis_us.tbl");
        assert_eq!(uis.source.len(), 131);
        assert_eq!(uis.fill[130], Fill::Column(130));
        assert_eq!(uis.absent.len(), 226 - 131);
        assert_eq!(table("data/item_org_us.tbl").absent, vec![36, 37, 38]);
        assert_eq!(table("data/fx.tbl").absent, vec![4]);
        assert_eq!(table("data/skill_magic_9.tbl").fill[5], Fill::Convert(5));
        for file in [
            "data/cloak.tbl",
            "data/quest_talk_us.tbl",
            "data/skill_magic_6.tbl",
            "data/skill_magic_main_us.tbl",
        ] {
            let ko1298 = KO1298_TABLES.iter().find(|table| table.file == file).unwrap();
            assert_eq!(table(file), ko1298.adaptation().unwrap(), "{file}");
        }
        // CONV-063: the effect file damaged in 1.298 ships the same in 1.264.
        assert!(
            ClientVersion::Ko1264
                .known_defect("fx/ice_target1_1.fxb")
                .is_some()
        );
        // Its zone table names the old terrain, placement and extra collision layouts, as 1.298's does.
        assert!(crate::terrain::reads_old_layout(ClientVersion::Ko1264));
    }

    /// CONV-061: the 1.097 layouts (`docs/versions/ko1097.md`), each settled by aligning its columns with 1.264's on
    /// rows both hold (1.264's columns of these tables are 1534's, but for its own `Item_Org`, `UIs` and
    /// `Skill_Magic_Main`, which are 1534's first columns); a column that aligns with none is left out.
    #[test]
    fn conv_061_every_ko1097_layout_maps_onto_the_1534_layout() {
        let table = |file: &str| {
            ClientVersion::Ko1097
                .tables()
                .iter()
                .find(|table| table.files().iter().any(|name| name == file))
                .unwrap_or_else(|| panic!("{file}"))
                .adaptation()
                .unwrap_or_else(|error| panic!("{error}"))
        };
        for table in ClientVersion::Ko1097.tables() {
            let adaptation = table.adaptation().unwrap_or_else(|error| panic!("{error}"));
            assert!(
                adaptation.source.len() < adaptation.target.len(),
                "{}",
                table.file
            );
        }
        let org = table("data/item_org_us.tbl");
        assert_eq!(org.source.len(), 33);
        assert_eq!(org.fill[6], Fill::Column(4));
        assert_eq!(org.fill[20], Fill::Column(18));
        assert_eq!(org.fill[22], Fill::Column(20));
        assert_eq!(org.fill[35], Fill::Column(32));
        assert_eq!(org.absent, vec![4, 5, 21, 27, 36, 37, 38]);
        assert_eq!(org.left_out, vec![19]);
        let ext = table("data/item_ext_0_us.tbl");
        assert_eq!(ext.fill[3], Fill::Column(2));
        assert_eq!(ext.fill[52], Fill::Column(49));
        assert_eq!(ext.absent, vec![2, 5, 6]);
        let main = table("data/skill_magic_main_us.tbl");
        assert_eq!(main.fill[25], Fill::Column(24));
        assert_eq!(main.fill[32], Fill::Column(0));
        assert_eq!(table("data/skill_magic_2.tbl").fill[4], Fill::Column(3));
        assert_eq!(table("data/skill_magic_3.tbl").fill[2], Fill::Column(1));
        let four = table("data/skill_magic_4.tbl");
        assert_eq!(four.absent, vec![2, 9, 12, 13, 25]);
        assert_eq!(table("data/newchrvalue.tbl").absent, (8..20).collect::<Vec<_>>());
        for looks in ["data/npc_looks.tbl", "data/upc_defaultlooks.tbl"] {
            let looks = table(looks);
            assert_eq!(looks.fill[10], Fill::Column(10));
            assert_eq!(looks.fill[18], Fill::Column(11));
            assert_eq!(looks.fill[32], Fill::Column(25));
        }
        let uis = table("data/uis_us.tbl");
        assert_eq!(uis.fill[21], Fill::Column(21));
        assert_eq!(uis.fill[52], Fill::Column(51));
        assert_eq!(uis.left_out, vec![20, 22]);
        assert_eq!(table("data/fx.tbl").absent, vec![4]);
        assert_eq!(table("data/quest_talk_us.tbl").absent, vec![2, 3]);
        // Q-2114: its zone table is keyed by K, the zone's ID K × 10; its 15 columns are 1534's, less 2, 6 and 17–24.
        let zones = table("data/zones.tbl");
        assert_eq!(zones.fill[0], Fill::Times(0, 10));
        assert_eq!(zones.fill[1], Fill::Column(1));
        assert_eq!(zones.fill[3], Fill::Column(2));
        assert_eq!(zones.fill[7], Fill::Column(5));
        assert_eq!(zones.fill[16], Fill::Column(14));
        assert_eq!(zones.absent, [2, 6].into_iter().chain(17..25).collect::<Vec<_>>());
        // Its terrain is the old layout's body without its header.
        assert!(crate::terrain::reads_old_layout(ClientVersion::Ko1097));
        // CONV-063: its icy target effect ends early, and its death effect names a shape it does not ship.
        for file in ["fx/ice_target1_1.fxb", "fx/man_death.fxb"] {
            assert!(ClientVersion::Ko1097.known_defect(file).is_some(), "{file}");
            assert!(ClientVersion::Ko1534.known_defect(file).is_none(), "{file}");
        }
        assert!(ClientVersion::Ko1264.known_defect("fx/man_death.fxb").is_none());
    }

    /// The value a synthetic later table holds in its column `index` (from 0): the column's number, or `c<number>`.
    fn later_cell(column: Column, index: usize) -> Cell {
        let number = index as i64 + 1;
        match column {
            Column::I8 => Cell::I8(number as i8),
            Column::U8 => Cell::U8(number as u8),
            Column::I16 => Cell::I16(number as i16),
            Column::U16 => Cell::U16(number as u16),
            Column::I32 => Cell::I32(number as i32),
            Column::U32 if index == 0 => Cell::U32(1),
            Column::U32 => Cell::U32(number as u32),
            Column::I64 => Cell::I64(number),
            Column::String => Cell::String(format!("c{number}").into_bytes()),
            Column::F32 => Cell::F32(number as f32),
            Column::F64 => Cell::F64(number as f64),
        }
    }

    /// A synthetic later client holding each table of `layouts` (the first and the last of a numbered set) in the
    /// later container, one row keyed 1 whose every cell names its column.
    fn later_client(layouts: LaterLayouts) -> tempfile::TempDir {
        let client = tempfile::tempdir().unwrap();
        write_program(client.path());
        for table in layouts.tables() {
            let source = crate::studio::expand::layout(table.layout).unwrap();
            let row = || -> Vec<Cell> {
                source
                    .iter()
                    .enumerate()
                    .map(|(index, column)| later_cell(*column, index))
                    .collect()
            };
            let files = table.files();
            for file in [files.first().unwrap(), files.last().unwrap()] {
                let path = client.path().join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, crate::test_support::later_tbl(&source, &[row()])).unwrap();
            }
        }
        // A table every column of which aligns has no entry, and is read as it is.
        let creation = client.path().join("data/newchrvalue.tbl");
        if !creation.exists() {
            let source = crate::studio::expand::layout(CREATION_1534).unwrap();
            let row: Vec<Cell> = source
                .iter()
                .enumerate()
                .map(|(index, column)| later_cell(*column, index))
                .collect();
            std::fs::write(creation, crate::test_support::later_tbl(&source, &[row])).unwrap();
        }
        client
    }

    /// CONV-070: every later layout reads in the 1534 layout: each 1534 column holds the cell of the later column it
    /// aligns with (an integer converted to the 1534 type), and a column without one is zero; the client's layouts
    /// are told from its tables.
    #[test]
    fn conv_070_each_later_layout_reads_in_the_1534_layout() {
        use ko_formats::{
            effects::FxTable,
            tables::{
                creation::CreationTable,
                items::{ItemBaseTable, ItemExtensionTable},
            },
        };

        for layouts in LaterLayouts::ALL {
            let client = later_client(layouts);
            let mut index = ClientIndex::build(client.path()).unwrap();
            assert_eq!(LaterLayouts::detect(&index), Some(layouts));
            index.set_later(layouts);
            assert_eq!(index.version(), ClientVersion::Ko1534);
            for (at, table) in layouts.tables().iter().enumerate() {
                // Q-2315: a file with two layouts holds the last one `later_client` wrote; the other is tested in
                // `conv_070_the_quest_helper_reads_in_either_width`.
                if layouts.tables()[at + 1..]
                    .iter()
                    .any(|other| other.file == table.file)
                {
                    continue;
                }
                let adaptation = table.adaptation().unwrap();
                for file in [table.files().first().unwrap(), table.files().last().unwrap()] {
                    let read = Table::read(index.open(file).unwrap())
                        .unwrap_or_else(|error| panic!("{file}: {error}"));
                    assert_eq!(read.columns, adaptation.target, "{layouts} {file}");
                    for (to, fill) in adaptation.fill.iter().enumerate() {
                        let expected = match fill {
                            Fill::Column(from) | Fill::Convert(from) => {
                                match (adaptation.target[to], later_cell(adaptation.source[*from], *from)) {
                                    (Column::I32, Cell::U32(value)) => Cell::I32(value as i32),
                                    (Column::U32, Cell::I32(value)) => Cell::U32(value as u32),
                                    (Column::U32, Cell::U8(value)) => Cell::U32(value.into()),
                                    (Column::I32, Cell::I64(value)) => Cell::I32(value as i32),
                                    (_, cell) => cell,
                                }
                            }
                            Fill::Times(..) => unreachable!("later layouts keep their keys"),
                            Fill::Zero => match adaptation.target[to] {
                                Column::String => Cell::String(Vec::new()),
                                Column::U8 => Cell::U8(0),
                                Column::I8 => Cell::I8(0),
                                Column::I16 => Cell::I16(0),
                                Column::I32 => Cell::I32(0),
                                Column::U32 => Cell::U32(0),
                                other => panic!("{other:?}"),
                            },
                        };
                        assert_eq!(read.rows[&1][to], expected, "{layouts} {file} column {to}");
                    }
                }
            }

            // The fields the character studio reads, by name. Column numbers below are the later tables', from 1.
            let items = ItemBaseTable::read(index.open("data/item_org_us.tbl").unwrap()).unwrap();
            let item = &items.rows[0];
            assert_eq!(
                (
                    item.extension_table,
                    item.model_resource,
                    item.item_kind,
                    item.wear_position
                ),
                (2, 7, 11, 13)
            );
            assert_eq!((item.race, item.class, item.element_effect), (14, 15, 26));
            assert_eq!(
                (item.description.as_str(), item.level_min, item.level_max),
                ("", 0, 0)
            );
            assert_eq!((item.grade, item.fixed_shop_slot), (37, 0));
            // 51b §5.6's skeletal-plug flag is 2145's column 40; 1861 has none.
            assert_eq!(
                index.later_column("data/item_org_us.tbl", SKELETAL_PLUG),
                (layouts != LaterLayouts::Ko1861)
                    .then(|| BTreeMap::from([(1, 40)]))
                    .as_ref()
            );
            let shift = usize::from(layouts != LaterLayouts::Ko1861);
            for set in [0, if shift == 1 { 44 } else { 42 }] {
                let file = format!("data/item_ext_{set}_us.tbl");
                let variants = ItemExtensionTable::read(index.open(&file).unwrap()).unwrap();
                let variant = &variants.rows[0];
                assert_eq!(
                    (
                        variant.owning_base_item,
                        variant.weapon_effect,
                        variant.model_resource,
                        variant.variant_kind
                    ),
                    (3, 5, 6, 8)
                );
                let at = |number: usize| (number + shift) as u8;
                assert_eq!(variant.weapon_defence[0], 16);
                assert_eq!(variant.weapon_defence[1], i16::from(at(17)));
                assert_eq!(variant.elemental_damage, [at(22), at(23), at(24), at(25)]);
                // 51g §1.5.1's grade column (2145's 45) and the attribute (8) reach the 1534 fields.
                assert_eq!(variant.skill_or_grade, u32::from(at(44)));
                assert_eq!(variant.grade_addend, if shift == 1 { 0 } else { 30 });
                assert_eq!(variant.designer_note, if shift == 1 { "" } else { "c4" });
            }
            let effects = FxTable::read(index.open("data/fx.tbl").unwrap()).unwrap();
            let effect = &effects.rows[0];
            assert_eq!((effect.description.as_str(), effect.bundle.as_str()), ("", "c3"));
            assert_eq!((effect.sound_id, effect.area_flag), (4, 5));
            let creation = CreationTable::read(index.open("data/newchrvalue.tbl").unwrap()).unwrap();
            let start = &creation.rows[0];
            assert_eq!((start.stats, start.free_points), ([3, 4, 5, 6, 7], 8));
            if layouts == LaterLayouts::Ko1861 {
                assert_eq!((start.right_hand, start.body_items[0]), (9, 11));
            } else {
                assert_eq!(
                    (start.right_hand, start.body_items[0], start.body_items[2]),
                    (0, 0, 13)
                );
            }
        }
    }

    /// CONV-076 (Q-2357): a later base's own quest tables are its `tables/ko/` copies only: under their names without a
    /// quest source, as `later_<name>` beside the source's with one. Without a source the report says nothing is
    /// written from them.
    #[test]
    fn conv_076_the_base_s_own_quest_tables_take_later_names() {
        let client = later_client(LaterLayouts::Ko2613);
        let written = |sourced: Option<&ClientIndex>| {
            let mut index = ClientIndex::build(client.path()).unwrap();
            index.set_later(LaterLayouts::Ko2613);
            index.set_quests(sourced);
            let mut report = Report::new(RunOptions::default(), Default::default(), BTreeMap::new());
            let sources = crate::raw_table::Sources::load(&index, &mut report);
            let mut package = Package::default();
            sources.write(&mut report, &mut package).unwrap();
            let ids: BTreeSet<String> = package
                .ids()
                .map(|id| id.as_str().to_owned())
                .filter(|id| id.starts_with("tables/ko/") && id.contains("quest_helper"))
                .collect();
            let warned = report
                .warnings
                .iter()
                .any(|warning| warning.reason.starts_with("CONV-076"));
            (index, ids, warned)
        };
        let (index, ids, warned) = written(None);
        assert_eq!(ids, BTreeSet::from(["tables/ko/quest_helper.toml".to_owned()]));
        assert!(warned);

        // The source's helper table, in the 1534 layout: the base's own copy, read as a 1534 client's.
        let mut own = Vec::new();
        std::io::Read::read_to_end(
            &mut index
                .own_quest_table("data/quest_helper_us.tbl")
                .unwrap()
                .unwrap(),
            &mut own,
        )
        .unwrap();
        let source = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(source.path().join("data")).unwrap();
        std::fs::write(source.path().join("data/quest_helper_us.tbl"), own).unwrap();
        let source = ClientIndex::build(source.path()).unwrap();
        let (_, ids, warned) = written(Some(&source));
        assert_eq!(
            ids,
            BTreeSet::from([
                "tables/ko/later_quest_helper.toml".to_owned(),
                "tables/ko/quest_helper.toml".to_owned()
            ])
        );
        assert!(!warned);
    }

    /// CONV-076 (Q-2357): a later base's quest tables leave its index, kept for their `tables/ko/` copies in the 1534
    /// layout; a ko1534 quest source's take their place, with the pictures the set names, from the source first.
    /// Without a source no table of the set is read. The base's other tables stay its own.
    #[test]
    fn conv_076_the_quest_set_comes_from_the_quest_source() {
        let client = later_client(LaterLayouts::Ko2613);
        let source = tempfile::tempdir().unwrap();
        let columns = [Column::U32, Column::U32];
        let helper = crate::test_support::tbl(&columns, &[vec![Cell::U32(7), Cell::U32(408)]]);
        std::fs::create_dir_all(source.path().join("Data")).unwrap();
        std::fs::write(source.path().join("Data/Quest_Helper_us.tbl"), helper).unwrap();
        for (folder, name) in [
            (source.path(), "a.dxt"),
            (client.path(), "b.dxt"),
            (client.path(), "a.dxt"),
        ] {
            std::fs::create_dir_all(folder.join("UI/quest")).unwrap();
            std::fs::write(
                folder.join("UI/quest").join(name),
                format!("{name} {}", folder.display()),
            )
            .unwrap();
        }
        let source = ClientIndex::build(source.path()).unwrap();
        let later = |sourced: Option<&ClientIndex>| {
            let mut index = ClientIndex::build(client.path()).unwrap();
            index.set_later(LaterLayouts::Ko2613);
            assert_eq!(index.quest_source(), None);
            index.set_quests(sourced);
            index
        };
        let helper_rows = |index: &ClientIndex| crate::server::quests::read(index, "Quest_Helper").unwrap();

        let index = later(None);
        assert_eq!(index.quest_source(), Some(false));
        for stock in crate::index::QUEST_SET {
            assert!(index.lookup(stock).is_none(), "{stock}");
        }
        assert!(helper_rows(&index).is_empty());
        let own = ko_formats::tbl::Table::read(
            index
                .own_quest_table("Data\\Quest_Helper_us.tbl")
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(own.columns.len(), 18, "the 1534 layout of the base's own table");
        assert!(index.adapted("data/skill_magic_main_us.tbl").is_some());

        let mut index = later(Some(&source));
        assert_eq!(index.quest_source(), Some(true));
        assert_eq!(helper_rows(&index).keys().copied().collect::<Vec<_>>(), [7]);
        assert!(index.own_quest_table("data/quest_helper_us.tbl").is_some());
        assert!(
            index.lookup("data/quest_guide_us.tbl").is_none(),
            "the source has none"
        );
        assert!(index.adapted("data/skill_magic_main_us.tbl").is_some());
        let pictures: BTreeSet<String> = ["UI\\quest\\a.dxt", "ui/quest/b.dxt", "ui/quest/c.dxt"]
            .map(str::to_owned)
            .into();
        let found = index.prefer_quest_pictures(&source, &pictures);
        assert_eq!(
            found,
            crate::index::QuestPictures {
                from_source: 1,
                from_base: 1,
                missing: vec!["ui/quest/c.dxt".to_owned()],
            }
        );
        let mut text = String::new();
        std::io::Read::read_to_string(&mut index.open("ui/quest/a.dxt").unwrap(), &mut text).unwrap();
        assert!(
            text.starts_with("a.dxt") && !text.contains(&client.path().display().to_string()),
            "{text}"
        );
    }

    /// CONV-070 (Q-2315): 2613 is told, and its quest helper read, whichever of its two widths the client holds; a
    /// width neither layout has tells no later layouts.
    #[test]
    fn conv_070_the_quest_helper_reads_in_either_width() {
        for (table, own) in [(QUEST_HELPER_2613, 5), (QUEST_HELPER_2613_WIDE, 6)] {
            let client = later_client(LaterLayouts::Ko2613);
            let source = crate::studio::expand::layout(table.layout).unwrap();
            let row = source
                .iter()
                .enumerate()
                .map(|(index, column)| later_cell(*column, index))
                .collect();
            std::fs::write(
                client.path().join(table.file),
                crate::test_support::later_tbl(&source, &[row]),
            )
            .unwrap();
            let mut index = ClientIndex::build(client.path()).unwrap();
            assert_eq!(
                LaterLayouts::detect(&index),
                Some(LaterLayouts::Ko2613),
                "{}",
                table.layout
            );
            index.set_later(LaterLayouts::Ko2613);
            let read = Table::read(index.open(table.file).unwrap()).unwrap();
            assert_eq!(read.columns, table.adaptation().unwrap().target);
            // 1534's fifth column (from 0, 4) is the version's fifth or sixth (5 or 6 from 0).
            assert_eq!(read.rows[&1][4], later_cell(source[own], own), "{}", table.layout);
        }
        let client = later_client(LaterLayouts::Ko2613);
        let odd =
            crate::studio::expand::layout("u32 2×u8 i64 u32 i32 i32 4×u8 2×i32 u8 2×i32 2×u32 s 2×i32 u8")
                .unwrap();
        let row = odd
            .iter()
            .enumerate()
            .map(|(index, column)| later_cell(*column, index))
            .collect();
        std::fs::write(
            client.path().join(QUEST_HELPER_2613.file),
            crate::test_support::later_tbl(&odd, &[row]),
        )
        .unwrap();
        assert_eq!(
            LaterLayouts::detect(&ClientIndex::build(client.path()).unwrap()),
            None
        );
    }

    /// Q-2332: 2613's window table keeps 1534's 225 window columns in place and leaves out its own 226 to 375.
    #[test]
    fn q_2332_the_later_window_table_keeps_1534_s_columns() {
        let adaptation = UIS_2613.adaptation().unwrap();
        assert_eq!(adaptation.source.len(), 376);
        assert_eq!(adaptation.target.len(), ko_formats::tables::uis::COLUMN_COUNT);
        assert!(adaptation.absent.is_empty());
        assert_eq!(adaptation.left_out, (226..376).collect::<Vec<_>>());
        for column in [119, 121, 122, 130] {
            assert_eq!(adaptation.fill[column], Fill::Column(column));
        }
        assert!(!KO2613_TABLES.iter().any(|table| table.file == "data/uis_us.tbl"));
    }

    /// MAP-198F (Q-2433): 2613's monster table keeps its target bar frames by name, the rows read in 1534's layout.
    #[test]
    fn q2433_the_later_monster_table_keeps_its_frames() {
        use ko_formats::tbl::Cell;

        let client = tempfile::tempdir().unwrap();
        write_program(client.path());
        let items = crate::studio::expand::layout(KO2613_TABLES[0].layout).unwrap();
        let mobs = crate::studio::expand::layout(MOBS_2613.layout).unwrap();
        for (file, bytes) in [
            (
                "data/Item_Org_us.tbl",
                crate::test_support::later_tbl(
                    &items,
                    &[items
                        .iter()
                        .enumerate()
                        .map(|(index, column)| later_cell(*column, index))
                        .collect()],
                ),
            ),
            (
                "data/Mob_us.tbl",
                crate::test_support::later_tbl(
                    &mobs,
                    &[(500, 0), (501, 3)]
                        .into_iter()
                        .map(|(key, frame)| {
                            vec![
                                Cell::U32(key),
                                Cell::String(b"m".to_vec()),
                                Cell::U32(7),
                                Cell::U8(0),
                                Cell::U8(frame),
                                Cell::I32(1),
                            ]
                        })
                        .collect::<Vec<_>>(),
                ),
            ),
        ] {
            let path = client.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
        }
        let mut index = ClientIndex::build(client.path()).unwrap();
        index.set_later(LaterLayouts::Ko2613);
        assert_eq!(
            index.later_column("data/mob_us.tbl", TARGET_FRAME),
            Some(&BTreeMap::from([(500, 0), (501, 3)]))
        );
    }

    #[test]
    fn conv_070_an_unaligned_column_is_reported_not_used() {
        use ko_formats::tables::items::ItemBaseTable;

        let client = tempfile::tempdir().unwrap();
        write_program(client.path());
        let layout = crate::studio::expand::layout(KO2613_TABLES[0].layout).unwrap();
        // The levels (27, 28) and the new columns (39 to 41) hold values a guess would read as 1534's.
        let path = client.path().join("data/Item_Org_us.tbl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            crate::test_support::later_tbl(
                &layout,
                &[layout
                    .iter()
                    .enumerate()
                    .map(|(index, column)| later_cell(*column, index))
                    .collect()],
            ),
        )
        .unwrap();
        let mut index = ClientIndex::build(client.path()).unwrap();
        assert_eq!(LaterLayouts::detect(&index), Some(LaterLayouts::Ko2613));
        index.set_later(LaterLayouts::Ko2613);
        let item = &ItemBaseTable::read(index.open("data/item_org_us.tbl").unwrap())
            .unwrap()
            .rows[0];
        assert_eq!((item.level_min, item.level_max, item.fixed_shop_slot), (0, 0, 0));
        assert_eq!(item.national_point_price, 38);
        let columns = index.adapted_columns();
        let columns = &columns["data/item_org_us.tbl"];
        assert_eq!(columns.left_out, [4, 27, 28, 39, 41]);
        assert_eq!(
            columns.absent,
            ["description", "level_min", "level_max", "fixed_shop_slot"]
        );
        // 51b §5.6's flag has no 1534 column: it is kept by name, at its own position.
        assert_eq!(columns.named, BTreeMap::from([(SKELETAL_PLUG.to_owned(), 40)]));
        assert_eq!(
            index.later_column("data/item_org_us.tbl", SKELETAL_PLUG),
            Some(&BTreeMap::from([(1, 40)]))
        );
        assert_eq!(index.later_column("data/item_org_us.tbl", "unknown"), None);
    }

    /// 51g §2.5 (Q-2295): 2145's and 2613's zone tables read in the 1534 layout: the sky stays the version's 9, the
    /// version's 11 to 26 are 1534's 10 to 25, and the high-dynamic-range sky, the navigation mesh and 2613's last
    /// integer are left out.
    #[test]
    fn q_2295_later_zone_tables_read_in_the_1534_layout() {
        for (layouts, left_out) in [
            (LaterLayouts::Ko2145, vec![10, 27]),
            (LaterLayouts::Ko2613, vec![10, 27, 28]),
        ] {
            let client = later_client(layouts);
            let mut index = ClientIndex::build(client.path()).unwrap();
            assert_eq!(LaterLayouts::detect(&index), Some(layouts));
            index.set_later(layouts);
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut index.open("data/zones.tbl").unwrap(), &mut bytes).unwrap();
            let zones = ko_formats::zones::ZonesTable::from_slice(&bytes).unwrap();
            let zone = &zones.rows[0];
            assert_eq!(
                (zone.full_zone_id, zone.sky_file.as_str()),
                (1, "c9"),
                "{layouts}"
            );
            assert_eq!(
                (zone.show_enemy_players, zone.light_file.as_str()),
                (11, "c13"),
                "{layouts}"
            );
            let columns = &index.adapted_columns()["data/zones.tbl"];
            assert_eq!(columns.left_out, left_out, "{layouts}");
            assert!(columns.absent.is_empty(), "{layouts}");
            // Q-2298: the NPC looks' flag after 1534's 38 columns is left out.
            let looks = &index.adapted_columns()["data/npc_looks.tbl"];
            assert_eq!(
                (looks.left_out.as_slice(), looks.absent.len()),
                (&[39][..], 0),
                "{layouts}"
            );
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut index.open("data/npc_looks.tbl").unwrap(), &mut bytes).unwrap();
            let table = Table::from_slice(&bytes).unwrap();
            assert_eq!(table.columns.len(), 38);
            assert_eq!(table.rows[&1][37], Cell::U8(38), "{layouts}");
        }
    }

    /// CONV-070 (Q-2295): `convert` reads a later client's tables in their layouts and reports them, unless a version
    /// is given by hand.
    #[test]
    fn q_2295_convert_reads_a_later_clients_tables_in_their_layouts() {
        for given in [None, Some("ko1534")] {
            let client = later_client(LaterLayouts::Ko2613);
            let portraits = [Column::U32, Column::U32, Column::U32];
            std::fs::write(
                client.path().join("data/Connect_image.tbl"),
                crate::test_support::later_tbl(&portraits, &[vec![Cell::U32(1), Cell::U32(2), Cell::U32(3)]]),
            )
            .unwrap();
            std::fs::write(client.path().join("data/unread.tbl"), b"").unwrap();
            let temp = tempfile::tempdir().unwrap();
            let out = temp.path().join("out");
            let args = ["cs-convert", "convert", "--client"]
                .map(std::ffi::OsString::from)
                .into_iter()
                .chain([
                    client.path().as_os_str().to_owned(),
                    "--out".into(),
                    out.clone().into_os_string(),
                    "--jobs".into(),
                    "1".into(),
                ])
                .chain(
                    given
                        .into_iter()
                        .flat_map(|version| ["--client-version".into(), version.into()]),
                );
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            crate::cli::run(&crate::test_support::registry(), args, &mut stdout, &mut stderr);
            let report: serde_json::Value =
                serde_json::from_slice(&std::fs::read(out.join("report.json")).unwrap()).unwrap();
            let later = &report["versions"]["later"];
            if given.is_some() {
                assert!(later.is_null(), "{later}");
            } else {
                assert_eq!(later["layouts"], "Ko2613", "{}", report["versions"]);
                assert_eq!(
                    later["tables"]["data/zones.tbl"]["left_out"],
                    serde_json::json!([10, 27, 28])
                );
                // Q-2298: the untailed portraits stand in, named once; a table nothing reads is not named.
                assert_eq!(
                    later["stand_ins"],
                    serde_json::json!({"data/connect_image.tbl": "data/connect_image_us.tbl"})
                );
            }
        }
    }

    /// CONV-070: the header alone picks a later layout only where it differs from 1534's, and later layouts with one
    /// header read it one way; a 1534 table is never rewritten by its header.
    #[test]
    fn conv_070_a_header_names_one_reading() {
        let mut readings: BTreeMap<(String, Vec<u32>), Vec<Fill>> = BTreeMap::new();
        for (_, table) in known_layouts() {
            let adaptation = table.adaptation().unwrap();
            let codes: Vec<u32> = adaptation.source.iter().map(|column| *column as u32).collect();
            for file in table.files() {
                if let Some(fill) = readings.insert((file.clone(), codes.clone()), adaptation.fill.clone()) {
                    assert_eq!(fill, adaptation.fill, "{file}");
                }
            }
        }
        let fingerprint = crate::studio::detect::fingerprints()
            .iter()
            .find(|fingerprint| fingerprint.version == Version::Ko1534)
            .unwrap();
        for (file, layout) in &fingerprint.tables {
            let columns: Vec<Column> = layout.iter().map(|code| column(*code).unwrap()).collect();
            let bytes = sparse_tbl(&columns, &[&[(1, 1)]]);
            assert!(adapt_any(file, &bytes).is_none(), "{file}");
            assert_eq!(unsettled(file, &columns), None, "{file}");
        }
        // Neither a 1534 nor a 1.298 client has later layouts.
        for version in [Version::Ko1534, Version::Ko1298] {
            let client = tempfile::tempdir().unwrap();
            fingerprinted(client.path(), version);
            assert_eq!(
                LaterLayouts::detect(&ClientIndex::build(client.path()).unwrap()),
                None
            );
        }
        // A base table in no known layout names its first column no layout has.
        let mut odd = crate::studio::expand::layout(KO2613_TABLES[0].layout).unwrap();
        odd.push(Column::F32);
        assert_eq!(
            unsettled("data/item_org_us.tbl", &odd).unwrap(),
            "CONV-070: data/item_org_us.tbl: column 42 (type 8) cannot be settled: the table's 42 columns have no \
             known layout (1534's, 1.298's or a later client's)"
        );
    }

    /// CONV-070 (T-CONV-15's tables): each later client's tables read with its layouts. Reads
    /// `CS_KO_CLIENTS_DIR/<version>/client`; skipped without it. Prints counts only.
    #[test]
    fn conv_070_stock_later_clients_read_with_their_layouts() {
        use ko_formats::{
            effects::FxTable,
            tables::{
                creation::CreationTable,
                items::{ItemBaseTable, ItemExtensionTable},
                texts::TextTable,
            },
        };

        let Some(clients) = std::env::var_os("CS_KO_CLIENTS_DIR") else {
            eprintln!("SKIPPED: CS_KO_CLIENTS_DIR is not set");
            return;
        };
        let clients = Path::new(&clients);
        for (version, layouts) in [
            ("1861", LaterLayouts::Ko1861),
            ("2145", LaterLayouts::Ko2145),
            ("2613", LaterLayouts::Ko2613),
            ("usko-steam", LaterLayouts::Ko2613),
        ] {
            let root = clients.join(version).join("client");
            if !root.is_dir() {
                eprintln!("SKIPPED: {version}: no client");
                continue;
            }
            let mut index = ClientIndex::build(&root).unwrap();
            assert_eq!(LaterLayouts::detect(&index), Some(layouts), "{version}");
            index.set_later(layouts);
            let items = ItemBaseTable::read(index.open("data/item_org_us.tbl").unwrap()).unwrap();
            let mut variants = 0;
            let mut sets = 0;
            for set in 0..=44 {
                let file = format!("data/item_ext_{set}_us.tbl");
                if index.lookup(&file).is_none() {
                    continue;
                }
                variants += ItemExtensionTable::read(index.open(&file).unwrap())
                    .unwrap_or_else(|error| panic!("{version} {file}: {error}"))
                    .rows
                    .len();
                sets += 1;
            }
            let effects = FxTable::read(index.open("data/fx.tbl").unwrap()).unwrap();
            let creation = CreationTable::read(index.open("data/newchrvalue.tbl").unwrap()).unwrap();
            let texts = TextTable::read(index.open("data/texts_us.tbl").unwrap()).unwrap();
            let looks = Table::read(index.open("data/upc_defaultlooks.tbl").unwrap()).unwrap();
            let fingerprint = crate::studio::detect::fingerprints()
                .iter()
                .find(|fingerprint| fingerprint.version == Version::Ko1534)
                .unwrap();
            assert!(
                looks
                    .columns
                    .iter()
                    .map(|column| *column as u32)
                    .eq(fingerprint.tables["data/upc_defaultlooks.tbl"].iter().copied())
            );
            let skeletal = index
                .later_column("data/item_org_us.tbl", SKELETAL_PLUG)
                .map(|values| values.values().filter(|value| **value != 0).count());
            assert_eq!(skeletal.is_some(), layouts != LaterLayouts::Ko1861, "{version}");
            eprintln!(
                "{version} ({layouts} layouts): items {} ({} with the skeletal-plug flag), extension tables \
                 {sets} with {variants} rows, effects {}, character values {}, texts {}, player looks {}",
                items.rows.len(),
                skeletal.map_or("none".to_owned(), |count| count.to_string()),
                effects.rows.len(),
                creation.rows.len(),
                texts.rows.len(),
                looks.rows.len()
            );
        }
    }

    #[test]
    fn conv_063_the_known_defects_belong_to_their_version() {
        assert!(
            ClientVersion::Ko1298
                .known_defect("fx/ice_target1_1.fxb")
                .is_some()
        );
        assert!(
            ClientVersion::Ko1534
                .known_defect("fx/ice_target1_1.fxb")
                .is_none()
        );
    }
}
