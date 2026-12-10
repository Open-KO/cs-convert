use cs_world::effects::{
    EffectVertex, Primitive,
    instance::{Instance, InstanceLife},
    part::PartLife,
};
use glam::{Mat4, Vec3};
use ko_eval::effects::{self as stock, Geometry, State};
use ko_formats::coordinates;
use serde::Serialize;

use super::{Bundle, Shapes, Verification, mirror};

pub(super) const TOLERANCE: f32 = 1e-4;

pub(super) fn point(expected: [f32; 3], actual: Vec3) -> bool {
    (mirror(expected.into()) - actual).length() <= TOLERANCE
}

pub(super) fn model_matrix(expected: stock::Matrix, actual: Mat4) -> bool {
    let expected = Mat4::from_cols_array_2d(&coordinates::model_placement_matrix(expected));
    // Compare the origin and the linear map on the three unit axes.
    (expected.w_axis - actual.w_axis).length() <= TOLERANCE
        && [
            expected.x_axis - actual.x_axis,
            expected.y_axis - actual.y_axis,
            expected.z_axis - actual.z_axis,
        ]
        .into_iter()
        .all(|delta| delta.length() <= TOLERANCE)
}

pub(super) const MATRIX_DIFFERS: &str = "MAP-166 mesh part matrix differs";
pub(super) const MATRIX_BUNDLES: &str = "MAP-166 bundles with a differing mesh part matrix";
/// MAP-166: the differing mesh part matrices, by whether the part faces the camera (first index 1) and by
/// the largest absolute element difference: below 1e-3, below 1e-2, larger.
pub(super) const MATRIX_BUCKETS: [[&str; 3]; 2] = [
    [
        "MAP-166 differing mesh part matrices, fixed, largest difference below 1e-3",
        "MAP-166 differing mesh part matrices, fixed, largest difference below 1e-2",
        "MAP-166 differing mesh part matrices, fixed, largest difference 1e-2 or more",
    ],
    [
        "MAP-166 differing mesh part matrices, face-camera, largest difference below 1e-3",
        "MAP-166 differing mesh part matrices, face-camera, largest difference below 1e-2",
        "MAP-166 differing mesh part matrices, face-camera, largest difference 1e-2 or more",
    ],
];

/// MAP-166: where a mesh part matrix differed. The converted bundle's asset path, the part's index in the
/// bundle, the replay frame (0 to 179), the shape section, whether the part faces the camera, both matrices
/// as CS columns (the reference one after MAP-010's placement rule, as it is compared), and the largest
/// absolute element difference with its element (column × 4 + row).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(in crate::verify) struct MatrixDetail {
    pub(super) asset: String,
    pub(super) part: usize,
    pub(super) frame: usize,
    pub(super) section: usize,
    pub(super) face_camera: bool,
    pub(super) expected: [[f32; 4]; 4],
    pub(super) actual: [[f32; 4]; 4],
    pub(super) largest_difference: f32,
    pub(super) element: usize,
}

/// Where in the replay a mesh part matrix is compared.
#[derive(Clone, Copy)]
pub(super) struct MatrixSite<'a> {
    pub asset: &'a str,
    pub part: usize,
    pub frame: usize,
    pub section: usize,
    pub face_camera: bool,
}

/// MAP-166: compare one mesh part matrix. A failure also counts in its `MATRIX_BUCKETS` entry, and the first
/// failing frame of each part of a bundle leaves a detail (bounded by `MAX_DETAILS` over the run).
pub(super) fn mesh_matrix(
    site: MatrixSite<'_>,
    expected: stock::Matrix,
    actual: Mat4,
    result: &mut Verification,
) {
    if model_matrix(expected, actual) {
        return;
    }
    result.fail(MATRIX_DIFFERS, 1);
    let expected = coordinates::model_placement_matrix(expected);
    let actual = actual.to_cols_array_2d();
    let (mut largest_difference, mut element) = (0.0_f32, 0);
    for (index, (a, b)) in expected
        .as_flattened()
        .iter()
        .zip(actual.as_flattened())
        .enumerate()
    {
        // A difference that is not a number counts as the largest.
        let difference = Some((a - b).abs())
            .filter(|difference| !difference.is_nan())
            .unwrap_or(f32::INFINITY);
        if difference > largest_difference {
            (largest_difference, element) = (difference, index);
        }
    }
    let size = match largest_difference {
        d if d < 1e-3 => 0,
        d if d < 1e-2 => 1,
        _ => 2,
    };
    result.count(MATRIX_BUCKETS[usize::from(site.face_camera)][size], 1);
    let recorded = result.matrix_details.get(MATRIX_DIFFERS).is_some_and(|details| {
        details
            .iter()
            .any(|detail| detail.asset == site.asset && detail.part == site.part)
    });
    if !recorded {
        result.matrix_detail(
            MATRIX_DIFFERS,
            [MatrixDetail {
                asset: site.asset.to_owned(),
                part: site.part,
                frame: site.frame,
                section: site.section,
                face_camera: site.face_camera,
                expected,
                actual,
                largest_difference,
                element,
            }],
        );
    }
}

pub(super) fn instance<R>(expected: &stock::Frame, actual: &Instance<R>, result: &mut Verification) {
    let life = match actual.life() {
        InstanceLife::Live => State::Live,
        InstanceLife::Dying => State::Dying,
        InstanceLife::Dead => State::Dead,
    };
    result.fail(
        "MAP-166 bundle state differs",
        usize::from(expected.state != life),
    );
    result.fail(
        "MAP-166 bundle placement differs",
        usize::from(
            !point(expected.placement.position, actual.placement.position)
                || !point(expected.placement.direction, actual.placement.direction())
                || (expected.placement.target_scale - actual.placement.target_scale).abs() > TOLERANCE
                || (expected.placement.scale - actual.placement.plug_scale).abs() > TOLERANCE,
        ),
    );
    result.fail(
        "MAP-166 part count differs",
        usize::from(expected.parts.len() != actual.parts().len()),
    );
    for (expected, actual) in expected.parts.iter().zip(actual.parts()) {
        let actual = actual.state();
        let life = match actual.life {
            PartLife::Ready => State::Ready,
            PartLife::Live => State::Live,
            PartLife::Dying => State::Dying,
            PartLife::Dead => State::Dead,
        };
        result.count("MAP-166 part states", 1);
        result.fail(
            "MAP-166 part state or end differs",
            usize::from(expected.state != life || expected.shown != actual.shown),
        );
    }
}

pub(super) fn primitives(
    expected: &[(&Bundle, &stock::Frame)],
    actual: &[Primitive],
    shapes: &Shapes,
    tick: usize,
    result: &mut Verification,
) {
    let mut actual = actual.iter();
    for &(bundle, frame) in expected {
        for (ordinal, part) in frame.parts.iter().enumerate() {
            let Some(asset) = bundle.actual.parts.get(ordinal) else {
                continue;
            };
            match &part.geometry {
                Geometry::Particles(expected) => {
                    for quad in expected {
                        compare_quad(quad, quad.texture.index, actual.next(), true, result);
                    }
                }
                Geometry::Billboards { count, quad } => {
                    if let Some(quad) = quad {
                        if matches!(&asset.kind, cs_formats::effect::PartKind::Billboard(board)
                            if board.mode == cs_formats::effect::BillboardMode::Upright)
                        {
                            result.count("MAP-166 upright billboard quads", *count as usize);
                        }
                        for _ in 0..*count {
                            compare_quad(quad, quad.texture.index, actual.next(), false, result);
                        }
                    }
                }
                Geometry::Ground(expected) => {
                    if let Some(fan) = expected {
                        result.count("MAP-166 ground fans", 1);
                        if let Some(Primitive::GroundFan { vertices, surface }) = actual.next() {
                            let mut expected = fan.vertices;
                            // The reflection reverses the ring's winding. The repeated endpoint moves
                            // with the first ring vertex so comparisons stay tied to UVs.
                            let order = [0, 3, 2, 1, 8, 7, 6, 5, 4, 3];
                            expected = order.map(|i| expected[i]);
                            compare_vertices(&expected, vertices, "MAP-166 ground vertices differ", result);
                            compare_texture(fan.texture.index, surface.texture.as_deref(), result);
                        } else {
                            result.fail("MAP-166 missing or misordered ground fan", 1);
                        }
                    }
                }
                Geometry::Mesh(expected) => {
                    let cs_formats::effect::PartKind::Mesh(mesh) = &asset.kind else {
                        continue;
                    };
                    for expected in expected {
                        result.count("MAP-166 mesh matrices", 1);
                        let face_camera = mesh.face_camera != cs_formats::effect::FaceCamera::None;
                        if face_camera {
                            result.count("MAP-166 face-camera mesh matrices", 1);
                        }
                        if let Some(Primitive::MeshPart {
                            shape,
                            part,
                            world_from_mesh,
                            alpha,
                            surface,
                            uv_offset,
                            ..
                        }) = actual.next()
                        {
                            result.fail(
                                "MAP-166 mesh part order differs",
                                usize::from(shape.as_ref() != mesh.shape || *part != expected.section),
                            );
                            let site = MatrixSite {
                                asset: &bundle.asset,
                                part: ordinal,
                                frame: tick,
                                section: expected.section,
                                face_camera,
                            };
                            mesh_matrix(site, expected.matrix, *world_from_mesh, result);
                            result.fail(
                                "MAP-166 mesh UV offset differs",
                                usize::from(!uv_offset.abs_diff_eq(expected.uv_offset.into(), TOLERANCE)),
                            );
                            result.fail(
                                "MAP-166 alpha byte differs",
                                usize::from(*alpha != (expected.argb >> 24) as u8),
                            );
                            let texture = shapes.mesh_frame(&mesh.shape, expected.section, expected.texture);
                            compare_texture(texture, surface.texture.as_deref(), result);
                        } else {
                            result.fail("MAP-166 missing or misordered mesh part", 1);
                        }
                    }
                }
            }
        }
    }
    result.fail("MAP-166 extra primitives", actual.len());
}

fn compare_quad(
    expected: &stock::QuadFrame,
    texture: Option<u32>,
    actual: Option<&Primitive>,
    particle: bool,
    result: &mut Verification,
) {
    let (count, mismatch, missing) = if particle {
        (
            "MAP-166 particle quads",
            "MAP-166 particle corners differ",
            "MAP-166 missing or misordered particle quad",
        )
    } else {
        (
            "MAP-166 billboard quads",
            "MAP-166 billboard corners differ",
            "MAP-166 missing or misordered billboard quad",
        )
    };
    result.count(count, 1);
    if let Some(Primitive::Quad {
        vertices,
        surface,
        is_particle,
    }) = actual
        && particle == *is_particle
    {
        compare_vertices(&expected.corners, vertices, mismatch, result);
        compare_texture(texture, surface.texture.as_deref(), result);
    } else {
        result.fail(missing, 1);
    }
}

fn compare_vertices(
    expected: &[stock::Vertex],
    actual: &[EffectVertex],
    geometry: &'static str,
    result: &mut Verification,
) {
    result.fail(
        geometry,
        usize::from(
            !expected
                .iter()
                .zip(actual)
                .all(|(a, b)| point(a.position, b.position)),
        ),
    );
    result.fail(
        "MAP-166 corner UV order differs",
        usize::from(!expected.iter().zip(actual).all(|(a, b)| a.uv == b.uv.to_array())),
    );
    result.fail(
        "MAP-166 alpha byte differs",
        usize::from(
            !expected
                .iter()
                .zip(actual)
                .all(|(a, b)| (a.argb >> 24) as u8 == b.colour[3]),
        ),
    );
}

pub(super) fn compare_texture(expected: Option<u32>, actual: Option<&str>, result: &mut Verification) {
    result.count("MAP-166 texture samples", 1);
    let matches = match actual {
        Some(tag) => super::input::frame_index(tag).is_some_and(|index| expected == Some(index)),
        None => expected.is_none(),
    };
    result.fail("MAP-166 texture frame differs", usize::from(!matches));
}
