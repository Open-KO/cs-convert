//! Scheduled stock camera shake (51e §5.8).

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShakeHit {
    LocalPlayer,
    EnemyArea {
        eligible_zone: bool,
        distance: f32,
        radius: f32,
    },
    Other,
}

#[derive(Default)]
pub struct Shake {
    pending: Vec<f32>,
    phase: Option<f32>,
    previous: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShakeFrame {
    /// Phase sampled on this frame.
    pub phase: Option<f32>,
    /// Value of the shake curve at the sampled phase.
    pub eye_offset: f32,
    /// Displacement applied to the freshly positioned eye.
    pub eye_delta: f32,
}

impl ShakeFrame {
    /// Apply this sample to a freshly positioned camera. Pass the camera's eye floor in metres.
    pub fn apply(self, mut camera: Camera, eye_floor: Option<f32>) -> Camera {
        if self.phase.is_some_and(|phase| phase > 0.0) {
            let eye = camera.eye[1] + self.eye_delta;
            camera.eye[1] = eye_floor.map_or(eye, |floor| eye.max(floor));
            camera.look_at[1] += 2.0 * self.eye_delta;
        }
        camera
    }
}

impl Shake {
    pub fn schedule(
        &mut self,
        bundle: Bundle<'_>,
        target_position: u8,
        hit: ShakeHit,
    ) -> Result<bool, Error> {
        let Some(delay) = bundle.quake_delay.filter(|_| target_position == 0xff) else {
            return Ok(false);
        };
        let applies = match hit {
            ShakeHit::LocalPlayer => true,
            ShakeHit::EnemyArea {
                eligible_zone,
                distance,
                radius,
            } => eligible_zone && distance <= radius + 1.0,
            ShakeHit::Other => false,
        };
        if applies {
            check_dt(delay)?;
            self.pending.push(delay);
        }
        Ok(applies)
    }

    pub fn advance(&mut self, dt: f32, fixed_camera: bool) -> Result<ShakeFrame, Error> {
        check_dt(dt)?;
        let mut due = false;
        self.pending.retain_mut(|time| {
            *time -= dt;
            due |= *time <= 0.0;
            *time > 0.0
        });
        if fixed_camera {
            self.phase = None;
            return Ok(ShakeFrame::default());
        }
        if due && self.phase.is_none() {
            self.phase = Some(0.0);
        }
        let Some(phase) = self.phase else {
            return Ok(ShakeFrame::default());
        };
        let rate = if (PI / 6.0..FRAC_PI_2).contains(&phase) {
            PI
        } else {
            TAU
        };
        let (eye_offset, eye_delta) = if phase > 0.0 {
            let value = curve(phase);
            let delta = value - self.previous;
            self.previous = value;
            (value, delta)
        } else {
            (0.0, 0.0)
        };
        self.phase = (phase < 3.0 * PI).then_some(phase + rate * dt);
        Ok(ShakeFrame {
            phase: Some(phase),
            eye_offset,
            eye_delta,
        })
    }
}

fn curve(phase: f32) -> f32 {
    -3.0 * (3.0 * phase).sin() / (PI / 3.0 + phase).powi(2)
}
