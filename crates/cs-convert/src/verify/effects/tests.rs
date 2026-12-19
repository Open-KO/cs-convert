use cs_profile::{MemorySource, Profile, engine};
use glam::Mat4;
use ko_eval::effects as stock;
use ko_formats::coordinates;

use super::{
    Verification,
    compare::{self, MATRIX_BUCKETS, MATRIX_DIFFERS, MatrixSite},
    motion,
};

#[test]
fn t_conv_03_turn_conjugation_at_the_quantization_threshold() {
    let mut result = Verification::default();
    motion::turns(&mut result);
    assert_eq!(result.counts["MAP-166 near-axis turns"], 20);
    assert!(result.failures.is_empty(), "{:?}", result.failures);
}

#[test]
fn t_conv_03_all_motion_kinds_and_stock_aliases() {
    let schema = engine::profile_schema().unwrap();
    let source = MemorySource::new()
        .with(
            "profile/profile.toml",
            format!(
                "name = 'motion'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['effects']",
                crate::PROFILE_API_TARGET
            ),
        )
        // MAP-165's motion values as ko1534 writes them.
        .with(
            "profile/effects.toml",
            "sweep_side = -25.0\ntarget_source_joint = 0\nhoming_joint = 0\nstrike_point = 'weapon'",
        );
    let profile = Profile::load(&source, &schema, &engine::engine_tables().unwrap()).unwrap();
    let mut result = Verification::default();
    motion::motion(&profile, &mut result).unwrap();
    assert_eq!(result.counts["MAP-166 motion cases"], 18);
    assert_eq!(result.counts["MAP-166 motion frames"], 3240);
    // Q-1245: the turning self-cast case passes heading 0 once.
    assert_eq!(result.counts["MAP-166 fixed motion frames at heading 0"], 1);
    assert!(result.failures.is_empty(), "{:?}", result.failures);
}

#[test]
fn t_conv_03_texture_comparison_detects_an_incorrect_index() {
    let mut result = Verification::default();
    compare::compare_texture(Some(1), Some("verify-effect-frame/1"), &mut result);
    assert!(result.failures.is_empty());
    compare::compare_texture(Some(1), Some("verify-effect-frame/2"), &mut result);
    compare::compare_texture(Some(1), None, &mut result);
    assert_eq!(result.failures["MAP-166 texture frame differs"], 2);
}

const ASSET: &str = "fx/sample.csfx";

// A stock part matrix in row-vector form: scale (2, 3, 4) at (0.6, 0.3, 0.8).
const STOCK: stock::Matrix = [
    [2.0, 0.0, 0.0, 0.0],
    [0.0, 3.0, 0.0, 0.0],
    [0.0, 0.0, 4.0, 0.0],
    [0.6, 0.3, 0.8, 1.0],
];

fn site(part: usize, frame: usize, face_camera: bool) -> MatrixSite<'static> {
    MatrixSite {
        asset: ASSET,
        part,
        frame,
        section: 1,
        face_camera,
    }
}

/// The engine matrix MAP-010 gives for `STOCK`, with one element (column × 4 + row) moved by `difference`.
fn converted(element: usize, difference: f32) -> Mat4 {
    let mut columns = coordinates::model_placement_matrix(STOCK);
    columns.as_flattened_mut()[element] += difference;
    Mat4::from_cols_array_2d(&columns)
}

#[test]
fn t_conv_03_map_166_differing_mesh_part_matrix_leaves_a_detail() {
    let mut result = Verification::default();
    compare::mesh_matrix(site(2, 0, false), STOCK, converted(0, 0.0), &mut result);
    // Within MAP-166's 1e-4.
    compare::mesh_matrix(site(2, 1, false), STOCK, converted(13, 5e-5), &mut result);
    assert!(result.failures.is_empty());
    assert!(result.matrix_details.is_empty());
    assert!(
        serde_json::to_value(&result)
            .unwrap()
            .get("matrix_details")
            .is_none()
    );

    // The origin's y, half a metre off, on frames 7 and 8 of part 2 and on frame 9 of part 3.
    compare::mesh_matrix(site(2, 7, false), STOCK, converted(13, 0.5), &mut result);
    compare::mesh_matrix(site(2, 8, false), STOCK, converted(13, 0.5), &mut result);
    compare::mesh_matrix(site(3, 9, true), STOCK, converted(2, -0.25), &mut result);
    assert_eq!(result.failures[MATRIX_DIFFERS], 3);
    // One detail for each part: its first failing frame.
    let details = &result.matrix_details[MATRIX_DIFFERS];
    assert_eq!(
        details
            .iter()
            .map(|detail| (detail.part, detail.frame, detail.face_camera, detail.element))
            .collect::<Vec<_>>(),
        [(2, 7, false, 13), (3, 9, true, 2)]
    );
    assert!((details[0].largest_difference - 0.5).abs() < 1e-6);
    assert!((details[1].largest_difference - 0.25).abs() < 1e-6);
    // Both matrices are CS columns: the X and Z columns of the reference are negated by the half turn, and
    // the origin's z by the mirror.
    let report = serde_json::to_value(&result).unwrap();
    assert_eq!(
        report["matrix_details"][MATRIX_DIFFERS][0],
        serde_json::json!({
            "asset": ASSET, "part": 2, "frame": 7, "section": 1, "face_camera": false,
            "expected": [[-2.0, 0.0, 0.0, 0.0], [0.0, 3.0, 0.0, 0.0], [0.0, 0.0, -4.0, 0.0],
                [0.6_f32, 0.3_f32, -0.8_f32, 1.0]],
            "actual": [[-2.0, 0.0, 0.0, 0.0], [0.0, 3.0, 0.0, 0.0], [0.0, 0.0, -4.0, 0.0],
                [0.6_f32, 0.3_f32 + 0.5, -0.8_f32, 1.0]],
            "largest_difference": details[0].largest_difference, "element": 13,
        })
    );
}

#[test]
fn t_conv_03_map_166_differing_mesh_part_matrices_count_by_size_and_face_camera() {
    let mut result = Verification::default();
    let cases = [
        (false, 5e-4, 0),
        (false, 5e-4, 0),
        (false, 5e-3, 1),
        (false, 5e-2, 2),
        (true, -5e-4, 0),
        (true, 5e-3, 1),
        (true, 5e-3, 1),
        (true, 5e-3, 1),
        (true, 2.0, 2),
        // Not a number: the largest.
        (true, f32::NAN, 2),
    ];
    for (part, &(face_camera, difference, _)) in cases.iter().enumerate() {
        compare::mesh_matrix(
            site(part, 0, face_camera),
            STOCK,
            converted(12, difference),
            &mut result,
        );
    }
    // A matching matrix counts nowhere.
    compare::mesh_matrix(site(0, 1, true), STOCK, converted(12, 0.0), &mut result);
    assert_eq!(result.failures[MATRIX_DIFFERS], cases.len());
    for face_camera in [false, true] {
        for size in 0..3 {
            let expected = cases
                .iter()
                .filter(|case| (case.0, case.2) == (face_camera, size))
                .count();
            assert_eq!(
                result.counts[MATRIX_BUCKETS[usize::from(face_camera)][size]],
                expected,
                "{face_camera} {size}"
            );
        }
    }
    assert_eq!(result.counts.values().sum::<usize>(), cases.len());

    // The details are bounded as MAP-105's are, also across merged results.
    let mut other = Verification::default();
    for part in 10..40 {
        compare::mesh_matrix(site(part, 0, false), STOCK, converted(12, 1.0), &mut other);
    }
    assert_eq!(other.matrix_details[MATRIX_DIFFERS].len(), 20);
    let merged = result.merge(other);
    assert_eq!(merged.failures[MATRIX_DIFFERS], cases.len() + 30);
    assert_eq!(merged.counts[MATRIX_BUCKETS[0][2]], 31);
    let details = &merged.matrix_details[MATRIX_DIFFERS];
    assert_eq!(details.len(), 20);
    assert_eq!(details[19].part, 19);
}
