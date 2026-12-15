//! Stock progressive meshes (51a §4), retaining lowest-state indices and activation order.

use std::io::Read;

use super::{MeshError, Result, Vertex, bounded_bytes, indices, mesh_cursor, vertices};
use crate::text::decode_cp949;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub indices_delta: usize,
    pub positions_count: usize,
    pub vertices_delta: usize,
    /// Negative stock offsets are normalized to zero on load.
    pub positions_start: usize,
    pub collapse_target: u16,
    pub must_continue: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodEntry {
    pub distance_value: f32,
    pub vertex_count: i32,
}

#[derive(Debug, PartialEq)]
pub struct ProgressiveMesh {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
    pub min_vertices: usize,
    pub min_indices: usize,
    pub records: Vec<Record>,
    pub index_positions: Vec<usize>,
    pub lod: Vec<LodEntry>,
    pub negative_positions_starts: usize,
}

impl ProgressiveMesh {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&bounded_bytes(reader)?)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let (mesh, rest) = Self::from_prefix(bytes)?;
        if rest != 0 {
            return Err(MeshError::Invalid("unexpected trailing mesh or material bytes"));
        }
        Ok(mesh)
    }

    /// Reads a progressive mesh at the start of `bytes` that other records follow (an embedded effect mesh, 51b
    /// §5.4, before a skeletal plug's character name, §5.6), and how many bytes follow it.
    pub fn from_prefix(bytes: &[u8]) -> Result<(Self, usize)> {
        let mut input = mesh_cursor(bytes)?;
        let name_length = input.i32()?.max(0) as usize;
        if name_length >= 256 {
            return Err(MeshError::Invalid("common object name is too long"));
        }
        let name = decode_cp949(input.take(name_length)?)
            .map_err(|_| MeshError::Invalid("common object name is not CP949"))?
            .into_owned();

        let record_count = input.count()?;
        let change_count = input.count()?;
        let max_vertices = input.count()?;
        let max_indices = input.count()?;
        let min_vertices = input.count()?;
        let min_indices = input.count()?;
        if min_vertices > max_vertices || min_indices > max_indices || !min_indices.is_multiple_of(3) {
            return Err(MeshError::Invalid("invalid lowest-detail counts"));
        }

        let vertices = vertices(&mut input, max_vertices)?;
        let indices = indices(&mut input, max_indices, max_vertices)?;
        if indices[..min_indices]
            .iter()
            .any(|&index| usize::from(index) >= min_vertices)
        {
            return Err(MeshError::Invalid(
                "lowest-detail index exceeds its active vertices",
            ));
        }
        let mut active_vertices = min_vertices;
        let mut active_indices = min_indices;
        let mut changes_used = 0;
        let mut negative_positions_starts = 0;
        let records = input.records(record_count, 24, |input| {
            let indices_delta = input.count()?;
            let positions_count = input.count()?;
            let vertices_delta = input.count()?;
            let stored_start = input.i32()?;
            negative_positions_starts += usize::from(stored_start < 0);
            let positions_start = stored_start.max(0) as usize;
            let collapse_target = u16::try_from(input.i32()?)
                .map_err(|_| MeshError::Invalid("collapse target does not fit the index type"))?;
            let [must_continue, ..] = input.array::<4>()?;

            active_vertices = add_bounded(active_vertices, vertices_delta, max_vertices)?;
            active_indices = add_bounded(active_indices, indices_delta, max_indices)?;
            changes_used = add_bounded(changes_used, positions_count, change_count)?;
            add_bounded(positions_start, positions_count, change_count)?;
            if !indices_delta.is_multiple_of(3) || usize::from(collapse_target) >= max_vertices {
                return Err(MeshError::Invalid("invalid progressive record"));
            }
            if positions_count != 0 && !(1..=usize::from(u16::MAX) + 1).contains(&active_vertices) {
                return Err(MeshError::Invalid("newest vertex does not fit the index type"));
            }
            Ok(Record {
                indices_delta,
                positions_count,
                vertices_delta,
                positions_start,
                collapse_target,
                must_continue: must_continue != 0,
            })
        })?;
        if (active_vertices, active_indices, changes_used) != (max_vertices, max_indices, change_count) {
            return Err(MeshError::Invalid(
                "progressive record counts do not reach full detail",
            ));
        }
        let index_positions = input.records(change_count, 4, |input| {
            let position = input.count()?;
            if position >= max_indices {
                return Err(MeshError::Invalid(
                    "progressive rewrite is outside the index array",
                ));
            }
            Ok(position)
        })?;

        let lod_count = input.count()?;
        let mut previous = f32::NEG_INFINITY;
        let lod = input.records(lod_count, 8, |input| {
            let [distance_value] = input.floats()?;
            let vertex_count = input.i32()?;
            if distance_value < previous {
                return Err(MeshError::Invalid("LOD distances are out of order"));
            }
            previous = distance_value;
            Ok(LodEntry {
                distance_value,
                vertex_count,
            })
        })?;
        let rest = input.remaining().len();
        Ok((
            Self {
                name,
                vertices,
                indices,
                min_vertices,
                min_indices,
                records,
                index_positions,
                lod,
                negative_positions_starts,
            },
            rest,
        ))
    }
}

fn add_bounded(current: usize, added: usize, max: usize) -> Result<usize> {
    current
        .checked_add(added)
        .filter(|&total| total <= max)
        .ok_or(MeshError::Invalid("progressive count or range exceeds its array"))
}
