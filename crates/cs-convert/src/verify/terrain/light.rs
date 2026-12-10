use cs_formats::{
    terrain::Terrain,
    texture::{self, Packed16, Payload, PixelFormat, Supercompression, TextureShape},
};
use ko_formats::{
    terrain::{TILES_PER_PATCH, tlt},
    textures::dxt::Format,
};

use crate::{index::ClientIndex, terrain::read_stock_light};

use super::{Check, Package, Verification};

pub(super) fn check(
    index: &ClientIndex,
    package: &Package,
    source: &str,
    terrain: &Terrain,
    result: &mut Verification,
) -> Check {
    let Some(file) = index.lookup(source) else {
        return if terrain.light_map.is_none() {
            Ok(())
        } else {
            Err("MAP-115 unexpected light map without a stock companion")
        };
    };
    let stock = read_stock_light(
        index
            .open(file.key())
            .map_err(|_| "MAP-115 stock light map unreadable")?,
    )
    .map_err(|_| "MAP-115 stock light map invalid")?;
    let map = terrain.light_map.as_ref().ok_or("MAP-115 missing light map")?;
    if (map.texels_per_cell, map.used_texels, map.darkness) != (8, 6, 1.0) {
        return Err("MAP-115 light-map parameters differ");
    }
    let cells = terrain.header.samples_per_side - 1;
    if cells as usize != stock.patches_per_side * TILES_PER_PATCH {
        return Err("MAP-115 stock light-map grid differs from terrain grid");
    }
    let side = cells * u32::from(map.texels_per_cell);
    let id = map.texture.parse().map_err(|_| "MAP-115 invalid atlas ID")?;
    let bytes = package.read(&id)?;
    let atlas = texture::read(&bytes).map_err(|_| "MAP-115 invalid KTX2 atlas")?;
    let info = atlas.info();
    if (info.width, info.height, info.shape) != (side, side, TextureShape::D2)
        || info.payload != Payload::Native(PixelFormat::Packed16(Packed16::A4R4G4B4))
        || info.premultiplied_alpha
        || atlas.supercompression() != Supercompression::None
        || atlas.levels().len() != 4
    {
        return Err("MAP-115 atlas dimensions, format or mip count differ");
    }
    for (level, mip) in atlas.levels().iter().enumerate() {
        check_level(&stock, level, mip.stored_bytes.as_chunks::<2>().0, result)?;
    }
    result.count("MAP-115 light-map atlases", 1);
    Ok(())
}

fn check_level(stock: &tlt::LightMap, level: usize, atlas: &[[u8; 2]], result: &mut Verification) -> Check {
    let edge = 32 >> level;
    let quarters = 2 * stock.patches_per_side;
    let side = quarters * edge;
    let (mut stored, mut empty, mut mismatches, mut boundary_taps) = (0, 0, 0, 0);
    for row in 0..quarters {
        // Walk atlas rows toward +Z. Stock quarter rows run in the opposite direction.
        let qz = quarters - 1 - row;
        for column in 0..quarters {
            let entry = stock.block(column / 2, qz / 2).and_then(|patch| {
                patch
                    .entries
                    .iter()
                    .find(|entry| (entry.sub_x, entry.sub_z) == (column % 2, qz % 2))
            });
            let expected = if let Some(entry) = entry {
                let record = &entry.texture;
                let mip = record.levels.get(level).ok_or("MAP-115 stock mip missing")?;
                if record.format != Format::A4R4G4B4
                    || record.levels.len() != 4
                    || (mip.layout.width as usize, mip.layout.height as usize) != (edge, edge)
                {
                    return Err("MAP-115 stock mip format or dimensions differ");
                }
                stored += edge * edge;
                Some(mip.bytes.as_chunks::<2>().0)
            } else {
                empty += edge * edge;
                None
            };
            let (x, z) = (column * edge, row * edge);
            for dz in 0..edge {
                for dx in 0..edge {
                    let pixel = expected.map_or([0; 2], |mip| mip[dz * edge + dx]);
                    mismatches += usize::from(atlas[(z + dz) * side + x + dx] != pixel);
                }
            }
            // The one-texel base inset is half a texel at mip 1. At mips 2 and 3 a
            // bilinear tap can reach one texel past a quarter edge, including diagonals.
            if level >= 2 {
                boundary_taps += count_boundary_taps(atlas, side, x, z, edge);
            }
        }
    }
    result.count("MAP-115 stored light-map texels", stored);
    result.count("MAP-115 empty light-map texels", empty);
    result.count("MAP-115 differing light-map boundary taps", boundary_taps);
    result.fail("MAP-115 light-map texels differ", mismatches);
    Ok(())
}

fn count_boundary_taps(atlas: &[[u8; 2]], side: usize, x: usize, z: usize, edge: usize) -> usize {
    let mut count = 0;
    let end_x = x + edge;
    let end_z = z + edge;
    for row in z.saturating_sub(1)..=end_z.min(side - 1) {
        for column in x.saturating_sub(1)..=end_x.min(side - 1) {
            if (z..end_z).contains(&row) && (x..end_x).contains(&column) {
                continue;
            }
            // Mirroring within the stock quarter repeats its nearest edge texel at this tap.
            let mirrored = row.clamp(z, end_z - 1) * side + column.clamp(x, end_x - 1);
            count += usize::from(atlas[row * side + column] != atlas[mirrored]);
        }
    }
    count
}
