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
    /// CONV-056 (Q-1816): a preview's per-entry scope; never set by `convert`.
    #[serde(skip)]
    pub(crate) scope: Option<crate::pipeline::Scope>,
    /// CONV-060: the versions used, for the report; `None` for a ko1534 client that no option overrides.
    #[serde(skip)]
    pub(crate) versions: Option<crate::version::VersionReport>,
    /// CONV-050 (Q-1829): the studio's gate on the run's pool and its cancel flag; never set by `convert`.
    #[serde(skip)]
    pub(crate) sharing: crate::sharing::Sharing,
    /// CONV-072 (Q-2300): the converted look whose windows a base detected as a later version takes before the steps
    /// that read them; never set by the studio.
    #[serde(skip)]
    pub(crate) look_seed: Option<std::sync::Arc<crate::look::Seed>>,
}

#[derive(Debug, Default, Serialize)]
pub struct KindCounts {
    pub found: usize,
    pub converted: usize,
    pub skipped: usize,
    pub failed: usize,
    /// CONV-065 (Q-2163): files a later client's reader refused, which are not yet supported.
    #[serde(skip_serializing_if = "is_zero")]
    pub unknown: usize,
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

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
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
    /// CONV-060: a version option the source's fingerprints contradict.
    Version,
}

#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub struct FileError {
    pub file: String,
    pub stage: ErrorStage,
    pub reason: String,
}

/// CONV-065 (Q-2163): a later client's file its reader refused, with the reader's reason.
#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub struct UnknownFile {
    pub file: String,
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

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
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

/// CONV-086: the code of a later client's refused file.
pub(crate) const LATER_FILE_REFUSED: &str = "later_file_refused";

impl WarningClass {
    /// CONV-086: its code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::KnownDefect => "stock_defect",
            Self::Absent => "input_absent",
            Self::Version => "version_contradicted",
        }
    }
}

impl ErrorStage {
    /// CONV-086: its code.
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::Read => "file_read_failed",
            Self::Convert => "file_convert_failed",
            Self::Validate => "file_validate_failed",
            Self::Output => "file_output_failed",
        }
    }
}

impl MissingReason {
    /// CONV-086: its code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::NotIndexed => "reference_not_indexed",
            Self::Ignored => "reference_ignored",
            Self::ExecutableOrLibrary => "reference_program",
            Self::UnsupportedFormat => "reference_unsupported_format",
            Self::FailedToRead => "reference_failed_to_read",
            Self::FailedToConvert => "reference_failed_to_convert",
        }
    }
}

impl Serialize for Warning {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("Warning", 5)?;
        state.serialize_field("file", &self.file)?;
        state.serialize_field("class", &self.class)?;
        crate::codes::serialize_code(&mut state, self.class.code(), &self.reason)?;
        state.serialize_field("reason", &self.reason)?;
        state.end()
    }
}

impl Serialize for FileError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("FileError", 5)?;
        state.serialize_field("file", &self.file)?;
        state.serialize_field("stage", &self.stage)?;
        crate::codes::serialize_code(&mut state, self.stage.code(), &self.reason)?;
        state.serialize_field("reason", &self.reason)?;
        state.end()
    }
}

impl Serialize for UnknownFile {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("UnknownFile", 4)?;
        state.serialize_field("file", &self.file)?;
        crate::codes::serialize_code(&mut state, LATER_FILE_REFUSED, &self.reason)?;
        state.serialize_field("reason", &self.reason)?;
        state.end()
    }
}

impl Serialize for MissingReference {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("MissingReference", 4)?;
        state.serialize_field("file", &self.file)?;
        state.serialize_field("reference", &self.reference)?;
        state.serialize_field("reason", &self.reason)?;
        state.serialize_field("code", self.reason.code())?;
        state.end()
    }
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
    /// CONV-016: the client's packs and what became of each.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packs: Vec<crate::index::PackReport>,
    /// CONV-060 (Q-1853): the language tail the client's tailed tables were read with, and the tails it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_tail: Option<crate::index::TailReport>,
    /// CONV-060: the client and server versions used, when either is not the plain ko1534 the profile is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) versions: Option<crate::version::VersionReport>,
    /// CONV-075: a look's windows, their sources and the IDs it prefixed, when a layer took another client's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) look: Option<crate::look::LookReport>,
    pub kinds: BTreeMap<&'static str, KindCounts>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full_client: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub source_formats: BTreeMap<String, SourceCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) server: Option<crate::server::ServerReport>,
    /// SVD-144: the database backup the server data came from, when `--server` held one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) server_backup: Option<BackupReport>,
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
    /// CONV-072 (Q-2300): the steps that read the window registry and skipped themselves, as the package had none.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) skipped_without_registry: BTreeSet<&'static str>,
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
    /// MAP-118 (Q-2633): the zones whose old-layout terrain the client's version doesn't read, reported in one line.
    #[serde(skip)]
    pub(crate) old_layout_zones: BTreeSet<u32>,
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
    /// CONV-065 (Q-2163): in a later client without rules of its own, the files its readers refused: not yet
    /// supported, so unknown rather than failed.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub unknown_files: BTreeSet<UnknownFile>,
    pub deviations: Vec<Deviation>,
    pub stopped_early: bool,
    /// MAP-198B: the older front-end forms' values the pinned schema does not declare, moved into the profile's
    /// waiting keys.
    #[serde(skip)]
    pub(crate) front_values_waiting: BTreeMap<String, toml::Value>,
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
            versions: options.versions.clone(),
            options,
            input,
            packs: Vec::new(),
            client_tail: None,
            look: None,
            kinds,
            full_client: false,
            source_formats: BTreeMap::new(),
            server: None,
            server_backup: None,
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
            skipped_without_registry: BTreeSet::new(),
            helper_hidden_groups: Vec::new(),
            helper_rows: BTreeMap::new(),
            tables_waiting: BTreeMap::new(),
            settings_unresolved: BTreeSet::new(),
            death_clip_seconds: BTreeMap::new(),
            place_names: BTreeMap::new(),
            zone_names: BTreeMap::new(),
            old_layout_zones: BTreeSet::new(),
            references: BTreeMap::new(),
            program_text: BTreeMap::new(),
            warnings: BTreeSet::new(),
            errors: BTreeSet::new(),
            missing_references: BTreeSet::new(),
            dangling_references: BTreeSet::new(),
            opened_by_fixed_name: BTreeMap::new(),
            unused_files: BTreeSet::new(),
            unknown_files: BTreeSet::new(),
            deviations: Vec::new(),
            stopped_early: false,
            front_values_waiting: BTreeMap::new(),
        }
    }

    pub(crate) fn record_profile_rules(&mut self) -> crate::plugin::FormatResult<()> {
        use crate::profile::{item_values, skills};
        let mut keys_waiting = item_values::waiting()?;
        keys_waiting.extend(skills::waiting()?);
        // KOP-190 (Q-1976): the held party values the pinned schema does not declare.
        keys_waiting.extend(crate::profile::npc::waiting()?);
        // WRN-052 (Q-1989): the held object values the pinned schema does not declare.
        keys_waiting.extend(crate::zone::table::waiting()?);
        // HUD-108 (Q-2018): the information box rules' `left`, held until the pinned engine takes it.
        keys_waiting.extend(crate::profile::helper::hud_waiting()?);
        // CONV-062 (GST-052): the client version's own front values the pinned schema does not declare.
        let version = self
            .versions
            .as_ref()
            .map_or(Default::default(), |versions| versions.client);
        keys_waiting.extend(crate::profile::front::waiting(version)?);
        // MAP-198B (Q-2258 to Q-2262): the older front-end forms' values.
        keys_waiting.extend(self.front_values_waiting.clone());
        // KOP-346 to KOP-353: the event rooms' values.
        if let Some(server) = &self.server {
            keys_waiting.extend(server.values_waiting.clone());
        }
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

    /// CONV-065 (Q-2163): a file its reader refused. In a client detected as a later version without rules of its
    /// own, the file is unknown (not yet supported) and nothing fails; otherwise it fails at the read stage. Returns
    /// whether it failed. `kind` is counted when given.
    pub(crate) fn refuse(&mut self, kind: Option<&'static str>, file: &str, reason: String) -> bool {
        if !self
            .versions
            .as_ref()
            .is_some_and(crate::version::VersionReport::later_without_rules)
        {
            match kind {
                Some(kind) => self.fail(kind, file, ErrorStage::Read, reason),
                None => {
                    self.errors.insert(FileError {
                        file: file.to_owned(),
                        stage: ErrorStage::Read,
                        reason,
                    });
                }
            }
            return true;
        }
        if let Some(kind) = kind {
            self.kinds.entry(kind).or_default().unknown += 1;
        }
        self.unknown_files.insert(UnknownFile {
            file: file.to_owned(),
            reason,
        });
        false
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

/// SVD-144: the backup's inventory in `report.json`. Names, types and counts only: never a record of any table.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct BackupReport {
    file: String,
    /// The SQL Server release the backup set's software version names.
    release: &'static str,
    /// The backup software's version as the backup set records it (SQL Server's major and minor version).
    sql_server_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    backup_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    utc_offset_minutes: Option<i32>,
    /// The size of the backup's log section. The log is not replayed: changes it holds that had not reached the
    /// data pages when the backup was taken are missing.
    log_bytes: u64,
    tables: Vec<BackupTable>,
    refused: Vec<BackupRefusal>,
    /// The tables whose records were decoded.
    read_trace: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    other_backups: Vec<OtherBackup>,
    /// SVD-144: the data blocks skipped as not pages (SVD-143), by file offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped_blocks: Option<SkippedBlocks>,
}

#[derive(Clone, Debug, Serialize)]
struct SkippedBlocks {
    count: usize,
    offsets: Vec<u64>,
}

#[derive(Clone, Debug, Serialize)]
struct BackupTable {
    name: String,
    status: &'static str,
    columns: Vec<BackupColumn>,
    catalog_rows: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    slots: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rows_read: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pages_skipped: Option<u64>,
    /// Data pages carrying a page checksum, which is not verified.
    #[serde(skip_serializing_if = "Option::is_none")]
    unverified_checksum_pages: Option<u64>,
    /// SVD-143, SVD-144: data pages naming the table as a database upgraded from SQL Server 2000 does.
    #[serde(skip_serializing_if = "Option::is_none")]
    upgraded_pages: Option<u64>,
    /// SVD-143: rows left out because a large text value of theirs could not be followed.
    #[serde(skip_serializing_if = "Option::is_none")]
    rows_failed: Option<u64>,
    /// SVD-143 (Q-1995): the columns of a read table that were not decoded, skipped by their stored length.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    skipped_columns: Vec<BackupSkippedColumn>,
}

#[derive(Clone, Debug, Serialize)]
struct BackupSkippedColumn {
    name: String,
    reason: &'static str,
}

#[derive(Clone, Debug, Serialize)]
struct BackupColumn {
    name: String,
    #[serde(rename = "type")]
    sql_type: String,
}

#[derive(Clone, Debug, Serialize)]
struct BackupRefusal {
    table: String,
    reason: String,
}

#[derive(Clone, Debug, Serialize)]
struct OtherBackup {
    file: String,
}

impl From<&ko_formats::server_export::BackupInventory> for BackupReport {
    fn from(inventory: &ko_formats::server_export::BackupInventory) -> Self {
        use ko_formats::server_export::TableStatus;
        let slash = |path: &std::path::Path| path.to_string_lossy().replace('\\', "/");
        Self {
            file: slash(&inventory.file),
            release: inventory.release,
            sql_server_version: format!(
                "{}.{}",
                inventory.software_version.0, inventory.software_version.1
            ),
            backup_date: inventory.written.clone(),
            utc_offset_minutes: inventory.utc_offset_minutes,
            log_bytes: inventory.log_bytes,
            tables: inventory
                .tables
                .iter()
                .map(|table| BackupTable {
                    name: table.name.clone(),
                    status: match table.status {
                        TableStatus::Read => "read",
                        TableStatus::Personal => "personal",
                        TableStatus::Unknown => "unknown",
                    },
                    columns: table
                        .columns
                        .iter()
                        .map(|(name, sql_type)| BackupColumn {
                            name: name.clone(),
                            sql_type: sql_type.clone(),
                        })
                        .collect(),
                    catalog_rows: table.catalog_rows,
                    slots: table.slots,
                    rows_read: table.rows_read,
                    pages_skipped: table.pages_skipped,
                    unverified_checksum_pages: table.unverified_checksums,
                    upgraded_pages: table.upgraded_pages,
                    rows_failed: table.rows_failed,
                    skipped_columns: table
                        .skipped_columns
                        .iter()
                        .map(|column| BackupSkippedColumn {
                            name: column.name.clone(),
                            reason: column.reason,
                        })
                        .collect(),
                })
                .collect(),
            refused: inventory
                .refused
                .iter()
                .map(|refused| BackupRefusal {
                    table: refused.table.clone(),
                    reason: refused.reason.clone(),
                })
                .collect(),
            read_trace: inventory.read_trace.clone(),
            other_backups: inventory
                .other_backups
                .iter()
                .map(|other| OtherBackup {
                    file: slash(&other.file),
                })
                .collect(),
            skipped_blocks: (!inventory.skipped_blocks.is_empty()).then(|| SkippedBlocks {
                count: inventory.skipped_blocks.len(),
                offsets: inventory.skipped_blocks.clone(),
            }),
        }
    }
}
