use std::{io, str::Lines};

use crate::{
    n3vmesh::invalid,
    text::decode_cp949,
    textures::{
        dxt,
        image::{self, Image},
    },
};

use super::binary::*;

#[derive(Debug, PartialEq, Eq)]
pub struct BirdList(pub Vec<String>);

impl BirdList {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        reader(bytes)?;
        let text = decode_cp949(bytes).map_err(io::Error::other)?;
        let mut lines = text.lines();
        let count: usize = value(&mut lines, "count")?.parse().map_err(io::Error::other)?;
        // Count and validate even when the final record lacks a line terminator.
        if lines.clone().count() != count {
            return Err(invalid("bird list path count differs from the header"));
        }
        let paths = lines
            .map(|line| {
                let path = line;
                if path.trim().is_empty() || path.contains('\0') {
                    return Err(invalid("empty or malformed bird file reference"));
                }
                Ok(path.to_owned())
            })
            .collect::<io::Result<_>>()?;
        Ok(Self(paths))
    }
}

#[derive(Debug, PartialEq)]
pub struct Bird {
    pub resource_name: String,
    pub pivot: [f32; 3],
    pub radius: f32,
    pub radius_y: f32,
    pub speed: f32,
}

impl Bird {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        reader(bytes)?;
        let text = decode_cp949(bytes).map_err(io::Error::other)?;
        let mut lines = text.lines();
        let resource_name = value(&mut lines, "ResourceName")?;
        if resource_name.is_empty() || resource_name.contains('\0') {
            return Err(invalid("missing bird shape reference"));
        }
        let mut position = value(&mut lines, "Pivot")?.split_ascii_whitespace();
        let mut pivot = [0.0; 3];
        for coordinate in &mut pivot {
            *coordinate = decimal(
                position
                    .next()
                    .ok_or_else(|| invalid("missing bird pivot coordinate"))?,
            )?;
        }
        if position.next().is_some() {
            return Err(invalid("extra bird pivot coordinates"));
        }
        let radius = decimal(value(&mut lines, "Radius")?)?;
        let radius_y = decimal(value(&mut lines, "RadiusY")?)?;
        let speed = decimal(value(&mut lines, "Speed")?)?;
        if lines.next().is_some() {
            return Err(invalid("extra bird file line"));
        }
        Ok(Self {
            resource_name: resource_name.to_owned(),
            pivot,
            radius,
            radius_y,
            speed,
        })
    }
}

fn value<'a>(lines: &mut Lines<'a>, key: &str) -> io::Result<&'a str> {
    let (actual, value) = lines
        .next()
        .and_then(|line| line.split_once('='))
        .ok_or_else(|| invalid("missing bird file key or value"))?;
    if actual.trim() != key {
        return Err(invalid("unexpected bird file key"));
    }
    Ok(value.trim())
}

fn decimal(text: &str) -> io::Result<f32> {
    let value: f32 = text.parse().map_err(io::Error::other)?;
    if !value.is_finite() {
        return Err(invalid("non-finite bird field"));
    }
    Ok(value)
}

#[derive(Debug, PartialEq)]
pub struct Sky {
    pub sun_texture: String,
    pub glow_texture: String,
    pub flare_texture: String,
    pub cloud_textures: [String; 6],
    pub moon_texture: String,
    /// Stored order. Scheduling uses a stable sort by time.
    pub changes: Vec<SkyChange>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkyChange {
    pub label: String,
    pub kind: u32,
    pub when: u32,
    pub param1: u32,
    pub param2: u32,
    pub duration: f32,
}

impl Sky {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        const MAX_TEXT: usize = 32_767;
        let sun_texture = r.string(MAX_TEXT)?;
        let glow_texture = r.string(MAX_TEXT)?;
        let flare_texture = r.string(MAX_TEXT)?;
        let mut cloud_textures = std::array::from_fn(|_| String::new());
        for texture in &mut cloud_textures {
            *texture = r.string(MAX_TEXT)?;
        }
        let moon_texture = r.string(MAX_TEXT)?;
        let count = r.count()?;
        let changes = records(&mut r, count, 24, |r| {
            Ok(SkyChange {
                label: r.string(MAX_TEXT)?,
                kind: r.u32()?,
                when: r.u32()?,
                param1: r.u32()?,
                param2: r.u32()?,
                duration: r.floats::<1>()?[0],
            })
        })?;
        r.finish()?;
        Ok(Self {
            sun_texture,
            glow_texture,
            flare_texture,
            cloud_textures,
            moon_texture,
            changes,
        })
    }

    pub fn textures(&self) -> impl Iterator<Item = &str> {
        [&self.sun_texture, &self.glow_texture, &self.flare_texture]
            .into_iter()
            .chain(&self.cloud_textures)
            .chain([&self.moon_texture])
            .map(String::as_str)
    }
}

#[derive(Debug)]
pub enum SkyImage {
    Bmp(Image),
    Tga(Image),
    Dxt(dxt::Record),
}

/// Read a sky or weather image, including a TGA payload under a DXT name.
pub fn read_sky_image(bytes: &[u8]) -> io::Result<SkyImage> {
    reader(bytes)?;
    if bytes.starts_with(b"BM") {
        return image::read_bmp(bytes)
            .map(SkyImage::Bmp)
            .map_err(io::Error::other);
    }
    if bytes.ends_with(b"TRUEVISION-XFILE.\0") {
        return image::read_tga(bytes)
            .map(SkyImage::Tga)
            .map_err(io::Error::other);
    }
    if let Some(name_length) = bytes.first_chunk::<4>().copied().map(i32::from_le_bytes) {
        let name_bytes = if (1..=255).contains(&name_length) {
            name_length as usize
        } else {
            0
        };
        if bytes
            .get(4 + name_bytes..)
            .is_some_and(|header| header.starts_with(b"NTF"))
        {
            return dxt::read(bytes, bytes.len() as u64)
                .map(SkyImage::Dxt)
                .map_err(io::Error::other);
        }
    }
    image::read_tga(bytes)
        .map(SkyImage::Tga)
        .map_err(io::Error::other)
}

/// Weather image references supplied by the stock runtime (51d §15, §19).
pub const SNOW_TEXTURE: &str = "misc/snow.dxt";
pub const PETAL_TEXTURES: [&str; 3] = [
    "misc/fx_but_flower_01_0000.dxt",
    "misc/fx_but_flower_02_0000.dxt",
    "misc/fx_but_flower_03_0000.dxt",
];
