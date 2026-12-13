//! CONV-054: the game features, what each needs, and whether a source or the current choices supply it.

use std::{collections::BTreeSet, fmt};

use serde::{Deserialize, Serialize};

use super::{
    expand,
    record::{EntryKind, Status},
    scan::SourceScan,
    source::SourceKind,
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
}

/// One thing a feature needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Need {
    pub kind: EntryKind,
    pub target: Target,
    /// Table rows (keys) it requires.
    pub rows: Vec<i64>,
}

impl Need {
    /// The source kind that can supply it.
    pub fn source_kind(&self) -> SourceKind {
        match self.target {
            Target::File(_) => SourceKind::Client,
            Target::Table(_) => SourceKind::Server,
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
        }
    }
}

impl fmt::Display for Need {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.target {
            Target::File(path) => write!(f, "{} {path}", self.kind)?,
            Target::Table(name) => write!(f, "server table {name}")?,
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
                            });
                        }
                    }
                    (None, Some(table)) if kind == EntryKind::ServerTable => needs.push(Need {
                        kind,
                        target: Target::Table(table),
                        rows,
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
    pub fn for_source(&self, scans: &[SourceScan], source: &str) -> Vec<FeatureState> {
        let Some(scan) = scans.iter().find(|scan| scan.source.id == source) else {
            return Vec::new();
        };
        self.evaluate(scans, |need| need.met_by(scan), &[source])
    }

    /// Each feature's state from the chosen sources: client needs from the client source, server needs from the
    /// server source (S1: one of each).
    pub fn for_choices(
        &self,
        scans: &[SourceScan],
        client: Option<&str>,
        server: Option<&str>,
    ) -> Vec<FeatureState> {
        let find = |id: Option<&str>| id.and_then(|id| scans.iter().find(|scan| scan.source.id == id));
        let (client_scan, server_scan) = (find(client), find(server));
        let chosen: Vec<&str> = client.into_iter().chain(server).collect();
        self.evaluate(
            scans,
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

    fn evaluate(
        &self,
        scans: &[SourceScan],
        met: impl Fn(&Need) -> bool,
        evaluated: &[&str],
    ) -> Vec<FeatureState> {
        self.features
            .iter()
            .map(|feature| {
                let missing: Vec<MissingNeed> = feature
                    .needs
                    .iter()
                    .filter(|need| !met(need))
                    .map(|need| MissingNeed {
                        need: need.clone(),
                        suppliers: scans
                            .iter()
                            .filter(|scan| !evaluated.contains(&scan.source.id.as_str()) && need.met_by(scan))
                            .map(|scan| scan.source.id.clone())
                            .collect(),
                    })
                    .collect();
                let state = if missing.is_empty() {
                    Completeness::Complete
                } else if missing.len() == feature.needs.len() {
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
