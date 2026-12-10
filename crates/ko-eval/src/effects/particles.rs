use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_2;

use super::math::*;
use super::parts::{Context, PartPose, QUAD, argb, corners, flipbook};
use super::*;

#[derive(Clone)]
pub(super) struct Pool {
    free: VecDeque<Slot>,
    alive: VecDeque<(Slot, Live)>,
    timer: f32,
    centre: Option<Vec3>,
}

#[derive(Clone, Default)]
struct Slot {
    index: u32,
    life: f32,
    size: f32,
    angle: f32,
}

impl Slot {
    fn draw_life_and_size(&mut self, p: Particle<'_>, draws: &mut Draws<'_>) -> Result<(), Error> {
        self.life = draws.pick(p.life[0], p.life[1])?;
        self.size = draws.pick(p.size[0], p.size[1])?;
        Ok(())
    }
}

#[derive(Clone)]
struct Live {
    axis: Vec3,
    velocity: Vec3,
    local: Vec3,
    anchor: Vec3,
    size: f32,
    age: f32,
    drop_speed: f32,
    drop: f32,
}

impl Pool {
    pub fn new(p: Particle<'_>) -> Result<Self, Error> {
        let emission = match p.emission {
            Emission::None => true,
            Emission::Gather { point } => point.into_iter().all(f32::is_finite),
            Emission::Spread { degrees } => (0.0..=360.0).contains(&degrees),
        };
        if !emission
            || ![p.interval, p.speed, p.spin, p.gravity, p.texture_spin]
                .into_iter()
                .chain(p.emit_direction)
                .chain(p.spawn_min)
                .chain(p.spawn_max)
                .chain(p.life)
                .chain(p.size)
                .chain(p.growth)
                .all(f32::is_finite)
            || p.colour_keys.is_some_and(|keys| keys.len() > 100)
        {
            return Err(Error::Invalid("particle fields"));
        }
        Ok(Self {
            free: VecDeque::new(),
            alive: VecDeque::new(),
            timer: 0.0,
            centre: None,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.alive.is_empty()
    }

    pub fn reset(&mut self, p: Particle<'_>, draws: &mut Draws<'_>) -> Result<(), Error> {
        self.free.extend(self.alive.drain(..).map(|(slot, _)| slot));
        for slot in &mut self.free {
            slot.draw_life_and_size(p, draws)?;
        }
        // Creation fills the queue in index order as the reset draws arrive.
        for index in self.free.len() as u32..p.capacity {
            let mut slot = Slot {
                index,
                ..Slot::default()
            };
            slot.draw_life_and_size(p, draws)?;
            self.free.push_back(slot);
        }
        self.timer = p.interval;
        self.centre = None;
        Ok(())
    }

    pub fn step(
        &mut self,
        p: Particle<'_>,
        pose: PartPose<'_>,
        frame: &Context<'_, impl Scene>,
        draws: &mut Draws<'_>,
    ) -> Result<Vec<QuadFrame>, Error> {
        let world_turn = turn(frame.placement.direction, Turn::Exact);
        let (offset, emitter, spawn_scale) = if let Some((shape, fps)) = p.emitter {
            let frames = shape.frames();
            let shape_frame = if frames > 1.0 {
                (pose.clock * fps).rem_euclid(frames)
            } else {
                0.0
            };
            let root = shape.sample(shape_frame);
            let rotated = euler(scale(pose.common.spin, pose.clock));
            let local = root.point(shape.bounds.centre());
            let centre = add(scale(apply(local, rotated), frame.effect_scale), pose.position);
            let emitter = self
                .centre
                .map_or(FORWARD, |last| direction(sub(centre, last), FORWARD));
            self.centre = Some(centre);
            (centre, emitter, root.scale)
        } else {
            (
                apply(pose.position, world_turn),
                direction(pose.velocity, FORWARD),
                [frame.effect_scale; 3],
            )
        };

        let distance = length(sub(frame.camera.eye, frame.placement.position));
        let limit = if p.no_thinning || distance < 10.0 {
            i64::from(p.capacity)
        } else {
            (p.capacity as f32 * (30.0 - distance) / 30.0) as i64
        };
        self.timer += frame.dt;
        if self.timer >= p.interval && pose.state == State::Live {
            self.timer = 0.0;
            if pose.shown && !matches!(p.emission, Emission::None) && self.alive.len() as i64 <= limit {
                let emitter = apply(emitter, world_turn);
                let axis = if emitter == [0.0; 3] {
                    p.emit_direction
                } else {
                    apply(p.emit_direction, turn(emitter, Turn::Exact))
                };
                let anchor = add(frame.placement.position, offset);
                let spawn = Spawn {
                    axis,
                    anchor,
                    scale: spawn_scale,
                    effect_scale: frame.effect_scale,
                };
                for _ in 0..p.burst {
                    let Some(slot) = self.free.pop_front() else { break };
                    let live = spawn.particle(p, slot.size, draws)?;
                    self.alive.push_back((slot, live));
                }
            }
        }

        let mut quads = Vec::new();
        for _ in 0..self.alive.len() {
            let Some((mut slot, mut live)) = self.alive.pop_front() else {
                break;
            };
            let end = if p.colour_keys.is_some() {
                slot.life
            } else {
                pose.common.fade_in + slot.life + pose.common.fade_out
            };
            if live.age >= end {
                slot.draw_life_and_size(p, draws)?;
                self.free.push_back(slot);
                continue;
            }
            if let Some(quad) = live.step(p, pose.common, &mut slot, frame)
                && limit != 0
            {
                quads.push(quad);
            }
            self.alive.push_back((slot, live));
        }
        // FXR-072 submits geometry in slot order after FXR-035 steps in emission order.
        quads.sort_unstable_by_key(|quad| quad.index);
        Ok(quads)
    }
}

struct Spawn {
    axis: Vec3,
    anchor: Vec3,
    scale: Vec3,
    effect_scale: f32,
}

impl Spawn {
    fn particle(&self, p: Particle<'_>, size: f32, draws: &mut Draws<'_>) -> Result<Live, Error> {
        let base = match p.emission {
            Emission::Spread { degrees } => {
                let upper = degrees as u32;
                let a = if upper > 0 {
                    (draws.take(upper)? as f32 - degrees / 2.0).to_radians()
                } else {
                    0.0
                };
                let roll = draws.take(360)? as f32;
                let (sin, cos) = a.sin_cos();
                unit(apply([sin, 0.0, cos], rotation(FORWARD, roll)))
            }
            Emission::Gather { point } => point,
            Emission::None => return Err(Error::Invalid("emission kind")),
        };
        let orient = turn(self.axis, Turn::Exact);
        let min = mul(p.spawn_min, self.scale);
        let max = mul(p.spawn_max, self.scale);
        let z = draws.pick(min[2], max[2])?;
        let y = draws.pick(min[1], max[1])?;
        let x = draws.pick(min[0], max[0])?;
        let local = apply([x, y, z], orient);
        let velocity = match p.emission {
            Emission::Gather { point } => scale(unit(sub(point, local)), p.speed),
            _ => scale(apply(base, orient), p.speed * self.effect_scale),
        };
        Ok(Live {
            axis: self.axis,
            velocity,
            local,
            anchor: self.anchor,
            size: size * self.effect_scale,
            age: 0.0,
            drop_speed: 0.0,
            drop: 0.0,
        })
    }
}

impl Live {
    fn step(
        &mut self,
        p: Particle<'_>,
        common: Common<'_>,
        slot: &mut Slot,
        frame: &Context<'_, impl Scene>,
    ) -> Option<QuadFrame> {
        let age = self.age;
        let life = slot.life;
        let mut centre = add(self.anchor, apply(self.local, rotation(self.axis, slot.angle)));
        centre[1] -= self.drop;
        let facing = if p.upright {
            let [x, _, z] = sub(frame.camera.eye, centre);
            let yaw = if x == 0.0 && z == 0.0 {
                0.0
            } else {
                -(z / x).atan() + if x > 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 }
            };
            rotation(UP, yaw)
        } else {
            frame.camera.orientation
        };
        let orientation = then(rotation(FORWARD, p.texture_spin * age), facing);
        let size = add([self.size; 2], scale(p.growth, age)).map(|x| x.max(0.0));
        let points = QUAD.map(|[x, y]| add(centre, apply([x * size[0], y * size[1], 0.0], orientation)));
        self.local = add(self.local, scale(self.velocity, frame.dt));

        let colour = if let Some(keys) = p.colour_keys {
            keys.get(((age * 100.0 / life) as usize).min(99))
                .copied()
                .unwrap_or(u32::MAX)
        } else if age <= common.fade_in && common.fade_in != 0.0 {
            argb((age / common.fade_in) * 255.0)
        } else if age <= common.fade_in + life {
            u32::MAX
        } else {
            argb(((common.fade_in + life + common.fade_out - age) / common.fade_out) * 255.0)
        };
        slot.angle += p.spin * frame.dt;
        self.drop_speed += p.gravity * frame.dt;
        self.drop += self.drop_speed * frame.dt;
        self.age += frame.dt;

        let texture = flipbook(common.textures, self.age, common.fps, true);
        if !texture.textured && !common.material.blended {
            return None;
        }
        let centroid = scale(add(add(points[0], points[1]), points[2]), 1.0 / 3.0);
        Some(QuadFrame {
            index: slot.index,
            centre,
            orientation,
            size,
            corners: corners(points, colour),
            texture,
            material: common.material,
            sort_distance: length(sub(frame.camera.eye, centroid)),
        })
    }
}
