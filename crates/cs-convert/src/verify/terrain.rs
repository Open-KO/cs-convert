use cs_formats::{
    terrain::{self as format, Terrain, WaterBody, WaterKind},
    texture::{self, Packed16, Payload, PixelFormat, Supercompression, TextureShape},
};
use cs_world::terrain::{self as world, TerrainSettings};
use ko_eval::{terrain as reference, water};
use ko_formats::{
    coordinates,
    terrain::{gtd, water::Vertex},
};

use crate::{
    index::ClientIndex,
    terrain::{self, STOCK_TILE_UVS, ZoneMaps},
};

use super::{Check, Package, Verification};

#[path = "terrain/light.rs"]
mod light;

const EPSILON: f32 = 1e-4;
// Half a snorm16 step on each axis, combined in Euclidean length and rounded up.
const NORMAL_QUANTIZATION_ERROR: f32 = 2.7e-5;

pub(super) fn check(
    index: &ClientIndex,
    package: &Package,
    key: &str,
    maps: &ZoneMaps,
    result: &mut Verification,
) -> Check {
    let stock = terrain::read_stock(index.open(key).map_err(|_| "MAP-110 stock terrain unreadable")?)
        .map_err(|_| "MAP-110 stock terrain invalid")?;
    let id = terrain::asset_id(key).map_err(|_| "MAP-110 terrain asset ID invalid")?;
    let Some(stock) = stock.data else {
        if package.0.join(id.as_str()).exists() {
            return Err("MAP-118 unavailable terrain was emitted");
        }
        result.count("MAP-118 unavailable terrains", 1);
        return Ok(());
    };
    let asset = format::read(&package.read(&id)?).map_err(|_| "MAP-110 converted terrain invalid")?;
    let side = stock.samples_per_side;
    let width = (side - 1) as f32 * reference::CELL_SIZE;
    if asset.header.samples_per_side as usize != side
        || asset.header.cell_size != reference::CELL_SIZE
        || asset.header.origin != [0.0, -width]
        || asset.header.layer_blend != format::LayerBlend::Add
        || !asset.header.colour_map_double_inset
    {
        return Err("MAP-110 or MAP-114 terrain header differs");
    }
    let reference = terrain::reference_terrain(&stock).ok_or("MAP-111 invalid stock field")?;
    let cs =
        world::Terrain::new(asset, TerrainSettings::default()).map_err(|_| "MAP-103 invalid engine field")?;
    check_samples(&stock, &reference, &cs, result)?;
    check_cells(&stock, cs.asset(), result)?;
    check_tiles(index, &stock, cs.asset(), result)?;
    let [colour_source, light_source] =
        terrain::companion_paths(key, maps).map_err(|_| "MAP-114 or MAP-115 ambiguous companion")?;
    check_colour_map(index, package, &colour_source, cs.asset(), result)?;
    light::check(index, package, &light_source, cs.asset(), result)?;
    check_queries(width, &reference, &cs, result);
    check_water(&stock, cs.asset(), result)?;
    result.count("MAP-110 converted terrains", 1);
    Ok(())
}

fn check_tiles(
    index: &ClientIndex,
    stock: &gtd::TerrainData,
    asset: &Terrain,
    result: &mut Verification,
) -> Check {
    let tiles = asset.tiles.as_deref().unwrap_or_default();
    if tiles.len() != stock.tile_refs.len() {
        return Err("MAP-113 tile list size differs");
    }
    let mut missing = 0;
    for (tile, reference) in stock.tile_refs.iter().zip(tiles) {
        let absent = index.lookup(&stock.source_names[tile.source]).is_none();
        if absent != reference.is_empty() {
            return Err("MAP-113 empty tile slot differs");
        }
        missing += usize::from(absent);
    }
    result.count("MAP-113 empty tile entries", missing);
    Ok(())
}

fn check_samples(
    stock: &gtd::TerrainData,
    reference: &reference::Terrain,
    cs: &world::Terrain,
    result: &mut Verification,
) -> Check {
    let side = stock.samples_per_side;
    let packed = cs
        .asset()
        .normals
        .as_ref()
        .ok_or("MAP-111 missing stored normals")?;
    let mut height_mismatches = 0;
    let mut encoding_mismatches = 0;
    let mut direction_mismatches = 0;
    let mut length_mismatches = 0;
    for x in 0..side {
        for z in 0..side {
            let sample = x * side + z;
            let target = (side - 1 - z) * side + x;
            height_mismatches +=
                usize::from(stock.samples[sample].height.to_bits() != cs.asset().heights[target].to_bits());
            let normal = coordinates::direction(reference.stored_normals()[sample]);
            let encoded = format::encode_normal(normal).ok_or("MAP-111 invalid stock normal")?;
            let decoded = cs.sample_normals()[target];
            encoding_mismatches += usize::from(packed[target] != encoded);

            let expected_length = length(normal);
            let decoded_length = length(decoded);
            length_mismatches +=
                usize::from((expected_length - decoded_length).abs() > NORMAL_QUANTIZATION_ERROR);
            // Compare directions at the stock length so the error bound also works for short vectors.
            let direction_error = if decoded_length == 0.0 {
                expected_length
            } else {
                let scale = expected_length / decoded_length;
                length(std::array::from_fn(|i| normal[i] - scale * decoded[i]))
            };
            direction_mismatches += usize::from(direction_error > 2.0 * NORMAL_QUANTIZATION_ERROR);
        }
    }
    result.count("MAP-110 sample heights", side * side);
    result.count("MAP-111 stored normal directions", side * side);
    result.count("MAP-111 stored normal lengths", side * side);
    result.fail("MAP-110 sample heights differ", height_mismatches);
    result.fail("MAP-111 stored normal encodings differ", encoding_mismatches);
    result.fail("MAP-111 stored normal directions differ", direction_mismatches);
    result.fail("MAP-111 stored normal lengths differ", length_mismatches);
    Ok(())
}

fn check_cells(stock: &gtd::TerrainData, asset: &Terrain, result: &mut Verification) -> Check {
    let side = stock.samples_per_side;
    let mut diagonal_mismatches = 0;
    let mut uv_cells = 0;
    let mut once_inset_mismatches = 0;
    let mut double_inset_mismatches = 0;
    for x in 0..side - 1 {
        for z in 0..side - 1 {
            let j = side - 2 - z;
            let [stock_a, stock_b] = reference::tile_triangles(x, z).ok_or("MAP-110 invalid stock cell")?;
            let [cs_a, cs_b] = world::cell_triangles(x, j);
            let on_stock_diagonal = |[i, j]: [usize; 2]| {
                let point = [i, side - 1 - j];
                stock_a.contains(&point) && stock_b.contains(&point)
            };
            let same = cs_a
                .into_iter()
                .filter(|corner| cs_b.contains(corner))
                .all(|corner| {
                    let [di, dj] = corner.offset();
                    on_stock_diagonal([x + di, j + dj])
                });
            diagonal_mismatches += usize::from(!same);

            let sample = stock.samples[x * side + z];
            let cell = asset.cells[j * (side - 1) + x];
            let tiles = sample.tiles().map(|tile| {
                if tile == gtd::NO_TILE {
                    format::NO_TILE
                } else {
                    tile
                }
            });
            if cell.tiles != tiles || cell.colour_map_cell == sample.full_flag() {
                return Err("MAP-112 cell layers or full flag differ");
            }
            for (stock, actual) in sample.orientations().into_iter().zip(cell.orientations) {
                if format::tile_uvs(actual).as_ref() != STOCK_TILE_UVS.get(usize::from(stock)) {
                    return Err("MAP-112 tile corner orientations differ");
                }
            }
            if let Some(map) = &asset.colour_map {
                let (once, double) = check_uvs(map, [x, z], j, asset.header.colour_map_double_inset)?;
                once_inset_mismatches += usize::from(!once);
                double_inset_mismatches += usize::from(!double);
                uv_cells += 1;
            }
        }
    }
    result.count("MAP-110 cell diagonals", asset.cells.len());
    result.fail(
        "MAP-110 engine cell diagonals differ from mirrored stock diagonals",
        diagonal_mismatches,
    );
    result.count("MAP-112 cell layers and orientations", asset.cells.len());
    result.count("MAP-114 colour-map cells", uv_cells);
    result.fail("MAP-114 once-inset UVs differ", once_inset_mismatches);
    result.fail("MAP-114 double-inset UVs differ", double_inset_mismatches);
    Ok(())
}

fn check_uvs(
    map: &format::ColourMap,
    [x, z]: [usize; 2],
    j: usize,
    double: bool,
) -> Result<(bool, bool), &'static str> {
    const SIDE: usize = 32;
    let cell = [x as u32, j as u32];
    let record = [(x / SIDE) as u16, (j / SIDE) as u16];
    let actual = map
        .cell_uvs(cell, 128, double)
        .ok_or("MAP-114 engine colour-map UV missing")?;
    let inset = |uv: f32| (126.0 * uv + 1.0) / 128.0;
    let u = (x % SIDE) as f32 / SIDE as f32;
    let v = (SIDE - z % SIDE) as f32 / SIDE as f32;
    let step = 1.0 / SIDE as f32;
    // Use the cell's record at its far edge. CS corners A and B sit at stock z + 1.
    let uvs = [[u, v - step], [u + step, v - step], [u, v], [u + step, v]];
    let mut once_inset_matches = true;
    for (offset, uv) in [[0, 0], [1, 0], [0, 1], [1, 1]].into_iter().zip(uvs) {
        let sample = [cell[0] + offset[0], cell[1] + offset[1]];
        let engine = map
            .sample_uv(record, sample, 128)
            .ok_or("MAP-114 engine colour-map sample UV missing")?;
        // These binary fractions are exact. Equal UVs address the same texels and filter weights.
        once_inset_matches &= engine == uv.map(inset);
    }
    let left = inset(u);
    let bottom = inset(v);
    let right = inset(left + step);
    let top = inset(bottom - step);
    let expected = [[left, top], [right, top], [left, bottom], [right, bottom]];
    Ok((once_inset_matches, actual == expected))
}

fn check_colour_map(
    index: &ClientIndex,
    package: &Package,
    source: &str,
    terrain: &Terrain,
    result: &mut Verification,
) -> Check {
    let Some(file) = index.lookup(source) else {
        return if terrain.colour_map.is_none() {
            Ok(())
        } else {
            Err("MAP-114 unexpected colour map without a stock companion")
        };
    };
    let stock = terrain::read_stock_colour(
        index
            .open(file.key())
            .map_err(|_| "MAP-114 stock colour map unreadable")?,
    )
    .map_err(|_| "MAP-114 stock colour map invalid")?;
    let map = terrain.colour_map.as_ref().ok_or("MAP-114 missing colour map")?;
    let side = stock.records_per_side;
    if (map.patches_per_record, usize::from(map.records_per_side)) != (4, side) {
        return Err("MAP-114 colour-map grid differs");
    }

    let mut texels = 0;
    let mut mismatches = 0;
    // Stock records are x-major. Mirroring the record grid aligns each stored image's top row.
    for (record, stock) in stock.records.iter().enumerate() {
        let x = record / side;
        let z = record % side;
        let id = map.records[(side - 1 - z) * side + x]
            .parse()
            .map_err(|_| "MAP-114 invalid colour-map texture ID")?;
        let bytes = package.read(&id)?;
        let image = texture::read(&bytes).map_err(|_| "MAP-114 invalid colour-map KTX2")?;
        let info = image.info();
        if (info.width, info.height, info.shape) != (128, 128, TextureShape::D2)
            || info.payload != Payload::Native(PixelFormat::Rgba8)
            || info.metadata.orientation != Some("rd")
            || image.supercompression() != Supercompression::None
            || image.levels().len() != stock.levels.len()
        {
            return Err("MAP-114 colour-map texture layout differs");
        }
        for (actual, expected) in image.levels().iter().zip(&stock.levels) {
            let actual = actual.stored_bytes.as_chunks::<4>().0;
            let expected = expected.bytes.as_chunks::<2>().0;
            if actual.len() != expected.len() {
                return Err("MAP-114 colour-map mip size differs");
            }
            texels += expected.len();
            mismatches += actual
                .iter()
                .zip(expected)
                .filter(|&(&actual, &word)| {
                    actual != texture::expand_packed_pixel(Packed16::A1R5G5B5, u16::from_le_bytes(word))
                })
                .count();
        }
    }
    result.count("MAP-114 colour-map records", stock.records.len());
    result.count("MAP-114 stored colour-map texels", texels);
    result.fail("MAP-114 stored colour-map texels differ", mismatches);
    Ok(())
}

fn check_queries(width: f32, stock: &reference::Terrain, cs: &world::Terrain, result: &mut Verification) {
    // Fixed seed and binary fractions keep mirrored coordinates identical in f32.
    // No sample lies exactly on a grid line or either possible diagonal.
    let mut seed = 0xa5c3_4d81u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    let mut heights = 0;
    let mut normals = 0;
    let mut count = 0;
    while count < 10_000 {
        let x = 4.0 + next() * (width - 8.0);
        let z = 4.0 + next() * (width - 8.0);
        let fx = (x / 4.0).fract();
        let fz = (z / 4.0).fract();
        if fx == 0.0 || fz == 0.0 || fx == fz || fx + fz == 1.0 {
            continue;
        }
        let mirrored = [x, -z].into();
        heights += usize::from(
            cs.height_at(mirrored)
                .is_none_or(|y| !close([y], [stock.height_at(x, z)])),
        );
        let expected = coordinates::direction(stock.normal_at(x, z));
        normals += usize::from(
            cs.normal_at(mirrored)
                .is_none_or(|n| !close(n.to_array().map(|v| v as f32), expected)),
        );
        count += 1;
    }
    result.count("MAP-103 terrain query points", count);
    result.fail("MAP-103 height queries differ", heights);
    result.fail("MAP-103 normal queries differ", normals);
}

fn check_water(stock: &gtd::TerrainData, asset: &Terrain, result: &mut Verification) -> Check {
    let mut bodies = asset.water.as_deref().unwrap_or_default().iter();
    for river in &stock.rivers.bodies {
        let body = bodies.next().ok_or("MAP-116 river missing")?;
        let reference = water::River::new(
            river
                .vertices
                .iter()
                .map(|v| water::RiverVertex {
                    position: v.position,
                    uv: [v.uv0, v.uv1],
                })
                .collect(),
        )
        .ok_or("MAP-116 invalid stock river")?;
        check_body(body, WaterKind::River, 4, &river.vertices, reference.bounds())?;
        for (i, stock) in river.vertices.iter().enumerate() {
            // Recover file order independently of the converter's traversal.
            let actual = &body.vertices[(i / 4) * 4 + 3 - i % 4];
            let bob = reference.bob()[i];
            if !close(actual.position, coordinates::point(stock.position))
                || actual.colour != stock.colour
                || actual.uv != stock.uv0
                || actual.bob_offset != bob.offset
                || actual.bob_dir != bob.direction
            {
                return Err("MAP-116 river vertex differs");
            }
        }
        result.count("MAP-116 river bodies", 1);
        result.count("MAP-116 river vertices", body.vertices.len());
        result.count("MAP-116 river triangles", body.triangles().count());
    }
    // Q-2118: a pond without a wave texture is not written.
    for pond in stock
        .ponds
        .bodies
        .iter()
        .flatten()
        .filter(|pond| !pond.texture_name.is_empty())
    {
        let width = pond.row_width;
        let reference = crate::terrain::water::reference_pond(pond).ok_or("MAP-117 invalid stock pond")?;
        let body = bodies.next().ok_or("MAP-117 pond missing")?;
        check_body(body, WaterKind::Pond, width, &pond.vertices, reference.bounds())?;
        if body.ceiling != reference.ceiling() || body.ripple_limit != reference.ripple_limit() {
            return Err("MAP-117 pond ceiling or ripple limit differs");
        }
        for (i, stock) in pond.vertices.iter().enumerate() {
            let actual = &body.vertices[(i / width) * width + width - 1 - i % width];
            if !close(actual.position, coordinates::point(reference.vertices()[i]))
                || actual.colour != stock.colour
                || actual.uv != stock.uv0
                || actual.bob_offset != 0.0
                || actual.bob_dir != 0
            {
                return Err("MAP-117 pond vertex differs");
            }
        }
        result.count("MAP-117 pond bodies", 1);
        result.count("MAP-117 pond vertices", body.vertices.len());
        result.count("MAP-117 pond triangles", body.triangles().count());
        result.count(
            "MAP-117 pond grids with non-front-facing triangles",
            usize::from(!pond_front_faces(reference.vertices(), width)),
        );
    }
    if bodies.next().is_some() {
        return Err("MAP-116 or MAP-117 extra water body");
    }
    Ok(())
}

fn check_body(
    body: &WaterBody,
    kind: WaterKind,
    width: usize,
    stock: &[Vertex],
    bounds: water::Sphere,
) -> Check {
    if body.kind != kind
        || usize::from(body.columns) != width
        || body.vertices.len() != stock.len()
        || !close(body.bounds.centre, coordinates::point(bounds.centre))
        || body.bounds.radius != bounds.radius
        || (kind == WaterKind::River && body.caustics != terrain::CAUSTICS_ID)
    {
        return Err("MAP-116 or MAP-117 water header differs");
    }
    Ok(())
}

fn pond_front_faces(vertices: &[[f32; 3]], width: usize) -> bool {
    // With columns reversed, the two CS triangles use the other stock diagonal.
    let signed_area = |[a, b, c]: [[f32; 3]; 3]| {
        let [[ax, _, az], [bx, _, bz], [cx, _, cz]] = [a, b, c].map(|v| v.map(f64::from));
        (bx - ax) * (cz - az) - (bz - az) * (cx - ax)
    };
    vertices
        .chunks_exact(width)
        .zip(vertices.chunks_exact(width).skip(1))
        .all(|(upper, lower)| {
            upper.windows(2).zip(lower.windows(2)).all(|(upper, lower)| {
                signed_area([lower[1], upper[1], upper[0]]) > 0.0
                    && signed_area([lower[1], upper[0], lower[0]]) > 0.0
            })
        })
}

fn close<const N: usize>(a: [f32; N], b: [f32; N]) -> bool {
    a.into_iter().zip(b).all(|(a, b)| (a - b).abs() <= EPSILON)
}

fn length(vector: [f32; 3]) -> f32 {
    vector.into_iter().map(|value| value * value).sum::<f32>().sqrt()
}
