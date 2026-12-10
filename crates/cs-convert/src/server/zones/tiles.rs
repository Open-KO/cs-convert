//! Walk grid construction (MAP-257), tile-event rectangle merging (MAP-144), and MAP-312 checks.

use std::collections::BTreeSet;

use cs_formats::walk::{CELL_BLOCKED, CELL_WALKABLE, Flags, WalkGrid};
use cs_pack_core::{AssetKind, Role};
use ko_formats::server_maps::Smd;

use crate::{asset::Asset, plugin::FormatResult};

use super::ground::normalize_zero;

/// Maximum rectangles permitted per `[[warp]]` entry (ZON-101, MAP-144).
pub(crate) const MAX_RECTS_PER_WARP: usize = 256;

/// Base offset for overflow tile-event warp IDs (MAP-144).
pub(crate) const OVERFLOW_WARP_ID_BASE: u32 = 100_000;

/// Build and engine-validate a `.cswalk` asset from a parsed `.smd` file (MAP-257, SVD-020).
///
/// Stock tile `(tx, tz)` (`tx * n + tz`) maps to CS cell `(tx, n - 1 - tz)` with
/// `origin = (0, -unit * n)` and `z_high_closed = true`.
pub(crate) fn build_walk_grid(map_stem_lower: &str, smd: &Smd) -> FormatResult<Asset> {
    let n = smd.grid_size;
    let n_u32 = u32::try_from(n)?;
    let origin = [0.0_f32, normalize_zero(-(n as f32) * smd.grid_unit)];
    let mut cells = vec![CELL_BLOCKED; n * n];
    for tx in 0..n {
        for tz in 0..n {
            let value = smd.tiles[tx * n + tz];
            let j = n - 1 - tz;
            cells[j * n + tx] = if value == 0 { CELL_BLOCKED } else { CELL_WALKABLE };
        }
    }
    let grid = WalkGrid::new(
        origin,
        smd.grid_unit,
        n_u32,
        n_u32,
        Flags { z_high_closed: true },
        cells,
    )?;
    let bytes = grid.to_bytes()?;
    cs_formats::walk::validate(&bytes)?;
    let id = format!("zones/{map_stem_lower}.cswalk").parse()?;
    Ok(Asset {
        id,
        kind: AssetKind::Zone,
        role: Role::Server,
        bytes,
    })
}

/// Merge all `.smd` tiles holding `event_num` into non-overlapping CS world rectangles
/// `[min_x, min_z, max_x, max_z]` using a greedy row-major scan (MAP-144).
///
/// Stock tile `(tx, tz)` covers x in `[tx * unit, (tx + 1) * unit]` and mirrored z in
/// `[-(tz + 1) * unit, -tz * unit]`.
pub(crate) fn merge_event_tile_rects(smd: &Smd, event_num: i16) -> Vec<[f32; 4]> {
    let n = smd.grid_size;
    let u = smd.grid_unit;
    let mut visited = vec![false; n * n];
    let mut rects = Vec::new();

    for tz in 0..n {
        for tx in 0..n {
            if visited[tz * n + tx] || smd.tiles[tx * n + tz] != event_num {
                continue;
            }
            // Extend right along row `tz`.
            let mut tx_end = tx + 1;
            while tx_end < n && !visited[tz * n + tx_end] && smd.tiles[tx_end * n + tz] == event_num {
                tx_end += 1;
            }
            // Extend down across subsequent rows `tz_end`.
            let mut tz_end = tz + 1;
            'rows: while tz_end < n {
                for x in tx..tx_end {
                    if visited[tz_end * n + x] || smd.tiles[x * n + tz_end] != event_num {
                        break 'rows;
                    }
                }
                tz_end += 1;
            }
            for z in tz..tz_end {
                for x in tx..tx_end {
                    visited[z * n + x] = true;
                }
            }
            let min_x = normalize_zero(tx as f32 * u);
            let max_x = normalize_zero(tx_end as f32 * u);
            let min_z = normalize_zero(-(tz_end as f32 * u));
            let max_z = normalize_zero(-(tz as f32 * u));
            rects.push([min_x, min_z, max_x, max_z]);
        }
    }

    rects
}

/// Assign deterministic warp IDs to chunks of at most 256 rectangles for one tile event (MAP-144).
///
/// Chunk 0 uses `event_num` unless already taken in `used_ids` (in which case it takes the
/// `k = 0` overflow slot `100_000 + event_num * 10`). Further chunks `k = 1, 2, ...` take
/// `100_000 + event_num * 10 + k`. If unusually fragmented adjacent events share
/// a preferred overflow ID, take the next free ID in event order.
pub(crate) fn allocate_tile_warp_ids(
    event_num: u32,
    chunk_count: usize,
    used_ids: &mut BTreeSet<u32>,
) -> FormatResult<Vec<u32>> {
    let mut ids = Vec::with_capacity(chunk_count);
    for chunk_index in 0..chunk_count {
        let mut candidate = if chunk_index == 0 && !used_ids.contains(&event_num) {
            event_num
        } else {
            let k = u32::try_from(chunk_index)?;
            OVERFLOW_WARP_ID_BASE
                .checked_add(
                    event_num
                        .checked_mul(10)
                        .and_then(|v| v.checked_add(k))
                        .ok_or("overflow tile-event warp ID")?,
                )
                .ok_or("overflow tile-event warp ID")?
        };
        while !used_ids.insert(candidate) {
            candidate = candidate.checked_add(1).ok_or("overflow tile-event warp ID")?;
        }
        ids.push(candidate);
    }
    Ok(ids)
}

/// Return the active event number on the stock tile covering CS world point `(cs_x, cs_z)`, if any.
pub(crate) fn active_event_at_point(
    smd: &Smd,
    active_events: &BTreeSet<i16>,
    cs_x: f32,
    cs_z: f32,
) -> Option<i16> {
    if active_events.is_empty() {
        return None;
    }
    let stock_x = f64::from(cs_x);
    let stock_z = f64::from(-cs_z);
    if stock_x < 0.0 || stock_z < 0.0 {
        return None;
    }
    let u = f64::from(smd.grid_unit);
    let tx = (stock_x / u).floor() as usize;
    let tz = (stock_z / u).floor() as usize;
    let tile = smd.tile(tx, tz)?;
    active_events.contains(&tile).then_some(tile)
}

/// Return all active event numbers touched by a stock respawn rectangle
/// `[x, x + lx] × [z, z + lz]` (inclusive whole-metre bounds, MAP-258 / MAP-312).
pub(crate) fn active_events_in_stock_rect(
    smd: &Smd,
    active_events: &BTreeSet<i16>,
    x: i32,
    z: i32,
    lx: i32,
    lz: i32,
) -> BTreeSet<i16> {
    let mut hits = BTreeSet::new();
    if active_events.is_empty() {
        return hits;
    }
    let x = f64::from(x);
    let z = f64::from(z);
    let end_x = x + f64::from(lx);
    let end_z = z + f64::from(lz);
    let min_x = x.min(end_x);
    let max_x = x.max(end_x);
    let min_z = z.min(end_z);
    let max_z = z.max(end_z);
    if max_x < 0.0 || max_z < 0.0 {
        return hits;
    }
    let u = f64::from(smd.grid_unit);
    let tx_min = (min_x.max(0.0) / u).floor() as usize;
    let tx_max = ((max_x / u).floor() as usize).min(smd.grid_size.saturating_sub(1));
    let tz_min = (min_z.max(0.0) / u).floor() as usize;
    let tz_max = ((max_z / u).floor() as usize).min(smd.grid_size.saturating_sub(1));
    for tx in tx_min..=tx_max {
        for tz in tz_min..=tz_max {
            if let Some(tile) = smd.tile(tx, tz)
                && active_events.contains(&tile)
            {
                hits.insert(tile);
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_overflow_ids_are_unique() {
        let mut used = BTreeSet::from([110_022]);
        let first = allocate_tile_warp_ids(1001, 12, &mut used).unwrap();
        assert_eq!(first[11], 110_021);
        let second = allocate_tile_warp_ids(1002, 2, &mut used).unwrap();
        assert_eq!(second, [1002, 110_023]);
    }
}
