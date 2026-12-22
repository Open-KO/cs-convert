//! CONV-054: the game features, what each needs, and whether a source or the current choices supply it.

use std::{borrow::Borrow, collections::BTreeSet, fmt};

use serde::{Deserialize, Serialize};

use super::{
    expand,
    record::{EntryKind, Status},
    scan::SourceScan,
    source::{SourceKind, Version},
};

const FEATURES: &str = include_str!("features.toml");

/// What a need names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// A client file, by its client-relative path in lower case.
    File(String),
    /// A server table, by its SVD-103 name.
    Table(String),
    /// CONV-054 (Q-2163): the server source's map for every `ZONE_INFO` zone; the realm hosts no zone without one.
    ZoneMaps,
}

/// One thing a feature needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Need {
    pub kind: EntryKind,
    pub target: Target,
    /// Table rows (keys) it requires.
    pub rows: Vec<i64>,
    /// The client versions it applies to; empty for every version (CONV-062).
    pub versions: Vec<Version>,
}

impl Need {
    /// Whether it applies to a client of `version`; a source of unknown version is judged as ko1534 (CONV-060), and so
    /// is a later client (CONV-065, Q-2135).
    pub fn applies_to(&self, version: Version) -> bool {
        let version = version.converts_as();
        self.versions.is_empty() || self.versions.contains(&version)
    }

    /// The source kind that can supply it.
    pub fn source_kind(&self) -> SourceKind {
        match self.target {
            Target::File(_) => SourceKind::Client,
            Target::Table(_) | Target::ZoneMaps => SourceKind::Server,
        }
    }

    /// Whether `scan`'s source supplies it: the file or table is there with the need's kind, understood, with every
    /// row the need lists.
    pub fn met_by(&self, scan: &SourceScan) -> bool {
        if scan.source.kind != self.source_kind() {
            return false;
        }
        let has_rows = |rows: Option<&Vec<i64>>| {
            self.rows.is_empty()
                || rows.is_some_and(|rows| self.rows.iter().all(|row| rows.binary_search(row).is_ok()))
        };
        match &self.target {
            Target::File(path) => scan.file(path).is_some_and(|file| {
                file.kind == self.kind && file.status == Status::Understood && has_rows(file.rows.as_ref())
            }),
            Target::Table(name) => scan.files.iter().any(|file| {
                let csv = file
                    .csv_table()
                    .is_some_and(|table| table.eq_ignore_ascii_case(name))
                    && file.status == Status::Understood
                    && has_rows(file.rows.as_ref());
                csv || file.tables.iter().any(|table| {
                    table.name.eq_ignore_ascii_case(name)
                        && table.status == Status::Understood
                        && has_rows(table.rows.as_ref())
                })
            }),
            // CONV-054 (Q-2163): every zone has its map, and there is at least one zone.
            Target::ZoneMaps => scan.zones_without_map.as_ref().is_some_and(Vec::is_empty),
        }
    }
}

impl fmt::Display for Need {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.target {
            Target::File(path) => write!(f, "{} {path}", self.kind)?,
            Target::Table(name) => write!(f, "server table {name}")?,
            Target::ZoneMaps => f.write_str("the server's map for every ZONE_INFO zone")?,
        }
        if !self.rows.is_empty() {
            let rows: Vec<String> = self.rows.iter().map(i64::to_string).collect();
            write!(f, " rows {}", rows.join(", "))?;
        }
        Ok(())
    }
}

/// One game feature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Feature {
    pub id: String,
    pub name: String,
    pub needs: Vec<Need>,
}

/// The feature set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Features {
    pub features: Vec<Feature>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FeatureFile {
    format: u32,
    feature: Vec<FeatureEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FeatureEntry {
    id: String,
    name: String,
    need: Vec<NeedEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NeedEntry {
    kind: String,
    file: Option<String>,
    table: Option<String>,
    #[serde(default)]
    rows: Vec<i64>,
    #[serde(default)]
    versions: Vec<String>,
    /// CONV-054 (Q-2163): the need is the server's map for every zone of the table (`ZONE_INFO`).
    #[serde(default)]
    maps: bool,
}

impl Features {
    /// The shipped 1534 feature set (`studio/features.toml`).
    pub fn stock() -> Self {
        Self::parse(FEATURES).expect("the shipped feature set parses")
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let file: FeatureFile = toml::from_str(text).map_err(|error| error.to_string())?;
        if file.format != 1 {
            return Err(format!("unsupported feature format {}", file.format));
        }
        let mut ids = BTreeSet::new();
        let mut features = Vec::new();
        for entry in file.feature {
            if !ids.insert(entry.id.clone()) {
                return Err(format!("feature {} listed twice", entry.id));
            }
            let mut needs = Vec::new();
            for need in entry.need {
                let bad = |reason: String| format!("feature {}: {reason}", entry.id);
                let kind: EntryKind = need.kind.parse().map_err(bad)?;
                let mut rows = need.rows;
                rows.sort_unstable();
                rows.dedup();
                let versions = need
                    .versions
                    .iter()
                    .map(|version| match version.as_str() {
                        "ko1534" => Ok(Version::Ko1534),
                        "ko1298" => Ok(Version::Ko1298),
                        "ko1264" => Ok(Version::Ko1264),
                        "ko1268" => Ok(Version::Ko1268),
                        "ko1453" => Ok(Version::Ko1453),
                        "ko1097" => Ok(Version::Ko1097),
                        other => Err(bad(format!("unknown version {other:?}"))),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if !versions.is_empty() && need.file.is_none() {
                    return Err(bad("only a client need names versions".into()));
                }
                if need.maps {
                    if kind != EntryKind::ServerTable || need.table.as_deref() != Some("ZONE_INFO") {
                        return Err(bad("a maps need is the server table ZONE_INFO".into()));
                    }
                    needs.push(Need {
                        kind,
                        target: Target::ZoneMaps,
                        rows: Vec::new(),
                        versions: Vec::new(),
                    });
                    continue;
                }
                match (need.file, need.table) {
                    (Some(file), None) => {
                        if kind == EntryKind::ServerTable {
                            return Err(bad(format!("{file}: a client file cannot be a server table")));
                        }
                        for file in expand::names(&file).map_err(bad)? {
                            needs.push(Need {
                                kind,
                                target: Target::File(file),
                                rows: rows.clone(),
                                versions: versions.clone(),
                            });
                        }
                    }
                    (None, Some(table)) if kind == EntryKind::ServerTable => needs.push(Need {
                        kind,
                        target: Target::Table(table),
                        rows,
                        versions: Vec::new(),
                    }),
                    (None, Some(table)) => {
                        return Err(bad(format!("{table}: a table need has kind server_table")));
                    }
                    _ => return Err(bad("a need names one file or one table".into())),
                }
            }
            features.push(Feature {
                id: entry.id,
                name: entry.name,
                needs,
            });
        }
        Ok(Self { features })
    }

    /// Each feature's state from one source alone, naming for each missing need the other sources that supply it.
    pub fn for_source<S: Borrow<SourceScan>>(&self, scans: &[S], source: &str) -> Vec<FeatureState> {
        let Some(scan) = scans
            .iter()
            .map(Borrow::borrow)
            .find(|scan| scan.source.id == source)
        else {
            return Vec::new();
        };
        self.evaluate(scans, scan.version, |need| need.met_by(scan), &[source])
    }

    /// Each feature's state from the chosen sources: client needs from the client source, server needs from the
    /// server source (S1: one of each).
    pub fn for_choices<S: Borrow<SourceScan>>(
        &self,
        scans: &[S],
        client: Option<&str>,
        server: Option<&str>,
    ) -> Vec<FeatureState> {
        let find = |id: Option<&str>| {
            id.and_then(|id| scans.iter().map(Borrow::borrow).find(|scan| scan.source.id == id))
        };
        let (client_scan, server_scan) = (find(client), find(server));
        let chosen: Vec<&str> = client.into_iter().chain(server).collect();
        self.evaluate(
            scans,
            client_scan.map_or(Version::Unknown, |scan| scan.version),
            |need| {
                let scan = match need.source_kind() {
                    SourceKind::Client => client_scan,
                    SourceKind::Server => server_scan,
                };
                scan.is_some_and(|scan| need.met_by(scan))
            },
            &chosen,
        )
    }

    /// Each feature's state for a client of `version`: the needs that apply to it (CONV-062).
    fn evaluate<S: Borrow<SourceScan>>(
        &self,
        scans: &[S],
        version: Version,
        met: impl Fn(&Need) -> bool,
        evaluated: &[&str],
    ) -> Vec<FeatureState> {
        self.features
            .iter()
            .map(|feature| {
                let needs: Vec<&Need> = feature
                    .needs
                    .iter()
                    .filter(|need| need.applies_to(version))
                    .collect();
                let missing: Vec<MissingNeed> = needs
                    .iter()
                    .copied()
                    .filter(|need| !met(need))
                    .map(|need| MissingNeed {
                        need: need.clone(),
                        suppliers: scans
                            .iter()
                            .map(Borrow::borrow)
                            .filter(|scan| !evaluated.contains(&scan.source.id.as_str()) && need.met_by(scan))
                            .map(|scan| scan.source.id.clone())
                            .collect(),
                    })
                    .collect();
                let state = if missing.is_empty() {
                    Completeness::Complete
                } else if missing.len() == needs.len() {
                    Completeness::Absent
                } else {
                    Completeness::Partial
                };
                FeatureState {
                    feature: feature.id.clone(),
                    state,
                    missing,
                }
            })
            .collect()
    }
}

/// How much of a feature is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Completeness {
    Complete,
    Partial,
    Absent,
}

/// A need not met, with the other sources that supply it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MissingNeed {
    pub need: Need,
    pub suppliers: Vec<String>,
}

/// One feature's state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FeatureState {
    pub feature: String,
    pub state: Completeness,
    /// Every need not met (none when complete).
    pub missing: Vec<MissingNeed>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CONV-054: the shipped set has at least the twelve S1 features, each with needs.
    #[test]
    fn conv_054_the_stock_feature_set() {
        let features = Features::stock();
        let ids: Vec<&str> = features
            .features
            .iter()
            .map(|feature| feature.id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "front_end",
                "character_creation",
                "zones",
                "hud",
                "items",
                "skills",
                "quests",
                "clans",
                "party",
                "merchants",
                "war",
                "king"
            ]
        );
        assert!(features.features.iter().all(|feature| !feature.needs.is_empty()));
    }

    /// CONV-062: a need may name the client versions it applies to; a source of unknown version is judged as ko1534.
    /// The stock set judges a 1.298 client's HUD, items, clans and merchants by its own files.
    #[test]
    fn conv_062_needs_per_version() {
        let features = Features::parse(
            r#"
format = 1
[[feature]]
id = "f"
name = "F"
[[feature.need]]
kind = "layout_window"
file = "ui_us/a.uif"
versions = ["ko1534"]
[[feature.need]]
kind = "layout_window"
file = "ui_us/b.uif"
versions = ["ko1298"]
[[feature.need]]
kind = "layout_window"
file = "ui_us/c.uif"
"#,
        )
        .unwrap();
        let applying = |version| -> Vec<String> {
            features.features[0]
                .needs
                .iter()
                .filter(|need| need.applies_to(version))
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(applying(Version::Ko1534).len(), 2);
        assert_eq!(applying(Version::Unknown), applying(Version::Ko1534));
        assert_eq!(applying(Version::Ko1298).len(), 2);
        assert_ne!(applying(Version::Ko1298), applying(Version::Ko1534));
        for bad in [
            "versions = [\"ko1299\"]\nfile = \"ui_us/a.uif\"",
            "versions = [\"ko1298\"]\ntable = \"ITEM\"",
        ] {
            let kind = if bad.contains("table") {
                "server_table"
            } else {
                "layout_window"
            };
            let text = format!(
                "format = 1\n[[feature]]\nid = \"f\"\nname = \"F\"\n[[feature.need]]\nkind = \"{kind}\"\n{bad}\n"
            );
            assert!(Features::parse(&text).is_err(), "{bad}");
        }

        let stock = Features::stock();
        let needs = |id: &str, version| -> Vec<String> {
            stock
                .features
                .iter()
                .find(|feature| feature.id == id)
                .unwrap()
                .needs
                .iter()
                .filter(|need| need.applies_to(version))
                .map(ToString::to_string)
                .collect()
        };
        let hud = needs("hud", Version::Ko1298);
        assert!(
            hud.iter().any(|need| need.contains("ui_us/ka_chat_us.uif")),
            "{hud:?}"
        );
        assert!(!hud.iter().any(|need| need.contains("co_buffer")), "{hud:?}");
        assert!(
            needs("hud", Version::Ko1534)
                .iter()
                .any(|need| need.contains("co_buffer"))
        );
        assert!(
            needs("items", Version::Ko1298)
                .iter()
                .all(|need| !need.contains("item_ext_24"))
        );
    }

    #[test]
    fn needs_are_validated() {
        let feature = |need: &str| {
            format!("format = 1\n[[feature]]\nid = \"f\"\nname = \"F\"\n[[feature.need]]\n{need}\n")
        };
        assert!(Features::parse(&feature("kind = \"client_table\"\nfile = \"data/a.tbl\"")).is_ok());
        for bad in [
            "kind = \"nothing\"\nfile = \"a\"",
            "kind = \"client_table\"",
            "kind = \"client_table\"\nfile = \"a\"\ntable = \"B\"",
            "kind = \"client_table\"\ntable = \"B\"",
            "kind = \"server_table\"\nfile = \"a\"",
            "kind = \"client_table\"\nfile = \"a\"\nextra = 1",
        ] {
            assert!(Features::parse(&feature(bad)).is_err(), "{bad}");
        }
    }
}
