//! Engine ground height queries (ZON-044) and SVD-121 height comparison.

use cs_formats::{
    terrain as terrain_fmt,
    zone::{CellType, Zone},
};
use cs_world::{
    collision::{ArrivalSettings, CellKind, CollisionSettings, Face, Grid, MainCell, ZoneCollision},
    terrain::{Terrain, TerrainSettings},
};
use glam::{Vec2, Vec3};
use ko_formats::server_maps::Smd;

use crate::plugin::FormatResult;

/// Height comparison threshold in metres (SVD-121).
pub(crate) const HEIGHT_DIFF_THRESHOLD_M: f64 = 0.01;

/// Engine ground-height query wrapper for one converted client zone + terrain.
pub(crate) struct ZoneGround {
    collision: ZoneCollision,
    terrain: Terrain,
    settings: CollisionSettings,
}

/// SVD-121 height comparison and face-count summary for one converted zone.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct GroundComparison {
    pub stock_zone: u16,
    pub map: String,
    pub compared_vertices: usize,
    pub out_of_bounds_vertices: usize,
    pub max_height_diff: f64,
    pub mean_height_diff: f64,
    pub vertices_over_0_01m: usize,
    pub smd_faces: usize,
    pub client_faces: usize,
}

impl ZoneGround {
    /// Build a runtime ground query handle from a converted `.cszone` and `.csterrain`.
    pub(crate) fn new(zone: &Zone, terrain: &terrain_fmt::Terrain) -> FormatResult<Self> {
        let terrain = Terrain::new(terrain.clone(), TerrainSettings::default())?;
        let collision = build_collision(zone);
        Ok(Self {
            collision,
            terrain,
            settings: ko1534_collision_settings(),
        })
    }

    /// The nearest point to CS world `(x, z)` that is inside the usable terrain per TER-033 (`terrain.edge_margin`,
    /// by default one cell, from every edge), or `None` when the point already is (MAP-144, Q-898).
    pub(crate) fn inside_point(&self, cs_x: f32, cs_z: f32) -> Option<(f32, f32)> {
        if self.terrain.is_inside(Vec2::new(cs_x, cs_z)) {
            return None;
        }
        let header = &self.terrain.asset().header;
        let extent = (header.samples_per_side - 1) as f32 * header.cell_size;
        // TER-033 is inclusive; a hundredth of a metre keeps the clamped point inside after rounding.
        let margin = header.cell_size + 0.01;
        let clamp = |value: f32, origin: f32| value.clamp(origin + margin, origin + extent - margin);
        let point = (clamp(cs_x, header.origin[0]), clamp(cs_z, header.origin[1]));
        self.terrain
            .is_inside(Vec2::new(point.0, point.1))
            .then_some(point)
    }

    /// MAP-255 (Q-2139): whether every corner of a spawn area `[x1, z1, x2, z2]` (CS world, any order; a point is
    /// `[x, z, x, z]`) is inside the usable terrain as `cs-pack` checks it (TER-033: the edge margin, one cell as the
    /// profile sets none, inclusive).
    pub(crate) fn area_inside(&self, [x1, z1, x2, z2]: [f32; 4]) -> bool {
        let header = &self.terrain.asset().header;
        let cell = f64::from(header.cell_size);
        let side = f64::from(header.samples_per_side - 1) * cell;
        let [x, z] = header.origin.map(f64::from);
        let inside =
            |value: f32, origin: f64| (origin + cell..=origin + side - cell).contains(&f64::from(value));
        [x1, x2].into_iter().all(|value| inside(value, x))
            && [z1, z2].into_iter().all(|value| inside(value, z))
    }

    /// Query the ZON-044 ground height at CS world `(x, z)` using the terrain height as reference.
    pub(crate) fn ground_height(&self, cs_x: f32, cs_z: f32) -> Option<f32> {
        let xz = Vec2::new(cs_x, cs_z);
        let terrain_y = self
            .terrain
            .height_at(xz)
            .or_else(|| boundary_height(self.terrain.asset(), xz))?;
        self.collision
            .ground_height(xz, terrain_y, &self.settings, |_| Some(terrain_y))
            .map(|ground| ground.height)
    }

    /// SVD-147 (ZON-050): whether the server's arrival check would move a character placed on the ground at CS world
    /// `(x, z)`: the point stands in or against a wall of the converted collision. A point with no ground is not.
    pub(crate) fn in_wall(&self, cs_x: f32, cs_z: f32) -> bool {
        let Some(y) = self.ground_height(cs_x, cs_z) else {
            return false;
        };
        let position = Vec3::new(cs_x, y, cs_z);
        let terrain = &self.terrain;
        let arrival = self
            .collision
            .check_arrival(position, Vec3::Z, &self.settings, |xz| terrain.height_at(xz));
        arrival.distance_squared(position) > 1e-6
    }

    /// Compare every `.smd` terrain vertex height against TER-031 on the converted terrain
    /// at the mirrored point, and record `.smd` vs client collision face counts (SVD-121, MAP-317).
    pub(crate) fn compare_smd(
        &self,
        stock_zone: u16,
        map: String,
        smd: &Smd,
        client_faces: usize,
    ) -> GroundComparison {
        let mut compared_vertices = 0usize;
        let mut out_of_bounds_vertices = 0usize;
        let mut max_height_diff = 0.0_f64;
        let mut sum_height_diff = 0.0_f64;
        let mut vertices_over_0_01m = 0usize;

        for vz in 0..smd.grid_size {
            let cs_z = normalize_zero(-(vz as f32 * smd.grid_unit));
            for vx in 0..smd.grid_size {
                let cs_x = vx as f32 * smd.grid_unit;
                let xz = Vec2::new(cs_x, cs_z);
                let client_y = self
                    .terrain
                    .height_at(xz)
                    .or_else(|| boundary_height(self.terrain.asset(), xz));
                let Some(client_y) = client_y else {
                    out_of_bounds_vertices += 1;
                    continue;
                };
                let smd_y = smd.heights[vz * smd.grid_size + vx];
                let diff = (f64::from(smd_y) - f64::from(client_y)).abs();
                compared_vertices += 1;
                if diff > max_height_diff {
                    max_height_diff = diff;
                }
                sum_height_diff += diff;
                if diff > HEIGHT_DIFF_THRESHOLD_M {
                    vertices_over_0_01m += 1;
                }
            }
        }

        let mean_height_diff = if compared_vertices > 0 {
            sum_height_diff / compared_vertices as f64
        } else {
            0.0
        };

        GroundComparison {
            stock_zone,
            map,
            compared_vertices,
            out_of_bounds_vertices,
            max_height_diff,
            mean_height_diff,
            vertices_over_0_01m,
            smd_faces: smd.collision.face_count(),
            client_faces,
        }
    }
}

/// MAP-149 `ko1534` collision settings (`collision.step_up = 0.5`, `arrival.angle_step = -pi/6`).
fn ko1534_collision_settings() -> CollisionSettings {
    CollisionSettings {
        max_cells: 128,
        step_up: Some(0.5),
        probe_height: 0.5,
        move_min_search: 4.0,
        move_margin: 0.3,
        camera_gap: 2.0,
        pick_length: 50.0,
        pick_steep: 0.643,
        arrival: ArrivalSettings {
            check: true,
            directions: 12,
            angle_step: -std::f64::consts::FRAC_PI_6,
            lift: 0.5,
            back: 1.0,
            push: 1.0,
            first_length: 1.2,
            length: 1.5,
        },
    }
}

/// Convert a `cs_formats::zone::Zone` into a `cs_world::collision::ZoneCollision`.
fn build_collision(zone: &Zone) -> ZoneCollision {
    let head = &zone.header;
    let lists_per_cell = usize::from(head.sub_cells_per_cell).pow(2);
    let convert_faces = |src: &[cs_formats::zone::Face]| -> Vec<Face> {
        src.iter()
            .map(|face| Face {
                vertices: face.vertices.map(Into::into),
                flags: if face.wall { Face::WALL } else { 0 } | if face.arrival { Face::ARRIVAL } else { 0 },
            })
            .collect()
    };
    let cells = zone
        .grid
        .cell_types
        .iter()
        .enumerate()
        .map(|(i, kind)| {
            let lists = |grid: &cs_formats::zone::GridLists| -> Vec<Vec<u32>> {
                (0..lists_per_cell)
                    .filter_map(|j| grid.list(i, j).map(<[u32]>::to_vec))
                    .collect()
            };
            MainCell {
                kind: match kind {
                    CellType::Absent => CellKind::Absent,
                    CellType::Normal => CellKind::Normal,
                    CellType::NoCamera => CellKind::NoCamera,
                },
                face_lists: lists(&zone.grid.lists),
                arrival_face_lists: zone
                    .arrival
                    .as_ref()
                    .map(|arrival| lists(&arrival.lists))
                    .unwrap_or_default(),
            }
        })
        .collect();
    ZoneCollision {
        grid: Grid {
            origin: head.grid_origin.into(),
            sub_cell_size: head.sub_cell_size,
            sub_cells_per_cell: head.sub_cells_per_cell,
            cells_x: head.cells_x,
            cells_z: head.cells_z,
        },
        ray_top: head.ray_top,
        cells,
        faces: convert_faces(&zone.faces),
        arrival_faces: zone.arrival.as_ref().map(|arrival| convert_faces(&arrival.faces)),
    }
}

/// Continuous boundary extension of TER-031 along the closed upper edges `gx == cells` or `gz == cells`.
///
/// `cs_world::terrain::Terrain::height_at` uses half-open `[0, cells)` cell indexing, so vertices
/// sitting on the exact `x = max` or `z = 0` terrain boundary return `None` from `height_at`.
fn boundary_height(asset: &terrain_fmt::Terrain, xz: Vec2) -> Option<f32> {
    let side = asset.header.samples_per_side as usize;
    let cells = side.checked_sub(1)?;
    let cell_size = f64::from(asset.header.cell_size);
    let gx = (f64::from(xz.x) - f64::from(asset.header.origin[0])) / cell_size;
    let gz = (f64::from(xz.y) - f64::from(asset.header.origin[1])) / cell_size;
    let limit = cells as f64;
    if !gx.is_finite() || !gz.is_finite() || gx < 0.0 || gz < 0.0 || gx > limit || gz > limit {
        return None;
    }
    let h = |i: usize, j: usize| f64::from(asset.heights[j * side + i]);
    if gx == limit && gz == limit {
        return Some(asset.heights[cells * side + cells]);
    }
    if gx == limit {
        let j0 = (gz.floor() as usize).min(cells - 1);
        let t = gz - j0 as f64;
        return Some(((1.0 - t) * h(cells, j0) + t * h(cells, j0 + 1)) as f32);
    }
    if gz == limit {
        let i0 = (gx.floor() as usize).min(cells - 1);
        let t = gx - i0 as f64;
        return Some(((1.0 - t) * h(i0, cells) + t * h(i0 + 1, cells)) as f32);
    }
    None
}

/// Normalize `-0.0` to `0.0` for clean, canonical float serialization.
pub(crate) fn normalize_zero(value: f32) -> f32 {
    if value == 0.0 { 0.0 } else { value }
}
