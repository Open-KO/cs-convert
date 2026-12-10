//! Stock height-field geometry and queries (51c §§7 and 10).

pub const CELL_SIZE: f32 = 4.0;
pub const NO_GROUND: f32 = -f32::MAX;
const UP: [f32; 3] = [0.0, 1.0, 0.0];

pub struct Terrain {
    side: usize,
    heights: Vec<f32>,
    normals: Vec<[f32; 3]>,
}

/// Triangles in stock draw order for a tile with corners indexed by [x, z].
pub fn tile_triangles(x: usize, z: usize) -> Option<[[[usize; 2]; 3]; 2]> {
    x.checked_add(1)?;
    z.checked_add(1)?;
    Some(triangles(x, z))
}

fn triangles(x: usize, z: usize) -> [[[usize; 2]; 3]; 2] {
    let a = [x, z];
    let b = [x, z + 1];
    let c = [x + 1, z + 1];
    let d = [x + 1, z];
    if even_tile(x, z) {
        [[a, b, c], [a, c, d]]
    } else {
        [[b, c, d], [b, d, a]]
    }
}

fn even_tile(x: usize, z: usize) -> bool {
    (x ^ z) & 1 == 0
}

impl Terrain {
    /// Heights are x-outer, z-inner.
    pub fn new(side: usize, heights: Vec<f32>) -> Option<Self> {
        if side < 2 || side.checked_mul(side)? != heights.len() || !heights.iter().all(|h| h.is_finite()) {
            return None;
        }
        let mut terrain = Self {
            side,
            heights,
            normals: Vec::new(),
        };
        terrain.normals = (0..side)
            .flat_map(|x| (0..side).map(move |z| (x, z)))
            .map(|(x, z)| terrain.compute_normal(x, z))
            .collect();
        Some(terrain)
    }

    pub fn stored_normals(&self) -> &[[f32; 3]] {
        &self.normals
    }

    pub fn sample_position(&self, x: usize, z: usize) -> Option<[f32; 3]> {
        if x >= self.side || z >= self.side {
            return None;
        }
        Some(self.position(x, z))
    }

    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        self.ground_height(x, z).unwrap_or(NO_GROUND)
    }

    fn ground_height(&self, x: f32, z: f32) -> Option<f32> {
        let (ix, iz, fx, fz) = self.cell(x, z)?;
        let [a, b, c] = self.triangle(ix, iz, fx, fz);
        let normal = upward_normal(a, b, c);
        Some(a[1] - (normal[0] * (x - a[0]) + normal[2] * (z - a[2])) / normal[1])
    }

    pub fn normal_at(&self, x: f32, z: f32) -> [f32; 3] {
        let edge = self.width() - 10.0;
        if x <= 10.0 || z <= 10.0 || x >= edge || z >= edge {
            return UP;
        }
        let Some((ix, iz, fx, fz)) = self.cell(x, z) else {
            return UP;
        };
        if fx == 0.0 && fz == 0.0 {
            return self.normals[ix * self.side + iz];
        }
        let [a, b, c] = self.triangle(ix, iz, fx, fz);
        upward_normal(a, b, c)
    }

    pub fn is_inside(&self, x: f32, z: f32) -> bool {
        let bounds = CELL_SIZE..=self.width() - CELL_SIZE;
        bounds.contains(&x) && bounds.contains(&z)
    }

    pub fn slope_blocks(&self, x: f32, z: f32, direction: [f32; 3]) -> bool {
        let [nx, _, nz] = normalize(self.normal_at(x, z));
        nx.hypot(nz) > 0.6430 && nx * direction[0] + nz * direction[2] <= 0.0
    }

    pub fn clamp_camera(&self, mut eye: [f32; 3], near_plane: f32) -> [f32; 3] {
        if let Some(height) = self.ground_height(eye[0], eye[2]) {
            eye[1] = eye[1].max(height + near_plane);
        }
        eye
    }

    pub fn projectile_hit(
        &self,
        position: [f32; 3],
        direction: [f32; 3],
        speed: f32,
        elapsed: f32,
    ) -> Option<[f32; 3]> {
        let [x, y, z] = position;
        let height = self.ground_height(x, z)?;
        let next = std::array::from_fn::<_, 3, _>(|i| position[i] + direction[i] * speed * elapsed);
        let crosses = self.ground_height(next[0], next[2]).is_some_and(|h| next[1] <= h);
        (y <= height || crosses).then_some([x, height + 0.1, z])
    }

    pub fn pick(&self, eye: [f32; 3], direction: [f32; 3]) -> Option<Pick> {
        if !eye.iter().chain(&direction).all(|v| v.is_finite()) {
            return None;
        }
        let origin = eye.map(f64::from);
        let direction = direction.map(f64::from);
        let length = direction.iter().map(|value| value * value).sum::<f64>().sqrt();
        if length == 0.0 {
            return None;
        }
        let direction = direction.map(|value| value / length);
        let at = |distance: f64| std::array::from_fn(|i| origin[i] + direction[i] * distance);
        let mut step = 0.0;
        loop {
            let [x, _, z] = at(step * 4.0);
            let max = f64::from(self.width() - CELL_SIZE);
            if !(4.0..=max).contains(&x) || !(4.0..=max).contains(&z) {
                break;
            }
            let (ix, iz) = ((x / 4.0) as usize, (z / 4.0) as usize);
            let neighbours = (ix - 1..=ix + 1).flat_map(|nx| {
                (iz - 1..=iz + 1).filter_map(move |nz| ((nx, nz) != (ix, iz)).then_some((nx, nz)))
            });
            for (nx, nz) in std::iter::once((ix, iz)).chain(neighbours) {
                if nx >= self.side - 1 || nz >= self.side - 1 {
                    continue;
                }
                for triangle in triangles(nx, nz) {
                    let [a, b, c] = triangle.map(|[sx, sz]| self.position(sx, sz).map(f64::from));
                    if let Some(distance) = intersection(origin, direction, a, b, c) {
                        return Some(Pick::Ground(at(distance).map(|v| v as f32)));
                    }
                }
            }
            // Repeated 4 m samples in this tile test the same triangles against the same ray.
            let next = next_step(origin[0], direction[0], ix)
                .min(next_step(origin[2], direction[2], iz))
                .max(step + 1.0);
            if !next.is_finite() || next <= step {
                break;
            }
            step = next;
        }
        let distance = 2000.0 / direction.into_iter().map(f64::abs).fold(0.0, f64::max);
        Some(Pick::Box(at(distance).map(|v| v as f32)))
    }

    fn width(&self) -> f32 {
        (self.side - 1) as f32 * CELL_SIZE
    }

    fn sample(&self, x: usize, z: usize) -> f32 {
        self.heights[x * self.side + z]
    }

    fn position(&self, x: usize, z: usize) -> [f32; 3] {
        [CELL_SIZE * x as f32, self.sample(x, z), CELL_SIZE * z as f32]
    }

    fn cell(&self, x: f32, z: f32) -> Option<(usize, usize, f32, f32)> {
        if !x.is_finite()
            || !z.is_finite()
            || x <= -CELL_SIZE
            || z <= -CELL_SIZE
            || x >= self.width()
            || z >= self.width()
        {
            return None;
        }
        let (ix, iz) = ((x as isize / 4) as usize, (z as isize / 4) as usize);
        Some((ix, iz, x / CELL_SIZE - ix as f32, z / CELL_SIZE - iz as f32))
    }

    fn triangle(&self, x: usize, z: usize, fx: f32, fz: f32) -> [[f32; 3]; 3] {
        let first = if even_tile(x, z) { fz > fx } else { fx + fz > 1.0 };
        triangles(x, z)[usize::from(!first)].map(|[x, z]| self.position(x, z))
    }

    fn compute_normal(&self, x: usize, z: usize) -> [f32; 3] {
        if x == 0 || z == 0 || x + 1 == self.side || z + 1 == self.side {
            return UP;
        }
        let edge = |dx: isize, dz: isize| {
            let neighbour = self.sample((x as isize + dx) as usize, (z as isize + dz) as usize);
            [
                CELL_SIZE * dx as f32,
                neighbour - self.sample(x, z),
                CELL_SIZE * dz as f32,
            ]
        };
        let north = edge(0, 1);
        let east = edge(1, 0);
        let south = edge(0, -1);
        let west = edge(-1, 0);
        if even_tile(x, z) {
            let ring = [
                north,
                edge(1, 1),
                east,
                edge(1, -1),
                south,
                edge(-1, -1),
                west,
                edge(-1, 1),
            ];
            mean_normal(ring.into_iter().zip(ring.into_iter().cycle().skip(1)), 0.125)
        } else {
            let q = [-CELL_SIZE, south[1], 0.0];
            mean_normal([(north, east), (east, south), (south, q), (west, north)], 0.25)
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Pick {
    Ground([f32; 3]),
    Box([f32; 3]),
}

fn next_step(origin: f64, direction: f64, tile: usize) -> f64 {
    if direction > 0.0 {
        (((tile + 1) as f64 * 4.0 - origin) / (direction * 4.0)).ceil()
    } else if direction < 0.0 {
        ((tile as f64 * 4.0 - origin) / (direction * 4.0)).floor() + 1.0
    } else {
        f64::INFINITY
    }
}

fn subtract<T: Copy + std::ops::Sub<Output = T>>(a: [T; 3], b: [T; 3]) -> [T; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross<T>([x, y, z]: [T; 3], [a, b, c]: [T; 3]) -> [T; 3]
where
    T: Copy + std::ops::Sub<Output = T> + std::ops::Mul<Output = T>,
{
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

fn upward_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    cross(subtract(b, a), subtract(c, a))
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let magnitude = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|value| value / magnitude)
}

fn mean_normal(edges: impl IntoIterator<Item = ([f32; 3], [f32; 3])>, weight: f32) -> [f32; 3] {
    let mut sum = [0.0; 3];
    for (a, b) in edges {
        let n = normalize(cross(a, b));
        for (out, component) in sum.iter_mut().zip(n) {
            *out += component;
        }
    }
    sum.map(|value| value * weight)
}

fn intersection(origin: [f64; 3], direction: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Option<f64> {
    let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let edge1 = subtract(b, a);
    let edge2 = subtract(c, a);
    let p = cross(direction, edge2);
    let determinant = dot(edge1, p);
    if determinant == 0.0 {
        return None;
    }
    let offset = subtract(origin, a);
    let u = dot(offset, p) / determinant;
    let q = cross(offset, edge1);
    let v = dot(direction, q) / determinant;
    let distance = dot(edge2, q) / determinant;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && distance >= 0.0).then_some(distance)
}
