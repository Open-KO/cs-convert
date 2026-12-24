//! Stock water culling, river animation and pond simulation (51c §§9.4–9.5).

pub const CAUSTIC_FRAMES: u8 = 32;
pub const CAUSTIC_FPS: f32 = 15.0;
pub const POND_WARMUP_STEPS: usize = 2000;
const DIAGONAL: f32 = 4.949_747_6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub centre: [f32; 3],
    pub radius: f32,
}

pub struct View {
    pub eye: [f32; 3],
    pub far_plane: f32,
    /// Unit normals point into the frustum. Signed distance is dot(normal, p) + w.
    pub planes: [[f32; 4]; 6],
}

impl View {
    pub fn includes(&self, sphere: Sphere) -> bool {
        let [x, y, z] = std::array::from_fn(|i| sphere.centre[i] - self.eye[i]);
        let [cx, cy, cz] = sphere.centre;
        (x * x + y * y + z * z).sqrt() <= self.far_plane + sphere.radius
            && self
                .planes
                .iter()
                .all(|&[nx, ny, nz, w]| nx * cx + ny * cy + nz * cz + w > -sphere.radius)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverVertex {
    pub position: [f32; 3],
    pub uv: [[f32; 2]; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bob {
    pub offset: f32,
    /// Bank columns have direction zero.
    pub direction: i8,
}

pub struct River {
    vertices: Vec<RiverVertex>,
    bob: Vec<Bob>,
    bounds: Sphere,
    bob_time: f32,
    visible: bool,
}

impl River {
    pub fn new(vertices: Vec<RiverVertex>) -> Option<Self> {
        if vertices.is_empty()
            || !vertices.len().is_multiple_of(4)
            || !vertices.iter().all(|v| {
                v.position
                    .iter()
                    .chain(v.uv.iter().flatten())
                    .all(|value| value.is_finite())
            })
        {
            return None;
        }
        let bounds = bounds(vertices.iter().map(|v| v.position), vertices[0].position[1], 2.0)?;
        let mut offset = 0.0;
        let mut increment = 0.002;
        let bob = (0..vertices.len())
            .map(|i| {
                let current = offset;
                if i % 4 == 0 {
                    offset += increment;
                    if offset > 0.02 {
                        increment = -0.002;
                    } else if offset < -0.02 {
                        increment = 0.002;
                    }
                }
                let direction = match i % 4 {
                    1 => -1,
                    2 => 1,
                    _ => 0,
                };
                Bob {
                    offset: current,
                    direction,
                }
            })
            .collect();
        Some(Self {
            vertices,
            bob,
            bounds,
            bob_time: 0.0,
            visible: false,
        })
    }

    pub fn vertices(&self) -> &[RiverVertex] {
        &self.vertices
    }

    pub fn bob(&self) -> &[Bob] {
        &self.bob
    }

    pub fn bounds(&self) -> Sphere {
        self.bounds
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    fn advance(&mut self, elapsed: f32) {
        let scroll = elapsed * 0.01;
        for vertex in &mut self.vertices {
            vertex.uv[0][1] += scroll;
            vertex.uv[1][1] += scroll;
        }
        self.bob_time += elapsed;
        if self.bob_time >= 0.1 {
            self.bob_time = 0.0;
            for (vertex, bob) in self.vertices.iter_mut().zip(&mut self.bob) {
                if bob.direction != 0 {
                    bob.offset += 0.001 * f32::from(bob.direction);
                    if bob.offset > 0.02 {
                        bob.direction = -1;
                    } else if bob.offset < -0.02 {
                        bob.direction = 1;
                    }
                    vertex.position[1] += bob.offset;
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Rivers {
    phase: f32,
}

impl Rivers {
    pub fn caustic_frame(&self) -> u8 {
        self.phase as u8
    }

    /// Update culling and animate the visible rivers with one shared caustic clock.
    pub fn advance(&mut self, rivers: &mut [River], elapsed: f32, mut visible: impl FnMut(Sphere) -> bool) {
        if !elapsed.is_finite() || elapsed < 0.0 {
            return;
        }
        let mut any_visible = false;
        for river in rivers {
            river.visible = visible(river.bounds);
            if river.visible {
                any_visible = true;
                river.advance(elapsed);
            }
        }
        if any_visible {
            let frames = elapsed * CAUSTIC_FPS;
            if frames.is_finite() {
                self.phase = (self.phase + frames) % f32::from(CAUSTIC_FRAMES);
            }
        }
    }
}

pub struct Pond {
    width: usize,
    vertices: Vec<[f32; 3]>,
    velocity: Vec<f32>,
    force: Vec<f32>,
    ceiling: f32,
    ripple_limit: f32,
    bounds: Sphere,
    visible: bool,
}

impl Pond {
    /// Apply the initial disturbance. Warm-up is camera-dependent and runs separately.
    pub fn new(width: usize, vertices: Vec<[f32; 3]>, wave_height: f32) -> Option<Self> {
        Self::raised(width, vertices, [wave_height; 3])
    }

    /// 51c §2.6 (Q-2117): a headerless-form pond, which has no wave height: vertex 0 raised by 0.2, vertex W by 0.2,
    /// then vertex 0 by 0.3 more, in place of the wave-height raises.
    pub fn with_fixed_raises(width: usize, vertices: Vec<[f32; 3]>) -> Option<Self> {
        Self::raised(width, vertices, [0.2, 0.2, 0.3])
    }

    /// The set-up of 51c §9.5 with its three raises: vertex 0, vertex W, then vertex 0 again.
    fn raised(width: usize, mut vertices: Vec<[f32; 3]>, raises: [f32; 3]) -> Option<Self> {
        if width < 2
            || vertices.len().checked_div(width)? < 2
            || !vertices.len().is_multiple_of(width)
            || !raises.iter().all(|raise| raise.is_finite())
            || !vertices.iter().flatten().all(|value| value.is_finite())
        {
            return None;
        }
        vertices[0][1] += raises[0];
        vertices[width][1] += raises[1];
        vertices[0][1] += raises[2];
        let ceiling = vertices[0][1];
        if !ceiling.is_finite() || !vertices[width][1].is_finite() {
            return None;
        }
        let ripple_limit = if ceiling == 0.0 {
            0.04
        } else {
            0.04 * ceiling.abs()
        };
        let scan = (width - 1) * (vertices.len() / width);
        let bounds = bounds(vertices[..scan].iter().copied(), vertices[1][1], 1.0)?;
        let velocity = vec![0.0; vertices.len()];
        let force = vec![0.0; vertices.len()];
        Some(Self {
            width,
            vertices,
            velocity,
            force,
            ceiling,
            ripple_limit,
            bounds,
            visible: false,
        })
    }

    pub fn vertices(&self) -> &[[f32; 3]] {
        &self.vertices
    }

    pub fn velocity(&self) -> &[f32] {
        &self.velocity
    }

    pub fn ceiling(&self) -> f32 {
        self.ceiling
    }

    pub fn ripple_limit(&self) -> f32 {
        self.ripple_limit
    }

    pub fn bounds(&self) -> Sphere {
        self.bounds
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    /// One wave step with the stock interior-to-neighbour force updates.
    pub fn step(&mut self) {
        self.force.fill(0.0);
        let width = self.width;
        let rows = self.vertices.len() / width;
        let limit = self.ripple_limit;
        for row in 1..rows - 1 {
            for column in 1..width - 1 {
                let centre = row * width + column;
                let north = centre + width;
                let south = centre - width;
                let sides = [north, centre + 1, south, centre - 1];
                let diagonals = [north + 1, south + 1, south - 1, north - 1];
                let neighbours = sides
                    .into_iter()
                    .map(|n| (n, 1.0))
                    .chain(diagonals.into_iter().map(|n| (n, DIAGONAL)));
                for (neighbour, scale) in neighbours {
                    let delta = (self.vertices[centre][1] - self.vertices[neighbour][1]) * scale;
                    let limit = limit * scale;
                    let force = delta.clamp(-limit, limit);
                    self.force[centre] -= force;
                    self.force[neighbour] += force;
                }
            }
        }
        for ((vertex, velocity), force) in self.vertices.iter_mut().zip(&mut self.velocity).zip(&self.force) {
            *velocity += force * 0.001;
            vertex[1] = (vertex[1] + *velocity).min(self.ceiling);
        }
    }
}

#[derive(Default)]
pub struct Ponds {
    accumulator: f32,
}

impl Ponds {
    /// The loading camera is fixed for all warm-up steps.
    pub fn warm_up(&self, ponds: &mut [Pond], visible: impl FnMut(Sphere) -> bool) {
        step_visible(ponds, POND_WARMUP_STEPS, visible);
    }

    /// Advance a frame and return the number of wave steps scheduled.
    pub fn advance(
        &mut self,
        ponds: &mut [Pond],
        frames_per_second: f32,
        visible: impl FnMut(Sphere) -> bool,
    ) -> usize {
        let mut steps = 0;
        if frames_per_second.is_finite() && frames_per_second >= 0.1 {
            self.accumulator += 1.2 * 30.0 / frames_per_second;
            steps = if frames_per_second >= 30.0 {
                usize::from(self.accumulator > 1.0)
            } else {
                self.accumulator as usize
            };
            self.accumulator -= steps as f32;
        }
        step_visible(ponds, steps, visible);
        steps
    }
}

fn step_visible(ponds: &mut [Pond], steps: usize, mut visible: impl FnMut(Sphere) -> bool) {
    for pond in ponds {
        pond.visible = visible(pond.bounds);
        if pond.visible {
            for _ in 0..steps {
                pond.step();
            }
        }
    }
}

fn bounds(mut vertices: impl Iterator<Item = [f32; 3]>, y: f32, scale: f32) -> Option<Sphere> {
    let [x, _, z] = vertices.next()?;
    let (mut min_x, mut max_x, mut min_z, mut max_z) = (x, x, z, z);
    for [x, _, z] in vertices {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_z = min_z.min(z);
        max_z = max_z.max(z);
    }
    let dx = max_x - min_x;
    let dz = max_z - min_z;
    let radius = scale * dx.max(dz);
    radius.is_finite().then_some(Sphere {
        centre: [min_x + dx * 0.5, y, min_z + dz * 0.5],
        radius,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    /// A box view: each plane keeps one side of |axis| <= 10 around the origin.
    fn view(eye: [f32; 3], far_plane: f32) -> View {
        let planes = [
            [1.0, 0.0, 0.0, 10.0],
            [-1.0, 0.0, 0.0, 10.0],
            [0.0, 1.0, 0.0, 10.0],
            [0.0, -1.0, 0.0, 10.0],
            [0.0, 0.0, 1.0, 10.0],
            [0.0, 0.0, -1.0, 10.0],
        ];
        View {
            eye,
            far_plane,
            planes,
        }
    }

    #[test]
    fn a_view_includes_spheres_that_reach_inside_every_plane_and_the_far_distance() {
        let box_view = view([0.0; 3], 1000.0);
        for axis in 0..3 {
            for sign in [1.0, -1.0] {
                let at = |d: f32, radius: f32| {
                    let mut centre = [0.0; 3];
                    centre[axis] = sign * d;
                    Sphere { centre, radius }
                };
                assert!(box_view.includes(at(10.5, 1.0)), "axis {axis} sign {sign}");
                assert!(!box_view.includes(at(11.0, 1.0)), "axis {axis} sign {sign}");
            }
        }
        let far = view([0.0; 3], 6.0);
        assert!(far.includes(Sphere {
            centre: [3.0, 4.0, 4.0],
            radius: 0.5
        }));
        assert!(!far.includes(Sphere {
            centre: [3.0, 4.0, 4.0],
            radius: 0.3
        }));
        assert!(far.includes(Sphere {
            centre: [4.0, 4.0, 3.0],
            radius: 0.5
        }));
        assert!(!far.includes(Sphere {
            centre: [4.0, 3.0, 4.0],
            radius: 0.3
        }));
        // The distance is from the eye.
        let moved = view([3.0, 4.0, 0.0], 6.0);
        assert!(moved.includes(Sphere {
            centre: [3.0, 4.0, 6.0],
            radius: 0.0
        }));
        assert!(
            !moved.includes(
                Sphere {
                    centre: [3.0, 4.0, 6.0],
                    radius: 0.0
                }
                .moved([0.0, 0.0, 0.1])
            )
        );
        assert!(!view([-3.0, 0.0, 0.0], 6.0).includes(Sphere {
            centre: [3.5, 0.0, 0.0],
            radius: 0.4
        }));
        assert!(!view([0.0, -3.0, 0.0], 6.0).includes(Sphere {
            centre: [0.0, 3.5, 0.0],
            radius: 0.4
        }));
    }

    impl Sphere {
        fn moved(self, by: [f32; 3]) -> Self {
            Self {
                centre: std::array::from_fn(|i| self.centre[i] + by[i]),
                ..self
            }
        }
    }

    /// `rows` rows of four vertices: x 0..3 across, z 2 per row, y rising 0.1 per vertex from 5.
    fn river_vertices(rows: usize) -> Vec<RiverVertex> {
        (0..rows * 4)
            .map(|n| RiverVertex {
                position: [(n % 4) as f32, 5.0 + n as f32 * 0.1, (n / 4) as f32 * 2.0],
                uv: [[n as f32, 0.5], [0.25, n as f32]],
            })
            .collect()
    }

    #[test]
    fn a_river_takes_whole_rows_of_finite_vertices() {
        assert!(River::new(Vec::new()).is_none());
        let mut five = river_vertices(2);
        five.pop();
        five.pop();
        five.pop();
        assert!(River::new(five).is_none());
        for (vertex, value) in [(0, 0), (3, 1), (5, 2), (6, 3), (7, 4)] {
            let mut bad = river_vertices(2);
            let target = &mut bad[vertex];
            match value {
                0 => target.position[0] = f32::NAN,
                1 => target.position[2] = f32::INFINITY,
                2 => target.uv[0][1] = f32::NAN,
                3 => target.uv[1][0] = f32::NEG_INFINITY,
                _ => target.position[1] = f32::NAN,
            }
            assert!(River::new(bad).is_none(), "vertex {vertex}");
        }
    }

    /// 51c 9.4: the middle of the x and z ranges at the first vertex's height; twice the larger range.
    #[test]
    fn a_river_s_sphere_spans_twice_its_larger_range() {
        let river = River::new(river_vertices(3)).unwrap();
        assert_eq!(
            river.bounds(),
            Sphere {
                centre: [1.5, 5.0, 2.0],
                radius: 8.0
            }
        );
        let wide: Vec<_> = river_vertices(1)
            .into_iter()
            .map(|mut v| {
                v.position[0] *= 10.0;
                v
            })
            .collect();
        assert_eq!(
            River::new(wide).unwrap().bounds(),
            Sphere {
                centre: [15.0, 5.0, 0.0],
                radius: 60.0
            }
        );
        assert!(!river.visible());
        assert_eq!(river.vertices(), &river_vertices(3)[..]);
    }

    /// 51c 9.4: positions 1 and 2 of each row bob, down and up; offsets come from a running value that steps by
    /// 0.002 at every fourth vertex and turns past ±0.02.
    #[test]
    fn a_river_s_bob_starts_from_a_running_offset() {
        let river = River::new(river_vertices(40)).unwrap();
        let bob = river.bob();
        assert_eq!(
            bob.iter().take(8).map(|b| b.direction).collect::<Vec<_>>(),
            [0, -1, 1, 0, 0, -1, 1, 0]
        );
        // Row k's bank vertex takes the running value a(k); its other three take a(k + 1), the value after the step.
        let a: Vec<f32> = (0..40).map(|k| bob[4 * k].offset).collect();
        assert_eq!(a[0], 0.0);
        for k in 0..39 {
            for (n, vertex) in bob.iter().enumerate().take(4 * k + 4).skip(4 * k + 1) {
                assert_eq!(vertex.offset, a[k + 1], "vertex {n}");
            }
        }
        // Steps of 0.002 that turn once the value is past 0.02 (in f32 that is after ten steps), then past -0.02.
        let mut step = 0.002f32;
        for k in 0..39 {
            assert!(
                (a[k + 1] - a[k] - step).abs() < 1e-6,
                "row {k}: {} to {}",
                a[k],
                a[k + 1]
            );
            if a[k + 1] > 0.02 {
                step = -0.002;
            } else if a[k + 1] < -0.02 {
                step = 0.002;
            }
        }
        let (low, high) = a.iter().fold((0.0f32, 0.0f32), |(l, h), &v| (l.min(v), h.max(v)));
        assert!((0.0199..0.0221).contains(&high), "{high}");
        assert!((-0.0221..-0.0199).contains(&low), "{low}");
        assert!(a[10] > 0.02 && a[11] < a[10], "{} {}", a[10], a[11]);
    }

    #[test]
    fn rivers_in_view_crawl_bob_and_share_a_caustic_clock() {
        let mut rivers = [
            River::new(river_vertices(2)).unwrap(),
            River::new(river_vertices(1)).unwrap(),
        ];
        let spheres = [rivers[0].bounds(), rivers[1].bounds()];
        let mut clock = Rivers::default();
        let mut seen = Vec::new();
        clock.advance(&mut rivers, 0.05, |s| {
            seen.push(s);
            s == spheres[0]
        });
        assert_eq!(seen, spheres);
        assert!(rivers[0].visible() && !rivers[1].visible());
        let start = river_vertices(2);
        let crawled = rivers[0].vertices()[5];
        assert_eq!(crawled.uv[0][0], start[5].uv[0][0]);
        assert!(near(crawled.uv[0][1], start[5].uv[0][1] + 0.0005));
        assert_eq!(crawled.uv[1][0], start[5].uv[1][0]);
        assert!(near(crawled.uv[1][1], start[5].uv[1][1] + 0.0005));
        assert_eq!(crawled.position, start[5].position);
        assert_eq!(rivers[1].vertices(), &river_vertices(1)[..]);
        assert!(near(f32::from(clock.caustic_frame()), 0.0));
        // The second 0.05 s makes 0.1 s: positions 1 and 2 bob by their new offsets.
        clock.advance(&mut rivers, 0.05, |_| true);
        let now = rivers[0].vertices();
        assert!(near(now[1].position[1], start[1].position[1] + 0.001));
        assert!(near(now[2].position[1], start[2].position[1] + 0.003));
        assert!(near(now[5].position[1], start[5].position[1] + 0.003));
        assert_eq!(now[0].position, start[0].position);
        assert_eq!(now[3].position, start[3].position);
        assert!(near(rivers[0].bob()[1].offset, 0.001) && near(rivers[0].bob()[2].offset, 0.003));
        assert_eq!(rivers[1].vertices()[1].position, river_vertices(1)[1].position);
        // The timer resets rather than subtracting: 0.15 s bobs once, and 0.05 s more does not.
        clock.advance(&mut rivers, 0.15, |_| true);
        let after = rivers[0].vertices()[2].position[1];
        clock.advance(&mut rivers, 0.05, |_| true);
        assert_eq!(rivers[0].vertices()[2].position[1], after);
        // 15 frames per second, wrapping at 32, only while some river is in view.
        let mut clock = Rivers::default();
        clock.advance(&mut rivers, 1.0, |_| true);
        assert_eq!(clock.caustic_frame(), 15);
        clock.advance(&mut rivers, 1.5, |_| true);
        assert_eq!(clock.caustic_frame(), 5);
        clock.advance(&mut rivers, 1.0, |_| false);
        assert_eq!(clock.caustic_frame(), 5);
        assert!(!rivers[0].visible());
        for elapsed in [-0.5, f32::NAN, f32::INFINITY] {
            clock.advance(&mut rivers, elapsed, |_| true);
            assert_eq!(clock.caustic_frame(), 5);
            assert!(!rivers[0].visible());
        }
    }

    #[test]
    fn a_bobbing_vertex_turns_past_two_hundredths() {
        let mut rivers = [River::new(river_vertices(1)).unwrap()];
        let mut clock = Rivers::default();
        let (mut low, mut high) = (0.0f32, 0.0f32);
        for _ in 0..40 {
            let before = rivers[0].bob()[1].offset;
            clock.advance(&mut rivers, 0.1, |_| true);
            let bob = rivers[0].bob();
            assert!((bob[1].offset - before).abs() > 0.0009);
            low = low.min(bob[1].offset);
            high = high.max(bob[2].offset);
        }
        // Vertex 1 went down from 0.002 and turned below -0.02; vertex 2 went up and turned above 0.02.
        let bob = rivers[0].bob();
        assert_eq!((bob[1].direction, bob[2].direction), (1, -1));
        assert!((-0.0211..-0.0199).contains(&low), "{low}");
        assert!((0.0199..0.0211).contains(&high), "{high}");
        // Both have since come back about half way.
        assert!(
            bob[1].offset > -0.01 && bob[2].offset < 0.01,
            "{} {}",
            bob[1].offset,
            bob[2].offset
        );
    }

    /// A W x H pond at height `y`, with x 2 m and z 3 m apart.
    fn pond_vertices(width: usize, rows: usize, y: f32) -> Vec<[f32; 3]> {
        (0..width * rows)
            .map(|n| [(n % width) as f32 * 2.0, y, (n / width) as f32 * 3.0])
            .collect()
    }

    #[test]
    fn a_pond_takes_a_grid_of_at_least_two_by_two() {
        assert!(Pond::new(1, pond_vertices(1, 4, 0.0), 0.1).is_none());
        assert!(Pond::new(3, pond_vertices(3, 1, 0.0), 0.1).is_none());
        assert!(Pond::new(0, Vec::new(), 0.1).is_none());
        let mut ragged = pond_vertices(3, 3, 0.0);
        ragged.pop();
        assert!(Pond::new(3, ragged, 0.1).is_none());
        assert!(Pond::new(3, pond_vertices(3, 3, 0.0), f32::NAN).is_none());
        let mut bad = pond_vertices(3, 3, 0.0);
        bad[8][2] = f32::INFINITY;
        assert!(Pond::new(3, bad, 0.1).is_none());
        assert!(Pond::new(2, pond_vertices(2, 2, 0.0), 0.1).is_some());
        // Raises that overflow: vertex 0's ceiling, or vertex W alone.
        assert!(Pond::new(2, pond_vertices(2, 2, f32::MAX), f32::MAX).is_none());
        let mut high = pond_vertices(2, 2, 0.0);
        high[2][1] = f32::MAX;
        assert!(Pond::new(2, high, f32::MAX / 4.0).is_none());
    }

    /// 51c 9.5: vertex 0 is raised twice and W once; vertex 0's height is the ceiling, and m is 0.04 times its size.
    #[test]
    fn a_pond_s_raises_set_its_ceiling_and_ripple_limit() {
        let pond = Pond::new(3, pond_vertices(3, 3, 1.0), 0.5).unwrap();
        assert_eq!(pond.vertices()[0][1], 2.0);
        assert_eq!(pond.vertices()[3][1], 1.5);
        assert_eq!(pond.vertices()[1][1], 1.0);
        assert_eq!(pond.ceiling(), 2.0);
        assert!(near(pond.ripple_limit(), 0.08));
        assert_eq!(pond.velocity(), &[0.0; 9]);
        assert!(!pond.visible());
        let below = Pond::new(3, pond_vertices(3, 3, -3.0), 0.5).unwrap();
        assert_eq!(below.ceiling(), -2.0);
        assert!(near(below.ripple_limit(), 0.08));
        let level = Pond::new(3, pond_vertices(3, 3, -1.0), 0.5).unwrap();
        assert_eq!(level.ceiling(), 0.0);
        assert_eq!(level.ripple_limit(), 0.04);
        let fixed = Pond::with_fixed_raises(3, pond_vertices(3, 3, 1.0)).unwrap();
        assert!(near(fixed.vertices()[0][1], 1.5));
        assert!(near(fixed.vertices()[3][1], 1.2));
        assert!(near(fixed.ceiling(), 1.5));
    }

    /// 51c 9.5: the first (W - 1) x H vertices in file order, at vertex 1's height, radius the larger range.
    #[test]
    fn a_pond_s_sphere_covers_the_vertices_the_stock_client_scans() {
        let mut vertices = pond_vertices(3, 3, 0.0);
        vertices[1][1] = 1.25;
        let pond = Pond::new(3, vertices, 0.0).unwrap();
        assert_eq!(
            pond.bounds(),
            Sphere {
                centre: [2.0, 1.25, 1.5],
                radius: 4.0
            }
        );
        let mut wide = pond_vertices(4, 2, 0.0);
        wide[7][0] = 50.0;
        wide[6][2] = 30.0;
        let wide = Pond::new(4, wide, 0.0).unwrap();
        // Six of eight: all of row 0 and vertices 4 and 5 of row 1.
        assert_eq!(
            wide.bounds(),
            Sphere {
                centre: [3.0, 0.0, 1.5],
                radius: 6.0
            }
        );
    }

    /// 51c 9.5 step 2 on a 3 x 3 pond: the centre against four sides and four diagonals; edges exert nothing.
    #[test]
    fn a_wave_step_moves_the_centre_and_its_neighbours() {
        let mut vertices = pond_vertices(3, 3, 0.0);
        vertices[4][1] = -0.01;
        let mut pond = Pond::new(3, vertices, 0.0).unwrap();
        assert_eq!(pond.ripple_limit(), 0.04);
        pond.step();
        let k = DIAGONAL;
        let centre = 0.001 * (4.0 * 0.01 + 4.0 * 0.01 * k);
        let y = |n: usize| pond.vertices()[n][1];
        assert!(near(y(4), -0.01 + centre), "{}", y(4));
        assert!(near(pond.velocity()[4], centre));
        for side in [1, 3, 5, 7] {
            assert!(near(y(side), -0.00001), "side {side}: {}", y(side));
        }
        for corner in [0, 2, 6, 8] {
            assert!(near(y(corner), -0.00001 * k), "corner {corner}: {}", y(corner));
        }
        // No damping: the next step adds its velocity to the last.
        let before: Vec<f32> = pond.vertices().iter().map(|v| v[1]).collect();
        let velocity = pond.velocity()[1];
        pond.step();
        assert!(pond.velocity()[1] < velocity);
        assert!(near(pond.vertices()[1][1], before[1] + pond.velocity()[1]));
    }

    #[test]
    fn a_wave_step_clamps_each_difference_and_the_height() {
        let mut vertices = pond_vertices(3, 3, -1.0);
        vertices[4][1] = 0.5;
        let mut pond = Pond::new(3, vertices, 0.5).unwrap();
        // Vertex 0 is 0 and the ceiling; vertex 3 is -0.5; the others -1. m is 0.04.
        assert_eq!(pond.ceiling(), 0.0);
        pond.step();
        let k = DIAGONAL;
        let m = 0.04;
        let y = |n: usize| pond.vertices()[n][1];
        // The centre, above the ceiling, is held at it.
        assert_eq!(y(4), 0.0);
        assert!(near(pond.velocity()[4], -0.001 * (4.0 * m + 4.0 * m * k)));
        assert!(near(y(3), -0.5 + 0.001 * m));
        assert!(near(y(1), -1.0 + 0.001 * m));
        assert!(near(y(0), 0.0f32.min(0.001 * m * k)));
        assert!(near(y(8), -1.0 + 0.001 * m * k));
    }

    /// A 4 x 3 pond has two interior vertices, which push on each other.
    #[test]
    fn a_wave_step_covers_every_interior_vertex() {
        let mut vertices = pond_vertices(4, 3, 0.0);
        vertices[6][1] = -0.01;
        let mut pond = Pond::new(4, vertices, 0.0).unwrap();
        pond.step();
        let y = |n: usize| pond.vertices()[n][1];
        // Vertices 5 and 6 are both interior: each pushes on the other, so 5 feels the difference twice.
        assert!(near(y(5), -0.00002), "{}", y(5));
        assert!(
            near(y(6), -0.01 + 0.001 * 0.01 * (5.0 + 4.0 * DIAGONAL)),
            "{}",
            y(6)
        );
        assert!(near(y(7), -0.00001), "{}", y(7));
        assert!(near(y(1), -0.00001 * DIAGONAL));
        assert!(near(y(0), 0.0));
        assert!(near(y(4), 0.0));
    }

    #[test]
    fn ponds_step_about_36_times_a_second() {
        let mut ponds = Ponds::default();
        let none: &mut [Pond] = &mut [];
        let mut steps = |ponds: &mut Ponds, fps: f32| ponds.advance(none, fps, |_| true);
        // At 60 fps 0.6 a frame, one step once past 1.
        assert_eq!(steps(&mut ponds, 60.0), 0);
        assert_eq!(steps(&mut ponds, 60.0), 1);
        assert_eq!(steps(&mut ponds, 60.0), 0);
        // At 36 fps exactly 1 a frame: a step needs more than 1.
        let mut ponds = Ponds::default();
        assert_eq!(steps(&mut ponds, 36.0), 0);
        assert_eq!(steps(&mut ponds, 36.0), 1);
        // At 30 fps never more than one a frame, though the remainder grows to 1.2.
        let mut ponds = Ponds::default();
        assert_eq!(
            (0..6).map(|_| steps(&mut ponds, 30.0)).collect::<Vec<_>>(),
            [1; 6]
        );
        // Below 30 fps every whole step held, keeping the fraction.
        let mut ponds = Ponds::default();
        assert_eq!(steps(&mut ponds, 10.0), 3);
        assert_eq!(steps(&mut ponds, 10.0), 4);
        let mut ponds = Ponds::default();
        assert_eq!(steps(&mut ponds, 0.1), 360);
        for fps in [0.09, 0.0, -30.0, f32::NAN, f32::INFINITY] {
            let mut ponds = Ponds::default();
            assert_eq!(steps(&mut ponds, fps), 0, "{fps}");
            assert_eq!(steps(&mut ponds, 60.0), 0, "{fps} then 60");
        }
    }

    #[test]
    fn only_ponds_in_view_warm_up_and_step() {
        let mut vertices = pond_vertices(3, 3, 0.0);
        vertices[4][1] = -0.01;
        let shown = Pond::new(3, vertices.clone(), 0.0).unwrap();
        let mut far = vertices;
        for v in &mut far {
            v[0] += 100.0;
        }
        let hidden = Pond::new(3, far, 0.0).unwrap();
        let hidden_bounds = hidden.bounds();
        let mut ponds = [shown, hidden];
        let mut seen = Vec::new();
        Ponds::default().warm_up(&mut ponds, |s| {
            seen.push(s);
            s != hidden_bounds
        });
        assert_eq!(seen.len(), 2);
        assert!(ponds[0].visible() && !ponds[1].visible());
        assert_ne!(ponds[0].vertices()[4][1], -0.01);
        assert_eq!(ponds[1].vertices()[4][1], -0.01);
        // 2000 steps: compare one against a single-step pond.
        let mut once = Pond::new(3, pond_vertices(3, 3, 0.0), 0.0).unwrap();
        once.vertices[4][1] = -0.01;
        once.step();
        assert_ne!(ponds[0].vertices()[4][1], once.vertices()[4][1]);
        let mut by_frame = [Pond::new(3, pond_vertices(3, 3, 0.0), 0.0).unwrap()];
        by_frame[0].vertices[4][1] = -0.01;
        assert_eq!(Ponds::default().advance(&mut by_frame, 10.0, |_| true), 3);
        assert!(by_frame[0].visible());
        let mut three = Pond::new(3, pond_vertices(3, 3, 0.0), 0.0).unwrap();
        three.vertices[4][1] = -0.01;
        for _ in 0..3 {
            three.step();
        }
        assert_eq!(by_frame[0].vertices(), three.vertices());
        let mut hidden = [Pond::new(3, pond_vertices(3, 3, 0.0), 0.0).unwrap()];
        hidden[0].vertices[4][1] = -0.01;
        assert_eq!(Ponds::default().advance(&mut hidden, 10.0, |_| false), 3);
        assert_eq!(hidden[0].vertices()[4][1], -0.01);
        assert_eq!(POND_WARMUP_STEPS, 2000);
    }

    /// Signed distance from a plane with every component non-zero: 0.48 x + 0.6 y + 0.64 z - 5.
    #[test]
    fn a_view_uses_every_term_of_each_plane() {
        let open = [0.0, 0.0, 0.0, 100.0];
        let oblique = View {
            eye: [1.0, 2.0, 3.0],
            far_plane: 100.0,
            planes: [[0.48, 0.6, 0.64, -5.0], open, open, open, open, open],
        };
        // At (1, 2, 3) the distance is -1.4.
        assert!(oblique.includes(Sphere {
            centre: [1.0, 2.0, 3.0],
            radius: 1.5
        }));
        assert!(!oblique.includes(Sphere {
            centre: [1.0, 2.0, 3.0],
            radius: 1.3
        }));
    }

    #[test]
    fn bounds_span_ranges_that_start_away_from_zero() {
        let river: Vec<_> = river_vertices(3)
            .into_iter()
            .map(|mut v| {
                v.position[0] += 100.0;
                v.position[2] += 50.0;
                v
            })
            .collect();
        assert_eq!(
            River::new(river).unwrap().bounds(),
            Sphere {
                centre: [101.5, 5.0, 52.0],
                radius: 8.0
            }
        );
        let pond: Vec<_> = pond_vertices(3, 3, 0.0)
            .into_iter()
            .map(|[x, y, z]| [x + 20.0, y, z + 30.0])
            .collect();
        assert_eq!(
            Pond::new(3, pond, 0.0).unwrap().bounds(),
            Sphere {
                centre: [22.0, 0.0, 31.5],
                radius: 4.0
            }
        );
        // The scan covers vertex 5 of a 3 x 3 pond, the last of (W - 1) x H = 6, and not vertex 6.
        let mut pond = pond_vertices(3, 3, 0.0);
        pond[5][0] = 40.0;
        pond[6][0] = -40.0;
        assert_eq!(
            Pond::new(3, pond, 0.0).unwrap().bounds(),
            Sphere {
                centre: [20.0, 0.0, 1.5],
                radius: 40.0
            }
        );
    }

    #[test]
    fn a_frame_of_no_time_still_updates_what_is_in_view() {
        let mut rivers = [River::new(river_vertices(1)).unwrap()];
        let mut clock = Rivers::default();
        clock.advance(&mut rivers, 0.0, |_| true);
        assert!(rivers[0].visible());
        assert_eq!(rivers[0].vertices(), &river_vertices(1)[..]);
        assert_eq!(clock.caustic_frame(), 0);
    }

    /// 51c 9.4: the sign turns only once the offset is past ±0.02; an offset landing on 0.02 keeps going.
    #[test]
    fn a_bob_turns_only_past_two_hundredths() {
        // An offset that one bob takes exactly to 0.02 (or -0.02) in f32.
        let landing = |target: f32, step: f32| {
            let mut o = target - step;
            for _ in 0..64 {
                if o + step == target {
                    return o;
                }
                o = f32::from_bits(if o + step < target {
                    o.to_bits() + 1
                } else {
                    o.to_bits() - 1
                });
            }
            panic!("no f32 lands on {target}");
        };
        let mut rivers = [River::new(river_vertices(1)).unwrap()];
        rivers[0].bob[2].offset = landing(0.02, 0.001);
        rivers[0].bob[1].offset = landing(-0.02, -0.001);
        Rivers::default().advance(&mut rivers, 0.1, |_| true);
        let bob = rivers[0].bob();
        assert_eq!((bob[2].offset, bob[2].direction), (0.02, 1));
        assert_eq!((bob[1].offset, bob[1].direction), (-0.02, -1));
    }
}
