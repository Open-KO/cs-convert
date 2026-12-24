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

#[cfg(test)]
mod tests {
    use super::*;

    fn close_basis(actual: Basis, expected: Basis, tolerance: f32) {
        for (row, (a, e)) in actual.iter().zip(expected).enumerate() {
            for (column, (a, e)) in a.iter().zip(e).enumerate() {
                assert!(
                    (a - e).abs() < tolerance,
                    "[{row}][{column}] {a} vs {e}: {actual:?}"
                );
            }
        }
    }

    /// RotZ(a) of 51e §0 in row form: x′ = x cos a − y sin a, y′ = x sin a + y cos a.
    fn rot_z(a: f32) -> Basis {
        let (sin, cos) = a.sin_cos();
        [[cos, sin, 0.0], [-sin, cos, 0.0], FORWARD]
    }

    #[test]
    fn a_unit_vector_keeps_its_direction_at_any_scale() {
        assert_eq!(unit([0.0; 3]), [0.0; 3]);
        for scale in [1.0, 1e30, 1e-30, 1e-40] {
            let got = unit([3.0 * scale, 0.0, -4.0 * scale]);
            assert!(
                (got[0] - 0.6).abs() < 1e-6 && got[1] == 0.0 && (got[2] + 0.8).abs() < 1e-6,
                "{scale}: {got:?}"
            );
        }
    }

    #[test]
    fn a_rotation_about_no_axis_or_by_no_angle_is_none() {
        assert_eq!(rotation([0.0; 3], 1.0), IDENTITY);
        assert_eq!(rotation(UP, 0.0), IDENTITY);
        close_basis(rotation(FORWARD, 0.7), rot_z(0.7), 1e-6);
        close_basis(rotation([0.0, 0.0, 5.0], 0.7), rot_z(0.7), 1e-6);
    }

    /// 51e §1.9.4: for RotZ(a), M12 − M21 = 2 sin a and w = cos(a/2), so the vector is (0, 0, sin(a/2)).
    #[test]
    fn a_rotation_s_quaternion_vector() {
        for a in [0.3_f32, 1.0, -2.0] {
            let v = quaternion_vector(rot_z(a));
            assert!(
                v[0].abs() < 1e-6 && v[1].abs() < 1e-6 && (v[2] - (a / 2.0).sin()).abs() < 1e-6,
                "{a}: {v:?}"
            );
        }
        // About a tilted axis the vector lies along the axis with length sin(a/2).
        let axis = unit([1.0, 2.0, 2.0]);
        let v = quaternion_vector(rotation(axis, 1.2));
        for (v, axis) in v.iter().zip(axis) {
            assert!(
                (v - axis * 0.6_f32.sin()).abs() < 1e-6,
                "{v} vs {}",
                axis * 0.6_f32.sin()
            );
        }
        // Not normalised: a scaled matrix keeps the differences but changes w.
        let doubled = rot_z(1.0).map(|row| scale(row, 2.0));
        let w = (1.0 + 2.0 * (2.0 * 1.0_f32.cos() + 1.0)).sqrt() / 2.0;
        let v = quaternion_vector(doubled);
        assert!((v[2] - 4.0 * 1.0_f32.sin() / (4.0 * w)).abs() < 1e-6, "{v:?}");
        // A half turn has w = 0: the vector is zero.
        assert_eq!(
            quaternion_vector([[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], FORWARD]),
            [0.0; 3]
        );
    }

    /// The quaternion (u sin h, cos h) is the rotation by 2h about u, in the same row form.
    #[test]
    fn a_quaternion_s_matrix() {
        for (axis, h) in [
            ([0.0, 0.0, 1.0], 0.4_f32),
            ([1.0, 2.0, 2.0], 0.6),
            ([-3.0, 1.0, 0.5], -1.1),
        ] {
            let axis = unit(axis);
            let q = [axis[0] * h.sin(), axis[1] * h.sin(), axis[2] * h.sin(), h.cos()];
            let got = quaternion(q).map(|row| row.map(|x| x as f32));
            close_basis(got, rotation(axis, 2.0 * h), 1e-5);
        }
        // A non-unit quaternion is used as it is.
        let got = quaternion([0.0, 0.0, 0.0, 2.0]);
        assert_eq!(got, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        let got = quaternion([1.0, 1.0, 1.0, 1.0]);
        assert_eq!(got, [[-3.0, 4.0, 0.0], [0.0, -3.0, 4.0], [4.0, 0.0, -3.0]]);
    }

    /// 51e §0 Turn(+z → v): +z goes onto v's direction; +z itself stays; −z and zero negate.
    #[test]
    fn a_turn_carries_forward_onto_the_direction() {
        for v in [
            [1.0, 2.0, 2.0],
            [-3.0, 0.5, 1.0],
            [0.2, -0.7, -0.4],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
        ] {
            let got = apply(FORWARD, turn(v, Turn::Exact));
            let want = unit(v);
            for (g, w) in got.iter().zip(want) {
                assert!((g - w).abs() < 1e-6, "{v:?}: {got:?}");
            }
        }
        assert_eq!(turn([0.0, 0.0, 3.0], Turn::Exact), IDENTITY);
        let negated = IDENTITY.map(|row| scale(row, -1.0));
        for mode in [Turn::Exact, Turn::Quantized] {
            assert_eq!(turn([0.0, 0.0, -2.0], mode), negated);
            assert_eq!(turn([0.0; 3], mode), negated);
        }
        close_basis(
            turn([0.0, 0.0, -2.0], Turn::YFallback),
            rotation(UP, PI_F32),
            1e-6,
        );
        close_basis(
            turn([0.0; 3], Turn::YFallback),
            rotation(UP, std::f32::consts::FRAC_PI_2),
            1e-6,
        );
    }

    const PI_F32: f32 = std::f32::consts::PI;

    /// The quantized modes truncate the axis to four decimals toward zero, then renormalise it.
    #[test]
    fn a_quantized_turn_truncates_its_axis() {
        let v = [0.123_456_f32, -0.654_321, 0.3];
        let [x, y, z] = v.map(f64::from);
        let length = x.hypot(y).hypot(z);
        let axis = [-y / length, x / length].map(|a| (a * 1e4).trunc() / 1e4);
        let norm = axis[0].hypot(axis[1]);
        let angle = x.hypot(y).atan2(z) as f32;
        let want = rotation([(axis[0] / norm) as f32, (axis[1] / norm) as f32, 0.0], angle);
        for mode in [Turn::Quantized, Turn::YFallback] {
            close_basis(turn(v, mode), want, 1e-6);
        }
        // The truncation is visible: the exact turn differs.
        let exact = turn(v, Turn::Exact);
        let largest = exact
            .iter()
            .flatten()
            .zip(want.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(largest > 1e-5, "{largest}");
        // A truncated axis shorter than one is renormalised: only the angle remains.
        let near_z = [0.000_05, 0.0, 1.0];
        assert_eq!(
            turn(near_z, Turn::YFallback),
            rotation(UP, (0.000_05_f64).atan2(1.0) as f32)
        );
    }
}
