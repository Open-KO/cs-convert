//! CONV-040 stock effect reference evaluator (51e §1.9, §3, §4, §5.3–5.4, §5.8).
//!
//! Create an [Instance] from stock fields, call [Instance::start], then [Instance::advance]
//! with each scripted frame's camera, environment and draw cursor. Use [Request], [Attachment]
//! or [Glow] when testing their placement and clocks. Inputs are resolved values so callers can
//! adapt parsed bundles and shapes or construct synthetic cases with the same interface. A
//! [Draws] cursor consumes bounded integers in FXR-004 order, starting with pool initialization,
//! followed by per-frame bursts and recycling. Glow skin and tails each take their own cursor.
//!
//! Positions are metres in left-handed, y-up stock coordinates. Matrices act on row vectors,
//! UVs have v down, angles are radians except spread, and colours are packed ARGB. Frames
//! describe stock geometry in submission order before the shared transparent pass. Particle
//! positions and colours use the age at the beginning of the step. Their texture frame uses the
//! age after the step. Shape mesh
//! outputs carry the transform, UV offset and LOD distance for the supplied progressive mesh;
//! [MeshFrame::vertex] evaluates any of its local vertices. [TransparentPass] reproduces
//! the shared pass capacity and sort when the caller also supplies any scene submissions.
//!
//! At stock ambiguities this evaluator uses completed zero-length fades, the fixed board's
//! local z row for its turning axis, and the shape's forward axis for the mesh face-camera
//! turn. The transform convention follows 51a and MAP-159, with the literal RotY example
//! of 51e §0 retained in the request motion formulas. Turns use the shortest arc with the
//! degenerate maps of §0 and §1.9.4. Lifecycle boundaries, static mesh root translation and
//! the two flip-book clocks use fixed defaults.

mod attachment;
mod math;
mod motion;
mod particles;
mod parts;
mod shake;

pub use attachment::*;
pub use motion::*;
pub use shake::*;

use crate::joints::Matrix as StockMatrix;
use math::*;
use parts::PartState;
use std::fmt;

pub type Vec3 = [f32; 3];
pub type Basis = [Vec3; 3];
pub type Matrix = StockMatrix;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    MissingDraw { index: usize, upper: u32 },
    DrawOutOfRange { index: usize, value: u32, upper: u32 },
    Invalid(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDraw { index, upper } => write!(f, "missing draw {index} (range 0..{upper})"),
            Self::DrawOutOfRange { index, value, upper } => {
                write!(f, "draw {index} is {value}, outside 0..{upper}")
            }
            Self::Invalid(field) => write!(f, "invalid effect {field}"),
        }
    }
}

impl std::error::Error for Error {}

/// Bounded integer results, after the reduction to each draw's range in FXR-004.
/// Keep a cursor per instance to replay independent streams. Fixed endpoints still consume a
/// draw. A failed evaluation leaves the cursor and the instance at the previous frame.
#[derive(Clone, Copy)]
pub struct Draws<'a> {
    values: &'a [u32],
    replay: Option<&'a dyn Fn(usize, u32) -> u32>,
    consumed: usize,
}

impl fmt::Debug for Draws<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draws")
            .field("values", &self.values)
            .field("consumed", &self.consumed)
            .field("replaying", &self.replay.is_some())
            .finish()
    }
}

impl<'a> Draws<'a> {
    pub fn new(values: &'a [u32]) -> Self {
        Self {
            values,
            replay: None,
            consumed: 0,
        }
    }

    /// Supplies a deterministic bounded draw by cursor index and requested range.
    pub fn with_replay(replay: &'a dyn Fn(usize, u32) -> u32) -> Self {
        Self {
            values: &[],
            replay: Some(replay),
            consumed: 0,
        }
    }

    pub fn consumed(&self) -> usize {
        self.consumed
    }

    fn take(&mut self, upper: u32) -> Result<u32, Error> {
        let index = self.consumed;
        let value = if let Some(replay) = self.replay {
            replay(index, upper)
        } else {
            *self
                .values
                .get(index)
                .ok_or(Error::MissingDraw { index, upper })?
        };
        if value >= upper {
            return Err(Error::DrawOutOfRange { index, value, upper });
        }
        self.consumed += 1;
        Ok(value)
    }

    fn pick(&mut self, lo: f32, hi: f32) -> Result<f32, Error> {
        let lo = f64::from(lo);
        let fraction = f64::from(self.take(100)?) / 100.0;
        Ok((lo + (f64::from(hi) - lo) * fraction) as f32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    pub look_at: Vec3,
    /// Inverse view's upper 3×3, in stock coordinates.
    pub orientation: Basis,
    pub near: f32,
    pub far: f32,
    /// Vertical field of view, in radians.
    pub fov: f32,
    /// Viewport width divided by height. None disables the frustum planes.
    pub aspect: Option<f32>,
}

impl Camera {
    pub fn forward(self) -> Vec3 {
        direction(sub(self.look_at, self.eye), self.orientation[2])
    }

    fn sphere_visible(self, centre: Vec3, radius: f32, distance: f32) -> bool {
        if distance > self.far + radius {
            return false;
        }
        let Some(aspect) = self.aspect else {
            return true;
        };
        let relative = sub(centre, self.eye);
        let [x, y, z] = self.orientation.map(|axis| dot(relative, axis));
        let vertical = (self.fov * 0.5).tan();
        let horizontal = vertical * aspect;
        let near = self.near / (2.0 - self.near / self.far);
        z - near > -radius
            && self.far - z > -radius
            && (z * horizontal - x.abs()) / horizontal.hypot(1.0) > -radius
            && (z * vertical - y.abs()) / vertical.hypot(1.0) > -radius
    }
}

/// World queries for a single frame. Heights returned by the caller are raw, in stock metres.
pub trait Scene {
    fn terrain_height(&self, _x: f32, _z: f32) -> Option<f32> {
        None
    }

    /// The heights of the walkable object surfaces at (x, z), in any order; none by default.
    fn walkable_surfaces(&self, _x: f32, _z: f32) -> Vec<f32> {
        Vec::new()
    }

    fn sphere_visible(&self, _centre: Vec3, _radius: f32) -> bool {
        true
    }
}

impl Scene for () {}

/// The height a character would stand at (x, z) (FXR-061A, Q-2348): of the walkable object surfaces above the
/// terrain, the one nearest it, if it is at most `ceiling`; otherwise the terrain. So a raised floor within reach
/// counts, and a roof, an arch or a floor overhead does not. None without terrain.
pub fn standing_height(scene: &impl Scene, x: f32, z: f32, ceiling: f32) -> Option<f32> {
    let terrain = scene.terrain_height(x, z)?;
    let nearest = scene
        .walkable_surfaces(x, z)
        .into_iter()
        .filter(|&y| y > terrain)
        .reduce(f32::min);
    Some(nearest.filter(|&y| y <= ceiling).unwrap_or(terrain))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    fn size(self) -> Vec3 {
        sub(self.max, self.min)
    }

    fn centre(self) -> Vec3 {
        add(self.min, scale(self.size(), 0.5))
    }
}

/// Flip-book length with the indices of any unresolved texture files.
#[derive(Clone, Copy, Debug, Default)]
pub struct Textures<'a> {
    pub count: u32,
    pub missing: &'a [u32],
}

impl Textures<'_> {
    fn sample(self, index: u32) -> TextureFrame {
        TextureFrame {
            index: (index < self.count).then_some(index),
            textured: index < self.count && !self.missing.contains(&index),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureFrame {
    /// Selected in-range index, including when its texture file is missing.
    pub index: Option<u32>,
    pub textured: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub blended: bool,
    pub source_blend: u32,
    pub destination_blend: u32,
    pub render_flags: u32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            blended: true,
            source_blend: 5,
            destination_blend: 2,
            render_flags: 0xc7,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Common<'a> {
    pub start_time: f32,
    pub life: f32,
    pub show_time: f32,
    pub hide_time: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub offset: Vec3,
    pub velocity: Vec3,
    pub acceleration: Vec3,
    pub spin: Vec3,
    pub fps: f32,
    pub textures: Textures<'a>,
    pub material: Material,
}

impl Common<'_> {
    fn stop_time(self) -> f32 {
        self.life.min(10.0) + self.fade_in
    }

    fn end_time(self) -> f32 {
        self.stop_time() + self.fade_out
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Part<'a> {
    pub common: Common<'a>,
    pub kind: PartKind<'a>,
}

#[derive(Clone, Copy, Debug)]
pub enum PartKind<'a> {
    Particle(Particle<'a>),
    Billboard(Billboard),
    Mesh(Mesh<'a>),
    Ground(Ground),
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Emission {
    #[default]
    None,
    Spread {
        degrees: f32,
    },
    Gather {
        point: Vec3,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Particle<'a> {
    pub capacity: u32,
    pub burst: u32,
    pub interval: f32,
    pub emission: Emission,
    pub emit_direction: Vec3,
    pub spawn_min: Vec3,
    pub spawn_max: Vec3,
    pub life: [f32; 2],
    pub size: [f32; 2],
    pub speed: f32,
    pub spin: f32,
    pub gravity: f32,
    pub texture_spin: f32,
    pub growth: [f32; 2],
    pub no_thinning: bool,
    pub upright: bool,
    /// With Some, missing keys up to index 99 use opaque white.
    pub colour_keys: Option<&'a [u32]>,
    /// Resolved shape and its emitter frame rate.
    pub emitter: Option<(&'a Shape<'a>, f32)>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Billboard {
    pub count: u32,
    pub size: [f32; 2],
    pub growth: [f32; 2],
    pub grow_acceleration: [f32; 2],
    pub orientation: Option<Basis>,
    pub loop_frames: bool,
    pub camera_pull: f32,
    pub upright: bool,
    pub on_screen: bool,
    pub on_ground: bool,
    pub turning: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Shape<'a> {
    pub bounds: Bounds,
    pub position: Vec3,
    pub rotation: [f32; 4],
    pub scale: Vec3,
    pub position_keys: Option<crate::joints::Keys<'a, 3>>,
    pub rotation_keys: Option<crate::joints::Keys<'a, 4>>,
    pub scale_keys: Option<crate::joints::Keys<'a, 3>>,
    pub sections: &'a [ShapeSection<'a>],
}

#[derive(Clone, Copy, Debug)]
pub struct ShapeSection<'a> {
    pub pivot: Vec3,
    pub bounds: Bounds,
    pub textures: Textures<'a>,
}

#[derive(Clone, Copy, Debug)]
pub struct Mesh<'a> {
    pub shape: &'a Shape<'a>,
    pub shape_fps: f32,
    pub base_scale: Option<Vec3>,
    pub growth: Vec3,
    pub grow_acceleration: Vec3,
    pub uv_scroll: [f32; 2],
    pub loop_shape: bool,
    pub loop_frames: bool,
    pub face_camera: bool,
    pub blink_fade: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Ground {
    pub size: [f32; 2],
    pub growth: [f32; 2],
    pub lift: f32,
    pub loop_frames: bool,
    pub on_objects: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Bundle<'a> {
    pub life: f32,
    pub speed: f32,
    pub depends_on_target_size: bool,
    pub quake_delay: Option<f32>,
    /// Supply the physical slots from the reader. Empty and unknown slots are None.
    pub slots: &'a [Option<Part<'a>>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceKind {
    /// Directly loaded bundle (including effect plugs and the glow skin).
    Direct,
    /// A §1.9.7 copy, dropping blink times, blink_fade and on_objects (whose UVs; its height stays, §1.9.5).
    Copy,
    /// A §1.9.7 game request copy with the 60 second dying timeout.
    Request,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ready,
    Live,
    Dying,
    Dead,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub position: Vec3,
    pub direction: Vec3,
    pub scale: f32,
    pub target_scale: f32,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            direction: FORWARD,
            scale: 1.0,
            target_scale: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: Vec3,
    pub uv: [f32; 2],
    pub argb: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadFrame {
    /// Particle pool slot. Repeated billboard geometry uses index zero.
    pub index: u32,
    pub centre: Vec3,
    /// Orientation including the fixed board orientation and roll. Corners also include
    /// per-axis scaling and terrain adjustments.
    pub orientation: Basis,
    pub size: [f32; 2],
    pub corners: [Vertex; 4],
    pub texture: TextureFrame,
    pub material: Material,
    pub sort_distance: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundFrame {
    pub centre: Vec3,
    pub orientation: Basis,
    pub size: [f32; 2],
    pub vertices: [Vertex; 10],
    pub texture: TextureFrame,
    pub material: Material,
    pub sort_distance: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshFrame {
    pub section: usize,
    pub matrix: Matrix,
    pub centre: Vec3,
    pub scale: Vec3,
    pub shape_frame: f32,
    pub uv_offset: [f32; 2],
    pub argb: u32,
    pub texture: TextureFrame,
    pub material: Material,
    pub sort_distance: f32,
    pub lod_distance: f32,
}

impl MeshFrame {
    pub fn vertex(&self, position: Vec3, uv: [f32; 2]) -> Vertex {
        Vertex {
            position: point(position, self.matrix),
            uv: add(uv, self.uv_offset),
            argb: self.argb,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Particles(Vec<QuadFrame>),
    /// Identical quads share one geometry sample and are submitted count times.
    Billboards {
        count: u32,
        quad: Option<Box<QuadFrame>>,
    },
    Mesh(Vec<MeshFrame>),
    Ground(Option<Box<GroundFrame>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartFrame {
    /// Physical slot in the .fxb, including gaps.
    pub slot: usize,
    pub state: State,
    pub clock: f32,
    pub shown: bool,
    pub geometry: Geometry,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub state: State,
    pub clock: f32,
    pub placement: Placement,
    /// Every occupied slot, including parts without a draw this frame.
    pub parts: Vec<PartFrame>,
}

/// Shared stock transparent pass (51e §1.9.1 and 51a §5.6).
/// Submit blended primitives in their draw order, including scene geometry when comparing
/// the full pass. Each clone of a repeated billboard takes a slot.
pub struct TransparentPass<T> {
    entries: Vec<(bool, f32, T)>,
}

impl<T> Default for TransparentPass<T> {
    fn default() -> Self {
        Self { entries: Vec::new() }
    }
}

impl<T> TransparentPass<T> {
    /// Returns false when the pass already holds 1024 primitives.
    pub fn submit(&mut self, flags: u32, distance: f32, primitive: T) -> bool {
        if self.entries.len() >= 1024 {
            return false;
        }
        self.entries.push((flags & 0x1000 != 0, distance, primitive));
        true
    }

    /// First group before ordinary primitives, far to near, keeping submission order on ties.
    pub fn into_sorted(mut self) -> impl Iterator<Item = T> {
        self.entries
            .sort_by(|(first_a, distance_a, _), (first_b, distance_b, _)| {
                first_b
                    .cmp(first_a)
                    .then_with(|| distance_b.total_cmp(distance_a))
            });
        self.entries.into_iter().map(|(_, _, primitive)| primitive)
    }
}

#[derive(Clone)]
pub struct Instance<'a> {
    bundle: Bundle<'a>,
    kind: InstanceKind,
    state: State,
    clock: f32,
    pub placement: Placement,
    parts: Vec<PartState<'a>>,
}

impl<'a> Instance<'a> {
    pub fn new(bundle: Bundle<'a>, kind: InstanceKind, draws: &mut Draws<'_>) -> Result<Self, Error> {
        if bundle.slots.len() > 26 {
            return Err(Error::Invalid("slot count"));
        }
        if !bundle.life.is_finite() || !bundle.speed.is_finite() {
            return Err(Error::Invalid("bundle life or speed"));
        }
        let mut next = *draws;
        let mut parts = Vec::new();
        for (slot, part) in bundle.slots.iter().enumerate() {
            if let Some(part) = part {
                parts.push(PartState::new(slot, *part, kind, &mut next)?);
            }
        }
        *draws = next;
        Ok(Self {
            bundle,
            kind,
            state: State::Dead,
            clock: 0.0,
            placement: Placement::default(),
            parts,
        })
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn clock(&self) -> f32 {
        self.clock
    }

    pub fn start(&mut self) {
        self.state = State::Live;
        for part in &mut self.parts {
            part.ready();
        }
    }

    /// Query once per start for the table sound, audible strictly within the sound distance.
    pub fn start_sound(&self, sound: u32, camera: Camera, max_distance: f32) -> Option<(u32, Vec3)> {
        (sound != 0 && length(sub(camera.eye, self.placement.position)) < max_distance)
            .then_some((sound, self.placement.position))
    }

    pub fn stop(&mut self) {
        if self.state != State::Live {
            return;
        }
        self.state = State::Dying;
        for part in &mut self.parts {
            part.stop();
        }
    }

    pub fn stop_immediate(&mut self, draws: &mut Draws<'_>) -> Result<(), Error> {
        self.transaction(draws, Self::reset)
    }

    pub fn advance(
        &mut self,
        dt: f32,
        camera: Camera,
        scene: &impl Scene,
        draws: &mut Draws<'_>,
    ) -> Result<Frame, Error> {
        check_dt(dt)?;
        self.transaction(draws, |instance, draws| instance.step(dt, camera, scene, draws))
    }

    fn transaction<T>(
        &mut self,
        draws: &mut Draws<'_>,
        step: impl FnOnce(&mut Self, &mut Draws<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (mut instance, mut next) = (self.clone(), *draws);
        let value = step(&mut instance, &mut next)?;
        *self = instance;
        *draws = next;
        Ok(value)
    }

    fn reset(&mut self, draws: &mut Draws<'_>) -> Result<(), Error> {
        self.state = State::Dead;
        self.clock = 0.0;
        for part in &mut self.parts {
            part.reset(draws)?;
        }
        Ok(())
    }

    fn step(
        &mut self,
        dt: f32,
        camera: Camera,
        scene: &impl Scene,
        draws: &mut Draws<'_>,
    ) -> Result<Frame, Error> {
        let placement = self.placement;
        let mut parts = Vec::with_capacity(self.parts.len());
        if self.state != State::Dead {
            self.clock += dt;
            let life = self.bundle.life.min(10.0);
            if self.parts.iter().all(PartState::is_dead)
                || (life > 0.0 && self.clock > life)
                || (self.kind == InstanceKind::Request
                    && self.state == State::Dying
                    && life == 0.0
                    && self.clock > 60.0)
            {
                self.reset(draws)?;
            }
        }
        let context = parts::Context {
            dt,
            camera,
            scene,
            placement,
            effect_scale: if self.bundle.depends_on_target_size {
                placement.target_scale
            } else {
                placement.scale
            },
            scaled: self.bundle.depends_on_target_size || placement.scale != 1.0,
        };
        for part in &mut self.parts {
            parts.push(part.step(self.clock, &context, draws)?);
        }
        Ok(Frame {
            state: self.state,
            clock: self.clock,
            placement,
            parts,
        })
    }
}

fn check_dt(dt: f32) -> Result<(), Error> {
    if !dt.is_finite() || dt < 0.0 {
        return Err(Error::Invalid("frame time"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// Stock bundle-space turn, optionally with the four-decimal axis truncation (51e §0).
pub fn turn_basis(direction: Vec3, quantized: bool) -> Basis {
    math::turn(direction, if quantized { Turn::Quantized } else { Turn::Exact })
}
