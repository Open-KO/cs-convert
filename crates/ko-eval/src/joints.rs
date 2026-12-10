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
