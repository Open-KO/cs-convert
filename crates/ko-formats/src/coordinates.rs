//! MAP-010 to MAP-012 coordinate conventions.

/// Points stay in metres and Y stays up.
pub fn point([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y, -z]
}

/// Mirror a vector without changing its magnitude.
pub fn direction(vector: [f32; 3]) -> [f32; 3] {
    point(vector)
}

/// Convert an XYZW quaternion without normalizing it.
pub fn quaternion([x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [-x, -y, z, w]
}

/// Convert stock rows into glTF columns. Entry `stock_rows[row][column]` becomes
/// `cs_columns[row][column]`: the two indices now mean column and row, respectively.
/// Thus flattening the returned columns gives the glTF on-disk order.
pub fn matrix<T: std::ops::Neg<Output = T> + Copy>(mut stock_rows: [[T; 4]; 4]) -> [[T; 4]; 4] {
    for (row, values) in stock_rows.iter_mut().enumerate() {
        for (column, value) in values.iter_mut().enumerate() {
            if (row == 2) != (column == 2) {
                *value = -*value;
            }
        }
    }
    stock_rows
}

/// Mirror a point in a model whose converted front is +Z (Q-1026).
pub fn model_point([x, y, z]: [f32; 3]) -> [f32; 3] {
    [-x, y, z]
}

/// Mirror a model-local direction or normal.
pub fn model_direction(vector: [f32; 3]) -> [f32; 3] {
    model_point(vector)
}

/// Convert a model-local XYZW quaternion without normalizing it.
pub fn model_quaternion([x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [x, -y, -z, w]
}

/// Conjugate a stock model matrix by the X mirror and return glTF columns.
pub fn model_matrix<T: std::ops::Neg<Output = T> + Copy>(mut stock_rows: [[T; 4]; 4]) -> [[T; 4]; 4] {
    for (row, values) in stock_rows.iter_mut().enumerate() {
        for (column, value) in values.iter_mut().enumerate() {
            if (row == 0) != (column == 0) {
                *value = -*value;
            }
        }
    }
    stock_rows
}

/// The +Y half turn, in XYZW order.
pub const MODEL_HALF_TURN: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// Convert a stock model placement to world space and post-multiply by the +Y half turn.
pub fn model_placement_matrix<T: std::ops::Neg<Output = T> + Copy>(stock_rows: [[T; 4]; 4]) -> [[T; 4]; 4] {
    let mut columns = matrix(stock_rows);
    columns[0] = columns[0].map(|value| -value);
    columns[2] = columns[2].map(|value| -value);
    columns
}

/// Convert a stock placement rotation and post-multiply by the +Y half turn.
pub fn model_placement_quaternion(stock: [f32; 4]) -> [f32; 4] {
    let [x, y, z, w] = quaternion(stock);
    [-z, w, x, -y]
}

/// Convert one clockwise triangle to counter-clockwise winding.
pub fn triangle<T>([a, b, c]: [T; 3]) -> [T; 3] {
    [a, c, b]
}

/// Remap a position in a progressive mesh's index array.
/// If the paired corner lies outside the integer range, return `None`.
pub fn triangle_index_position(position: usize) -> Option<usize> {
    match position % 3 {
        1 => position.checked_add(1),
        2 => Some(position - 1),
        _ => Some(position),
    }
}

/// Both formats use a top-left UV origin with V increasing downward.
pub fn uv(uv: [f32; 2]) -> [f32; 2] {
    uv
}

/// The nominal stock animation clock carries over unchanged.
pub const FRAMES_PER_SECOND: u32 = 30;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_010_known_vectors_and_coordinate_round_trips() {
        let vector = [1.0, 2.0, 3.0];
        assert_eq!(point(vector), [1.0, 2.0, -3.0]);
        assert_eq!(point(point(vector)), vector);
        assert_eq!(direction(vector), [1.0, 2.0, -3.0]);
        assert_eq!(direction(direction(vector)), vector);

        let q = [0.25, 0.5, 0.75, 1.0];
        assert_eq!(quaternion(q), [-0.25, -0.5, 0.75, 1.0]);
        assert_eq!(quaternion(quaternion(q)), q);
        assert_eq!(quaternion([0.0; 4]), [0.0; 4]);

        let stock_rows = [
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [3.0, 4.0, 5.0, 1.0],
        ];
        let cs_columns = matrix(stock_rows);
        assert_eq!(
            cs_columns,
            [
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0, 0.0],
                [3.0, 4.0, -5.0, 1.0],
            ],
        );
        let transform = |columns: [[f32; 4]; 4], p: [f32; 4]| -> [f32; 4] {
            std::array::from_fn(|row| (0..4).map(|column| columns[column][row] * p[column]).sum())
        };
        assert_eq!(
            transform(cs_columns, [1.0, 2.0, -3.0, 1.0]),
            [6.0, 6.0, -4.0, 1.0]
        );
        assert_eq!(matrix(cs_columns), stock_rows);
        assert_eq!(triangle([4, 8, 6]), [4, 6, 8]);
        assert_eq!(triangle(triangle([4, 8, 6])), [4, 8, 6]);
    }

    #[test]
    fn q1026_model_frames_and_world_placement() {
        let v = [1.0, 2.0, 3.0];
        let [x, y, z] = point(v);
        assert_eq!(model_point(v), [-x, y, -z]);
        assert_eq!(model_direction(v), [-1.0, 2.0, 3.0]);
        assert_eq!(model_quaternion([0.25, 0.5, 0.75, 1.0]), [0.25, -0.5, -0.75, 1.0]);
        assert_eq!(model_placement_quaternion([0.0, 0.0, 0.0, 1.0]), MODEL_HALF_TURN);
        assert_eq!(
            model_placement_quaternion([0.25, 0.5, 0.75, 1.0]),
            [-0.75, 1.0, -0.25, 0.5]
        );

        let stock = [
            [0.0, 0.0, -2.0, 0.0],
            [0.0, 3.0, 0.0, 0.0],
            [4.0, 0.0, 0.0, 0.0],
            [5.0, 6.0, 7.0, 1.0],
        ];
        assert_eq!(model_matrix(stock)[3], [-5.0, 6.0, 7.0, 1.0]);
        assert_eq!(model_matrix(model_matrix(stock)), stock);
        let transform = |columns: [[f32; 4]; 4], [x, y, z]: [f32; 3]| -> [f32; 3] {
            std::array::from_fn(|i| columns[0][i] * x + columns[1][i] * y + columns[2][i] * z + columns[3][i])
        };
        assert_eq!(
            transform(model_placement_matrix(stock), model_point(v)),
            transform(matrix(stock), point(v)),
        );
    }

    #[test]
    fn map_011_uvs_and_animation_clock_carry_over() {
        assert_eq!(uv([0.2, 0.6]), [0.2, 0.6]);
        assert_eq!(FRAMES_PER_SECOND, 30);
    }

    #[test]
    fn map_012_progressive_mesh_index_positions_follow_winding() {
        assert_eq!(
            (0..6).map(triangle_index_position).collect::<Option<Vec<_>>>(),
            Some(vec![0, 2, 1, 3, 5, 4]),
        );
        for position in 0..100 {
            assert_eq!(
                triangle_index_position(position).and_then(triangle_index_position),
                Some(position),
            );
        }
    }
}
