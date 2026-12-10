//! 51c inspection is available independently of the conversion registry.

use std::io::{Read, Write};

use ko_formats::{
    terrain::{MAX_FILE_BYTES, gtd, tct, tlt, water},
    textures::dxt::Record,
};
use serde::{Serialize, Serializer};
use serde_json::json;

use crate::{plugin::FormatResult, texture::inspect_record};

pub(super) fn inspect(extension: &str, input: impl Read, out: &mut impl Write) -> FormatResult<()> {
    let mut bytes = Vec::new();
    input.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    match extension {
        "gtd" => write(out, terrain(&gtd::read(&bytes)?)),
        "tct" => {
            let map = tct::read(&bytes)?;
            #[derive(Serialize)]
            struct ColourMap<T> {
                records_per_side: usize,
                records: T,
            }
            write(
                out,
                ColourMap {
                    records_per_side: map.records_per_side,
                    records: Seq(map.records.iter().map(Texture)),
                },
            )
        }
        "tlt" => {
            let map = tlt::read(&bytes)?;
            #[derive(Serialize)]
            struct LightMap<'a, T> {
                version: i32,
                patches_per_side: usize,
                block_offsets: &'a [i32],
                blocks: T,
            }
            write(
                out,
                LightMap {
                    version: map.version,
                    patches_per_side: map.patches_per_side,
                    block_offsets: &map.block_offsets,
                    blocks: Seq(map.blocks.iter().map(|b| light_block(b, map.patches_per_side))),
                },
            )
        }
        _ => Err("unknown terrain inspection extension".into()),
    }
}

fn write(out: &mut impl Write, value: impl Serialize) -> FormatResult<()> {
    serde_json::to_writer_pretty(&mut *out, &value)?;
    writeln!(out)?;
    Ok(())
}

fn terrain(file: &gtd::Terrain) -> impl Serialize + '_ {
    #[derive(Serialize)]
    struct Terrain<'a, T> {
        name: &'a str,
        version: i32,
        data: Option<T>,
    }
    Terrain {
        name: &file.name,
        version: file.version,
        data: file.data.as_ref().map(terrain_data),
    }
}

fn terrain_data(data: &gtd::TerrainData) -> impl Serialize + '_ {
    #[derive(Serialize)]
    struct Data<'a, S, B, T, L, R, P> {
        samples_per_side: usize,
        sample_fields: [&'static str; 5],
        samples: S,
        patches_per_side: usize,
        patch_bounds: B,
        grass_mask: &'a [u8],
        grass_list_name: &'a str,
        tile_count: usize,
        source_names: &'a [String],
        tile_refs: T,
        embedded_light_maps: L,
        rivers: Section<'a, R>,
        ponds: Section<'a, P>,
    }
    Data {
        samples_per_side: data.samples_per_side,
        sample_fields: ["height", "tile_bits", "full_flag", "orientations", "tiles"],
        samples: Seq(data
            .samples
            .iter()
            .map(|s| (s.height, s.tile_bits, s.full_flag(), s.orientations(), s.tiles()))),
        patches_per_side: data.patches_per_side(),
        patch_bounds: Seq(data.patch_bounds.iter().map(|b| {
            json!({
                "middle_height": b.middle_height, "radius": b.radius
            })
        })),
        grass_mask: &data.grass_mask,
        grass_list_name: &data.grass_list_name,
        tile_count: data.tile_count,
        source_names: &data.source_names,
        tile_refs: Seq(data
            .tile_refs
            .iter()
            .map(|r| json!({ "source": r.source, "record": r.record }))),
        embedded_light_maps: Seq(data.embedded_light_maps.iter().map(|l| {
            json!({
                "coordinates": l.coordinates, "texture": inspect_record(&l.texture)
            })
        })),
        rivers: Section {
            name: &data.rivers.name,
            version: data.rivers.version,
            bodies: Seq(data.rivers.bodies.iter().map(river)),
        },
        ponds: Section {
            name: &data.ponds.name,
            version: data.ponds.version,
            bodies: Seq(data.ponds.bodies.iter().map(|p| p.as_ref().map(pond))),
        },
    }
}

#[derive(Serialize)]
struct Section<'a, T> {
    name: &'a str,
    version: i32,
    bodies: T,
}

fn river(river: &water::River) -> impl Serialize + '_ {
    #[derive(Serialize)]
    struct River<'a, V, T> {
        index_count: usize,
        texture_name: &'a str,
        vertices: V,
        triangles: T,
    }
    River {
        index_count: river.index_count,
        texture_name: &river.texture_name,
        vertices: Seq(river.vertices.iter().map(WaterVertex)),
        triangles: Seq(river.triangles()),
    }
}

fn pond(pond: &water::Pond) -> impl Serialize + '_ {
    #[derive(Serialize)]
    struct Pond<'a, V, T> {
        row_width: usize,
        wave_height: f32,
        triangle_count: usize,
        texture_name: &'a str,
        vertices: V,
        triangles: T,
    }
    Pond {
        row_width: pond.row_width,
        wave_height: pond.wave_height,
        triangle_count: pond.triangle_count,
        texture_name: &pond.texture_name,
        vertices: Seq(pond.vertices.iter().map(WaterVertex)),
        triangles: Seq(pond.triangles()),
    }
}

fn light_block(block: &tlt::Block, side: usize) -> impl Serialize + '_ {
    #[derive(Serialize)]
    struct Block<T> {
        patch: [usize; 2],
        offset: usize,
        entries: T,
    }
    Block {
        patch: [block.patch_index % side, block.patch_index / side],
        offset: block.offset,
        entries: Seq(block.entries.iter().map(|entry| {
            json!({
                "sub_x": entry.sub_x, "sub_z": entry.sub_z, "texture": inspect_record(&entry.texture)
            })
        })),
    }
}

struct Texture<'a>(&'a Record);

impl Serialize for Texture<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        inspect_record(self.0).serialize(serializer)
    }
}

struct WaterVertex<'a>(&'a water::Vertex);

impl Serialize for WaterVertex<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        json!({ "position": v.position, "normal": v.normal, "colour": v.colour,
            "uv0": v.uv0, "uv1": v.uv1 })
        .serialize(serializer)
    }
}

/// Stream the parsed records without materializing a second, JSON-sized terrain.
struct Seq<I>(I);

impl<I: Iterator + Clone> Serialize for Seq<I>
where
    I::Item: Serialize,
{
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.clone())
    }
}
