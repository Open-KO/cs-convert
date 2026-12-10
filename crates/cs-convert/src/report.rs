//! Stable JSON records for the converter's inputs, decisions and outcomes.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::index::IndexCounts;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum ScrollResurrection {
    Stock,
}

/// CONV-001, MAP-537: `--ko-continuance stock` writes the continuance skills without their extension.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Continuance {
    Stock,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct RunOptions {
    pub all: bool,
    pub strict: bool,
    pub only: BTreeSet<String>,
    pub server_supplied: bool,
    pub ko_scroll_resurrection: Option<ScrollResurrection>,
    pub ko_continuance: Option<Continuance>,
    pub ko_pvp_everywhere: bool,
    /// The realm owner's blocked words (`--name-filter`); `None` keeps the words found in the server programs, or the
    /// profile's empty list.
    #[serde(skip)]
    pub name_filter: Option<Vec<String>>,
    /// The game's own wording found in the user's program files (`program_text`).
    #[serde(skip)]
    pub(crate) program_texts: std::sync::Arc<crate::program_text::ProgramTexts>,
}

#[derive(Debug, Default, Serialize)]
pub struct KindCounts {
    pub found: usize,
    pub converted: usize,
    pub skipped: usize,
    pub failed: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct SourceCounts {
    pub found: usize,
    pub parsed: usize,
    pub converted: usize,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct LooksCounts {
    pub(crate) rows: usize,
    pub(crate) generated: usize,
    pub(crate) whole_character: usize,
    pub(crate) emitted: usize,
    pub(crate) skipped_no_descriptor: usize,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct ZoneCounts {
    pub(crate) rows: usize,
    pub(crate) emitted_rows: usize,
    pub(crate) assets: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct StringCounts {
    pub(crate) text_rows: usize,
    pub(crate) literal_rows: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) item_rows: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Debug, Default, Serialize)]
struct ReferenceCounts {
    resolved: usize,
    nulled: usize,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct EffectCounts {
    pub(crate) rows: usize,
    pub(crate) null_effects: usize,
    pub(crate) null_sounds: usize,
    pub(crate) glows: usize,
    pub(crate) skipped_glows: usize,
    pub(crate) glow_conflicts: usize,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct SoundCounts {
    pub(crate) rows: usize,
    pub(crate) missing_files: usize,
    pub(crate) null_assets: usize,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Warning {
    pub file: String,
    pub class: WarningClass,
    pub reason: String,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningClass {
    KnownDefect,
    /// An input a mapping reads is absent; the documented absent value is written.
    Absent,
}

#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct FileError {
    pub file: String,
    pub stage: ErrorStage,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorStage {
    Read,
    Convert,
    Validate,
    Output,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct MissingReference {
    /// `null` for a declared root that could not be found or loaded.
    pub file: Option<String>,
    pub reference: String,
    pub reason: MissingReason,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingReason {
    NotIndexed,
    Ignored,
    ExecutableOrLibrary,
    UnsupportedFormat,
    FailedToRead,
    FailedToConvert,
}

#[derive(Debug, Serialize)]
pub struct Deviation {
    pub requirement: String,
    pub reason: String,
    pub files: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
struct ProfileReport {
    rules_waiting: Vec<&'static str>,
    keys_waiting: BTreeMap<String, toml::Value>,
    rules_using_defaults: Vec<&'static str>,
    waiting_inputs: &'static [&'static str],
    candidate_spec_questions: &'static [&'static str],
    skill_spec_differences: &'static [&'static str],
    tables_waiting: BTreeMap<&'static str, &'static str>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<ProfileReport>,
    pub options: RunOptions,
    pub input: IndexCounts,
    pub kinds: BTreeMap<&'static str, KindCounts>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full_client: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub source_formats: BTreeMap<String, SourceCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) server: Option<crate::server::ServerReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) looks: Option<LooksCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) zones: Option<ZoneCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) effects: Option<EffectCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sound: Option<SoundCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) string_rows: Option<StringCounts>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) ui_point_textures: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) items: Option<crate::items::Counts>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) raw_tables: BTreeMap<String, crate::raw_table::Counts>,
    // CONV-030 / MAP-204: front-end omissions.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) front_omitted: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) helper_omitted: BTreeSet<String>,
    // CONV-030 / MAP-450–459: settings and controls profile results.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) helper_hidden_groups: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) helper_rows: BTreeMap<&'static str, usize>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) tables_waiting: BTreeMap<&'static str, &'static str>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) settings_unresolved: BTreeSet<String>,
    /// MAP-358 check 3: the bound death clips of the checked clip tables, counted by whole seconds of duration.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) death_clip_seconds: BTreeMap<u32, usize>,
    /// MAP-136: each converted place-name string id with the stock text it takes, for the string conversion.
    #[serde(skip)]
    pub(crate) place_names: BTreeMap<String, u32>,
    /// MAP-549 (Q-1567): each stock zone row's full ID (written or left out) with the text MAP-213 gives its
    /// `name`, for the `ko.zone.<full id>` aliases the quest headings name.
    #[serde(skip)]
    pub(crate) zone_names: BTreeMap<u32, u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    references: BTreeMap<&'static str, ReferenceCounts>,
    /// Per program source: the files scanned for the game's own wording and the string ids found or fallen back.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) program_text: BTreeMap<crate::program_text::Source, crate::program_text::SourceSummary>,
    pub warnings: BTreeSet<Warning>,
    pub errors: BTreeSet<FileError>,
    pub missing_references: BTreeSet<MissingReference>,
    /// CONV-012: asset IDs converted files name, or converter steps looked up, that the package lacks.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) dangling_references: BTreeSet<crate::references::DanglingReference>,
    /// CONV-012 (Q-1567): the stock files the converter opens only by a fixed name that no table root reaches,
    /// converted all the same, with the mapping that names each.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) opened_by_fixed_name: BTreeMap<String, &'static str>,
    pub unused_files: BTreeSet<String>,
    pub deviations: Vec<Deviation>,
    pub stopped_early: bool,
}

impl Report {
    pub(crate) fn new(
        options: RunOptions,
        input: IndexCounts,
        kinds: BTreeMap<&'static str, KindCounts>,
    ) -> Self {
        Self {
            schema_version: 1,
            profile: None,
            options,
            input,
            kinds,
            full_client: false,
            source_formats: BTreeMap::new(),
            server: None,
            looks: None,
            zones: None,
            effects: None,
            sound: None,
            string_rows: None,
            ui_point_textures: BTreeSet::new(),
            items: None,
            raw_tables: BTreeMap::new(),
            front_omitted: BTreeSet::new(),
            helper_omitted: BTreeSet::new(),
            helper_hidden_groups: Vec::new(),
            helper_rows: BTreeMap::new(),
            tables_waiting: BTreeMap::new(),
            settings_unresolved: BTreeSet::new(),
            death_clip_seconds: BTreeMap::new(),
            place_names: BTreeMap::new(),
            zone_names: BTreeMap::new(),
            references: BTreeMap::new(),
            program_text: BTreeMap::new(),
            warnings: BTreeSet::new(),
            errors: BTreeSet::new(),
            missing_references: BTreeSet::new(),
            dangling_references: BTreeSet::new(),
            opened_by_fixed_name: BTreeMap::new(),
            unused_files: BTreeSet::new(),
            deviations: Vec::new(),
            stopped_early: false,
        }
    }

    pub(crate) fn record_profile_rules(&mut self) -> crate::plugin::FormatResult<()> {
        use crate::profile::{item_values, skills};
        let mut keys_waiting = item_values::waiting()?;
        keys_waiting.extend(skills::waiting()?);
        self.profile = Some(ProfileReport {
            rules_waiting: crate::profile::rules::all()
                .filter(|rule| !rule.registered())
                .map(|rule| rule.name)
                .chain(
                    ["move_speed_factor"]
                        .into_iter()
                        .filter(|name| cs_profile::rules::engine_rule(name).is_none()),
                )
                .collect(),
            keys_waiting,
            rules_using_defaults: item_values::ITEM_RULE_DEFAULTS
                .iter()
                .chain(skills::DEFAULT_RULES)
                .copied()
                .collect(),
            waiting_inputs: skills::WAITING_INPUTS,
            candidate_spec_questions: skills::QUESTIONS,
            skill_spec_differences: skills::DIFFERENCES,
            tables_waiting: crate::profile::skill_tables::waiting()?
                .into_iter()
                .chain(self.tables_waiting.iter().map(|(&key, &id)| (key, id)))
                .collect(),
        });
        Ok(())
    }

    pub(crate) fn count_references(&mut self, kind: &'static str, resolved: usize, nulled: usize) {
        let counts = self.references.entry(kind).or_default();
        counts.resolved += resolved;
        counts.nulled += nulled;
    }

    pub(crate) fn fail(&mut self, kind: &'static str, file: &str, stage: ErrorStage, reason: String) {
        self.kinds.entry(kind).or_default().failed += 1;
        self.errors.insert(FileError {
            file: file.to_owned(),
            stage,
            reason,
        });
    }
}

/// Serialise a path with `/` between its parts on every system: paths in `report.json` don't depend on the OS.
pub(crate) fn serialize_slash<S: serde::Serializer>(
    path: &std::path::Path,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&ko_formats::paths::slash(path))
}
