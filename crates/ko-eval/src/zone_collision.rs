//! Reference collision queries in stock coordinates (51d §3.9–3.10).

use std::f64::consts::PI;

pub type Point = [f64; 3];
pub type Triangle = [Point; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub distance: f64,
    pub point: Point,
    pub normal: Point,
}

#[derive(Clone, Copy)]
pub struct Cell<'a> {
    pub kind: i32,
    pub faces: Option<&'a [Vec<[u32; 3]>; 16]>,
}

/// Borrow a stock grid. The accessor receives main-cell coordinates (x, z).
#[derive(Clone, Copy)]
pub struct Grid<'a> {
    columns: usize,
    rows: usize,
    vertices: &'a [[f32; 3]],
    cell: &'a dyn Fn(usize, usize) -> Option<Cell<'a>>,
}

impl<'a> Grid<'a> {
    pub fn new(
        columns: usize,
        rows: usize,
        vertices: &'a [[f32; 3]],
        cell: &'a dyn Fn(usize, usize) -> Option<Cell<'a>>,
    ) -> Option<Self> {
        (columns <= 256 && rows <= 256).then_some(Self {
            columns,
            rows,
            vertices,
            cell,
        })
    }

    fn at(&self, x: usize, z: usize) -> Option<Cell<'a>> {
        if x >= self.columns || z >= self.rows {
            return None;
        }
        (self.cell)(x, z).filter(|cell| cell.kind != 0)
    }

    fn triangle(&self, indices: [u32; 3]) -> Option<Triangle> {
        let [a, b, c] = indices.map(|index| self.vertices.get(index as usize).map(|p| p.map(f64::from)));
        Some([a?, b?, c?])
    }

    fn faces(&self, x: usize, z: usize) -> Option<&'a [[u32; 3]]> {
        let cell = self.at(x / 4, z / 4)?;
        Some(&cell.faces?[(z % 4) * 4 + x % 4])
    }
}

pub struct Extra<'a> {
    pub grid: Grid<'a>,
    pub ordinary_face_count: usize,
}

pub struct Collision<'a> {
    pub placement: Grid<'a>,
    pub extra: Option<Extra<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartTriangle {
    pub vertices: Triangle,
    pub two_sided: bool,
}

/// Geometry of an object visible this frame, already transformed to stock world space.
pub struct VisibleObject<'a> {
    pub index: usize,
    pub event_id: i32,
    pub centre: Point,
    pub radius: f64,
    pub camera_distance: f64,
    /// Collision geometry built from the full-detail parts of event objects.
    pub collision: &'a [Triangle],
    /// Triangles drawn by the current part LODs.
    pub parts: &'a [PartTriangle],
}

impl<'a> Collision<'a> {
    pub fn highest_height(&self, x: f64, z: f64) -> Option<f64> {
        self.heights(x, z).max_by(f64::total_cmp)
    }

    pub fn nearest_height(&self, x: f64, z: f64, height: f64) -> Option<f64> {
        self.heights(x, z)
            .min_by(|a, b| (a - height).abs().total_cmp(&(b - height).abs()))
    }

    fn heights(&self, x: f64, z: f64) -> impl Iterator<Item = f64> + '_ {
        let coordinates = (x.is_finite() && z.is_finite() && x >= 0.0 && z >= 0.0)
            .then_some(((x / 4.0) as usize, (z / 4.0) as usize));
        coordinates
            .into_iter()
            .filter_map(move |(x, z)| self.placement.faces(x, z))
            .flatten()
            .filter_map(move |&indices| {
                intersect(
                    [x, 5000.0, z],
                    [0.0, -1.0, 0.0],
                    self.placement.triangle(indices)?,
                    Sides::Front,
                    0.0,
                )
                .map(|hit| hit.point[1])
            })
    }

    /// Static geometry takes priority. The caller supplies the frame's probe origin.
    pub fn movement(
        &self,
        start: Point,
        direction: Point,
        distance: f64,
        objects: &[VisibleObject<'_>],
    ) -> Option<Hit> {
        let direction = unit(direction)?;
        if !valid_segment(start, distance) {
            return None;
        }
        let end = add(start, scale(direction, distance.max(4.0)));
        let hit = self.static_hit(start, end, direction, distance, false);
        hit.or_else(|| {
            ordered(objects)
                .into_iter()
                .filter(|object| object.event_id != 0 && length(sub(start, object.centre)) <= object.radius)
                .find_map(|object| {
                    nearest(object.collision.iter().filter_map(|&triangle| {
                        intersect(start, direction, triangle, Sides::Front, 0.0)
                            .filter(|hit| hit.distance < distance)
                    }))
                })
        })
    }

    pub fn camera_eye(&self, look_at: Point, eye: Point, near_plane: f64) -> Point {
        let segment = sub(eye, look_at);
        let distance = length(segment);
        let Some(direction) = unit(segment) else {
            return eye;
        };
        self.static_hit(look_at, eye, direction, distance, true)
            .filter(|hit| distance - hit.distance > 2.0 * near_plane)
            .map_or(eye, |hit| hit.point)
    }

    fn static_hit(
        &self,
        start: Point,
        search_end: Point,
        direction: Point,
        limit: f64,
        camera: bool,
    ) -> Option<Hit> {
        nearest(
            self.sub_cells(self.placement, start, search_end, camera)
                .flatten()
                .filter_map(|&indices| {
                    intersect(
                        start,
                        direction,
                        self.placement.triangle(indices)?,
                        Sides::Front,
                        0.0,
                    )
                    .filter(|hit| hit.distance < limit)
                }),
        )
    }

    /// Every face gets a front test. A steep face counts only when its horizontal normal points along the ray's
    /// horizontal direction, so a steep face toward the camera is never picked (Q-2051).
    pub fn pick_ground(&self, near: Point, direction: Point) -> Option<Hit> {
        let direction = unit(direction)?;
        let end = add(near, scale(direction, 50.0));
        nearest(
            self.sub_cells(self.placement, near, end, false)
                .flatten()
                .filter_map(|&indices| {
                    let triangle = self.placement.triangle(indices)?;
                    let hit = intersect(near, direction, triangle, Sides::Front, 0.0)
                        .filter(|hit| hit.distance < 50.0)?;
                    let [x, _, z] = hit.normal;
                    (x.hypot(z) <= 0.643 || x * direction[0] + z * direction[2] > 0.0).then_some(hit)
                }),
        )
    }

    pub fn arrival(&self, position: Point, facing: Point, terrain_height: impl Fn(f64, f64) -> f64) -> Point {
        let Some(extra) = &self.extra else { return position };
        let Some([x, _, z]) = unit([facing[0], 0.0, facing[2]]) else {
            return position;
        };
        let mut elevated = add(position, [0.0, 0.5, 0.0]);
        let mut best = f64::INFINITY;
        for i in 0..12 {
            let (sin, cos) = (f64::from(i) * PI / 6.0).sin_cos();
            let direction = [x * cos + z * sin, 0.0, z * cos - x * sin];
            let limit = if i == 0 { 1.2 } else { 1.5 };
            let beyond = add(position, scale(direction, limit));
            let wall = nearest(
                self.sub_cells(extra.grid, position, beyond, false)
                    .flatten()
                    .filter_map(|&indices| {
                        intersect(
                            position,
                            direction,
                            extra.grid.triangle(indices)?,
                            Sides::Back,
                            0.0001,
                        )
                        .filter(|hit| hit.distance < limit)
                    }),
            );
            if let Some(hit) = wall {
                return self.arrival_height(
                    add(position, [hit.normal[0], 0.0, hit.normal[2]]),
                    &terrain_height,
                );
            }
            if extra.ordinary_face_count == 0 {
                continue;
            }
            let start = sub(elevated, direction);
            let end = add(start, scale(direction, 1.5));
            let last_vertex = extra.ordinary_face_count.saturating_mul(3);
            for faces in self.sub_cells(self.placement, start, end, false) {
                for &indices in faces {
                    if !indices.iter().any(|&index| index as usize <= last_vertex) {
                        continue;
                    }
                    let Some(triangle) = self.placement.triangle(indices) else {
                        continue;
                    };
                    let Some(hit) = intersect(start, direction, triangle, Sides::Back, 0.0001)
                        .filter(|hit| hit.distance < 1.5)
                    else {
                        continue;
                    };
                    let signed_distance = dot(sub(position, triangle[0]), hit.normal);
                    if signed_distance < best
                        && let Some(push) = unit([hit.normal[0], 0.0, hit.normal[2]])
                    {
                        best = signed_distance;
                        elevated = add(elevated, push);
                        break;
                    }
                }
            }
        }
        if best.is_finite() {
            self.arrival_height(sub(elevated, [0.0, 0.5, 0.0]), &terrain_height)
        } else {
            position
        }
    }

    fn arrival_height(&self, [x, y, z]: Point, terrain: &impl Fn(f64, f64) -> f64) -> Point {
        let ground = terrain(x, z);
        [
            x,
            self.nearest_height(x, z, y)
                .map_or(ground, |surface| surface.max(ground)),
            z,
        ]
    }

    fn sub_cells(
        &self,
        grid: Grid<'a>,
        start: Point,
        end: Point,
        camera: bool,
    ) -> impl Iterator<Item = &'a [[u32; 3]]> + use<'a> {
        let extra = self.extra.as_ref().map(|extra| extra.grid);
        let placement = self.placement;
        let extent = |axis: usize, count: usize| {
            let lower = (start[axis].min(end[axis]) / 4.0).floor() as usize;
            let upper = ((start[axis].max(end[axis]) / 4.0).floor() as usize).saturating_add(1);
            lower.min(count * 4)..upper.min(count * 4)
        };
        let xs = extent(0, grid.columns);
        let zs = extent(2, grid.rows);
        let valid = start.into_iter().chain(end).all(f64::is_finite)
            && start[0].max(end[0]) >= 0.0
            && start[2].max(end[2]) >= 0.0;
        zs.flat_map(move |z| xs.clone().map(move |x| (x, z)))
            .filter_map(move |(x, z)| {
                if !valid || !crosses_square(start, end, x, z) {
                    return None;
                }
                let kind = extra
                    .and_then(|grid| grid.at(x / 4, z / 4))
                    .or_else(|| placement.at(x / 4, z / 4))?
                    .kind;
                if camera && kind == 2 {
                    return None;
                }
                Some(grid.faces(x, z).unwrap_or(&[]))
            })
            .take(128)
    }
}

pub fn pick_object(
    near: Point,
    direction: Point,
    objects: &[VisibleObject<'_>],
    event_only: bool,
) -> Option<(usize, Hit)> {
    let direction = unit(direction)?;
    ordered(objects)
        .into_iter()
        .filter(|object| !event_only || object.event_id != 0)
        .filter_map(|object| {
            nearest(object.parts.iter().filter_map(|part| {
                let sides = if part.two_sided { Sides::Both } else { Sides::Front };
                intersect(near, direction, part.vertices, sides, 0.0).filter(|hit| hit.distance > 0.0)
            }))
            .map(|hit| (object.index, hit))
        })
        .min_by(|(_, a), (_, b)| a.distance.total_cmp(&b.distance))
}

fn ordered<'a>(objects: &'a [VisibleObject<'a>]) -> Vec<&'a VisibleObject<'a>> {
    let mut visible: Vec<_> = objects.iter().collect();
    visible.sort_by(|a, b| a.camera_distance.total_cmp(&b.camera_distance));
    visible
}

fn crosses_square(start: Point, end: Point, x: usize, z: usize) -> bool {
    let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
    for (axis, low) in [(0, (4 * x) as f64), (2, (4 * z) as f64)] {
        let high = low + 4.0;
        let delta = end[axis] - start[axis];
        if delta == 0.0 {
            if start[axis] < low || start[axis] > high {
                return false;
            }
        } else {
            let a = (low - start[axis]) / delta;
            let b = (high - start[axis]) / delta;
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
    }
    enter <= leave
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    Front,
    Back,
    Both,
}

/// Barycentric ray test with a unit ray direction. Back tests reverse the winding.
pub fn intersect(
    origin: Point,
    direction: Point,
    mut triangle: Triangle,
    sides: Sides,
    min_distance: f64,
) -> Option<Hit> {
    if sides == Sides::Back {
        triangle.swap(1, 2);
    }
    let [a, b, c] = triangle;
    let (ab, ac) = (sub(b, a), sub(c, a));
    let p = cross(direction, ac);
    let determinant = dot(ab, p);
    if if sides == Sides::Both {
        determinant.abs() < 0.0001
    } else {
        determinant <= 0.0001
    } {
        return None;
    }
    let offset = sub(origin, a);
    let u = dot(offset, p) / determinant;
    let q = cross(offset, ab);
    let v = dot(direction, q) / determinant;
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0 - u).contains(&v) {
        return None;
    }
    let distance = dot(ac, q) / determinant;
    if !distance.is_finite() || distance < min_distance {
        return None;
    }
    Some(Hit {
        distance,
        point: add(origin, scale(direction, distance)),
        normal: unit(cross(ab, ac))?,
    })
}

fn nearest(hits: impl Iterator<Item = Hit>) -> Option<Hit> {
    hits.min_by(|a, b| a.distance.total_cmp(&b.distance))
}

fn valid_segment(start: Point, distance: f64) -> bool {
    start.into_iter().all(f64::is_finite) && distance.is_finite() && distance >= 0.0
}

fn length([x, y, z]: Point) -> f64 {
    x.hypot(y).hypot(z)
}
fn unit(vector: Point) -> Option<Point> {
    let norm = length(vector);
    (norm.is_finite() && norm > 0.0).then(|| vector.map(|entry| entry / norm))
}
fn scale(a: Point, s: f64) -> Point {
    a.map(|entry| entry * s)
}
fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn cross([x, y, z]: Point, [a, b, c]: Point) -> Point {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near_unit(a: Point, b: Point) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    /// A floor at y = 0 whose normal, (v1 - v0) × (v2 - v0), is up.
    const FLOOR: Triangle = [[0.0, 0.0, 0.0], [0.0, 0.0, 4.0], [4.0, 0.0, 0.0]];
    const DOWN: Point = [0.0, -1.0, 0.0];
    const UP: Point = [0.0, 1.0, 0.0];

    fn tiny(size: f64) -> Triangle {
        [[0.0, 0.0, 0.0], [0.0, 0.0, size], [size, 0.0, 0.0]]
    }

    /// 51d 3.9's triangle test: one-sided unless asked, determinant at least 0.0001, inside the triangle, t at least
    /// the minimum.
    #[test]
    fn intersects_a_ray_with_a_triangle() {
        let hit = intersect([1.0, 5.0, 1.0], DOWN, FLOOR, Sides::Front, 0.0).unwrap();
        assert_eq!(
            hit,
            Hit {
                distance: 5.0,
                point: [1.0, 0.0, 1.0],
                normal: [0.0, 1.0, 0.0]
            }
        );
        assert_eq!(intersect([1.0, -5.0, 1.0], UP, FLOOR, Sides::Front, 0.0), None);
        assert_eq!(intersect([1.0, 5.0, 1.0], DOWN, FLOOR, Sides::Back, 0.0), None);
        let back = intersect([1.0, -5.0, 1.0], UP, FLOOR, Sides::Back, 0.0).unwrap();
        assert_eq!(
            back,
            Hit {
                distance: 5.0,
                point: [1.0, 0.0, 1.0],
                normal: [0.0, -1.0, 0.0]
            }
        );
        let both = intersect([1.0, -5.0, 1.0], UP, FLOOR, Sides::Both, 0.0).unwrap();
        assert_eq!((both.distance, both.normal), (5.0, [0.0, 1.0, 0.0]));
        assert!(intersect([1.0, 5.0, 1.0], DOWN, FLOOR, Sides::Both, 0.0).is_some());
        // Inside, the edges and corners included.
        for (x, z, inside) in [
            (0.0, 0.0, true),
            (4.0, 0.0, true),
            (0.0, 4.0, true),
            (2.0, 2.0, true),
            (0.0, 2.0, true),
            (2.0, 0.0, true),
            (2.1, 2.1, false),
            (-0.1, 1.0, false),
            (1.0, -0.1, false),
            (4.1, 0.0, false),
            (0.0, 4.1, false),
        ] {
            assert_eq!(
                intersect([x, 5.0, z], DOWN, FLOOR, Sides::Front, 0.0).is_some(),
                inside,
                "({x}, {z})"
            );
        }
        // Behind the origin, and the minimum distance.
        assert_eq!(intersect([1.0, -1.0, 1.0], DOWN, FLOOR, Sides::Front, 0.0), None);
        assert_eq!(
            intersect([1.0, 0.0, 1.0], DOWN, FLOOR, Sides::Front, 0.0).map(|h| h.distance),
            Some(0.0)
        );
        assert_eq!(
            intersect([1.0, 0.0, 1.0], DOWN, FLOOR, Sides::Front, 0.0001),
            None
        );
        assert_eq!(
            intersect([1.0, 0.00005, 1.0], DOWN, FLOOR, Sides::Front, 0.0001),
            None
        );
        assert!(intersect([1.0, 0.0002, 1.0], DOWN, FLOOR, Sides::Front, 0.0001).is_some());
        // A triangle whose doubled area is below 0.0001 has too small a determinant from any side.
        for sides in [Sides::Front, Sides::Both] {
            assert!(intersect([0.002, 1.0, 0.002], DOWN, tiny(0.011), sides, 0.0).is_some());
            assert_eq!(
                intersect([0.002, 1.0, 0.002], DOWN, tiny(0.009), sides, 0.0),
                None
            );
        }
        for sides in [Sides::Back, Sides::Both] {
            assert!(intersect([0.002, -1.0, 0.002], UP, tiny(0.011), sides, 0.0).is_some());
            assert_eq!(intersect([0.002, -1.0, 0.002], UP, tiny(0.009), sides, 0.0), None);
        }
        // Parallel rays, a flat triangle and a far origin.
        assert_eq!(
            intersect([1.0, 0.5, 1.0], [1.0, 0.0, 0.0], FLOOR, Sides::Both, 0.0),
            None
        );
        let line = [[0.0; 3], [1.0, 0.0, 1.0], [2.0, 0.0, 2.0]];
        assert_eq!(intersect([1.0, 5.0, 1.0], DOWN, line, Sides::Both, 0.0), None);
        assert_eq!(
            intersect([1.0, f64::INFINITY, 1.0], DOWN, FLOOR, Sides::Front, 0.0),
            None
        );
        // The normal is a unit vector even for a large face.
        let big = FLOOR.map(|p| p.map(|v| v * 10.0));
        assert_eq!(
            intersect([1.0, 5.0, 1.0], DOWN, big, Sides::Front, 0.0)
                .unwrap()
                .normal,
            [0.0, 1.0, 0.0]
        );
    }

    /// The segment test for the square of sub-cell (1, 0), x 4 to 8 and z 0 to 4, edges included.
    #[test]
    fn tells_whether_a_segment_crosses_a_square() {
        let crosses = |a: [f64; 2], b: [f64; 2]| crosses_square([a[0], 0.0, a[1]], [b[0], 0.0, b[1]], 1, 0);
        for (a, b, expected) in [
            ([5.0, 1.0], [7.0, 3.0], true),
            ([2.0, 2.0], [10.0, 2.0], true),
            ([10.0, 2.0], [2.0, 2.0], true),
            ([2.0, 5.0], [10.0, 5.0], false),
            ([2.0, -1.0], [10.0, -1.0], false),
            ([3.0, 2.5], [5.0, 4.5], true),
            ([3.0, 3.5], [5.0, 5.5], false),
            ([5.0, 5.5], [3.0, 3.5], false),
            ([0.0, 2.0], [3.9, 2.0], false),
            ([0.0, 2.0], [4.0, 2.0], true),
            ([8.0, 2.0], [12.0, 2.0], true),
            ([8.1, 2.0], [12.0, 2.0], false),
            ([4.0, 1.0], [4.0, 3.0], true),
            ([3.9, 1.0], [3.9, 3.0], false),
            ([8.0, 1.0], [8.0, 3.0], true),
            ([8.1, 1.0], [8.1, 3.0], false),
            ([5.0, -2.0], [5.0, 6.0], true),
            ([5.0, 0.0], [7.0, 0.0], true),
            ([5.0, -0.1], [7.0, -0.1], false),
            ([5.0, 4.0], [7.0, 4.0], true),
            ([5.0, 4.1], [7.0, 4.1], false),
            ([5.0, 2.0], [5.0, 2.0], true),
        ] {
            assert_eq!(crosses(a, b), expected, "{a:?} to {b:?}");
        }
        assert!(crosses_square([1.0, 0.0, 9.0], [3.0, 0.0, 11.0], 0, 2));
        assert!(!crosses_square([1.0, 0.0, 9.0], [3.0, 0.0, 11.0], 0, 1));
    }

    fn floor_at(x: f64, z: f64, y: f64) -> [[f32; 3]; 3] {
        [[x, y, z], [x, y, z + 4.0], [x + 4.0, y, z]].map(|p| p.map(|v| v as f32))
    }

    /// Floors at y = 1, 4 and 9 over sub-cell (5, 2): main cell (1, 0), sub-cell 9 = (2 mod 4) × 4 + (5 mod 4).
    fn stacked() -> (Vec<[f32; 3]>, [Vec<[u32; 3]>; 16]) {
        let vertices = [1.0, 4.0, 9.0]
            .into_iter()
            .flat_map(|y| floor_at(20.0, 8.0, y))
            .collect();
        let faces = std::array::from_fn(|i| {
            if i == 9 {
                vec![[0, 1, 2], [3, 4, 5], [6, 7, 8], [6, 7, 99]]
            } else {
                vec![]
            }
        });
        (vertices, faces)
    }

    #[test]
    fn reads_the_heights_under_a_point() {
        let (vertices, faces) = stacked();
        let cell = |x: usize, z: usize| {
            ((x, z) == (1, 0)).then_some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let grid = Grid::new(2, 1, &vertices, &cell).unwrap();
        let world = Collision {
            placement: grid,
            extra: None,
        };
        assert_eq!(world.highest_height(21.0, 10.0), Some(9.0));
        assert_eq!(world.nearest_height(21.0, 10.0, 5.0), Some(4.0));
        assert_eq!(world.nearest_height(21.0, 10.0, 7.0), Some(9.0));
        assert_eq!(world.nearest_height(21.0, 10.0, 2.4), Some(1.0));
        assert_eq!(world.nearest_height(21.0, 10.0, -50.0), Some(1.0));
        // Another sub-cell of the same main cell, another main cell, and points off the grid.
        assert_eq!(world.highest_height(21.0, 14.0), None);
        assert_eq!(world.highest_height(25.0, 10.0), None);
        assert_eq!(world.highest_height(5.0, 10.0), None);
        assert_eq!(world.highest_height(37.0, 10.0), None);
        assert_eq!(world.highest_height(21.0, 18.0), None);
        for (x, z) in [
            (-1.0, 10.0),
            (21.0, -1.0),
            (f64::NAN, 10.0),
            (21.0, f64::INFINITY),
        ] {
            assert_eq!(world.highest_height(x, z), None, "({x}, {z})");
        }
        // A cell of kind 0 holds nothing.
        let empty_kind = |x: usize, z: usize| {
            ((x, z) == (1, 0)).then_some(Cell {
                kind: 0,
                faces: Some(&faces),
            })
        };
        let grid = Grid::new(2, 1, &vertices, &empty_kind).unwrap();
        assert_eq!(
            Collision {
                placement: grid,
                extra: None
            }
            .highest_height(21.0, 10.0),
            None
        );
        let no_faces = |_, _| Some(Cell { kind: 1, faces: None });
        let grid = Grid::new(2, 1, &vertices, &no_faces).unwrap();
        assert_eq!(
            Collision {
                placement: grid,
                extra: None
            }
            .highest_height(21.0, 10.0),
            None
        );
    }

    #[test]
    fn a_grid_has_at_most_256_cells_a_side() {
        let none = |_, _| None;
        assert!(Grid::new(256, 256, &[], &none).is_some());
        assert!(Grid::new(257, 1, &[], &none).is_none());
        assert!(Grid::new(1, 257, &[], &none).is_none());
    }

    /// Every sub-cell of every main cell lists the same faces.
    fn everywhere(faces: &[[u32; 3]]) -> [Vec<[u32; 3]>; 16] {
        std::array::from_fn(|_| faces.to_vec())
    }

    /// A wall at x = 10 facing -x, z 0 to 8 and y -4 to 4.
    fn wall_at(x: f32) -> [[f32; 3]; 3] {
        [[x, -4.0, 0.0], [x, -4.0, 8.0], [x, 4.0, 0.0]]
    }

    #[test]
    fn a_move_stops_at_the_nearest_face_within_its_distance() {
        let vertices: Vec<[f32; 3]> = [wall_at(10.0), wall_at(12.0)].into_iter().flatten().collect();
        let faces = everywhere(&[[3, 4, 5], [0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 2,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(4, 4, &vertices, &cell).unwrap(),
            extra: None,
        };
        let east = [1.0, 0.0, 0.0];
        let hit = world.movement([6.0, 1.0, 2.0], east, 5.0, &[]).unwrap();
        assert_eq!(
            hit,
            Hit {
                distance: 4.0,
                point: [10.0, 1.0, 2.0],
                normal: [-1.0, 0.0, 0.0]
            }
        );
        assert_eq!(world.movement([6.0, 1.0, 2.0], east, 4.0, &[]), None);
        assert_eq!(
            world
                .movement([6.0, 1.0, 2.0], [2.0, 0.0, 0.0], 4.5, &[])
                .map(|h| h.distance),
            Some(4.0)
        );
        assert_eq!(
            world
                .movement([11.0, 1.0, 2.0], east, 5.0, &[])
                .map(|h| h.distance),
            Some(1.0)
        );
        assert_eq!(world.movement([6.0, 1.0, 2.0], [0.0; 3], 5.0, &[]), None);
        assert_eq!(world.movement([f64::NAN, 1.0, 2.0], east, 5.0, &[]), None);
        assert_eq!(world.movement([6.0, 1.0, 2.0], east, -1.0, &[]), None);
        assert_eq!(world.movement([6.0, 1.0, 2.0], east, f64::INFINITY, &[]), None);
        assert_eq!(world.movement([6.0, 1.0, 2.0], east, 0.0, &[]), None);
    }

    /// The sub-cell search runs at least 4 m: a face listed only under the next sub-cell is still found.
    #[test]
    fn a_short_move_searches_four_metres_of_sub_cells() {
        let vertices = wall_at(3.4);
        let faces: [Vec<[u32; 3]>; 16] =
            std::array::from_fn(|i| if i == 1 { vec![[0, 1, 2]] } else { vec![] });
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(1, 1, &vertices, &cell).unwrap(),
            extra: None,
        };
        let hit = world
            .movement([3.0, 1.0, 2.0], [1.0, 0.0, 0.0], 0.5, &[])
            .unwrap();
        assert!((hit.distance - 0.4).abs() < 1e-6, "{hit:?}");
    }

    fn object<'a>(
        index: usize,
        event_id: i32,
        centre: Point,
        radius: f64,
        camera_distance: f64,
        collision: &'a [Triangle],
    ) -> VisibleObject<'a> {
        VisibleObject {
            index,
            event_id,
            centre,
            radius,
            camera_distance,
            collision,
            parts: &[],
        }
    }

    fn wall(x: f64) -> Triangle {
        [[x, -4.0, 0.0], [x, -4.0, 8.0], [x, 4.0, 0.0]]
    }

    /// Static faces first; then event objects that reach the start, nearest the camera first, the first hit winning.
    #[test]
    fn a_move_falls_back_to_the_objects_that_reach_it() {
        let none = |_, _| None;
        let empty = Collision {
            placement: Grid::new(4, 4, &[], &none).unwrap(),
            extra: None,
        };
        let start = [6.0, 1.0, 2.0];
        let east = [1.0, 0.0, 0.0];
        let (near_wall, far_wall, beyond) = ([wall(7.0)], [wall(9.0)], [wall(20.0)]);
        let objects = [
            object(1, 5, [6.0, 0.0, 2.0], 2.0, 8.0, &near_wall),
            object(2, 5, [6.0, 0.0, 2.0], 2.0, 3.0, &far_wall),
            object(3, 5, [6.0, 0.0, 2.0], 2.0, 1.0, &beyond),
        ];
        // The nearest to the camera with a hit within the distance, though another is nearer the start.
        assert_eq!(
            empty.movement(start, east, 5.0, &objects).map(|h| h.distance),
            Some(3.0)
        );
        // An object with no event id, or whose radius doesn't reach the start, is not tested.
        let quiet = [object(1, 0, [6.0, 0.0, 2.0], 2.0, 1.0, &near_wall)];
        assert_eq!(empty.movement(start, east, 5.0, &quiet), None);
        let reach = |radius| [object(1, 5, [6.0, 1.0, 5.0], radius, 1.0, &near_wall)];
        assert_eq!(
            empty.movement(start, east, 5.0, &reach(3.0)).map(|h| h.distance),
            Some(1.0)
        );
        assert_eq!(empty.movement(start, east, 5.0, &reach(2.99)), None);
        assert_eq!(empty.movement(start, east, 0.9, &reach(3.0)), None);
        // A static face wins over a nearer object.
        let vertices = wall_at(10.0);
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(4, 4, &vertices, &cell).unwrap(),
            extra: None,
        };
        assert_eq!(
            world.movement(start, east, 5.0, &objects).map(|h| h.distance),
            Some(4.0)
        );
    }

    #[test]
    fn the_camera_stops_at_a_face_between_it_and_the_look_at_point() {
        let vertices = wall_at(10.0);
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(4, 4, &vertices, &cell).unwrap(),
            extra: None,
        };
        assert_eq!(
            world.camera_eye([6.0, 1.0, 2.0], [14.0, 1.0, 2.0], 0.5),
            [10.0, 1.0, 2.0]
        );
        assert_eq!(
            world.camera_eye([6.0, 1.0, 2.0], [9.0, 1.0, 2.0], 0.5),
            [9.0, 1.0, 2.0]
        );
        assert_eq!(
            world.camera_eye([6.0, 1.0, 2.0], [10.5, 1.0, 2.0], 0.1),
            [10.0, 1.0, 2.0]
        );
        assert_eq!(
            world.camera_eye([6.0, 1.0, 2.0], [10.5, 1.0, 2.0], 0.3),
            [10.5, 1.0, 2.0]
        );
        assert_eq!(
            world.camera_eye([6.0, 1.0, 2.0], [6.0, 1.0, 2.0], 0.5),
            [6.0, 1.0, 2.0]
        );
        assert_eq!(
            world.camera_eye([14.0, 1.0, 2.0], [6.0, 1.0, 2.0], 0.5),
            [6.0, 1.0, 2.0]
        );
    }

    /// A face with unit normal `normal` around `centre`: (a, a + 4u, a + 4w) with u × w the normal.
    fn facing(centre: Point, normal: Point) -> [[f32; 3]; 3] {
        let along = if normal[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let w = unit(cross(normal, along)).unwrap();
        let u = cross(w, normal);
        let a = std::array::from_fn::<f64, 3, _>(|i| centre[i] - (u[i] + w[i]));
        [a, add(a, scale(u, 4.0)), add(a, scale(w, 4.0))].map(|p| p.map(|v| v as f32))
    }

    fn pick(normal: Point, direction: Point) -> Option<Hit> {
        let centre = [30.0, 10.0, 30.0];
        let vertices = facing(centre, normal);
        let triangle = vertices.map(|p| p.map(f64::from));
        assert!(near_unit(
            unit(cross(
                sub(triangle[1], triangle[0]),
                sub(triangle[2], triangle[0])
            ))
            .unwrap(),
            normal
        ));
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(4, 4, &vertices, &cell).unwrap(),
            extra: None,
        };
        let d = unit(direction).unwrap();
        world.pick_ground(sub(centre, scale(d, 10.0)), direction)
    }

    /// Q-2051: a front test for every face; a steep face only when its horizontal normal points along the ray.
    #[test]
    fn the_ground_pick_skips_steep_faces_toward_the_camera() {
        let gentle = [0.6, 0.8, 0.0];
        let steep = [0.8, 0.6, 0.0];
        let along = [1.0, -2.0, 0.0];
        let toward = [-1.0, -2.0, 0.0];
        assert!(pick(gentle, along).is_some());
        assert!(pick(gentle, toward).is_some());
        assert!(pick(steep, along).is_some());
        assert_eq!(pick(steep, toward), None);
        // A face seen from behind is never picked.
        assert_eq!(pick([0.0, -1.0, 0.0], DOWN), None);
        assert_eq!(pick([-0.6, -0.8, 0.0], toward), None);
        // Either side of the 0.643 limit (clear of the f32 vertices' rounding).
        let limit = [0.642, (1.0f64 - 0.642 * 0.642).sqrt(), 0.0];
        assert!(pick(limit, toward).is_some());
        let over = [0.645, (1.0f64 - 0.645 * 0.645).sqrt(), 0.0];
        assert_eq!(pick(over, toward), None);
        // The same along z.
        assert!(pick([0.0, 0.6, 0.8], [0.0, -2.0, 1.0]).is_some());
        assert_eq!(pick([0.0, 0.6, 0.8], [0.0, -2.0, -1.0]), None);
    }

    #[test]
    fn the_ground_pick_reaches_fifty_metres() {
        let vertices = floor_at(28.0, 28.0, 0.0);
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(4, 4, &vertices, &cell).unwrap(),
            extra: None,
        };
        assert_eq!(
            world.pick_ground([29.0, 49.9, 29.0], DOWN).map(|h| h.point),
            Some([29.0, 0.0, 29.0])
        );
        assert_eq!(world.pick_ground([29.0, 50.1, 29.0], DOWN), None);
        assert_eq!(world.pick_ground([29.0, -5.0, 29.0], UP), None);
        assert_eq!(world.pick_ground([29.0, 5.0, 29.0], [0.0; 3]), None);
    }

    /// The nearest object part beyond the near plane, among objects in camera order, optionally events only.
    #[test]
    fn picks_the_nearest_object_part() {
        let parts = |x: f64, two_sided: bool| {
            [PartTriangle {
                vertices: wall(x),
                two_sided,
            }]
        };
        let (a, b, c, d) = (
            parts(9.0, false),
            parts(8.0, false),
            parts(5.0, true),
            parts(6.0, false),
        );
        let objects = [
            VisibleObject {
                parts: &a,
                ..object(10, 0, [0.0; 3], 1.0, 2.0, &[])
            },
            VisibleObject {
                parts: &b,
                ..object(11, 3, [0.0; 3], 1.0, 1.0, &[])
            },
            VisibleObject {
                parts: &c,
                ..object(12, 0, [0.0; 3], 1.0, 5.0, &[])
            },
        ];
        let start = [6.0, 1.0, 2.0];
        let east = [1.0, 0.0, 0.0];
        assert_eq!(
            pick_object(start, east, &objects, false).map(|(i, h)| (i, h.distance)),
            Some((11, 2.0))
        );
        assert_eq!(
            pick_object(start, east, &objects, true).map(|(i, h)| (i, h.distance)),
            Some((11, 2.0))
        );
        // A two-sided part is hit from behind; a part at the start (distance 0) is not beyond the near plane.
        assert_eq!(
            pick_object(start, [-1.0, 0.0, 0.0], &objects, false).map(|(i, h)| (i, h.distance)),
            Some((12, 1.0))
        );
        let at_start = [VisibleObject {
            parts: &d,
            ..object(13, 0, [0.0; 3], 1.0, 1.0, &[])
        }];
        assert_eq!(pick_object(start, east, &at_start, false), None);
        assert_eq!(pick_object(start, [0.0; 3], &objects, false), None);
    }

    /// One floor at y = 2 under all of x and z from -64 to 192, listed in every sub-cell of every main cell.
    #[test]
    fn heights_need_a_point_on_the_grid() {
        let vertices = [[-64.0, 2.0, -64.0], [-64.0, 2.0, 192.0], [192.0, 2.0, -64.0]];
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(2, 1, &vertices, &cell).unwrap(),
            extra: None,
        };
        assert_eq!(world.highest_height(21.0, 9.0), Some(2.0));
        assert_eq!(world.highest_height(31.0, 15.0), Some(2.0));
        // Past the last column or row, or below zero on either axis.
        for (x, z) in [(33.0, 9.0), (21.0, 17.0), (-1.0, 9.0), (21.0, -1.0), (-1.0, -1.0)] {
            assert_eq!(world.highest_height(x, z), None, "({x}, {z})");
        }
    }

    #[test]
    fn a_height_is_read_in_the_sub_cell_under_the_point() {
        let (vertices, faces) = stacked();
        let cell = |x: usize, z: usize| {
            ((x, z) == (1, 0)).then_some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(2, 1, &vertices, &cell).unwrap(),
            extra: None,
        };
        // z = 9 is sub-cell row 2 (9 / 4), not row 1 (9 mod 4).
        assert_eq!(world.highest_height(21.0, 9.0), Some(9.0));
    }

    #[test]
    fn limits_are_strict() {
        let none = |_, _| None;
        let empty = Collision {
            placement: Grid::new(4, 4, &[], &none).unwrap(),
            extra: None,
        };
        let near_wall = [wall(7.0)];
        let objects = [object(1, 5, [6.0, 1.0, 2.0], 1.0, 1.0, &near_wall)];
        let east = [1.0, 0.0, 0.0];
        assert_eq!(empty.movement([6.0, 1.0, 2.0], east, 1.0, &objects), None);
        assert!(empty.movement([6.0, 1.0, 2.0], east, 1.5, &objects).is_some());
        assert_eq!(
            empty.movement([6.0, 1.0, 2.0], east, f64::INFINITY, &objects),
            None
        );
        let vertices = floor_at(28.0, 28.0, 0.0);
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(4, 4, &vertices, &cell).unwrap(),
            extra: None,
        };
        assert_eq!(world.pick_ground([29.0, 50.0, 29.0], DOWN), None);
        // A steep face across the ray, its horizontal normal neither along nor against it, is skipped.
        assert_eq!(pick([0.8, 0.6, 0.0], [0.0, -2.0, 1.0]), None);
    }

    /// A move far along a 4 × 4 grid reaches sub-cells 8 and beyond.
    #[test]
    fn a_move_searches_the_whole_grid() {
        let vertices = wall_at(50.0);
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let world = Collision {
            placement: Grid::new(4, 4, &vertices, &cell).unwrap(),
            extra: None,
        };
        assert_eq!(
            world
                .movement([46.0, 1.0, 2.0], [1.0, 0.0, 0.0], 5.0, &[])
                .map(|h| h.distance),
            Some(4.0)
        );
    }

    /// A face listed only under a sub-cell the segment's box covers but the segment never crosses is not tested.
    #[test]
    fn only_crossed_sub_cells_are_searched() {
        // A wall at x = 5 facing -x, reaching z = 19.5 at the height of the ray.
        let vertices = [[5.0, -40.0, 0.0], [5.0, -40.0, 40.0], [5.0, 40.0, 0.0]];
        let start = [1.0, 1.0, 1.5];
        let diagonal = [1.0, 0.0, 1.0];
        for (index, hit) in [(1, None), (5, Some(4.0 * std::f64::consts::SQRT_2))] {
            let faces: [Vec<[u32; 3]>; 16] =
                std::array::from_fn(|i| if i == index { vec![[0, 1, 2]] } else { vec![] });
            let cell = |_, _| {
                Some(Cell {
                    kind: 1,
                    faces: Some(&faces),
                })
            };
            let world = Collision {
                placement: Grid::new(1, 1, &vertices, &cell).unwrap(),
                extra: None,
            };
            let got = world.movement(start, diagonal, 10.0, &[]).map(|h| h.distance);
            assert!(
                got.zip(hit).map_or(got == hit, |(a, b)| (a - b).abs() < 1e-9),
                "sub-cell {index}: {got:?}"
            );
        }
    }

    /// Sub-cells 5 and 6 of a row belong to main cell 1, in the placement grid and the extra grid alike.
    #[test]
    fn a_sub_cell_s_kind_comes_from_its_main_cell() {
        let vertices = [[26.0, -40.0, 0.0], [26.0, -40.0, 64.0], [26.0, 40.0, 0.0]];
        let faces = everywhere(&[[0, 1, 2]]);
        let one = |x: usize, z: usize| {
            ((x, z) == (1, 1)).then_some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let two = |x: usize, z: usize| ((x, z) == (1, 1)).then_some(Cell { kind: 2, faces: None });
        let placement = Grid::new(4, 4, &vertices, &one).unwrap();
        let world = Collision {
            placement,
            extra: None,
        };
        let (from, to) = ([22.0, 1.0, 26.0], [30.0, 1.0, 26.0]);
        assert_eq!(
            world
                .movement(from, [1.0, 0.0, 0.0], 5.0, &[])
                .map(|h| h.distance),
            Some(4.0)
        );
        assert_eq!(world.camera_eye(from, to, 0.1), [26.0, 1.0, 26.0]);
        // The extra grid's kind 2 for that main cell keeps the camera out.
        let extra = Extra {
            grid: Grid::new(4, 4, &[], &two).unwrap(),
            ordinary_face_count: 0,
        };
        let world = Collision {
            placement,
            extra: Some(extra),
        };
        assert_eq!(world.camera_eye(from, to, 0.1), to);
    }

    fn arrival_world<'a>(placement: Grid<'a>, extra: Grid<'a>, ordinary_face_count: usize) -> Collision<'a> {
        Collision {
            placement,
            extra: Some(Extra {
                grid: extra,
                ordinary_face_count,
            }),
        }
    }

    /// 51d 3.10 step 1: the facing turned by 30° steps (toward -z first from +x), 1.2 m the first time, 1.5 m after.
    #[test]
    fn arrival_looks_round_in_thirty_degree_steps() {
        // Walls 1 m to either side along z, their stored normals pointing away from the point.
        let vertices = [
            [15.0, -5.0, 19.0],
            [15.0, 5.0, 19.0],
            [25.0, -5.0, 19.0],
            [15.0, -5.0, 21.0],
            [25.0, -5.0, 21.0],
            [15.0, 5.0, 21.0],
        ];
        let faces = everywhere(&[[0, 1, 2], [3, 4, 5]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let grid = Grid::new(4, 4, &vertices, &cell).unwrap();
        let world = arrival_world(grid, grid, 0);
        let p = [20.0, 0.0, 20.0];
        // At 60° the -z wall is 1.15 m away: the point moves 1 m off it, to the terrain's height.
        assert_eq!(world.arrival(p, [1.0, 0.0, 0.0], |_, _| 3.0), [20.0, 3.0, 21.0]);
        assert_eq!(world.arrival(p, [-1.0, 0.0, 0.0], |_, _| 3.0), [20.0, 3.0, 19.0]);
        // A wall straight ahead 1.3 m away is beyond the first look; at 1.1 m it is found.
        for (x, expected) in [(21.3, p), (21.1, [19.0, 3.0, 20.0])] {
            let vertices = [[x, -5.0, 19.5], [x, 15.0, 19.5], [x, -5.0, 20.5]];
            let faces = everywhere(&[[0, 1, 2]]);
            let cell = |_, _| {
                Some(Cell {
                    kind: 1,
                    faces: Some(&faces),
                })
            };
            let grid = Grid::new(4, 4, &vertices, &cell).unwrap();
            assert_eq!(
                arrival_world(grid, grid, 0).arrival(p, [1.0, 0.0, 0.0], |_, _| 3.0),
                expected,
                "{x}"
            );
        }
    }

    /// 51d 3.10 step 2: a 1.5 m look from 1 m behind the raised point, at ordinary faces, pushing it 1 m off.
    #[test]
    fn arrival_steps_off_an_ordinary_face() {
        let vertices = [[20.3, -5.0, 19.6], [20.3, 15.0, 19.6], [20.3, -5.0, 20.4]];
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let placement = Grid::new(4, 4, &vertices, &cell).unwrap();
        let none = |_, _| None;
        let extra = Grid::new(4, 4, &[], &none).unwrap();
        let p = [20.0, 0.0, 20.0];
        assert_eq!(
            arrival_world(placement, extra, 1).arrival(p, [1.0, 0.0, 0.0], |_, _| 3.0),
            [19.0, 3.0, 20.0]
        );
        assert_eq!(
            arrival_world(placement, extra, 0).arrival(p, [1.0, 0.0, 0.0], |_, _| 3.0),
            p
        );
    }

    /// A 12 m by 10 m wall square to the ground, `distance` from (20, 0, 20) along the horizontal unit
    /// `normal`, which is also its stored normal (pointing away from that point).
    fn slab(normal: [f64; 2], distance: f64) -> [[f32; 3]; 3] {
        let [nx, nz] = normal;
        let centre = [20.0 + distance * nx, 0.0, 20.0 + distance * nz];
        let along = [-nz, 0.0, nx];
        let corner = [centre[0] - 6.0 * along[0], -5.0, centre[2] - 6.0 * along[2]];
        // cross(up, along) is the normal, so (corner, corner + up, corner + along) faces along it.
        [
            corner,
            [corner[0], 5.0, corner[2]],
            [corner[0] + 12.0 * along[0], -5.0, corner[2] + 12.0 * along[2]],
        ]
        .map(|point| point.map(|x| x as f32))
    }

    fn arrival_through(walls: &[[[f32; 3]; 3]], facing: Point) -> Point {
        let vertices: Vec<[f32; 3]> = walls.iter().flatten().copied().collect();
        let indices: Vec<[u32; 3]> = (0..walls.len() as u32)
            .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
            .collect();
        let faces = everywhere(&indices);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let grid = Grid::new(4, 4, &vertices, &cell).unwrap();
        arrival_world(grid, grid, 0).arrival([20.0, 0.0, 20.0], facing, |_, _| 3.0)
    }

    fn near_point(a: Point, b: Point) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    /// 51d 3.10: the look turns from the facing toward its left first, whatever the facing.
    #[test]
    fn arrival_turns_the_same_way_from_any_facing() {
        // Walls 1 m to either side of a +z facing: at 60° the +x one is found first.
        let walls = [slab([1.0, 0.0], 1.0), slab([-1.0, 0.0], 1.0)];
        let got = arrival_through(&walls, [0.0, 0.0, 1.0]);
        assert!(near_point(got, [19.0, 3.0, 20.0]), "{got:?}");
    }

    /// Each look is along the facing turned by a whole rotation, so its reach stays 1.5 m for any facing.
    #[test]
    fn arrival_looks_reach_one_and_a_half_metres() {
        // Facing (1, 0, 1); the 30° look points 15° from +x. A wall square to it at 1.45 m is found, at
        // 1.55 m it is not, and no other look reaches it.
        let (sin, cos) = 15f64.to_radians().sin_cos();
        let got = arrival_through(&[slab([cos, sin], 1.45)], [1.0, 0.0, 1.0]);
        assert!(near_point(got, [20.0 - cos, 3.0, 20.0 - sin]), "{got:?}");
        assert_eq!(
            arrival_through(&[slab([cos, sin], 1.55)], [1.0, 0.0, 1.0]),
            [20.0, 0.0, 20.0]
        );
    }

    /// 51d 3.10 step 2: an ordinary face exactly 1.5 m from the look's start is out of reach.
    #[test]
    fn arrival_ordinary_faces_are_reached_within_a_strict_limit() {
        let vertices = [[20.5, -5.0, 19.5], [20.5, 15.0, 19.5], [20.5, -5.0, 20.5]];
        let faces = everywhere(&[[0, 1, 2]]);
        let cell = |_, _| {
            Some(Cell {
                kind: 1,
                faces: Some(&faces),
            })
        };
        let placement = Grid::new(4, 4, &vertices, &cell).unwrap();
        let none = |_, _| None;
        let extra = Grid::new(4, 4, &[], &none).unwrap();
        let p = [20.0, 0.0, 20.0];
        assert_eq!(
            arrival_world(placement, extra, 1).arrival(p, [1.0, 0.0, 0.0], |_, _| 3.0),
            p
        );
    }

    #[test]
    fn a_unit_vector_needs_a_finite_non_zero_length() {
        assert_eq!(unit([3.0, 0.0, 4.0]), Some([0.6, 0.0, 0.8]));
        for vector in [
            [0.0; 3],
            [f64::INFINITY, 0.0, 0.0],
            [f64::NAN, 1.0, 0.0],
            [f64::MAX, f64::MAX, 0.0],
        ] {
            assert_eq!(unit(vector), None, "{vector:?}");
        }
    }
}
