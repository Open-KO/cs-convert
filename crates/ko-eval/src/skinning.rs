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
