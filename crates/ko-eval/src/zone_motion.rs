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

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// 51d 11.3's table, and t / 4 divisions with amplitude t / 100 for other types.
    #[test]
    fn reads_a_cloth_type() {
        let cloth = |t| Cloth::from_type(t).map(|c| (c.divisions, c.speed, c.amplitude));
        assert_eq!(cloth(0), Some((6, 0.02, 0.5)));
        assert_eq!(cloth(1), Some((12, 0.034, 0.5)));
        assert_eq!(cloth(2), Some((1, 0.0, 0.0)));
        assert_eq!(cloth(8), Some((2, 0.02, 0.08)));
        assert_eq!(cloth(7), Some((1, 0.02, 0.07)));
        assert_eq!(cloth(41), Some((10, 0.02, 0.41)));
        assert_eq!(cloth(3), None);
        assert_eq!(cloth(-8), None);
    }

    /// The phase moves 30 / fps × speed (fps at least 0.00001) and drops 4π once past it.
    #[test]
    fn advances_the_wave_phase() {
        let cloth = Cloth::from_type(0).unwrap();
        assert!(near(cloth.advance(0.0, 30.0), 0.02));
        assert!(near(cloth.advance(0.0, 60.0), 0.01));
        assert!(near(cloth.advance(1.0, 15.0), 1.04));
        assert!(near(cloth.advance(2.0 * TAU - 0.01, 30.0), 0.01));
        assert!(near(cloth.advance(2.0 * TAU - 0.03, 30.0), 2.0 * TAU - 0.01));
        assert!(near(cloth.advance(0.0, 0.0), 60_000.0 - 2.0 * TAU));
        assert!(near(cloth.advance(0.0, -5.0), 60_000.0 - 2.0 * TAU));
        assert!(near(Cloth::from_type(1).unwrap().advance(0.5, 30.0), 0.534));
    }

    #[test]
    fn places_the_cloth_s_vertices() {
        let cloth = Cloth::from_type(0).unwrap();
        let v = cloth.vertex(3, 2, 0.1).unwrap();
        let z = (3.0f64 - 0.6).sin() * 3.0 * 0.5 / 7.0;
        assert!(
            near(v.position[0], 0.5 * 3.31) && near(v.position[1], 1.82 / 3.0) && near(v.position[2], z),
            "{v:?}"
        );
        assert_eq!(v.normal, [0.0, 0.0, -1.0]);
        assert!(near(v.uv[0], 0.5) && near(v.uv[1], 2.0 / 3.0));
        // The last column stops 0.005 short; column 0 never moves.
        let last = cloth.vertex(6, 6, 0.1).unwrap();
        assert!(near(last.uv[0], 0.995) && near(last.position[0], 0.995 * 3.31) && near(last.uv[1], 0.0));
        assert!(near(last.position[2], (6.0f64 - 0.6).sin() * 6.0 * 0.5 / 7.0));
        assert_eq!(cloth.vertex(0, 4, 2.5).unwrap().position[2], 0.0);
        assert_eq!(cloth.vertex(7, 0, 0.0), None);
        assert_eq!(cloth.vertex(0, 7, 0.0), None);
        let wide = Cloth::from_type(41).unwrap();
        let v = wide.vertex(5, 10, 1.0).unwrap();
        assert!(near(v.position[2], (5.0f64 - 6.0).sin() * 5.0 * 0.41 / 11.0));
        assert!(near(v.position[1], 1.82) && near(v.uv[1], 0.0));
    }

    /// A = (D + 1)·c + r: (A + D + 1, A + 1, A) and (A + D + 1, A + D + 2, A + 1).
    #[test]
    fn indexes_each_quad_s_two_triangles() {
        let cloth = Cloth::from_type(0).unwrap();
        assert_eq!(cloth.triangles(2, 3), Some([[24, 18, 17], [24, 25, 18]]));
        assert_eq!(cloth.triangles(5, 5), Some([[47, 41, 40], [47, 48, 41]]));
        assert_eq!(cloth.triangles(6, 0), None);
        assert_eq!(cloth.triangles(0, 6), None);
        assert_eq!(
            Cloth::from_type(2).unwrap().triangles(0, 0),
            Some([[2, 1, 0], [2, 3, 1]])
        );
    }

    fn rows(m: &Matrix) -> [[f64; 3]; 3] {
        std::array::from_fn(|r| [m[r][0], m[r][1], m[r][2]])
    }

    /// 51d 11.3: Scale · Rotation · Translation.
    #[test]
    fn builds_a_flag_s_matrix() {
        // A third of a turn about (1, 1, 1) takes x to y, y to z and z to x.
        let m = flag_matrix([5.0, 6.0, 7.0], [0.5; 4], [2.0, 3.0, 4.0]);
        let expected = [
            [0.0, 2.0, 0.0, 0.0],
            [0.0, 0.0, 3.0, 0.0],
            [4.0, 0.0, 0.0, 0.0],
            [5.0, 6.0, 7.0, 1.0],
        ];
        assert!(
            m.iter()
                .flatten()
                .zip(expected.iter().flatten())
                .all(|(a, b)| near(*a, *b)),
            "{m:?}"
        );
        // A quarter turn about x: y to z and z to -y.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let m = flag_matrix([0.0; 3], [h, 0.0, 0.0, h], [1.0; 3]);
        let expected = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]];
        assert!(
            rows(&m)
                .iter()
                .flatten()
                .zip(expected.iter().flatten())
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{m:?}"
        );
        // An uneven unit quaternion: its axis stays put and the trace is 1 + 2 cos(angle).
        let raw = [0.1f32, 0.3, 0.5];
        let angle = 1.1f32;
        let length = raw.iter().map(|v| v * v).sum::<f32>().sqrt();
        let axis = raw.map(|v| v / length);
        let (s, c) = (angle / 2.0).sin_cos();
        let q = [axis[0] * s, axis[1] * s, axis[2] * s, c];
        let m = rows(&flag_matrix([0.0; 3], q, [1.0; 3]));
        let axis = axis.map(f64::from);
        let turned: [f64; 3] = std::array::from_fn(|i| (0..3).map(|k| axis[k] * m[k][i]).sum());
        assert!(
            turned.iter().zip(axis).all(|(a, b)| (a - b).abs() < 1e-6),
            "{turned:?}"
        );
        let trace = m[0][0] + m[1][1] + m[2][2];
        assert!((trace - (1.0 + 2.0 * f64::from(angle).cos())).abs() < 1e-6);
        // Rows are orthonormal and keep the right hand.
        for i in 0..3 {
            for j in 0..3 {
                let dot: f64 = (0..3).map(|k| m[i][k] * m[j][k]).sum();
                assert!(
                    (dot - if i == j { 1.0 } else { 0.0 }).abs() < 1e-6,
                    "rows {i}, {j}"
                );
            }
        }
        let cross = [
            m[0][1] * m[1][2] - m[0][2] * m[1][1],
            m[0][2] * m[1][0] - m[0][0] * m[1][2],
            m[0][0] * m[1][1] - m[0][1] * m[1][0],
        ];
        assert!(cross.iter().zip(m[2]).all(|(a, b)| (a - b).abs() < 1e-6));
        // Scale goes on the rows; a w of exactly 0 is the stored transform's no-turn.
        let scaled = flag_matrix([0.0; 3], q, [2.0, 3.0, 4.0]);
        for (r, factor) in [2.0, 3.0, 4.0].into_iter().enumerate() {
            assert!((0..3).all(|c| (scaled[r][c] - factor * m[r][c]).abs() < 1e-6));
        }
        let still = flag_matrix([1.0, 2.0, 3.0], [0.0, 1.0, 0.0, 0.0], [2.0; 3]);
        assert_eq!(rows(&still), [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]]);
    }

    fn draws(values: &[u16]) -> impl FnMut() -> u16 + '_ {
        let mut i = 0;
        move || {
            i += 1;
            values[i - 1]
        }
    }

    fn bird() -> Flight {
        Flight::new(
            [100.0, 50.0, 200.0],
            20.0,
            5.0,
            14.0,
            draws(&[0xffff, 1234, 0, 40000]),
        )
        .unwrap()
    }

    /// 51d 12.4: ω = Speed / R and four rates from 15-bit random draws.
    #[test]
    fn a_flight_draws_four_rates() {
        let flight = bird();
        assert!(near(flight.angular_speed, 0.7));
        let expected = [
            0.1 + 767.0 / 10_000.0,
            0.02 + 1234.0 / 100_000.0,
            0.35,
            0.18 + 232.0 / 10_000.0,
        ];
        assert!(
            flight.rates.iter().zip(expected).all(|(a, b)| near(*a, b)),
            "{:?}",
            flight.rates
        );
        assert_eq!(
            (flight.angle, flight.phases, flight.sound_timer),
            (0.0, [0.0; 4], 0.0)
        );
        let refused = |pivot: Point, radius: f64, radius_y: f64, speed: f64| {
            Flight::new(pivot, radius, radius_y, speed, || 0).is_none()
        };
        assert!(refused([0.0; 3], 0.0, 5.0, 14.0));
        assert!(refused([0.0; 3], -2.0, 5.0, 14.0));
        assert!(refused([f64::NAN, 0.0, 0.0], 20.0, 5.0, 14.0));
        assert!(refused([0.0, 0.0, f64::INFINITY], 20.0, 5.0, 14.0));
        assert!(refused([0.0; 3], 20.0, f64::NAN, 14.0));
        assert!(refused([0.0; 3], 20.0, 5.0, f64::INFINITY));
        assert!(refused([0.0; 3], f64::INFINITY, 5.0, 14.0));
        assert!(!refused([0.0; 3], 20.0, 5.0, 14.0));
    }

    /// 51d 12.4's position and heading, worked from its formulas.
    fn expected_pose(flight: &Flight, angle: f64, [f1, f2, fy1, fy2]: [f64; 4]) -> (Point, f64) {
        let ([s1, s2, ..], w) = (flight.rates, flight.angular_speed);
        let position = [
            100.0 + f1.sin() * 20.0 * angle.cos(),
            50.0 + 5.0 * (fy1.sin() + fy2.cos()) / 2.0,
            200.0 + f2.sin() * 20.0 * angle.sin(),
        ];
        let dx = s1 * f1.cos() * angle.cos() - w * f1.sin() * angle.sin();
        let dz = s2 * f2.cos() * angle.sin() + w * f2.sin() * angle.cos();
        let yaw = dz.atan2(dx) - FRAC_PI_2;
        (position, -yaw)
    }

    #[test]
    fn a_bird_flies_its_figure_and_turns_along_it() {
        let mut flight = bird();
        let rates = flight.rates;
        for (step, dt) in [(1, 1.0), (2, 2.5), (3, 0.5)] {
            let pose = flight.tick(dt, || 0);
            let (position, rotation) = expected_pose(&flight, flight.angle, flight.phases);
            assert!(
                pose.position.iter().zip(position).all(|(a, b)| near(*a, b)),
                "step {step}: {pose:?}"
            );
            assert!(
                near(pose.rotation_y, rotation),
                "step {step}: {} vs {rotation}",
                pose.rotation_y
            );
            assert!(!pose.call);
        }
        assert!(near(flight.angle, 0.7 * 4.0));
        assert!(flight.phases.iter().zip(rates).all(|(p, r)| near(*p, r * 4.0)));
        // Each wraps by 2π once past it: the angle after 10 s more is 0.7 × 14 - 2π × 1, its first wrap taken at once.
        flight.tick(10.0, || 0);
        assert!(near(flight.angle, 0.7 * 14.0 - TAU), "{}", flight.angle);
        assert!(near(flight.phases[2], 0.35 * 14.0), "{}", flight.phases[2]);
        // A bad step changes nothing.
        let before = flight;
        for dt in [-1.0, f64::NAN, f64::INFINITY] {
            let pose = flight.tick(dt, || 0);
            assert_eq!(flight, before);
            assert!(!pose.call);
        }
    }

    /// The first call after more than 30 s, then the timer restarts at -(rand mod 20).
    #[test]
    fn a_bird_calls_after_thirty_seconds() {
        let mut flight = bird();
        let calls: Vec<bool> = (0..9).map(|_| flight.tick(10.0, || 0xffff).call).collect();
        // 10, 20, 30 (not past 30), 40: a call; then -7, 3, 13, 23, 33: a call.
        assert_eq!(
            calls,
            [false, false, false, true, false, false, false, true, false]
        );
        assert_eq!(flight.sound_timer, -7.0 + 10.0);
    }
}
