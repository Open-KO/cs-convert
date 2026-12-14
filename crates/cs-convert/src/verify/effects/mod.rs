//! T-CONV-03 / MAP-166: replay stock and converted effects on the same scripted frames.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};

use cs_profile::{MANIFEST_ID, MemorySource, Profile, engine};
use cs_world::effects::{
    EffectCamera, EffectDetail, FlatGround,
    billboard::BillboardTuning,
    instance::{EffectRandom, EffectRuntime},
    mesh_part::MeshTuning,
    part::{EffectFrame, PartFactories},
    particle::{self, ParticleTuning},
};
use glam::{Mat3, Mat4, Vec3};
use ko_eval::effects as stock;
use rayon::prelude::*;
use serde::Deserialize;

use super::{ConversionReport, Package, Verification, read_file_exists, target_id};
use crate::{
    asset::Target,
    index::{ClientIndex, FileClass, extension},
    plugin::FormatResult,
};

mod attachment;
mod compare;
mod input;
mod motion;

pub(super) use compare::MatrixDetail;
use input::{Bundle, Shapes, Sources};

// MAP-166 uses a 60 Hz scripted replay. REF-014 capture sequences supply their own step.
const DT: f32 = 1.0 / 60.0;
const FRAMES: usize = 180;
const GROUND: FlatGround = FlatGround {
    height: 0.0,
    lift: 0.1,
};

#[derive(Deserialize)]
pub(super) struct EffectCoverage {
    glows: usize,
}

pub(super) fn check(
    index: &ClientIndex,
    package: &Package,
    report: &ConversionReport,
) -> FormatResult<Verification> {
    let mut result = Verification::default();
    let selected = |kind| report.options.only.is_empty() || report.options.only.contains(kind);
    let bundle_selected = ["fxb", "effects", "n3fxplug"].into_iter().any(selected);
    let bundles: Vec<_> = index
        .files()
        .filter(|file| file.class() == FileClass::Data)
        .filter_map(|file| {
            let key = file.key();
            (extension(key) == Some("fxb")).then_some(key)
        })
        .collect();
    if report.kinds.contains_key("fxb") || (bundle_selected && !bundles.is_empty()) {
        let expected = report.kinds.get("fxb").map_or(0, |coverage| coverage.found);
        result.fail(
            "MAP-166 stock bundle inventory differs from conversion report",
            usize::from(bundles.len() != expected),
        );
    }
    let sources = Sources {
        index,
        package,
        options: &report.options,
    };
    let bundles: Vec<_> = bundles
        .into_iter()
        .filter(|key| {
            bundle_selected
                && (report.options.all || !report.unused_files.contains(*key))
                && target_id(Target::Effect, key)
                    .is_ok_and(|id| read_file_exists(&package.0.join(id.as_str())))
        })
        .collect();
    let expected = report.kinds.get("fxb").map_or(0, |coverage| coverage.converted);
    result.fail(
        "MAP-166 converted bundle coverage differs from conversion report",
        usize::from(bundles.len() != expected),
    );
    if bundles.is_empty()
        && report.effects.is_none()
        && report
            .kinds
            .get("n3fxplug")
            .is_none_or(|kind| kind.converted == 0)
    {
        return Ok(result);
    }

    let profile = load_profile(package, !report.options.only.is_empty())?;
    let checks = bundles
        .par_iter()
        .map(|key| {
            let mut result = Verification::default();
            if let Err(reason) = bundle(&sources, &profile, key, &mut result) {
                result.fail(reason, 1);
            }
            result
        })
        .reduce(Verification::default, Verification::merge);
    result = result.merge(checks);
    attachment::plugs(&sources, &profile, report, &mut result);
    if let Some(coverage) = &report.effects
        && let Err(reason) = attachment::glows(&sources, &profile, coverage, &mut result)
    {
        result.fail(reason, 1);
    }
    motion::turns(&mut result);
    if let Err(reason) = motion::motion(&profile, &mut result) {
        result.fail(reason, 1);
    }
    Ok(result)
}

fn load_profile(package: &Package, partial: bool) -> FormatResult<Profile> {
    if !partial || package.0.join(MANIFEST_ID).exists() {
        return package.load_profile();
    }
    let schema = engine::profile_schema()?;
    let tables = engine::engine_tables()?;
    // Bundle-only and plug-only conversions can omit the profile. Replay those
    // outputs with the same stock tuning as a full conversion.
    let mut assets = crate::writer::Package::default();
    crate::profile::write(&mut assets, false, false, false, None)?;
    let mut source = MemorySource::new();
    for id in [
        MANIFEST_ID,
        "profile/audio.toml",
        "profile/effects.toml",
        "profile/looks.toml",
        "profile/render.toml",
        "profile/sky.toml",
        "profile/time.toml",
        "profile/weather.toml",
    ] {
        let asset = assets
            .asset(&id.parse()?)
            .ok_or("MAP-166 stock profile asset missing")?;
        source.insert(id, asset.bytes.clone());
    }
    Ok(Profile::load(&source, &schema, &tables)?)
}

fn bundle(
    sources: &Sources<'_>,
    profile: &Profile,
    key: &str,
    result: &mut Verification,
) -> Result<(), &'static str> {
    let pair = sources.bundle(key)?;
    let shapes = sources.shapes(&[&pair])?;
    let sections = shapes.sections();
    let stock_shapes = shapes.evaluator(&sections);
    let slots = pair.slots(&stock_shapes)?;
    let mut runtime = runtime::<()>(profile, &shapes)?;
    let replay = Replay::default();
    let draw = replay.stock_draw();
    let mut draws = stock::Draws::with_replay(&draw);
    let mut expected = stock::Instance::new(pair.evaluator(&slots), stock::InstanceKind::Direct, &mut draws)
        .map_err(|_| "MAP-166 stock bundle initialization failed")?;
    expected.start();
    let mut actual = runtime
        .create_persistent_with(pair.with_frame_indices(), |random| replay.engine(random))
        .map_err(|_| "MAP-166 runtime bundle initialization failed")?;
    actual.start();
    let mut primitives = Vec::new();
    for tick in 0..FRAMES {
        let scene = Scene::new(tick);
        let frame = scene.engine_frame();
        let position = Vec3::new(0.6, 0.3, 0.8);
        let direction = Vec3::new(0.3, 0.2, 1.0).normalize();
        expected.placement.position = position.to_array();
        expected.placement.direction = direction.to_array();
        expected.placement.target_scale = 1.25;
        actual.placement.position = mirror(position);
        actual.placement.set_direction(mirror(direction));
        actual.placement.target_scale = 1.25;
        let expected = expected
            .advance(DT, scene.stock, &StockGround, &mut draws)
            .map_err(|_| "MAP-166 stock bundle step failed")?;
        actual.update(DT, frame, f32::INFINITY);
        actual.draw(frame, &mut primitives);
        compare::instance(&expected, &actual, result);
        compare::primitives(&[(&pair, &expected)], &primitives, &shapes, tick, result);
        replay.compare(&draws, result);
        primitives.clear();
    }
    // MAP-166: `result` is this bundle's own, so the failure's presence counts the bundle.
    result.count(
        compare::MATRIX_BUNDLES,
        usize::from(result.failures.contains_key(compare::MATRIX_DIFFERS)),
    );
    result.count("MAP-166 bundles", 1);
    result.count("MAP-166 bundle frames", FRAMES);
    Ok(())
}

fn runtime<R>(profile: &Profile, shapes: &Shapes) -> Result<EffectRuntime<R>, &'static str> {
    let meshes = shapes.meshes.clone();
    let emitters = shapes.emitters.clone();
    let factories = PartFactories {
        particle: particle::factory(
            ParticleTuning::from_profile(profile).map_err(|_| "MAP-166 invalid particle tuning")?,
            move |id| emitters.get(id).cloned(),
        ),
        billboard: BillboardTuning::from_profile(profile).factory(),
        mesh_part: MeshTuning::from_profile(profile).factory(move |id| meshes.get(id).cloned()),
    };
    Ok(EffectRuntime::from_profile(0, profile)
        .map_err(|_| "MAP-166 invalid effect profile")?
        .with_factories(factories))
}

struct Scene {
    stock: stock::Camera,
    engine: EffectCamera,
}

impl Scene {
    fn new(tick: usize) -> Self {
        let t = tick as f32 * DT;
        let eye = Vec3::new(1.4 + (t * 0.7).sin() * 2.0, 2.6 + t * 0.2, -5.0 + t * 0.2);
        let look_at = Vec3::new(-0.3, 1.1, 0.2);
        let forward = (look_at - eye).normalize();
        let right = Vec3::Y.cross(forward).normalize();
        let up = forward.cross(right);
        // Both sides of the replay use an unbounded view for geometry comparisons.
        let stock = stock::Camera {
            eye: eye.to_array(),
            look_at: look_at.to_array(),
            orientation: [right.to_array(), up.to_array(), forward.to_array()],
            near: 0.25,
            far: f32::INFINITY,
            fov: 0.7,
            aspect: None,
        };
        let engine = EffectCamera {
            eye: mirror(eye),
            look_at: mirror(look_at),
            direction: mirror(forward),
            rotation: Mat3::from_cols(mirror(right), mirror(up), -mirror(forward)),
            near: stock.near,
            vertical_fov: stock.fov,
            far: stock.far,
            aspect: stock.aspect,
        };
        Self { stock, engine }
    }

    fn engine_frame(&self) -> EffectFrame<'_> {
        EffectFrame {
            camera: &self.engine,
            ground: &GROUND,
            detail: EffectDetail::Full,
        }
    }
}

struct StockGround;

impl stock::Scene for StockGround {
    fn terrain_height(&self, _x: f32, _z: f32) -> Option<f32> {
        Some(GROUND.height)
    }
}

fn mirror(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, -v.z)
}

fn mirrored_matrix(stock: stock::Matrix) -> Mat4 {
    let mirror = Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0));
    mirror * Mat4::from_cols_array_2d(&stock) * mirror
}

#[derive(Clone, Default)]
struct Replay {
    /// The engine's draws; its replay must be `Send`.
    engine: Arc<Mutex<Vec<u32>>>,
    stock: Rc<RefCell<Vec<u32>>>,
    checked: Cell<usize>,
    stream: u32,
}

impl Replay {
    fn stock_draw(&self) -> impl Fn(usize, u32) -> u32 + use<> {
        let stream = self.stream;
        let bounds = self.stock.clone();
        move |index, upper| {
            let mut bounds = bounds.borrow_mut();
            if index == bounds.len() {
                bounds.push(upper);
            }
            draw(stream, index, upper)
        }
    }

    fn engine(&self, random: EffectRandom) -> EffectRandom {
        let stream = self.stream;
        let bounds = self.engine.clone();
        random.with_replay(move |upper| {
            let mut bounds = bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = bounds.len();
            bounds.push(upper.get());
            draw(stream, index, upper.get())
        })
    }

    fn compare(&self, draws: &stock::Draws<'_>, result: &mut Verification) {
        let actual = self
            .engine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let expected = self.stock.borrow();
        let from = self.checked.get().min(actual.len()).min(draws.consumed());
        let mismatch =
            actual.len() != draws.consumed() || actual.get(from..) != expected.get(from..draws.consumed());
        result.fail(
            "MAP-166 random draw count or order differs",
            usize::from(mismatch),
        );
        self.checked.set(from.max(actual.len().min(draws.consumed())));
    }
}

fn draw(stream: u32, index: usize, upper: u32) -> u32 {
    // Hash consecutive indices rather than consuming a second hidden PRNG state.
    let mut n = (index as u32).wrapping_add(stream.wrapping_mul(0x9e37_79b9));
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    (n ^ (n >> 16)) % upper
}

#[cfg(test)]
mod tests;
