use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    num::NonZeroUsize,
};

use cs_pack_core::AssetKind;
use rayon::{ThreadPool, ThreadPoolBuilder, prelude::*};

use crate::{
    asset::ValidatedAsset,
    cli::{
        sound::SoundFileFormat,
        sound_table::{self, SoundTableFormat},
    },
    effect::EffectFormat,
    effects_table,
    fxplug::FxPlugFormat,
    index::{ClientIndex, FileClass, extension},
    items,
    layout::{self, LayoutFormat, UiTableFormat},
    looks::{self, LooksFormat},
    plugin::{ConversionContext, DeviationNote, ErasedParsed, Format, FormatResult, Registry, TextureUse},
    profile, raw_table, references,
    report::{
        Deviation, ErrorStage, FileError, KindCounts, MissingReason, MissingReference, Report, RunOptions,
        Warning, WarningClass,
    },
    sky::{self, SkyFormat},
    terrain::{self, TerrainFormat},
    writer::Package,
    zone,
};

// Fixed independently of --jobs. A strict run consumes results through the
// first error in this order, even if some peers have already finished.
const BATCH_SIZE: usize = 64;

/// CONV-056 (Q-1816): a preview's scope, per entry rather than per kind. The walk starts from `entries` and follows
/// everything they refer to; the roots of the `context` kinds (the UI table, the text tables) are read and converted
/// but their references are not followed, so the registry and texts come with the entry without every layout they
/// name. With `hud`, the entries also take the layouts of the HUD's windows. `--only`'s kinds still apply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Scope {
    pub(crate) entries: BTreeSet<String>,
    pub(crate) hud: bool,
    pub(crate) context: Vec<&'static str>,
    /// CONV-066: the entries' own files only, with what they refer to: none of the steps a run without `--only` adds
    /// for a whole client (its tables, the profile they feed, the fixed-name files). The Character tab converts a
    /// chosen item's files so.
    pub(crate) files_only: bool,
    /// CONV-066 (Q-1859): the entries also take the front end's own inputs (the select rigs, the select scenes'
    /// inputs, the front-end sounds and its windows' layouts, with the UI table as context), so that a run that writes
    /// the front-end profile has what it needs and the nation and race names come from the client. A client without
    /// a front end is left as it is.
    pub(crate) front: bool,
    /// CONV-066: the weapon glows (effect table rows, MAP-162) a dressing draws: the entries also take each glow's skin
    /// and tail bundles, and the glows are written from them as the whole client's run writes them.
    pub(crate) glows: BTreeSet<u32>,
}

/// CONV-066: whether a run is the character tab's: a scoped run without `--only`. Its tables convert whole, as
/// `convert` converts them, and its files are only the scope's; its item looks rows name every part and plug the
/// client holds, converted or not, since the tab converts each chosen item's files on demand.
pub(crate) fn looks_on_demand(options: &RunOptions) -> bool {
    options
        .scope
        .as_ref()
        .is_some_and(|scope| !scope.files_only && options.only.is_empty())
}

pub(crate) fn run(
    index: &ClientIndex,
    registry: &Registry,
    jobs: Option<NonZeroUsize>,
    options: RunOptions,
    server: Option<crate::server::ServerData>,
) -> FormatResult<(Package, Report)> {
    run_until(index, registry, jobs, options, server, false)
}

/// CONV-012's reference walk, as a default run without a server export walks it: the client's data files that nothing
/// refers to (the report's unused list). The files the walk reaches are not converted; the tables the run reads still
/// are, since reading them settles the list. The import studio's scan uses it (CONV-052).
/// The studio's scan passes `sharing`: its pool's steps pass the scan's gate, and a cancelled scan stops the walk at
/// its next batch (the list is then incomplete, and the scan discards it).
pub(crate) fn unreferenced(
    index: &ClientIndex,
    registry: &Registry,
    jobs: Option<NonZeroUsize>,
    sharing: crate::sharing::Sharing,
) -> FormatResult<BTreeSet<String>> {
    let options = RunOptions {
        sharing,
        ..RunOptions::default()
    };
    let (_, report) = run_until(index, registry, jobs, options, None, true)?;
    Ok(report.unused_files)
}

/// A run; with `walk_only` the files the reference walk reaches are not converted.
fn run_until(
    index: &ClientIndex,
    registry: &Registry,
    jobs: Option<NonZeroUsize>,
    options: RunOptions,
    mut server: Option<crate::server::ServerData>,
    walk_only: bool,
) -> FormatResult<(Package, Report)> {
    let mut threads = ThreadPoolBuilder::new();
    if let Some(jobs) = jobs {
        threads = threads.num_threads(jobs.get());
    }
    let pool = threads.build()?;

    let inputs: BTreeMap<_, _> = index
        .files()
        .filter_map(|file| {
            let key = file.key();
            // CONV-063: a file another of its asset ID supersedes is not converted; it is listed as unused.
            if file.class() != FileClass::Data || index.superseded().contains(key) {
                return None;
            }
            Some((key, registry.for_client_file(index, key)?))
        })
        .collect();
    let mut counts: BTreeMap<_, KindCounts> = registry
        .formats()
        .filter(|format| options.only.contains(format.kind()))
        .map(|format| (format.kind(), KindCounts::default()))
        .collect();
    for format in inputs.values() {
        counts.entry(format.kind()).or_default().found += 1;
    }
    let mut root_references: BTreeSet<_> = registry
        .formats()
        .filter(|format| selected(&options, format.kind()))
        .flat_map(|format| format.roots(index))
        .collect();
    if options.only.contains(EffectFormat::KIND) {
        root_references.extend(
            registry
                .formats()
                .filter(|format| matches!(format.kind(), effects_table::KIND | FxPlugFormat::KIND))
                .flat_map(|format| format.roots(index)),
        );
    }
    let mut report = Report::new(options, index.counts(), counts);
    report.packs = index.packs().to_vec();
    report.client_tail = Some(index.tail_report());
    for reason in report
        .versions
        .iter_mut()
        .flat_map(|versions| std::mem::take(&mut versions.warnings))
    {
        report.warnings.insert(Warning {
            file: String::new(),
            class: WarningClass::Version,
            reason,
        });
    }
    std::sync::Arc::clone(&report.options.program_texts).record(&mut report);
    report.server = server.as_ref().map(crate::server::ServerData::report);
    report.server_backup = server
        .as_ref()
        .and_then(|server| server.export.backup.as_ref())
        .map(crate::report::BackupReport::from);
    // CONV-066: the scope's own files only: no zones, sky roots, unused list, tables or profile.
    let files_only = report
        .options
        .scope
        .as_ref()
        .is_some_and(|scope| scope.files_only);
    report.full_client = registry.cover_all_by_default && report.options.only.is_empty() && !files_only;
    let front = profile::front::Sources::load(index, report.full_client);
    root_references.retain(|key| {
        index
            .lookup(key)
            .is_none_or(|file| !front.omitted.contains(file.key()))
    });
    root_references.extend(front.roots());
    if report.full_client {
        root_references.extend(
            profile::helper::textures()
                .chain([
                    "ui/stadium_01.dxt",
                    "ui/stadium_02.dxt",
                    "ui/stadium_03.dxt",
                    "ui/stadium_04.dxt",
                    "ui/stadium_05.dxt",
                ])
                // MAP-640 (Q-1555): the event-result swap textures are converted with or without a server export.
                .chain(profile::front::WAR_LOADING_TEXTURES)
                .map(str::to_owned)
                .chain(profile::skills::hotkey_frames())
                .filter(|path| index.lookup(path).is_some()),
        );
    }
    if registry.cover_all_by_default {
        for suffix in inputs.keys().filter_map(|key| extension(key)) {
            report.source_formats.entry(suffix.to_owned()).or_default().found += 1;
        }
    }
    report.helper_omitted = inputs
        .keys()
        .filter(|key| profile::helper::omit_asset(key))
        .map(|key| (*key).to_owned())
        .collect();
    let inputs: BTreeMap<_, _> = inputs
        .into_iter()
        .filter(|(key, _)| !front.omitted.contains(*key) && !report.helper_omitted.contains(*key))
        // MAP-819 and MAP-445: not converted even with `--all`; the report lists them as unused (CONV-012).
        .filter(|(key, _)| !layout::unconverted_file(key))
        // Q-2115 (CONV-060): a layout of another of the client's tails is not converted; the tail report lists it.
        .filter(|(key, _)| index.other_tail(key).is_none())
        .collect();
    report.front_omitted.clone_from(&front.omitted);
    let raw_tables = if report.full_client {
        raw_table::Sources::load(index, &mut report)
    } else {
        raw_table::Sources::default()
    };
    // CONV-012: the files the converted tables and profile values name by asset ID are followed as references.
    if report.full_client {
        root_references.extend(
            references::table_roots(index, &raw_tables, server.as_ref())?
                .into_iter()
                .filter(|reference| data_key(index, reference).is_some_and(|key| inputs.contains_key(key))),
        );
    }
    // CONV-012 (Q-1567): a file the converter opens only by a fixed name is rooted, converted and reported.
    let fixed_names = if report.full_client {
        references::fixed_names(index, front.enabled)
    } else {
        BTreeMap::new()
    };
    root_references.extend(
        fixed_names
            .keys()
            .filter(|key| inputs.contains_key(key.as_str()))
            .cloned(),
    );
    let lookups = references::Lookups::default();
    let zones = if !report.stopped_early
        && !files_only
        && registry.cover_all_by_default
        && selected(&report.options, zone::KIND)
    {
        zone::Sources::load(index, &mut report)
    } else {
        zone::Sources::default()
    };
    root_references.extend(
        zones
            .dependencies()
            .filter(|reference| data_key(index, reference).is_none_or(|key| inputs.contains_key(key))),
    );
    let read_sky_roots = !report.stopped_early
        && !files_only
        && registry.has_kind(SkyFormat::KIND)
        && selected(&report.options, SkyFormat::KIND)
        && index.lookup(sky::ZONES_TABLE).is_some();
    if read_sky_roots {
        match sky::zone_roots(index) {
            Ok(references) => root_references.extend(references),
            // CONV-065 (Q-2163): in a later client, a zones table its reader refuses is unknown.
            Err(error) => {
                if report.refuse(None, &index.key_of(sky::ZONES_TABLE), error.to_string()) {
                    report.stopped_early = report.options.strict;
                }
            }
        }
    }
    // CONV-056: a preview's scope replaces the roots.
    let mut context = BTreeSet::new();
    if let Some(scope) = report.options.scope.clone() {
        let mut entries = scope.entries;
        entries.extend(effects_table::glow_entries(index, &scope.glows)?);
        // MAP-129 (Q-2058): a run that writes the front end writes the cursor map, which names the texture cursors when
        // they stand in for the program's; they are entries too, as they are roots of a whole run.
        if !scope.files_only && front.enabled {
            entries.extend(profile::cursors::stand_in_roots(index));
        }
        if scope.hud {
            entries.extend(layout::hud_layouts(index)?);
        }
        // The front end's window registry comes from the UI table, read as context.
        let mut kinds = scope.context.clone();
        if scope.front && front.enabled {
            entries.extend(front.inputs(index)?);
            kinds.push(UiTableFormat::KIND);
        }
        let entries: BTreeSet<_> = entries
            .iter()
            .filter_map(|reference| data_key(index, reference))
            .collect();
        context = registry
            .formats()
            .filter(|format| kinds.contains(&format.kind()))
            .flat_map(|format| format.roots(index))
            .filter_map(|reference| data_key(index, &reference))
            .filter(|key| !entries.contains(key))
            .collect();
        root_references = entries
            .iter()
            .chain(&context)
            .map(|key| (*key).to_owned())
            .collect();
    }
    let roots: BTreeSet<_> = root_references
        .iter()
        .filter_map(|reference| data_key(index, reference))
        .collect();
    let discovery = if report.stopped_early {
        Discovery::default()
    } else {
        discover(index, &pool, &inputs, &roots, &context, &mut report)
    };
    let mut clashes_reported = false;
    // MAP-118 (Q-2633): one line for every old-layout terrain the client's version doesn't read, naming its zones.
    let (old_terrains, old_zones) = terrain::old_layout_zones(&discovery.parsed);
    if !old_terrains.is_empty() {
        report.warnings.insert(Warning {
            file: terrain::ZONE_TABLE.to_owned(),
            class: WarningClass::KnownDefect,
            reason: terrain::old_layout_line(old_terrains.len(), &old_zones),
        });
    }
    report.old_layout_zones = old_zones;
    report_missing(
        index,
        &inputs,
        &root_references,
        &discovery,
        &front.omitted,
        &mut report,
    );
    looks::check_tables(&discovery.parsed, &mut report);
    let mut package = Package::default();
    let mut texture_uses = BTreeMap::new();
    if !report.stopped_early {
        let (mut reachable, uses) = reachable_assets(index, roots.iter().copied(), &discovery.parsed);
        texture_uses = uses;
        if roots.iter().any(|key| extension(key) == Some("gtd")) {
            reachable.insert(terrain::ZONE_TABLE);
        }
        if !fixed_names.is_empty() {
            let table_rooted = roots
                .iter()
                .copied()
                .filter(|key| !fixed_names.contains_key(*key));
            let reached = reachable_assets(index, table_rooted, &discovery.parsed).0;
            report.opened_by_fixed_name = fixed_names
                .into_iter()
                .filter(|(key, _)| reachable.contains(key.as_str()) && !reached.contains(key.as_str()))
                .collect();
        }
        preserve_effect_textures(index, &discovery.parsed, &mut texture_uses, &mut report);
        layout::preserve_textures(index, &discovery.parsed, &mut texture_uses);
        // CONV-012: the unused list is exactly what a default run leaves out.
        report.unused_files.extend(
            index
                .files()
                .filter(|_| !files_only)
                .filter(|file| {
                    file.class() == FileClass::Data
                        && (!reachable.contains(file.key()) || front.omitted.contains(file.key()))
                        && !(read_sky_roots && file.key() == sky::ZONES_TABLE)
                        && !index.is_read_pack_file(file.key())
                })
                .map(|file| file.key().to_owned()),
        );
        // 51d §3.5 (Q-2303, Q-2311): a shape file with no drawable part converts to nothing. It is left out, with a
        // warning, when nothing refers to it, and an error when something does.
        if !walk_only {
            report_empty_shapes(&inputs, &discovery.parsed, &reachable, &mut report);
            report_plug_tails(&discovery.parsed, &mut report);
        }
        report_name_clashes(&inputs, &discovery.clashes, Some(&reachable), &mut report);
        clashes_reported = true;
        // The walk alone converts no file of its own; the table steps below still run, as they settle which tables
        // the run reads.
        if !walk_only {
            convert(
                index,
                &pool,
                &inputs,
                &discovery.parsed,
                &texture_uses,
                &mut report,
                &mut package,
            );
        }
        // CONV-072 (Q-2300): a base detected as a later version registers no windows of its own; it takes the look's
        // here, before the profile and server steps that read them.
        if let Some(seed) = report.options.look_seed.clone()
            && package
                .asset(&cs_formats::layout::registry::ASSET_ID.parse()?)
                .is_none()
        {
            report.look = Some(crate::look::merge(
                &mut package,
                &seed.package,
                seed.version,
                seed.layers,
                &seed.front,
            )?);
        }
    }
    if !clashes_reported {
        report_name_clashes(&inputs, &discovery.clashes, None, &mut report);
    }
    let mut sound_ids = None;
    let mut effect_ids = None;
    if !report.stopped_early {
        if selected(&report.options, SoundTableFormat::KIND)
            && let Some(table) = discovery
                .parsed
                .get(sound_table::STOCK)
                .and_then(|data| data.data.downcast_ref::<ko_formats::audio::SoundTable>())
        {
            let needs_silence = zones.needs_silent_battle_slot(table);
            match sound_table::write(table, index, needs_silence, &mut report, &mut package) {
                Ok(ids) => sound_ids = Some(ids),
                Err(error) => {
                    report.fail(
                        SoundTableFormat::KIND,
                        sound_table::STOCK,
                        ErrorStage::Output,
                        error.to_string(),
                    );
                    report.stopped_early = report.options.strict;
                }
            }
        }
        report_failed_effect_references(index, &discovery.parsed, &mut report);
        if !report.stopped_early
            && selected(&report.options, effects_table::KIND)
            && let Some(table) = discovery
                .parsed
                .get(effects_table::STOCK)
                .and_then(|data| data.data.downcast_ref::<ko_formats::effects::FxTable>())
        {
            match effects_table::write(table, index, sound_ids.as_ref(), &mut report, &mut package) {
                Ok(ids) => effect_ids = Some(ids),
                Err(error) => {
                    report.fail(
                        effects_table::KIND,
                        effects_table::STOCK,
                        ErrorStage::Output,
                        error.to_string(),
                    );
                    report.stopped_early = report.options.strict;
                }
            }
        }
        if report.effects.is_some()
            && let Some(counts) = report.source_formats.get_mut("tbl")
        {
            counts.converted += 1;
        }
        // CONV-066: the glows of a dressing's weapons, from the bundles it converted.
        let glows = report
            .options
            .scope
            .as_ref()
            .map(|scope| scope.glows.clone())
            .unwrap_or_default();
        if !report.stopped_early
            && let Err(error) = effects_table::write_glows(&glows, index, &mut report, &mut package)
        {
            report.fail(
                effects_table::KIND,
                effects_table::STOCK,
                ErrorStage::Output,
                error.to_string(),
            );
            report.stopped_early = report.options.strict;
        }
    }
    if !report.stopped_early && !files_only {
        let emit_looks = report.looks.is_some() && selected(&report.options, LooksFormat::KIND);
        if emit_looks {
            looks::write_table(
                index,
                &discovery.parsed,
                sound_ids.as_ref(),
                effect_ids.as_ref(),
                &mut report,
                &mut package,
            )?;
        }
        let emit_terrain = report
            .kinds
            .get(TerrainFormat::KIND)
            .is_some_and(|kind| kind.converted > 0);
        let emitted_sky = report
            .kinds
            .get(SkyFormat::KIND)
            .is_some_and(|count| count.converted > 0);
        let options = report.options.clone();
        let context = ConversionContext {
            index,
            parsed: &discovery.parsed,
            texture_uses: &texture_uses,
            options: &options,
            package: None,
            unresolved: Some(&lookups),
        };
        raw_tables.write(&mut report, &mut package)?;
        let emit_zones = zones.write(&context, sound_ids.as_ref(), &mut report, &mut package)?;
        let mut emit_front = front.enabled;
        if emit_front && let Err(error) = profile::front::write(&context, &mut report, &mut package) {
            // CONV-062 (Q-2194): a front end with no way in fails the conversion.
            if profile::front::no_way_in(&*error) {
                return Err(error);
            }
            report.errors.insert(FileError {
                file: cs_profile::engine::front::FRONT_FILE.into(),
                stage: ErrorStage::Output,
                reason: error.to_string(),
            });
            if report.options.strict {
                report.stopped_early = true;
                return Ok((package, finish_report(report)));
            }
            emit_front = false;
        }
        let mut item_text = items::write(
            &raw_tables,
            &context,
            sound_ids.as_ref(),
            server.as_ref(),
            &mut report,
            &mut package,
        )?;
        // MAP-450–459 / KOP-090–097: settings and controls profile output. The setup window's bindings page needs the
        // controls (KOP-144); the settings defaults alone do not.
        // CONV-072 (Q-2300): a whole client's package with no window registry says which steps skip themselves.
        if report.full_client
            && package
                .asset(&cs_formats::layout::registry::ASSET_ID.parse()?)
                .is_none()
        {
            report.skipped_without_registry.extend(profile::REGISTRY_STEPS);
            if server.is_some() {
                report
                    .skipped_without_registry
                    .extend(profile::SERVER_REGISTRY_STEPS);
            }
        }
        let settings = profile::settings::write(&mut package, &mut report)?;
        if report.full_client || settings.setup {
            profile::controls::write(
                &raw_tables,
                &context,
                effect_ids.as_ref(),
                &mut report,
                &mut package,
            )?;
        }
        if report.full_client || server.is_some() {
            profile::skill_tables::write(
                &raw_tables,
                server.as_ref(),
                &context,
                &mut item_text.ko,
                &mut report,
                &mut package,
            )?;
        }
        profile::skill_tables::write_form_choices(
            &raw_tables,
            server
                .as_ref()
                .is_some_and(|server| server.disguise_consume_opener),
            &mut item_text.ko,
            &mut report,
            &mut package,
        )?;
        profile::c7_tables::write(&raw_tables, &mut item_text.ko, &mut report, &mut package)?;
        let npc_text = if let Some(server) = &mut server {
            let mut strings = crate::server::convert(server, index, &raw_tables, &mut report, &mut package)?;
            profile::npc::write(
                &context,
                &server.template_keys,
                report.server.as_mut().expect("server report initialized"),
                &mut strings,
                &mut package,
            )?;
            crate::server::companions::write(
                server,
                &raw_tables,
                &mut package,
                report.server.as_mut().expect("server report initialized"),
            )?;
            strings
        } else {
            BTreeMap::new()
        };
        if report.full_client && profile::helper::has_sources(&raw_tables, &package)? {
            profile::helper::write(
                &raw_tables,
                &context,
                &mut item_text.ko,
                &mut report,
                &mut package,
            )?;
        }
        if registry.cover_all_by_default {
            item_text.ko.extend(npc_text);
            crate::strings::write(
                &context,
                item_text,
                emit_front,
                settings,
                &mut report,
                &mut package,
            )?;
        }
        if report.options.strict && report.server.as_ref().is_some_and(|server| server.has_errors()) {
            report.stopped_early = true;
            return Ok((package, finish_report(report)));
        }
        let emit_layouts = report
            .kinds
            .get(LayoutFormat::KIND)
            .is_some_and(|kind| kind.converted > 0);
        // Q-2300: a later base converts no layouts of its own; the look's windows bring theirs.
        if emit_layouts || report.look.is_some() {
            // KOP-030 (Q-2585): a conversion whose interface comes from a 2613-line client draws in the wide family.
            let wide = context
                .options
                .versions
                .as_ref()
                .and_then(|versions| versions.later.as_ref())
                .is_some_and(|later| matches!(later.layouts, crate::version::LaterLayouts::Ko2613));
            profile::fonts::write(&mut package, context.index.version(), wide)?;
            layout::report_textures(&context, &package, &mut report);
        }
        let emit_windows = report
            .kinds
            .get(UiTableFormat::KIND)
            .is_some_and(|kind| kind.converted > 0);
        // MAP-402 (Q-2082): each nation's status tab pages, aligned to the frame the registry anchors them to.
        if emit_windows {
            layout::align_status_pages(&mut package, &mut report)?;
        }
        // CONV-056 (Q-1853): a run asked for the UI table that wrote no window registry says why.
        if report.options.only.contains(UiTableFormat::KIND) && !emit_windows {
            layout::report_no_registry(index, &mut report);
        }
        // CONV-073 (Q-2300): the cursors follow the HUD layer; a later base that took the look's keeps them.
        let look_cursors = report
            .look
            .as_ref()
            .is_some_and(|look| look.cursors == crate::look::Source::Look);
        if emit_front && !look_cursors {
            profile::cursors::write(index, &mut report, &mut package)?;
            if report.stopped_early {
                return Ok((package, finish_report(report)));
            }
        }
        let emit_effects = report.effects.is_some();
        let emit_audio = report.sound.is_some()
            || report
                .kinds
                .get(SoundFileFormat::KIND)
                .is_some_and(|count| count.converted > 0);
        if report.full_client
            || report.server.is_some()
            || emit_layouts
            || emit_windows
            || emit_looks
            || emit_zones
            || emit_terrain
            || emitted_sky
            || emit_effects
            || emit_audio
        {
            profile::write(
                &mut package,
                emit_terrain,
                emit_zones,
                emit_effects,
                Some(&mut report),
            )?;
            report.record_profile_rules()?;
            // CONV-062 (Q-1836): the HUD of a client of another version, once every profile file is written.
            profile::older_hud::apply(&mut package, &mut report)?;
            // MAP-198E (Q-2344): a later base's own in-game windows, where they serve the bindings just written.
            profile::front::apply_later_hud(index, &mut package, &mut report)?;
            // Q-2478 and MAP-701 (Q-1797), once all layouts are written: the room's title background and every world
            // map's unlinked area glows hidden, and each page group or glow still drawn though nothing names it reported.
            profile::helper::settle_layouts(&mut package, &mut report)?;
            if emit_zones {
                let bird = sound_ids.is_some_and(|ids| ids.contains(&profile::BIRD_SOUND));
                report.count_references("audio.bird_sound", usize::from(bird), usize::from(!bird));
            }
        }
        // MAP-144 (Q-2102): every war zone named by its 610–640 row names the row it resolved to, once every
        // profile file and table is written.
        profile::war_zones::apply(&mut package)?;
        // MAP-499A: every stock text a profile file names that the client's text table lacks, once all are written.
        let has_table = index.lookup(crate::strings::STOCK).is_some();
        crate::strings::absent_profile_texts(&mut package, has_table, &mut report)?;
        // MAP-583 (Q-2588): no printed string keeps a raw printf mark, once every string is written.
        // MAP-583 (Q-2622): the 1.264 and 1.298 clients' lacking named lines take the converter's words.
        if crate::strings::older(index) {
            crate::strings::older_named_words(&mut package, &mut report)?;
        }
        // Q-2619: for the 1.264 client a raw mark left is reported, not refused.
        if crate::strings::ko1264(index) {
            // MAP-583 (Q-2630): nothing names a row that only says no translation is needed.
            crate::strings::no_words_named(&package)?;
            crate::strings::raw_marks_reported(&package, &mut report)?;
        } else {
            crate::strings::raw_marks(&package)?;
        }
        // KOP-020 (Q-2636): the texts that keep a directive, counted once on the finished strings.
        crate::strings::printf_rows_line(&package, &mut report)?;
        // MAP-552 (Q-2637): no event opens a talk or menu with nothing to read.
        crate::strings::empty_talk(&package)?;
        if report.full_client {
            references::check(&package, &lookups, &mut report);
        }
    }
    Ok((package, finish_report(report)))
}

fn finish_report(mut report: Report) -> Report {
    for count in report.kinds.values_mut() {
        count.skipped = count.found - count.converted - count.failed;
    }
    report
}

type Inputs<'a> = BTreeMap<&'a str, &'a dyn crate::plugin::RegisteredFormat>;

fn selected(options: &RunOptions, kind: &str) -> bool {
    options.only.is_empty() || options.only.contains(kind)
}

/// CONV-020 (Q-1212): input files whose escaped names give one asset ID, each with another file of that ID. A
/// `.tga` or `.bmp` beside a `.dxt` of the same stem takes `<stem>.<ext>.ktx2`.
fn name_clashes<'a>(index: &ClientIndex, inputs: &Inputs<'a>) -> BTreeMap<&'a str, &'a str> {
    let mut names = BTreeMap::<_, Vec<&str>>::new();
    for &key in inputs.keys() {
        let Some((stem, suffix)) = key.rsplit_once('.') else {
            continue;
        };
        let stem = if matches!(suffix, "tga" | "bmp") && index.lookup(&format!("{stem}.dxt")).is_some() {
            crate::asset::escape_path(key)
        } else {
            crate::asset::escape_path(stem)
        };
        names
            .entry((stem, crate::asset::naming_class(suffix)))
            .or_default()
            .push(key);
    }
    let mut clashes = BTreeMap::new();
    for keys in names.into_values().filter(|keys| keys.len() > 1) {
        for (i, &key) in keys.iter().enumerate() {
            clashes.insert(key, keys[if i == 0 { 1 } else { 0 }]);
        }
    }
    clashes
}

#[derive(Default)]
struct Discovery {
    parsed: BTreeMap<String, ErasedParsed>,
    failed: BTreeSet<String>,
    /// CONV-020: the files that give one asset ID with another, each with the other; reported once reachability is
    /// known ([`report_name_clashes`]).
    clashes: Vec<(String, String)>,
}

fn data_key<'a>(index: &'a ClientIndex, reference: &str) -> Option<&'a str> {
    let file = index.lookup(reference)?;
    (file.class() == FileClass::Data).then(|| file.key())
}

fn discover<'a>(
    index: &'a ClientIndex,
    pool: &ThreadPool,
    inputs: &Inputs<'a>,
    roots: &BTreeSet<&'a str>,
    context: &BTreeSet<&'a str>,
    report: &mut Report,
) -> Discovery {
    let mut discovery = Discovery::default();
    let mut pending = roots.clone();
    // CONV-012: without `--all`, every kind starts from the roots only.
    if report.options.all {
        pending.extend(
            inputs
                .iter()
                .filter(|(_, format)| selected(&report.options, format.kind()))
                .map(|(&key, _)| key),
        );
    }
    let links = if pending.iter().any(|key| extension(key) == Some("gtd")) {
        terrain::zone_maps(index, report)
    } else {
        Default::default()
    };
    let mut visited = BTreeSet::new();
    for (key, other) in name_clashes(index, inputs) {
        visited.insert(key);
        discovery.failed.insert(key.to_owned());
        discovery.clashes.push((key.to_owned(), other.to_owned()));
    }
    while !pending.is_empty() {
        let wave: Vec<_> = std::mem::take(&mut pending)
            .into_iter()
            .filter(|key| visited.insert(*key))
            .filter_map(|key| Some((key, *inputs.get(key)?)))
            .collect();
        for batch in wave.chunks(BATCH_SIZE) {
            // CONV-050: a cancelled studio run stops at its next batch; each step passes the studio's gate.
            let sharing = report.options.sharing.clone();
            if sharing.cancelled() {
                report.stopped_early = true;
                return discovery;
            }
            let results: Vec<_> = pool.install(|| {
                batch
                    .par_iter()
                    .map(|&(key, format)| {
                        let _permit = sharing.enter();
                        let result = index
                            .open(key)
                            .map_err(Into::into)
                            .and_then(|file| format.read(key, file));
                        let result = result.and_then(|mut parsed| {
                            terrain::attach_companions(key, &mut parsed, &links, index.version())?;
                            Ok(parsed)
                        });
                        (key, format.kind(), result)
                    })
                    .collect()
            });

            for (key, kind, result) in results {
                match result {
                    Ok(parsed) => {
                        if let Some(counts) =
                            extension(key).and_then(|ext| report.source_formats.get_mut(ext))
                        {
                            counts.parsed += 1;
                        }
                        for reason in &parsed.known_defects {
                            report.warnings.insert(Warning {
                                file: key.to_owned(),
                                class: WarningClass::KnownDefect,
                                reason: reason.clone(),
                            });
                        }
                        // A preview's context files are read for themselves only (CONV-056).
                        if !context.contains(key) {
                            pending.extend(
                                parsed
                                    .references
                                    .iter()
                                    .filter_map(|reference| data_key(index, reference)),
                            );
                        }
                        discovery.parsed.insert(key.to_owned(), parsed);
                    }
                    Err(error) => {
                        discovery.failed.insert(key.to_owned());
                        if let Some(warning) = known_defect(index.version(), key, &error) {
                            report.warnings.insert(warning);
                            continue;
                        }
                        // CONV-065 (Q-2163): in a later client, a refused file is unknown and stops nothing.
                        if report.refuse(Some(kind), key, error.to_string()) && report.options.strict {
                            report.stopped_early = true;
                            return discovery;
                        }
                    }
                }
            }
        }
    }
    discovery
}

/// CONV-063: a file damaged in the client's version as shipped fails as a known-defect warning naming the error, at
/// whichever stage it fails, not as an error.
fn known_defect(
    version: crate::version::ClientVersion,
    key: &str,
    error: &dyn std::fmt::Display,
) -> Option<Warning> {
    version.known_defect(key).map(|reason| Warning {
        file: key.to_owned(),
        class: WarningClass::KnownDefect,
        reason: format!("{reason}: {error}"),
    })
}

/// CONV-020 (Q-2633): files of one asset ID neither convert. That is an error when another file or a root uses one
/// of them, and a warning when nothing does; with no reachability known, an error.
fn report_name_clashes(
    inputs: &Inputs<'_>,
    clashes: &[(String, String)],
    reachable: Option<&BTreeSet<&str>>,
    report: &mut Report,
) {
    for (key, other) in clashes {
        let used = reachable
            .is_none_or(|reachable| reachable.contains(key.as_str()) || reachable.contains(other.as_str()));
        if used {
            report.fail(
                inputs[key.as_str()].kind(),
                key,
                ErrorStage::Read,
                format!("CONV-020: {key} and {other} give one asset ID"),
            );
            if report.options.strict {
                report.stopped_early = true;
                return;
            }
        } else {
            report.warnings.insert(Warning {
                file: key.clone(),
                class: WarningClass::KnownDefect,
                reason: format!(
                    "CONV-020 (Q-2633): {key} and {other} give one asset ID, and nothing uses either: both left out"
                ),
            });
        }
    }
}

fn report_empty_shapes(
    inputs: &Inputs<'_>,
    parsed: &BTreeMap<String, ErasedParsed>,
    reachable: &BTreeSet<&str>,
    report: &mut Report,
) {
    let empty: Vec<&str> = parsed
        .iter()
        .filter(|(key, data)| {
            data.available
                && inputs.get(key.as_str()).is_some_and(|format| {
                    format.kind() == crate::shape::ShapeFormat::KIND
                        && selected(&report.options, crate::shape::ShapeFormat::KIND)
                })
                && data
                    .data
                    .downcast_ref::<ko_formats::n3shape::Shape>()
                    .is_some_and(crate::shape::draws_nothing)
        })
        .map(|(key, _)| key.as_str())
        .collect();
    for key in empty {
        if reachable.contains(key) {
            report.fail(
                crate::shape::ShapeFormat::KIND,
                key,
                ErrorStage::Convert,
                "Q-2303, Q-2311: the shape has no drawable part, and another file refers to it".into(),
            );
        } else {
            report.warnings.insert(Warning {
                file: key.to_owned(),
                class: WarningClass::KnownDefect,
                reason: "Q-2303, Q-2311: the shape has no drawable part, and nothing refers to it: left out"
                    .into(),
            });
        }
    }
}

/// 51b §5.7 (Q-2315): how many plugs hold a later client's tail, and how many of those hold placements other than their
/// own; only the plug's own placement is used.
fn report_plug_tails(parsed: &BTreeMap<String, ErasedParsed>, report: &mut Report) {
    let tails: Vec<&ko_formats::characters::n3cplug::Tail> = parsed
        .values()
        .filter(|data| data.available)
        .filter_map(|data| {
            data.data
                .downcast_ref::<ko_formats::characters::n3cplug::Plug>()?
                .tail
                .as_ref()
        })
        .collect();
    if tails.is_empty() {
        return;
    }
    let alternatives = tails.iter().filter(|tail| tail.has_alternatives()).count();
    report.warnings.insert(Warning {
        file: "*.n3cplug".into(),
        class: WarningClass::KnownDefect,
        reason: format!(
            "51b §5.7 (Q-2315): {} plugs hold a later tail, {alternatives} of them with other placements; only each \
             plug's own placement is used",
            tails.len()
        ),
    });
}

fn reachable_assets<'a>(
    index: &'a ClientIndex,
    roots: impl IntoIterator<Item = &'a str>,
    parsed: &BTreeMap<String, ErasedParsed>,
) -> (BTreeSet<&'a str>, BTreeMap<&'a str, TextureUse>) {
    let mut reached = BTreeSet::new();
    let mut texture_uses = BTreeMap::new();
    let mut pending: VecDeque<_> = roots.into_iter().collect();
    while let Some(key) = pending.pop_front() {
        if reached.insert(key)
            && let Some(data) = parsed.get(key)
        {
            let character = matches!(extension(key), Some("n3cpart" | "n3cplug"));
            for dependency in data.references.iter().filter_map(|name| data_key(index, name)) {
                if extension(dependency) == Some("dxt") {
                    let usage = texture_uses.entry(dependency).or_insert(TextureUse {
                        character_first: character,
                        mixed: false,
                    });
                    usage.mixed |= usage.character_first != character;
                }
                pending.push_back(dependency);
            }
        }
    }
    (reached, texture_uses)
}

fn preserve_effect_textures<'a>(
    index: &'a ClientIndex,
    parsed: &'a BTreeMap<String, ErasedParsed>,
    usages: &mut BTreeMap<&'a str, TextureUse>,
    report: &mut Report,
) {
    let references = parsed
        .iter()
        .filter(|(key, _)| extension(key) == Some(EffectFormat::KIND))
        .flat_map(|(_, effect)| &effect.references)
        .filter_map(|name| data_key(index, name))
        .flat_map(|key| {
            let shape = parsed.get(key).filter(|_| extension(key) == Some("n3shape"));
            std::iter::once(key).chain(
                shape
                    .into_iter()
                    .flat_map(|shape| &shape.references)
                    .filter_map(|name| data_key(index, name)),
            )
        });
    let mut mixed = BTreeSet::new();
    for key in references.filter(|key| extension(key) == Some("dxt")) {
        if let Some(usage) = usages.get_mut(key) {
            if usage.character_first || usage.mixed {
                mixed.insert(key.to_owned());
            }
            usage.character_first = false;
            usage.mixed = false;
        }
    }
    if !mixed.is_empty() {
        report.deviations.push(Deviation {
            requirement: "MAP-150".into(),
            reason: "preserved full-size effect textures shared with character parts".into(),
            files: mixed,
        });
    }
}

fn report_failed_effect_references(
    index: &ClientIndex,
    parsed: &BTreeMap<String, ErasedParsed>,
    report: &mut Report,
) {
    let failed: BTreeSet<_> = report
        .errors
        .iter()
        .filter(|error| error.stage != ErrorStage::Read)
        .map(|error| error.file.as_str())
        .collect();
    for (key, data) in parsed {
        if key == effects_table::STOCK || matches!(extension(key), Some("fxb" | "n3fxplug")) {
            for reference in &data.references {
                if data_key(index, reference).is_some_and(|key| failed.contains(key)) {
                    report.missing_references.insert(MissingReference {
                        file: Some(key.clone()),
                        reference: reference.clone(),
                        reason: MissingReason::FailedToConvert,
                    });
                }
            }
        }
    }
}

fn report_missing(
    index: &ClientIndex,
    inputs: &Inputs<'_>,
    roots: &BTreeSet<String>,
    discovery: &Discovery,
    omitted: &BTreeSet<String>,
    report: &mut Report,
) {
    let roots = roots.iter().map(|reference| (None, reference));
    // MAP-118 (Q-2633): the old-layout terrains are in the run's one MAP-118 line.
    let old_terrains = terrain::old_layout_zones(&discovery.parsed).0;
    let references = discovery.parsed.iter().flat_map(|(key, data)| {
        data.references
            .iter()
            .map(move |reference| (Some(key), reference))
    });
    for (file, reference) in roots.chain(references) {
        let reason = match index.lookup(reference) {
            None => MissingReason::NotIndexed,
            Some(file) => match file.class() {
                FileClass::Ignored => MissingReason::Ignored,
                FileClass::Executable => MissingReason::ExecutableOrLibrary,
                FileClass::Data if omitted.contains(file.key()) || old_terrains.contains(file.key()) => {
                    continue;
                }
                FileClass::Data if !inputs.contains_key(file.key()) => MissingReason::UnsupportedFormat,
                FileClass::Data
                    if discovery.failed.contains(file.key())
                        || discovery
                            .parsed
                            .get(file.key())
                            .is_some_and(|data| !data.available) =>
                {
                    MissingReason::FailedToRead
                }
                FileClass::Data => continue,
            },
        };
        report.missing_references.insert(MissingReference {
            file: file.cloned(),
            reference: reference.to_owned(),
            reason,
        });
    }
}

fn convert(
    index: &ClientIndex,
    pool: &ThreadPool,
    inputs: &Inputs<'_>,
    parsed: &BTreeMap<String, ErasedParsed>,
    texture_uses: &BTreeMap<&str, TextureUse>,
    report: &mut Report,
    package: &mut Package,
) {
    let terrain_textures: BTreeSet<_> = if report.options.only.contains(TerrainFormat::KIND) {
        terrain::texture_dependencies(index, parsed).collect()
    } else {
        BTreeSet::new()
    };
    let include_bundles =
        report.options.only.contains(effects_table::KIND) || report.options.only.contains(FxPlugFormat::KIND);
    let include_layouts = report.options.only.contains(UiTableFormat::KIND);
    let include_layout_dependencies = include_layouts || report.options.only.contains(LayoutFormat::KIND);
    let layout_textures = if include_layout_dependencies {
        layout::texture_sources(index, parsed)
    } else {
        BTreeSet::new()
    };
    let include_sound_files = report.options.only.contains(SoundTableFormat::KIND);
    let mut selected_sources: Vec<_> = parsed
        .iter()
        .filter_map(|(key, data)| {
            let format = *inputs.get(key.as_str())?;
            (data.available
                && (selected(&report.options, format.kind())
                    || terrain_textures.contains(key.as_str())
                    || (include_layouts && format.kind() == LayoutFormat::KIND)
                    || (include_layout_dependencies && layout_textures.contains(key.as_str()))
                    || (include_layout_dependencies && format.kind() == SoundFileFormat::KIND)
                    || (include_sound_files && format.kind() == SoundFileFormat::KIND)
                    || (include_bundles && format.kind() == EffectFormat::KIND)))
                .then_some((key.as_str(), data, format))
        })
        .collect();

    // Layouts resolve textures and sounds before the registry resolves layouts.
    // Effects similarly resolve textures and shapes before plugs resolve bundles.
    let phase = |source: &(_, _, &dyn crate::plugin::RegisteredFormat)| match source.2.kind() {
        EffectFormat::KIND | LayoutFormat::KIND => 1,
        FxPlugFormat::KIND | UiTableFormat::KIND => 2,
        _ => 0,
    };
    selected_sources.sort_by_key(phase);
    let batches = selected_sources
        .chunk_by(|a, b| phase(a) == phase(b))
        .flat_map(|group| group.chunks(BATCH_SIZE));
    let mut deviations: BTreeMap<DeviationNote, BTreeSet<String>> = BTreeMap::new();
    let sharing = report.options.sharing.clone();
    for batch in batches {
        if sharing.cancelled() {
            report.stopped_early = true;
            break;
        }
        let context = ConversionContext {
            index,
            parsed,
            texture_uses,
            options: &report.options,
            package: Some(package),
            unresolved: None,
        };
        let results: Vec<_> = pool.install(|| {
            batch
                .par_iter()
                .map(|&(key, data, format)| {
                    let _permit = sharing.enter();
                    let result = format
                        .convert(key, data, &context)
                        .map_err(|error| (ErrorStage::Convert, error))
                        .and_then(|(output, warnings)| {
                            let validated = output
                                .assets
                                .into_iter()
                                .map(ValidatedAsset::new)
                                .collect::<FormatResult<Vec<_>>>();
                            validated
                                .map(|assets| (assets, output.deviations, warnings))
                                .map_err(|error| (ErrorStage::Validate, error))
                        });
                    (key, format.kind(), result)
                })
                .collect()
        });

        for (key, kind, result) in results {
            let result = result.and_then(|(assets, notes, warnings)| {
                let converted = !assets.is_empty() || kind == LooksFormat::KIND;
                let generated = if kind == LooksFormat::KIND {
                    assets
                        .iter()
                        .filter(|asset| asset.asset().kind == AssetKind::Character)
                        .count()
                } else {
                    0
                };
                package.add(assets).map_err(|error| (ErrorStage::Output, error))?;
                if let Some(counts) = &mut report.looks {
                    counts.generated += generated;
                }
                for note in notes {
                    deviations.entry(note).or_default().insert(key.to_owned());
                }
                report.warnings.extend(warnings.into_iter().map(|reason| Warning {
                    file: key.to_owned(),
                    class: WarningClass::KnownDefect,
                    reason,
                }));
                Ok(converted)
            });
            match result {
                Ok(true) => {
                    report.kinds.entry(kind).or_default().converted += 1;
                    if let Some(counts) = extension(key).and_then(|ext| report.source_formats.get_mut(ext)) {
                        counts.converted += 1;
                    }
                }
                Ok(false) => {}
                Err((stage, error)) => {
                    if let Some(warning) = known_defect(index.version(), key, &error) {
                        report.warnings.insert(warning);
                        continue;
                    }
                    report.fail(kind, key, stage, error.to_string());
                    if report.options.strict {
                        report.stopped_early = true;
                        break;
                    }
                }
            }
        }
        if report.stopped_early {
            break;
        }
    }
    if !report.stopped_early
        && report
            .kinds
            .get(TerrainFormat::KIND)
            .is_some_and(|kind| kind.converted > 0)
        && terrain::has_rivers(parsed)
    {
        let context = ConversionContext {
            index,
            parsed,
            texture_uses,
            options: &report.options,
            package: Some(package),
            unresolved: None,
        };
        let result = terrain::caustics(&context).and_then(|asset| package.add(vec![asset]));
        if let Err(error) = result {
            report.errors.insert(crate::report::FileError {
                file: terrain::CAUSTICS_ID.into(),
                stage: ErrorStage::Output,
                reason: error.to_string(),
            });
            report.stopped_early = report.options.strict;
        }
    }
    // MAP-154 (Q-2582): the picture sheets the effects use, cut into their cells, once every texture is converted.
    if !report.stopped_early
        && report
            .kinds
            .get(EffectFormat::KIND)
            .is_some_and(|kind| kind.converted > 0)
    {
        let options = report.options.clone();
        let context = ConversionContext {
            index,
            parsed,
            texture_uses,
            options: &options,
            package: None,
            unresolved: None,
        };
        if let Err(error) = crate::effect::cut_sheets(&context, package, report) {
            report.errors.insert(crate::report::FileError {
                file: "effects".into(),
                stage: ErrorStage::Output,
                reason: error.to_string(),
            });
            report.stopped_early = report.options.strict;
        }
    }
    report
        .deviations
        .extend(deviations.into_iter().map(|(note, files)| Deviation {
            requirement: note.requirement,
            reason: note.reason,
            files,
        }));
}

#[cfg(test)]
mod tests {
    /// CONV-063: a file damaged in the client's version as shipped gives a known-defect warning naming the error, at
    /// the read or the convert stage; another version's copy of the file fails as usual.
    #[test]
    fn conv_063_a_known_defect_is_a_warning() {
        use crate::{report::WarningClass, version::ClientVersion};
        let warning = super::known_defect(
            ClientVersion::Ko1097,
            "fx/ice_target1_1.fxb",
            &"unexpected end of file",
        )
        .unwrap();
        assert_eq!(warning.file, "fx/ice_target1_1.fxb");
        assert_eq!(warning.class, WarningClass::KnownDefect);
        assert!(warning.reason.starts_with("CONV-063: "), "{}", warning.reason);
        assert!(warning.reason.ends_with(": unexpected end of file"));
        assert!(super::known_defect(ClientVersion::Ko1534, "fx/ice_target1_1.fxb", &"error").is_none());
        assert!(super::known_defect(ClientVersion::Ko1097, "fx/unlisted.fxb", &"error").is_none());
    }

    use std::fs;

    use super::*;
    use crate::{
        asset::Target,
        collision::CollisionFormat,
        shape::{ProgressivePartMeshes, ShapeFormat},
        texture::TextureFormat,
    };

    /// CONV-072 (Q-2300): a whole client's run whose package has no window registry names, in the report, each step
    /// that skipped itself for want of one; a run that has the registry names none.
    #[test]
    fn q_2300_steps_without_a_window_registry_are_reported() {
        let client = crate::test_support::Client::new();
        client.file("fixture/collision.n3vmesh", collision_bytes());
        let (package, report) = crate::test_support::convert(&client);
        assert!(
            package
                .asset(&cs_formats::layout::registry::ASSET_ID.parse().unwrap())
                .is_none()
        );
        assert!(report.full_client);
        assert_eq!(
            report.skipped_without_registry,
            crate::profile::REGISTRY_STEPS
                .into_iter()
                .collect::<BTreeSet<_>>()
        );
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["skipped_without_registry"].as_array().unwrap().len(), 4);
    }

    fn collision_bytes() -> Vec<u8> {
        let mut bytes = Vec::from(0i32.to_le_bytes());
        bytes.extend(3i32.to_le_bytes());
        bytes.extend(
            [0.0f32, 0.0, 2.0, 1.0, 0.0, 2.0, 0.0, 1.0, 2.0]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        );
        bytes.extend(0i32.to_le_bytes());
        bytes
    }

    /// A standalone shape with a collision mesh, no climb mesh and no part.
    fn collision_only_shape_bytes(collision: &str) -> Vec<u8> {
        let mut bytes = Vec::from(0i32.to_le_bytes());
        bytes.extend(
            [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        );
        bytes.extend([0i32; 3].into_iter().flat_map(i32::to_le_bytes));
        bytes.extend((collision.len() as i32).to_le_bytes());
        bytes.extend(collision.bytes());
        bytes.extend([0i32, 0].into_iter().flat_map(i32::to_le_bytes));
        bytes
    }

    /// 51d §3.5 (Q-2311): a standalone shape with a collision mesh and no part is left out as Q-2303's empty shapes
    /// are, with a warning when nothing refers to it; the collision mesh it names is converted only if something
    /// else needs it.
    #[test]
    fn q_2311_a_collision_only_shape_is_left_out() {
        let client = crate::test_support::Client::new();
        client.file("fixture/collision.n3vmesh", collision_bytes());
        client.file(
            "object/collider.n3shape",
            collision_only_shape_bytes("fixture\\collision.n3vmesh"),
        );
        let options = crate::report::RunOptions {
            all: true,
            ..Default::default()
        };
        let (package, report) = crate::test_support::convert_with(&client, options);
        assert!(
            !report
                .errors
                .iter()
                .any(|error| error.file == "object/collider.n3shape"),
            "{:?}",
            report.errors
        );
        assert!(report.warnings.iter().any(|warning| warning.file == "object/collider.n3shape"
            && warning.reason == "Q-2303, Q-2311: the shape has no drawable part, and nothing refers to it: left out"));
        assert!(!package.ids().any(|id| id.as_str().contains("collider")));
    }

    fn shape_bytes(collision: &str) -> Vec<u8> {
        let mut bytes = Vec::from(0i32.to_le_bytes());
        bytes.extend(
            [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        );
        bytes.extend([0i32; 3].into_iter().flat_map(i32::to_le_bytes));
        bytes.extend((collision.len() as i32).to_le_bytes());
        bytes.extend(collision.bytes());
        // No climb mesh; one part with a mesh and no texture.
        bytes.extend([0i32, 1].into_iter().flat_map(i32::to_le_bytes));
        bytes.extend([0.0f32; 3].into_iter().flat_map(f32::to_le_bytes));
        bytes.extend((MESH.len() as i32).to_le_bytes());
        bytes.extend(MESH.bytes());
        bytes.extend([1.0f32; 17].into_iter().flat_map(f32::to_le_bytes));
        bytes.extend([5u32, 0, 2, 8, 5, 6].into_iter().flat_map(u32::to_le_bytes));
        bytes.extend(0i32.to_le_bytes());
        bytes.extend(10.0f32.to_le_bytes());
        bytes
    }

    const MESH: &str = "Misc\\Triangle.n3pmesh";

    fn mesh_bytes() -> Vec<u8> {
        let mut bytes = Vec::from(0i32.to_le_bytes());
        bytes.extend([0i32, 0, 3, 3, 3, 3].into_iter().flat_map(i32::to_le_bytes));
        for position in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            bytes.extend(
                position
                    .into_iter()
                    .chain([0.0, 0.0, 1.0, 0.0, 0.0])
                    .flat_map(f32::to_le_bytes),
            );
        }
        bytes.extend([0u16, 1, 2].into_iter().flat_map(u16::to_le_bytes));
        bytes.extend(0i32.to_le_bytes());
        bytes
    }

    // CONV-012: a full-client run converts a file only when something refers to it, and lists the others as
    // unused; `--all` converts them too. A shape (MAP-050) nothing refers to is left out with what only it names.
    #[test]
    fn conv_012_default_run_converts_only_referenced_files_and_all_converts_the_rest() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for folder in ["misc", "object"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        // `misc/co_targetsymbol.n3shape` is a root of the shape kind.
        let shapes = [
            ("misc/co_targetsymbol.n3shape", "Misc\\Walls.n3vmesh"),
            ("object/loose.n3shape", "Object\\Kept.n3vmesh"),
        ];
        for (path, collision) in shapes {
            fs::write(root.join(path), shape_bytes(collision)).unwrap();
        }
        let volumes = [
            "misc/walls.n3vmesh",
            "object/kept.n3vmesh",
            "object/orphan.n3vmesh",
        ];
        for path in volumes {
            fs::write(root.join(path), collision_bytes()).unwrap();
        }
        let meshes = ["misc/triangle.n3pmesh", "object/orphan.n3pmesh"];
        for path in meshes {
            fs::write(root.join(path), mesh_bytes()).unwrap();
        }
        let index = ClientIndex::build(root).unwrap();
        let mut registry = Registry::default();
        registry.cover_all_by_default();
        crate::mesh::register(&mut registry).unwrap();
        registry.register(CollisionFormat).unwrap();
        registry
            .register(ShapeFormat::with_part_meshes(ProgressivePartMeshes))
            .unwrap();
        let converted = |package: &Package, target: Target, path: &str| {
            package.asset(&target.asset_id(path).unwrap()).is_some()
        };
        let unused = [
            "object/kept.n3vmesh",
            "object/loose.n3shape",
            "object/orphan.n3pmesh",
            "object/orphan.n3vmesh",
        ];
        let mut assets = Vec::new();
        for all in [false, true] {
            let options = RunOptions {
                all,
                ..Default::default()
            };
            let (package, report) = run(&index, &registry, None, options, None).unwrap();
            assert!(report.full_client);
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            assert!(converted(&package, Target::Shape, shapes[0].0), "all = {all}");
            assert_eq!(
                converted(&package, Target::Shape, shapes[1].0),
                all,
                "all = {all}"
            );
            assert!(converted(&package, Target::Mesh, volumes[0]), "all = {all}");
            for path in &volumes[1..] {
                assert_eq!(
                    converted(&package, Target::Mesh, path),
                    all,
                    "{path}, all = {all}"
                );
            }
            assert!(converted(&package, Target::Mesh, meshes[0]), "all = {all}");
            assert_eq!(converted(&package, Target::Mesh, meshes[1]), all, "all = {all}");
            let (expected, skipped) = if all { (3, 0) } else { (1, 2) };
            let counts = &report.kinds[CollisionFormat::KIND];
            assert_eq!(
                (counts.found, counts.converted, counts.skipped, counts.failed),
                (3, expected, skipped, 0),
                "all = {all}"
            );
            let counts = &report.kinds["n3pmesh"];
            assert_eq!(
                (counts.found, counts.converted),
                (2, if all { 2 } else { 1 }),
                "all = {all}"
            );
            let counts = &report.kinds["n3shape"];
            assert_eq!(
                (counts.found, counts.converted),
                (2, if all { 2 } else { 1 }),
                "all = {all}"
            );
            assert_eq!(
                report.unused_files,
                BTreeSet::from(unused.map(str::to_owned)),
                "all = {all}"
            );
            assert!(
                report.dangling_references.is_empty(),
                "{:?}",
                report.dangling_references
            );
            assets.push(package.len());
        }
        // `--all` adds the four files nothing refers to.
        assert_eq!(assets[1], assets[0] + unused.len(), "{assets:?}");
    }

    /// Every file under `dir`, by its path relative to `dir`.
    fn tree(dir: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
        fn walk(root: &std::path::Path, dir: &std::path::Path, tree: &mut BTreeMap<String, Vec<u8>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, tree);
                } else {
                    let key = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                    tree.insert(key, fs::read(path).unwrap());
                }
            }
        }
        let mut tree = BTreeMap::new();
        walk(dir, dir, &mut tree);
        tree
    }

    /// A client with the rooted shape (MAP-050), its part mesh, a collision mesh it names (written as `walls`) and
    /// a collision mesh nothing names, created in the given order, then the synthetic program.
    fn shape_client(root: &std::path::Path, walls: &[u8], reverse: bool) {
        let mut files = vec![
            ("Misc/CO_TargetSymbol.n3shape", shape_bytes("Misc\\Walls.n3vmesh")),
            ("Misc/Triangle.n3pmesh", mesh_bytes()),
            ("Misc/Walls.n3vmesh", walls.to_vec()),
            ("Object/Orphan.n3vmesh", collision_bytes()),
        ];
        if reverse {
            files.reverse();
        }
        for (path, bytes) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        crate::test_support::write_program(root);
    }

    // CONV-004 (exit codes), CONV-021 (determinism), CONV-030 (the report) and CONV-031 (a file that fails to
    // parse): `cs-convert convert` in process with the shape, mesh and collision readers on a synthetic client.
    // The collision mesh the shape names does not parse: it is reported and skipped, the reference to it is
    // missing (`failed_to_read`), the shape is still written, and the run exits 1; `--strict` stops the run and
    // writes no package. The same client created in the other order converts byte-identically with `--jobs 4`.
    // Bad arguments and an unreadable input folder exit 2; a clean client exits 0.
    #[test]
    fn conv_004_021_030_031_exit_codes_report_and_failed_files() {
        let temp = tempfile::tempdir().unwrap();
        let client = temp.path().join("client");
        let broken = [1, 2, 3];
        shape_client(&client, &broken, false);
        let mut registry = Registry::default();
        registry.cover_all_by_default();
        crate::mesh::register(&mut registry).unwrap();
        registry.register(CollisionFormat).unwrap();
        registry
            .register(ShapeFormat::with_part_meshes(ProgressivePartMeshes))
            .unwrap();
        let convert = |client: &std::path::Path, out: &str, extra: &[&str]| {
            let mut args = vec![
                "cs-convert".to_owned(),
                "convert".into(),
                "--client".into(),
                client.to_string_lossy().into_owned(),
                "--out".into(),
                temp.path().join(out).to_string_lossy().into_owned(),
            ];
            args.extend(extra.iter().map(|arg| (*arg).to_owned()));
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            let code = crate::cli::run(&registry, args, &mut stdout, &mut stderr);
            (code, String::from_utf8(stderr).unwrap())
        };
        let report = |out: &str| -> serde_json::Value {
            serde_json::from_slice(&fs::read(temp.path().join(out).join("report.json")).unwrap()).unwrap()
        };
        let shape = Target::Shape.asset_id("misc/co_targetsymbol.n3shape").unwrap();
        let shape_path = |out: &str| temp.path().join(out).join("ko1534.base").join(shape.as_str());

        // CONV-031 and CONV-004: the failed file is reported and skipped; the rest is written; exit 1.
        assert_eq!(convert(&client, "out", &["--jobs", "1"]).0, 1);
        let first = report("out");
        assert_eq!(
            first["kinds"]["n3vmesh"],
            serde_json::json!({ "found": 2, "converted": 0, "skipped": 1, "failed": 1 })
        );
        assert_eq!(
            first["kinds"]["n3shape"],
            serde_json::json!({ "found": 1, "converted": 1, "skipped": 0, "failed": 0 })
        );
        let errors = first["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0]["file"], "misc/walls.n3vmesh");
        assert_eq!(errors[0]["stage"], "read");
        assert!(!errors[0]["reason"].as_str().unwrap().is_empty());
        // CONV-030: the reference to the failed file behaves as missing; the unnamed file is unused.
        assert!(
            first["missing_references"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!({
                    "file": "misc/co_targetsymbol.n3shape",
                    "reference": "Misc\\Walls.n3vmesh",
                    "reason": "failed_to_read",
                    "code": "reference_failed_to_read",
                })),
            "{}",
            first["missing_references"]
        );
        assert_eq!(
            first["unused_files"],
            serde_json::json!(["object/orphan.n3vmesh"])
        );
        assert_eq!(first["stopped_early"], false);
        let converted =
            cs_formats::shape::ShapeAsset::from_slice(&fs::read(shape_path("out")).unwrap()).unwrap();
        assert!(
            converted
                .collision(cs_formats::mesh::collision::CollisionKind::Solid)
                .is_none()
        );

        // CONV-021: another file-system order and job count give the same files, byte for byte.
        let reversed = temp.path().join("reversed");
        shape_client(&reversed, &broken, true);
        assert_eq!(convert(&reversed, "out-reversed", &["--jobs", "4"]).0, 1);
        assert_eq!(
            tree(&temp.path().join("out")),
            tree(&temp.path().join("out-reversed"))
        );

        // CONV-004: `--strict` stops at the first failure and writes no package.
        assert_eq!(convert(&client, "strict", &["--strict"]).0, 1);
        assert_eq!(report("strict")["stopped_early"], true);
        assert!(!temp.path().join("strict/ko1534.base").exists());

        // CONV-004: a clean client exits 0.
        fs::write(client.join("Misc/Walls.n3vmesh"), collision_bytes()).unwrap();
        assert_eq!(convert(&client, "clean", &[]).0, 0);
        let clean = report("clean");
        assert_eq!(clean["errors"], serde_json::json!([]));
        assert_eq!(clean["kinds"]["n3vmesh"]["converted"], 1);

        // CONV-004: bad arguments and an unreadable input folder exit 2.
        for (client, out, extra) in [
            (client.clone(), "bad", &["--jobs", "0"][..]),
            (client.clone(), "bad", &["--only", "unknown"]),
            (temp.path().join("missing"), "bad", &[]),
            (client.clone(), "client/inside", &[]),
        ] {
            let (code, stderr) = convert(&client, out, extra);
            assert_eq!(code, 2, "{extra:?}: {stderr}");
        }
        assert!(!client.join("inside").exists());
    }

    fn texture_client(paths: &[&str]) -> (tempfile::TempDir, ClientIndex, Registry) {
        let directory = tempfile::tempdir().unwrap();
        for path in paths {
            let file = directory.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, texture_bytes()).unwrap();
        }
        let index = ClientIndex::build(directory.path()).unwrap();
        let mut registry = Registry::default();
        registry.cover_all_by_default();
        registry.register(TextureFormat).unwrap();
        (directory, index, registry)
    }

    /// CONV-020 (Q-2633): two files of one asset ID: an error for both when something uses the name (the profile's
    /// unknown skill icon), a warning for both when nothing does; neither converts.
    #[test]
    fn conv_020_q_2633_a_clash_is_an_error_only_when_the_name_is_used() {
        let used = ["ui/skillicon_enigma.dxt", "ui/skillicon enigma.dxt"];
        let unused = ["ui/lone_pair.dxt", "ui/lone pair.dxt"];
        let (_directory, index, registry) = texture_client(&[used[0], used[1], unused[0], unused[1]]);
        let options = RunOptions {
            all: true,
            ..Default::default()
        };
        let (package, report) = run(&index, &registry, None, options, None).unwrap();
        let mut failed: Vec<&str> = report
            .errors
            .iter()
            .filter(|error| error.reason.starts_with("CONV-020:"))
            .map(|error| error.file.as_str())
            .collect();
        failed.sort_unstable();
        assert_eq!(failed, [used[1], used[0]], "{:?}", report.errors);
        let mut warned: Vec<&str> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.starts_with("CONV-020 (Q-2633):"))
            .map(|warning| warning.file.as_str())
            .collect();
        warned.sort_unstable();
        assert_eq!(warned, [unused[1], unused[0]], "{:?}", report.warnings);
        for key in used.iter().chain(&unused) {
            assert!(
                package.asset(&Target::Texture.asset_id(key).unwrap()).is_none(),
                "{key}"
            );
        }
    }

    // CONV-012: a texture a profile value names (SKC-013's `skills.window.unknown_icon`, the converted
    // `UI\skillicon_enigma.dxt`) is followed as a reference and converted; a texture nothing refers to is listed as
    // unused and converted only with `--all`.
    #[test]
    fn conv_012_textures_are_converted_only_when_a_table_or_profile_value_names_them() {
        let enigma = "ui/skillicon_enigma.dxt";
        let orphan = "ui/orphan.dxt";
        let (_directory, index, registry) = texture_client(&[enigma, orphan]);
        for all in [false, true] {
            let options = RunOptions {
                all,
                ..Default::default()
            };
            let (package, report) = run(&index, &registry, None, options, None).unwrap();
            assert!(
                report.full_client && report.errors.is_empty(),
                "{:?}",
                report.errors
            );
            let icon = Target::Texture.asset_id(enigma).unwrap();
            assert!(package.asset(&icon).is_some(), "all = {all}");
            assert!(!report.unused_files.contains(enigma), "all = {all}");
            let skills: toml::Table = toml::from_slice(
                &package
                    .asset(&"profile/skills.toml".parse().unwrap())
                    .unwrap()
                    .bytes,
            )
            .unwrap();
            assert_eq!(skills["window"]["unknown_icon"].as_str(), Some(icon.as_str()));
            assert!(report.unused_files.contains(orphan), "all = {all}");
            let orphan_id = Target::Texture.asset_id(orphan).unwrap();
            assert_eq!(package.asset(&orphan_id).is_some(), all, "all = {all}");
            let counts = &report.kinds[TextureFormat::KIND];
            assert_eq!(
                (counts.found, counts.converted, counts.skipped),
                (2, if all { 2 } else { 1 }, if all { 0 } else { 1 }),
                "all = {all}"
            );
            assert!(
                report.dangling_references.is_empty(),
                "{:?}",
                report.dangling_references
            );
        }
    }

    // CONV-012: after a default run, an asset ID that a converted table names, or that a step looks up, and that
    // the package lacks is a dangling reference, with the stock file the run left out as unused.
    #[test]
    fn conv_012_check_reports_dangling_references_with_their_unused_sources() {
        let named = "ui/named.dxt";
        let looked_up = "ui/looked_up.dxt";
        let enigma = "ui/skillicon_enigma.dxt";
        let (_directory, index, registry) = texture_client(&[named, looked_up, enigma]);
        let (mut package, mut report) = run(&index, &registry, None, RunOptions::default(), None).unwrap();
        assert!(
            report.dangling_references.is_empty(),
            "{:?}",
            report.dangling_references
        );
        let named_id = Target::Texture.asset_id(named).unwrap().to_string();
        let looked_up_id = Target::Texture.asset_id(looked_up).unwrap();
        let enigma = Target::Texture.asset_id(enigma).unwrap();
        let mut row = toml::Table::new();
        row.insert("picture".into(), named_id.clone().into());
        row.insert(
            "text".into(),
            format!("<image={enigma}> and <image={named_id}>").into(),
        );
        let source = toml::Table::from_iter([("row".to_owned(), toml::Value::Array(vec![row.into()]))]);
        package
            .add(vec![
                ValidatedAsset::toml(
                    "tables/demo.toml",
                    AssetKind::Table,
                    cs_pack_core::Role::Client,
                    &source,
                )
                .unwrap(),
            ])
            .unwrap();
        assert!(package.asset(&looked_up_id).is_none());
        references::check(&package, &references::Lookups::default(), &mut report);
        let dangling: Vec<_> = report
            .dangling_references
            .iter()
            .map(|entry| {
                (
                    entry.asset.as_str(),
                    entry.named_by.as_deref(),
                    entry.source.as_deref(),
                    entry.known_gap,
                )
            })
            .collect();
        assert_eq!(
            dangling,
            [
                (looked_up_id.as_str(), None, Some(looked_up), None),
                (named_id.as_str(), Some("tables/demo.toml"), Some(named), None),
            ]
        );
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["dangling_references"][1]["named_by"], "tables/demo.toml");
    }

    // A 4 × 4 DXT1 texture without mips (51a).
    fn texture_bytes() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(4_u32.to_le_bytes());
        bytes.extend(b"demoNTF\x03");
        for value in [4_u32, 4] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(b"DXT1");
        bytes.extend(0_u32.to_le_bytes());
        bytes.extend([0, 248, 0, 0, 0, 0, 0, 0]);
        bytes.extend([0; 8]);
        bytes
    }

    // MAP-640 (Q-1555): the event-result swap textures become assets without a server export. The client has a
    // front end (a `ChrSelect\` scene input), so MAP-202's never-shown files are omitted; the swap textures are
    // not among them.
    #[test]
    fn map_640_swap_textures_are_converted_without_a_server_export_q_1555() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for folder in ["UI", "ChrSelect", "Intro"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        let swap = profile::front::WAR_LOADING_TEXTURES;
        let never = "intro/never.dxt";
        for path in swap.into_iter().chain([never]) {
            let path = path.replace("ui/", "UI/").replace("intro/", "Intro/");
            fs::write(root.join(path), texture_bytes()).unwrap();
        }
        fs::write(root.join("ChrSelect/ka_light_0.n3light"), []).unwrap();
        let index = ClientIndex::build(root).unwrap();
        let mut registry = Registry::default();
        registry.cover_all_by_default();
        registry.register(TextureFormat).unwrap();
        let (package, report) = run(&index, &registry, None, RunOptions::default(), None).unwrap();
        assert!(report.full_client && report.server.is_none());
        for path in swap {
            let id = Target::Texture.asset_id(path).unwrap();
            assert!(package.asset(&id).is_some(), "{path}");
            assert!(!report.front_omitted.contains(path), "{path}");
            assert!(!report.unused_files.contains(path), "{path}");
        }
        // MAP-202: a never-shown file is omitted in the same run.
        assert!(report.front_omitted.contains(never));
        assert!(package.asset(&Target::Texture.asset_id(never).unwrap()).is_none());
    }
}
