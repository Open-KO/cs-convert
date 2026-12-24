//! 51b §5.3 and §6.3 in the stock row-vector, left-handed coordinate system.

pub type Matrix = [[f32; 4]; 4];

/// Applying the returned row matrix is equivalent to applying left and then right.
pub fn multiply(left: &Matrix, right: &Matrix) -> Matrix {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..4).map(|i| left[row][i] * right[i][column]).sum())
    })
}

pub fn transform_point(point: [f32; 3], matrix: &Matrix) -> [f32; 3] {
    let [x, y, z] = point;
    std::array::from_fn(|i| x * matrix[0][i] + y * matrix[1][i] + z * matrix[2][i] + matrix[3][i])
}

/// Skin with the skeleton's inverse binds and current joint transforms. The
/// caller keeps each vertex's original normal. A missing joint is an error.
pub fn skin_position(
    mesh_position: [f32; 3],
    bind_position: [f32; 3],
    influences: impl IntoIterator<Item = (u16, f32)>,
    inverse_binds: &[Matrix],
    current: &[Matrix],
) -> Option<[f32; 3]> {
    weighted_position(mesh_position, influences, |joint| {
        let matrix = multiply(inverse_binds.get(joint)?, current.get(joint)?);
        Some(transform_point(bind_position, &matrix))
    })
}

/// Evaluate the same stock weighted sum using precomputed inverse-bind × pose matrices.
pub fn skin_position_in_palette(
    mesh_position: [f32; 3],
    bind_position: [f32; 3],
    influences: impl IntoIterator<Item = (u16, f32)>,
    palette: &[Matrix],
) -> Option<[f32; 3]> {
    weighted_position(mesh_position, influences, |joint| {
        Some(transform_point(bind_position, palette.get(joint)?))
    })
}

fn weighted_position(
    mesh_position: [f32; 3],
    influences: impl IntoIterator<Item = (u16, f32)>,
    mut transformed: impl FnMut(usize) -> Option<[f32; 3]>,
) -> Option<[f32; 3]> {
    let mut influences = influences.into_iter().peekable();
    if influences.peek().is_none() {
        return Some(mesh_position);
    }
    let mut position = [0.0; 3];
    for (joint, weight) in influences {
        let transformed = transformed(usize::from(joint))?;
        for (result, value) in position.iter_mut().zip(transformed) {
            *result += weight * value;
        }
    }
    Some(position)
}

pub fn plug_matrix(offset: [f32; 3], orientation: &Matrix, scale: [f32; 3]) -> Matrix {
    let mut matrix = *orientation;
    for (row, factor) in matrix[..3].iter_mut().zip(scale) {
        for value in row {
            *value *= factor;
        }
    }
    for (i, translation) in matrix[3][..3].iter_mut().enumerate() {
        *translation = offset[i] * scale[i];
    }
    matrix
}

pub fn plug_world_matrix(local: &Matrix, joint: &Matrix, placement: &Matrix) -> Matrix {
    multiply(&multiply(local, joint), placement)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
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

    fn moved([x, y, z]: [f32; 3]) -> Matrix {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [x, y, z, 1.0],
        ]
    }

    fn scaled([x, y, z]: [f32; 3]) -> Matrix {
        [
            [x, 0.0, 0.0, 0.0],
            [0.0, y, 0.0, 0.0],
            [0.0, 0.0, z, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn transforms_a_row_vector_point() {
        let mut m = rot_y(std::f32::consts::FRAC_PI_2);
        m[3] = [1.0, 2.0, 3.0, 1.0];
        assert!(near(transform_point([1.0, 5.0, 0.0], &m), [1.0, 7.0, 2.0]));
        assert!(near(transform_point([0.0, 0.0, 1.0], &m), [2.0, 2.0, 3.0]));
        assert!(near(
            transform_point([1.0, 2.0, 3.0], &scaled([2.0, 3.0, 4.0])),
            [2.0, 6.0, 12.0]
        ));
    }

    /// 51b 0: A * B applies A, then B.
    #[test]
    fn a_product_applies_left_then_right() {
        let (left, right) = (moved([1.0, 0.0, 0.0]), rot_y(std::f32::consts::FRAC_PI_2));
        let p = [0.0, 0.0, 0.0];
        let both = multiply(&left, &right);
        assert!(near(
            transform_point(p, &both),
            transform_point(transform_point(p, &left), &right)
        ));
        assert!(near(transform_point(p, &both), [0.0, 0.0, -1.0]));
        let mut a = [[0.0; 4]; 4];
        let mut b = [[0.0; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                a[i][j] = (i * 4 + j) as f32;
                b[i][j] = (j * 4 + i) as f32 - 3.0;
            }
        }
        let p = multiply(&a, &b);
        assert_eq!(p[1][2], (0..4).map(|k| a[1][k] * b[k][2]).sum::<f32>());
        assert_eq!(p[3][0], (0..4).map(|k| a[3][k] * b[k][0]).sum::<f32>());
    }

    /// 51b 6.3: p = Σ w · (bind position · InverseBind[j] · Current[j]), weights as stored; no influences keeps the mesh
    /// position; a missing joint fails.
    #[test]
    fn skins_a_position_by_its_weights() {
        let inverse = [moved([-1.0, 0.0, 0.0]), moved([0.0, -2.0, 0.0])];
        let current = [rot_y(std::f32::consts::FRAC_PI_2), moved([0.0, 0.0, 5.0])];
        let bind = [1.0, 2.0, 3.0];
        let mesh = [9.0, 9.0, 9.0];
        // Joint 0: (0, 2, 3) turned a quarter about y is (3, 2, 0). Joint 1: (1, 0, 3) moved is (1, 0, 8).
        let one = skin_position(mesh, bind, [(0, 1.0)], &inverse, &current).unwrap();
        assert!(near(one, [3.0, 2.0, 0.0]), "{one:?}");
        let two = skin_position(mesh, bind, [(0, 0.25), (1, 0.75)], &inverse, &current).unwrap();
        assert!(near(two, [1.5, 0.5, 6.0]), "{two:?}");
        let light = skin_position(mesh, bind, [(0, 0.5), (1, 0.2)], &inverse, &current).unwrap();
        assert!(near(light, [1.7, 1.0, 1.6]), "{light:?}");
        assert_eq!(skin_position(mesh, bind, [], &inverse, &current), Some(mesh));
        assert_eq!(skin_position(mesh, bind, [(2, 1.0)], &inverse, &current), None);
        assert_eq!(
            skin_position(mesh, bind, [(1, 1.0)], &inverse[..1], &current),
            None
        );
        assert_eq!(
            skin_position(mesh, bind, [(1, 1.0)], &inverse, &current[..1]),
            None
        );
        // The same through a palette of inverse bind × current.
        let palette = [
            multiply(&inverse[0], &current[0]),
            multiply(&inverse[1], &current[1]),
        ];
        let from_palette = skin_position_in_palette(mesh, bind, [(0, 0.25), (1, 0.75)], &palette).unwrap();
        assert!(near(from_palette, two));
        assert_eq!(skin_position_in_palette(mesh, bind, [], &palette), Some(mesh));
        assert_eq!(skin_position_in_palette(mesh, bind, [(2, 1.0)], &palette), None);
    }

    /// 51b 5.3: Scale · Orientation, with the translation row overwritten by offset × scale.
    #[test]
    fn builds_a_plug_matrix_and_places_it() {
        let mut orientation = rot_y(0.5);
        orientation[3] = [7.0, 7.0, 7.0, 1.0];
        let plug = plug_matrix([1.0, 2.0, 3.0], &orientation, [2.0, 3.0, 4.0]);
        let mut expected = multiply(&scaled([2.0, 3.0, 4.0]), &rot_y(0.5));
        expected[3] = [2.0, 6.0, 12.0, 1.0];
        for (row, want) in plug.iter().zip(expected) {
            assert!(
                near([row[0], row[1], row[2]], [want[0], want[1], want[2]])
                    && (row[3] - want[3]).abs() < 1e-6
            );
        }
        let joint = moved([10.0, 0.0, 0.0]);
        let placement = rot_y(std::f32::consts::FRAC_PI_2);
        let world = plug_world_matrix(&plug, &joint, &placement);
        assert_eq!(world, multiply(&multiply(&plug, &joint), &placement));
        assert_ne!(world, multiply(&plug, &multiply(&placement, &joint)));
    }
}
