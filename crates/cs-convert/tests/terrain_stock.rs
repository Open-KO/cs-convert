use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::Path,
};

use cs_convert::index::ClientIndex;
use ko_formats::{
    terrain::{self, gtd, tct, tlt, water},
    textures::dxt::{self, Format, Record},
};

#[test]
fn terrain_stock_t_conv_02_matches_51c_inventory() {
    let Some(root) = std::env::var_os("CS_KO_CLIENT_DIR") else {
        writeln!(
            io::stdout().lock(),
            "SKIPPED terrain_stock_t_conv_02 (CS_KO_CLIENT_DIR unset)"
        )
        .unwrap();
        return;
    };
    let index = ClientIndex::build(Path::new(&root)).unwrap();
    let mut counts = Counts::default();
    let mut differences = Differences::default();
    let mut patch_grids = BTreeMap::new();
    let mut legacy = Vec::new();
    for file in index.files() {
        let key = file.key();
        let Some(stem) = zone_file(key, ".gtd") else {
            continue;
        };
        let side = match gtd::read(&read(&index, key)) {
            Ok(gtd::Terrain {
                name,
                version,
                data: Some(data),
            }) => {
                counts.current += 1;
                differences.check(version == 0, "GTD version", key, version);
                for (section, name) in [
                    ("GTD", &name),
                    ("river", &data.rivers.name),
                    ("pond", &data.ponds.name),
                ] {
                    differences.check(
                        name.eq_ignore_ascii_case(stem),
                        "zone name differs from file stem",
                        key,
                        section,
                    );
                }
                verify_terrain(&data, &index, &mut counts, &mut differences, key);
                data.samples_per_side
            }
            Err(terrain::Error::OldLayout {
                version,
                samples_per_side,
            }) => {
                counts.old[version as usize - 1] += 1;
                counts.legacy_samples += samples_per_side * samples_per_side;
                legacy.push(stem);
                samples_per_side
            }
            other => {
                differences.check(false, "GTD read", key, other.map(|_| "empty terrain"));
                continue;
            }
        };
        *counts.sides.entry(side).or_default() += 1;
        patch_grids.insert(stem, (side - 1) / terrain::TILES_PER_PATCH);
    }
    for file in index.files() {
        let key = file.key();
        if let Some(stem) = zone_file(key, ".tct") {
            counts.colour_files += 1;
            let bytes = read(&index, key);
            let Some(&side) = patch_grids.get(stem) else {
                differences.check(false, "TCT has no terrain grid", key, ());
                continue;
            };
            match tct::read_for_terrain(&bytes, side) {
                Ok(colour) => {
                    counts.colour_records += colour.records.len();
                    for (i, record) in colour.records.iter().enumerate() {
                        let good = texture(record, Format::A1R5G5B5, 128, |pixel| pixel & 0x8000 != 0);
                        differences.check(good, "TCT record shape or alpha", key, i);
                    }
                }
                Err(error) => differences.check(false, "TCT read", key, error),
            }
        }
        if let Some(stem) = zone_file(key, ".tlt") {
            counts.light_files += 1;
            let bytes = read(&index, key);
            let Some(&side) = patch_grids.get(stem) else {
                differences.check(false, "TLT has no terrain grid", key, ());
                continue;
            };
            match tlt::read_for_terrain(&bytes, side) {
                Ok(light) => {
                    differences.check(light.version == 0, "TLT version", key, light.version);
                    counts.max_blocks = counts.max_blocks.max(light.blocks.len());
                    if light.blocks.is_empty() {
                        counts.no_blocks += 1;
                        counts.empty_legacy_light_maps += usize::from(legacy.contains(&stem));
                    }
                    for block in &light.blocks {
                        counts.block_sizes[block.entries.len() - 1] += 1;
                        for entry in &block.entries {
                            let location = (block.patch_index, entry.sub_x, entry.sub_z);
                            differences.check(
                                texture_layout(&entry.texture, Format::A4R4G4B4, 32),
                                "TLT texture layout",
                                key,
                                location,
                            );
                            for (level_index, level) in entry.texture.levels.iter().enumerate() {
                                let mut nonblack = 0;
                                let mut high_alpha = 0;
                                let mut max_alpha = 0;
                                for &pixel in level.bytes.as_chunks::<2>().0 {
                                    let pixel = u16::from_le_bytes(pixel);
                                    let alpha = pixel >> 12;
                                    nonblack += usize::from(pixel & 0x0fff != 0);
                                    high_alpha += usize::from(alpha > 7);
                                    max_alpha = max_alpha.max(alpha);
                                }
                                differences.observe(
                                    nonblack == 0,
                                    "TLT mip level with nonblack RGB",
                                    key,
                                    (location, level_index, nonblack),
                                );
                                differences.observe(
                                    high_alpha == 0,
                                    "TLT mip level with alpha above 7",
                                    key,
                                    (location, level_index, high_alpha, max_alpha),
                                );
                                counts.light_nonblack_texels += nonblack;
                                counts.light_high_alpha_texels += high_alpha;
                                counts.light_max_alpha = counts.light_max_alpha.max(max_alpha);
                            }
                        }
                    }
                }
                Err(error) => differences.check(false, "TLT read", key, error),
            }
        }
        if key.starts_with("dtex/") && key.ends_with(".gtt") {
            counts.group_files += 1;
            let bytes = read(&index, key);
            match dxt::read_group(bytes.as_slice(), bytes.len() as u64) {
                Ok(records) => {
                    counts.group_records += records.len();
                    for (i, record) in records.iter().enumerate() {
                        let good = record.format == Format::Dxt1
                            && record.has_mips
                            && !record.has_unknown_signature()
                            && record
                                .levels
                                .first()
                                .is_some_and(|level| level.layout.width == 128 && level.layout.height == 128)
                            && record
                                .levels
                                .iter()
                                .all(|level| level.bytes.as_chunks::<8>().0.iter().all(opaque_bc1));
                        differences.check(good, "GTT record shape or opacity", key, i);
                    }
                }
                Err(error) => differences.check(false, "GTT read", key, error),
            }
        }
    }
    counts.check(&mut differences);
    println!("51c inventory {counts:?}");
    if !differences.observations.0.is_empty() {
        println!(
            "51c observational differences (see §§2 and 11)\n{}",
            differences.observations
        );
    }
    assert!(
        differences.failures.0.is_empty(),
        "51c verification failures\n{}",
        differences.failures
    );
}

fn zone_file<'a>(key: &'a str, suffix: &str) -> Option<&'a str> {
    key.strip_prefix("zones/")?
        .strip_suffix(suffix)
        .filter(|name| !name.contains('/'))
}

fn read(index: &ClientIndex, key: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    index
        .open(key)
        .unwrap()
        .take(terrain::MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[derive(Default)]
struct Differences {
    failures: Discrepancies,
    observations: Discrepancies,
}

impl Differences {
    fn check(&mut self, ok: bool, field: &'static str, file: &str, actual: impl std::fmt::Debug) {
        self.failures.add(ok, field, file, actual);
    }

    fn observe(&mut self, ok: bool, field: &'static str, file: &str, actual: impl std::fmt::Debug) {
        self.observations.add(ok, field, file, actual);
    }
}

#[derive(Default)]
struct Discrepancies(BTreeMap<&'static str, (usize, String)>);

impl Discrepancies {
    fn add(&mut self, ok: bool, field: &'static str, file: &str, actual: impl std::fmt::Debug) {
        if !ok {
            let entry = self
                .0
                .entry(field)
                .or_insert_with(|| (0, format!("{file} {actual:?}")));
            entry.0 += 1;
        }
    }
}

impl std::fmt::Display for Discrepancies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (field, (count, first)) in &self.0 {
            writeln!(f, "{field}: {count} difference(s), first {first}")?;
        }
        Ok(())
    }
}

// Expected totals below are from 51c §§2 and 11.
#[derive(Debug, Default)]
struct Counts {
    current: usize,
    old: [usize; 2],
    sides: BTreeMap<usize, usize>,
    colour_files: usize,
    colour_records: usize,
    light_files: usize,
    max_blocks: usize,
    no_blocks: usize,
    empty_legacy_light_maps: usize,
    light_nonblack_texels: usize,
    light_high_alpha_texels: usize,
    light_max_alpha: u16,
    block_sizes: [usize; 4],
    group_files: usize,
    group_records: usize,
    source_names: usize,
    missing_sources: usize,
    max_sources: usize,
    max_tiles: usize,
    no_tiles: usize,
    samples: usize,
    legacy_samples: usize,
    layer1_none: usize,
    layer2_some: usize,
    layer2_only: usize,
    orientation1_zero: usize,
    bit31: usize,
    files_with_bit31: usize,
    heights: Option<(f32, f32)>,
    rivers: usize,
    files_with_rivers: usize,
    river_triangles: usize,
    ponds: usize,
    files_with_ponds: usize,
    pond_triangles: usize,
    pond_folded: usize,
    ponds_at_zero_wave: usize,
}

impl Counts {
    fn check(&self, differences: &mut Differences) {
        macro_rules! compare {
            ($method:ident; $($field:ident => $expected:expr),+ $(,)?) => {$(
                differences.$method(self.$field == $expected, stringify!($field),
                    "aggregate (actual, expected)", (&self.$field, $expected));
            )+};
        }
        compare!(
            check; current => 27, old => [4, 2],
            sides => BTreeMap::from([(33, 1), (65, 10), (129, 3), (257, 13), (513, 6)]),
            colour_files => 33, light_files => 33, max_blocks => 1512,
            block_sizes => [2658, 3512, 2103, 3714],
            group_files => 356, group_records => 2848,
            missing_sources => 1, max_sources => 134,
            no_tiles => 2, layer2_only => 3, pond_folded => 12,
        );
        let total_samples = self.samples + self.legacy_samples;
        differences.check(
            total_samples == 2_530_913,
            "sample count including legacy headers",
            "aggregate (actual, expected)",
            (total_samples, 2_530_913),
        );
        // Surface comparisons for the prose figures, which have no current-layout breakdown.
        // The old bodies are deliberately refused, so their contributions cannot be checked.
        compare!(
            observe; source_names => 1448, max_tiles => 492, layer1_none => 42_945,
            layer2_some => 710_703, bit31 => 6605, files_with_bit31 => 8,
            rivers => 35, files_with_rivers => 15, river_triangles => 5646,
            ponds => 75, files_with_ponds => 21, pond_triangles => 18_214, ponds_at_zero_wave => 55,
        );
        differences.observe(
            self.no_blocks == 2,
            "empty light maps across both layouts",
            "aggregate (actual, expected)",
            (self.no_blocks, 2),
        );
        let rate = 100.0 * self.orientation1_zero as f64 / self.samples as f64;
        differences.observe(
            rate.round() == 76.0,
            "layer 1 orientation zero",
            "aggregate percent (actual, expected)",
            (rate, 76),
        );
        let heights = self
            .heights
            .map(|(min, max)| ((min * 10.0).round(), (max * 10.0).round()));
        differences.observe(
            heights == Some((-1111.0, 4834.0)),
            "height range",
            "aggregate decimetres (actual, expected)",
            (heights, (-1111, 4834)),
        );
    }
}

fn verify_terrain(
    data: &gtd::TerrainData,
    index: &ClientIndex,
    counts: &mut Counts,
    differences: &mut Differences,
    key: &str,
) {
    let n = data.samples_per_side;
    let p = data.patches_per_side();
    let mut file_bit31 = false;
    counts.max_tiles = counts.max_tiles.max(data.tile_count);
    counts.no_tiles += usize::from(data.tile_count == 0);
    counts.max_sources = counts.max_sources.max(data.source_names.len());
    counts.source_names += data.source_names.len();
    for (i, path) in data.source_names.iter().enumerate() {
        let normalized = path.replace('\\', "/").to_ascii_lowercase();
        differences.check(
            normalized.starts_with("dtex/") && normalized.ends_with(".gtt"),
            "tile source kind",
            key,
            i,
        );
        counts.missing_sources += usize::from(index.lookup(path).is_none());
    }
    for (i, tile) in data.tile_refs.iter().enumerate() {
        differences.check(tile.record < 8, "tile source record range", key, (i, tile.record));
    }
    for (i, sample) in data.samples.iter().enumerate() {
        counts.samples += 1;
        let (min, max) = counts.heights.unwrap_or((sample.height, sample.height));
        counts.heights = Some((min.min(sample.height), max.max(sample.height)));
        let [layer1, layer2] = sample.tiles();
        let [orientation1, orientation2] = sample.orientations();
        counts.layer1_none += usize::from(layer1 == gtd::NO_TILE);
        counts.layer2_some += usize::from(layer2 != gtd::NO_TILE);
        counts.layer2_only += usize::from(layer1 == gtd::NO_TILE && layer2 != gtd::NO_TILE);
        counts.orientation1_zero += usize::from(orientation1 == 0);
        let bit31 = sample.tile_bits >> 31 != 0;
        counts.bit31 += usize::from(bit31);
        file_bit31 |= bit31;
        differences.check(sample.full_flag(), "sample full flag", key, i);
        differences.check(
            orientation1 < 8 && orientation2 < 8,
            "sample orientations",
            key,
            (i, orientation1, orientation2),
        );
        differences.observe(
            !bit31 || layer2 == gtd::NO_TILE,
            "sample unused bit set with second layer",
            key,
            i,
        );
        differences.check(
            [layer1, layer2]
                .into_iter()
                .all(|tile| tile == gtd::NO_TILE || usize::from(tile) < data.tile_count),
            "sample tile reference",
            key,
            (i, layer1, layer2),
        );
    }
    counts.files_with_bit31 += usize::from(file_bit31);
    for (i, bound) in data.patch_bounds.iter().enumerate() {
        let (px, pz) = (i / p * 8, i % p * 8);
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for x in px..=px + 8 {
            for z in pz..=pz + 8 {
                let height = data.samples[x * n + z].height;
                min = min.min(height);
                max = max.max(height);
            }
        }
        let middle = (min + max) * 0.5;
        let radius = (512.0 + ((max - min) * 0.5).powi(2)).sqrt();
        differences.check(
            bound.middle_height == middle,
            "patch middle",
            key,
            (i, bound.middle_height, middle),
        );
        differences.check(
            (bound.radius - radius).abs() <= 0.001,
            "patch radius",
            key,
            (i, bound.radius, radius),
        );
    }
    differences.check(
        data.grass_mask.iter().all(|&byte| byte == 0),
        "grass mask",
        key,
        (),
    );
    differences.check(
        data.grass_list_name.eq_ignore_ascii_case(&data.rivers.name),
        "grass list name",
        key,
        (),
    );
    differences.check(
        data.embedded_light_maps.is_empty(),
        "embedded light-map count",
        key,
        data.embedded_light_maps.len(),
    );
    differences.check(
        data.rivers.version == 0 && data.ponds.version == 0,
        "water section versions",
        key,
        (data.rivers.version, data.ponds.version),
    );
    verify_water(&data.rivers, &data.ponds, counts, differences, key);
}

fn verify_water(
    rivers: &water::RiverSection,
    ponds: &water::PondSection,
    counts: &mut Counts,
    differences: &mut Differences,
    key: &str,
) {
    counts.rivers += rivers.bodies.len();
    counts.files_with_rivers += usize::from(!rivers.bodies.is_empty());
    for (j, river) in rivers.bodies.iter().enumerate() {
        for (i, v) in river.vertices.iter().enumerate() {
            let alpha = if matches!(i % 4, 0 | 3) { 0x30 } else { 0xff };
            differences.check(v.normal == [0.0, 1.0, 0.0], "river normal", key, (j, i));
            differences.check(v.uv1 == v.uv0, "river UV sets differ", key, (j, i));
            differences.observe(
                v.colour == 0x00ff_ffff | (alpha << 24),
                "river vertex colour or bank alpha",
                key,
                (j, i, v.colour),
            );
            differences.observe(
                v.uv0 == [(i % 4) as f32, (i / 4) as f32],
                "river UV grid position",
                key,
                (j, i, v.uv0),
            );
        }
        for (i, tri) in river.triangles().enumerate() {
            counts.river_triangles += 1;
            differences.check(clockwise(&river.vertices, tri), "river winding", key, (j, i));
        }
    }
    counts.ponds += ponds.bodies.len();
    counts.files_with_ponds += usize::from(!ponds.bodies.is_empty());
    for (j, pond) in ponds.bodies.iter().enumerate() {
        let Some(pond) = pond else {
            differences.check(false, "empty pond", key, j);
            continue;
        };
        differences.check(
            (4..=20).contains(&pond.row_width),
            "pond width",
            key,
            (j, pond.row_width),
        );
        differences.check(
            pond.wave_height == 0.0 || (0.1..=3.0).contains(&pond.wave_height),
            "pond wave height",
            key,
            (j, pond.wave_height),
        );
        counts.ponds_at_zero_wave += usize::from(pond.wave_height == 0.0);
        let first = pond.vertices[0];
        for (i, v) in pond.vertices.iter().enumerate() {
            differences.check(
                v.colour == first.colour
                    && v.colour & 0x00ff_ffff == 0x00ff_ffff
                    && (0x55..=0xcc).contains(&(v.colour >> 24))
                    && v.normal == [0.0, 1.0, 0.0]
                    && v.position[1] == first.position[1]
                    && v.uv1 == v.uv0,
                "pond vertex colour, normal, height or UV",
                key,
                (j, i),
            );
        }
        for tri in pond.triangles() {
            counts.pond_triangles += 1;
            counts.pond_folded += usize::from(!clockwise(&pond.vertices, tri));
        }
    }
}

fn clockwise(vertices: &[water::Vertex], tri: [usize; 3]) -> bool {
    let [a, b, c] = tri.map(|i| vertices[i].position);
    (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]) > 0.0
}

fn texture(record: &Record, format: Format, side: u32, valid_pixel: impl Fn(u16) -> bool) -> bool {
    texture_layout(record, format, side)
        && record.levels.iter().all(|level| {
            level
                .bytes
                .as_chunks::<2>()
                .0
                .iter()
                .all(|&pixel| valid_pixel(u16::from_le_bytes(pixel)))
        })
}

fn texture_layout(record: &Record, format: Format, side: u32) -> bool {
    record.format == format
        && record.has_mips
        && !record.has_unknown_signature()
        && record
            .levels
            .first()
            .is_some_and(|level| level.layout.width == side && level.layout.height == side)
}

fn opaque_bc1(block: &[u8; 8]) -> bool {
    let first = u16::from_le_bytes([block[0], block[1]]);
    let second = u16::from_le_bytes([block[2], block[3]]);
    first > second
        || block[4..].iter().all(|selectors| {
            let both_bits = selectors & (selectors >> 1);
            both_bits & 0x55 == 0
        })
}
