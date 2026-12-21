use cs_formats::{
    terrain::{ColourMap, LightMap},
    texture::{
        self, AlphaHint, ColorSpace, Metadata, Packed16, Payload, PixelFormat, Supercompression, TextureInfo,
        TextureShape, WriteTexture,
    },
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    terrain::{TILES_PER_PATCH, tct, tlt},
    textures::dxt::Format,
};

use crate::{
    asset::Asset,
    plugin::{Converted, FormatResult},
};

const COLOUR_SIDE: u32 = 128;
const LIGHT_BLOCK_SIDE: usize = 32;
const LIGHT_LEVELS: usize = 4;
const TEXELS_PER_CELL: usize = 8;

pub(super) fn colour(
    stem: &str,
    source: &str,
    patches: usize,
    map: &tct::ColourMap,
    output: &mut Converted,
) -> FormatResult<ColourMap> {
    let side = map.records_per_side;
    if side != patches.div_ceil(tct::PATCHES_PER_RECORD) || !patches.is_multiple_of(tct::PATCHES_PER_RECORD) {
        return Err("colour-map grid does not align with terrain patches".into());
    }
    let mut records = Vec::with_capacity(map.records.len());
    for row in 0..side {
        let z = side - 1 - row;
        for x in 0..side {
            let record = &map.records[x * side + z];
            if record
                .levels
                .first()
                .is_none_or(|level| level.layout.width != COLOUR_SIDE || level.layout.height != COLOUR_SIDE)
            {
                return Err("expected a 128x128 colour-map record".into());
            }
            let id = format!("{stem}.cmap.{x}_{row}.ktx2");
            // Q-2119 (51c §3.2): a record in another 51a format (1.097's DXT1) converts as any stock texture does:
            // the stored chain, the fallback copy dropped. A texel with alpha 0 is reported.
            if record.format != Format::A1R5G5B5 {
                let transparent = transparent_texels(record);
                if transparent > 0 {
                    output.deviations.push(crate::plugin::DeviationNote {
                        requirement: "MAP-114".into(),
                        reason: format!(
                            "colour-map record {x}_{row} has {transparent} texels with alpha 0 (Q-2119)"
                        ),
                    });
                }
                output
                    .assets
                    .push(crate::texture::convert_dxt(id.parse()?, source, record)?);
                records.push(id);
                continue;
            }
            // The stock top row is already at maximum stock Z, which mirrors to minimum CS Z.
            let mips = record
                .levels
                .iter()
                .map(|level| {
                    level
                        .bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .flat_map(|&word| {
                            texture::expand_packed_pixel(Packed16::A1R5G5B5, u16::from_le_bytes(word))
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            output.assets.push(write_texture(
                &id,
                COLOUR_SIDE,
                PixelFormat::Rgba8,
                ColorSpace::Srgb,
                AlphaHint::Mask,
                Some(&format!("cs-convert: {source}")),
                &mips,
            )?);
            records.push(id);
        }
    }
    Ok(ColourMap {
        patches_per_record: tct::PATCHES_PER_RECORD as u16,
        records_per_side: side as u16,
        records,
    })
}

pub(super) fn light(
    stem: &str,
    patches: usize,
    map: &tlt::LightMap,
    output: &mut Converted,
) -> FormatResult<LightMap> {
    if map.patches_per_side != patches {
        return Err("light-map grid does not match terrain patches".into());
    }
    let side = patches * TILES_PER_PATCH * TEXELS_PER_CELL;
    let mut mips: Vec<_> = (0..LIGHT_LEVELS)
        .map(|level| vec![0; 2 * (side >> level).pow(2)])
        .collect();
    for block in &map.blocks {
        let px = block.patch_index % patches;
        let pz = block.patch_index / patches;
        for entry in &block.entries {
            let record = &entry.texture;
            if record.format != Format::A4R4G4B4 || record.levels.len() != LIGHT_LEVELS {
                return Err("expected A4R4G4B4 light-map record with four levels".into());
            }
            for (level, (mip, stored)) in mips.iter_mut().zip(&record.levels).enumerate() {
                let edge = LIGHT_BLOCK_SIDE >> level;
                if stored.layout.width as usize != edge || stored.layout.height as usize != edge {
                    return Err("light-map mip has the wrong dimensions".into());
                }
                let atlas = side >> level;
                let x = (2 * px + entry.sub_x) * edge;
                let z = atlas - (2 * pz + entry.sub_z + 1) * edge;
                // Stock texture row zero is already at +Z, which mirrors to the atlas's minimum Z.
                for (row, source) in stored.bytes.chunks_exact(edge * 2).enumerate() {
                    let start = 2 * ((z + row) * atlas + x);
                    mip[start..start + 2 * edge].copy_from_slice(source);
                }
            }
        }
    }
    let texture = format!("{stem}.light.ktx2");
    output.assets.push(write_texture(
        &texture,
        side as u32,
        PixelFormat::Packed16(Packed16::A4R4G4B4),
        ColorSpace::Srgb,
        AlphaHint::Blend,
        None,
        &mips,
    )?);
    Ok(LightMap {
        texture,
        texels_per_cell: TEXELS_PER_CELL as u8,
        used_texels: 6,
        darkness: 1.0,
    })
}

/// The texels of a DXT1 record's stored chain that are transparent: index 3 of a block whose first colour does not
/// exceed its second (the three-colour mode). Other formats are not counted.
fn transparent_texels(record: &ko_formats::textures::dxt::Record) -> usize {
    if record.format != Format::Dxt1 {
        return 0;
    }
    record
        .levels
        .iter()
        .flat_map(|level| {
            level
                .bytes
                .get(..level.layout.byte_len)
                .unwrap_or_default()
                .as_chunks::<8>()
                .0
        })
        .filter(|block| u16::from_le_bytes([block[0], block[1]]) <= u16::from_le_bytes([block[2], block[3]]))
        .map(|block| {
            let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
            (0..16).filter(|texel| (indices >> (2 * texel)) & 3 == 3).count()
        })
        .sum()
}

fn write_texture(
    id: &str,
    side: u32,
    format: PixelFormat,
    color_space: ColorSpace,
    alpha: AlphaHint,
    source: Option<&str>,
    levels: &[Vec<u8>],
) -> FormatResult<Asset> {
    let bytes = texture::write(&WriteTexture {
        info: TextureInfo {
            width: side,
            height: side,
            shape: TextureShape::D2,
            payload: Payload::Native(format),
            color_space,
            color_primaries: 1,
            premultiplied_alpha: false,
            metadata: Metadata {
                alpha: Some(alpha),
                orientation: Some("rd"),
                source,
                ..Metadata::default()
            },
        },
        supercompression: Supercompression::None,
        levels: &levels.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        global_data: &[],
    })?;
    Ok(Asset {
        id: id.parse()?,
        kind: AssetKind::Texture,
        role: Role::Client,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q-2119 (51c §3.2): a DXT1 colour-map record converts as stored, to BC1 with its fallback copy dropped, and its
    /// transparent texels are reported.
    #[test]
    fn map_114_a_dxt1_colour_map_converts_as_stored_q_2119() {
        let mut bytes = 0_u32.to_le_bytes().to_vec();
        bytes.extend(b"NTF\x03");
        for field in [COLOUR_SIDE, COLOUR_SIDE, u32::from_le_bytes(*b"DXT1"), 0] {
            bytes.extend(field.to_le_bytes());
        }
        let blocks = (COLOUR_SIDE / 4).pow(2) as usize;
        // The first block is in the three-colour mode with two transparent texels; the rest are opaque.
        bytes.extend([0, 0, 0xff, 0xff, 0b1111, 0, 0, 0]);
        for _ in 1..blocks {
            bytes.extend([0xff, 0xff, 0, 0, 0b1111, 0, 0, 0]);
        }
        bytes.resize(bytes.len() + (COLOUR_SIDE as usize / 2).pow(2) * 2, 0x7f);
        let stock = tct::read(&bytes).unwrap();
        let mut output = Converted::default();
        let map = colour("synthetic", "synthetic.tct", 4, &stock, &mut output).unwrap();
        assert_eq!(map.records, ["synthetic.cmap.0_0.ktx2"]);
        let written = texture::read(&output.assets[0].bytes).unwrap();
        assert_eq!(written.info().payload, Payload::Native(PixelFormat::Bc1Rgba));
        assert_eq!(written.levels().len(), 1);
        let reasons: Vec<_> = output
            .deviations
            .iter()
            .map(|note| note.reason.as_str())
            .collect();
        assert_eq!(
            reasons,
            ["colour-map record 0_0 has 2 texels with alpha 0 (Q-2119)"]
        );
    }

    #[test]
    fn t_conv_01_map_114_ter_021_022_sample_stored_colour_map_texels() {
        const CELLS: u32 = 32;
        const RECORDS: u32 = 2;
        const SIZE: u32 = COLOUR_SIDE;
        let mut bytes = Vec::new();
        for record in 0..RECORDS * RECORDS {
            bytes.extend(0_u32.to_le_bytes());
            bytes.extend(b"NTF\x03");
            for field in [SIZE, SIZE, 25, 0] {
                bytes.extend(field.to_le_bytes());
            }
            for row in 0..SIZE {
                for column in 0..SIZE {
                    bytes.extend(((record << 14 | row << 7 | column) as u16).to_le_bytes());
                }
            }
        }
        let stock = tct::read(&bytes).unwrap();
        let mut output = Converted::default();
        let map = colour("synthetic", "synthetic.tct", 8, &stock, &mut output).unwrap();

        let inset = |t: f32| (126.0 * t + 1.0) / 128.0;
        let texel_index = |[u, v]: [f32; 2]| {
            let texel = |t| (t * SIZE as f32) as usize;
            texel(v) * SIZE as usize + texel(u)
        };
        for a in 0..RECORDS {
            for b in 0..RECORDS {
                let stock_texels = stock.records[(a * RECORDS + b) as usize].levels[0]
                    .bytes
                    .as_chunks::<2>()
                    .0;
                let cs_row = RECORDS - 1 - b;
                let id = &map.records[(cs_row * RECORDS + a) as usize];
                let asset = output
                    .assets
                    .iter()
                    .find(|asset| asset.id.as_str() == id)
                    .unwrap();
                let image = texture::read(&asset.bytes).unwrap();
                let cs_texels = image.levels()[0].stored_bytes.as_chunks::<4>().0;
                let assert_texel = |cs_uv, stock_uv| {
                    let word = u16::from_le_bytes(stock_texels[texel_index(stock_uv)]);
                    assert_eq!(
                        cs_texels[texel_index(cs_uv)],
                        texture::expand_packed_pixel(Packed16::A1R5G5B5, word),
                        "record ({a}, {b}) at stock UV {stock_uv:?}"
                    );
                };
                for x in 0..CELLS {
                    for z in 0..CELLS {
                        let cell = [a * CELLS + x, (RECORDS - b) * CELLS - 1 - z];
                        let level_one = map.cell_uvs(cell, SIZE, true).unwrap();
                        let step = 1.0 / CELLS as f32;
                        let left = inset(x as f32 * step);
                        let bottom = inset((CELLS - z) as f32 * step);
                        let right = inset(left + step);
                        let top = inset(bottom - step);
                        let stock_level_one = [[left, top], [right, top], [left, bottom], [right, bottom]];
                        let record = [a as u16, cs_row as u16];
                        for (corner, [dx, dz]) in [[0, 1], [1, 1], [0, 0], [1, 0]].into_iter().enumerate() {
                            // At a boundary, evaluate the sample within the cell's own record.
                            let sample = [cell[0] + dx, RECORDS * CELLS - (b * CELLS + z + dz)];
                            let cs_uv = map.sample_uv(record, sample, SIZE).unwrap();
                            let stock_uv = [
                                inset((x + dx) as f32 * step),
                                inset((CELLS - z - dz) as f32 * step),
                            ];
                            assert_texel(cs_uv, stock_uv);
                            assert_texel(level_one[corner], stock_level_one[corner]);
                        }
                    }
                }
            }
        }
    }
}
