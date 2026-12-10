//! Decorative cloth and bird motion (51d §11.3 and §12.4).

use std::f64::consts::{FRAC_PI_2, TAU};

use crate::{shape::Matrix, zone_collision::Point};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cloth {
    pub divisions: u32,
    pub speed: f64,
    pub amplitude: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClothVertex {
    pub position: Point,
    pub normal: Point,
    pub uv: [f64; 2],
}

impl Cloth {
    pub fn from_type(cloth_type: i32) -> Option<Self> {
        let (divisions, speed, amplitude) = match cloth_type {
            0 => (6, 0.02, 0.5),
            1 => (12, 0.034, 0.5),
            2 => (1, 0.0, 0.0),
            t => (t / 4, 0.02, f64::from(t) / 100.0),
        };
        (divisions > 0).then_some(Self {
            divisions: divisions as u32,
            speed,
            amplitude,
        })
    }

    pub fn advance(self, phase: f64, fps: f64) -> f64 {
        let next = phase + 30.0 / fps.max(0.00001) * self.speed;
        if next > 2.0 * TAU { next - 2.0 * TAU } else { next }
    }

    pub fn vertex(self, column: u32, row: u32, phase: f64) -> Option<ClothVertex> {
        if self.divisions == 0 || column > self.divisions || row > self.divisions {
            return None;
        }
        let d = f64::from(self.divisions);
        let c = f64::from(column);
        let u = c / d - if column == self.divisions { 0.005 } else { 0.0 };
        let v = f64::from(row) / d;
        let z = (c - 6.0 * phase).sin() * c * self.amplitude / (d + 1.0);
        Some(ClothVertex {
            position: [u * 3.31, v * 1.82, z],
            normal: [0.0, 0.0, -1.0],
            uv: [u, 1.0 - v],
        })
    }

    pub fn triangles(self, column: u32, row: u32) -> Option<[[u64; 3]; 2]> {
        if column >= self.divisions || row >= self.divisions {
            return None;
        }
        let side = u64::from(self.divisions) + 1;
        let a = side * u64::from(column) + u64::from(row);
        Some([[a + side, a + 1, a], [a + side, a + side + 1, a + 1]])
    }
}

/// Flags use the stored transform without sampling its key tracks.
pub fn flag_matrix(position: [f32; 3], rotation: [f32; 4], scale: [f32; 3]) -> Matrix {
    let [x, y, z, w] = if rotation[3] == 0.0 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        rotation
    }
    .map(f64::from);
    let [sx, sy, sz] = scale.map(f64::from);
    let [tx, ty, tz] = position.map(f64::from);
    [
        [
            sx * (1.0 - 2.0 * (y * y + z * z)),
            sx * 2.0 * (x * y + z * w),
            sx * 2.0 * (x * z - y * w),
            0.0,
        ],
        [
            sy * 2.0 * (x * y - z * w),
            sy * (1.0 - 2.0 * (x * x + z * z)),
            sy * 2.0 * (y * z + x * w),
            0.0,
        ],
        [
            sz * 2.0 * (x * z + y * w),
            sz * 2.0 * (y * z - x * w),
            sz * (1.0 - 2.0 * (x * x + y * y)),
            0.0,
        ],
        [tx, ty, tz, 1.0],
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pivot: Point,
    radius: f64,
    radius_y: f64,
    angular_speed: f64,
    rates: [f64; 4],
    phases: [f64; 4],
    angle: f64,
    sound_timer: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BirdPose {
    pub position: Point,
    /// Rotation applied to the shape about stock +y.
    pub rotation_y: f64,
    /// The caller uses this to play the bird call at the sampled position.
    pub call: bool,
}

impl Flight {
    pub fn new(
        pivot: Point,
        radius: f64,
        radius_y: f64,
        speed: f64,
        mut random: impl FnMut() -> u16,
    ) -> Option<Self> {
        let angular_speed = speed / radius;
        if radius <= 0.0
            || !pivot
                .into_iter()
                .chain([radius, radius_y, angular_speed])
                .all(f64::is_finite)
        {
            return None;
        }
        let rates = [
            0.1 + f64::from((random() & 0x7fff) % 2000) / 10_000.0,
            0.02 + f64::from((random() & 0x7fff) % 4000) / 100_000.0,
            0.35 + f64::from((random() & 0x7fff) % 3000) / 10_000.0,
            0.18 + f64::from((random() & 0x7fff) % 3500) / 10_000.0,
        ];
        Some(Self {
            pivot,
            radius,
            radius_y,
            angular_speed,
            rates,
            phases: [0.0; 4],
            angle: 0.0,
            sound_timer: 0.0,
        })
    }

    pub fn tick(&mut self, dt: f64, random: impl FnOnce() -> u16) -> BirdPose {
        fn advance(angle: f64, rate: f64, dt: f64) -> f64 {
            let next = angle + rate * dt;
            if next > TAU { next - TAU } else { next }
        }
        if !dt.is_finite() || dt < 0.0 {
            return self.pose(false);
        }
        self.angle = advance(self.angle, self.angular_speed, dt);
        for (phase, rate) in self.phases.iter_mut().zip(self.rates) {
            *phase = advance(*phase, rate, dt);
        }
        self.sound_timer += dt;
        let call = self.sound_timer > 30.0;
        if call {
            self.sound_timer = -f64::from((random() & 0x7fff) % 20);
        }
        self.pose(call)
    }

    fn pose(&self, call: bool) -> BirdPose {
        let (sin, cos) = self.angle.sin_cos();
        let [f1, f2, fy1, fy2] = self.phases;
        let [s1, s2, ..] = self.rates;
        let dx = s1 * f1.cos() * cos - self.angular_speed * f1.sin() * sin;
        let dz = s2 * f2.cos() * sin + self.angular_speed * f2.sin() * cos;
        BirdPose {
            position: [
                self.pivot[0] + f1.sin() * self.radius * cos,
                self.pivot[1] + self.radius_y * (fy1.sin() + fy2.cos()) / 2.0,
                self.pivot[2] + f2.sin() * self.radius * sin,
            ],
            rotation_y: FRAC_PI_2 - dz.atan2(dx),
            call,
        }
    }
}
