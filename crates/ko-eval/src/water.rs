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
