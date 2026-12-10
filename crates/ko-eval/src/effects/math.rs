use super::{Basis, Matrix, Vec3};

pub(super) const FORWARD: Vec3 = [0.0, 0.0, 1.0];
pub(super) const UP: Vec3 = [0.0, 1.0, 0.0];
pub(super) const IDENTITY: Basis = [[1.0, 0.0, 0.0], UP, FORWARD];

pub(super) fn add<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| a[i] + b[i])
}

pub(super) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    add(a, scale(b, -1.0))
}

pub(super) fn scale<const N: usize>(v: [f32; N], factor: f32) -> [f32; N] {
    v.map(|x| x * factor)
}

pub(super) fn mul(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] * b[i])
}

pub(super) fn dot(a: Vec3, b: Vec3) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(super) fn cross([x, y, z]: Vec3, [a, b, c]: Vec3) -> Vec3 {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

pub(super) fn length([x, y, z]: Vec3) -> f32 {
    x.hypot(y).hypot(z)
}

pub(super) fn unit(v: Vec3) -> Vec3 {
    if v == [0.0; 3] {
        return v;
    }
    // Rescale first to handle both very small directions and large coordinates.
    let largest = v.into_iter().map(f32::abs).fold(0.0, f32::max);
    let scaled = v.map(|component| component / largest);
    scale(scaled, length(scaled).recip())
}

pub(super) fn direction(v: Vec3, fallback: Vec3) -> Vec3 {
    if v == [0.0; 3] { fallback } else { unit(v) }
}

pub(super) fn horizontal([x, _, z]: Vec3) -> Vec3 {
    [x, 0.0, z]
}

pub(super) fn apply(v: Vec3, basis: Basis) -> Vec3 {
    add(
        add(scale(basis[0], v[0]), scale(basis[1], v[1])),
        scale(basis[2], v[2]),
    )
}

pub(super) fn then(left: Basis, right: Basis) -> Basis {
    left.map(|row| apply(row, right))
}

pub(super) fn matrix(basis: Basis, origin: Vec3) -> Matrix {
    let [a, b, c] = basis.map(|[x, y, z]| [x, y, z, 0.0]);
    let [x, y, z] = origin;
    [a, b, c, [x, y, z, 1.0]]
}

pub(super) fn basis(m: Matrix) -> Basis {
    std::array::from_fn(|i| [m[i][0], m[i][1], m[i][2]])
}

pub(super) fn origin(m: Matrix) -> Vec3 {
    let [x, y, z, _] = m[3];
    [x, y, z]
}

pub(super) fn point(v: Vec3, m: Matrix) -> Vec3 {
    add(apply(v, basis(m)), origin(m))
}

pub(super) fn compose(left: Matrix, right: Matrix) -> Matrix {
    matrix(then(basis(left), basis(right)), point(origin(left), right))
}

fn axis_rotation(axis: Vec3, angle: f32) -> Basis {
    if axis == [0.0; 3] || angle == 0.0 {
        return IDENTITY;
    }
    let (sin, cos) = angle.sin_cos();
    IDENTITY.map(|v| {
        add(
            add(scale(v, cos), scale(cross(axis, v), sin)),
            scale(axis, dot(v, axis) * (1.0 - cos)),
        )
    })
}

/// Axis rotation in the row-vector basis used by the stock transform matrix.
pub(super) fn rotation(axis: Vec3, angle: f32) -> Basis {
    axis_rotation(unit(axis), angle)
}

/// The vector part of a row-form rotation's quaternion, as it is, not normalised (51e §1.9.4, Q-1255):
/// (M23 − M32, M31 − M13, M12 − M21) ÷ 4w with w = √(1 + trace) ÷ 2. Zero when w is not positive.
pub(super) fn quaternion_vector(m: Basis) -> Vec3 {
    let w = (1.0 + m[0][0] + m[1][1] + m[2][2]).sqrt() / 2.0;
    let v = [m[1][2] - m[2][1], m[2][0] - m[0][2], m[0][1] - m[1][0]].map(|v| v / (4.0 * w));
    if v.iter().all(|v| v.is_finite()) {
        v
    } else {
        [0.0; 3]
    }
}

pub(super) fn euler([x, y, z]: Vec3) -> Basis {
    then(
        then(rotation(IDENTITY[0], x), rotation(UP, y)),
        rotation(FORWARD, z),
    )
}

pub(super) fn quaternion(q: [f32; 4]) -> [[f64; 3]; 3] {
    let [x, y, z, w] = q.map(f64::from);
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

/// Turn(+z → v) of 51e §0 and what it does when the rotation axis is exactly zero.
#[derive(Clone, Copy)]
pub(super) enum Turn {
    /// 51e §0: the axis as computed; a zero axis with a non-zero angle negates.
    Exact,
    /// 51e §0 with the axis truncated to four decimals and the same negation rule. No part uses it: it is
    /// the reference for MAP-151's statement that the truncation and the negation commute with the mirror.
    Quantized,
    /// 51e §1.9.5 billboard offsets and §1.9.6 mesh parts (Q-1249): the axis truncated to four decimals, a
    /// zero axis replaced by (0, 1, 0), so D = −z gives a half turn about y, never the negation.
    YFallback,
}

pub(super) fn turn(v: Vec3, mode: Turn) -> Basis {
    let [x, y, z] = v.map(f64::from);
    let length = x.hypot(y).hypot(z);
    let unit_axis = if length > 0.0 {
        [-y / length, x / length]
    } else {
        [0.0; 2]
    };
    let angle = if length == 0.0 {
        std::f32::consts::FRAC_PI_2
    } else {
        x.hypot(y).atan2(z) as f32
    };
    let axis = match mode {
        Turn::Exact => unit_axis,
        Turn::Quantized | Turn::YFallback => {
            let quantum = f64::from(0.0001_f32);
            unit_axis.map(|x| (x / quantum).trunc() * quantum)
        }
    };
    let [x, y] = axis;
    let length = x.hypot(y);
    if length > 0.0 {
        return axis_rotation([(x / length) as f32, (y / length) as f32, 0.0], angle);
    }
    if angle == 0.0 {
        return IDENTITY;
    }
    if matches!(mode, Turn::YFallback) {
        // The stock axis rotation about (0, 1, 0) by the same angle, which is RotY(angle) of 51e §0.
        return rotation(UP, angle);
    }
    IDENTITY.map(|row| scale(row, -1.0))
}
