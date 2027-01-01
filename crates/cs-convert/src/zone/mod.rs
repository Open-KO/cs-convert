//! MAP-130 to MAP-143 stock zones and table assembly.

mod content;
mod grid;
mod objects;
pub(crate) mod table;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::{
    audio::SoundTable,
    terrain::{self, gtd},
    zones::{
        self, BirdList, ExtraCollision, Layout, MapHeader, MonsterList, ObjectEffects, ObjectPlacement,
        ZoneRow, ZonesTable,
    },
};

use crate::{
    asset::{Asset, Target, ValidatedAsset},
    index::{ClientIndex, FileClass, extension, fold},
    plugin::{ConversionContext, FormatResult},
    report::{
        Deviation, ErrorStage, FileError, MissingReason, MissingReference, Report, Warning, WarningClass,
        ZoneCounts,
    },
    writer::Package,
};

use self::{
    content::Content,
    objects::{Objects, Placement},
};

pub(crate) const KIND: &str = "zones";
const STOCK_TABLE: &str = "data/zones.tbl";
const WORLD_SUFFIX: &str = ".cszone";

#[derive(Default)]
pub(crate) struct Sources {
    worlds: BTreeMap<WorldFiles, World>,
    rows: Vec<(ZoneRow, WorldFiles)>,
    placements: BTreeMap<String, Placement>,
    consumed: BTreeSet<String>,
    parsed: BTreeSet<String>,
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct WorldFiles {
    terrain: String,
    placement: String,
    extra: String,
    effects: String,
    areas: String,
    sounds: String,
    lights: String,
    flags: String,
}

struct World {
    check: String,
    extent: f32,
    extra: Option<ExtraCollision>,
    content: Content,
}

type StockReader<T> = fn(&[u8]) -> std::io::Result<T>;

impl Sources {
    pub(crate) fn load(index: &ClientIndex, report: &mut Report) -> Self {
        let mut sources = Self::default();
        if index.lookup(STOCK_TABLE).is_none() {
            return sources;
        }
        report.zones = Some(ZoneCounts::default());
        let Some((_, table)) =
            sources.optional(index, report, STOCK_TABLE, STOCK_TABLE, ZonesTable::from_slice)
        else {
            return sources;
        };
        if table.duplicate_rows > 0 || table.trailing_bytes > 0 {
            warn(
                report,
                STOCK_TABLE,
                format!(
                    "zone table has {} duplicate rows and {} trailing bytes",
                    table.duplicate_rows, table.trailing_bytes
                ),
            );
        }
        if let Some(counts) = &mut report.zones {
            counts.rows = table.rows.len();
        }
        for row in table.rows {
            if report.stopped_early {
                break;
            }
            // MAP-549 (Q-1567): every stock zone row's MAP-213 name text, also for a row left out below (missing
            // terrain or similar), so its `ko.zone.<full id>` alias still resolves.
            if row.full_zone_id != 0 {
                report.zone_names.insert(row.full_zone_id, table::name_text(&row));
            }
            match sources.load_row(index, report, &row) {
                Ok(files) => sources.rows.push((row, files)),
                // MAP-118 (Q-2633): an old-layout zone is in the run's one MAP-118 line.
                Err(_) if report.old_layout_zones.contains(&row.full_zone_id) => {}
                Err(reason) => omit_row(report, row.full_zone_id, &reason.to_string()),
            }
        }
        sources
    }

    fn load_row(
        &mut self,
        index: &ClientIndex,
        report: &mut Report,
        row: &ZoneRow,
    ) -> FormatResult<WorldFiles> {
        if row.full_zone_id == 0 {
            return Err("placeholder row".into());
        }
        if row.fixed_sun_hour > 23 {
            return Err("fixed sun hour is outside the engine table range".into());
        }
        if row.full_zone_id > u32::from(u16::MAX) {
            return Err("zone ID is outside the engine table range".into());
        }
        let mut check = row.zone_check_name.to_lowercase();
        // Q-2114: a 1.097 row has no check name (its table has no such column); its zone takes its terrain file's.
        if check.is_empty() && crate::terrain::reads_old_layout(index.version()) {
            check = row
                .terrain_file
                .rsplit(['/', '\\'])
                .next()
                .and_then(|file| file.rsplit_once('.'))
                .map(|(stem, _)| stem.trim_end_matches(' ').to_lowercase())
                .unwrap_or_default();
        }
        if check.is_empty() {
            return Err("zone row has no check name".into());
        }
        if !cs_formats::table::ids::is_valid_asset_id(&format!("zones/{check}.cszone"))
            || check.contains(['/', '\\'])
        {
            return Err("zone check name cannot be used as an asset filename".into());
        }
        let terrain = required(index, report, &row.terrain_file, "gtd")?;
        let placement = required(index, report, &row.placement_file, "opd")?;
        let extra = if row.extra_collision_file.trim_end_matches(' ') == "Reserved"
            || row.extra_collision_file.is_empty()
        {
            String::new()
        } else {
            required(index, report, &row.extra_collision_file, "opdext")?
        };
        let files = WorldFiles {
            terrain,
            placement,
            extra,
            effects: key(index, &row.object_effect_file),
            areas: key(index, &row.event_area_file),
            sounds: key(index, &row.area_sound_file),
            lights: key(index, &row.light_file),
            flags: if row.flag_file.trim_end_matches(' ') == "Later" {
                String::new()
            } else {
                key(index, &row.flag_file)
            },
        };
        if !row.event_cell_file.is_empty() {
            if resolve(index, &row.event_cell_file).is_none() {
                missing(
                    report,
                    STOCK_TABLE,
                    &row.event_cell_file,
                    MissingReason::NotIndexed,
                );
            }
            deviation(
                report,
                "MAP-142",
                &row.event_cell_file,
                "event cells are unused and omitted",
            );
        }

        if !self.placements.contains_key(&files.placement) {
            let bytes = self.read(index, &files.placement, 64 * 1024 * 1024, report)?;
            let data = self.parsed(&files.placement, ObjectPlacement::from_slice(&bytes), report)?;
            self.placements
                .insert(files.placement.clone(), Placement { data, bytes });
        }
        let placement = &self.placements[&files.placement].data;
        let old_layouts = crate::terrain::reads_old_layout(index.version());
        check_header(&placement.header, &check, old_layouts)?;
        if placement.grid.is_none() {
            return Err("placement has no grid".into());
        }

        if let Some(world) = self.worlds.get(&files) {
            if world.check != check {
                return Err("world file check names differ from the table".into());
            }
            return Ok(files);
        }

        let bytes = self.read(index, &files.terrain, terrain::MAX_FILE_BYTES, report)?;
        let mut parsed = gtd::read(&bytes);
        // CONV-061: the old layout (51c §2.6) for a version whose client reads it; its water sections have no names.
        let mut old_terrain = matches!(parsed, Err(terrain::Error::OldLayout { .. }));
        // The old layout's body without its header (1.097), read as the old layout is; it has no name to check.
        let mut headerless = false;
        if old_terrain {
            if !old_layouts {
                return Err("legacy terrain layout".into());
            }
            parsed = gtd::read_old(&bytes);
        } else if old_layouts
            && parsed.is_err()
            && let Ok(terrain) = gtd::read_headerless(&bytes)
        {
            parsed = Ok(terrain);
            (old_terrain, headerless) = (true, true);
        }
        let terrain = self.parsed(&files.terrain, parsed, report)?;
        let data = terrain.data.ok_or("terrain has no outdoor world data")?;
        for (section, name) in [
            ("terrain", &terrain.name),
            ("river", &data.rivers.name),
            ("pond", &data.ponds.name),
        ] {
            if old_terrain && (headerless || section != "terrain") {
                continue;
            }
            if name.to_lowercase() != check {
                return Err(format!("{section} check name differs from the table").into());
            }
        }
        let extent = data.samples_per_side.saturating_sub(1) as f32 * 4.0;
        let extra = if files.extra.is_empty() {
            None
        } else {
            let bytes = self.read(index, &files.extra, 64 * 1024 * 1024, report)?;
            let mut parsed = ExtraCollision::from_slice(&bytes);
            // CONV-061: the legacy layout (51d §4.3) for a version whose client reads it.
            if old_layouts && parsed.is_err() {
                parsed = ExtraCollision::read_layout(&bytes, Layout::Legacy).or(parsed);
            }
            let extra = self.parsed(&files.extra, parsed, report)?;
            check_header(&extra.header, &check, old_layouts)?;
            let placement = self.placements[&files.placement].data.grid.as_ref();
            if let Some(grid) = &extra.grid
                && !placement.is_some_and(|placement| placement.size == grid.size)
            {
                return Err("extra collision extent differs from placement".into());
            }
            Some(extra)
        };

        let effects = self
            .optional(
                index,
                report,
                STOCK_TABLE,
                &files.effects,
                // CONV-061: the legacy layout (51d §5.2) for a version whose client reads it.
                if old_layouts {
                    |bytes| ObjectEffects::read_layout(bytes, Layout::Legacy)
                } else {
                    |bytes| ObjectEffects::read_layout(bytes, Layout::Current)
                },
            )
            .filter(|(file, effects)| {
                if effects.version.is_some_and(|version| version < 0) {
                    warn(report, file, "ignored object effects with a negative version");
                    return false;
                }
                let count = self.placements[&files.placement].data.objects.len();
                if effects.entries.len() != count {
                    warn(
                        report,
                        file,
                        "ignored object effects because the object counts differ",
                    );
                    return false;
                }
                true
            });

        let areas = self.optional(
            index,
            report,
            STOCK_TABLE,
            &files.areas,
            zones::EventAreas::from_slice,
        );
        let sounds = self.optional(
            index,
            report,
            STOCK_TABLE,
            &files.sounds,
            zones::AreaSounds::from_slice,
        );
        let lights = self.optional(
            index,
            report,
            STOCK_TABLE,
            &files.lights,
            zones::ZoneLights::from_slice,
        );
        let flags = self.optional(index, report, STOCK_TABLE, &files.flags, zones::Flags::from_slice);
        let mut birds = Vec::new();
        let stem = files
            .terrain
            .rsplit('/')
            .next()
            .and_then(|name| name.strip_suffix(".gtd"))
            .ok_or("invalid terrain filename")?;
        let bird_list = format!("misc/bird/{stem}_bird.lst");
        if index.lookup(&bird_list).is_some()
            && let Some((file, list)) =
                self.optional(index, report, STOCK_TABLE, &bird_list, BirdList::from_slice)
        {
            for name in list.0 {
                if let Some(bird) = self.optional(index, report, &file, &name, zones::Bird::from_slice) {
                    birds.push(bird);
                }
            }
        }
        self.worlds.insert(
            files.clone(),
            World {
                check,
                extent,
                extra,
                content: Content {
                    effects,
                    areas,
                    sounds,
                    lights,
                    flags,
                    birds,
                },
            },
        );
        Ok(files)
    }

    pub(crate) fn dependencies(&self) -> impl Iterator<Item = String> + '_ {
        self.placements
            .values()
            .flat_map(Placement::references)
            .map(str::to_owned)
            .chain(self.worlds.values().flat_map(|world| world.content.references()))
            .chain(self.rows.iter().flat_map(|(row, _)| {
                [&row.minimap_file, &row.sky_file]
                    .into_iter()
                    .filter(|path| !path.is_empty())
                    .map(|path| path.trim_end_matches(' ').to_owned())
            }))
    }

    pub(crate) fn needs_silent_battle_slot(&self, sounds: &SoundTable) -> bool {
        let has_sound = |id| id != 0 && sounds.rows.contains_key(&id);
        self.rows
            .iter()
            .any(|(row, _)| has_sound(row.field_music_other) != has_sound(row.field_music_karus))
    }

    pub(crate) fn write(
        mut self,
        context: &ConversionContext<'_>,
        sound_ids: Option<&BTreeSet<u32>>,
        report: &mut Report,
        package: &mut Package,
    ) -> FormatResult<bool> {
        if !self.parsed.contains(STOCK_TABLE) {
            return Ok(false);
        }
        let rows = std::mem::take(&mut self.rows);
        let mut next = table::Rows::new(context.index, &mut self, report, package, sound_ids);
        let mut emitted = BTreeMap::new();
        let mut used_names = BTreeSet::new();
        let mut shape_cache: BTreeMap<_, Objects> = BTreeMap::new();
        for (row, files) in rows {
            if report.stopped_early {
                return Ok(false);
            }
            let id = row.full_zone_id;
            let sky = resolve(context.index, &row.sky_file).filter(|key| extension(key) == Some("n3sky"));
            let environment = sky.map(|key| Target::Environment.asset_id(key));
            // MAP-180 (Q-2310): a whole client's row whose sky is absent or refused takes another converted
            // environment, so that it never names one the package lacks and its zone opens.
            let converted = |environment: &Option<FormatResult<AssetId>>| matches!(environment, Some(Ok(asset)) if package.asset(asset).is_some());
            let environment = if report.full_client && !converted(&environment) {
                if sky.is_none() {
                    missing(report, STOCK_TABLE, &row.sky_file, MissingReason::NotIndexed);
                }
                match fallback_environment(package) {
                    Some(fallback) => {
                        report.errors.insert(FileError {
                            file: sky.unwrap_or(STOCK_TABLE).to_owned(),
                            stage: ErrorStage::Convert,
                            reason: format!(
                                "MAP-180 (Q-2310): zone row {id} takes {fallback}, as its sky {:?} is absent or refused",
                                row.sky_file.trim_end()
                            ),
                        });
                        Some(Ok(fallback))
                    }
                    None => environment,
                }
            } else {
                environment
            };
            let Some(environment) = environment else {
                missing(report, STOCK_TABLE, &row.sky_file, MissingReason::NotIndexed);
                omit_row(report, id, "required sky file absent");
                continue;
            };
            let environment = match environment {
                Ok(asset) => asset,
                Err(error) => {
                    omit_row(report, id, &error.to_string());
                    continue;
                }
            };
            if report.full_client && package.asset(&environment).is_none() {
                deviation(
                    report,
                    "MAP-130",
                    environment.as_str(),
                    "environment asset requires the parallel sky conversion",
                );
            }
            let zone_id = if let Some(name) = emitted.get(&files) {
                name
            } else {
                let world = &self.worlds[&files];
                let base = format!("zones/{}", world.check);
                let name = if used_names.contains(&base) {
                    format!("{base}.{id}")
                } else {
                    base.clone()
                };
                let result =
                    self.write_world((&row, &files, &name), context, report, package, &mut shape_cache);
                if let Err(error) = result {
                    failed(report, &files.placement, ErrorStage::Convert, error.to_string());
                    omit_row(report, id, "world conversion failed");
                    continue;
                }
                used_names.insert(base);
                emitted
                    .entry(files.clone())
                    .or_insert(format!("{name}{WORLD_SUFFIX}"))
            };
            let preload = self
                .optional(
                    context.index,
                    report,
                    STOCK_TABLE,
                    &row.monster_list_file,
                    MonsterList::from_slice,
                )
                .map_or_else(Vec::new, |(file, list)| next.preload(&file, &list, report));
            next.push(&row, zone_id, environment.to_string(), preload, context, report)?;
        }

        let world_inputs = emitted
            .keys()
            .flat_map(|files| {
                let content = &self.worlds[files].content;
                content
                    .effects
                    .iter()
                    .map(|(file, _)| file.as_str())
                    .chain(content.sounds.iter().map(|(file, _)| file.as_str()))
            })
            .collect::<BTreeSet<_>>();
        for file in &world_inputs {
            if let Some(counts) = extension(file).and_then(|ext| report.source_formats.get_mut(ext)) {
                counts.converted += 1;
            }
        }
        report.unused_files.retain(|file| {
            if matches!(extension(file), Some("opdsub" | "ens")) {
                !world_inputs.contains(file.as_str())
            } else {
                !self.consumed.contains(file)
            }
        });
        if let Some(counts) = &mut report.zones {
            counts.assets = emitted.len();
            counts.emitted_rows = next.len();
        }
        if report.stopped_early {
            return Ok(false);
        }
        next.write(package)?;
        if let Some(counts) = report.source_formats.get_mut("zones.tbl") {
            counts.converted = 1;
        }
        Ok(true)
    }

    fn write_world(
        &self,
        (row, files, name): (&ZoneRow, &WorldFiles, &str),
        context: &ConversionContext<'_>,
        report: &mut Report,
        package: &mut Package,
        shape_cache: &mut BTreeMap<(String, String), Objects>,
    ) -> FormatResult<()> {
        let world = &self.worlds[files];
        let placement = &self.placements[&files.placement];
        let grid = placement.data.grid.as_ref().ok_or("placement has no grid")?;
        let terrain_name = files
            .terrain
            .rsplit('/')
            .next()
            .ok_or("missing terrain filename")?;
        let terrain = Target::Terrain.asset_id(&format!("zones/{terrain_name}"))?;
        if report.full_client && package.asset(&terrain).is_none() {
            deviation(
                report,
                "MAP-131",
                terrain.as_str(),
                "terrain asset requires the parallel terrain conversion",
            );
        }
        let grid::PlacementGrid {
            mut zone,
            homes,
            added_faces,
            fourth_type_cells,
        } = grid::convert(grid, world.extra.as_ref(), terrain.to_string(), world.extent)?;
        if fourth_type_cells != 0 {
            warn(
                report,
                &files.placement,
                format!(
                    "Q-2303: {fourth_type_cells} cells of type 4 convert as ordinary cells, its meaning unknown"
                ),
            );
        }
        if added_faces != 0 {
            warn(
                report,
                &files.placement,
                format!("added {added_faces} faces for nonconsecutive grid triples"),
            );
        }
        let shape_key = (world.check.clone(), files.placement.clone());
        let cached = shape_cache.get(&shape_key);
        let mut new = if cached.is_none() {
            Some(objects::convert(placement, &homes, name, context)?)
        } else {
            None
        };
        let objects = cached.or(new.as_ref()).ok_or("missing converted placement")?;
        zone.shapes.clone_from(&objects.shapes);
        zone.objects.clone_from(&objects.objects);
        world.content.convert(
            row.full_zone_id,
            &mut zone,
            &objects.kept,
            context,
            package,
            report,
        )?;
        let asset_bytes = zone.to_bytes()?;
        let asset = ValidatedAsset::new(Asset {
            id: format!("{name}{WORLD_SUFFIX}").parse()?,
            kind: AssetKind::Zone,
            role: Role::Both,
            bytes: asset_bytes,
        })?;
        let mut assets = new
            .as_mut()
            .map_or_else(Vec::new, |objects| std::mem::take(&mut objects.assets));
        assets.push(asset);
        package.add(assets)?;
        world.content.count_references(&zone, report);
        if let Some(objects) = new {
            if objects.material_fallbacks > 0 {
                warn(
                    report,
                    &files.placement,
                    format!(
                        "MAP-040: {} parts use modulate for an unsupported material colour operation",
                        objects.material_fallbacks
                    ),
                );
            }
            if objects.scale_fallbacks > 0 {
                warn(
                    report,
                    &files.placement,
                    format!(
                        "{} objects keep nonpositive scale on their own shape root",
                        objects.scale_fallbacks
                    ),
                );
            }
            if !objects.empty.is_empty() {
                let indices: Vec<String> = objects.empty.iter().map(usize::to_string).collect();
                warn(
                    report,
                    &files.placement,
                    format!(
                        "Q-2303: placed objects {} have no drawable part and no collision or climb mesh and are left \
                         out",
                        indices.join(", ")
                    ),
                );
            }
            if objects.homeless > 0 {
                warn(
                    report,
                    &files.placement,
                    format!(
                        "CONV-060 (Q-2127): {} placed objects are in no cell of the grid and are left out",
                        objects.homeless
                    ),
                );
            }
            shape_cache.insert(shape_key, objects);
        }
        if let Some(counts) = report.source_formats.get_mut("opd") {
            counts.converted = shape_cache.len();
        }
        Ok(())
    }

    fn optional<T>(
        &mut self,
        index: &ClientIndex,
        report: &mut Report,
        owner: &str,
        name: &str,
        parser: StockReader<T>,
    ) -> Option<(String, T)> {
        if name.is_empty() || report.stopped_early {
            return None;
        }
        let Some(file) = resolve(index, name) else {
            missing(report, owner, name, MissingReason::NotIndexed);
            return None;
        };
        let bytes = self.read(index, file, 64 * 1024 * 1024, report).ok()?;
        let value = self.parsed(file, parser(&bytes), report).ok()?;
        Some((file.to_owned(), value))
    }

    fn read(
        &mut self,
        index: &ClientIndex,
        file: &str,
        max: usize,
        report: &mut Report,
    ) -> FormatResult<Vec<u8>> {
        let result = (|| -> FormatResult<_> {
            let mut bytes = Vec::new();
            index.open(file)?.take(max as u64 + 1).read_to_end(&mut bytes)?;
            if bytes.len() > max {
                return Err("stock zone input exceeds the reader size limit".into());
            }
            Ok(bytes)
        })();
        if self.consumed.insert(file.to_owned())
            && let Some(ext) = zone_source_extension(file)
        {
            report.source_formats.entry(ext.to_owned()).or_default().found += 1;
        }
        if let Err(error) = &result {
            failed(report, file, ErrorStage::Read, error.to_string());
        }
        result
    }

    fn parsed<T, E: std::error::Error + Send + Sync + 'static>(
        &mut self,
        file: &str,
        result: Result<T, E>,
        report: &mut Report,
    ) -> FormatResult<T> {
        match result {
            Ok(value) => {
                if self.parsed.insert(file.to_owned())
                    && let Some(ext) = zone_source_extension(file)
                {
                    report.source_formats.entry(ext.to_owned()).or_default().parsed += 1;
                }
                Ok(value)
            }
            Err(error) => {
                // CONV-065 (Q-2163): in a later client, a refused file is unknown and stops nothing.
                if report.refuse(None, file, error.to_string()) {
                    report.stopped_early |= report.options.strict;
                }
                Err(error.into())
            }
        }
    }
}

fn zone_source_extension(file: &str) -> Option<&str> {
    extension(file)
        .filter(|ext| *ext != "gtd" && *ext != "tbl")
        .or((file == STOCK_TABLE).then_some("zones.tbl"))
}

/// The placement and extra collision headers' check (51d §3.3, §4.2). The legacy layout (51d §3.4, §4.3) has no
/// check name; it is read only for a version whose client reads it (CONV-061).
fn check_header<V>(header: &MapHeader<V>, check: &str, legacy: bool) -> FormatResult<()> {
    match header {
        MapHeader::Current { names, .. } if names.matches(check) => Ok(()),
        MapHeader::Current { .. } => {
            Err("placement or extra collision check name differs from the table".into())
        }
        MapHeader::Legacy { .. } if legacy => Ok(()),
        MapHeader::Legacy { .. } => Err("legacy placement or extra collision layout".into()),
    }
}

fn key(index: &ClientIndex, name: &str) -> String {
    resolve(index, name).map_or_else(|| fold(name.trim_end_matches(' ')), str::to_owned)
}

/// The data file a zone-table or zone-file name gives: trailing spaces dropped, a leading space naming nothing.
pub(crate) fn resolve<'a>(index: &'a ClientIndex, name: &str) -> Option<&'a str> {
    if name.starts_with(' ') {
        return None;
    }
    let file = index.lookup(name.trim_end_matches(' '))?;
    (file.class() == FileClass::Data).then(|| file.key())
}

fn required(index: &ClientIndex, report: &mut Report, name: &str, suffix: &str) -> FormatResult<String> {
    if extension(&fold(name.trim_end_matches(' '))) != Some(suffix) {
        return Err(format!("required {suffix} file is absent or uses a different format").into());
    }
    let Some(file) = resolve(index, name) else {
        missing(report, STOCK_TABLE, name, MissingReason::NotIndexed);
        return Err(format!("required {suffix} file is absent").into());
    };
    Ok(file.to_owned())
}

fn warn(report: &mut Report, file: &str, reason: impl Into<String>) {
    report.warnings.insert(Warning {
        file: file.to_owned(),
        class: WarningClass::KnownDefect,
        reason: reason.into(),
    });
}

fn missing(report: &mut Report, file: &str, reference: &str, reason: MissingReason) {
    if !reference.is_empty() {
        report.missing_references.insert(MissingReference {
            file: Some(file.to_owned()),
            reference: reference.to_owned(),
            reason,
        });
    }
}

/// MAP-180 (Q-2310): the fallback environment if the package holds it, else its first environment by asset ID.
fn fallback_environment(package: &Package) -> Option<AssetId> {
    let environment = |id: &AssetId| {
        package
            .asset(id)
            .is_some_and(|asset| asset.kind == AssetKind::Environment)
    };
    crate::sky::FALLBACK_ENVIRONMENT
        .parse()
        .ok()
        .filter(environment)
        .or_else(|| package.ids().filter(|id| environment(id)).min().cloned())
}

fn omit_row(report: &mut Report, id: u32, reason: &str) {
    warn(report, STOCK_TABLE, format!("zone row {id} omitted: {reason}"));
}

fn deviation(report: &mut Report, requirement: &str, file: &str, reason: &str) {
    if let Some(entry) = report
        .deviations
        .iter_mut()
        .find(|entry| entry.requirement == requirement && entry.reason == reason)
    {
        entry.files.insert(file.to_owned());
    } else {
        report.deviations.push(Deviation {
            requirement: requirement.to_owned(),
            reason: reason.to_owned(),
            files: [file.to_owned()].into(),
        });
    }
}

fn failed(report: &mut Report, file: &str, stage: ErrorStage, reason: String) {
    report.errors.insert(crate::report::FileError {
        file: file.to_owned(),
        stage,
        reason,
    });
    report.stopped_early |= report.options.strict;
}

/// The synthetic stock zone files the binary's zone tests use.
#[cfg(test)]
#[path = "../../tests/zone_fixture/mod.rs"]
pub(crate) mod zone_fixture;

/// The T-CONV-03 zone checks against the reference evaluator (MAP-104, MAP-139, MAP-140).
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../tests/zone_numeric/mod.rs"]
mod zone_numeric;

#[cfg(test)]
mod tests {
    use cs_formats::zone::Zone;
    use ko_formats::{
        tbl::Cell,
        zones::{Layout, ZONE_COLUMNS},
    };

    use super::{zone_fixture, zone_numeric};
    use crate::test_support::{Client, convert, tbl, text};

    /// A stock `Zones.tbl` (51g §2.5) whose rows name the fixture's files: (id, check name, light file).
    fn zone_table(rows: &[(u32, &str, &str)]) -> Vec<u8> {
        let rows: Vec<_> = rows
            .iter()
            .map(|&(id, check, light)| (id, check, light, "fixture/sample.n3sky"))
            .collect();
        zone_table_skies(&rows)
    }

    /// [`zone_table`] with each row's sky file.
    fn zone_table_skies(rows: &[(u32, &str, &str, &str)]) -> Vec<u8> {
        let rows: Vec<Vec<Cell>> = rows
            .iter()
            .map(|&(id, check, light, sky)| {
                let mut row = vec![Cell::U32(id)];
                for field in [
                    "fixture/sample.gtd",
                    check,
                    "",
                    "",
                    "fixture/sample.opd",
                    "fixture/sample.opdext",
                    "fixture/minimap.dxt",
                    sky,
                ] {
                    row.push(text(field));
                }
                row.extend([
                    Cell::I32(1),
                    Cell::I32(0),
                    text(light),
                    text(" fixture/sample.gev"),
                ]);
                row.extend([Cell::I32(0), text("fixture/sample.ens"), Cell::F32(0.0)]);
                row.push(text("fixture/conversion.flag"));
                row.extend([9, 8, 7, 6].map(Cell::U32));
                row.extend([text("fixture/sample.opdsub"), Cell::I32(1)]);
                row.extend([text("fixture/sample.evtsub"), text("")]);
                row
            })
            .collect();
        tbl(&ZONE_COLUMNS, &rows)
    }

    /// The fixture's zone lights with the light type set to `kind` (51a §6.2: after the transform block).
    fn lights(kind: u32) -> Vec<u8> {
        let mut bytes = zone_fixture::lights();
        // Version and count, then the animated transform: name, 10 floats, one key track and two empty ones.
        let at = 8 + 4 + "synthetic transform".len() + 40 + 8 + 16 + 8;
        assert_eq!(bytes[at..at + 4], 2_u32.to_le_bytes());
        bytes[at..at + 4].copy_from_slice(&kind.to_le_bytes());
        bytes
    }

    const WAV: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/wav_read/pcm16-stereo.wav");

    /// MAP-180 (Q-2310): a row whose sky is refused, and one whose sky is absent, take the fallback environment with
    /// an error naming the row, so that no hosted row names an environment the package lacks.
    #[test]
    fn q_2310_a_row_without_its_sky_takes_the_fallback_environment() {
        let client = Client::new();
        for (file, bytes) in [
            (
                "data/Zones.tbl",
                zone_table_skies(&[
                    (21, "sample", "", "fixture/broken.n3sky"),
                    (22, "sample", "", "fixture/absent.n3sky"),
                    (
                        23,
                        "other",
                        "",
                        crate::sky::FALLBACK_ENVIRONMENT
                            .replace(".csenv", ".n3sky")
                            .as_str(),
                    ),
                ]),
            ),
            ("fixture/sample.gtd", zone_fixture::conversion_terrain()),
            (
                "fixture/sample.opd",
                zone_fixture::later_cell_placement_empty_first(),
            ),
            ("fixture/sample.opdext", zone_fixture::conversion_extra()),
            ("fixture/broken.n3sky", b"not a sky".to_vec()),
            (
                &crate::sky::FALLBACK_ENVIRONMENT.replace(".csenv", ".n3sky"),
                zone_fixture::sky(),
            ),
            (ko_formats::zones::SNOW_TEXTURE, zone_fixture::tga()),
            ("fixture/conversion.flag", zone_fixture::conversion_flags()),
        ] {
            client.file(file, bytes);
        }
        for i in 0..10 {
            client.file(&format!("fixture/texture-{i}.tga"), zone_fixture::tga());
        }
        let (package, report) = convert(&client);
        assert!(
            package
                .asset(&crate::sky::FALLBACK_ENVIRONMENT.parse().unwrap())
                .is_some(),
            "{:?}",
            report.errors
        );
        let table: toml::Table = toml::from_slice(
            &package
                .asset(&"tables/zones.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let rows: Vec<_> = table["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["id"].as_integer().unwrap(),
                    row["environment"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (21, crate::sky::FALLBACK_ENVIRONMENT),
                (22, crate::sky::FALLBACK_ENVIRONMENT)
            ]
        );
        for (file, id, sky) in [
            ("fixture/broken.n3sky", 21, "fixture/broken.n3sky"),
            ("data/zones.tbl", 22, "fixture/absent.n3sky"),
        ] {
            let reason = format!(
                "MAP-180 (Q-2310): zone row {id} takes {}, as its sky {sky:?} is absent or refused",
                crate::sky::FALLBACK_ENVIRONMENT
            );
            assert!(
                report
                    .errors
                    .iter()
                    .any(|error| error.file == file && error.reason == reason),
                "{reason}: {:?}",
                report.errors
            );
        }
        assert!(
            !report
                .dangling_references
                .iter()
                .any(|reference| reference.named_by.as_deref() == Some("tables/zones.toml")),
            "{:?}",
            report.dangling_references
        );
    }

    /// CONV-061 (Q-2114): a 1.097 zone row, keyed by its number and with no check name, converts from a headerless
    /// terrain and placement, under its full ID. CONV-060 (Q-2127): the placement's second object is in no cell of
    /// the grid, so it is left out, with one warning for the file.
    #[test]
    fn conv_061_a_ko1097_zone_row_reads_its_headerless_terrain_and_placement() {
        // Q-2114: the 1.097 table, keyed by the zone number, its columns 1534's less 2, 6 and 17-24.
        let mut stock = ko_formats::tbl::Table::from_slice(&zone_table(&[(10, "sample", "")])).unwrap();
        let kept: Vec<usize> = [0, 1, 3, 4, 5].into_iter().chain(7..17).collect();
        let columns: Vec<_> = kept.iter().map(|&column| ZONE_COLUMNS[column]).collect();
        let mut row: Vec<Cell> = stock
            .rows
            .remove(&10)
            .unwrap()
            .into_iter()
            .enumerate()
            .filter(|(column, _)| kept.contains(column))
            .map(|(_, cell)| cell)
            .collect();
        row[0] = Cell::U32(1);
        // 1.097's terrain and placement: the old layouts' bodies without their headers.
        let terrain = zone_fixture::headerless_terrain();
        let client = Client::new();
        for (file, bytes) in [
            ("data/Zones.tbl", tbl(&columns, &[row])),
            ("fixture/sample.gtd", terrain),
            (
                "fixture/sample.opd",
                zone_fixture::placement_listing(Layout::Legacy, 1, &[0])[14..].to_vec(),
            ),
            ("fixture/sample.n3sky", zone_fixture::sky()),
            ("fixture/conversion.flag", zone_fixture::conversion_flags()),
        ] {
            client.file(file, bytes);
        }
        let mut index = client.index();
        index.set_version(crate::version::ClientVersion::Ko1097);
        let (package, report) = crate::pipeline::run(
            &index,
            &crate::test_support::registry(),
            None,
            Default::default(),
            None,
        )
        .unwrap();
        let omitted: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.starts_with("zone row"))
            .map(|warning| &warning.reason)
            .collect();
        assert!(omitted.is_empty(), "{omitted:?} {:?}", report.errors);
        let homeless: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.contains("Q-2127"))
            .map(|warning| (warning.file.as_str(), warning.reason.as_str()))
            .collect();
        assert_eq!(
            homeless,
            [(
                "fixture/sample.opd",
                "CONV-060 (Q-2127): 1 placed objects are in no cell of the grid and are left out"
            )]
        );
        let table: toml::Table = toml::from_slice(
            &package
                .asset(&"tables/zones.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let ids: Vec<_> = table["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_integer().unwrap())
            .collect();
        assert_eq!(ids, [10]);
        assert_eq!(table["row"][0]["zone"].as_str(), Some("zones/sample.cszone"));
    }

    /// MAP-191: the select-scene zone rows 10001 and 10000 convert although their light-object and map-image files
    /// are absent (51d §1.4): the zones have no light objects and the rows no minimap, and the run reports the
    /// missing files. Synthetic stock zone files through the stock readers and a run in process.
    #[test]
    fn map_191_select_scene_zone_rows_without_lights_or_minimap() {
        let placement = zone_fixture::placement(Layout::Current);
        let client = Client::new();
        for (file, bytes) in [
            (
                "data/Zones.tbl",
                zone_table(&[
                    (10000, "sample", "fixture/absent.glo "),
                    (10001, "sample", "fixture/absent.glo "),
                ]),
            ),
            ("fixture/sample.gtd", zone_fixture::conversion_terrain()),
            ("fixture/sample.opd", placement),
            ("fixture/sample.opdext", zone_fixture::conversion_extra()),
            ("fixture/sample.n3sky", zone_fixture::sky()),
            ("fixture/conversion.flag", zone_fixture::conversion_flags()),
        ] {
            client.file(file, bytes);
        }
        let (package, report) = convert(&client);
        let table: toml::Table = toml::from_slice(
            &package
                .asset(&"tables/zones.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let rows = table["row"].as_array().unwrap();
        let ids: Vec<_> = rows.iter().map(|row| row["id"].as_integer().unwrap()).collect();
        assert_eq!(ids, [10000, 10001]);
        for row in rows {
            assert!(!row.as_table().unwrap().contains_key("minimap"), "{row}");
            let zone = row["zone"].as_str().unwrap();
            let zone = Zone::from_slice(&package.asset(&zone.parse().unwrap()).unwrap().bytes).unwrap();
            assert!(zone.lights.is_empty());
        }
        let missing: Vec<_> = report
            .missing_references
            .iter()
            .map(|missing| missing.reference.as_str())
            .collect();
        for file in ["fixture/absent.glo", "fixture/minimap.dxt"] {
            assert!(
                missing
                    .iter()
                    .any(|reference| reference.eq_ignore_ascii_case(file)),
                "{file}: {missing:?}"
            );
        }
    }

    /// 51d §3.5 (Q-2303, Q-2311): an object effect follows its object to the object's index among those the zone
    /// keeps; an effect whose own object is left out is left out with it, with a warning naming both, and the zone
    /// still converts.
    #[test]
    fn q_2311_an_object_effect_follows_its_object_or_goes_with_it() {
        let run = |placement: Vec<u8>| {
            let client = Client::new();
            for (file, bytes) in [
                ("data/Zones.tbl", zone_table(&[(21, "sample", "")])),
                ("fixture/sample.gtd", zone_fixture::conversion_terrain()),
                ("fixture/sample.opd", placement),
                ("fixture/sample.opdext", zone_fixture::conversion_extra_typed(4)),
                ("fixture/sample.opdsub", zone_fixture::effects(Layout::Current)),
                ("fixture/flame.fxb", zone_fixture::empty_bundle()),
                ("fixture/sample.n3sky", zone_fixture::sky()),
                ("fixture/conversion.flag", zone_fixture::conversion_flags()),
            ] {
                client.file(file, bytes);
            }
            convert(&client)
        };
        // The effect is the stock object 1's; with object 0 left out, that object is the zone's object 0.
        let (package, report) = run(zone_fixture::later_cell_placement_empty_first());
        let zone = Zone::from_slice(
            &package
                .asset(&"zones/sample.cszone".parse().unwrap())
                .unwrap_or_else(|| panic!("{:?}", report.errors))
                .bytes,
        )
        .unwrap();
        assert_eq!(zone.objects.len(), 1);
        assert_eq!(zone.objects[0].event_id, 15);
        assert_eq!(
            zone.object_effects
                .iter()
                .map(|effect| effect.object)
                .collect::<Vec<_>>(),
            [0]
        );
        // Q-2311: the effect of an object left out goes with it.
        let (package, report) = run(zone_fixture::later_cell_placement());
        let zone = Zone::from_slice(
            &package
                .asset(&"zones/sample.cszone".parse().unwrap())
                .unwrap_or_else(|| panic!("{:?}", report.errors))
                .bytes,
        )
        .unwrap();
        assert_eq!(zone.objects.len(), 1);
        assert!(zone.object_effects.is_empty());
        assert!(
            report.warnings.iter().any(|warning| warning.file == "fixture/sample.opdsub"
                && warning.reason
                    == "Q-2311: placed object 1 is left out, and so is its object effect \"fixture/flame.fxb\""),
            "{:?}",
            report.warnings
        );
    }

    /// 51d §3.5 (Q-2303): a 26xx placement's type 4 cell converts as an ordinary cell, counted once for the file; its
    /// object whose shape draws and blocks nothing is left out, named by index, and the rest converts. A standalone
    /// shape file like that is left out with a warning when nothing refers to it, and fails when something does.
    #[test]
    fn q_2303_type_4_cells_and_shapes_that_draw_nothing() {
        let placement = zone_fixture::later_cell_placement();
        let empty_shape = {
            let placed = ko_formats::zones::ObjectPlacement::from_slice(&placement).unwrap();
            assert!(placed.objects[1].shape.parts.is_empty());
            placement[placed.objects[1].shape_bytes.clone()].to_vec()
        };
        let client = Client::new();
        for (file, bytes) in [
            ("data/Zones.tbl", zone_table(&[(21, "sample", "")])),
            ("fixture/sample.gtd", zone_fixture::conversion_terrain()),
            ("fixture/sample.opd", placement),
            ("fixture/sample.opdext", zone_fixture::conversion_extra_typed(4)),
            ("fixture/sample.n3sky", zone_fixture::sky()),
            ("fixture/conversion.flag", zone_fixture::conversion_flags()),
            ("object/unplaced.n3shape", empty_shape.clone()),
            // A file the converter opens by a fixed name: something refers to it.
            ("misc/itembox.n3shape", empty_shape),
        ] {
            client.file(file, bytes);
        }
        // As with `--all`: a file nothing refers to is read too.
        let options = crate::report::RunOptions {
            all: true,
            ..Default::default()
        };
        let (package, report) = crate::test_support::convert_with(&client, options);
        let warnings = |file: &str| -> Vec<&str> {
            report
                .warnings
                .iter()
                .filter(|warning| warning.file == file && warning.reason.contains("Q-2303"))
                .map(|warning| warning.reason.as_str())
                .collect()
        };
        assert_eq!(
            warnings("fixture/sample.opd"),
            [
                "Q-2303: 1 cells of type 4 convert as ordinary cells, its meaning unknown",
                "Q-2303: placed objects 1 have no drawable part and no collision or climb mesh and are left out",
            ]
        );
        let table: toml::Table = toml::from_slice(
            &package
                .asset(&"tables/zones.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let zone = table["row"][0]["zone"].as_str().unwrap();
        let zone = Zone::from_slice(&package.asset(&zone.parse().unwrap()).unwrap().bytes).unwrap();
        assert_eq!(zone.objects.len(), 1);
        assert_eq!(zone.objects[0].event_id, 15);
        assert!(
            zone.grid
                .cell_types
                .iter()
                .all(|kind| *kind == cs_formats::zone::CellType::Normal)
        );
        assert_eq!(
            warnings("object/unplaced.n3shape"),
            ["Q-2303, Q-2311: the shape has no drawable part, and nothing refers to it: left out"]
        );
        assert!(!package.ids().any(|id| id.as_str().contains("unplaced")));
        let failed: Vec<_> = report
            .errors
            .iter()
            .filter(|error| error.reason.contains("Q-2303"))
            .map(|error| error.file.as_str())
            .collect();
        assert_eq!(failed, ["misc/itembox.n3shape"]);
    }

    /// MAP-054, MAP-131, MAP-132, MAP-135, MAP-137 to MAP-140, MAP-142, MAP-143 and MAP-306: synthetic stock zone files
    /// through the stock readers and a whole conversion run in process; MAP-104, MAP-139 and MAP-140's T-CONV-03
    /// checks against the reference evaluator on the converted zone.
    #[test]
    fn map_104_131_to_143_map_306_synthetic_zone_rows_content_and_checks() {
        let placement = zone_fixture::placement(Layout::Current);
        let shape = {
            let placed = ko_formats::zones::ObjectPlacement::from_slice(&placement).unwrap();
            placement[placed.objects[0].shape_bytes.clone()].to_vec()
        };
        let client = Client::new();
        for (file, bytes) in [
            (
                "data/Zones.tbl",
                zone_table(&[
                    (0, "unused", ""),
                    (10, "sample", ""),
                    (30, "SaMpLe", ""),
                    (50, "other", ""),
                    (110, "sample", "fixture/sample.glo "),
                    (120, "sample", "fixture/point.glo "),
                    (480, "sample", ""),
                ]),
            ),
            ("data/Sound.tbl", zone_fixture::sound_table(&[5, 6, 8, 9])),
            ("fixture/sample.gtd", zone_fixture::conversion_terrain()),
            ("fixture/sample.opd", placement.clone()),
            ("fixture/sample.opdext", zone_fixture::conversion_extra()),
            ("fixture/sample.opdsub", zone_fixture::effects(Layout::Current)),
            ("fixture/flame.fxb", zone_fixture::empty_bundle()),
            ("fixture/sample.n3sky", zone_fixture::sky()),
            ("fixture/sample.glo", lights(2)),
            ("fixture/point.glo", lights(1)),
            ("fixture/sample.ens", zone_fixture::area_sounds(2)),
            ("snd/sample.wav", WAV.to_vec()),
            ("snd/song.wav", WAV.to_vec()),
            (
                "fixture/sample.evtsub",
                zone_fixture::event_areas(Layout::Current),
            ),
            ("fixture/conversion.flag", zone_fixture::conversion_flags()),
            ("fixture/minimap.dxt", zone_fixture::dxt()),
            ("misc/flag/fabric.dxt", zone_fixture::dxt()),
            ("misc/bird/sample_bird.lst", zone_fixture::BIRD_LIST.to_vec()),
            ("fixture/sample.brd", zone_fixture::BIRD.to_vec()),
            ("fixture/sample.n3shape", shape),
        ] {
            client.file(file, bytes);
        }
        let (package, report) = convert(&client);
        let warned = |reason: &str| report.warnings.iter().any(|warning| warning.reason == reason);
        let deviated = |requirement: &str, reason: &str| {
            report
                .deviations
                .iter()
                .any(|deviation| deviation.requirement == requirement && deviation.reason == reason)
        };

        // MAP-131: rows naming the same map-level files share one asset; a later row with a different set gets
        // `<check name>.<full id>`. MAP-132: check names compare ignoring case; a mismatch leaves the row out.
        let table: toml::Table = toml::from_slice(
            &package
                .asset(&"tables/zones.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let zones: Vec<_> = table["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["id"].as_integer().unwrap(), row["zone"].as_str().unwrap()))
            .collect();
        assert_eq!(
            zones,
            [
                (10, "zones/sample.cszone"),
                (30, "zones/sample.cszone"),
                (110, "zones/sample.110.cszone"),
                (120, "zones/sample.120.cszone"),
                (480, "zones/sample.cszone"),
            ]
        );
        assert!(warned(
            "zone row 50 omitted: placement or extra collision check name differs from the table"
        ));
        assert_eq!(report.zones.as_ref().unwrap().assets, 3);
        let zone = |id: &str| Zone::from_slice(&package.asset(&id.parse().unwrap()).unwrap().bytes).unwrap();
        let sample = zone("zones/sample.cszone");

        // MAP-054: the shape's five trailing placement integers travel with the zone object, not the shape asset.
        let object = sample
            .objects
            .iter()
            .find(|object| object.event_id == 15)
            .unwrap();
        assert_eq!(
            (
                object.nation,
                object.event_kind,
                object.link_id,
                object.link_state
            ),
            (0, 1, 23, 1)
        );

        // MAP-135: the object effect, offset by MAP-010, scale ≤ 0 → 1, rotation by the Z mirror only.
        assert_eq!(sample.object_effects.len(), 1);
        let effect = &sample.object_effects[0];
        assert_eq!(
            (effect.object, effect.effect.as_str()),
            (1, "fixture/flame.cseffect")
        );
        assert_eq!(effect.offset, [1.0, 3.0, -2.0]);
        assert_eq!(effect.scale, 1.0);
        assert_eq!(effect.rotation, [-0.5, -0.5, 0.5, 0.5]);

        // MAP-137: sound sets in row order relative to `Snd\`, missing names empty, intervals as stored, version-2
        // music; the area scaled by 4 and mirrored.
        assert_eq!(sample.sound_sets[0].loops[0].interval, 0.5);
        assert_eq!(
            sample.sound_sets[0].loops[0].sound.as_deref(),
            Some("snd/sample.opus")
        );
        assert!(sample.sound_sets[0].points[0].sound.is_none());
        assert_eq!(sample.sound_sets[0].music.as_deref(), Some("snd/song.opus"));
        assert_eq!(sample.sound_areas.len(), 1);
        assert_eq!(sample.sound_areas[0].rect.min, [8.0, -31.0]);
        assert_eq!(sample.sound_areas[0].rect.max, [24.0, -11.0]);

        // MAP-138: a point light keeps its values at the mirrored transform position; another kind is dropped.
        assert!(zone("zones/sample.110.cszone").lights.is_empty());
        assert!(warned("light 0 omitted because it is not a point light"));
        let point = zone("zones/sample.120.cszone");
        assert_eq!(point.lights.len(), 1);
        let light = &point.lights[0];
        assert_eq!(light.position, [1.0, 2.0, -3.0]);
        assert_eq!(light.diffuse, [0.5; 4]);
        assert_eq!(light.range, 8.0);
        assert_eq!(light.attenuation, [0.0, 1.0, 0.25]);

        // MAP-139: cloth types 0, 1 and 2, the negated amplitude, the fixed size and the emblem slots.
        let flags: Vec<_> = sample
            .flags
            .iter()
            .map(|flag| {
                (
                    flag.divisions,
                    flag.speed,
                    flag.amplitude,
                    flag.is_static,
                    flag.emblem_slot,
                )
            })
            .collect();
        assert_eq!(
            flags,
            [
                (6, 0.02, -0.5, false, 1),
                (12, 0.034, -0.5, false, 2),
                (1, 0.0, -0.0, true, 3),
            ]
        );
        for flag in &sample.flags {
            assert_eq!(flag.position, [2.0, 4.0, -6.0]);
            assert_eq!(flag.rotation, [0.0, -0.6, 0.0, 0.8]);
            assert_eq!(flag.texture.as_deref(), Some("misc/flag/fabric.ktx2"));
            assert_eq!(
                (flag.width, flag.height, flag.last_column_inset),
                (3.31, 1.82, 0.005)
            );
        }

        // MAP-140: the bird's shape and mirrored pivot, its speed negated and no heading offset.
        assert_eq!(sample.birds.len(), 1);
        let bird = &sample.birds[0];
        assert_eq!(bird.shape, "fixture/sample.shape.glb");
        assert_eq!(bird.pivot, [1.0, 2.0, -3.0]);
        assert_eq!((bird.radius, bird.radius_y), (4.0, 5.0));
        assert_eq!(bird.speed, -6.0);
        assert_eq!(bird.heading_offset, 0.0);

        // MAP-142: the event cells are not converted. MAP-143: zone 480's arena exit is reported.
        assert!(deviated("MAP-142", "event cells are unused and omitted"));
        assert!(!package.ids().any(|id| id.as_str().ends_with(".gev")));
        assert!(deviated(
            "MAP-143",
            "arena party exit on leaving all areas is deferred"
        ));

        // MAP-306: the fixed 30 frames/s step-up.
        let groups = super::table::VALUE_GROUPS;
        let files: Vec<_> = groups
            .iter()
            .map(|group| {
                let file = format!("profile/{group}.toml");
                let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
                (file, bytes)
            })
            .collect();
        let profile = crate::profile::load_written(groups, &files);
        assert_eq!(
            profile.get("collision.step_up"),
            Some(&cs_profile::ProfileValue::Str("0.5".into()))
        );

        // MAP-104: highest surface, ground height, movement probes and camera segments equal the reference
        // evaluator's stock queries at the mirrored points. MAP-139 and MAP-140: the cloth and the flight path.
        let placement = ko_formats::zones::ObjectPlacement::from_slice(&placement).unwrap();
        let extra = ko_formats::zones::ExtraCollision::from_slice(&zone_fixture::conversion_extra()).unwrap();
        let terrain = ko_formats::terrain::gtd::read(&zone_fixture::conversion_terrain())
            .unwrap()
            .data
            .unwrap();
        let numeric = zone_numeric::collision(&sample, &placement, Some(&extra), &terrain, &profile);
        assert!(numeric.high_hits > 0);
        assert!(numeric.arrival_corrections > 0);
        assert_eq!(numeric.mismatches(), 0);
        assert_eq!(numeric.arrival_position_differences, 0);
        let stock = ko_formats::zones::Flags::from_slice(&zone_fixture::conversion_flags()).unwrap();
        for (flag, stock) in sample.flags.iter().zip(&stock.flags) {
            assert_eq!(zone_numeric::cloth(flag, stock), 0);
        }
        let stock = ko_formats::zones::Bird::from_slice(zone_fixture::BIRD).unwrap();
        assert_eq!(zone_numeric::flight(bird, &stock), 0);
    }
}
