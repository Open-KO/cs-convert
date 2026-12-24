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

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    /// A terrain of `side` samples whose height is `height(x, z)` at sample (x, z).
    fn terrain(side: usize, height: impl Fn(usize, usize) -> f32) -> Terrain {
        let heights = (0..side)
            .flat_map(|x| (0..side).map(move |z| (x, z)))
            .map(|(x, z)| height(x, z));
        Terrain::new(side, heights.collect()).unwrap()
    }

    #[test]
    fn takes_a_square_of_finite_heights() {
        assert!(Terrain::new(1, vec![0.0]).is_none());
        assert!(Terrain::new(2, vec![0.0; 3]).is_none());
        assert!(Terrain::new(2, vec![0.0, 0.0, f32::NAN, 0.0]).is_none());
        assert!(Terrain::new(2, vec![0.0, 0.0, f32::INFINITY, 0.0]).is_none());
        let flat = Terrain::new(2, vec![0.0; 4]).unwrap();
        assert_eq!(flat.stored_normals().len(), 4);
        assert_eq!(flat.sample_position(1, 1), Some([4.0, 0.0, 4.0]));
        assert_eq!(flat.sample_position(2, 0), None);
        assert_eq!(flat.sample_position(0, 2), None);
    }

    /// 51c 7.1: the diagonal of an even tile joins (x, z) and (x+1, z+1); of an odd tile, (x+1, z) and (x, z+1).
    #[test]
    fn splits_each_tile_by_its_parity() {
        assert_eq!(
            tile_triangles(0, 0),
            Some([[[0, 0], [0, 1], [1, 1]], [[0, 0], [1, 1], [1, 0]]])
        );
        assert_eq!(
            tile_triangles(1, 0),
            Some([[[1, 1], [2, 1], [2, 0]], [[1, 1], [2, 0], [1, 0]]])
        );
        assert_eq!(
            tile_triangles(2, 1),
            Some([[[2, 2], [3, 2], [3, 1]], [[2, 2], [3, 1], [2, 1]]])
        );
        assert_eq!(tile_triangles(usize::MAX, 0), None);
        assert_eq!(tile_triangles(0, usize::MAX), None);
    }

    /// 51c 7.2 on a plane rising 1 m per sample along x: even samples average eight copies of the plane's normal;
    /// odd samples take q from the -z neighbour, which on this plane is level, so one of their four products is up.
    #[test]
    fn computes_the_stored_normals_as_the_stock_client_does() {
        let plane = terrain(5, |x, _| x as f32);
        let n = normalize([-1.0, 4.0, 0.0]);
        let normals = plane.stored_normals();
        let at = |x: usize, z: usize| normals[x * 5 + z];
        assert!(close(at(2, 2), n), "{:?}", at(2, 2));
        assert!(close(at(1, 1), n), "{:?}", at(1, 1));
        let odd = std::array::from_fn(|i| 0.25 * (3.0 * n[i] + UP[i]));
        assert!(close(at(1, 2), odd), "{:?}", at(1, 2));
        assert!(close(at(2, 3), odd), "{:?}", at(2, 3));
        for (x, z) in [(0, 2), (4, 2), (2, 0), (2, 4)] {
            assert_eq!(at(x, z), UP, "border ({x}, {z})");
        }
        // Along z, an odd sample's q is (-4, h(x, z-1) - h(x, z), 0): the plane's drop along z, not along x.
        let plane = terrain(5, |_, z| z as f32);
        let n = normalize([0.0, 4.0, -1.0]);
        let q = normalize(cross([0.0, -1.0, -4.0], [-4.0, -1.0, 0.0]));
        let odd = std::array::from_fn(|i| 0.25 * (3.0 * n[i] + q[i]));
        assert!(close(plane.stored_normals()[2 * 5 + 2], n));
        assert!(
            close(plane.stored_normals()[5 + 2], odd),
            "{:?}",
            plane.stored_normals()[5 + 2]
        );
        // A level terrain's normals are up, each sum scaled back to unit length.
        let level = terrain(5, |_, _| 3.0);
        assert!(level.stored_normals().iter().all(|&n| close(n, UP)));
    }

    /// A 3 x 3 terrain, level but for 8 m at the centre sample: each triangle is its own plane.
    fn bump() -> Terrain {
        terrain(3, |x, z| if (x, z) == (1, 1) { 8.0 } else { 0.0 })
    }

    /// 51c 10.1: the height is the plane of the triangle holding the point under 7.1's pattern.
    #[test]
    fn reads_the_height_of_the_triangle_under_the_point() {
        let bump = bump();
        // Tile (0, 0), even: above its diagonal (fz > fx) the triangle (0,0), (0,1), (1,1), where y = 2x.
        assert_eq!(bump.height_at(1.0, 3.0), 2.0);
        assert_eq!(bump.height_at(3.0, 1.0), 2.0);
        assert_eq!(bump.height_at(1.0, 2.0), 2.0);
        // Tile (1, 0), odd: below its diagonal (fx + fz <= 1) the triangle (1,0), (2,0), (1,1), where y = 2z.
        assert_eq!(bump.height_at(5.0, 1.0), 2.0);
        assert_eq!(bump.height_at(7.0, 3.0), 2.0);
        assert_eq!(bump.height_at(6.0, 1.0), 2.0);
        // On a plane every triangle agrees.
        let plane = terrain(5, |x, z| x as f32 + 2.0 * z as f32);
        assert!((plane.height_at(9.0, 5.0) - (2.25 + 2.5)).abs() < 1e-5);
    }

    #[test]
    fn has_no_ground_off_the_tiles() {
        let plane = terrain(3, |x, _| x as f32);
        for (x, z) in [
            (8.0, 1.0),
            (1.0, 8.0),
            (-4.0, 1.0),
            (1.0, -4.0),
            (f32::NAN, 1.0),
            (1.0, f32::INFINITY),
        ] {
            assert_eq!(plane.height_at(x, z), NO_GROUND, "({x}, {z})");
        }
        // Just inside the far edge, and (as the stock client truncates toward zero) just below 0, which tile 0 extends.
        assert!((plane.height_at(7.99, 1.0) - 1.9975).abs() < 1e-4);
        assert!((plane.height_at(1.0, 7.99) - 0.25).abs() < 1e-4);
        assert!((plane.height_at(-3.99, 1.0) + 0.9975).abs() < 1e-4);
        assert!((plane.height_at(1.0, -3.99) - 0.25).abs() < 1e-4);
    }

    /// 51c 10.2: up within 10 m of an edge, the stored normal exactly on a sample, else the triangle's normal from two
    /// 4 m edges, not normalised.
    #[test]
    fn reads_the_normal_at_a_point() {
        let plane = terrain(11, |x, _| x as f32);
        let triangle = [-4.0, 16.0, 0.0];
        for (x, z) in [
            (13.0, 14.0),
            (10.5, 20.0),
            (29.5, 20.0),
            (20.0, 10.5),
            (20.0, 29.5),
            (12.0, 13.0),
            (13.0, 12.0),
        ] {
            assert!(
                close(plane.normal_at(x, z), triangle),
                "({x}, {z}): {:?}",
                plane.normal_at(x, z)
            );
        }
        for (x, z) in [
            (10.0, 20.0),
            (30.0, 20.0),
            (20.0, 10.0),
            (20.0, 30.0),
            (5.0, 5.0),
            (39.0, 20.0),
        ] {
            assert_eq!(plane.normal_at(x, z), UP, "({x}, {z})");
        }
        let n = normalize([-1.0, 4.0, 0.0]);
        assert!(close(plane.normal_at(12.0, 12.0), n));
        let odd = std::array::from_fn(|i| 0.25 * (3.0 * n[i] + UP[i]));
        assert!(close(plane.normal_at(12.0, 16.0), odd));
    }

    #[test]
    fn is_inside_one_tile_in_from_each_edge() {
        let plane = terrain(11, |_, _| 0.0);
        for (x, z, inside) in [
            (4.0, 20.0, true),
            (3.99, 20.0, false),
            (36.0, 20.0, true),
            (36.01, 20.0, false),
            (20.0, 4.0, true),
            (20.0, 3.99, false),
            (20.0, 36.0, true),
            (20.0, 36.01, false),
        ] {
            assert_eq!(plane.is_inside(x, z), inside, "({x}, {z})");
        }
    }

    /// 51c 10.4: refused uphill (or across) where the level part of the unit normal exceeds 0.6430.
    #[test]
    fn refuses_steep_uphill_moves() {
        let steep = terrain(11, |x, _| 4.0 * x as f32);
        let (x, z) = (17.0, 18.0);
        assert!(steep.slope_blocks(x, z, [1.0, 0.0, 0.0]));
        assert!(steep.slope_blocks(x, z, [0.0, 0.0, 1.0]));
        assert!(!steep.slope_blocks(x, z, [-1.0, 0.0, 0.0]));
        // The limit: 3.4 m per 4 m sample gives 0.6478, 3.3 m gives 0.6365.
        assert!(terrain(11, |x, _| 3.4 * x as f32).slope_blocks(x, z, [1.0, 0.0, 0.0]));
        assert!(!terrain(11, |x, _| 3.3 * x as f32).slope_blocks(x, z, [1.0, 0.0, 0.0]));
        // Also along z.
        let steep = terrain(11, |_, z| 4.0 * z as f32);
        assert!(steep.slope_blocks(x, z, [0.0, 0.0, 1.0]));
        assert!(!steep.slope_blocks(x, z, [0.0, 0.0, -1.0]));
    }

    #[test]
    fn raises_a_camera_below_the_ground_plus_its_near_plane() {
        let plane = terrain(5, |x, _| x as f32);
        assert_eq!(plane.clamp_camera([8.0, 1.0, 8.0], 0.5), [8.0, 2.5, 8.0]);
        assert_eq!(plane.clamp_camera([8.0, 3.0, 8.0], 0.5), [8.0, 3.0, 8.0]);
        assert_eq!(plane.clamp_camera([40.0, -5.0, 8.0], 0.5), [40.0, -5.0, 8.0]);
    }

    /// 51c 10.7: a hit when at or below the ground now, or when the next frame's position is.
    #[test]
    fn finds_a_projectile_s_ground_hit() {
        let level = terrain(11, |_, _| 2.0);
        let down = [0.0, -1.0, 0.0];
        assert_eq!(
            level.projectile_hit([20.0, 2.0, 20.0], down, 0.0, 0.0),
            Some([20.0, 2.1, 20.0])
        );
        assert_eq!(
            level.projectile_hit([20.0, 1.0, 20.0], [0.0, 1.0, 0.0], 1.0, 1.0),
            Some([20.0, 2.1, 20.0])
        );
        // 1 m up, falling 1.5 m this frame: a hit; falling 0.8 m: none.
        assert_eq!(
            level.projectile_hit([20.0, 3.0, 20.0], down, 2.0, 0.75),
            Some([20.0, 2.1, 20.0])
        );
        assert_eq!(level.projectile_hit([20.0, 3.0, 20.0], down, 4.0, 0.2), None);
        assert_eq!(
            level.projectile_hit([20.0, 3.0, 20.0], [0.0, 1.0, 0.0], 2.0, 0.75),
            None
        );
        assert_eq!(level.projectile_hit([50.0, 1.0, 20.0], down, 1.0, 1.0), None);
        // Flying level into rising ground: the next position's ground is 1 m higher.
        let plane = terrain(11, |x, _| x as f32);
        let start = [16.5, 4.5, 20.0];
        assert_eq!(
            plane.projectile_hit(start, [1.0, 0.0, 0.0], 4.0, 1.0),
            Some([16.5, 4.225, 20.0])
        );
        assert_eq!(plane.projectile_hit(start, [-1.0, 0.0, 0.0], 4.0, 1.0), None);
        assert_eq!(
            plane.projectile_hit([20.0, 6.0, 16.5], [0.0, 0.0, 1.0], 4.0, 1.0),
            None
        );
    }

    fn ground(pick: Option<Pick>) -> [f32; 3] {
        match pick {
            Some(Pick::Ground(at)) => at,
            other => panic!("expected a ground hit: {other:?}"),
        }
    }

    /// 51c 10.6: a walk along the ray in 4 m steps inside the terrain, else the 4000 m box around the camera.
    #[test]
    fn picks_the_ground_under_a_ray() {
        let level = terrain(20, |_, _| 0.0);
        assert!(close(
            ground(level.pick([20.0, 10.0, 20.0], [0.0, -1.0, 0.0])),
            [20.0, 0.0, 20.0]
        ));
        assert!(close(
            ground(level.pick([6.0, 10.0, 6.0], [1.0, -1.0, 1.0])),
            [16.0, 0.0, 16.0]
        ));
        // Long rays over many tiles, each way, and along one axis.
        assert!(close(
            ground(level.pick([4.5, 30.0, 4.5], [1.0, -0.5, 1.0])),
            [64.5, 0.0, 64.5]
        ));
        assert!(close(
            ground(level.pick([70.0, 30.0, 70.0], [-1.0, -0.5, -1.0])),
            [10.0, 0.0, 10.0]
        ));
        assert!(close(
            ground(level.pick([20.0, 30.0, 6.0], [0.0, -0.5, 1.0])),
            [20.0, 0.0, 66.0]
        ));
        assert!(close(
            ground(level.pick([20.0, 30.0, 70.0], [0.0, -0.5, -1.0])),
            [20.0, 0.0, 10.0]
        ));
        // A sloping ground is hit where the ray meets it.
        let plane = terrain(20, |x, _| x as f32);
        let hit = ground(plane.pick([40.0, 30.0, 40.0], [0.0, -1.0, 0.0]));
        assert!(close(hit, [40.0, 10.0, 40.0]), "{hit:?}");
    }

    #[test]
    fn a_ray_that_misses_ends_on_the_box_around_the_camera() {
        let level = terrain(20, |_, _| 0.0);
        assert_eq!(
            level.pick([20.0, 10.0, 20.0], [0.0, 1.0, 0.0]),
            Some(Pick::Box([20.0, 2010.0, 20.0]))
        );
        assert_eq!(
            level.pick([20.0, 10.0, 20.0], [0.0, 2.0, 0.0]),
            Some(Pick::Box([20.0, 2010.0, 20.0]))
        );
        let Some(Pick::Box(at)) = level.pick([20.0, 10.0, 20.0], [1.0, 1.0, 0.0]) else {
            panic!("a box point");
        };
        assert!(close(at, [2020.0, 2010.0, 20.0]), "{at:?}");
        // Level rays never meet a level ground; a ray from outside the terrain is not walked at all.
        assert!(matches!(
            level.pick([20.0, 10.0, 20.0], [1.0, 0.0, 0.0]),
            Some(Pick::Box(_))
        ));
        assert!(matches!(
            level.pick([2.0, 10.0, 20.0], [1.0, -1.0, 0.0]),
            Some(Pick::Box(_))
        ));
        assert!(matches!(
            level.pick([20.0, 10.0, 2.0], [0.0, -1.0, 1.0]),
            Some(Pick::Box(_))
        ));
        assert_eq!(level.pick([20.0, 10.0, 20.0], [0.0, 0.0, 0.0]), None);
        assert_eq!(level.pick([f32::NAN, 10.0, 20.0], [0.0, -1.0, 0.0]), None);
        assert_eq!(level.pick([20.0, 10.0, 20.0], [0.0, f32::INFINITY, 0.0]), None);
    }

    /// A small fixed generator for test terrains and rays.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    /// Heights 0 to `range` m: a slope of at most `range` / 4 between samples.
    fn rough(side: usize, range: f32, seed: u64) -> Terrain {
        let mut r = Lcg(seed);
        Terrain::new(side, (0..side * side).map(|_| range * r.next()).collect()).unwrap()
    }

    #[test]
    fn no_ground_is_the_lowest_f32() {
        assert_eq!(NO_GROUND, f32::MIN);
    }

    #[test]
    fn reads_the_stored_normal_on_each_sample() {
        let rough = rough(12, 3.0, 7);
        for x in 3..9 {
            for z in 3..9 {
                let at = rough.normal_at(4.0 * x as f32, 4.0 * z as f32);
                assert_eq!(at, rough.stored_normals()[x * 12 + z], "sample ({x}, {z})");
            }
        }
    }

    /// 51c 10.1: "if fz > fx ... otherwise", and "if fx + fz > 1 ... otherwise": a point on the diagonal is in the
    /// second triangle.
    #[test]
    fn a_point_on_the_diagonal_takes_the_second_triangle() {
        let rough = rough(12, 3.0, 11);
        let normal = |tile: [usize; 2], index: usize| {
            let [a, b, c] = triangles(tile[0], tile[1])[index].map(|[x, z]| rough.position(x, z));
            upward_normal(a, b, c)
        };
        // Even tile (4, 4): on its diagonal, and either side.
        assert_eq!(rough.normal_at(18.0, 18.0), normal([4, 4], 1));
        assert_eq!(rough.normal_at(17.0, 18.0), normal([4, 4], 0));
        assert_eq!(rough.normal_at(18.0, 17.0), normal([4, 4], 1));
        // Odd tile (4, 5): on fx + fz = 1, and either side.
        assert_eq!(rough.normal_at(17.0, 23.0), normal([4, 5], 1));
        assert_eq!(rough.normal_at(17.5, 23.0), normal([4, 5], 0));
        assert_eq!(rough.normal_at(16.5, 23.0), normal([4, 5], 1));
        assert_ne!(normal([4, 4], 0), normal([4, 4], 1));
        assert_ne!(normal([4, 5], 0), normal([4, 5], 1));
    }

    /// The first point along the ray below the ground, found in 1 cm steps on the height query and then halved down.
    fn first_ground(terrain: &Terrain, eye: [f32; 3], direction: [f32; 3]) -> Option<[f32; 3]> {
        let length = direction.iter().map(|v| v * v).sum::<f32>().sqrt();
        let at = |s: f64| {
            std::array::from_fn::<f32, 3, _>(|i| {
                (f64::from(eye[i]) + f64::from(direction[i] / length) * s) as f32
            })
        };
        let above = |s: f64| {
            let p = at(s);
            p[1] - terrain.height_at(p[0], p[2])
        };
        for step in 0..20_000 {
            let (mut low, mut high) = (f64::from(step) * 0.01, f64::from(step + 1) * 0.01);
            if above(high) <= 0.0 {
                for _ in 0..40 {
                    let middle = 0.5 * (low + high);
                    if above(middle) > 0.0 {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                return Some(at(high));
            }
        }
        None
    }

    /// 51c 10.6 on rough ground, against a marched ray: rays steeper than any slope of the ground meet it once, so
    /// the walk's first hit is the marched one, wherever the ray crosses tile corners.
    #[test]
    fn picks_the_first_ground_along_rays_in_every_direction() {
        let side = 30;
        let rough = rough(side, 1.0, 3);
        let width = rough.width();
        let mut r = Lcg(5);
        let mut tested = 0;
        while tested < 150 {
            let eye = [
                12.0 + (width - 24.0) * r.next(),
                6.0 + 20.0 * r.next(),
                12.0 + (width - 24.0) * r.next(),
            ];
            let target = [
                12.0 + (width - 24.0) * r.next(),
                0.0,
                12.0 + (width - 24.0) * r.next(),
            ];
            let level = (target[0] - eye[0]).hypot(target[2] - eye[2]);
            let target_y = rough.height_at(target[0], target[2]) - 0.5;
            if (eye[1] - target_y) < 0.4 * level {
                continue;
            }
            let scale = 0.2 + 5.0 * r.next();
            let direction = [
                (target[0] - eye[0]) * scale,
                (target_y - eye[1]) * scale,
                (target[2] - eye[2]) * scale,
            ];
            let expected = first_ground(&rough, eye, direction).unwrap();
            let picked = ground(rough.pick(eye, direction));
            assert!(
                picked.iter().zip(expected).all(|(a, b)| (a - b).abs() < 2e-3),
                "eye {eye:?} direction {direction:?}: picked {picked:?}, marched {expected:?}"
            );
            tested += 1;
        }
        // Along each axis, both ways.
        let centre = width / 2.0;
        for direction in [
            [1.0, -0.5, 0.0],
            [-1.0, -0.5, 0.0],
            [0.0, -0.5, 1.0],
            [0.0, -0.5, -1.0],
        ] {
            let eye = [centre - 20.0 * direction[0], 12.0, centre - 20.0 * direction[2]];
            let expected = first_ground(&rough, eye, direction).unwrap();
            let picked = ground(rough.pick(eye, direction));
            assert!(
                picked.iter().zip(expected).all(|(a, b)| (a - b).abs() < 2e-3),
                "{direction:?}: {picked:?} {expected:?}"
            );
        }
    }
}
