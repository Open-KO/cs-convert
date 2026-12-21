//! Current-layout terrain (.gtd), including its embedded water sections.

use super::{
    Error, MAX_PATCHES_PER_SIDE, TILES_PER_PATCH,
    binary::Fields,
    water::{self, PondSection, RiverSection},
};
use crate::{text::decode_cp949, textures::dxt};

pub const NO_TILE: u16 = 1023;
const NAME_KEY: [u16; 3] = [0x0816, 0x6081, 0x1608];

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub height: f32,
    pub tile_bits: u32,
}

impl Sample {
    pub fn full_flag(self) -> bool {
        self.tile_bits & 1 != 0
    }

    pub fn orientations(self) -> [u8; 2] {
        [
            ((self.tile_bits >> 1) & 31) as u8,
            ((self.tile_bits >> 6) & 31) as u8,
        ]
    }

    pub fn tiles(self) -> [u16; 2] {
        [
            ((self.tile_bits >> 11) & u32::from(NO_TILE)) as u16,
            ((self.tile_bits >> 21) & u32::from(NO_TILE)) as u16,
        ]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PatchBound {
    pub middle_height: f32,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TileRef {
    pub source: usize,
    pub record: usize,
}

#[derive(Debug)]
pub struct EmbeddedLightMap {
    pub coordinates: [i16; 2],
    pub texture: dxt::Record,
}

#[derive(Debug)]
pub struct TerrainData {
    pub samples_per_side: usize,
    /// Sample and patch arrays are x-outer, z-inner.
    pub samples: Vec<Sample>,
    pub patch_bounds: Vec<PatchBound>,
    pub grass_mask: Vec<u8>,
    pub grass_list_name: String,
    pub tile_count: usize,
    pub source_names: Vec<String>,
    pub tile_refs: Vec<TileRef>,
    pub embedded_light_maps: Vec<EmbeddedLightMap>,
    pub rivers: RiverSection,
    pub ponds: PondSection,
}

impl TerrainData {
    pub fn patches_per_side(&self) -> usize {
        self.samples_per_side.saturating_sub(1) / TILES_PER_PATCH
    }
}

#[derive(Debug)]
pub struct Terrain {
    pub name: String,
    pub version: i32,
    /// A negative version ends the record after the header.
    pub data: Option<TerrainData>,
}

/// Read one current-layout GTD. Recognise the old header and refuse its body.
pub fn read(bytes: &[u8]) -> Result<Terrain, Error> {
    let mut fields = Fields::new(bytes)?;
    if let Some((version, samples_per_side)) = old_header(bytes) {
        return Err(Error::OldLayout {
            version,
            samples_per_side,
        });
    }
    let name = fields.encrypted_name(NAME_KEY, "terrain name")?;
    let version = fields.i32("terrain version")?;
    let data = if version >= 0 {
        Some(read_data(&mut fields)?)
    } else {
        None
    };
    fields.finish("terrain")?;
    Ok(Terrain { name, version, data })
}

/// Read one old-layout GTD (51c §2.6): an `i32` version (1 or 2) and a plain name, then the current layout's body
/// whose river and pond sections have no name and no version, and whose version 1 ponds have no wave height. The
/// water sections read with empty names and version 0.
pub fn read_old(bytes: &[u8]) -> Result<Terrain, Error> {
    let mut fields = Fields::new(bytes)?;
    let version = fields.i32("old terrain version")?;
    if !matches!(version, 1 | 2) {
        return Err(fields.invalid("old terrain version", "expected 1 or 2"));
    }
    let len = fields.count("old terrain name length")?;
    if len == 0 || len > 260 {
        return Err(fields.invalid("old terrain name length", "expected 1 to 260"));
    }
    let name = fields.take(len, "old terrain name")?;
    let name = decode_cp949(name.strip_suffix(&[0]).unwrap_or(name))
        .map_err(|_| fields.invalid("old terrain name", "not CP949 text"))?
        .into_owned();
    let data = read_body(&mut fields, Water::Old { version })?;
    fields.finish("old terrain")?;
    Ok(Terrain {
        name,
        version,
        data: Some(data),
    })
}

/// Read one headerless old-layout GTD: 51c §2.6's version 1 file without its version and name, as the 1.097 client
/// ships its terrain (`samples_per_side` first). It reads with an empty name as version 1.
pub fn read_headerless(bytes: &[u8]) -> Result<Terrain, Error> {
    let mut fields = Fields::new(bytes)?;
    let version = 1;
    let data = read_body(&mut fields, Water::Headerless)?;
    fields.finish("headerless terrain")?;
    Ok(Terrain {
        name: String::new(),
        version,
        data: Some(data),
    })
}

/// How a terrain's water sections are stored.
#[derive(Clone, Copy)]
enum Water {
    Current,
    /// 51c §2.6: no section names or versions; version 1 ponds have no wave height.
    Old {
        version: i32,
    },
    /// 51c §2.6's headerless form (1.097): the version 1 sections, its ponds also in the scale form (Q-2118).
    Headerless,
}

fn grid_size(side: usize) -> Option<usize> {
    let tiles = side.checked_sub(1)?;
    let patches = tiles / TILES_PER_PATCH;
    (tiles.is_multiple_of(TILES_PER_PATCH) && patches <= MAX_PATCHES_PER_SIDE).then_some(patches)
}

fn old_header(bytes: &[u8]) -> Option<(i32, usize)> {
    let mut fields = Fields::at(bytes, 0);
    let version = fields.i32("old terrain version").ok()?;
    if !matches!(version, 1 | 2) {
        return None;
    }
    let len = fields.count("old terrain name length").ok()?;
    if len == 0 || len > 260 {
        return None;
    }
    let name = fields.take(len, "old terrain name").ok()?;
    let plain = decode_cp949(name.strip_suffix(&[0]).unwrap_or(name)).ok()?;
    if plain.is_empty() || plain.chars().any(char::is_control) {
        return None;
    }
    let side = fields.count("old terrain samples").ok()?;
    let patches = grid_size(side)?;
    let minimum = side * side * 9 + patches * patches * 8 + 260 + 16;
    (fields.remaining() >= minimum).then_some((version, side))
}

fn read_data(fields: &mut Fields<'_>) -> Result<TerrainData, Error> {
    read_body(fields, Water::Current)
}

fn read_body(fields: &mut Fields<'_>, water: Water) -> Result<TerrainData, Error> {
    let samples_per_side = fields.count("samples per side")?;
    let patches = grid_size(samples_per_side)
        .ok_or_else(|| fields.invalid("samples per side", "expected 8k + 1 within grid limit"))?;
    let sample_count = samples_per_side * samples_per_side;
    let patch_count = patches * patches;
    let grid_bytes = sample_count * 9 + patch_count * 8 + 260;
    fields.ensure_items(grid_bytes, 1, "terrain grid")?;
    let mut samples = Vec::with_capacity(sample_count);
    for _ in 0..sample_count {
        samples.push(Sample {
            height: fields.floats::<1>("sample height")?[0],
            tile_bits: fields.u32("sample tile bits")?,
        });
    }
    let mut patch_bounds = Vec::with_capacity(patch_count);
    for _ in 0..patch_count {
        let [middle_height, radius] = fields.floats("patch bound")?;
        patch_bounds.push(PatchBound {
            middle_height,
            radius,
        });
    }
    let grass_mask = fields.take(sample_count, "grass mask")?.to_vec();
    let grass_list_name = fields.fixed_name(260, "grass list name")?;
    let tile_count = fields.count("tile count")?;
    if tile_count > usize::from(NO_TILE) {
        return Err(fields.invalid("tile count", "exceeds tile index range"));
    }
    let source_count = if tile_count == 0 {
        0
    } else {
        fields.count("tile source count")?
    };
    let (source_names, tile_refs) = tile_table(fields, tile_count, source_count)?;
    let count = fields.count("embedded light-map count")?;
    if count > 16_384 {
        return Err(fields.invalid("embedded light-map count", "reader texture limit exceeded"));
    }
    fields.ensure_items(count, 24, "embedded light maps")?;
    let mut embedded_light_maps = Vec::new();
    for _ in 0..count {
        embedded_light_maps.push(EmbeddedLightMap {
            coordinates: [
                fields.i16("embedded light-map x")?,
                fields.i16("embedded light-map z")?,
            ],
            texture: fields.texture()?,
        });
    }
    let (rivers, ponds) = match water {
        Water::Current => (water::rivers(fields)?, water::ponds(fields)?),
        Water::Old { version } => (
            water::old_rivers(fields)?,
            water::old_ponds(fields, version >= 2)?,
        ),
        Water::Headerless => (water::old_rivers(fields)?, water::headerless_ponds(fields)?),
    };
    Ok(TerrainData {
        samples_per_side,
        samples,
        patch_bounds,
        grass_mask,
        grass_list_name,
        tile_count,
        source_names,
        tile_refs,
        embedded_light_maps,
        rivers,
        ponds,
    })
}

fn tile_table(
    fields: &mut Fields<'_>,
    tile_count: usize,
    source_count: usize,
) -> Result<(Vec<String>, Vec<TileRef>), Error> {
    if source_count == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    fields.ensure_items(source_count, 260, "tile source names")?;
    fields.ensure_items(source_count * 260 + tile_count * 4, 1, "tile table")?;
    let mut sources = Vec::with_capacity(source_count);
    for _ in 0..source_count {
        sources.push(fields.fixed_name(260, "tile source path")?);
    }
    let mut tiles = Vec::with_capacity(tile_count);
    for _ in 0..tile_count {
        let source = usize::try_from(fields.i16("tile source index")?)
            .ok()
            .filter(|&index| index < source_count)
            .ok_or_else(|| fields.invalid("tile source index", "outside source table"))?;
        let record = usize::try_from(fields.i16("tile source record")?)
            .map_err(|_| fields.invalid("tile source record", "negative record index"))?;
        tiles.push(TileRef { source, record });
    }
    Ok((sources, tiles))
}
