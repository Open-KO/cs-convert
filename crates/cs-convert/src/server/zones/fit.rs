//! SVD-145 (Q-2656, Q-2662): how the spawn rows of a zone whose map was taken from the other source stand on that map.
//!
//! A row is on the grid (its area holds a walkable tile), on a built floor (none, but a near-level collision face of
//! the map lies over or under a point of its area, since the grid marks built floors as blocked), or off both.

use std::collections::HashMap;

use ko_formats::server_maps::Smd;

/// Q-2662: a face is near-level when its normal is within 45 degrees of vertical.
const FLOOR_NORMAL_MIN_Y: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Q-2662: a face wider than this, or reaching more than [`MAX_EXTENT_M`] from the origin on an axis, is a map's bounding box, not a floor.
const MAX_FACE_WIDTH_M: f32 = 200.0;
const MAX_EXTENT_M: f32 = 4000.0;

/// SVD-145 (Q-2662): how far a row off both moves at most, in whole metres.
pub(super) const MOVE_RADIUS_M: i32 = 12;

/// The side of a cell of the floor index, in metres.
const CELL_M: f32 = 16.0;

/// The points of an area tested for a floor along each side: 5 × 5, corners included.
const POINTS_PER_SIDE: usize = 5;

/// Where a spawn row's area stands on a taken map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fit {
    Grid,
    Floor,
    Off,
}

/// A map's near-level collision faces, projected on the ground plane and indexed by cell.
pub(super) struct Floors {
    faces: Vec<[[f32; 2]; 3]>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

impl Floors {
    pub(super) fn new(smd: &Smd) -> Self {
        let mut faces = Vec::new();
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for face in smd.collision.vertices.as_chunks::<3>().0 {
            let [a, b, c] = *face;
            if face
                .iter()
                .flatten()
                .any(|axis| !axis.is_finite() || axis.abs() > MAX_EXTENT_M)
            {
                continue;
            }
            let span = |axis: usize| {
                let values = [a[axis], b[axis], c[axis]];
                let low = values.iter().copied().fold(f32::INFINITY, f32::min);
                let high = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                (low, high)
            };
            let ((min_x, max_x), (min_z, max_z)) = (span(0), span(2));
            if max_x - min_x > MAX_FACE_WIDTH_M || max_z - min_z > MAX_FACE_WIDTH_M {
                continue;
            }
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let normal = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let length = normal.iter().map(|axis| axis * axis).sum::<f32>().sqrt();
            if length <= 0.0 || normal[1].abs() < FLOOR_NORMAL_MIN_Y * length {
                continue;
            }
            let index = u32::try_from(faces.len()).unwrap_or(u32::MAX);
            faces.push([[a[0], a[2]], [b[0], b[2]], [c[0], c[2]]]);
            for cell_x in cell(min_x)..=cell(max_x) {
                for cell_z in cell(min_z)..=cell(max_z) {
                    cells.entry((cell_x, cell_z)).or_default().push(index);
                }
            }
        }
        Self { faces, cells }
    }

    /// Whether a near-level face lies over or under the point.
    pub(super) fn under(&self, x: f32, z: f32) -> bool {
        self.cells.get(&(cell(x), cell(z))).is_some_and(|faces| {
            faces
                .iter()
                .any(|&face| contains(&self.faces[face as usize], x, z))
        })
    }
}

fn cell(value: f32) -> i32 {
    (value / CELL_M).floor() as i32
}

/// Whether the triangle holds the point, edges included.
fn contains([a, b, c]: &[[f32; 2]; 3], x: f32, z: f32) -> bool {
    let side = |p: [f32; 2], q: [f32; 2]| (q[0] - p[0]) * (z - p[1]) - (q[1] - p[1]) * (x - p[0]);
    let (ab, bc, ca) = (side(*a, *b), side(*b, *c), side(*c, *a));
    (ab >= 0.0 && bc >= 0.0 && ca >= 0.0) || (ab <= 0.0 && bc <= 0.0 && ca <= 0.0)
}

/// Whether the point is on a walkable tile of the map's grid.
fn walkable(smd: &Smd, x: f32, z: f32) -> bool {
    let n = smd.grid_size;
    let (tx, tz) = ((x / smd.grid_unit).floor(), (z / smd.grid_unit).floor());
    tx >= 0.0
        && tz >= 0.0
        && (tx as usize) < n
        && (tz as usize) < n
        && smd.tiles[tx as usize * n + tz as usize] != 0
}

/// Where the area `[LeftX, TopZ, RightX, BottomZ]` stands on the map.
pub(super) fn classify(smd: &Smd, floors: &Floors, area: [i32; 4]) -> Fit {
    if super::area_on_walk_grid(smd, area) {
        return Fit::Grid;
    }
    let [x1, z1, x2, z2] = area.map(|value| value as f32);
    let (low_x, high_x, low_z, high_z) = (x1.min(x2), x1.max(x2), z1.min(z2), z1.max(z2));
    let step = (POINTS_PER_SIDE - 1) as f32;
    let on_floor = (0..POINTS_PER_SIDE).any(|i| {
        (0..POINTS_PER_SIDE).any(|j| {
            floors.under(
                low_x + (high_x - low_x) * i as f32 / step,
                low_z + (high_z - low_z) * j as f32 / step,
            )
        })
    });
    if on_floor { Fit::Floor } else { Fit::Off }
}

/// The smallest whole-metre shift of the area, within [`MOVE_RADIUS_M`] of its centre, that brings the centre onto a
/// walkable tile or a built floor; nearer first, then by Z and X.
pub(super) fn shift(smd: &Smd, floors: &Floors, [x1, z1, x2, z2]: [i32; 4]) -> Option<(i32, i32)> {
    let (centre_x, centre_z) = ((x1 + x2) as f32 / 2.0, (z1 + z2) as f32 / 2.0);
    let radius = MOVE_RADIUS_M;
    let mut shifts: Vec<(i32, i32, i32)> = (-radius..=radius)
        .flat_map(|dz| (-radius..=radius).map(move |dx| (dx * dx + dz * dz, dz, dx)))
        .filter(|&(distance, _, _)| distance <= radius * radius)
        .collect();
    shifts.sort_unstable();
    shifts.into_iter().find_map(|(_, dz, dx)| {
        let (x, z) = (centre_x + dx as f32, centre_z + dz as f32);
        (walkable(smd, x, z) || floors.under(x, z)).then_some((dx, dz))
    })
}
