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
}

impl ClientVersion {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ko1534 => "ko1534",
            Self::Ko1298 => "ko1298",
        }
    }

    pub(crate) fn from_studio(version: Version) -> Option<Self> {
        match version {
            Version::Ko1534 => Some(Self::Ko1534),
            Version::Ko1298 => Some(Self::Ko1298),
            Version::Unknown => None,
        }
    }

    /// CONV-061: the tables whose layout in this version differs from 1534.
    pub(crate) fn tables(self) -> &'static [VersionTable] {
        match self {
            Self::Ko1534 => &[],
            Self::Ko1298 => KO1298_TABLES,
        }
    }

    /// CONV-063: stock files damaged in this version as shipped, each with the reason the report gives.
    pub(crate) fn known_defect(self, key: &str) -> Option<&'static str> {
        let defects: &[(&str, &str)] = match self {
            Self::Ko1534 => &[],
            Self::Ko1298 => KO1298_DEFECTS,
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
        for &(to, from) in self.moved.iter().chain(self.derived) {
            fill[to] = Fill::Column(from);
        }
        let derived = self.derived.iter().map(|(to, _)| *to).collect();
        let absent = (0..target.len())
            .filter(|index| fill[*index] == Fill::Zero)
            .collect();
        Ok(Adaptation {
            source,
            target,
            fill,
            absent,
            derived,
        })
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

/// CONV-061: the 1.298 layouts (`docs/versions/ko1298.md` gives the evidence for each). Column numbers are from 0.
const KO1298_TABLES: &[VersionTable] = &[
    // 51g §2.9: no clan-point price (5) and no cloak class (6).
    VersionTable {
        file: "data/cloak.tbl",
        layout: "u32 s u32 u32 u8",
        target: None,
        same: 0..5,
        moved: &[],
        derived: &[],
    },
    // 51g §2.6: no national-point price (37) and no fixed shop slot (38).
    VersionTable {
        file: "data/item_org_us.tbl",
        layout: "u32 u8 s s u32 u8 4×u32 5×u8 5×i16 i32 i32 i16 u8 u32 u32 i8 i8 9×u8",
        target: None,
        same: 0..37,
        moved: &[],
        derived: &[],
    },
    // 51g §2.23: no portrait (2) and no sound (3).
    VersionTable {
        file: "data/quest_talk_us.tbl",
        layout: "u32 s",
        target: None,
        same: 0..2,
        moved: &[],
        derived: &[],
    },
    // 51g §2.13: no allowed nation (28).
    VersionTable {
        file: "data/skill_magic_6.tbl",
        layout: "u32 s s 17×i32 u8 u32 u32 u32 u32 u8 u32 u32",
        target: Some("u32 s s 17×i32 u8 u32 u32 u32 u32 u8 u32 u32 i32"),
        same: 0..28,
        moved: &[],
        derived: &[],
    },
    // 51g §2.12: no pet auto-use flag (30) and no skill level (31); the icon number (32) is the skill ID (0).
    VersionTable {
        file: "data/skill_magic_main_us.tbl",
        layout: "u32 3×s 15×i32 u32 u32 i32 i32 f32 f32 i32 u32 u32 i32 i32",
        target: None,
        same: 0..30,
        moved: &[],
        derived: &[(32, 0)],
    },
    // 51g §2.4: windows 0–143 as in 1534, the last column is 1534's 153; the rest are absent.
    VersionTable {
        file: "data/uis_us.tbl",
        layout: "u32 144×s",
        target: None,
        same: 0..144,
        moved: &[(153, 144)],
        derived: &[],
    },
    // 51g §2.5: no monster preload list (24).
    VersionTable {
        file: "data/zones.tbl",
        layout: "u32 8×s i32 i32 s s i32 s f32 s 4×u32 s i32 s",
        target: None,
        same: 0..24,
        moved: &[],
        derived: &[],
    },
];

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
const KO1298_WINDOW_COLUMNS: [(&str, usize); 2] = [("hp_bar", 6), ("task_bar", 3)];

/// The registry windows a version draws from another UI-table column than the window's 1534 column, each with it.
pub(crate) fn window_columns(version: ClientVersion) -> &'static [(&'static str, usize)] {
    match version {
        ClientVersion::Ko1534 => &[],
        ClientVersion::Ko1298 => &KO1298_WINDOW_COLUMNS,
    }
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
    if version != ClientVersion::Ko1298 {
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
    let mut tables = [ClientVersion::Ko1298]
        .iter()
        .flat_map(|version| version.tables())
        .filter(|table| table.file == key)
        .peekable();
    tables.peek()?;
    let found = tbl::columns(bytes).ok()?;
    tables
        .filter_map(|table| table.adaptation().ok())
        .find(|adaptation| adaptation.source == found)
        .and_then(|adaptation| {
            tbl::adapt(bytes, &adaptation.source, &adaptation.target, &adaptation.fill).ok()
        })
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
        (Version::Unknown, Some(says)) => {
            format!(
                "unknown (client says {says}), converts as {}",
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
    // CONV-060 (Q-1830): a client matching no fingerprint converts as ko1534, and the report says it was assumed.
    if let (None, Err(miss)) = (client, &detected) {
        warnings.push(format!(
            "no fingerprint matches the client ({miss}); converted as ko1534, an assumed version"
        ));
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
        client_detected: detected
            .as_ref()
            .map_or("unknown", |version| version.as_str())
            .to_owned(),
        client_detail: detected.err(),
        client_says: client_says(index),
        server: server_used,
        server_detected: server_detected.map(|version| version.as_str().to_owned()),
        columns_absent,
        columns_derived,
        hud: None,
        screen_roles_off: BTreeMap::new(),
        splash_groups_off: BTreeSet::new(),
        effects_dropped: BTreeSet::new(),
        formats,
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
        let mut header = Vec::new();
        let read = index
            .open_stored(found)
            .and_then(|opened| opened.take(4 + 4 * 1024).read_to_end(&mut header));
        match read.and_then(|_| tbl::columns(&header)) {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
    /// CONV-062 (Q-1840): per front-end screen, each role turned off because no layout of the screen has its path.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) screen_roles_off: BTreeMap<String, BTreeSet<String>>,
    /// CONV-062 (Q-1840): each splash group left out because the splash window lacks it.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) splash_groups_off: BTreeSet<String>,
    /// CONV-062 (Q-1836): each skill effect left out because its target is missing in the client: `<skill> <order>`.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) effects_dropped: BTreeSet<String>,
    /// CONV-065: for a client no fingerprint matches, the formats found, each with its file count.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) formats: BTreeMap<String, usize>,
    /// Override warnings, moved into the report's warnings.
    #[serde(skip)]
    pub(crate) warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::Path};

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
