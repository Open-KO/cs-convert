//! Reference evaluator for stock-client runtime rules (CONV-040).

pub mod effects;
pub mod joints;
pub mod minimap;
pub mod progressive;
pub mod shape;
pub mod skinning;
pub mod zone_collision;
pub mod zone_motion;
pub mod zone_sky;

pub mod terrain;
pub mod water;

#[cfg(test)]
mod mesh_tests {
    use super::progressive::{LodEntry, Mesh, Record, State};

    #[test]
    fn mesh_51a_distance_truncates_the_delta_and_keeps_the_last_boundary() {
        let step = Record {
            indices_delta: 3,
            vertices_delta: 1,
            positions_start: 0,
            positions_count: 0,
            collapse_target: 0,
            must_continue: false,
        };
        let mesh = Mesh {
            min_vertices: 3,
            min_indices: 3,
            indices: &[0, 1, 2, 0, 2, 1, 0, 1, 2],
            records: &[step; 2],
            positions: &[],
            lod: &[
                LodEntry {
                    distance: 1.0,
                    vertices: 5,
                },
                LodEntry {
                    distance: 5.0,
                    vertices: 3,
                },
            ],
        };
        let mut state = State::lowest(&mesh).unwrap();
        state.set_distance(2.0).unwrap();
        assert_eq!(state.vertex_count(), 5);
        assert_eq!(state.active_indices().len(), 9);
        state.set_distance(5.0).unwrap();
        assert_eq!(state.vertex_count(), 5);
        state.set_distance(5.25).unwrap();
        assert_eq!(state.vertex_count(), 3);
        assert_eq!(state.active_indices().len(), 3);
    }
}
