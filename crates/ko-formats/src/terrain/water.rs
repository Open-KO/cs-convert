//! GTD river and pond sections (51c §2.4).

use super::{Error, binary::Fields};

const RIVER_KEY: [u16; 3] = [0x1608, 0x0816, 0x6081];
const POND_KEY: [u16; 3] = [0x6081, 0x1608, 0x0816];
const VERTEX_BYTES: usize = 44;
const MAX_BODIES: usize = 65_536;
/// A version 1 water section (2613-era) stores this many `f32` after each body's second texture name.
const WATER_PARAMETERS: usize = 20;

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub colour: u32,
    pub uv0: [f32; 2],
    pub uv1: [f32; 2],
}

#[derive(Debug)]
pub struct River {
    pub vertices: Vec<Vertex>,
    pub index_count: usize,
    pub texture_name: String,
    /// A version 1 section's (2613-era) second texture name, after the first; empty in version 0.
    pub second_texture_name: String,
    /// A version 1 section's (2613-era) 20 `f32` after the second texture name; empty in version 0. Nothing reads
    /// them yet.
    pub parameters: Vec<f32>,
}

impl River {
    pub fn triangles(&self) -> impl Iterator<Item = [usize; 3]> + Clone {
        (0..self.vertices.len() / 4).skip(1).flat_map(|row| {
            let b = 4 * row;
            let a = b - 4;
            (0..3).flat_map(move |c| [[b + c, a + c, a + c + 1], [b + c, a + c + 1, b + c + 1]])
        })
    }
}

#[derive(Debug)]
pub struct Pond {
    pub row_width: usize,
    pub texture_name: String,
    pub vertices: Vec<Vertex>,
    pub wave_height: f32,
    pub triangle_count: usize,
    /// Q-2117 (51c §2.6): a pond of the headerless form, which takes that form's fixed raises in place of the
    /// wave-height raises of 51c §9.5.
    pub fixed_raises: bool,
    /// A version 1 section's (2613-era) second texture name, after the triangle count; empty in version 0.
    pub second_texture_name: String,
    /// A version 1 section's (2613-era) 20 `f32` after the second texture name; empty in version 0. Nothing reads
    /// them yet.
    pub parameters: Vec<f32>,
}

impl Pond {
    pub fn triangles(&self) -> impl Iterator<Item = [usize; 3]> + Clone {
        let width = self.row_width;
        let rows = self.vertices.len().checked_div(width).unwrap_or(0);
        (0..rows.saturating_sub(1)).flat_map(move |row| {
            (0..width.saturating_sub(1)).flat_map(move |column| {
                let i = row * width + column;
                [[i, i + 1, i + width], [i + width, i + 1, i + width + 1]]
            })
        })
    }
}

#[derive(Debug)]
pub struct RiverSection {
    pub name: String,
    pub version: i32,
    pub bodies: Vec<River>,
}

#[derive(Debug)]
pub struct PondSection {
    pub name: String,
    pub version: i32,
    /// An empty pond keeps its original slot. Nonpositive section counts produce no slots.
    pub bodies: Vec<Option<Pond>>,
}

pub fn read_rivers(bytes: &[u8]) -> Result<RiverSection, Error> {
    let mut fields = Fields::new(bytes)?;
    let section = rivers(&mut fields)?;
    fields.finish("rivers")?;
    Ok(section)
}

pub fn read_ponds(bytes: &[u8]) -> Result<PondSection, Error> {
    let mut fields = Fields::new(bytes)?;
    let section = ponds(&mut fields)?;
    fields.finish("ponds")?;
    Ok(section)
}

/// The mask a section of `version` stores its count XOR with: a version 2 section (in a version 1 terrain of 51c
/// §2.8) masks it with that section's constant; other versions store it plain.
fn count_mask(version: i32) -> u32 {
    if version == 2 { super::LATER_COUNT_MASK } else { 0 }
}

pub(super) fn rivers(fields: &mut Fields<'_>) -> Result<RiverSection, Error> {
    let name = fields.encrypted_name(RIVER_KEY, "river section name")?;
    let version = fields.i32("river version")?;
    let count = if version < 0 {
        0
    } else {
        fields.masked_count("river count", count_mask(version))?
    };
    river_bodies(fields, name, version, count)
}

/// 51c §2.6: an old-layout river section, `i32` count and the rivers.
pub(super) fn old_rivers(fields: &mut Fields<'_>) -> Result<RiverSection, Error> {
    let count = fields.count("river count")?;
    river_bodies(fields, String::new(), 0, count)
}

fn river_bodies(
    fields: &mut Fields<'_>,
    name: String,
    version: i32,
    count: usize,
) -> Result<RiverSection, Error> {
    check_bodies(fields, count, 12 + 4 * VERTEX_BYTES, "river count")?;
    let mut bodies = Vec::with_capacity(count);
    for _ in 0..count {
        let count = fields.count("river vertex count")?;
        if count < 4 || !count.is_multiple_of(4) {
            return Err(fields.invalid("river vertex count", "expected complete rows of four"));
        }
        let vertices = vertices(fields, count, 8)?;
        let index_count = fields.count("river index count")?;
        if index_count != 18 * (count / 4 - 1) {
            return Err(fields.invalid("river index count", "does not match row count"));
        }
        let first_name = read_texture_name(fields)?;
        let (second_texture_name, parameters) = if version >= 1 {
            (
                read_texture_name(fields)?,
                fields.floats::<WATER_PARAMETERS>("river parameters")?.to_vec(),
            )
        } else {
            (String::new(), Vec::new())
        };
        bodies.push(River {
            vertices,
            index_count,
            texture_name: first_name,
            second_texture_name,
            parameters,
        });
    }
    Ok(RiverSection {
        name,
        version,
        bodies,
    })
}

pub(super) fn ponds(fields: &mut Fields<'_>) -> Result<PondSection, Error> {
    let name = fields.encrypted_name(POND_KEY, "pond section name")?;
    let version = fields.i32("pond version")?;
    let count = if version < 0 {
        0
    } else {
        (fields.u32("pond count")? ^ count_mask(version))
            .cast_signed()
            .max(0) as usize
    };
    pond_bodies(fields, name, version, count, Form::Waved)
}

/// 51c §2.6: an old-layout pond section, `i32` count and the ponds; without `wave_height` the ponds have none (0).
pub(super) fn old_ponds(fields: &mut Fields<'_>, wave_height: bool) -> Result<PondSection, Error> {
    let count = fields.i32("pond count")?.max(0) as usize;
    let form = if wave_height { Form::Waved } else { Form::Plain };
    pond_bodies(fields, String::new(), 0, count, form)
}

/// 51c §2.6's headerless form (1.097, Q-2117, Q-2118): the version 1 pond section, each pond with the form's fixed
/// raises, and a pond whose third field is not a texture name length in the scale form.
pub(super) fn headerless_ponds(fields: &mut Fields<'_>) -> Result<PondSection, Error> {
    let count = fields.i32("pond count")?.max(0) as usize;
    pond_bodies(fields, String::new(), 0, count, Form::Headerless)
}

/// How a pond record is stored.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// With a wave height after the vertices.
    Waved,
    /// Without a wave height (51c §2.6's version 1).
    Plain,
    /// Without a wave height, in the stored or the scale form (51c §2.6's headerless form).
    Headerless,
}

fn pond_bodies(
    fields: &mut Fields<'_>,
    name: String,
    version: i32,
    count: usize,
    form: Form,
) -> Result<PondSection, Error> {
    let has_wave_height = form == Form::Waved;
    check_bodies(fields, count, 4, "pond count")?;
    let mut bodies = Vec::with_capacity(count);
    for _ in 0..count {
        let count = fields.i32("pond vertex count")?;
        if count <= 0 {
            bodies.push(None);
            continue;
        }
        let count = count as usize;
        let row_width = fields.count("pond row width")?;
        if row_width == 0 || !count.is_multiple_of(row_width) {
            return Err(fields.invalid("pond row width", "expected complete rows"));
        }
        // Q-2118: the scale form's two unused `f32` take the texture name's place; it has no texture.
        let texture_name =
            if form == Form::Headerless && !fields.peek_i32().is_some_and(|size| (0..50).contains(&size)) {
                fields.floats::<2>("pond scale")?;
                String::new()
            } else {
                read_texture_name(fields)?
            };
        let vertices = vertices(fields, count, if has_wave_height { 8 } else { 4 })?;
        let wave_height = if has_wave_height {
            fields.floats::<1>("pond wave height")?[0]
        } else {
            0.0
        };
        let triangle_count = fields.count("pond triangle count")?;
        if triangle_count != 2 * (row_width - 1) * (count / row_width - 1) {
            return Err(fields.invalid("pond triangle count", "does not match grid dimensions"));
        }
        let (second_texture_name, parameters) = if version >= 1 {
            (
                read_texture_name(fields)?,
                fields.floats::<WATER_PARAMETERS>("pond parameters")?.to_vec(),
            )
        } else {
            (String::new(), Vec::new())
        };
        bodies.push(Some(Pond {
            row_width,
            texture_name,
            vertices,
            wave_height,
            triangle_count,
            fixed_raises: form == Form::Headerless,
            second_texture_name,
            parameters,
        }));
    }
    Ok(PondSection {
        name,
        version,
        bodies,
    })
}

fn check_bodies(
    fields: &Fields<'_>,
    count: usize,
    min_bytes: usize,
    field: &'static str,
) -> Result<(), Error> {
    if count > MAX_BODIES {
        return Err(fields.invalid(field, "reader body limit exceeded"));
    }
    fields.ensure_items(count, min_bytes, field)
}

fn vertices(fields: &mut Fields<'_>, count: usize, tail: usize) -> Result<Vec<Vertex>, Error> {
    fields.ensure_items(count, VERTEX_BYTES, "water vertices")?;
    fields.ensure_items(count * VERTEX_BYTES + tail, 1, "water body")?;
    let mut vertices = Vec::with_capacity(count);
    for _ in 0..count {
        vertices.push(Vertex {
            position: fields.floats("water position")?,
            normal: fields.floats("water normal")?,
            colour: fields.u32("water colour")?,
            uv0: fields.floats("water UV0")?,
            uv1: fields.floats("water UV1")?,
        });
    }
    Ok(vertices)
}

fn read_texture_name(fields: &mut Fields<'_>) -> Result<String, Error> {
    let size = fields.i32("water texture name length")?.max(0) as usize;
    if size == 0 {
        return Ok(String::new());
    }
    if size >= 50 {
        return Err(fields.invalid("water texture name length", "must be below 50"));
    }
    fields.terminated_name(size, "water texture name")
}
