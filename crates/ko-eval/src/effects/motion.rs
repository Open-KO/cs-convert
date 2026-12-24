//! Request placement and stock movement (51e §5.3–5.4).

use std::f32::consts::FRAC_1_SQRT_2;

use super::math::*;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Straight,
    Homing,
    HomingByRatio,
    Arc {
        speed: f32,
    },
    StraightSlow,
    Sweep,
    Fixed,
    /// A stock floating number motion kind in 6..=14.
    Float {
        kind: u8,
    },
}

/// Resolved entity pose. A joint value is the relevant source or target joint's world position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entity {
    pub id: u64,
    pub position: Vec3,
    pub facing: Vec3,
    pub bounds: Bounds,
    pub object: bool,
    pub joint: Option<Vec3>,
    pub height: f32,
    pub radius: f32,
}

impl Entity {
    fn source_point(self) -> Vec3 {
        if self.object {
            self.bounds.centre()
        } else {
            self.joint.unwrap_or(self.position)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Destination {
    Point(Vec3),
    Target { entity: Entity, joint: i32 },
}

fn target_point(entity: Entity, joint: i32, floating: bool) -> Vec3 {
    let mut point = if entity.object {
        entity.bounds.centre()
    } else if joint == -1 {
        let [x, _, z] = entity.bounds.centre();
        [x, entity.bounds.min[1], z]
    } else {
        entity
            .joint
            .unwrap_or(add(entity.position, [0.0, entity.height * 0.5, 0.0]))
    };
    if floating && joint == -1 {
        point[1] += entity.height;
    }
    point
}

/// The §5.4 line trail's length limit in metres.
const TRAIL_LENGTH: f32 = 6.0;

pub struct Request<'a> {
    pub instance: Instance<'a>,
    motion: Motion,
    destination: Vec3,
    target: Option<(u64, i32)>,
    source_id: u64,
    source_facing: Vec3,
    effect_id: u32,
    flight: f32,
    distance: f32,
    /// The start's distance from the destination, for the §5.4 trail.
    total: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RequestFrame {
    pub bundle: Frame,
    /// Two stock line vertices, from head to tail, for the §5.4 moving trail.
    pub trail: Option<[(Vec3, u32); 2]>,
}

impl<'a> Request<'a> {
    pub fn new(
        bundle: Bundle<'a>,
        effect_id: u32,
        motion: Motion,
        source: Entity,
        destination: Destination,
        camera: Camera,
        draws: &mut Draws<'_>,
    ) -> Result<Self, Error> {
        match motion {
            Motion::Float { kind } if !(6..=14).contains(&kind) => {
                return Err(Error::Invalid("floating motion kind"));
            }
            Motion::Arc { speed } if !speed.is_finite() => return Err(Error::Invalid("arc speed")),
            _ => {}
        }
        let mut instance = Instance::new(bundle, InstanceKind::Request, draws)?;
        let mut position = source.source_point();
        let mut target_scale = 1.0;
        let mut target = None;
        let destination = match destination {
            Destination::Point(point) => point,
            Destination::Target { entity, joint } => {
                target = Some((entity.id, joint));
                if bundle.depends_on_target_size && source.id != entity.id {
                    target_scale = (2.0 * entity.radius).max(entity.height).min(16.0);
                }
                target_point(entity, joint, false)
            }
        };
        let facing = direction(source.facing, FORWARD);
        let mut heading = direction(sub(destination, position), facing);
        match motion {
            Motion::Arc { .. } => heading = direction(horizontal(facing), FORWARD),
            Motion::Sweep => {
                position = add(position, scale(unit(horizontal(camera.forward())), 10.0));
                heading = camera_lateral(camera);
                position = add(position, scale(heading, -25.0));
            }
            _ => {}
        }
        let total = length(sub(destination, position));
        instance.placement = Placement {
            position,
            direction: heading,
            target_scale,
            ..Placement::default()
        };
        instance.start();
        Ok(Self {
            instance,
            motion,
            destination,
            target,
            source_id: source.id,
            source_facing: facing,
            effect_id,
            flight: 0.0,
            distance: 0.0,
            total,
        })
    }

    /// Pass the target's latest pose if it is still available. The last destination is kept
    /// if it disappears. A current source pose supplies the facing for a fixed self-effect.
    pub fn advance(
        &mut self,
        dt: f32,
        source: Option<Entity>,
        target: Option<Entity>,
        camera: Camera,
        scene: &impl Scene,
        draws: &mut Draws<'_>,
    ) -> Result<RequestFrame, Error> {
        check_dt(dt)?;
        let (mut destination, mut flight, mut distance) = (self.destination, self.flight, self.distance);
        let mut facing = self.source_facing;
        let frame = self.instance.transaction(draws, |instance, draws| {
            if instance.state == State::Live {
                let latest = target.zip(self.target).filter(|(pose, (id, _))| pose.id == *id);
                if let Some((entity, (_, joint))) = latest {
                    destination = target_point(entity, joint, matches!(self.motion, Motion::Float { .. }));
                }
                if let Some(source) = source.filter(|source| source.id == self.source_id) {
                    facing = direction(source.facing, FORWARD);
                }
                let pos = &mut instance.placement.position;
                let dir = &mut instance.placement.direction;
                let old = *pos;
                let straight = |p, d| add(p, scale(d, instance.bundle.speed * dt));
                match self.motion {
                    Motion::Straight | Motion::StraightSlow | Motion::Sweep => *pos = straight(*pos, *dir),
                    Motion::Homing | Motion::HomingByRatio => {
                        if latest.is_some() {
                            *dir = direction(sub(destination, *pos), *dir);
                        }
                        *pos = straight(*pos, *dir);
                    }
                    Motion::Arc { speed } => {
                        let arc = |t| {
                            add(
                                scale(*dir, speed * FRAC_1_SQRT_2 * t),
                                [0.0, speed * FRAC_1_SQRT_2 * t - 4.9 * t * t, 0.0],
                            )
                        };
                        *pos = add(*pos, sub(arc(flight + dt), arc(flight)));
                        flight += dt;
                    }
                    Motion::Fixed => {
                        *pos = destination;
                        let d = if self.target.is_some_and(|(id, _)| id == self.source_id) {
                            facing
                        } else {
                            *dir
                        };
                        *dir = direction(horizontal(d), FORWARD);
                    }
                    Motion::Float { kind } => {
                        // Floating numbers use the existing screen-right column convention.
                        *dir = scale(camera_lateral(camera), -1.0);
                        *pos = add(destination, scale(*dir, -0.26 * (f32::from(kind) - 10.0)));
                    }
                }
                distance += length(sub(*pos, old));
            }
            instance.step(dt, camera, scene, draws)
        })?;
        (self.destination, self.flight, self.distance, self.source_facing) =
            (destination, flight, distance, facing);
        // §5.4 (Q-1256): 10064 and 10201 started on a target more than 6 m away draw the travelled line up to
        // 6 m, then a tail 6 × remaining ÷ (total − 6) long that ends at 0.
        let total = self.total;
        let trail_length = if distance < TRAIL_LENGTH {
            distance
        } else {
            TRAIL_LENGTH * (total - distance) / (total - TRAIL_LENGTH)
        };
        let trail = (matches!(self.effect_id, 10064 | 10201)
            && self.target.is_some()
            && total > TRAIL_LENGTH
            && self.motion == Motion::Straight
            && frame.state != State::Dead
            && trail_length > 0.0)
            .then(|| {
                let p = frame.placement.position;
                [
                    (p, 0xfffa8d10),
                    (
                        add(p, scale(frame.placement.direction, -trail_length)),
                        0xfffa4614,
                    ),
                ]
            });
        Ok(RequestFrame { bundle: frame, trail })
    }
}

fn camera_lateral(camera: Camera) -> Vec3 {
    let [x, _, z] = direction(horizontal(sub(camera.eye, camera.look_at)), FORWARD);
    // 51e §0: D3DX RotY(+π/2) takes (x, y, z) to (z, y, −x).
    [z, 0.0, -x]
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: Entity = Entity {
        id: 2,
        position: [1.0, 0.0, 1.0],
        facing: FORWARD,
        bounds: Bounds {
            min: [0.0, 1.0, 0.0],
            max: [2.0, 3.0, 4.0],
        },
        object: false,
        joint: Some([5.0, 6.0, 7.0]),
        height: 1.5,
        radius: 0.5,
    };

    /// 51e 5.3: an object's box centre; joint −1 the box's bottom centre; a joint its position, or the
    /// position + half the height. 5.4: kinds 6–14 add the height at joint −1 only.
    #[test]
    fn a_target_point_follows_the_joint_rule() {
        for floating in [false, true] {
            let lift = if floating { 1.5 } else { 0.0 };
            assert_eq!(target_point(TARGET, -1, floating), [1.0, 1.0 + lift, 2.0]);
            assert_eq!(target_point(TARGET, 3, floating), [5.0, 6.0, 7.0]);
            let no_joint = Entity {
                joint: None,
                ..TARGET
            };
            assert_eq!(target_point(no_joint, 3, floating), [1.0, 0.75, 1.0]);
            let object = Entity {
                object: true,
                ..TARGET
            };
            assert_eq!(target_point(object, 3, floating), [1.0, 2.0, 2.0]);
        }
    }

    /// The horizontal look-at-to-eye direction turned by RotY(+π/2), which takes (x, y, z) to (z, y, −x).
    #[test]
    fn the_camera_lateral_is_a_quarter_turn_of_the_view() {
        let camera = Camera {
            eye: [10.0, 4.0, 0.0],
            look_at: [0.0; 3],
            orientation: IDENTITY,
            near: 1.0,
            far: 100.0,
            fov: 1.0,
            aspect: None,
        };
        assert_eq!(camera_lateral(camera), [0.0, 0.0, -1.0]);
        let behind = Camera {
            eye: [0.0, 4.0, -10.0],
            ..camera
        };
        assert_eq!(camera_lateral(behind), [-1.0, 0.0, 0.0]);
    }
}
