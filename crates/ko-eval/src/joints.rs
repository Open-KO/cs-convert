//! Reference joint posing and key sampling in the stock row-vector coordinates (51b §0.1, §2.3 and §7.2).

pub type Matrix = [[f32; 4]; 4];

const FRAMES_PER_SECOND: f32 = 30.0;
const IDENTITY_ROTATION: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

#[derive(Clone, Copy, Debug)]
pub struct Keys<'a, const N: usize> {
    pub rate: f32,
    pub values: &'a [[f32; N]],
}

#[derive(Clone, Copy, Debug)]
pub struct Joint<'a> {
    pub parent: Option<usize>,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub position_keys: Option<Keys<'a, 3>>,
    pub rotation_keys: Option<Keys<'a, 4>>,
    pub scale_keys: Option<Keys<'a, 3>>,
    pub orientation_keys: Option<Keys<'a, 4>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointPose {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub orientation: [f32; 4],
}

/// Retains the joints' component values across frames, including when a track stops yielding samples.
pub struct Pose<'a> {
    joints: &'a [Joint<'a>],
    local: Vec<JointPose>,
}

impl<'a> Pose<'a> {
    pub fn new(joints: &'a [Joint<'a>]) -> Self {
        let local = joints
            .iter()
            .map(|joint| JointPose {
                position: joint.position,
                rotation: joint.rotation,
                scale: joint.scale,
                orientation: IDENTITY_ROTATION,
            })
            .collect();
        Self { joints, local }
    }

    pub fn local(&self) -> &[JointPose] {
        &self.local
    }

    pub fn sample(&mut self, frame: f32) {
        self.update(frame, None);
    }

    /// Samples the controller's frozen target and source frames. Weight is elapsed / blend time.
    pub fn blend(&mut self, target: f32, source: f32, weight: f32) {
        self.update(target, Some((source, 1.0 - weight)));
    }

    pub fn matrices(&self) -> Option<Vec<Matrix>> {
        self.world_matrices(false)
    }

    fn update(&mut self, frame: f32, blend: Option<(f32, f32)>) {
        for (joint, pose) in self.joints.iter().zip(&mut self.local) {
            update_component(&mut pose.position, joint.position_keys, frame, blend, lerp);
            update_component(&mut pose.rotation, joint.rotation_keys, frame, blend, slerp);
            update_component(&mut pose.scale, joint.scale_keys, frame, blend, lerp);
            update_component(&mut pose.orientation, joint.orientation_keys, frame, blend, slerp);
        }
    }

    fn world_matrices(&self, bind: bool) -> Option<Vec<Matrix>> {
        let mut matrices = Vec::with_capacity(self.local.len());
        for (joint, pose) in self.joints.iter().zip(&self.local) {
            let rotation = rotation_matrix(pose.rotation);
            let mut local = if joint.orientation_keys.is_some() {
                multiply(&rotation, &rotation_matrix(pose.orientation))
            } else {
                rotation
            };
            if (bind || joint.parent.is_none()) && pose.scale != [1.0; 3] {
                for row in &mut local[..3] {
                    for (value, scale) in row.iter_mut().zip(pose.scale) {
                        *value *= scale;
                    }
                }
            }
            local[3][..3].copy_from_slice(&pose.position);
            if let Some(parent) = joint.parent {
                local = multiply(&local, matrices.get(parent)?);
            }
            matrices.push(local);
        }
        Some(matrices)
    }
}

/// Bind posing uses frame-zero samples and includes the scale of all joints.
pub fn bind_matrices(joints: &[Joint<'_>]) -> Option<Vec<Matrix>> {
    let mut pose = Pose::new(joints);
    pose.sample(0.0);
    pose.world_matrices(true)
}

fn update_component<const N: usize>(
    current: &mut [f32; N],
    keys: Option<Keys<'_, N>>,
    frame: f32,
    blend: Option<(f32, f32)>,
    interpolate: fn([f32; N], [f32; N], f32) -> [f32; N],
) {
    let Some(keys) = keys else { return };
    if let Some(target) = sample(keys, frame, interpolate) {
        match blend {
            None => *current = target,
            Some((source_frame, source_weight)) => {
                if let Some(source) = sample(keys, source_frame, interpolate) {
                    *current = interpolate(target, source, source_weight);
                }
            }
        }
    }
}

pub fn sample_vectors(keys: Keys<'_, 3>, frame: f32) -> Option<[f32; 3]> {
    sample(keys, frame, lerp)
}

pub fn sample_quaternions(keys: Keys<'_, 4>, frame: f32) -> Option<[f32; 4]> {
    sample(keys, frame, slerp)
}

fn sample<const N: usize>(
    keys: Keys<'_, N>,
    frame: f32,
    interpolate: fn([f32; N], [f32; N], f32) -> [f32; N],
) -> Option<[f32; N]> {
    if !frame.is_finite() || !keys.rate.is_finite() || keys.rate <= 0.0 {
        return None;
    }
    let clock = FRAMES_PER_SECOND;
    let index = (frame * keys.rate / clock).trunc();
    let count = keys.values.len();
    if index < 0.0 || index > count as f32 {
        return None;
    }
    let index = index as usize;
    let last = *keys.values.last()?;
    if index == count {
        return Some(last);
    }
    let a = *keys.values.get(index)?;
    let b = keys.values.get(index + 1).copied().unwrap_or(last);
    let interval = clock / keys.rate;
    let t = (frame - index as f32 * interval) / interval;
    Some(if t == 0.0 { a } else { interpolate(a, b, t) })
}

fn lerp<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|i| (1.0 - t) * a[i] + t * b[i])
}

pub fn slerp(a: [f32; 4], mut b: [f32; 4], t: f32) -> [f32; 4] {
    let mut dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
    if dot < 0.0 {
        b = b.map(|v| -v);
        dot = -dot;
    }
    // 51b §11 leaves the near-parallel threshold open.
    if dot > 0.9995 {
        return lerp(a, b, t);
    }
    let angle = dot.acos();
    let denominator = angle.sin();
    let a_weight = ((1.0 - t) * angle).sin() / denominator;
    let b_weight = (t * angle).sin() / denominator;
    std::array::from_fn(|i| a_weight * a[i] + b_weight * b[i])
}

fn rotation_matrix([x, y, z, w]: [f32; 4]) -> Matrix {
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

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|row| std::array::from_fn(|column| (0..4).map(|k| a[row][k] * b[k][column]).sum()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

    fn near<const N: usize>(a: [f32; N], b: [f32; N]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    fn assert_matrix(a: &Matrix, b: &Matrix) {
        assert!(a.iter().zip(b).all(|(x, y)| near(*x, *y)), "\n{a:?}\n!=\n{b:?}");
    }

    fn mul(a: &Matrix, b: &Matrix) -> Matrix {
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

    /// Row-vector rotations in a left-handed frame (51b 0).
    fn rot_x(t: f32) -> Matrix {
        let (s, c) = t.sin_cos();
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, c, s, 0.0],
            [0.0, -s, c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    fn rot_y(t: f32) -> Matrix {
        let (s, c) = t.sin_cos();
        [
            [c, 0.0, -s, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [s, 0.0, c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    fn scaling([x, y, z]: [f32; 3]) -> Matrix {
        [
            [x, 0.0, 0.0, 0.0],
            [0.0, y, 0.0, 0.0],
            [0.0, 0.0, z, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    fn at(mut m: Matrix, [x, y, z]: [f32; 3]) -> Matrix {
        m[3] = [x, y, z, 1.0];
        m
    }

    fn quat(axis: [f32; 3], angle: f32) -> [f32; 4] {
        let (s, c) = (angle * 0.5).sin_cos();
        [axis[0] * s, axis[1] * s, axis[2] * s, c]
    }

    const STEPS: [[f32; 3]; 3] = [[0.0, 1.0, 2.0], [10.0, 1.0, 2.0], [20.0, 1.0, 2.0]];

    fn x_at(rate: f32, frame: f32) -> Option<f32> {
        sample_vectors(Keys { rate, values: &STEPS }, frame).map(|v| v[0])
    }

    /// 51b 0.1: i = trunc(f × rate / 30); none below 0 or past the count; the last key at the count; linear between,
    /// with a copy of the last key after it.
    #[test]
    fn samples_a_vector_track() {
        let frames = [
            0.0, 0.5, 1.0, 1.25, 2.0, 2.5, 3.0, 3.5, 3.99, 4.0, 10.0, -0.5, -0.99, -1.0, -1.5,
        ];
        let expected = [
            Some(0.0),
            Some(5.0),
            Some(10.0),
            Some(12.5),
            Some(20.0),
            Some(20.0),
            Some(20.0),
            Some(20.0),
            Some(20.0),
            None,
            None,
            Some(-5.0),
            Some(-9.9),
            None,
            None,
        ];
        for (frame, expected) in frames.into_iter().zip(expected) {
            let got = x_at(30.0, frame);
            assert!(
                got.zip(expected).is_some_and(|(a, b)| (a - b).abs() < 1e-4)
                    || (got.is_none() && expected.is_none()),
                "frame {frame}: {got:?}, not {expected:?}"
            );
        }
        // At 15 keys a second a key lasts two frames.
        assert_eq!(x_at(15.0, 1.0), Some(5.0));
        assert_eq!(x_at(15.0, 2.0), Some(10.0));
        assert_eq!(x_at(15.0, 3.0), Some(15.0));
        assert_eq!(x_at(15.0, 7.0), Some(20.0));
        assert_eq!(x_at(15.0, 8.0), None);
        assert_eq!(
            sample_vectors(
                Keys {
                    rate: 30.0,
                    values: &STEPS
                },
                0.5
            ),
            Some([5.0, 1.0, 2.0])
        );
        for rate in [0.0, -30.0, f32::NAN, f32::INFINITY] {
            assert_eq!(x_at(rate, 1.0), None, "rate {rate}");
        }
        for frame in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(x_at(30.0, frame), None, "frame {frame}");
        }
        assert_eq!(
            sample_vectors(
                Keys {
                    rate: 30.0,
                    values: &[]
                },
                0.0
            ),
            None
        );
        assert_eq!(
            sample_vectors(
                Keys {
                    rate: 30.0,
                    values: &[[4.0, 5.0, 6.0]]
                },
                1.5
            ),
            Some([4.0, 5.0, 6.0])
        );
    }

    #[test]
    fn samples_a_quaternion_track_along_the_shorter_arc() {
        let quarter = quat([0.0, 1.0, 0.0], FRAC_PI_2);
        let keys = [IDENTITY_ROTATION, quarter];
        let half_way = sample_quaternions(
            Keys {
                rate: 30.0,
                values: &keys,
            },
            0.5,
        )
        .unwrap();
        assert!(near(half_way, quat([0.0, 1.0, 0.0], FRAC_PI_4)), "{half_way:?}");
        let quarter_way = sample_quaternions(
            Keys {
                rate: 30.0,
                values: &keys,
            },
            0.25,
        )
        .unwrap();
        assert!(
            near(quarter_way, quat([0.0, 1.0, 0.0], FRAC_PI_4 / 2.0)),
            "{quarter_way:?}"
        );
        let flipped = [IDENTITY_ROTATION, quarter.map(|v| -v)];
        let short = sample_quaternions(
            Keys {
                rate: 30.0,
                values: &flipped,
            },
            0.5,
        )
        .unwrap();
        assert!(near(short, quat([0.0, 1.0, 0.0], FRAC_PI_4)), "{short:?}");
        assert_eq!(
            sample_quaternions(
                Keys {
                    rate: 30.0,
                    values: &keys
                },
                1.0
            ),
            Some(quarter)
        );
    }

    /// Past a dot of 0.9995 the blend is plain and not renormalised; below, it stays on the unit sphere.
    #[test]
    fn slerp_blends_nearly_parallel_rotations_plainly() {
        let a = IDENTITY_ROTATION;
        let close = quat([0.0, 1.0, 0.0], 0.06);
        let blend = slerp(a, close, 0.5);
        let plain: [f32; 4] = std::array::from_fn(|i| 0.5 * a[i] + 0.5 * close[i]);
        assert!(near(blend, plain));
        let norm = |q: [f32; 4]| q.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!(norm(blend) < 0.99995, "{}", norm(blend));
        let apart = quat([0.0, 1.0, 0.0], 0.07);
        assert!((norm(slerp(a, apart, 0.5)) - 1.0).abs() < 1e-6);
        assert!(near(slerp(a, apart, 0.5), quat([0.0, 1.0, 0.0], 0.035)));
        assert!(near(slerp(a, apart, 0.25), quat([0.0, 1.0, 0.0], 0.0175)));
        // The plain blend weights each side: a quarter of the way.
        let quarter: [f32; 4] = std::array::from_fn(|i| 0.75 * a[i] + 0.25 * close[i]);
        assert!(near(slerp(a, close, 0.25), quarter));
    }

    fn still(parent: Option<usize>) -> Joint<'static> {
        Joint {
            parent,
            position: [0.0; 3],
            rotation: IDENTITY_ROTATION,
            scale: [1.0; 3],
            position_keys: None,
            rotation_keys: None,
            scale_keys: None,
            orientation_keys: None,
        }
    }

    /// 51b 2.3: sampled values replace the current ones; where a track has no sample the last value stays.
    #[test]
    fn a_pose_keeps_its_last_value_where_a_track_yields_none() {
        let joint = Joint {
            position: [7.0, 8.0, 9.0],
            position_keys: Some(Keys {
                rate: 30.0,
                values: &STEPS,
            }),
            ..still(None)
        };
        let joints = [joint];
        let mut pose = Pose::new(&joints);
        assert_eq!(pose.local()[0].position, [7.0, 8.0, 9.0]);
        assert_eq!(pose.local()[0].orientation, IDENTITY_ROTATION);
        pose.sample(1.5);
        assert_eq!(pose.local()[0].position, [15.0, 1.0, 2.0]);
        pose.sample(10.0);
        assert_eq!(pose.local()[0].position, [15.0, 1.0, 2.0]);
        assert_eq!(pose.local()[0].scale, [1.0; 3]);
        assert_eq!(pose.local()[0].rotation, IDENTITY_ROTATION);
    }

    /// 51b 7.2: position = w·a + (1 − w)·b, rotation from a toward b by 1 − w, each only when both samples exist.
    #[test]
    fn a_blend_weighs_the_target_by_elapsed_over_blend_time() {
        let turns = [
            IDENTITY_ROTATION,
            quat([0.0, 1.0, 0.0], FRAC_PI_2),
            quat([0.0, 1.0, 0.0], FRAC_PI_2),
        ];
        let joint = Joint {
            position_keys: Some(Keys {
                rate: 30.0,
                values: &STEPS,
            }),
            rotation_keys: Some(Keys {
                rate: 30.0,
                values: &turns,
            }),
            scale_keys: Some(Keys {
                rate: 30.0,
                values: &[[1.0; 3], [2.0; 3], [3.0; 3]],
            }),
            orientation_keys: Some(Keys {
                rate: 30.0,
                values: &turns,
            }),
            ..still(None)
        };
        let joints = [joint];
        let mut pose = Pose::new(&joints);
        pose.blend(2.0, 0.0, 0.25);
        let local = pose.local()[0];
        assert!(near(local.position, [5.0, 1.0, 2.0]), "{:?}", local.position);
        assert!(near(local.scale, [1.5; 3]), "{:?}", local.scale);
        let quarter = quat([0.0, 1.0, 0.0], FRAC_PI_2 * 0.25);
        assert!(near(local.rotation, quarter), "{:?}", local.rotation);
        assert!(near(local.orientation, quarter), "{:?}", local.orientation);
        // A missing source sample or target sample leaves every component as it was.
        pose.blend(1.0, 10.0, 0.5);
        assert_eq!(pose.local()[0], local);
        pose.blend(10.0, 1.0, 0.5);
        assert_eq!(pose.local()[0], local);
        pose.blend(1.0, 1.0, 0.0);
        assert!(near(pose.local()[0].position, [10.0, 1.0, 2.0]));
        pose.blend(0.0, 2.0, 1.0);
        assert!(near(pose.local()[0].position, [0.0, 1.0, 2.0]));
    }

    /// 51b 2.3: R(Q), then R(O) with orientation keys; scale on the root only; position; then the parent's matrix.
    #[test]
    fn builds_animated_matrices_down_the_hierarchy() {
        let turn = quat([0.0, 1.0, 0.0], FRAC_PI_2);
        let tilt = quat([1.0, 0.0, 0.0], 0.4);
        let joints = [
            Joint {
                position: [1.0, 2.0, 3.0],
                rotation: turn,
                scale: [2.0, 3.0, 4.0],
                ..still(None)
            },
            Joint {
                position: [0.0, 1.0, 0.0],
                rotation: tilt,
                scale: [5.0; 3],
                ..still(Some(0))
            },
            Joint {
                position: [0.5, 0.0, 0.0],
                rotation: tilt,
                orientation_keys: Some(Keys {
                    rate: 30.0,
                    values: &[[0.0, 0.0, 0.0, 1.0], turn],
                }),
                ..still(Some(1))
            },
        ];
        let mut pose = Pose::new(&joints);
        pose.sample(1.0);
        let m = pose.matrices().unwrap();
        let root = at(mul(&rot_y(FRAC_PI_2), &scaling([2.0, 3.0, 4.0])), [1.0, 2.0, 3.0]);
        assert_matrix(&m[0], &root);
        let child = mul(&at(rot_x(0.4), [0.0, 1.0, 0.0]), &root);
        assert_matrix(&m[1], &child);
        let grandchild = mul(&at(mul(&rot_x(0.4), &rot_y(FRAC_PI_2)), [0.5, 0.0, 0.0]), &child);
        assert_matrix(&m[2], &grandchild);
        // The bind pose: frame 0 (orientation still the identity) and every joint's scale.
        let bind = bind_matrices(&joints).unwrap();
        assert_matrix(&bind[0], &root);
        let child = mul(&at(mul(&rot_x(0.4), &scaling([5.0; 3])), [0.0, 1.0, 0.0]), &root);
        assert_matrix(&bind[1], &child);
        assert_matrix(&bind[2], &mul(&at(rot_x(0.4), [0.5, 0.0, 0.0]), &child));
    }

    #[test]
    fn a_unit_scale_and_a_zero_quaternion_change_nothing() {
        let joints = [Joint {
            position: [1.0, 2.0, 3.0],
            rotation: [0.0; 4],
            ..still(None)
        }];
        let m = Pose::new(&joints).matrices().unwrap();
        assert_matrix(&m[0], &at(scaling([1.0; 3]), [1.0, 2.0, 3.0]));
        // A rotation with no orientation keys ignores the orientation, though a non-root's scale is also ignored.
        let joints = [
            still(None),
            Joint {
                scale: [3.0; 3],
                ..still(Some(0))
            },
        ];
        let m = Pose::new(&joints).matrices().unwrap();
        assert_matrix(&m[1], &scaling([1.0; 3]));
    }

    #[test]
    fn a_parent_must_come_first() {
        assert!(Pose::new(&[still(Some(0))]).matrices().is_none());
        assert!(
            Pose::new(&[still(None), still(Some(2)), still(None)])
                .matrices()
                .is_none()
        );
        assert!(bind_matrices(&[still(None), still(Some(5))]).is_none());
        assert_eq!(bind_matrices(&[still(None), still(Some(0))]).unwrap().len(), 2);
    }

    /// 51b 0's table, without normalising: a third of a turn about (1, 1, 1), a quarter about z, and a quaternion of
    /// length 2.
    #[test]
    fn a_joint_s_rotation_follows_the_table_as_stored() {
        let matrix = |rotation: [f32; 4]| {
            Pose::new(&[Joint {
                rotation,
                ..still(None)
            }])
            .matrices()
            .unwrap()[0]
        };
        assert_matrix(
            &matrix([0.5; 4]),
            &[
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        );
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert_matrix(
            &matrix([0.0, 0.0, h, h]),
            &[
                [0.0, 1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        );
        // (1, 0, 0, 1): 1 - 2(x² + z²) = -1 and 2(yz + xw) = 2 in row 2; row 3 is (0, -2, -1).
        assert_matrix(
            &matrix([1.0, 0.0, 0.0, 1.0]),
            &[
                [1.0, 0.0, 0.0, 0.0],
                [0.0, -1.0, 2.0, 0.0],
                [0.0, -2.0, -1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        );
        // (0, 0, 1, 1): row 1 is (-1, 2, 0), row 2 is (-2, -1, 0).
        assert_matrix(
            &matrix([0.0, 0.0, 1.0, 1.0]),
            &[
                [-1.0, 2.0, 0.0, 0.0],
                [-2.0, -1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        );
        // (1, 1, 1, 0): every term at once.
        assert_matrix(
            &matrix([1.0, 1.0, 1.0, 0.0]),
            &[
                [-3.0, 2.0, 2.0, 0.0],
                [2.0, -3.0, 2.0, 0.0],
                [2.0, 2.0, -3.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        );
    }
}
