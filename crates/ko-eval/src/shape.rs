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
