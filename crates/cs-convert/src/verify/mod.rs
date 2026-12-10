//! CONV-003 checks against converted assets.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use cs_formats::{mesh::MeshAsset, shape::ShapeAsset, table};
use cs_pack_core::AssetId;
use cs_profile::{
    FolderSource, MemorySource, Profile, ProfileSource,
    engine::{self, items::ItemProfile},
};
use cs_script::{CompiledTables, Side, profile::RuleLoader};
use cs_world::environment::Settings as SkySettings;
use ko_formats::{meshes::n3pmesh::ProgressiveMesh, n3shape::Shape};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    asset::Target,
    index::{CURSOR_PROGRAM, ClientIndex, FileClass, extension},
    plugin::Format,
    plugin::FormatResult,
    profile::cursors,
    report::{ErrorStage, FileError, RunOptions},
    sky::SkyFormat,
    writer::PACKAGE_NAME,
};

mod character;
pub mod dressing;
mod effects;
mod front;
pub mod joints;
pub(crate) mod minimap;
pub mod progressive;
mod settings;
pub mod shape;
mod sky;
mod terrain;

type Counts = BTreeMap<&'static str, usize>;
type Check = Result<(), &'static str>;

#[derive(Default, Serialize)]
struct Verification {
    counts: Counts,
    failures: Counts,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    diagnostics: BTreeMap<&'static str, String>,
    /// Where a failed check differed, by failure: at most `MAX_DETAILS` entries each.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    details: BTreeMap<&'static str, Vec<sky::Detail>>,
    /// MAP-166: where a mesh part matrix differed, by failure: at most `MAX_DETAILS` entries each.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    matrix_details: BTreeMap<&'static str, Vec<effects::MatrixDetail>>,
}

const MAX_DETAILS: usize = 20;

impl Verification {
    fn count(&mut self, key: &'static str, count: usize) {
        *self.counts.entry(key).or_default() += count;
    }

    fn fail(&mut self, key: &'static str, count: usize) {
        if count > 0 {
            *self.failures.entry(key).or_default() += count;
        }
    }

    fn merge(mut self, other: Self) -> Self {
        for (key, count) in other.counts {
            *self.counts.entry(key).or_default() += count;
        }
        for (key, count) in other.failures {
            *self.failures.entry(key).or_default() += count;
        }
        self.diagnostics.extend(other.diagnostics);
        for (key, details) in other.details {
            self.detail(key, details);
        }
        for (key, details) in other.matrix_details {
            self.matrix_detail(key, details);
        }
        self
    }

    fn detail(&mut self, key: &'static str, details: impl IntoIterator<Item = sky::Detail>) {
        let list = self.details.entry(key).or_default();
        let room = MAX_DETAILS.saturating_sub(list.len());
        list.extend(details.into_iter().take(room));
    }

    fn matrix_detail(&mut self, key: &'static str, details: impl IntoIterator<Item = effects::MatrixDetail>) {
        let list = self.matrix_details.entry(key).or_default();
        let room = MAX_DETAILS.saturating_sub(list.len());
        list.extend(details.into_iter().take(room));
    }

    fn record(&mut self, key: &'static str, outcome: FormatResult<usize>) {
        match outcome {
            Ok(count) => self.count(key, count),
            Err(error) => {
                self.fail(key, 1);
                self.diagnostics.insert(key, error.to_string());
            }
        }
    }
}

// The conversion report supplies the input selection for numeric verification.
#[derive(Deserialize)]
struct ConversionReport {
    options: RunOptions,
    #[serde(default)]
    full_client: bool,
    kinds: BTreeMap<String, Coverage>,
    errors: Vec<FileError>,
    effects: Option<effects::EffectCoverage>,
    unused_files: BTreeSet<String>,
    #[serde(default)]
    front_omitted: BTreeSet<String>,
    #[serde(default)]
    references: BTreeMap<String, ReferenceCounts>,
    #[serde(default)]
    warnings: Vec<ReportWarning>,
    #[serde(default)]
    helper_hidden_groups: Vec<String>,
    #[serde(default)]
    settings_unresolved: BTreeSet<String>,
    #[serde(default)]
    dangling_references: Vec<DanglingReference>,
    stopped_early: bool,
}

#[derive(Deserialize)]
struct DanglingReference {
    #[serde(default)]
    known_gap: Option<String>,
}

#[derive(Deserialize)]
struct ReferenceCounts {
    resolved: usize,
    nulled: usize,
}

#[derive(Deserialize)]
struct ReportWarning {
    file: String,
    reason: String,
}

#[derive(Deserialize)]
struct Coverage {
    found: usize,
    #[serde(default)]
    converted: usize,
}

struct Package(PathBuf);

/// Validate the authored item profile and its rule exports using the package's constants table.
/// The package's profile files as cs-pack's authoring load sees them: references (including
/// table rows such as CHA-010's stat names) are deferred until the tables are compiled.
pub fn authoring_source(root: &Path) -> FormatResult<MemorySource> {
    Package(root.canonicalize()?).profile_source()
}

pub fn load_authoring_item_profile(source: &dyn ProfileSource, root: &Path) -> FormatResult<ItemProfile> {
    let package = Package(root.canonicalize()?);
    let constants = "ko/constants";
    let rows = "tables/ko/constants.toml";
    let mut compiled = CompiledTables::new();
    if read_file_exists(&package.0.join(rows)) {
        let schema_id = cs_profile::schema_file_id(constants);
        let options = table::SourceOptions::default();
        let schema = table::source::read_schema(&schema_id, &package.read_id(&schema_id)?, &options)
            .map_err(|errors| format!("{schema_id}: {errors:?}"))?;
        let result = table::compile_with_schema(
            &schema,
            rows,
            &package.read_id(rows)?,
            &table::NoResolver,
            &options,
        )
        .map_err(|errors| format!("{rows}: {errors:?}"))?;
        compiled.insert(
            constants,
            table::Table::from_bytes_expecting(&result.bytes, &schema)?,
        );
    }
    load_item_profile(source, compiled)
}

/// Load structured item options and validate server rule exports against compiled tables.
pub fn load_item_profile(source: &dyn ProfileSource, compiled: CompiledTables) -> FormatResult<ItemProfile> {
    let mut loader = RuleLoader::new(Side::Server).with_tables(std::sync::Arc::new(compiled));
    Ok(ItemProfile::load_with_rule_exports(
        source,
        &engine::profile_schema()?,
        &engine::engine_tables()?,
        |profile, file, bytes| loader.exports(profile, file, bytes),
    )?)
}

impl Package {
    fn profile_source(&self) -> FormatResult<MemorySource> {
        // Match cs-pack's authoring load, which defers references until tables are compiled.
        let folder = FolderSource::new(&self.0);
        let mut source = MemorySource::new().with_deferred_references();
        for id in folder.list(cs_profile::PROFILE_PREFIX)? {
            let bytes = folder.read(&id, cs_profile::MAX_FILE_BYTES)?;
            source.insert(id, bytes);
        }
        Ok(source)
    }

    fn load_profile(&self) -> FormatResult<Profile> {
        let items = self.load_item_profile(&self.profile_source()?)?;
        Ok(items.profile().clone())
    }

    fn load_item_profile(&self, source: &MemorySource) -> FormatResult<ItemProfile> {
        load_authoring_item_profile(source, &self.0)
    }

    fn read_id(&self, id: &str) -> FormatResult<Vec<u8>> {
        let id = id.parse()?;
        self.read(&id).map_err(|reason| format!("{id}: {reason}").into())
    }

    fn read(&self, id: &AssetId) -> Result<Vec<u8>, &'static str> {
        read_file(&self.0.join(id.as_str())).map_err(|_| "converted asset missing or unreadable")
    }

    fn read_target(&self, target: Target, source: &str) -> Result<Vec<u8>, &'static str> {
        self.read(&target_id(target, source)?)
    }
}

fn read_file_exists(path: &Path) -> bool {
    fs::canonicalize(path).is_ok_and(|canonical| canonical == path) && path.is_file()
}

fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    if fs::canonicalize(path)? != path || !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular output file",
        ));
    }
    fs::read(path)
}

fn target_id(target: Target, source: &str) -> Result<AssetId, &'static str> {
    target.asset_id(source).map_err(|_| "invalid asset ID")
}

pub(crate) fn run(index: &ClientIndex, out: &Path, stdout: &mut impl Write) -> FormatResult<bool> {
    let package = Package(out.join(PACKAGE_NAME));
    if out.starts_with(index.root()) || index.root().starts_with(&package.0) {
        return Err("verification output overlaps the client tree".into());
    }
    if fs::canonicalize(&package.0)? != package.0 || !package.0.is_dir() {
        return Err("expected a regular package directory".into());
    }
    let report: ConversionReport = serde_json::from_slice(&read_file(&out.join("report.json"))?)?;
    if report.stopped_early {
        return Err("conversion stopped before writing a package".into());
    }
    let sky_kind = SkyFormat::KIND;
    let verify_sky = report.kinds.contains_key(sky_kind);
    let mut found = BTreeMap::new();
    let checks: Vec<_> = index
        .files()
        .filter(|file| file.class() == FileClass::Data)
        .filter_map(|file| {
            let key = file.key();
            let kind = extension(key)?;
            if !matches!(
                kind,
                "n3pmesh" | "n3shape" | "n3joint" | "n3chr" | "n3cpart" | "n3cskin" | "gtd"
            ) && !(kind == sky_kind && verify_sky)
            {
                return None;
            }
            *found.entry(kind).or_default() += 1;
            let selected = report.options.only.is_empty() || report.options.only.contains(kind);
            // CONV-012: a run converts the files the report does not list as unused, and every file with `--all`.
            let covered = report.options.all || !report.unused_files.contains(key);
            (selected && covered && !report.front_omitted.contains(key)).then_some((key, kind))
        })
        .collect();
    let sky_settings = checks
        .iter()
        .any(|&(_, kind)| kind == sky_kind)
        .then(|| {
            package
                .load_profile()
                .map(|profile| SkySettings::from_profile(&profile))
        })
        .transpose()?;
    // Match conversion's stem fallback when the zone table is unavailable.
    let terrain_maps = if checks.iter().any(|&(_, kind)| kind == "gtd") {
        crate::terrain::load_zone_maps(index).unwrap_or_default()
    } else {
        crate::terrain::ZoneMaps::new()
    };
    let mut result = checks
        .par_iter()
        .map(|&(key, kind)| {
            let mut check = Verification::default();
            let outcome = match kind {
                "n3pmesh" => check_progressive(index, &package, key, &mut check.counts),
                "n3shape" => check_shape(index, &package, key, &mut check.counts),
                "n3joint" => character::check_skeleton(index, &package, key, &mut check.counts),
                "n3chr" => character::check_character(index, &package, key, &mut check.counts),
                "n3cpart" | "n3cskin" => character::check_part(index, &package, key, kind, &mut check.counts),
                "gtd" => terrain::check(index, &package, key, &terrain_maps, &mut check),
                "n3sky" => sky_settings
                    .ok_or("environment profile missing")
                    .and_then(|settings| sky::check(index, &package, key, settings, &mut check)),
                _ => Err("unsupported numeric check kind"),
            };
            if let Err(reason) = outcome {
                *check.failures.entry(reason).or_default() += 1;
            }
            check
        })
        .reduce(Verification::default, Verification::merge);
    for kind in [
        "n3pmesh", "n3shape", "n3joint", "n3chr", "n3cpart", "n3cskin", "gtd", sky_kind,
    ] {
        let expected = report.kinds.get(kind).map_or(0, |counts| counts.found);
        if found.get(kind).copied().unwrap_or(0) != expected {
            *result
                .failures
                .entry("stock input inventory differs from conversion report")
                .or_default() += 1;
        }
    }
    for error in &report.errors {
        if error.file == CURSOR_PROGRAM
            && error.stage == ErrorStage::Read
            && error.reason == cursors::MISSING_PROGRAM
            && index.lookup(CURSOR_PROGRAM).is_none()
        {
            result.record(
                "MAP-129 missing-program fallback",
                package
                    .read_id(engine::ui::CURSORS_FILE)
                    .and_then(|bytes| cursors::verify_missing_program(&package.0, &bytes)),
            );
        } else {
            result.fail("conversion errors in report", 1);
        }
    }
    // CONV-012: every asset ID a converted file names exists in the package, or is a known gap.
    result.fail(
        "CONV-012 dangling asset references",
        report
            .dangling_references
            .iter()
            .filter(|reference| reference.known_gap.is_none())
            .count(),
    );
    result = result.merge(effects::check(index, &package, &report)?);
    check_face_axes(&package, &mut result)?;
    let stock_front = crate::profile::front::Sources::load(index, report.full_client).enabled;
    if stock_front {
        front::check(&package, &report, &mut result);
    }
    if report.full_client && index.lookup(dressing::CREATION).is_some() {
        dressing::check(index, &package, &mut result);
    }
    // MAP-223: zone rows are converted with the zone table.
    if index.lookup(crate::sky::ZONES_TABLE).is_some()
        && read_file_exists(&package.0.join(minimap::CONVERTED_TABLE))
    {
        minimap::check(index, &package, &mut result);
    }
    if stock_front
        || !report.helper_hidden_groups.is_empty()
        || !report.settings_unresolved.is_empty()
        || read_file_exists(&package.0.join(engine::settings::FILE))
    {
        settings::check(index, &package, &report, &mut result);
    }
    for key in [joints::UNEXPLAINED, character::UNEXPLAINED_VERTICES] {
        result.counts.entry(key).or_default();
    }
    serde_json::to_writer_pretty(&mut *stdout, &result)?;
    writeln!(stdout)?;
    Ok(result.failures.is_empty())
}

fn check_progressive(index: &ClientIndex, package: &Package, key: &str, counts: &mut Counts) -> Check {
    let stock = ProgressiveMesh::read(index.open(key).map_err(|_| "MAP-100 stock mesh unreadable")?)
        .map_err(|_| "MAP-100 stock mesh invalid")?;
    let actual = MeshAsset::from_slice(&package.read_target(Target::Mesh, key)?)
        .map_err(|_| "MAP-100 converted mesh invalid")?;
    progressive::compare(&stock, &actual)?;
    let midpoints = stock
        .lod
        .array_windows()
        .map(|[a, b]| (a.distance_value + b.distance_value) / 2.0);
    let fallback =
        (midpoints.len() == 0).then(|| stock.lod.first().map_or(0.0, |entry| entry.distance_value));
    progressive::compare_distances(&stock, &actual, midpoints.chain(fallback))?;
    *counts.entry("MAP-100 progressive meshes").or_default() += 1;
    Ok(())
}

/// MAP-051 (Q-1050): every camera-facing part of every converted shape, object and zone placement shapes alike,
/// turns its local -z towards the eye.
fn check_face_axes(package: &Package, result: &mut Verification) -> FormatResult<()> {
    let ids = FolderSource::new(&package.0).list("")?;
    let checked = ids
        .par_iter()
        .filter(|id| id.ends_with(".shape.glb"))
        .map(|id| {
            let shape = package
                .read_id(id)
                .ok()
                .and_then(|bytes| ShapeAsset::from_slice(&bytes).ok());
            shape.map_or((0, 0, 1), |shape| {
                let (facing, missing) = shape::face_axis_check(&shape);
                (facing, missing, 0)
            })
        })
        .reduce(|| (0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
    let (facing, missing, unreadable) = checked;
    result.count("MAP-051 face-camera parts", facing);
    result.fail("MAP-051 face-camera parts without face_axis minus_z", missing);
    result.fail("MAP-051 converted shape unreadable", unreadable);
    Ok(())
}

fn check_shape(index: &ClientIndex, package: &Package, key: &str, counts: &mut Counts) -> Check {
    let stock = Shape::read(index.open(key).map_err(|_| "MAP-101 stock shape unreadable")?)
        .map_err(|_| "MAP-101 stock shape invalid")?;
    let actual = ShapeAsset::from_slice(&package.read_target(Target::Shape, key)?)
        .map_err(|_| "MAP-101 converted shape invalid")?;
    if !shape::matrix_check(&stock, &actual) {
        return Err("MAP-101 part matrices differ");
    }
    *counts.entry("MAP-101 shapes").or_default() += 1;
    *counts.entry("MAP-101 part matrix samples").or_default() += 3 * stock.parts.len();
    Ok(())
}
