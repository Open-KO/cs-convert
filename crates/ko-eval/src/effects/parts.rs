use std::f32::consts::FRAC_PI_2;

use super::math::*;
use super::particles::Pool;
use super::*;

pub(super) struct Context<'a, S> {
    pub dt: f32,
    pub camera: Camera,
    pub scene: &'a S,
    pub placement: Placement,
    pub effect_scale: f32,
    pub scaled: bool,
}

#[derive(Clone)]
pub(super) struct PartState<'a> {
    pub slot: usize,
    pub part: Part<'a>,
    pub state: State,
    pub clock: f32,
    blink_clock: f32,
    shown: bool,
    position: Vec3,
    velocity: Vec3,
    runtime: Runtime,
}

#[derive(Clone)]
enum Runtime {
    Particle(Pool),
    Billboard {
        size: [f32; 2],
        growth: [f32; 2],
        turn: f32,
    },
    Mesh {
        growth: Vec3,
        uv: [f32; 2],
        flipbooks: Vec<f32>,
    },
    Ground {
        size: [f32; 2],
        positions: Option<[Vec3; 10]>,
    },
}

impl<'a> PartState<'a> {
    pub fn new(
        slot: usize,
        mut part: Part<'a>,
        kind: InstanceKind,
        draws: &mut Draws<'_>,
    ) -> Result<Self, Error> {
        if kind != InstanceKind::Direct {
            part.common.show_time = 0.0;
            part.common.hide_time = 0.0;
            match &mut part.kind {
                PartKind::Mesh(mesh) => mesh.blink_fade = false,
                PartKind::Ground(ground) => ground.on_objects = false,
                _ => {}
            }
        }
        let c = part.common;
        if ![
            c.start_time,
            c.life,
            c.fade_in,
            c.fade_out,
            c.show_time,
            c.hide_time,
            c.fps,
        ]
        .into_iter()
        .chain(c.offset)
        .chain(c.velocity)
        .chain(c.acceleration)
        .chain(c.spin)
        .all(f32::is_finite)
        {
            return Err(Error::Invalid("common part fields"));
        }
        let runtime = match part.kind {
            PartKind::Particle(p) => Runtime::Particle(Pool::new(p)?),
            PartKind::Billboard(b) => Runtime::Billboard {
                size: b.size,
                growth: b.growth,
                turn: 0.0,
            },
            PartKind::Mesh(m) => Runtime::Mesh {
                growth: m.growth,
                uv: [0.0; 2],
                flipbooks: vec![0.0; m.shape.sections.len()],
            },
            PartKind::Ground(g) => Runtime::Ground {
                size: g.size,
                positions: None,
            },
        };
        let mut state = Self {
            slot,
            part,
            runtime,
            state: State::Dead,
            clock: 0.0,
            blink_clock: 0.0,
            shown: true,
            position: c.offset,
            velocity: c.velocity,
        };
        state.reset(draws)?;
        Ok(state)
    }

    pub fn is_dead(&self) -> bool {
        self.state == State::Dead
    }

    pub fn ready(&mut self) {
        self.state = State::Ready;
    }

    pub fn stop(&mut self) {
        if !self.is_dead() {
            self.state = State::Dying;
            self.set_clock(self.part.common.stop_time());
        }
    }

    pub fn set_clock(&mut self, clock: f32) {
        self.clock = clock;
    }

    pub fn reset(&mut self, draws: &mut Draws<'_>) -> Result<(), Error> {
        self.state = State::Dead;
        self.set_clock(0.0);
        self.blink_clock = 0.0;
        self.shown = true;
        self.position = self.part.common.offset;
        self.velocity = self.part.common.velocity;
        match (&mut self.runtime, self.part.kind) {
            (Runtime::Particle(pool), PartKind::Particle(p)) => pool.reset(p, draws)?,
            (Runtime::Billboard { size, growth, turn }, PartKind::Billboard(b)) => {
                *size = b.size;
                *growth = b.growth;
                *turn = 0.0;
            }
            (Runtime::Mesh { growth, uv, .. }, PartKind::Mesh(m)) => {
                *growth = m.growth;
                *uv = [0.0; 2];
            }
            (Runtime::Ground { size, positions }, PartKind::Ground(g)) => {
                *size = g.size;
                *positions = None;
            }
            _ => return Err(Error::Invalid("part state")),
        }
        Ok(())
    }

    pub fn billboard_texture(&self) -> Option<(TextureFrame, u32)> {
        let PartKind::Billboard(b) = self.part.kind else {
            return None;
        };
        let textures = self.part.common.textures;
        Some((
            flipbook(textures, self.clock, self.part.common.fps, b.loop_frames),
            textures.count,
        ))
    }

    pub fn step(
        &mut self,
        bundle_clock: f32,
        context: &Context<'_, impl Scene>,
        draws: &mut Draws<'_>,
    ) -> Result<PartFrame, Error> {
        let c = self.part.common;
        if self.state == State::Ready && bundle_clock >= c.start_time {
            self.state = State::Live;
            self.shown = true;
            self.blink_clock = 0.0;
        }
        let mut geometry = self.empty_geometry();
        if matches!(self.state, State::Live | State::Dying) {
            self.clock += context.dt;
            self.blink_clock += context.dt;
            if self.state == State::Live && c.life > 0.0 && self.clock >= c.stop_time() {
                self.stop();
            }
            if self.state == State::Live {
                let duration = if self.shown { c.show_time } else { c.hide_time };
                if duration > 0.0 && self.blink_clock >= duration {
                    self.shown = !self.shown;
                    self.blink_clock = 0.0;
                }
            }
            if self.state == State::Dying && self.has_ended() {
                self.reset(draws)?;
                return Ok(self.frame(geometry));
            }
            self.velocity = add(self.velocity, scale(c.acceleration, context.dt));
            self.position = add(self.position, scale(self.velocity, context.dt));
            let pose = PartPose {
                common: c,
                clock: self.clock,
                position: self.position,
                velocity: self.velocity,
                state: self.state,
                shown: self.shown,
                blink_clock: self.blink_clock,
            };
            geometry = match (&mut self.runtime, self.part.kind) {
                (Runtime::Particle(pool), PartKind::Particle(p)) => {
                    Geometry::Particles(pool.step(p, pose, context, draws)?)
                }
                (Runtime::Billboard { size, growth, turn }, PartKind::Billboard(b)) => {
                    *growth = add(*growth, scale(b.grow_acceleration, context.dt));
                    *size = add(*size, scale(*growth, context.dt));
                    if b.turning {
                        *turn += 50.0 * context.dt;
                    }
                    let texture = flipbook(c.textures, self.clock, c.fps, b.loop_frames);
                    let quad = (texture.index.is_some() && b.count > 0)
                        .then(|| Box::new(billboard(b, *size, *turn, texture, pose, context)));
                    Geometry::Billboards {
                        count: if quad.is_some() { b.count } else { 0 },
                        quad,
                    }
                }
                (
                    Runtime::Mesh {
                        growth,
                        uv,
                        flipbooks,
                    },
                    PartKind::Mesh(m),
                ) => {
                    *growth = add(*growth, scale(m.grow_acceleration, self.clock));
                    *uv = add(*uv, scale(m.uv_scroll, context.dt));
                    Geometry::Mesh(mesh(m, *growth, *uv, flipbooks, pose, context))
                }
                (Runtime::Ground { size, positions }, PartKind::Ground(g)) => {
                    *size = add(*size, scale(g.growth, context.dt)).map(|s| s.max(0.0));
                    Geometry::Ground(ground(g, *size, positions, pose, context).map(Box::new))
                }
                _ => return Err(Error::Invalid("part state")),
            };
        }
        Ok(self.frame(geometry))
    }

    fn has_ended(&self) -> bool {
        match (&self.runtime, self.part.kind) {
            (Runtime::Particle(pool), _) => pool.is_empty(),
            (_, PartKind::Mesh(m)) if m.blink_fade => true,
            _ => self.clock >= self.part.common.end_time(),
        }
    }

    fn frame(&self, geometry: Geometry) -> PartFrame {
        PartFrame {
            slot: self.slot,
            state: self.state,
            clock: self.clock,
            shown: self.shown,
            geometry,
        }
    }

    fn empty_geometry(&self) -> Geometry {
        match self.part.kind {
            PartKind::Particle(_) => Geometry::Particles(Vec::new()),
            PartKind::Billboard(_) => Geometry::Billboards { count: 0, quad: None },
            PartKind::Mesh(_) => Geometry::Mesh(Vec::new()),
            PartKind::Ground(_) => Geometry::Ground(None),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PartPose<'a> {
    pub common: Common<'a>,
    pub clock: f32,
    pub position: Vec3,
    pub velocity: Vec3,
    pub state: State,
    pub shown: bool,
    blink_clock: f32,
}

impl PartPose<'_> {
    fn colour(self) -> u32 {
        let c = self.common;
        if self.state == State::Dying {
            fade_out(c.end_time() - self.clock, c.fade_out)
        } else {
            fade_in(self.clock, c.fade_in)
        }
    }
}

pub(super) fn argb(alpha: f32) -> u32 {
    ((alpha.clamp(0.0, 255.0) as u32) << 24) | 0x00ff_ffff
}

fn fade_in(clock: f32, fade: f32) -> u32 {
    if clock >= fade {
        u32::MAX
    } else {
        argb((clock / fade) * 255.0)
    }
}

fn fade_out(remaining: f32, fade: f32) -> u32 {
    if fade == 0.0 {
        argb(0.0)
    } else {
        argb((remaining / fade) * 255.0)
    }
}

pub(super) fn flipbook(textures: Textures<'_>, clock: f32, fps: f32, looping: bool) -> TextureFrame {
    let mut index = (clock * fps) as u32;
    if looping && textures.count > 0 {
        index %= textures.count;
    }
    textures.sample(index)
}

pub(super) const QUAD: [[f32; 2]; 4] = [[-0.5, 0.5], [0.5, 0.5], [0.5, -0.5], [-0.5, -0.5]];

pub(super) fn corners(points: [Vec3; 4], argb: u32) -> [Vertex; 4] {
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    std::array::from_fn(|i| Vertex {
        position: points[i],
        uv: uv[i],
        argb,
    })
}

fn billboard(
    b: Billboard,
    size: [f32; 2],
    angle: f32,
    texture: TextureFrame,
    pose: PartPose<'_>,
    frame: &Context<'_, impl Scene>,
) -> QuadFrame {
    let camera = frame.camera;
    let (reference, d) = if b.on_screen {
        let forward = camera.forward();
        (add(camera.eye, scale(forward, camera.near * 1.005)), forward)
    } else {
        (frame.placement.position, frame.placement.direction)
    };
    let anchor = add(reference, apply(pose.position, turn(d, Turn::YFallback)));
    let roll = rotation(FORWARD, pose.clock * pose.common.spin[0]);
    let mut fixed = b.orientation.unwrap_or(IDENTITY);
    if b.turning {
        fixed = then(fixed, euler(scale(quaternion_vector(fixed), angle)));
    }
    let mut local = QUAD.map(|[x, y]| apply([x * size[0], y * size[1], 0.0], fixed));
    let e = if b.on_screen { 1.0 } else { frame.effect_scale };
    for [x, y, _] in &mut local {
        *x *= e;
        *y *= e;
    }
    let mut orientation = then(roll, camera.orientation);
    let mut centre = anchor;
    if !b.on_screen {
        let toward = sub(camera.eye, anchor);
        let mut pull = if length(toward) <= b.camera_pull {
            add(toward, scale(sub(camera.look_at, camera.eye), camera.near + 0.1))
        } else {
            scale(unit(toward), b.camera_pull)
        };
        if b.upright {
            let [x, _, z] = toward;
            let yaw = if z == 0.0 {
                if x >= 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 }
            } else {
                -x.atan2(-z)
            };
            pull[1] = 0.0;
            let upright = rotation(UP, yaw);
            orientation = then(roll, upright);
            if frame.scaled {
                orientation = then(roll, orientation);
            }
        }
        centre = add(anchor, pull);
    }
    let mut points = local.map(|p| add(centre, apply(p, orientation)));
    if b.on_ground && !b.on_screen {
        if b.upright {
            for (upper, lower) in [(0, 3), (1, 2)] {
                if let Some(height) = terrain_ground(frame.scene, points[lower]) {
                    points[upper][1] += height - points[lower][1];
                    points[lower][1] = height;
                }
            }
        } else if let Some(height) = terrain_ground(frame.scene, centre) {
            for p in &mut points {
                p[1] += height - anchor[1] + local[0][1];
            }
        }
    }
    let normal = unit(cross(sub(points[1], points[0]), sub(points[3], points[0])));
    QuadFrame {
        index: 0,
        centre,
        orientation: then(fixed, orientation),
        size: scale(size, e),
        corners: corners(points, pose.colour()),
        texture,
        material: pose.common.material,
        sort_distance: dot(sub(points[0], camera.eye), normal),
    }
}

/// 51e's ground height for effects: the terrain + 0.1 (a billboard on the ground).
fn terrain_ground(scene: &impl Scene, [x, _, z]: Vec3) -> Option<f32> {
    scene.terrain_height(x, z).map(|y| y + 0.1)
}

/// 51e §1.9.5 (Q-2347): a ground board rests where a character would stand, with or without the file's on_objects,
/// which changes only its UVs. Without an own character the reach is 0.5 m above the effect's origin (FXR-061A).
fn ground_height(scene: &impl Scene, [x, _, z]: Vec3, origin: Vec3) -> Option<f32> {
    super::standing_height(scene, x, z, origin[1] + 0.5)
}

fn ground(
    g: Ground,
    size: [f32; 2],
    previous: &mut Option<[Vec3; 10]>,
    pose: PartPose<'_>,
    frame: &Context<'_, impl Scene>,
) -> Option<GroundFrame> {
    const FAN: [[f32; 2]; 10] = [
        [0.0, 0.0],
        [-0.5, -0.5],
        [-0.5, 0.0],
        [-0.5, 0.5],
        [0.0, 0.5],
        [0.5, 0.5],
        [0.5, 0.0],
        [0.5, -0.5],
        [0.0, -0.5],
        [-0.5, -0.5],
    ];
    const OBJECT_UV: [[f32; 2]; 10] = [
        [0.98, 0.98],
        [0.0, 0.0],
        [0.0, 0.98],
        [0.0, 0.0],
        [0.98, 0.0],
        [0.0, 0.0],
        [0.0, 0.98],
        [0.0, 0.0],
        [0.98, 0.0],
        [0.0, 0.0],
    ];
    let orientation = rotation(UP, pose.clock * pose.common.spin[1]);
    let anchor = add(frame.placement.position, pose.position);
    let scaled = scale(size, frame.effect_scale);
    let vertices = std::array::from_fn(|i| {
        let [x, z] = FAN[i];
        let mut p = add(anchor, apply([x * scaled[0], 0.0, z * scaled[1]], orientation));
        p[1] = if let Some(old) = previous.filter(|old| old[i][0] == p[0] && old[i][2] == p[2]) {
            old[i][1]
        } else {
            ground_height(frame.scene, p, frame.placement.position).unwrap_or(p[1]) + g.lift
        };
        let uv = if g.on_objects {
            OBJECT_UV[i]
        } else {
            [x + 0.5, 0.5 - z]
        };
        Vertex {
            position: p,
            uv,
            argb: pose.colour(),
        }
    });
    *previous = Some(vertices.map(|v| v.position));
    let texture = flipbook(pose.common.textures, pose.clock, pose.common.fps, g.loop_frames);
    texture.index?;
    let centre = scale(
        vertices[..4].iter().fold([0.0; 3], |sum, v| add(sum, v.position)),
        0.25,
    );
    Some(GroundFrame {
        centre: vertices[0].position,
        orientation,
        size: scaled,
        vertices,
        texture,
        material: pose.common.material,
        sort_distance: length(sub(frame.camera.eye, centre)) + size[0].hypot(size[1]),
    })
}

impl Shape<'_> {
    pub(super) fn frames(self) -> f32 {
        fn length<const N: usize>(keys: Option<crate::joints::Keys<'_, N>>) -> f32 {
            keys.map_or(0.0, |keys| keys.values.len() as f32 * keys.rate / 30.0)
        }

        // Stock tracks contain only the stored keys. The converted held key
        // records this end time for FXR-051.
        length(self.position_keys)
            .max(length(self.rotation_keys))
            .max(length(self.scale_keys))
            .round()
    }

    pub(super) fn sample(self, frame: f32) -> SampledShape {
        use crate::joints::Keys;

        fn sample<const N: usize>(
            keys: Keys<'_, N>,
            frame: f32,
            map: impl Fn([f32; N]) -> [f32; N],
            interpolate: impl Fn([f32; N], [f32; N], f64) -> [f32; N],
        ) -> Option<[f32; N]> {
            let time = f64::from(frame / 30.0);
            // Truncation samples the first interval with a negative fraction
            // when a looping mesh wraps into the frame before zero.
            let index = (frame * keys.rate / 30.0).trunc();
            if index < 0.0 {
                return None;
            }
            let index = index as usize;
            let Some(a) = keys.values.get(index).copied() else {
                return keys.values.last().copied().map(map);
            };
            let a = map(a);
            let Some(b) = keys.values.get(index + 1).copied() else {
                return Some(a);
            };
            // Shape keys are sampled at their stored single-precision times.
            let key_time = |i| f64::from((i as f64 / f64::from(keys.rate)) as f32);
            let t = (time - key_time(index)) / (key_time(index + 1) - key_time(index));
            Some(interpolate(a, map(b), t))
        }

        let p = self
            .position_keys
            .and_then(|k| sample(k, frame, |x| x, lerp))
            .unwrap_or(self.position);
        let r = self
            .rotation_keys
            .and_then(|k| sample(k, frame, loaded_quaternion, slerp))
            .unwrap_or_else(|| loaded_quaternion(self.rotation));
        let s = self
            .scale_keys
            .and_then(|k| sample(k, frame, |x| x, lerp))
            .unwrap_or(self.scale);
        let rotation = quaternion(r);
        let rows = std::array::from_fn(|i| rotation[i].map(|x| x * f64::from(s[i])));
        SampledShape {
            rows,
            position: p,
            scale: s,
        }
    }
}

pub(super) struct SampledShape {
    rows: [[f64; 3]; 3],
    position: Vec3,
    pub scale: Vec3,
}

impl SampledShape {
    fn matrix(&self) -> Matrix {
        matrix(self.rows.map(|row| row.map(|x| x as f32)), self.position)
    }

    pub fn point(&self, local: Vec3) -> Vec3 {
        std::array::from_fn(|column| {
            let [a, b, c] = self.rows.map(|row| row[column]);
            let [x, y, z] = local.map(f64::from);
            (a * x + b * y + c * z + f64::from(self.position[column])) as f32
        })
    }
}

fn lerp<const N: usize>(a: [f32; N], b: [f32; N], t: f64) -> [f32; N] {
    std::array::from_fn(|i| ((1.0 - t) * f64::from(a[i]) + t * f64::from(b[i])) as f32)
}

fn slerp(a: [f32; 4], mut b: [f32; 4], t: f64) -> [f32; 4] {
    let mut dot: f64 = a.iter().zip(b).map(|(a, b)| f64::from(*a) * f64::from(b)).sum();
    if dot < 0.0 {
        b = b.map(|x| -x);
        dot = -dot;
    }
    if dot >= 0.9995 {
        return normalize_quaternion(lerp(a, b, t));
    }
    let angle = dot.acos();
    let left = ((1.0 - t) * angle).sin() / angle.sin();
    let right = (t * angle).sin() / angle.sin();
    normalize_quaternion(std::array::from_fn(|i| {
        (left * f64::from(a[i]) + right * f64::from(b[i])) as f32
    }))
}

fn loaded_quaternion(q: [f32; 4]) -> [f32; 4] {
    if q[3] == 0.0 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        normalize_quaternion(q)
    }
}

fn normalize_quaternion(q: [f32; 4]) -> [f32; 4] {
    let q = q.map(f64::from);
    let length = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    q.map(|x| (x / length) as f32)
}

fn mesh(
    m: Mesh<'_>,
    growth: Vec3,
    uv: [f32; 2],
    flipbooks: &mut [f32],
    pose: PartPose<'_>,
    frame: &Context<'_, impl Scene>,
) -> Vec<MeshFrame> {
    let mut shape_frame = pose.clock * m.shape_fps;
    let frames = m.shape.frames();
    if frames <= 1.0 {
        shape_frame = 0.0;
    } else if shape_frame > frames - 1.0 {
        if m.loop_shape {
            shape_frame -= ((shape_frame + 1.0) / frames).floor() * frames;
        } else {
            shape_frame = frames - 1.0;
        }
    }
    let base = m
        .base_scale
        .or_else(|| m.shape.scale_keys.and_then(|k| k.values.first().copied()))
        .unwrap_or(m.shape.scale);
    let size = scale(add(scale(growth, pose.clock), base), frame.effect_scale).map(|s| s.max(0.0));
    // 51e §1.9.6 step 3 (Q-1249): the axis truncated to four decimals, a zero axis replaced by (0, 1, 0), for
    // the rotation and the translation alike.
    let turn = turn(frame.placement.direction, Turn::YFallback);
    let translation = add(frame.placement.position, apply(pose.position, turn));
    let mut orientation = then(euler(scale(pose.common.spin, pose.clock)), turn);
    if m.face_camera {
        // 51e §1.9.6 (Q-1248): the rotation about y that carries the horizontal part of D onto the camera's
        // horizontal view direction (look-at point minus eye). It is measured from D alone, not from the spun
        // axis or the part's position, so a spin about y is kept.
        let forward = horizontal(frame.placement.direction);
        let view = horizontal(sub(frame.camera.look_at, frame.camera.eye));
        if forward != [0.0; 3] && view != [0.0; 3] {
            let yaw = dot(UP, cross(unit(forward), unit(view))).atan2(dot(unit(forward), unit(view)));
            orientation = then(orientation, rotation(UP, yaw));
        }
    }
    let parent = matrix(orientation.map(|row| mul(row, size)), translation);
    let mut root = m.shape.sample(shape_frame).matrix();
    if m.shape.position_keys.is_none_or(|keys| keys.values.is_empty()) {
        root[3][..3].copy_from_slice(&pose.common.offset);
    }
    let root_world = compose(root, parent);
    let mut material = pose.common.material;
    material.render_flags |= 0x82;
    let c = pose.common;
    let argb = if pose.state == State::Dying {
        material.blended = true;
        pose.colour()
    } else if m.blink_fade {
        material.blended |= pose.blink_clock <= c.fade_in;
        if pose.blink_clock <= c.fade_in {
            fade_in(pose.blink_clock, c.fade_in)
        } else if pose.blink_clock < c.show_time - c.fade_out {
            u32::MAX
        } else {
            fade_out(c.show_time - pose.blink_clock, c.fade_out)
        }
    } else {
        material.blended |= pose.clock <= c.fade_in;
        pose.colour()
    };
    m.shape
        .sections
        .iter()
        .zip(flipbooks)
        .enumerate()
        .filter_map(|(section, (shape, flipbook_index))| {
            let transform = matrix(basis(root_world), point(shape.pivot, root_world));
            let centre = point(shape.bounds.centre(), transform);
            let radius = length(shape.bounds.size()) * 1.5;
            let distance = length(sub(frame.camera.eye, centre));
            if !frame.camera.sphere_visible(centre, radius, distance)
                || !frame.scene.sphere_visible(centre, radius)
            {
                return None;
            }
            let index = if shape.textures.count > 1 {
                *flipbook_index += frame.dt * c.fps;
                let frame = flipbook_index.floor();
                let count = shape.textures.count as f32;
                if m.loop_frames {
                    frame.rem_euclid(count) as u32
                } else if frame < count {
                    frame as u32
                } else {
                    return None;
                }
            } else {
                0
            };
            if !pose.shown {
                return None;
            }
            Some(MeshFrame {
                section,
                matrix: transform,
                centre,
                scale: size,
                shape_frame,
                uv_offset: uv,
                argb,
                texture: shape.textures.sample(index),
                material,
                sort_distance: distance,
                lod_distance: distance * frame.camera.fov,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close<const N: usize>(actual: [f32; N], expected: [f32; N]) {
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 1e-5, "{actual:?} vs {expected:?}");
        }
    }

    /// A turn by `angle` about z as a quaternion.
    fn about_z(angle: f32) -> [f32; 4] {
        let (sin, cos) = (angle / 2.0).sin_cos();
        [0.0, 0.0, sin, cos]
    }

    /// 51a 5.5: the short arc, a plain normalised blend once the dot reaches 0.9995, normalised output.
    #[test]
    fn rotation_keys_blend_on_the_short_arc() {
        let third = 2.0 * std::f32::consts::FRAC_PI_3;
        let none = [0.0, 0.0, 0.0, 1.0];
        close(slerp(none, about_z(third), 0.25), about_z(third / 4.0));
        // The same rotation stored negated takes the same arc.
        close(
            slerp(none, about_z(third).map(|x| -x), 0.25),
            about_z(third / 4.0),
        );
        // A dot of exactly zero is not negated: a half turn goes the stored way.
        close(
            slerp(none, [0.0, 0.0, 1.0, 0.0], 0.25),
            about_z(std::f32::consts::FRAC_PI_4),
        );
        // Near-parallel keys blend linearly, then normalise.
        let near = about_z(0.02);
        let blend = [0.0, 0.0, 0.25 * near[2], 0.75 + 0.25 * near[3]];
        let length = blend.iter().map(|x| x * x).sum::<f32>().sqrt();
        close(slerp(none, near, 0.25), blend.map(|x| x / length));
        // Unequal keys away from the ends: 30° to 90°, a third of the way.
        close(
            slerp(about_z(0.5), about_z(1.5), 1.0 / 3.0),
            about_z(0.5 + 1.0 / 3.0),
        );
    }

    #[test]
    fn a_stored_rotation_is_normalised_unless_its_w_is_zero() {
        assert_eq!(loaded_quaternion([1.0, 0.0, 0.0, 0.0]), [0.0, 0.0, 0.0, 1.0]);
        close(loaded_quaternion([0.0, 0.0, 3.0, 4.0]), [0.0, 0.0, 0.6, 0.8]);
        close(normalize_quaternion([0.0, 2.0, 0.0, 0.0]), [0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_sampled_shape_moves_a_point_by_its_rows_then_its_position() {
        let shape = SampledShape {
            rows: [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0]],
            position: [1.0, 2.0, 3.0],
            scale: [1.0; 3],
        };
        assert_eq!(shape.point([1.0, 1.0, 1.0]), [13.0, 17.0, 22.0]);
        assert_eq!(shape.point([2.0, 0.0, -1.0]), [-4.0, -2.0, -1.0]);
    }

    /// Keys at 15 a second: frame 3 is time 0.1, halfway between keys 1 and 2.
    #[test]
    fn a_shape_samples_between_its_keys() {
        let values = [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [6.0, 0.0, 0.0]];
        let shape = Shape {
            bounds: Bounds {
                min: [0.0; 3],
                max: [0.0; 3],
            },
            position: [9.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            position_keys: Some(crate::joints::Keys {
                rate: 15.0,
                values: &values,
            }),
            rotation_keys: None,
            scale_keys: None,
            sections: &[],
        };
        close(shape.sample(3.0).point([0.0; 3]), [4.5, 0.0, 0.0]);
        close(shape.sample(1.0).point([0.0; 3]), [1.5, 0.0, 0.0]);
    }

    /// 51e 1.8: int(clock × fps), modulo the count only when looping.
    #[test]
    fn a_flip_book_wraps_only_when_it_loops() {
        let textures = Textures {
            count: 3,
            missing: &[],
        };
        assert_eq!(flipbook(textures, 2.0, 2.0, true).index, Some(1));
        assert_eq!(flipbook(textures, 2.0, 2.0, false).index, None);
        assert_eq!(flipbook(textures, 0.9, 2.0, false).index, Some(1));
        let empty = Textures::default();
        assert_eq!(flipbook(empty, 2.0, 2.0, true).index, None);
    }
}
