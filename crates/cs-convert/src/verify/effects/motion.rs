use std::sync::Arc;

use cs_formats::{
    effect::{Effect, EffectPart, GroundPart, PartCommon, PartKind},
    mesh::{BlendFactor, Bounds},
};
use cs_profile::Profile;
use cs_world::effects::{
    hit::{EffectEntity, EffectWorld, EntityKind, ProjectileSettings},
    math::{TurnDegenerate, turn},
    motion::{Motion, MotionSettings},
    request::{Destination, EffectRequest, EntityJoint, RequestState},
};
use glam::{Mat3, Vec3};
use ko_eval::effects as stock;

use super::{DT, FRAMES, Scene, Shapes, StockGround, Verification, compare, mirror, runtime};

pub(super) fn turns(result: &mut Verification) {
    let f = Mat3::from_diagonal(Vec3::new(1.0, 1.0, -1.0));
    for sign in [-1.0, 1.0] {
        for [x, y] in [[0.0, 0.0], [1e-6, 0.0], [-2e-5, 3e-5], [6e-5, -7e-5], [1e-4, 0.0]] {
            let direction = Vec3::new(x, y, sign);
            for quantized in [false, true] {
                let stock = stock::turn_basis(direction.to_array(), quantized);
                let expected = f * Mat3::from_cols_array_2d(&stock) * f;
                let actual = turn(
                    Vec3::NEG_Z,
                    mirror(direction),
                    if quantized { 0.0001 } else { 0.0 },
                    TurnDegenerate::Negate,
                    false,
                );
                result.count("MAP-166 near-axis turns", 1);
                result.fail(
                    "MAP-166 mirrored turn differs",
                    usize::from(!expected.abs_diff_eq(actual, 1e-4)),
                );
            }
        }
    }
}

pub(super) fn motion(profile: &Profile, result: &mut Verification) -> Result<(), &'static str> {
    let slots = [Some(stock::Part {
        common: stock::Common::default(),
        kind: stock::PartKind::Ground(stock::Ground::default()),
    })];
    let expected = stock::Bundle {
        speed: 2.0,
        depends_on_target_size: true,
        slots: &slots,
        ..Default::default()
    };
    let actual = Arc::new(Effect {
        life: 0.0,
        speed: 2.0,
        shake_delay: 0.0,
        forward: -1,
        flags: 1,
        parts: vec![EffectPart {
            common: PartCommon {
                state: 0,
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::Zero,
                start_time: 0.0,
                life: 0.0,
                fade_in: 0.0,
                fade_out: 0.0,
                hide_time: 0.0,
                show_time: 0.0,
                offset: [0.0; 3],
                velocity: [0.0; 3],
                acceleration: [0.0; 3],
                spin: [0.0; 3],
                frame_rate: 0.0,
                frame_flags: 0,
                frames: Vec::new(),
            },
            kind: PartKind::Ground(GroundPart {
                size: [1.0; 2],
                grow: [0.0; 2],
                lift: 0.0,
                flags: 0,
            }),
        }],
    });
    let initial_scene = Scene::new(0);
    // (stock motion, engine motion, source, target, target joint)
    let mut cases = vec![
        (stock::Motion::Straight, Motion::Straight, 1, 2, 0),
        (stock::Motion::StraightSlow, Motion::Straight, 1, 2, 0),
        (stock::Motion::Homing, Motion::Homing, 1, 2, 0),
        (stock::Motion::HomingByRatio, Motion::Homing, 1, 2, 0),
        (
            stock::Motion::Arc { speed: 5.0 },
            Motion::Arc { speed: 5.0 },
            1,
            2,
            0,
        ),
        // `fixed` with the caster as source on another entity, and on the caster itself.
        (stock::Motion::Fixed, Motion::Fixed, 1, 2, -1),
        (stock::Motion::Fixed, Motion::Fixed, 1, 1, -1),
        // MAP-166 (Q-1245): `fixed` with source = target on an entity whose scripted heading passes through 0
        // (D = −a at that frame).
        (stock::Motion::Fixed, Motion::Fixed, TURNING, TURNING, -1),
        (stock::Motion::Sweep, Motion::Sweep, 1, 2, -1),
    ];
    cases.extend((6..=14).map(|kind| {
        let column = f32::from(10 - i16::from(kind)) * 0.5;
        (stock::Motion::Float { kind }, Motion::Float { column }, 1, 2, -1)
    }));
    let tuning = MotionSettings::from_profile(profile);
    let projectile = ProjectileSettings::from_profile(profile);
    for (stock_motion, motion, source, target, joint) in cases {
        let mut runtime = runtime::<RequestState>(profile, &Shapes::default())?;
        let mut world = World::new(0, true);
        let mut draws = stock::Draws::new(&[]);
        let destination = stock::Destination::Target {
            entity: world
                .stock(target, joint)
                .ok_or("MAP-166 synthetic motion target missing")?,
            joint: i32::from(joint),
        };
        let mut source_pose = world
            .stock(source, 0)
            .ok_or("MAP-166 synthetic motion source missing")?;
        // Q-1257: an `arc` flies towards its destination; the stock curved throw takes the caster's facing (51e §5.5).
        if matches!(motion, Motion::Arc { .. })
            && let (Some(from), Some(to)) = (source_pose.joint, destination_point(&world, target, joint))
        {
            let towards = (Vec3::from(to) - Vec3::from(from)) * Vec3::new(1.0, 0.0, 1.0);
            source_pose.facing = towards.normalize_or_zero().to_array();
        }
        // SKC-053 (Q-1257, MAP-164): CS flies an `arc` at the ballistic speed that lands it on its destination, where
        // the stock client takes the skill's speed (51e §5.5). Feed the reference that speed, so the check compares
        // the flight itself.
        let stock_motion = match stock_motion {
            stock::Motion::Arc { speed } => stock::Motion::Arc {
                speed: world
                    .joint_position(source, 0)
                    .zip(world.joint_position(target, joint))
                    .and_then(|(from, to)| ballistic_speed(to - from, tuning))
                    .unwrap_or(speed),
            },
            other => other,
        };
        let mut reference = stock::Request::new(
            expected,
            1,
            stock_motion,
            source_pose,
            destination,
            initial_scene.stock,
            &mut draws,
        )
        .map_err(|_| "MAP-166 stock motion initialization failed")?;
        let handle = runtime
            .start_bundle(
                actual.clone(),
                EffectRequest {
                    effect_id: 1,
                    source: Some(EntityJoint {
                        entity: source,
                        joint: 0,
                    }),
                    destination: Destination::Entity(EntityJoint {
                        entity: target,
                        joint,
                    }),
                    motion,
                    tag: None,
                },
                &world,
                &initial_scene.engine,
                tuning,
            )
            .map_err(|_| "MAP-166 runtime motion initialization failed")?;
        for tick in 0..FRAMES {
            // A homing request continues straight if the target vanishes mid-flight.
            let target_present = target != 2 || !matches!(motion, Motion::Homing) || tick < 110;
            world = World::new(tick, target_present);
            let scene = Scene::new(tick);
            let stock_frame = reference
                .advance(
                    DT,
                    world.stock(source, 0),
                    world.stock(target, joint),
                    scene.stock,
                    &StockGround,
                    &mut draws,
                )
                .map_err(|_| "MAP-166 stock motion step failed")?
                .bundle;
            runtime.update_effects(DT, scene.engine_frame(), &world, tuning, projectile, |_| {});
            let actual = runtime
                .requests()
                .iter()
                .find(|instance| instance.serial() == handle.serial())
                .ok_or("MAP-166 runtime motion instance missing")?;
            compare::instance(&stock_frame, actual, result);
            result.count("MAP-166 motion frames", 1);
            if source == TURNING && world.heading(TURNING) == Some(0.0) {
                result.count("MAP-166 fixed motion frames at heading 0", 1);
            }
        }
        result.count("MAP-166 motion cases", 1);
    }
    Ok(())
}

/// The entity whose scripted heading turns through 0 (MAP-166, Q-1245).
const TURNING: u32 = 3;

struct World {
    tick: usize,
    target_present: bool,
}

impl World {
    fn new(tick: usize, target_present: bool) -> Self {
        Self { tick, target_present }
    }

    fn stock(&self, id: u32, joint: i16) -> Option<stock::Entity> {
        let e = self.entity(id)?;
        let position = mirror(e.position);
        let min = position + Vec3::from(e.bounds.min);
        let max = position + Vec3::from(e.bounds.max);
        let (sin, cos) = e.heading.sin_cos();
        Some(stock::Entity {
            id: u64::from(id),
            position: position.to_array(),
            facing: [sin, 0.0, -cos],
            bounds: stock::Bounds {
                min: min.to_array(),
                max: max.to_array(),
            },
            object: false,
            joint: self.joint_position(id, joint).map(|p| mirror(p).to_array()),
            height: e.height,
            radius: e.radius,
        })
    }
}

impl World {
    fn heading(&self, id: u32) -> Option<f32> {
        Some(self.entity(id)?.heading)
    }
}

impl EffectWorld for World {
    fn entity(&self, id: u32) -> Option<EffectEntity> {
        let t = self.tick as f32 * DT;
        let (position, heading) = match id {
            1 => (Vec3::new(0.0, 0.0, 0.0), 2.7 + t * 0.2),
            2 if self.target_present => (Vec3::new(3.0 + t * 0.3, 1.0, -6.0 - t * 0.2), 2.2),
            // From −0.9 rad through exactly 0 at tick 90 to +0.89 rad.
            TURNING => (Vec3::new(-2.0, 0.5, 1.5), (self.tick as f32 - 90.0) * 0.01),
            _ => return None,
        };
        Some(EffectEntity {
            id,
            position,
            heading,
            kind: EntityKind::Other,
            scale: Vec3::ONE,
            bounds: Bounds {
                min: [-0.5, 0.0, -0.5],
                max: [0.5, 2.1, 0.5],
            },
            radius: 0.5,
            height: 2.1,
        })
    }

    fn joint_position(&self, id: u32, joint: i16) -> Option<Vec3> {
        (joint == 0).then_some(self.entity(id)?.position + Vec3::new(0.3, 0.7, -0.2))
    }
}

/// SKC-053's arc speed V, from V² = g d² ÷ (2 cos²θ (d tan θ − Δy)) with d the horizontal distance and Δy the rise;
/// none when there is no positive solution.
fn ballistic_speed(delta: Vec3, tuning: MotionSettings) -> Option<f32> {
    let d = f64::from(delta.x).hypot(f64::from(delta.z));
    let (sin, cos) = f64::from(tuning.arc_angle).sin_cos();
    let denominator = 2.0 * cos * (d * sin - f64::from(delta.y) * cos);
    let speed = (f64::from(tuning.arc_gravity) * d * d / denominator).sqrt() as f32;
    (d > 0.0 && cos > 0.0 && denominator > 0.0 && speed.is_finite() && speed > 0.0).then_some(speed)
}

/// The destination joint in stock coordinates.
fn destination_point(world: &World, id: u32, joint: i16) -> Option<[f32; 3]> {
    world.stock(id, joint)?.joint
}
