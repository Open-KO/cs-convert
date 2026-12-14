//! MAP-266 numeric verification checks for spawns and walk grids.

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::{
    walk::WalkGrid,
    zone_server::{SpawnArea, ZoneServer},
};
use ko_formats::{server_export::ServerExport, server_maps::Smd};

use super::{NPC_TEMPLATE_OFFSET, ZoneNumbering, int_cell, parse_spawn_path, text_cell};

/// Number of seeded random points tested per walk grid (MAP-266).
pub const WALK_GRID_SAMPLE_COUNT: usize = 10_000;

/// Summary of a MAP-266 walk-grid check for one `.smd` / `.cswalk` pair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WalkGridCheck {
    pub tested_points: usize,
    pub boundary_points: usize,
    pub out_of_bounds_points: usize,
    pub mismatches: usize,
}

/// Summary of a MAP-266 spawn mirror-back check across converted zones.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpawnMirrorCheck {
    pub checked_spawns: usize,
    pub checked_paths: usize,
    pub checked_confines: usize,
    pub omitted_confines: usize,
    pub mismatches: usize,
}

/// MAP-266: verify that `walk_bytes` matches `smd`'s tile walkability at 10,000 seeded random
/// points (including tile corners, edges, near-boundary points, and out-of-bounds checks).
pub fn check_walk_grid(smd: &Smd, walk_bytes: &[u8]) -> Result<WalkGridCheck, String> {
    let grid = WalkGrid::from_slice(walk_bytes).map_err(|err| format!("invalid .cswalk: {err}"))?;
    let n = smd.grid_size;
    let u = smd.grid_unit;
    if grid.header.columns as usize != n
        || grid.header.rows as usize != n
        || grid.header.cell_size != u
        || grid.header.origin != [0.0, -(n as f32 * u)]
        || !grid.header.flags.z_high_closed
    {
        return Err("walk grid header does not match MAP-257".into());
    }

    let extent = n as f32 * u;
    struct Lcg(u32);
    impl Lcg {
        fn next_u32(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.0
        }
        fn next_unit(&mut self) -> f32 {
            (self.next_u32() >> 8) as f32 / 16_777_216.0
        }
    }
    let mut rng = Lcg(0x51a7_9b23);

    let mut tested_points = 0usize;
    let mut boundary_points = 0usize;
    let mut mismatches = 0usize;

    // Check the complete cell array as well as point-to-cell indexing.
    for tx in 0..n {
        for tz in 0..n {
            let expected = smd.tiles[tx * n + tz] != 0;
            let actual = grid.cells[(n - 1 - tz) * n + tx] != 0;
            mismatches += usize::from(expected != actual);
        }
    }

    for sample in 0..WALK_GRID_SAMPLE_COUNT {
        let (x, z, is_boundary) = match sample % 10 {
            // Exact tile corner (tx * u, tz * u)
            0 => {
                let tx = (rng.next_u32() as usize) % n;
                let tz = (rng.next_u32() as usize) % n;
                (tx as f32 * u, tz as f32 * u, true)
            }
            // Exact x tile boundary, random z
            1 => {
                let tx = (rng.next_u32() as usize) % n;
                let z = rng.next_unit() * extent;
                (tx as f32 * u, z, true)
            }
            // Random x, exact z tile boundary
            2 => {
                let x = rng.next_unit() * extent;
                let tz = (rng.next_u32() as usize) % n;
                (x, tz as f32 * u, true)
            }
            // Just below/above tile boundaries
            3 => {
                let tx = ((rng.next_u32() as usize) % n).max(1);
                let tz = ((rng.next_u32() as usize) % n).max(1);
                let eps = 1e-3_f32.min(u * 0.25);
                let dx = if rng.next_u32() & 1 == 0 { -eps } else { eps };
                let dz = if rng.next_u32() & 1 == 0 { -eps } else { eps };
                (
                    (tx as f32 * u + dx).clamp(0.0, extent.next_down()),
                    (tz as f32 * u + dz).clamp(0.0, extent.next_down()),
                    true,
                )
            }
            // Uniform interior random point in [0, n * u)^2
            _ => {
                let x = (rng.next_unit() * extent).min(extent.next_down());
                let z = (rng.next_unit() * extent).min(extent.next_down());
                (x, z, false)
            }
        };

        let tx = (f64::from(x) / f64::from(u)).floor() as usize;
        let tz = (f64::from(z) / f64::from(u)).floor() as usize;
        let stock_walkable = smd.tile(tx, tz).is_some_and(|v| v != 0);
        let cs_walkable = grid.is_walkable([x, -z]);
        if stock_walkable != cs_walkable {
            mismatches += 1;
        }
        tested_points += 1;
        boundary_points += usize::from(is_boundary);
    }

    // Out-of-bounds points must always be blocked.
    let oob_points = [
        [-0.01_f32, 0.0_f32],
        [0.0, 0.01], // stock z = -0.01
        [extent, -0.5],
        [0.5, -extent],
        [-10.0, 10.0],
        [extent + 4.0, -(extent + 4.0)],
    ];
    for point in oob_points {
        if grid.is_walkable(point) {
            mismatches += 1;
        }
    }

    Ok(WalkGridCheck {
        tested_points,
        boundary_points,
        out_of_bounds_points: oob_points.len(),
        mismatches,
    })
}

/// MAP-266: verify that every emitted spawn's `area`, `path`, and `confine` mirror back exactly
/// to the source `K_NPCPOS` row.
pub fn check_spawns(
    export: &ServerExport,
    zones: &ZoneNumbering,
    kept_templates: &BTreeSet<u32>,
    failed_smd_zones: &BTreeSet<u16>,
    zone_servers: &BTreeMap<u16, ZoneServer>,
) -> Result<SpawnMirrorCheck, String> {
    let npcpos = export.tables.get("K_NPCPOS").ok_or("missing K_NPCPOS table")?;
    let mut next_index: BTreeMap<u16, usize> = BTreeMap::new();
    let mut check = SpawnMirrorCheck {
        checked_spawns: 0,
        checked_paths: 0,
        checked_confines: 0,
        omitted_confines: 0,
        mismatches: 0,
    };

    for row in &npcpos.rows {
        let act_type = int_cell(npcpos, row, "ActType");
        let regen_type = int_cell(npcpos, row, "RegenType");
        let num_npc = int_cell(npcpos, row, "NumNPC");
        let reg_time = int_cell(npcpos, row, "RegTime");
        let npc_id_i32 = int_cell(npcpos, row, "NpcID");
        let zone_id_i32 = int_cell(npcpos, row, "ZoneID");
        // SVD-112 (Q-1836): 4 and 104 reach here only from a ko1298 source, as standing spawns.
        if !matches!(act_type, 0..=4 | 100..=104)
            || !(0..=2).contains(&regen_type)
            || !(1..=1_000).contains(&num_npc)
            || !(0..=86_400).contains(&reg_time)
        {
            continue;
        }
        let Some(stock_npc_id) = u32::try_from(npc_id_i32).ok().filter(|&id| id >= 1) else {
            continue;
        };
        let template = if act_type >= 100 {
            NPC_TEMPLATE_OFFSET + stock_npc_id
        } else {
            stock_npc_id
        };
        if !kept_templates.contains(&template) {
            continue;
        }
        let Ok(stock_zone) = u16::try_from(zone_id_i32) else {
            continue;
        };
        if failed_smd_zones.contains(&stock_zone) {
            continue;
        }
        let Some(cs_zone) = zones.resolve_converted(stock_zone) else {
            continue;
        };
        let Some(server) = zone_servers.get(&cs_zone) else {
            continue;
        };
        let move_code = act_type % 100;
        let dot_cnt = int_cell(npcpos, row, "DotCnt");
        let path_str = text_cell(npcpos, row, "path");
        let has_path = matches!(move_code, 2 | 3);
        if has_path && parse_spawn_path(dot_cnt, path_str).is_err() {
            continue;
        }

        let idx = next_index.entry(cs_zone).or_insert(0);
        let Some(spawn) = server.spawns.get(*idx) else {
            return Err(format!(
                "zone {cs_zone} missing spawn #{idx} for K_NPCPOS line {}",
                row.line
            ));
        };
        *idx += 1;
        check.checked_spawns += 1;

        if spawn.template != template {
            check.mismatches += 1;
        }

        // Mirror area back to [LeftX, TopZ, RightX, BottomZ].
        let left_x = int_cell(npcpos, row, "LeftX") as f32;
        let top_z = int_cell(npcpos, row, "TopZ") as f32;
        let right_x = int_cell(npcpos, row, "RightX") as f32;
        let bottom_z = int_cell(npcpos, row, "BottomZ") as f32;
        match spawn.area {
            Some(SpawnArea::Rect {
                rect: [x1, z1, x2, z2],
            }) => {
                if [x1, -z1, x2, -z2] != [left_x, top_z, right_x, bottom_z] {
                    check.mismatches += 1;
                }
            }
            _ => check.mismatches += 1,
        }

        // Mirror path back.
        if has_path {
            check.checked_paths += 1;
            let stock_points = path_str.as_bytes().as_chunks::<8>().0;
            if spawn.path.len() != stock_points.len() {
                check.mismatches += 1;
            }
            for (&[x, z], digits) in spawn.path.iter().zip(stock_points) {
                let coordinate = |digits: &[u8]| {
                    let value = digits
                        .iter()
                        .fold(0u16, |value, &digit| value * 10 + u16::from(digit - b'0'));
                    f32::from(value)
                };
                if [x, -z] != [coordinate(&digits[..4]), coordinate(&digits[4..])] {
                    check.mismatches += 1;
                }
            }
        } else if !spawn.path.is_empty() {
            check.mismatches += 1;
        }

        // Mirror confine back.
        let dungeon_family = int_cell(npcpos, row, "DungeonFamily");
        if dungeon_family == 0 {
            if spawn.confine.is_some() {
                check.mismatches += 1;
            }
        } else {
            let lmin_x = int_cell(npcpos, row, "LimitMinX");
            let lmax_x = int_cell(npcpos, row, "LimitMaxX");
            let lmin_z = int_cell(npcpos, row, "LimitMinZ");
            let lmax_z = int_cell(npcpos, row, "LimitMaxZ");
            let stock_min_x = lmin_x.min(lmax_x) as f32;
            let stock_max_x = lmin_x.max(lmax_x) as f32;
            let stock_min_z = lmin_z.min(lmax_z) as f32;
            let stock_max_z = lmin_z.max(lmax_z) as f32;

            if let Some([min_x, min_z, max_x, max_z]) = spawn.confine {
                check.checked_confines += 1;
                if [min_x, max_x, -max_z, -min_z] != [stock_min_x, stock_max_x, stock_min_z, stock_max_z] {
                    check.mismatches += 1;
                }
            } else {
                // Omitted confine must have contained no corner of the area.
                check.omitted_confines += 1;
                let corners = [
                    [left_x, top_z],
                    [left_x, bottom_z],
                    [right_x, top_z],
                    [right_x, bottom_z],
                ];
                let contains_any = corners.into_iter().any(|[cx, cz]| {
                    (stock_min_x..=stock_max_x).contains(&cx) && (stock_min_z..=stock_max_z).contains(&cz)
                });
                if contains_any {
                    check.mismatches += 1;
                }
            }
        }
    }

    // Verify no zone has unconsumed extra spawns. MAP-553's object NPCs (Q-1610), placed at a `position` after the
    // `K_NPCPOS` spawns, have no `K_NPCPOS` row.
    for (&cs_zone, server) in zone_servers {
        let consumed = next_index.get(&cs_zone).copied().unwrap_or(0);
        let rows = server
            .spawns
            .iter()
            .filter(|spawn| spawn.position.is_none())
            .count();
        if consumed != rows {
            return Err(format!(
                "zone {cs_zone} has {rows} K_NPCPOS spawns but MAP-266 matched {consumed}"
            ));
        }
    }

    Ok(check)
}
