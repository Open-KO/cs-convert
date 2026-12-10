//! Patch-indexed light-map texture blocks (.tlt), indexed px + P * pz.

use super::{Error, MAX_PATCHES_PER_SIDE, binary::Fields};
use crate::textures::dxt;

#[derive(Debug)]
pub struct LightMap {
    pub version: i32,
    pub patches_per_side: usize,
    pub block_offsets: Vec<i32>,
    /// Blocks in file order. Their patch indices refer into the z-outer offset table.
    pub blocks: Vec<Block>,
}

#[derive(Debug)]
pub struct Block {
    pub patch_index: usize,
    pub offset: usize,
    pub entries: Vec<Entry>,
}

#[derive(Debug)]
pub struct Entry {
    pub sub_x: usize,
    pub sub_z: usize,
    pub texture: dxt::Record,
}

impl LightMap {
    pub fn block(&self, px: usize, pz: usize) -> Option<&Block> {
        let side = self.patches_per_side;
        if px >= side || pz >= side {
            return None;
        }
        let offset = usize::try_from(*self.block_offsets.get(pz.checked_mul(side)?.checked_add(px)?)?)
            .ok()
            .filter(|offset| *offset != 0)?;
        let index = self
            .blocks
            .binary_search_by_key(&offset, |block| block.offset)
            .ok()?;
        self.blocks.get(index)
    }
}

/// Infer the offset table boundary from the first block, or EOF if all offsets are nonpositive.
pub fn read(bytes: &[u8]) -> Result<LightMap, Error> {
    let mut fields = Fields::new(bytes)?;
    fields.i32("light-map version")?;
    let mut boundary = bytes.len();
    let mut cursor = 4;
    while cursor < boundary {
        if cursor >= 4 + 4 * MAX_PATCHES_PER_SIDE * MAX_PATCHES_PER_SIDE {
            return Err(fields.invalid("light-map grid", "reader grid limit exceeded"));
        }
        let offset = fields.i32("light-map offset")?;
        cursor += 4;
        if offset > 0 {
            boundary = boundary.min(offset as usize);
            if boundary < cursor {
                return Err(fields.invalid("light-map offset", "invalid offset table boundary"));
            }
        }
    }
    if cursor != boundary {
        return Err(fields.invalid("light-map offset", "unaligned offset table boundary"));
    }
    let count = (cursor - 4) / 4;
    let side = count.isqrt();
    if side * side != count {
        return Err(fields.invalid("light-map grid", "offset count does not form a square grid"));
    }
    read_for_terrain(bytes, side)
}

pub fn read_for_terrain(bytes: &[u8], patches_per_side: usize) -> Result<LightMap, Error> {
    let mut fields = Fields::new(bytes)?;
    let version = fields.i32("light-map version")?;
    if patches_per_side > MAX_PATCHES_PER_SIDE {
        return Err(fields.invalid("light-map grid", "reader grid limit exceeded"));
    }
    let count = patches_per_side * patches_per_side;
    fields.ensure_items(count, 4, "light-map table")?;
    let table_end = 4 + count * 4;
    let mut block_offsets = Vec::with_capacity(count);
    let mut ordered = Vec::new();
    for patch_index in 0..count {
        let offset = fields.i32("light-map offset")?;
        if offset > 0 {
            let position = offset as usize;
            if !(table_end..bytes.len()).contains(&position) {
                return Err(fields.invalid("light-map offset", "outside block area"));
            }
            ordered.push((position, patch_index));
        }
        block_offsets.push(offset);
    }
    ordered.sort_unstable();
    let first = ordered.first().map_or(bytes.len(), |&(offset, _)| offset);
    if first != table_end {
        return Err(fields.invalid("light-map blocks", "gap after offset table"));
    }
    let mut texture_count = 0;
    let mut blocks = Vec::with_capacity(ordered.len());
    for (index, &(offset, patch_index)) in ordered.iter().enumerate() {
        let end = ordered.get(index + 1).map_or(bytes.len(), |&(offset, _)| offset);
        let mut block = Fields::at(&bytes[offset..end], offset);
        let entries = read_block(&mut block, &mut texture_count)?;
        block.finish("light-map block")?;
        blocks.push(Block {
            patch_index,
            offset,
            entries,
        });
    }
    Ok(LightMap {
        version,
        patches_per_side,
        block_offsets,
        blocks,
    })
}

fn read_block(fields: &mut Fields<'_>, texture_count: &mut usize) -> Result<Vec<Entry>, Error> {
    const MAX_TEXTURES: usize = 65_536;
    let count = fields.count("light-map entry count")?;
    if !(1..=4).contains(&count) {
        return Err(fields.invalid("light-map entry count", "expected one to four quarters"));
    }
    *texture_count += count;
    if *texture_count > MAX_TEXTURES {
        return Err(fields.invalid("light-map entries", "reader texture limit exceeded"));
    }
    fields.ensure_items(count, 28, "light-map entries")?;
    let mut entries = Vec::with_capacity(count);
    let mut used = [[false; 2]; 2];
    for _ in 0..count {
        let sub_x = fields.count("light-map sub x")?;
        let sub_z = fields.count("light-map sub z")?;
        if sub_x > 1 || sub_z > 1 || used[sub_x][sub_z] {
            return Err(fields.invalid("light-map quarter", "invalid or duplicate quarter"));
        }
        used[sub_x][sub_z] = true;
        entries.push(Entry {
            sub_x,
            sub_z,
            texture: fields.texture()?,
        });
    }
    Ok(entries)
}
