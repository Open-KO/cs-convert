//! Reference evaluation of the stock row-vector transforms in 51a §0.2 and §5.

pub type Matrix = [[f64; 4]; 4];

#[derive(Clone, Copy)]
pub struct Track<'a, const N: usize> {
    pub keys: &'a [[f32; N]],
    pub keys_per_second: f32,
}

impl<const N: usize> Track<'_, N> {
    fn length(self) -> f64 {
        self.keys.len() as f64 * f64::from(self.keys_per_second) / 30.0
    }

    fn sample(
        self,
        frame: f64,
        interpolate: impl Fn([f64; N], [f64; N], f64) -> [f64; N],
    ) -> Option<[f64; N]> {
        let step = 30.0 / f64::from(self.keys_per_second);
        let index = (frame / step).floor();
        if !(0.0..=self.keys.len() as f64).contains(&index) {
            return None;
        }
        let index = index as usize;
        let last = self.keys.last()?;
        let left = self.keys.get(index).unwrap_or(last).map(f64::from);
        let t = (frame - index as f64 * step) / step;
        if t == 0.0 || index == self.keys.len() {
            return Some(left);
        }
        let right = self.keys.get(index + 1).unwrap_or(last).map(f64::from);
        Some(interpolate(left, right, t))
    }
}

pub struct Transform<'a> {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub position_track: Option<Track<'a, 3>>,
    pub rotation_track: Option<Track<'a, 4>>,
    pub scale_track: Option<Track<'a, 3>>,
}

pub struct Part {
    pub pivot: [f32; 3],
    pub face_camera_y: bool,
    /// Current factor supplied by the caller for a frame that rebuilt the sway matrix.
    pub sway: Option<f64>,
}

impl Transform<'_> {
    /// Evaluate a self-playing shape at a frame on the 30 fps clock. A short track
    /// holds its last value after it stops advancing within a longer loop.
    pub fn part_matrices(&self, frame: f64, camera: [f32; 3], parts: &[Part]) -> Vec<Matrix> {
        let length = self
            .position_track
            .map_or(0.0, Track::length)
            .max(self.rotation_track.map_or(0.0, Track::length))
            .max(self.scale_track.map_or(0.0, Track::length));
        let frame = if length > 0.0 {
            frame.rem_euclid(length)
        } else {
            frame
        };
        let position = self
            .position_track
            .and_then(|track| hold_sample(track, frame, lerp))
            .unwrap_or(self.position.map(f64::from));
        let rotation = self
            .rotation_track
            .and_then(|track| hold_sample(track, frame, slerp))
            .unwrap_or(self.rotation.map(f64::from));
        let scale = self
            .scale_track
            .and_then(|track| hold_sample(track, frame, lerp))
            .unwrap_or(self.scale.map(f64::from));
        let mut root = if rotation[3] == 0.0 {
            rotation_matrix([0.0, 0.0, 0.0, 1.0])
        } else {
            rotation_matrix(rotation)
        };
        for (row, scale) in root.iter_mut().zip(scale) {
            *row = row.map(|value| value * scale);
        }
        root[3] = [position[0], position[1], position[2], 1.0];
        parts
            .iter()
            .map(|part| part_matrix(root, rotation, camera, part))
            .collect()
    }
}

fn hold_sample<const N: usize>(
    track: Track<'_, N>,
    frame: f64,
    interpolate: impl Fn([f64; N], [f64; N], f64) -> [f64; N],
) -> Option<[f64; N]> {
    let end = track.keys.len() as f64 * 30.0 / f64::from(track.keys_per_second);
    track.sample(frame.min(end), interpolate)
}

fn lerp<const N: usize>(a: [f64; N], b: [f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn slerp(a: [f64; 4], mut b: [f64; 4], t: f64) -> [f64; 4] {
    let mut dot: f64 = a.into_iter().zip(b).map(|(a, b)| a * b).sum();
    if dot < 0.0 {
        b = b.map(|value| -value);
        dot = -dot;
    }
    if dot >= 1.0 - f64::from(f32::EPSILON) {
        return lerp(a, b, t);
    }
    let angle = dot.acos();
    let inv_sine = angle.sin().recip();
    let left = ((1.0 - t) * angle).sin() * inv_sine;
    let right = (t * angle).sin() * inv_sine;
    std::array::from_fn(|i| left * a[i] + right * b[i])
}

fn rotation_matrix([x, y, z, w]: [f64; 4]) -> Matrix {
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            0.0,
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            0.0,
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
        ],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn axis_rotation(axis: usize, angle: f64) -> Matrix {
    let half = angle * 0.5;
    let mut q = [0.0, 0.0, 0.0, half.cos()];
    q[axis] = half.sin();
    rotation_matrix(q)
}

fn multiply(left: Matrix, right: Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| left[r][k] * right[k][c]).sum()))
}

fn part_matrix(root: Matrix, rotation: [f64; 4], camera: [f32; 3], part: &Part) -> Matrix {
    let [x, y, z] = part.pivot.map(f64::from);
    let pivot = std::array::from_fn(|i| x * root[0][i] + y * root[1][i] + z * root[2][i] + root[3][i]);
    let mut result = root;
    if part.face_camera_y {
        let [cx, _, cz] = camera.map(f64::from);
        let (dx, dz) = (cx - pivot[0], cz - pivot[2]);
        let yaw = if dx == 0.0 && dz == 0.0 {
            0.0
        } else {
            (-dx).atan2(-dz)
        };
        let [x, y, z, w] = rotation;
        let undo = rotation_matrix([-x, -y, -z, w]);
        result = multiply(multiply(axis_rotation(1, yaw), undo), root);
    }
    if let Some(factor) = part.sway {
        let x = axis_rotation(0, 0.05 * factor);
        let y = axis_rotation(1, 0.02 * factor);
        let z = axis_rotation(2, 0.05 * factor);
        result = multiply(multiply(multiply(x, y), z), root);
    }
    result[3] = pivot;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

    fn close(a: Matrix, b: Matrix) -> bool {
        a.iter()
            .flatten()
            .zip(b.iter().flatten())
            .all(|(x, y)| (x - y).abs() < 1e-5)
    }

    fn assert_close(a: Matrix, b: Matrix) {
        assert!(close(a, b), "\n{a:?}\n!=\n{b:?}");
    }

    fn mul(a: Matrix, b: Matrix) -> Matrix {
        let mut out = [[0.0; 4]; 4];
        for r in 0..4 {
            for c in 0..4 {
                for k in 0..4 {
                    out[r][c] += a[r][k] * b[k][c];
                }
            }
        }
        out
    }

    /// Row-vector rotations (p' = p · M) in a left-handed frame, as 51a 0 describes.
    fn rot_x(t: f64) -> Matrix {
        let (s, c) = t.sin_cos();
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, c, s, 0.0],
            [0.0, -s, c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    fn rot_y(t: f64) -> Matrix {
        let (s, c) = t.sin_cos();
        [
            [c, 0.0, -s, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [s, 0.0, c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    fn rot_z(t: f64) -> Matrix {
        let (s, c) = t.sin_cos();
        [
            [c, s, 0.0, 0.0],
            [-s, c, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    fn scaling([x, y, z]: [f64; 3]) -> Matrix {
        [
            [x, 0.0, 0.0, 0.0],
            [0.0, y, 0.0, 0.0],
            [0.0, 0.0, z, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    fn moved(mut m: Matrix, [x, y, z]: [f64; 3]) -> Matrix {
        m[3] = [x, y, z, 1.0];
        m
    }

    fn quat(axis: [f32; 3], angle: f32) -> [f32; 4] {
        let (s, c) = (angle * 0.5).sin_cos();
        [axis[0] * s, axis[1] * s, axis[2] * s, c]
    }

    fn fixed(rotation: [f32; 4]) -> Transform<'static> {
        Transform {
            position: [5.0, 6.0, 7.0],
            rotation,
            scale: [2.0, 3.0, 4.0],
            position_track: None,
            rotation_track: None,
            scale_track: None,
        }
    }

    fn part(pivot: [f32; 3]) -> Part {
        Part {
            pivot,
            face_camera_y: false,
            sway: None,
        }
    }

    fn one(transform: &Transform, frame: f64) -> Matrix {
        transform.part_matrices(frame, [0.0; 3], &[part([0.0; 3])])[0]
    }

    /// 51a 0.2: Scale · Rotation with the translation row set to the position.
    #[test]
    fn builds_scale_then_rotation_then_position() {
        for (axis, rot) in [
            ([1.0, 0.0, 0.0], rot_x as fn(f64) -> Matrix),
            ([0.0, 1.0, 0.0], rot_y),
            ([0.0, 0.0, 1.0], rot_z),
        ] {
            let shape = fixed(quat(axis, 0.3));
            assert_close(
                one(&shape, 0.0),
                moved(
                    mul(scaling([2.0, 3.0, 4.0]), rot(f64::from(0.3f32))),
                    [5.0, 6.0, 7.0],
                ),
            );
        }
        // A quaternion with w exactly 0 is skipped: no 180 degree turn, only the scale.
        assert_close(
            one(&fixed([0.0, 1.0, 0.0, 0.0]), 0.0),
            moved(scaling([2.0, 3.0, 4.0]), [5.0, 6.0, 7.0]),
        );
        // Without tracks the frame changes nothing.
        let shape = fixed(quat([0.0, 1.0, 0.0], 0.3));
        assert_eq!(one(&shape, 0.0), one(&shape, 17.5));
    }

    /// 51a 5.4: a part's matrix is Translation(pivot) · S, so its translation is the pivot through S.
    #[test]
    fn places_each_part_at_its_pivot() {
        let shape = fixed(quat([0.0, 1.0, 0.0], 0.3));
        let parts = [part([0.0; 3]), part([1.0, 2.0, 3.0])];
        let matrices = shape.part_matrices(0.0, [0.0; 3], &parts);
        assert_eq!(matrices.len(), 2);
        let s = mul(scaling([2.0, 3.0, 4.0]), rot_y(f64::from(0.3f32)));
        let pivot = std::array::from_fn::<f64, 3, _>(|i| {
            1.0 * s[0][i] + 2.0 * s[1][i] + 3.0 * s[2][i] + [5.0, 6.0, 7.0][i]
        });
        assert_close(matrices[1], moved(s, pivot));
        assert_eq!(matrices[1][..3], matrices[0][..3]);
    }

    fn positions(transform: &Transform, frames: &[f64]) -> Vec<f64> {
        frames.iter().map(|&f| one(transform, f)[3][0]).collect()
    }

    fn assert_near(a: &[f64], b: &[f64]) {
        assert!(
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6),
            "{a:?} != {b:?}"
        );
    }

    /// 51a 0.2's sampling: linear between keys, key `index` itself at t = 0, the last key standing in after it, and
    /// a wrap at the whole length.
    #[test]
    fn samples_a_position_track() {
        let keys = [[0.0, 0.0, 0.0], [30.0, 1.0, 2.0], [60.0, 0.0, 0.0]];
        let mut shape = fixed([0.0, 0.0, 0.0, 1.0]);
        shape.position_track = Some(Track {
            keys: &keys,
            keys_per_second: 30.0,
        });
        assert_near(
            &positions(&shape, &[0.0, 0.5, 1.0, 1.25, 2.0, 2.5, 3.0, 3.25, -0.5, 7.5]),
            &[0.0, 15.0, 30.0, 37.5, 60.0, 60.0, 0.0, 7.5, 60.0, 45.0],
        );
        assert!((one(&shape, 0.5)[3][1] - 0.5).abs() < 1e-9 && (one(&shape, 1.5)[3][2] - 1.0).abs() < 1e-9);
        // At 60 keys a second a key lasts half a frame: the track runs 1.5 frames, then holds its last key, within a
        // whole length of 3 × 60 / 30 = 6 frames.
        shape.position_track = Some(Track {
            keys: &[[0.0; 3], [10.0, 0.0, 0.0], [20.0, 0.0, 0.0]],
            keys_per_second: 60.0,
        });
        assert_near(
            &positions(&shape, &[0.25, 0.5, 0.75, 1.25, 1.5, 4.0, 6.5]),
            &[5.0, 10.0, 15.0, 20.0, 20.0, 20.0, 10.0],
        );
        // At 15 a key lasts two frames, and the whole length is 1.5 frames.
        shape.position_track = Some(Track {
            keys: &[[0.0; 3], [10.0, 0.0, 0.0], [20.0, 0.0, 0.0]],
            keys_per_second: 15.0,
        });
        assert_near(&positions(&shape, &[0.5, 1.0, 1.75]), &[2.5, 5.0, 1.25]);
        // An empty track leaves the fixed value.
        shape.position_track = Some(Track {
            keys: &[],
            keys_per_second: 30.0,
        });
        assert_near(&positions(&shape, &[0.0, 2.5]), &[5.0, 5.0]);
    }

    /// The whole length is the longest track's; a shorter one holds its last key until the loop wraps.
    #[test]
    fn a_short_track_holds_within_the_longest_loop() {
        let short = [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0]];
        let long = [
            [1.0; 3],
            [1.0; 3],
            [1.0; 3],
            [2.0, 1.0, 1.0],
            [3.0, 1.0, 1.0],
            [4.0, 1.0, 1.0],
        ];
        let mut shape = fixed([0.0, 0.0, 0.0, 1.0]);
        shape.position_track = Some(Track {
            keys: &short,
            keys_per_second: 30.0,
        });
        shape.scale_track = Some(Track {
            keys: &long,
            keys_per_second: 30.0,
        });
        let at = |frame: f64| one(&shape, frame);
        assert_eq!(at(0.5)[3][0], 1.5);
        assert_eq!(at(1.5)[3][0], 3.0);
        assert_eq!(at(4.0)[3][0], 3.0);
        assert_eq!(at(6.5)[3][0], 1.5);
        assert!((at(3.5)[0][0] - 2.5).abs() < 1e-9);
        assert!((at(5.5)[0][0] - 4.0).abs() < 1e-9);
        assert_eq!(at(6.0)[0][0], 1.0);
        // The same with the long track as the position and the short as the scale.
        let mut shape = fixed([0.0, 0.0, 0.0, 1.0]);
        shape.position_track = Some(Track {
            keys: &long,
            keys_per_second: 30.0,
        });
        shape.scale_track = Some(Track {
            keys: &short,
            keys_per_second: 30.0,
        });
        assert_eq!(one(&shape, 4.0)[0][0], 3.0);
        assert!((one(&shape, 5.5)[3][0] - 4.0).abs() < 1e-9);
        let mut shape = fixed([0.0, 0.0, 0.0, 1.0]);
        shape.rotation_track = Some(Track {
            keys: &[[0.0, 0.0, 0.0, 1.0]; 6],
            keys_per_second: 30.0,
        });
        shape.position_track = Some(Track {
            keys: &short,
            keys_per_second: 30.0,
        });
        assert_eq!(one(&shape, 4.0)[3][0], 3.0);
        assert_eq!(one(&shape, 6.5)[3][0], 1.5);
    }

    /// Spherical interpolation, the short way round, and the w = 0 skip for a sampled key too.
    #[test]
    fn samples_a_rotation_track() {
        let quarter = quat([0.0, 1.0, 0.0], FRAC_PI_2 as f32);
        let keys = [[0.0, 0.0, 0.0, 1.0], quarter];
        let mut shape = fixed([0.0, 0.0, 0.0, 1.0]);
        shape.scale = [1.0; 3];
        shape.rotation_track = Some(Track {
            keys: &keys,
            keys_per_second: 30.0,
        });
        for (frame, angle) in [
            (0.0, 0.0),
            (0.25, FRAC_PI_2 / 4.0),
            (0.5, FRAC_PI_4),
            (1.0, FRAC_PI_2),
            (1.5, FRAC_PI_2),
        ] {
            assert_close(one(&shape, frame), moved(rot_y(angle), [5.0, 6.0, 7.0]));
        }
        // The same turn stored with the opposite sign.
        let flipped = [[0.0, 0.0, 0.0, 1.0], quarter.map(|v| -v)];
        shape.rotation_track = Some(Track {
            keys: &flipped,
            keys_per_second: 30.0,
        });
        assert_close(one(&shape, 0.25), moved(rot_y(FRAC_PI_2 / 4.0), [5.0, 6.0, 7.0]));
        // Nearly equal keys fall back to a straight blend: still the turn between them.
        let tiny = quat([0.0, 1.0, 0.0], 1e-4);
        let near_keys = [[0.0, 0.0, 0.0, 1.0], tiny];
        shape.rotation_track = Some(Track {
            keys: &near_keys,
            keys_per_second: 30.0,
        });
        assert_close(one(&shape, 0.5), moved(rot_y(0.5e-4), [5.0, 6.0, 7.0]));
        // Two keys of a half turn: slerp at a third of the way is 60 degrees, not a blend's 45-ish.
        let half = [
            [0.0, 0.0, 0.0, 1.0],
            quat([0.0, 0.0, 1.0], 2.0 * std::f32::consts::FRAC_PI_3),
        ];
        shape.rotation_track = Some(Track {
            keys: &half,
            keys_per_second: 30.0,
        });
        assert_close(
            one(&shape, 0.5),
            moved(rot_z(std::f64::consts::FRAC_PI_3), [5.0, 6.0, 7.0]),
        );
        assert_close(
            one(&shape, 0.25),
            moved(rot_z(std::f64::consts::FRAC_PI_6), [5.0, 6.0, 7.0]),
        );
        let skip = [[0.0, 1.0, 0.0, 0.0]];
        shape.rotation_track = Some(Track {
            keys: &skip,
            keys_per_second: 30.0,
        });
        assert_close(one(&shape, 0.0), moved(rot_y(0.0), [5.0, 6.0, 7.0]));
    }

    /// 51a 5.5 flag 0x8, with the yaw from its own formula: -atan(dz/dx) - pi/2 when dx > 0, else + pi/2.
    #[test]
    fn a_part_faces_the_camera_about_y() {
        let turn = 0.3f32;
        let mut shape = fixed(quat([0.0, 1.0, 0.0], turn));
        shape.position = [10.0, 0.0, 10.0];
        let facing = Part {
            pivot: [1.0, 0.0, 0.0],
            face_camera_y: true,
            sway: None,
        };
        let s = moved(
            mul(scaling([2.0, 3.0, 4.0]), rot_y(f64::from(turn))),
            [10.0, 0.0, 10.0],
        );
        // Pivot (1, 0, 0) through S.
        let pivot = [s[0][0] + 10.0, s[0][1], s[0][2] + 10.0];
        for camera in [
            [30.0, 5.0, 10.0],
            [-30.0, 5.0, 10.0],
            [25.0, 0.0, 25.0],
            [25.0, 0.0, -5.0],
            [-5.0, 0.0, 25.0],
            [-5.0, 0.0, -5.0],
            [12.0, 0.0, 40.0],
        ] {
            let (dx, dz) = (camera[0] - pivot[0], camera[2] - pivot[2]);
            let yaw = if dx > 0.0 {
                -(dz / dx).atan() - FRAC_PI_2
            } else {
                -(dz / dx).atan() + FRAC_PI_2
            };
            let expected = moved(mul(mul(rot_y(yaw), rot_y(-f64::from(turn))), s), pivot);
            let got =
                shape.part_matrices(0.0, camera.map(|v: f64| v as f32), std::slice::from_ref(&facing))[0];
            assert_close(got, expected);
        }
        // Q-2251: straight along z (d.x = 0) the yaw is atan2's limit, half a turn toward +z and none toward -z.
        let on_axis = Part {
            pivot: [0.0; 3],
            ..facing
        };
        for (camera, yaw) in [
            ([10.0, 0.0, 30.0], std::f64::consts::PI),
            ([10.0, 0.0, -5.0], 0.0),
        ] {
            let got = shape.part_matrices(0.0, camera, std::slice::from_ref(&on_axis))[0];
            assert_close(
                got,
                moved(
                    mul(mul(rot_y(yaw), rot_y(-f64::from(turn))), s),
                    [10.0, 0.0, 10.0],
                ),
            );
        }
        // A camera straight above the pivot leaves no yaw. (A pivot at the shape's origin is exact in f32.)
        let centred = Part {
            pivot: [0.0; 3],
            ..facing
        };
        let got = shape.part_matrices(0.0, [10.0, 50.0, 10.0], std::slice::from_ref(&centred))[0];
        assert_close(got, moved(mul(rot_y(-f64::from(turn)), s), [10.0, 0.0, 10.0]));
    }

    /// 51a 5.5 flag 0x20: Rotation(0.05, 0.02, 0.05 radians × factor) about x, then y, then z, times S, at the pivot.
    #[test]
    fn a_swaying_part_turns_by_its_factor() {
        let mut shape = fixed(quat([1.0, 0.0, 0.0], 0.4));
        shape.scale = [1.0, 2.0, 3.0];
        let s = moved(
            mul(scaling([1.0, 2.0, 3.0]), rot_x(f64::from(0.4f32))),
            [5.0, 6.0, 7.0],
        );
        let pivot = std::array::from_fn::<f64, 3, _>(|i| 2.0 * s[1][i] + s[3][i]);
        for factor in [0.0, 0.5, 0.99] {
            for face_camera_y in [false, true] {
                let swaying = Part {
                    pivot: [0.0, 2.0, 0.0],
                    face_camera_y,
                    sway: Some(factor),
                };
                let expected = moved(
                    mul(
                        mul(
                            mul(rot_x(0.05 * factor), rot_y(0.02 * factor)),
                            rot_z(0.05 * factor),
                        ),
                        s,
                    ),
                    pivot,
                );
                let got = shape.part_matrices(0.0, [40.0, 0.0, 3.0], std::slice::from_ref(&swaying))[0];
                assert_close(got, expected);
            }
        }
    }

    /// The undo is the shape's own rotation reversed about its axis, for any axis.
    #[test]
    fn facing_the_camera_undoes_a_tilted_shape_s_rotation() {
        for (axis, rot) in [
            ([1.0, 0.0, 0.0], rot_x as fn(f64) -> Matrix),
            ([0.0, 0.0, 1.0], rot_z),
        ] {
            let mut shape = fixed(quat(axis, 0.4));
            shape.position = [10.0, 0.0, 10.0];
            let facing = Part {
                pivot: [0.0; 3],
                face_camera_y: true,
                sway: None,
            };
            let turn = f64::from(0.4f32);
            let s = moved(mul(scaling([2.0, 3.0, 4.0]), rot(turn)), [10.0, 0.0, 10.0]);
            // The camera at +x: d = (20, 0, 0), so the yaw is -pi/2.
            let got = shape.part_matrices(0.0, [30.0, 0.0, 10.0], std::slice::from_ref(&facing))[0];
            assert_close(
                got,
                moved(mul(mul(rot_y(-FRAC_PI_2), rot(-turn)), s), [10.0, 0.0, 10.0]),
            );
        }
    }
}
