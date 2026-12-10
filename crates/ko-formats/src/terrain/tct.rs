//! Headerless colour-map texture grid (.tct), in x-outer order.

use super::{Error, MAX_PATCHES_PER_SIDE, binary::Fields};
use crate::textures::dxt;

pub const PATCHES_PER_RECORD: usize = 4;
const MAX_RECORDS_PER_SIDE: usize = MAX_PATCHES_PER_SIDE / PATCHES_PER_RECORD;

#[derive(Debug)]
pub struct ColourMap {
    pub records_per_side: usize,
    pub records: Vec<dxt::Record>,
}

/// Infer the square grid from the number of complete texture records.
pub fn read(bytes: &[u8]) -> Result<ColourMap, Error> {
    read_records(bytes, None)
}

pub fn read_for_terrain(bytes: &[u8], patches_per_side: usize) -> Result<ColourMap, Error> {
    read_records(bytes, Some(patches_per_side / PATCHES_PER_RECORD))
}

fn read_records(bytes: &[u8], side: Option<usize>) -> Result<ColourMap, Error> {
    let mut fields = Fields::new(bytes)?;
    let limit = side.unwrap_or(MAX_RECORDS_PER_SIDE);
    if limit > MAX_RECORDS_PER_SIDE {
        return Err(fields.invalid("colour-map grid", "reader grid limit exceeded"));
    }
    let max_records = limit * limit;
    let mut records = Vec::new();
    while fields.remaining() > 0 {
        if records.len() == max_records {
            return Err(fields.invalid("colour-map grid", "too many texture records"));
        }
        records.push(fields.texture()?);
    }
    let records_per_side = records.len().isqrt();
    if records_per_side * records_per_side != records.len()
        || side.is_some_and(|side| side != records_per_side)
    {
        return Err(fields.invalid("colour-map grid", "texture count does not match a square grid"));
    }
    Ok(ColourMap {
        records_per_side,
        records,
    })
}
