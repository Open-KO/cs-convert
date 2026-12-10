use ko_eval::shape as evaluator;

use cs_formats::shape::{FaceAxis, ShapeAsset, Transform};
use ko_formats::{
    coordinates,
    n3shape::{Shape, Track},
};

pub fn matrix_check(stock: &Shape, converted: &ShapeAsset) -> bool {
    fn track<const N: usize>(value: &Track<N>) -> evaluator::Track<'_, N> {
        evaluator::Track {
            keys: &value.keys,
            keys_per_second: value.keys_per_second,
        }
    }
    let t = &stock.transform;
    let transform = evaluator::Transform {
        position: t.position,
        rotation: t.rotation,
        scale: t.scale,
        position_track: t.position_track.as_ref().map(track),
        rotation_track: t.rotation_track.as_ref().map(track),
        scale_track: t.scale_track.as_ref().map(track),
    };
    let parts = stock
        .parts
        .iter()
        .map(|part| evaluator::Part {
            pivot: part.pivot,
            face_camera_y: part.material.render_flags & 8 != 0,
            sway: (part.material.render_flags & 0x20 != 0).then_some(0.37),
        })
        .collect::<Vec<_>>();
    let camera = [19.0, 3.0, -11.0];
    [0.0, 7.5, 31.0].into_iter().all(|frame| {
        let expected = transform.part_matrices(frame, camera, &parts);
        let Ok(pose) = converted.evaluate(
            frame / 30.0,
            Transform::default(),
            coordinates::point(camera),
            |_| 0.37,
        ) else {
            return false;
        };
        pose.parts().len() == expected.len()
            && pose.parts().iter().zip(expected).all(|(actual, expected)| {
                // MAP-101 (Q-1050): face-camera parts are compared as written, with `face_axis` = `minus_z`.
                let expected = coordinates::model_placement_matrix(expected);
                actual
                    .matrix
                    .columns()
                    .iter()
                    .flatten()
                    .zip(expected.into_iter().flatten())
                    .all(|(actual, expected)| (actual - expected).abs() <= 1e-5)
            })
    })
}

/// MAP-051 (Q-1050): the camera-facing parts of a converted shape, and how many of them lack `face_axis` =
/// `minus_z`.
#[must_use]
pub fn face_axis_check(converted: &ShapeAsset) -> (usize, usize) {
    let facing = converted
        .parts()
        .iter()
        .filter(|part| part.behavior.face_camera_y);
    let missing = facing
        .clone()
        .filter(|part| part.face_axis != FaceAxis::MinusZ)
        .count();
    (facing.count(), missing)
}
