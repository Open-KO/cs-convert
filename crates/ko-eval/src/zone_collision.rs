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

    pub fn pick_ground(&self, near: Point, direction: Point) -> Option<Hit> {
        let direction = unit(direction)?;
        let end = add(near, scale(direction, 50.0));
        nearest(
            self.sub_cells(self.placement, near, end, false)
                .flatten()
                .filter_map(|&indices| {
                    let triangle = self.placement.triangle(indices)?;
                    let normal = unit(cross(
                        sub(triangle[1], triangle[0]),
                        sub(triangle[2], triangle[0]),
                    ))?;
                    let sides = if normal[0].hypot(normal[2]) > 0.643 {
                        Sides::Front
                    } else {
                        Sides::Both
                    };
                    intersect(near, direction, triangle, sides, 0.0).filter(|hit| hit.distance < 50.0)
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
