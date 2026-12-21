use cs_formats::terrain::{Sphere, WaterBody, WaterKind, WaterVertex};
use cs_pack_core::{AssetKind, Role};
use ko_eval::water as reference;
use ko_formats::{
    coordinates,
    terrain::{gtd::TerrainData, water::Vertex},
};
use serde::Serialize;

use crate::{
    asset::{Target, ValidatedAsset},
    plugin::{ConversionContext, FormatResult},
    texture,
};

pub(crate) const CAUSTICS_ID: &str = "misc/river/caust.cstexseq";

fn caustic_sources() -> impl Iterator<Item = String> {
    (0..reference::CAUSTIC_FRAMES).map(|i| format!("misc/river/caust{i:02}.dxt"))
}

pub(super) fn texture_references(stock: &TerrainData) -> impl Iterator<Item = String> {
    let waves = stock
        .rivers
        .bodies
        .iter()
        .map(|river| river.texture_name.as_str())
        .chain(
            stock
                .ponds
                .bodies
                .iter()
                .flatten()
                .map(|pond| pond.texture_name.as_str()),
        )
        .filter(|name| !name.is_empty())
        .map(wave_source);
    let frames = (!stock.rivers.bodies.is_empty())
        .then(caustic_sources)
        .into_iter()
        .flatten();
    waves.chain(frames)
}

fn wave_source(name: &str) -> String {
    format!("misc/river/{name}")
}

pub(crate) fn caustics(context: &ConversionContext<'_>) -> FormatResult<ValidatedAsset> {
    #[derive(Serialize)]
    struct Sequence {
        frames: Vec<String>,
        frame_rate: f32,
        loop_mode: &'static str,
    }
    let frames = caustic_sources()
        .map(|path| texture_id(context, &path))
        .collect::<FormatResult<_>>()?;
    let document = Sequence {
        frames,
        frame_rate: reference::CAUSTIC_FPS,
        loop_mode: "loop",
    };
    ValidatedAsset::new(crate::asset::Asset {
        id: CAUSTICS_ID.parse()?,
        kind: AssetKind::Texture,
        role: Role::Client,
        bytes: toml::to_string(&document)?.into_bytes(),
    })
}

fn texture_id(context: &ConversionContext<'_>, source: &str) -> FormatResult<String> {
    let id = texture::referenced_asset_id(context, source, None)?
        .map_or_else(|| Target::Texture.asset_id(source), Ok)?;
    Ok(id.to_string())
}

fn body(
    context: &ConversionContext<'_>,
    kind: WaterKind,
    width: usize,
    vertex_count: usize,
    wave: &str,
    bounds: reference::Sphere,
) -> FormatResult<WaterBody> {
    if wave.contains(['/', '\\']) || !wave.to_ascii_lowercase().ends_with(".dxt") {
        return Err("invalid water texture filename".into());
    }
    let texture = texture_id(context, &wave_source(wave))?;
    Ok(WaterBody {
        kind,
        columns: width.try_into()?,
        rows: (vertex_count / width).try_into()?,
        texture,
        caustics: if kind == WaterKind::River {
            CAUSTICS_ID.into()
        } else {
            String::new()
        },
        bounds: Sphere {
            centre: coordinates::point(bounds.centre),
            radius: bounds.radius,
        },
        ceiling: 0.0,
        ripple_limit: 0.0,
        vertices: Vec::with_capacity(vertex_count),
    })
}

fn vertex(stock: Vertex, position: [f32; 3], bob_offset: f32, bob_dir: i8) -> WaterVertex {
    WaterVertex {
        position: coordinates::point(position),
        colour: stock.colour,
        uv: stock.uv0,
        bob_offset,
        bob_dir,
    }
}

pub(crate) fn reversed_columns(count: usize, width: usize) -> impl Iterator<Item = usize> {
    (0..count / width).flat_map(move |row| (row * width..(row + 1) * width).rev())
}

pub(super) fn convert(
    stock: &TerrainData,
    context: &ConversionContext<'_>,
    notes: &mut Vec<crate::plugin::DeviationNote>,
) -> FormatResult<Vec<WaterBody>> {
    let mut bodies = Vec::new();
    for river in &stock.rivers.bodies {
        let vertices = &river.vertices;
        let reference = reference::River::new(
            vertices
                .iter()
                .map(|v| reference::RiverVertex {
                    position: v.position,
                    uv: [v.uv0, v.uv1],
                })
                .collect(),
        )
        .ok_or("invalid river geometry")?;
        let mut body = body(
            context,
            WaterKind::River,
            4,
            vertices.len(),
            &river.texture_name,
            reference.bounds(),
        )?;
        body.vertices
            .extend(reversed_columns(vertices.len(), 4).map(|index| {
                let bob = reference.bob()[index];
                vertex(
                    vertices[index],
                    vertices[index].position,
                    bob.offset,
                    bob.direction,
                )
            }));
        body.check()?;
        if !is_front_facing(&body) {
            return Err("MAP-116 reversed river grid has a non-front-facing triangle".into());
        }
        bodies.push(body);
    }
    for (index, pond) in stock.ponds.bodies.iter().enumerate() {
        let Some(pond) = pond else {
            continue;
        };
        // Q-2118: the stock client draws no pond without a wave texture; such a pond is not written.
        if pond.texture_name.is_empty() {
            notes.push(crate::plugin::DeviationNote {
                requirement: "MAP-117".into(),
                reason: format!("pond {index} has no wave texture and is not written (Q-2118)"),
            });
            continue;
        }
        let vertices = &pond.vertices;
        let width = pond.row_width;
        let reference = reference_pond(pond).ok_or("invalid pond geometry")?;
        let mut body = body(
            context,
            WaterKind::Pond,
            width,
            vertices.len(),
            &pond.texture_name,
            reference.bounds(),
        )?;
        body.ceiling = reference.ceiling();
        body.ripple_limit = reference.ripple_limit();
        body.vertices.extend(
            reversed_columns(vertices.len(), width)
                .map(|index| vertex(vertices[index], reference.vertices()[index], 0.0, 0)),
        );
        body.check()?;
        bodies.push(body);
    }
    Ok(bodies)
}

/// MAP-117: a pond's load-time set-up, with the headerless form's fixed raises (Q-2117) or the wave-height raises.
pub(crate) fn reference_pond(pond: &ko_formats::terrain::water::Pond) -> Option<reference::Pond> {
    let positions = pond.vertices.iter().map(|v| v.position).collect();
    if pond.fixed_raises {
        reference::Pond::with_fixed_raises(pond.row_width, positions)
    } else {
        reference::Pond::new(pond.row_width, positions, pond.wave_height)
    }
}

fn is_front_facing(body: &WaterBody) -> bool {
    body.triangles().all(|indices| {
        let [a, b, c] = indices.map(|i| body.vertices[i as usize].position.map(f64::from));
        (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]) > 0.0
    })
}
