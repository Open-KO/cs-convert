use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use super::*;

const CAMERA: Camera = Camera {
    eye: [0.0, 0.0, -10.0],
    look_at: [0.0, 0.0, 0.0],
    orientation: IDENTITY,
    near: 1.0,
    far: f32::INFINITY,
    fov: 0.5,
    aspect: None,
};
const ZERO_BOX: Bounds = Bounds {
    min: [0.0; 3],
    max: [0.0; 3],
};
const SHEET: Textures<'static> = Textures {
    count: 3,
    missing: &[],
};

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.00001, "{actual} != {expected}");
}

fn vector(actual: Vec3, expected: Vec3) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        near(actual, expected);
    }
}

fn with_kind(kind: PartKind<'_>) -> Part<'_> {
    Part {
        kind,
        common: Common {
            textures: SHEET,
            ..Common::default()
        },
    }
}

fn board() -> Part<'static> {
    with_kind(PartKind::Billboard(Billboard {
        count: 1,
        size: [2.0, 4.0],
        ..Billboard::default()
    }))
}

fn bundle<'a>(slots: &'a [Option<Part<'a>>]) -> Bundle<'a> {
    Bundle {
        slots,
        ..Bundle::default()
    }
}

fn started<'a>(bundle: Bundle<'a>, draws: &mut Draws<'_>) -> Instance<'a> {
    let mut instance = Instance::new(bundle, InstanceKind::Direct, draws).unwrap();
    instance.start();
    instance
}

fn bill(frame: &Frame) -> &QuadFrame {
    let Geometry::Billboards { quad: Some(quad), .. } = &frame.parts[0].geometry else {
        panic!("no board")
    };
    quad
}

fn particles(frame: &Frame) -> &[QuadFrame] {
    let Geometry::Particles(quads) = &frame.parts[0].geometry else {
        panic!("not particles")
    };
    quads
}

fn mesh_frame(frame: &Frame) -> &MeshFrame {
    let Geometry::Mesh(sections) = &frame.parts[0].geometry else {
        panic!("not a mesh")
    };
    &sections[0]
}

fn ground_frame(frame: &Frame) -> &GroundFrame {
    let Geometry::Ground(Some(ground)) = &frame.parts[0].geometry else {
        panic!("no ground")
    };
    ground
}

#[test]
fn t_conv_03_t_fxr_01_stock_turns_and_signed_rotation() {
    vector(apply(FORWARD, rotation(UP, FRAC_PI_2)), [1.0, 0.0, 0.0]);
    for d in [FORWARD, UP, [1.0, 0.0, 0.0]] {
        vector(apply(FORWARD, turn(d, Turn::Exact)), d);
    }
    for d in [[0.0, 0.0, -1.0], [0.0; 3], [0.00008, 0.0, -1.0]] {
        vector(apply(UP, turn(d, Turn::Quantized)), [0.0, -1.0, 0.0]);
        vector(apply(UP, turn(d, Turn::YFallback)), UP);
    }
    // 51e §1.9.6 (Q-1249): D = −z has the axis (0, 0, 1) × D = 0 and the angle π, so the axis becomes (0, 1, 0):
    // a half turn about y, x → −x, y → y, z → −z, which is diag(−1, 1, −1) and not the negation.
    let half = turn([0.0, 0.0, -1.0], Turn::YFallback);
    vector(half[0], [-1.0, 0.0, 0.0]);
    vector(half[1], UP);
    vector(half[2], [0.0, 0.0, -1.0]);
    // A zero D has the angle acos(0) = π/2: RotY(π/2) takes (x, y, z) to (z, y, −x) (51e §0).
    vector(
        apply([1.0, 2.0, 3.0], turn([0.0; 3], Turn::YFallback)),
        [3.0, 2.0, -1.0],
    );
    // An ordinary D keeps its axis in every mode. D = (0.6, 0, 0.8): the axis is (0, 0.6, 0), the angle has
    // cos 0.8 and sin 0.6, so x → (0.8, 0, −0.6), y → y, z → D.
    for mode in [Turn::Exact, Turn::Quantized, Turn::YFallback] {
        let ordinary = turn([0.6, 0.0, 0.8], mode);
        vector(ordinary[0], [0.8, 0.0, -0.6]);
        vector(ordinary[1], UP);
        vector(ordinary[2], [0.6, 0.0, 0.8]);
    }
    vector(
        apply(FORWARD, turn([0.00008, 0.0, 1.0], Turn::Quantized)),
        [0.0, 0.0, -1.0],
    );
    vector(
        apply(FORWARD, turn([0.0002, 0.0, 1.0], Turn::Quantized)),
        [0.0002, 0.0, 1.0],
    );
    vector(
        apply(FORWARD, turn([0.0002, 0.0, -1.0], Turn::Quantized)),
        [0.0002, 0.0, -1.0],
    );
}

#[test]
fn t_conv_03_t_fxr_03_bundle_lifecycle_and_capped_life() {
    let mut delayed = board();
    delayed.common.start_time = 0.5;
    let mut faded = board();
    faded.common.fade_in = 0.5;
    faded.common.fade_out = 0.5;
    let slots = [Some(faded), None, Some(delayed)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    assert_eq!(frame.parts[1].slot, 2);
    assert_eq!(frame.parts[1].state, State::Ready);
    assert_eq!(bill(&frame).corners[0].argb, 0x7fffffff);
    assert_eq!(fx.start_sound(8, CAMERA, 10.0), None);
    assert_eq!(fx.start_sound(8, CAMERA, 10.1), Some((8, [0.0; 3])));

    fx.start();
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    near(frame.clock, 0.5);
    near(frame.parts[0].clock, 0.5);
    assert_eq!(frame.parts[1].state, State::Live);
    assert_eq!(bill(&frame).corners[0].argb, u32::MAX);

    fx.stop();
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    assert_eq!(frame.state, State::Dying);
    assert_eq!(frame.parts[1].state, State::Dead);
    assert_eq!(bill(&frame).corners[0].argb, 0x7fffffff);
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    assert_eq!(frame.parts[0].state, State::Dead);
    assert!(matches!(
        frame.parts[0].geometry,
        Geometry::Billboards { quad: None, .. }
    ));
    assert_eq!(frame.state, State::Dying);
    assert_eq!(
        fx.advance(0.0, CAMERA, &(), &mut draws).unwrap().state,
        State::Dead
    );
    assert_eq!(fx.clock(), 0.0);

    let mut fx = started(
        Bundle {
            life: 40.0,
            ..bundle(&slots)
        },
        &mut draws,
    );
    assert_eq!(
        fx.advance(10.0, CAMERA, &(), &mut draws).unwrap().state,
        State::Live
    );
    assert_eq!(
        fx.advance(0.25, CAMERA, &(), &mut draws).unwrap().state,
        State::Dead
    );

    let slots = [Some(faded)];
    let mut fx = Instance::new(bundle(&slots), InstanceKind::Request, &mut draws).unwrap();
    fx.start();
    fx.advance(59.75, CAMERA, &(), &mut draws).unwrap();
    fx.stop();
    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    assert_eq!((frame.state, frame.clock), (State::Dead, 0.0));
}

#[test]
fn t_conv_03_t_fxr_03_capture_clock_rounds_starts_fades_and_board_indices() {
    // REF-014's decimal step, as parsed into the capture clock.
    let capture_dt = "0.033333333".parse::<f32>().unwrap();
    let mut delayed = board();
    delayed.common.start_time = 0.2;
    let mut fading = board();
    fading.common.life = 0.3;
    fading.common.fade_out = 0.5;
    fading.common.fps = 18.0;
    fading.common.textures.count = 8;
    let slots = [Some(fading), Some(delayed)];
    let mut draws = Draws::new(&[]);
    for (dt, starts) in [(capture_dt, 7), (1.0 / 30.0, 6)] {
        let mut fx = started(bundle(&slots), &mut draws);
        for tick in 1..=12 {
            let frame = fx.advance(dt, CAMERA, &(), &mut draws).unwrap();
            let delayed_state = if tick < starts { State::Ready } else { State::Live };
            assert_eq!(frame.parts[1].state, delayed_state);
            if dt == capture_dt {
                let fading_state = if tick < 10 { State::Live } else { State::Dying };
                assert_eq!(frame.parts[0].state, fading_state);
                if tick == 12 {
                    assert_eq!(bill(&frame).texture.index, Some(6));
                }
            }
        }
    }
}

#[test]
fn t_conv_03_t_fxr_04_spread_draws_gravity_spin_and_fade() {
    let p = Particle {
        capacity: 1,
        burst: 1,
        no_thinning: true,
        emission: Emission::Spread { degrees: 180.0 },
        emit_direction: FORWARD,
        spawn_max: [4.0, 0.0, 0.0],
        life: [0.5, 1.5],
        size: [2.0, 4.0],
        speed: 2.0,
        gravity: 4.0,
        spin: PI,
        texture_spin: PI,
        growth: [2.0, -8.0],
        ..Particle::default()
    };
    let mut part = with_kind(PartKind::Particle(p));
    part.common.fade_in = 0.5;
    part.common.fade_out = 0.5;
    part.common.fps = 2.0;
    part.common.textures.count = 2;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[50, 50, 0, 1, 0, 0, 25, 99, 75]);
    let mut fx = started(bundle(&slots), &mut draws);
    assert_eq!(draws.consumed(), 2);
    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    let q = particles(&frame)[0];
    vector(q.centre, [1.0, 0.0, 0.0]);
    vector(q.corners[0].position, [-0.5, 1.5, 0.0]);
    assert_eq!(q.corners[0].uv, [0.0, 0.0]);
    assert_eq!(q.corners[0].argb, 0x00ffffff);
    assert_eq!(q.texture.index, Some(1));
    assert_eq!(q.size, [3.0, 3.0]);
    assert_eq!(draws.consumed(), 7);

    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    let q = particles(&frame)[0];
    // A spread of −90° with a positive 1 radian roll, followed by 90° axis spin.
    let centre = [0.841471, -0.5403023, 0.0];
    vector(q.centre, centre);
    vector(q.corners[0].position, [centre[0], centre[1] - 2.0, 0.0]);
    assert_eq!(q.size, [4.0, 0.0]);
    assert_eq!(q.corners[0].argb, u32::MAX);
    assert_eq!(q.texture.index, Some(0));
    fx.stop_immediate(&mut draws).unwrap();
    assert_eq!(draws.consumed(), 9);
    assert_eq!(fx.state(), State::Dead);
}

#[test]
fn t_conv_03_t_fxr_04_gather_keyed_particle_recycles_and_does_not_scale_speed() {
    let p = Particle {
        capacity: 1,
        burst: 1,
        no_thinning: true,
        emission: Emission::Gather {
            point: [8.0, 0.0, 0.0],
        },
        emit_direction: FORWARD,
        spawn_min: [1.0, 0.0, 0.0],
        spawn_max: [1.0, 0.0, 0.0],
        life: [0.5; 2],
        size: [1.0, 2.0],
        speed: 4.0,
        spin: 2.0 * PI,
        colour_keys: Some(&[0x7f123456]),
        ..Particle::default()
    };
    let slots = [Some(with_kind(PartKind::Particle(p)))];
    let mut draws = Draws::new(&[0, 0, 40, 50, 60, 70, 50, 12, 34, 56, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let mut fx = started(bundle(&slots), &mut draws);
    fx.placement.scale = 2.0;
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    let q = particles(&frame)[0];
    assert_eq!(q.corners[0].argb, 0x7f123456);
    assert_eq!(q.size, [2.0; 2]);
    vector(q.centre, [2.0, 0.0, 0.0]);

    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    let q = particles(&frame)[0];
    assert_eq!(q.corners[0].argb, u32::MAX);
    vector(q.centre, [0.0, 3.0, 0.0]);
    assert!(particles(&fx.advance(0.25, CAMERA, &(), &mut draws).unwrap()).is_empty());
    assert_eq!(draws.consumed(), 7);
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    assert_eq!(particles(&frame)[0].size, [3.0; 2]);
    vector(particles(&frame)[0].centre, [-2.0, 0.0, 0.0]);
    assert_eq!(draws.consumed(), 10);

    fx.stop_immediate(&mut draws).unwrap();
    fx.start();
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    vector(particles(&frame)[0].centre, [0.0, -2.0, 0.0]);
    fx.stop();
    for _ in 0..2 {
        let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
        assert_eq!(frame.parts[0].state, State::Dying);
    }
    assert_eq!(draws.consumed(), 17);
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    assert_eq!(frame.parts[0].state, State::Dead);
    assert_eq!(draws.consumed(), 19);
}

#[test]
fn t_conv_03_t_fxr_04_fifo_reuse_reset_order_and_zero_limit() {
    let slots = [Some(with_kind(PartKind::Particle(Particle {
        capacity: 3,
        burst: 1,
        interval: 0.5,
        emission: Emission::Gather { point: [0.0; 3] },
        life: [0.25, 1.5],
        size: [1.0, 3.0],
        ..Particle::default()
    })))];
    let values = [
        0, 0, 80, 0, 80, 0, // Initial reset.
        0, 0, 0, 80, 0, // Emit and retire slot 0.
        0, 0, 0, 0, 0, 0, 0, 0, 0, // Emit 1, 2, 0.
        80, 0, // Retire slot 1 while the thinning limit is zero.
        80, 0, 80, 25, 80, 50, // Reset in order 1, 2, 0.
        0, 0, 0, 0, 0, 0, // Emit slots 1 and 2.
    ];
    let mut draws = Draws::new(&values);
    let mut fx = started(bundle(&slots), &mut draws);
    assert_eq!(draws.consumed(), 6);
    for expected in [&[0][..], &[], &[1], &[1], &[1, 2], &[1, 2], &[0, 1, 2]] {
        let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
        assert!(
            particles(&frame)
                .iter()
                .map(|q| q.index)
                .eq(expected.iter().copied())
        );
    }
    assert_eq!(draws.consumed(), 20);

    let camera = Camera {
        eye: [0.0, 0.0, -29.5],
        ..CAMERA
    };
    let frame = fx.advance(0.25, camera, &(), &mut draws).unwrap();
    assert!(particles(&frame).is_empty());
    assert_eq!(draws.consumed(), 22);

    fx.stop_immediate(&mut draws).unwrap();
    assert_eq!(draws.consumed(), 28);
    fx.start();
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    let [quad] = particles(&frame) else {
        panic!("expected one particle")
    };
    assert_eq!(quad.index, 1);
    assert_eq!(quad.size, [1.0; 2]);
    fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    assert_eq!(particles(&frame)[1].index, 2);
    assert_eq!(particles(&frame)[1].size, [1.5; 2]);
    assert_eq!(draws.consumed(), values.len());
}

#[test]
fn t_conv_03_t_fxr_04_draw_validation_is_atomic_and_thinning_uses_bundle_position() {
    let slots = [Some(with_kind(PartKind::Particle(Particle {
        capacity: 3,
        burst: 2,
        emission: Emission::Spread { degrees: 0.0 },
        emit_direction: FORWARD,
        life: [2.0; 2],
        size: [2.0; 2],
        ..Particle::default()
    })))];
    let mut draws = Draws::new(&[0, 0, 0, 0, 0, 0, 0, 5, 10, 15, 360]);
    let mut fx = started(bundle(&slots), &mut draws);
    fx.placement.position = [100.0, 0.0, 0.0];
    let eye_at = |d: f32| Camera {
        eye: [100.0, 0.0, -d],
        ..CAMERA
    };
    let frame = fx.advance(0.5, eye_at(40.0), &(), &mut draws).unwrap();
    assert!(particles(&frame).is_empty());
    assert_eq!(draws.consumed(), 6);

    assert_eq!(
        fx.advance(0.5, eye_at(20.0), &(), &mut draws),
        Err(Error::DrawOutOfRange {
            index: 10,
            value: 360,
            upper: 360
        })
    );
    assert_eq!(draws.consumed(), 6);
    near(fx.clock(), 0.5);

    let values = [359, 25, 50, 75, 358, 50, 75, 99];
    let mut retry = Draws::new(&values);
    let frame = fx.advance(0.5, eye_at(20.0), &(), &mut retry).unwrap();
    assert_eq!(
        particles(&frame).iter().map(|q| q.index).collect::<Vec<_>>(),
        [0, 1]
    );
    near(frame.clock, 1.0);
    assert_eq!(retry.consumed(), 8);
    assert_eq!(
        fx.stop_immediate(&mut retry),
        Err(Error::MissingDraw { index: 8, upper: 100 })
    );
    assert_eq!(fx.state(), State::Live);
}

fn shape<'a>(sections: &'a [ShapeSection<'a>]) -> Shape<'a> {
    Shape {
        bounds: ZERO_BOX,
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
        position_keys: None,
        rotation_keys: None,
        scale_keys: None,
        sections,
    }
}

#[test]
fn t_conv_03_t_fxr_04_emitter_shape_centre_motion_and_local_spawn_scale() {
    let keys = [[0.0; 3], [4.0, 0.0, 0.0]];
    let emitter = Shape {
        bounds: Bounds {
            min: [0.0; 3],
            max: [2.0, 0.0, 0.0],
        },
        scale: [2.0, 3.0, 4.0],
        position_keys: Some(crate::joints::Keys {
            values: &keys,
            rate: 30.0,
        }),
        ..shape(&[])
    };
    let mut part = with_kind(PartKind::Particle(Particle {
        capacity: 2,
        burst: 1,
        emitter: Some((&emitter, 1.0)),
        life: [2.0; 2],
        size: [1.0; 2],
        emission: Emission::Gather { point: [0.0; 3] },
        emit_direction: FORWARD,
        spawn_min: FORWARD,
        spawn_max: FORWARD,
        ..Particle::default()
    }));
    part.common.offset = UP;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[0; 10]);
    let mut fx = started(
        Bundle {
            depends_on_target_size: true,
            ..bundle(&slots)
        },
        &mut draws,
    );
    fx.placement = Placement {
        position: [10.0, 0.0, 0.0],
        scale: 12.0,
        target_scale: 3.0,
        ..Placement::default()
    };
    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    vector(particles(&frame)[0].centre, [22.0, 1.0, 4.0]);
    assert_eq!(particles(&frame)[0].size, [3.0; 2]);
    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    vector(particles(&frame)[0].centre, [22.0, 1.0, 4.0]);
    vector(particles(&frame)[1].centre, [32.0, 1.0, 0.0]);
    assert_eq!(draws.consumed(), 10);
}

#[test]
fn t_conv_03_t_fxr_05_facing_board_grows_and_is_pulled_past_the_eye() {
    let mut part = with_kind(PartKind::Billboard(Billboard {
        count: 2,
        size: [2.0, 4.0],
        growth: [1.0, 1.0],
        grow_acceleration: [2.0, -2.0],
        camera_pull: 2.0,
        loop_frames: true,
        ..Billboard::default()
    }));
    part.common.offset = [0.0, 0.0, -1.0];
    part.common.velocity = [0.0, 0.0, 1.0];
    part.common.acceleration = [0.0, 0.0, -2.0];
    part.common.fps = 8.0;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    fx.placement.scale = 2.0;
    let camera = Camera {
        eye: [0.0, 0.0, -2.0],
        ..CAMERA
    };
    let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
    assert!(matches!(
        frame.parts[0].geometry,
        Geometry::Billboards { count: 2, .. }
    ));
    let q = bill(&frame);
    vector(q.centre, [0.0, 0.0, 0.2]);
    assert_eq!(q.size, [6.0, 8.0]);
    vector(q.corners[0].position, [-3.0, 4.0, 0.2]);
    assert_eq!(q.texture.index, Some(1));
    let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
    assert_eq!(bill(&frame).size, [9.0, 7.0]);
}

#[test]
fn t_conv_03_t_fxr_05_screen_turn_and_scaled_upright_double_roll() {
    let camera = Camera {
        eye: [0.0, 0.0, -5.0],
        look_at: [0.0, 0.0, 0.0],
        ..CAMERA
    };
    // Q-1255: the turning axis is the orientation's quaternion vector part, so an identity orientation does not
    // turn and a quarter turn about z turns about z at sin(π/4) of the rate.
    let quarter = rotation(FORWARD, FRAC_PI_2);
    let axis = quaternion_vector(quarter);
    vector(axis, [0.0, 0.0, axis[2]]);
    near(axis[2].abs(), FRAC_PI_4.sin());
    let turned = rotation(
        FORWARD,
        FRAC_PI_2 + axis[2].signum() * FRAC_PI_4.sin() * FRAC_PI_2,
    );
    let mut draws = Draws::new(&[]);
    let mut corner = |orientation: Option<Basis>, turning: bool| {
        let mut screen = with_kind(PartKind::Billboard(Billboard {
            count: 1,
            size: [2.0, 4.0],
            orientation,
            turning,
            on_screen: true,
            on_ground: true,
            ..Billboard::default()
        }));
        screen.common.offset = [0.0, 0.0, 2.0];
        let slots = [Some(screen)];
        let mut fx = started(bundle(&slots), &mut draws);
        fx.placement.scale = 9.0;
        // The turn angle grows 50 rad/s: π/2 after π/100 s.
        let frame = fx.advance(PI / 100.0, camera, &(), &mut draws).unwrap();
        vector(bill(&frame).centre, [0.0, 0.0, -1.995]);
        bill(&frame).corners[0].position
    };
    vector(corner(None, true), corner(None, false));
    vector(corner(Some(quarter), true), corner(Some(turned), false));

    let mut upright = with_kind(PartKind::Billboard(Billboard {
        count: 1,
        size: [2.0, 4.0],
        upright: true,
        ..Billboard::default()
    }));
    upright.common.spin[0] = PI;
    let slots = [Some(upright)];
    let mut fx = started(bundle(&slots), &mut draws);
    fx.placement.scale = 2.0;
    let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
    vector(bill(&frame).corners[0].position, [2.0, -4.0, 0.0]);
}

#[test]
fn t_conv_03_t_fxr_05_upright_billboard_grounding_preserves_each_edge_height() {
    struct Slope;
    impl Scene for Slope {
        fn terrain_height(&self, x: f32, z: f32) -> Option<f32> {
            Some(x + 2.0 * z)
        }
    }
    let mut part = board();
    part.kind = PartKind::Billboard(Billboard {
        count: 1,
        size: [2.0, 4.0],
        on_ground: true,
        upright: true,
        ..Billboard::default()
    });
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    let frame = fx.advance(0.25, CAMERA, &Slope, &mut draws).unwrap();
    let q = bill(&frame);
    vector(q.corners[3].position, [-1.0, -0.9, 0.0]);
    vector(q.corners[2].position, [1.0, 1.1, 0.0]);
    near(q.corners[0].position[1] - q.corners[3].position[1], 4.0);
    near(q.corners[1].position[1] - q.corners[2].position[1], 4.0);
}

#[test]
fn t_conv_03_t_fxr_06_mesh_parent_animation_flipbook_scroll_and_face_camera() {
    let sections = [ShapeSection {
        pivot: [1.0, 0.0, 0.0],
        bounds: ZERO_BOX,
        textures: SHEET,
    }];
    let scaled = [[1.0, 2.0, 1.0], [3.0, 2.0, 1.0]];
    let positions = [[0.0; 3], [0.0, 4.0, 0.0]];
    let shape = Shape {
        position_keys: Some(crate::joints::Keys {
            values: &positions,
            rate: 30.0,
        }),
        scale_keys: Some(crate::joints::Keys {
            values: &scaled,
            rate: 30.0,
        }),
        ..shape(&sections)
    };
    let mut part = with_kind(PartKind::Mesh(Mesh {
        shape: &shape,
        shape_fps: 1.0,
        base_scale: None,
        growth: [1.0, 0.0, 0.0],
        grow_acceleration: [2.0, 0.0, 0.0],
        uv_scroll: [1.0, -0.5],
        loop_shape: true,
        loop_frames: true,
        face_camera: true,
        blink_fade: false,
    }));
    part.common.offset = [1.0, 0.0, 0.0];
    part.common.spin[2] = PI;
    part.common.fps = 5.0;
    part.common.fade_in = 1.0;
    part.common.material.blended = false;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    let camera = Camera {
        eye: [11.0, 0.0, 0.0],
        ..CAMERA
    };
    let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
    let m = mesh_frame(&frame);
    // 51e §1.9.6 (Q-1248): D = +z turns onto the view direction (−1, 0, 0), so after the roll (x → y, y → −x)
    // x → y, y → −z and z → −x. The translation (1, 0, 0) does not turn.
    vector(m.centre, [1.0, 4.0, -2.0]);
    vector(basis(m.matrix)[0], [0.0, 4.0, 0.0]);
    vector(basis(m.matrix)[1], [0.0, 0.0, -2.0]);
    vector(basis(m.matrix)[2], [-2.0, 0.0, 0.0]);
    vector(m.scale, [2.0, 2.0, 1.0]);
    near(m.shape_frame, 0.5);
    let v = m.vertex([1.0, 0.0, 1.0], [0.25, 0.5]);
    vector(v.position, [-1.0, 8.0, -2.0]);
    assert_eq!(v.uv, [0.75, 0.25]);
    assert_eq!(v.argb, 0x7fffffff);
    assert!(m.material.blended);
    assert_eq!(m.texture.index, Some(2));
    near(m.lod_distance, 5.477226);

    let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
    let m = mesh_frame(&frame);
    vector(m.scale, [5.0, 2.0, 1.0]);
    assert_eq!(m.texture.index, Some(2));
    assert_eq!(m.argb, u32::MAX);
    let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
    let m = mesh_frame(&frame);
    near(m.shape_frame, -0.5);
    vector(shape.sample(m.shape_frame).point([0.0; 3]), [0.0, -2.0, 0.0]);
    vector(shape.sample(1.5).point([0.0; 3]), [0.0, 4.0, 0.0]);
    assert!(!m.material.blended);
}

// 51e §1.9.6 (Q-1248): the face_camera turn carries the horizontal part of D onto the camera's horizontal view
// direction (look-at point minus eye). It is measured from D alone: the part's position does not count and a spin
// about y is kept.
#[test]
fn t_conv_03_t_fxr_06_mesh_face_camera_turns_d_onto_the_view_direction_and_keeps_a_y_spin() {
    let sections = [ShapeSection {
        pivot: [0.0; 3],
        bounds: ZERO_BOX,
        textures: SHEET,
    }];
    let shape = shape(&sections);
    let mesh = |spin: f32| {
        let mut part = with_kind(PartKind::Mesh(Mesh {
            shape: &shape,
            shape_fps: 0.0,
            base_scale: Some([2.0, 3.0, 4.0]),
            growth: [0.0; 3],
            grow_acceleration: [0.0; 3],
            uv_scroll: [0.0; 2],
            loop_shape: false,
            loop_frames: false,
            face_camera: true,
            blink_fade: false,
        }));
        part.common.spin[1] = spin;
        part
    };
    // The view direction is (0, −5, 10): horizontally +z. D = (1, 0, 0), so the face turn is the quarter turn
    // about y that takes x → z and z → −x.
    let camera = Camera {
        eye: [0.0, 5.0, -10.0],
        ..CAMERA
    };
    // Both positions are off the camera's axis, on either side of it: from the first the eye lies towards
    // (−3, 0, −14), from the second towards (6, 0, −9).
    for position in [[3.0, 0.0, 4.0], [-6.0, 2.0, -1.0]] {
        let placed = |part| {
            let slots = [Some(part)];
            let mut draws = Draws::new(&[]);
            let mut fx = Instance::new(bundle(&slots), InstanceKind::Direct, &mut draws).unwrap();
            fx.placement = Placement {
                position,
                direction: [1.0, 0.0, 0.0],
                ..Placement::default()
            };
            fx.start();
            let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
            mesh_frame(&frame).matrix
        };
        // No spin. Turn(+z → D): x → −z, z → x. Face turn: x → z, z → −x. Together x → x and z → z: the
        // shape's +z ends along the view direction, away from the eye; the scale (2, 3, 4) is in world axes.
        let m = placed(mesh(0.0));
        vector(basis(m)[0], [2.0, 0.0, 0.0]);
        vector(basis(m)[1], [0.0, 3.0, 0.0]);
        vector(basis(m)[2], [0.0, 0.0, 4.0]);
        vector(origin(m), position);
        // Spin π rad/s about y at clock 0.5: Euler takes x → −z, z → x, and the two turns after it cancel as
        // above. The quarter turn of the spin stays: the shape's +z ends along +x, a quarter turn from the view
        // direction, not along it.
        let m = placed(mesh(PI));
        vector(basis(m)[0], [0.0, 0.0, -4.0]);
        vector(basis(m)[1], [0.0, 3.0, 0.0]);
        vector(basis(m)[2], [2.0, 0.0, 0.0]);
        vector(origin(m), position);
    }
}

// 51e §1.9.6 step 3 (Q-1249): the mesh part's turn replaces a zero axis by (0, 1, 0), for the rotation and the
// translation, so a bundle pointing along −z is turned half round about y and is not reflected.
#[test]
fn t_conv_03_t_fxr_06_mesh_part_facing_minus_z_takes_a_half_turn_about_y() {
    let sections = [ShapeSection {
        pivot: [0.0; 3],
        bounds: ZERO_BOX,
        textures: SHEET,
    }];
    let shape = shape(&sections);
    let placed = |direction: Vec3, velocity: Vec3| {
        let mut part = with_kind(PartKind::Mesh(Mesh {
            shape: &shape,
            shape_fps: 0.0,
            base_scale: Some([2.0, 3.0, 4.0]),
            growth: [0.0; 3],
            grow_acceleration: [0.0; 3],
            uv_scroll: [0.0; 2],
            loop_shape: false,
            loop_frames: false,
            face_camera: false,
            blink_fade: false,
        }));
        part.common.velocity = velocity;
        let slots = [Some(part)];
        let mut draws = Draws::new(&[]);
        let mut fx = Instance::new(bundle(&slots), InstanceKind::Direct, &mut draws).unwrap();
        fx.placement = Placement {
            position: [10.0, 20.0, 30.0],
            direction,
            ..Placement::default()
        };
        fx.start();
        let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
        mesh_frame(&frame).matrix
    };
    // D = −z. The half turn about y takes x → −x and z → −z; the scale (2, 3, 4) is in world axes. The negation
    // would give y → (0, −3, 0).
    let m = placed([0.0, 0.0, -1.0], [0.0; 3]);
    vector(basis(m)[0], [-2.0, 0.0, 0.0]);
    vector(basis(m)[1], [0.0, 3.0, 0.0]);
    vector(basis(m)[2], [0.0, 0.0, -4.0]);
    vector(origin(m), [10.0, 20.0, 30.0]);
    // D = (0.00008, 0, −1) has the axis (0, 0.00008, 0), which truncates to zero, and the angle π − 0.00008: the
    // turn about y by it takes z → (sin, 0, cos) = D and x → (cos, 0, −sin) = (−1, 0, −0.00008), each then
    // scaled by (2, 3, 4) in world axes.
    let m = placed([0.00008, 0.0, -1.0], [0.0; 3]);
    vector(basis(m)[0], [-2.0, 0.0, -0.00032]);
    vector(basis(m)[1], [0.0, 3.0, 0.0]);
    vector(basis(m)[2], [0.00016, 0.0, -4.0]);
    // The translation takes the same turn: velocity (2, 4, 6) for 0.5 s is the position (1, 2, 3), turned to
    // (−1, 2, −3) and added to P. The negation would give (9, 18, 27).
    let m = placed([0.0, 0.0, -1.0], [2.0, 4.0, 6.0]);
    vector(origin(m), [9.0, 22.0, 27.0]);
    // An ordinary D is as before. D = (1, 0, 0): Turn(+z → D) takes x → −z, z → x, and the position to
    // (3, 2, −1); the scale (2, 3, 4) is in world axes.
    let m = placed([1.0, 0.0, 0.0], [2.0, 4.0, 6.0]);
    vector(basis(m)[0], [0.0, 0.0, -4.0]);
    vector(basis(m)[1], [0.0, 3.0, 0.0]);
    vector(basis(m)[2], [2.0, 0.0, 0.0]);
    vector(origin(m), [13.0, 22.0, 29.0]);
}

#[test]
fn t_conv_03_t_fxr_06_mesh_flipbook_accumulates_visible_steps_across_restart() {
    let sections = [ShapeSection {
        pivot: [0.0; 3],
        bounds: Bounds {
            min: [-1.0, -1.0, -0.95],
            max: [1.0, 1.0, 0.95],
        },
        textures: Textures { count: 7, ..SHEET },
    }];
    let shape = shape(&sections);
    let mut part = with_kind(PartKind::Mesh(Mesh {
        shape: &shape,
        shape_fps: 0.0,
        base_scale: None,
        growth: [0.0; 3],
        grow_acceleration: [0.0; 3],
        uv_scroll: [0.0; 2],
        loop_shape: false,
        loop_frames: true,
        face_camera: false,
        blink_fade: false,
    }));
    part.common.fps = 18.0;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    fx.placement.scale = 4.0;
    let dt = "0.033333333".parse().unwrap();
    let camera = Camera {
        far: 100.0,
        aspect: Some(1.0),
        ..CAMERA
    };
    for _ in 0..29 {
        fx.advance(dt, camera, &(), &mut draws).unwrap();
    }
    let slope = (camera.fov * 0.5).tan();
    let x = 10.0 * slope + 5.2 * slope.hypot(1.0);
    let outside = Camera {
        eye: [-x, 0.0, -10.0],
        look_at: [-x, 0.0, 0.0],
        ..camera
    };
    let frame = fx.advance(dt, outside, &(), &mut draws).unwrap();
    assert!(matches!(&frame.parts[0].geometry, Geometry::Mesh(parts) if parts.is_empty()));
    fx.stop_immediate(&mut draws).unwrap();
    fx.start();
    let frame = fx.advance(dt, camera, &(), &mut draws).unwrap();
    assert_eq!(mesh_frame(&frame).texture.index, Some(4));
}

#[test]
fn t_conv_03_t_fxr_06_blink_fade_is_only_kept_on_direct_loads() {
    let sections = [ShapeSection {
        pivot: [0.0; 3],
        bounds: ZERO_BOX,
        textures: SHEET,
    }];
    let shape = shape(&sections);
    let mut part = with_kind(PartKind::Mesh(Mesh {
        shape: &shape,
        shape_fps: 0.0,
        base_scale: Some([1.0; 3]),
        growth: [0.0; 3],
        grow_acceleration: [0.0; 3],
        uv_scroll: [0.0; 2],
        loop_shape: false,
        loop_frames: false,
        face_camera: false,
        blink_fade: true,
    }));
    part.common.show_time = 1.0;
    part.common.hide_time = 0.5;
    part.common.fade_in = 0.25;
    part.common.fade_out = 0.25;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    let frame = fx.advance(0.875, CAMERA, &(), &mut draws).unwrap();
    assert_eq!(mesh_frame(&frame).argb, 0x7fffffff);
    let frame = fx.advance(0.125, CAMERA, &(), &mut draws).unwrap();
    assert!(!frame.parts[0].shown);
    assert!(matches!(&frame.parts[0].geometry, Geometry::Mesh(sections) if sections.is_empty()));
    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    assert!(frame.parts[0].shown);
    assert_eq!(mesh_frame(&frame).argb, 0x00ffffff);
    fx.stop();
    assert_eq!(
        fx.advance(0.0, CAMERA, &(), &mut draws).unwrap().parts[0].state,
        State::Dead
    );

    let mut copy = Instance::new(bundle(&slots), InstanceKind::Copy, &mut draws).unwrap();
    copy.start();
    let frame = copy.advance(1.0, CAMERA, &(), &mut draws).unwrap();
    assert!(frame.parts[0].shown);
    assert_eq!(mesh_frame(&frame).argb, u32::MAX);
}

#[test]
fn t_conv_03_t_fxr_07_ground_fan_samples_a_slope_and_caches_heights() {
    struct Slope(Cell<u32>);
    impl Scene for Slope {
        fn terrain_height(&self, x: f32, z: f32) -> Option<f32> {
            self.0.set(self.0.get() + 1);
            Some(x + 2.0 * z)
        }

        fn walkable_surfaces(&self, _x: f32, _z: f32) -> Vec<f32> {
            vec![50.0]
        }
    }
    let slope = Slope(Cell::new(0));
    let ground = Ground {
        size: [2.0, 4.0],
        growth: [2.0, -8.0],
        lift: 0.2,
        loop_frames: true,
        on_objects: true,
    };
    let mut part = with_kind(PartKind::Ground(ground));
    part.common.spin[1] = 2.0 * PI;
    part.common.offset = [1.0, 10.0, 2.0];
    part.common.fps = 16.0;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let mut fx = Instance::new(bundle(&slots), InstanceKind::Copy, &mut draws).unwrap();
    fx.placement = Placement {
        position: [3.0, 9.0, 5.0],
        direction: [-1.0, 0.0, 0.0],
        scale: 2.0,
        ..Placement::default()
    };
    fx.start();
    let frame = fx.advance(0.25, CAMERA, &slope, &mut draws).unwrap();
    let g = ground_frame(&frame);
    assert_eq!(g.size, [5.0, 4.0]);
    // The floor at 50 is out of reach of the origin at 9: the board lies on the terrain, without 51e's 0.1.
    vector(g.centre, [4.0, 18.2, 7.0]);
    vector(g.vertices[1].position, [2.0, 21.2, 9.5]);
    assert_eq!(g.vertices[0].uv, [0.5, 0.5]);
    assert_eq!(g.vertices[1].uv, [0.0, 1.0]);
    assert_eq!(g.vertices[1], g.vertices[9]);
    assert_eq!(g.texture.index, Some(1));
    assert_eq!(slope.0.get(), 10);
    let frame = fx.advance(0.0, CAMERA, &slope, &mut draws).unwrap();
    assert_eq!(g, ground_frame(&frame));
    assert_eq!(slope.0.get(), 10);

    // A direct board reaching the floor rests on it; its file flag still gives it the object UVs.
    let mut direct = started(bundle(&slots), &mut draws);
    direct.placement.position = [0.0, 49.8, 0.0];
    let frame = direct.advance(0.5, CAMERA, &slope, &mut draws).unwrap();
    let g = ground_frame(&frame);
    near(g.vertices[1].position[1], 50.2);
    assert_eq!(g.size[1], 0.0);
    assert_eq!(g.vertices[0].uv, [0.98, 0.98]);
    assert_eq!(g.vertices[2].uv, [0.0, 0.98]);
}

#[test]
fn t_conv_03_t_fxr_08_transparent_queue_keeps_capacity_and_sort_order() {
    let mut pass = TransparentPass::default();
    assert!(pass.submit(0, 2.0, 0));
    assert!(pass.submit(0, 4.0, 1));
    assert!(pass.submit(0x1000, -2.0, 2));
    assert!(pass.submit(0, 4.0, 3));
    for index in 4..1024 {
        assert!(pass.submit(0, 1.0, index));
    }
    assert!(!pass.submit(0x1000, 100.0, 1024));
    let order = pass.into_sorted().collect::<Vec<_>>();
    assert_eq!(&order[..5], &[2, 1, 3, 0, 4]);
    assert_eq!(order.len(), 1024);
}

fn owner() -> PlugOwner {
    PlugOwner {
        world: matrix(IDENTITY, [10.0, 0.0, 0.0]),
        moving: true,
        weapon_effects: true,
    }
}

#[test]
fn t_conv_03_t_fxr_09_plug_composes_joint_and_owner_and_restarts_periodically() {
    let mut part = board();
    part.common.life = 1.0;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let entry = PlugEntry {
        joint: 0,
        offset: [0.0, 0.0, 2.0],
        direction: FORWARD,
        scale: 2.0,
        behaviour: Behaviour::Periodic,
        costume: false,
    };
    let mut plug = Attachment::new(bundle(&slots), entry, &mut draws).unwrap();
    let joints = [matrix(rotation(UP, FRAC_PI_2), [1.0, 2.0, 3.0])];
    let frame = plug
        .advance(0.5, &joints, owner(), CAMERA, &(), &mut draws)
        .unwrap()
        .unwrap();
    vector(frame.bundle.placement.position, [13.0, 2.0, 3.0]);
    vector(frame.bundle.placement.direction, [1.0, 0.0, 0.0]);
    assert_eq!(bill(&frame.bundle).size, [4.0, 8.0]);
    plug.advance(0.5, &joints, owner(), CAMERA, &(), &mut draws)
        .unwrap();
    for dt in [4.5, 0.25] {
        plug.advance(dt, &joints, owner(), CAMERA, &(), &mut draws)
            .unwrap();
    }
    let frame = plug
        .advance(0.125, &joints, owner(), CAMERA, &(), &mut draws)
        .unwrap()
        .unwrap();
    assert_eq!(frame.bundle.state, State::Dead);
    let frame = plug
        .advance(0.125, &joints, owner(), CAMERA, &(), &mut draws)
        .unwrap()
        .unwrap();
    assert_eq!(frame.bundle.state, State::Live);
    near(frame.bundle.clock, 0.125);
    assert!(
        plug.advance(0.25, &[], owner(), CAMERA, &(), &mut draws)
            .unwrap()
            .is_none()
    );

    let entry = PlugEntry {
        behaviour: Behaviour::Moving,
        costume: true,
        ..entry
    };
    let mut plug = Attachment::new(bundle(&slots), entry, &mut draws).unwrap();
    let stopped = PlugOwner {
        moving: false,
        ..owner()
    };
    let frame = plug
        .advance(0.25, &joints, stopped, CAMERA, &(), &mut draws)
        .unwrap()
        .unwrap();
    assert!(!frame.visible);
    near(frame.bundle.clock, 0.25);
    let off = PlugOwner {
        weapon_effects: false,
        ..owner()
    };
    let frame = plug
        .advance(0.25, &joints, off, CAMERA, &(), &mut draws)
        .unwrap()
        .unwrap();
    assert!(!frame.visible);
}

#[test]
fn t_conv_03_t_fxr_09_glow_layers_and_two_tail_draw_streams() {
    let mut part = board();
    part.common.fps = 1.0;
    let skin = [Some(part)];
    let tails = [Some(board())];
    let bounds = Bounds {
        min: [-2.0, 0.0, 0.0],
        max: [2.0, 2.0, 4.0],
    };
    let mesh = GlowMesh {
        bounds,
        first_normal: UP,
    };
    let mut draws = [
        Draws::new(&[150]),
        Draws::new(&[0, 25, 49, 1, 2, 3]),
        Draws::new(&[49, 0, 25, 7, 8, 9]),
    ];
    let mut glow = Glow::new(bundle(&skin), bundle(&tails), mesh, &mut draws).unwrap();
    let world = matrix(rotation(UP, FRAC_PI_2), [10.0, 3.0, 5.0]);
    let frame = glow.advance(0.5, world, true, CAMERA, &(), &mut draws).unwrap();
    near(frame.skin_clock, 0.5);
    let layers = frame.layers.unwrap();
    assert_eq!(
        layers.map(|layer| layer.texture.index),
        [Some(2), Some(0), Some(1)]
    );
    vector(origin(layers[0].matrix), [10.0, 3.0, 5.0]);
    vector(origin(layers[1].matrix), [10.0, 3.007, 5.0]);
    vector(origin(layers[2].matrix), [10.0, 2.993, 5.0]);
    vector(basis(layers[1].matrix)[2], [0.9961947, 0.0, 0.0871557]);
    vector(basis(layers[2].matrix)[2], [0.9961947, 0.0, -0.0871557]);
    vector(frame.tails[0].placement.position, [11.0, 4.0, 4.04]);
    vector(frame.tails[1].placement.position, [12.96, 3.5, 5.0]);
    for tail in &frame.tails {
        vector(tail.placement.direction, FORWARD);
    }
    near(frame.tails[0].placement.target_scale, 4.2);
    assert_eq!(draws.map(|cursor| cursor.consumed()), [1, 3, 3]);
    let frame = glow.advance(0.5, world, false, CAMERA, &(), &mut draws).unwrap();
    assert!(!frame.visible);
    assert!(frame.layers.is_none());
    near(frame.tails[1].clock, 1.0);
    assert_eq!(draws.map(|cursor| cursor.consumed()), [1, 6, 6]);
}

#[test]
fn t_conv_03_t_fxr_09_weapon_glow_element_ties_trail_threshold_and_hit() {
    let mut item = WeaponItem {
        class: 110,
        effect_column: 30_765,
        extension_effect: 94,
        extension_has_base: true,
        damage: [2, 2, 2, 100],
        magic_kind: 0,
    };
    assert_eq!(
        item.visuals().unwrap(),
        WeaponVisuals {
            glow: 30,
            tail: Some(31),
            trail_argb: 0xffff00ff,
            hit: Some(96),
        }
    );
    item.damage = [1, 2, 2, 3];
    item.magic_kind = 6;
    let visuals = item.visuals().unwrap();
    assert_eq!((visuals.glow, visuals.trail_argb), (40, 0xffffff00));
    item.damage[2] = 3;
    assert_eq!(item.visuals().unwrap().glow, 50);
    // Q-1896: no fire, ice or lightning damage gives a staff no glow and no tail; the trail and hit stay.
    item.damage = [0, 0, 0, 3];
    let visuals = item.visuals().unwrap();
    assert_eq!(
        (visuals.glow, visuals.tail, visuals.trail_argb, visuals.hit),
        (0, None, 0xffff00ff, Some(96))
    );
    item.damage = [1, 2, 3, 3];
    item.class = 50;
    assert_eq!(item.visuals().unwrap().glow, 94);
    item.extension_has_base = false;
    assert_eq!(item.visuals().unwrap().glow, 30);
    assert_eq!(weapon_hit_effect(None, Some(item)).unwrap(), Some(96));
    let right = WeaponItem {
        extension_effect: 0,
        ..item
    };
    assert_eq!(weapon_hit_effect(Some(right), Some(item)).unwrap(), None);
}

const SOURCE: Entity = Entity {
    id: 1,
    position: [0.0; 3],
    facing: FORWARD,
    bounds: ZERO_BOX,
    object: false,
    joint: None,
    height: 0.0,
    radius: 0.0,
};

#[test]
fn t_conv_03_t_fxr_10_straight_slow_sweep_arc_and_line_trail() {
    let slots = [Some(board())];
    let bundle = Bundle {
        speed: 4.0,
        ..bundle(&slots)
    };
    let point = Destination::Point([0.0, 0.0, 5.0]);
    let mut draws = Draws::new(&[]);
    for motion in [
        Motion::Straight,
        Motion::StraightSlow,
        Motion::Homing,
        Motion::HomingByRatio,
    ] {
        let mut request = Request::new(bundle, 432, motion, SOURCE, point, CAMERA, &mut draws).unwrap();
        let frame = request.advance(0.5, None, None, CAMERA, &(), &mut draws).unwrap();
        vector(frame.bundle.placement.position, [0.0, 0.0, 2.0]);
    }

    // §5.4 (Q-1256): rows 10064 and 10201 started on a target more than 6 m away draw the trail; at most 6 m
    // behind while under 6 m has been travelled, then a tail 6 × remaining ÷ (total − 6) that ends at 0.
    let target = |z| Destination::Target {
        entity: Entity {
            id: 2,
            position: [0.0, 0.0, z],
            ..SOURCE
        },
        // Joint 0 without a joint pose: the entity's position (height 0).
        joint: 0,
    };
    for id in [10064, 10201] {
        let mut request = Request::new(
            bundle,
            id,
            Motion::Straight,
            SOURCE,
            target(10.0),
            CAMERA,
            &mut draws,
        )
        .unwrap();
        let frame = request.advance(0.5, None, None, CAMERA, &(), &mut draws).unwrap();
        assert_eq!(
            frame.trail,
            Some([([0.0, 0.0, 2.0], 0xfffa8d10), ([0.0; 3], 0xfffa4614)])
        );
        let frame = request.advance(1.5, None, None, CAMERA, &(), &mut draws).unwrap();
        vector(frame.trail.unwrap()[1].0, [0.0, 0.0, 5.0]);
        let frame = request.advance(0.5, None, None, CAMERA, &(), &mut draws).unwrap();
        assert_eq!(frame.trail, None);
    }
    for (id, destination) in [(10064, target(6.0)), (10201, point), (432, target(10.0))] {
        let mut request = Request::new(
            bundle,
            id,
            Motion::Straight,
            SOURCE,
            destination,
            CAMERA,
            &mut draws,
        )
        .unwrap();
        let frame = request.advance(0.5, None, None, CAMERA, &(), &mut draws).unwrap();
        assert_eq!(frame.trail, None, "{id}");
    }

    let mut request = Request::new(bundle, 432, Motion::Sweep, SOURCE, point, CAMERA, &mut draws).unwrap();
    vector(request.instance.placement.position, [25.0, 0.0, 10.0]);
    let frame = request.advance(0.5, None, None, CAMERA, &(), &mut draws).unwrap();
    vector(frame.bundle.placement.position, [23.0, 0.0, 10.0]);

    let mut request = Request::new(
        bundle,
        432,
        Motion::Arc { speed: 2.828427 },
        SOURCE,
        point,
        CAMERA,
        &mut draws,
    )
    .unwrap();
    let frame = request.advance(0.5, None, None, CAMERA, &(), &mut draws).unwrap();
    vector(frame.bundle.placement.position, [0.0, -0.225, 1.0]);
    let frame = request.advance(0.5, None, None, CAMERA, &(), &mut draws).unwrap();
    vector(frame.bundle.placement.position, [0.0, -2.9, 2.0]);
}

#[test]
fn t_conv_03_t_fxr_10_target_motion_refreshes_joint_and_height_and_self_facing() {
    let slots = [Some(board())];
    let bundle = Bundle {
        speed: 4.0,
        depends_on_target_size: true,
        ..bundle(&slots)
    };
    let target = Entity {
        id: 2,
        joint: Some([0.0, 0.0, 4.0]),
        height: 12.0,
        radius: 10.0,
        bounds: Bounds {
            min: [-1.0, 2.0, 3.0],
            max: [1.0, 6.0, 5.0],
        },
        ..SOURCE
    };
    let mut draws = Draws::new(&[]);
    for motion in [Motion::Homing, Motion::HomingByRatio] {
        let dest = Destination::Target {
            entity: target,
            joint: 2,
        };
        let mut request = Request::new(bundle, 234, motion, SOURCE, dest, CAMERA, &mut draws).unwrap();
        near(request.instance.placement.target_scale, 16.0);
        vector(request.instance.placement.direction, FORWARD);
        let latest = Entity {
            joint: Some([4.0, 0.0, 0.0]),
            ..target
        };
        let frame = request
            .advance(0.5, None, Some(latest), CAMERA, &(), &mut draws)
            .unwrap();
        vector(frame.bundle.placement.position, [2.0, 0.0, 0.0]);
    }

    let dest = Destination::Target {
        entity: target,
        joint: -1,
    };
    let mut request = Request::new(
        bundle,
        234,
        Motion::Float { kind: 6 },
        SOURCE,
        dest,
        CAMERA,
        &mut draws,
    )
    .unwrap();
    let frame = request
        .advance(0.25, None, Some(target), CAMERA, &(), &mut draws)
        .unwrap();
    vector(frame.bundle.placement.position, [1.04, 14.0, 4.0]);
    vector(frame.bundle.placement.direction, [1.0, 0.0, 0.0]);

    let dest = Destination::Target {
        entity: SOURCE,
        joint: -1,
    };
    let mut request = Request::new(bundle, 234, Motion::Fixed, SOURCE, dest, CAMERA, &mut draws).unwrap();
    let latest = Entity {
        facing: [-1.0, 0.5, 0.0],
        ..SOURCE
    };
    let frame = request
        .advance(0.25, Some(latest), Some(latest), CAMERA, &(), &mut draws)
        .unwrap();
    vector(frame.bundle.placement.direction, [-1.0, 0.0, 0.0]);
    near(frame.bundle.placement.target_scale, 1.0);
    request.instance.stop();
    let moved = Entity {
        bounds: Bounds {
            min: [4.0; 3],
            max: [6.0; 3],
        },
        ..latest
    };
    let frame = request
        .advance(0.25, None, Some(moved), CAMERA, &(), &mut draws)
        .unwrap();
    vector(frame.bundle.placement.position, [0.0; 3]);
}

#[test]
fn t_conv_03_t_fxr_12_shake_delay_phase_bands_eye_floor_and_fixed_camera() {
    let bundle = Bundle {
        quake_delay: Some(0.25),
        ..Bundle::default()
    };
    let mut shake = Shake::default();
    assert!(!shake.schedule(bundle, 0, ShakeHit::LocalPlayer).unwrap());
    let far = ShakeHit::EnemyArea {
        eligible_zone: true,
        distance: 4.1,
        radius: 3.0,
    };
    assert!(!shake.schedule(bundle, 255, far).unwrap());
    assert!(shake.schedule(bundle, 255, ShakeHit::LocalPlayer).unwrap());
    assert_eq!(shake.advance(1.0 / 6.0, false).unwrap(), ShakeFrame::default());
    let start = shake.advance(1.0 / 12.0, false).unwrap();
    assert_eq!(start.phase, Some(0.0));
    assert_eq!(start.eye_delta, 0.0);
    assert_eq!(start.apply(CAMERA, Some(1.0)), CAMERA);
    assert!(shake.schedule(bundle, 255, ShakeHit::LocalPlayer).unwrap());

    let raised = shake.advance(1.0 / 6.0, false).unwrap();
    near(raised.phase.unwrap(), PI / 6.0);
    near(raised.eye_offset, -1.2158542);
    near(raised.eye_delta, raised.eye_offset);
    let camera = raised.apply(CAMERA, Some(-1.0));
    near(camera.eye[1], -1.0);
    near(camera.look_at[1], -2.4317083);
    let next = shake.advance(1.0 / 6.0, false).unwrap();
    near(next.phase.unwrap(), PI / 3.0);
    near(next.eye_offset, 0.0);
    near(next.eye_delta, 1.2158542);
    near(next.apply(CAMERA, None).eye[1], 1.2158542);
    let next = shake.advance(0.25, false).unwrap();
    near(next.phase.unwrap(), PI / 2.0);
    near(next.eye_offset, 0.4377075);
    let next = shake.advance(1.125, false).unwrap();
    near(next.phase.unwrap(), PI);
    let end = shake.advance(0.25, false).unwrap();
    near(end.phase.unwrap(), 3.25 * PI);
    assert_eq!(shake.advance(0.25, false).unwrap(), ShakeFrame::default());

    assert!(shake.schedule(bundle, 255, ShakeHit::LocalPlayer).unwrap());
    assert_eq!(shake.advance(0.25, true).unwrap().phase, None);
    assert_eq!(shake.advance(0.25, false).unwrap().phase, None);

    assert!(shake.schedule(bundle, 255, ShakeHit::LocalPlayer).unwrap());
    assert_eq!(shake.advance(0.25, false).unwrap().eye_delta, 0.0);
    let restarted = shake.advance(0.25, false).unwrap();
    near(restarted.eye_delta, restarted.eye_offset - end.eye_offset);
}

#[test]
fn t_conv_03_t_fxr_02_pools_and_bursts_consume_draws_in_stock_slot_order() {
    let p = Particle {
        capacity: 1,
        burst: 1,
        no_thinning: true,
        emission: Emission::Gather { point: [0.0; 3] },
        emit_direction: FORWARD,
        life: [5.0; 2],
        size: [1.0, 11.0],
        spawn_max: [10.0; 3],
        ..Particle::default()
    };
    let mut first = with_kind(PartKind::Particle(p));
    first.common.textures.missing = &[0];
    let mut second = first;
    second.common.material.blended = false;
    let slots = [Some(first), None, Some(second)];
    let mut draws = Draws::new(&[3, 20, 4, 80, 10, 20, 30, 40, 50, 60]);
    let mut fx = started(bundle(&slots), &mut draws);
    assert_eq!(draws.consumed(), 4);
    let frame = fx.advance(0.25, CAMERA, &(), &mut draws).unwrap();
    let q = particles(&frame)[0];
    assert_eq!(q.size, [3.0; 2]);
    assert_eq!(q.centre, [3.0, 2.0, 1.0]);
    assert_eq!(
        q.texture,
        TextureFrame {
            index: Some(0),
            textured: false
        }
    );
    assert!(matches!(&frame.parts[1].geometry, Geometry::Particles(quads) if quads.is_empty()));
    assert_eq!(draws.consumed(), 10);
}

#[test]
fn t_conv_03_t_fxr_10_object_centres_and_missing_joint_fallback() {
    let slots = [Some(board())];
    let mut draws = Draws::new(&[]);
    let source = Entity {
        object: true,
        bounds: Bounds {
            min: [0.0, 0.0, -2.0],
            max: [2.0, 4.0, 2.0],
        },
        joint: Some([99.0; 3]),
        ..SOURCE
    };
    let target = Entity {
        id: 2,
        position: [1.0, 0.0, 4.0],
        height: 4.0,
        ..SOURCE
    };
    let dest = Destination::Target {
        entity: target,
        joint: 4,
    };
    let mut request = Request::new(
        bundle(&slots),
        42,
        Motion::Fixed,
        source,
        dest,
        CAMERA,
        &mut draws,
    )
    .unwrap();
    vector(request.instance.placement.position, [1.0, 2.0, 0.0]);
    vector(request.instance.placement.direction, FORWARD);
    let frame = request
        .advance(0.25, None, None, CAMERA, &(), &mut draws)
        .unwrap();
    vector(frame.bundle.placement.position, [1.0, 2.0, 4.0]);
    let object = Entity {
        id: 2,
        bounds: Bounds {
            min: [2.0, 4.0, 6.0],
            max: [4.0, 6.0, 8.0],
        },
        ..source
    };
    let frame = request
        .advance(0.25, None, Some(object), CAMERA, &(), &mut draws)
        .unwrap();
    vector(frame.bundle.placement.position, [3.0, 5.0, 7.0]);
}

/// 51e 1.8 culling: out past far + radius, or at −radius or less from any frustum plane. The near plane
/// sits at near ÷ (2 − near ÷ far); the side planes are normalised.
#[test]
fn a_sphere_is_culled_against_the_far_distance_and_the_frustum() {
    // tan(fov / 2) = 0.5 and aspect 2: the side planes have slope 1, the top and bottom 0.5.
    let camera = Camera {
        eye: [0.0; 3],
        look_at: [0.0, 0.0, 1.0],
        orientation: IDENTITY,
        near: 1.0,
        far: 100.0,
        fov: 2.0 * 0.5_f32.atan(),
        aspect: Some(2.0),
    };
    let ahead = [0.0, 0.0, 50.0];
    for (distance, visible) in [(101.0, true), (102.0, true), (103.0, false), (150.0, false)] {
        assert_eq!(
            camera.sphere_visible(ahead, 2.0, distance),
            visible,
            "distance {distance}"
        );
    }
    // Without an aspect only the distance counts.
    let behind = [0.0, 0.0, -50.0];
    assert!(
        Camera {
            aspect: None,
            ..camera
        }
        .sphere_visible(behind, 1.0, 50.0)
    );
    assert!(!camera.sphere_visible(behind, 1.0, 50.0));
    // Near plane at 1 ÷ 1.99 = 0.5025, so with radius 0.1 the centre must be past 0.4025.
    for (z, visible) in [(0.41, true), (0.40, false), (0.39, false)] {
        assert_eq!(
            camera.sphere_visible([0.0, 0.0, z], 0.1, 0.0),
            visible,
            "near {z}"
        );
    }
    // The far plane, tested here apart from the distance check.
    for (z, visible) in [(100.05, true), (100.2, false)] {
        assert_eq!(camera.sphere_visible([0.0, 0.0, z], 0.1, 0.0), visible, "far {z}");
    }
    // Sides: (10 − |x|) ÷ √2 > −1, so |x| < 11.414 at z = 10.
    for (x, visible) in [(11.3, true), (-11.3, true), (11.5, false), (-11.5, false)] {
        assert_eq!(
            camera.sphere_visible([x, 0.0, 10.0], 1.0, 0.0),
            visible,
            "side {x}"
        );
    }
    // Top and bottom: (5 − |y|) ÷ √1.25 > −1, so |y| < 6.118 at z = 10.
    for (y, visible) in [(6.0, true), (-6.0, true), (6.2, false), (-6.2, false)] {
        assert_eq!(
            camera.sphere_visible([0.0, y, 10.0], 1.0, 0.0),
            visible,
            "top {y}"
        );
    }
    // A sphere exactly −radius from a plane is out. With no field of view and near = far = 1 the planes
    // are z = 1 (near and far) and x = 0, y = 0, so the distances are exact.
    let flat = Camera {
        near: 1.0,
        far: 1.0,
        fov: 0.0,
        aspect: Some(1.0),
        ..camera
    };
    for (centre, visible) in [
        ([0.0, 0.0, 0.75], true),
        ([0.0, 0.0, 0.5], false),
        ([0.0, 0.0, 1.5], false),
        ([0.25, 0.0, 0.75], true),
        ([0.5, 0.0, 0.75], false),
        ([0.0, -0.5, 0.75], false),
    ] {
        assert_eq!(flat.sphere_visible(centre, 0.5, 0.0), visible, "{centre:?}");
    }
}

struct Slope;

impl Scene for Slope {
    fn terrain_height(&self, x: f32, z: f32) -> Option<f32> {
        Some(x + 2.0 * z)
    }
}

#[test]
fn a_scene_stands_on_its_terrain_unless_it_says_otherwise() {
    assert_eq!(().terrain_height(1.0, 2.0), None);
    assert_eq!(standing_height(&(), 1.0, 2.0, 100.0), None);
    assert!(().walkable_surfaces(1.0, 2.0).is_empty());
    assert!(().sphere_visible([0.0; 3], 1.0));
    assert_eq!(standing_height(&Slope, 1.0, 2.0, 100.0), Some(5.0));
}

/// FXR-061A (Q-2348): the surface nearest the terrain counts when it is within reach; a roof, a floor overhead or a
/// surface below the terrain never does.
#[test]
fn t_fxr_061a_a_board_stands_on_the_floor_within_reach_and_never_on_a_roof() {
    struct Floors(Vec<f32>);
    impl Scene for Floors {
        fn terrain_height(&self, _x: f32, _z: f32) -> Option<f32> {
            Some(10.0)
        }

        fn walkable_surfaces(&self, _x: f32, _z: f32) -> Vec<f32> {
            self.0.clone()
        }
    }
    let stone_and_roof = Floors(vec![16.0, 10.3, 9.0]);
    assert_eq!(standing_height(&stone_and_roof, 0.0, 0.0, 10.5), Some(10.3));
    assert_eq!(standing_height(&stone_and_roof, 0.0, 0.0, 10.2), Some(10.0));
    assert_eq!(standing_height(&Floors(vec![16.0]), 0.0, 0.0, 10.5), Some(10.0));
    assert_eq!(standing_height(&Floors(vec![16.0]), 0.0, 0.0, 16.0), Some(16.0));
    assert_eq!(standing_height(&Floors(vec![9.0]), 0.0, 0.0, 10.5), Some(10.0));
}

#[test]
fn a_texture_index_is_kept_only_in_range() {
    let textures = Textures {
        count: 3,
        missing: &[1],
    };
    for (index, frame) in [
        (0, (Some(0), true)),
        (1, (Some(1), false)),
        (2, (Some(2), true)),
        (3, (None, false)),
        (7, (None, false)),
    ] {
        let got = textures.sample(index);
        assert_eq!((got.index, got.textured), frame, "{index}");
    }
}

/// 51e 1.9.2: a part with a life stops at min(life, 10) + fade_in.
#[test]
fn a_part_stops_after_its_fade_in_and_life() {
    let mut timed = board();
    timed.common.life = 2.0;
    timed.common.fade_in = 1.0;
    timed.common.fade_out = 5.0;
    let slots = [Some(timed)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    assert_eq!(
        fx.advance(2.5, CAMERA, &(), &mut draws).unwrap().parts[0].state,
        State::Live
    );
    assert_eq!(
        fx.advance(1.0, CAMERA, &(), &mut draws).unwrap().parts[0].state,
        State::Dying
    );
}

/// 51e 1.9.1: only a dying game bundle with life 0 ends when its clock passes 60 s.
#[test]
fn only_a_dying_request_ends_after_sixty_seconds() {
    let mut lasting = board();
    lasting.common.fade_out = 30.0;
    let slots = [Some(lasting)];
    let mut draws = Draws::new(&[]);
    // A direct bundle with life 0 carries on past 60 s.
    let mut fx = started(bundle(&slots), &mut draws);
    assert_eq!(
        fx.advance(61.0, CAMERA, &(), &mut draws).unwrap().state,
        State::Live
    );
    // So does a request that is not dying.
    let mut fx = Instance::new(bundle(&slots), InstanceKind::Request, &mut draws).unwrap();
    fx.start();
    assert_eq!(
        fx.advance(61.0, CAMERA, &(), &mut draws).unwrap().state,
        State::Live
    );
    // A dying request ends once its clock is past 60 s, not at 60 s.
    let mut fx = Instance::new(bundle(&slots), InstanceKind::Request, &mut draws).unwrap();
    fx.start();
    fx.advance(60.0, CAMERA, &(), &mut draws).unwrap();
    fx.stop();
    assert_eq!(
        fx.advance(0.0, CAMERA, &(), &mut draws).unwrap().state,
        State::Dying
    );
    assert_eq!(
        fx.advance(0.5, CAMERA, &(), &mut draws).unwrap().state,
        State::Dead
    );
}

#[test]
fn a_frame_time_must_be_finite_and_not_negative() {
    assert_eq!(check_dt(0.0), Ok(()));
    assert_eq!(check_dt(0.5), Ok(()));
    for dt in [-0.1, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(check_dt(dt), Err(Error::Invalid("frame time")), "{dt}");
    }
}

#[test]
fn the_public_turn_is_the_stock_turn() {
    let v = [0.123_456, -0.654_321, 0.3];
    assert_eq!(turn_basis(v, false), math::turn(v, Turn::Exact));
    assert_eq!(turn_basis(v, true), math::turn(v, Turn::Quantized));
    assert_ne!(turn_basis(v, false), turn_basis(v, true));
}

#[test]
fn errors_and_draws_describe_themselves() {
    assert_eq!(
        Error::MissingDraw { index: 2, upper: 5 }.to_string(),
        "missing draw 2 (range 0..5)"
    );
    assert_eq!(
        Error::DrawOutOfRange {
            index: 1,
            value: 9,
            upper: 4
        }
        .to_string(),
        "draw 1 is 9, outside 0..4"
    );
    assert_eq!(Error::Invalid("life").to_string(), "invalid effect life");
    assert_eq!(
        format!("{:?}", Draws::new(&[1, 2])),
        "Draws { values: [1, 2], consumed: 0, replaying: false }"
    );
}

/// One particle at the origin with no motion, life `life`, size 1, emitted on the first frame.
fn still_particle(life: f32) -> Particle<'static> {
    Particle {
        capacity: 1,
        burst: 1,
        no_thinning: true,
        emission: Emission::Spread { degrees: 0.0 },
        emit_direction: FORWARD,
        life: [life; 2],
        size: [1.0; 2],
        ..Particle::default()
    }
}

fn alphas(p: Particle<'_>, fade: [f32; 2], frames: usize) -> Vec<u32> {
    let mut part = with_kind(PartKind::Particle(p));
    [part.common.fade_in, part.common.fade_out] = fade;
    let slots = [Some(part)];
    let values = [0; 200];
    let mut draws = Draws::new(&values);
    let mut fx = started(bundle(&slots), &mut draws);
    (0..frames)
        .map(|_| {
            let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
            particles(&frame)
                .first()
                .map_or(u32::MAX, |q| q.corners[0].argb >> 24)
        })
        .collect()
}

/// 51e 1.9.3 step 6: alpha 255 t ÷ fade_in, then 255 until fade_in + life, then down over fade_out.
/// Step 1: the particle ends at fade_in + life + fade_out.
#[test]
fn a_particle_fades_in_holds_and_fades_out() {
    assert_eq!(
        alphas(still_particle(2.0), [1.0, 2.0], 10),
        [0, 127, 255, 255, 255, 255, 255, 191, 127, 63]
    );
    // A fade-in and life whose product passes their sum: at t = 5.5, (7 − 5.5) ÷ 2.
    assert_eq!(alphas(still_particle(3.0), [2.0, 2.0], 12)[11], 191);
    // No fade-in: full alpha from the start.
    assert_eq!(alphas(still_particle(1.0), [0.0, 0.0], 1), [255]);
}

/// Step 6 with colour keys: key int(t × 100 ÷ life), used as stored.
#[test]
fn a_keyed_particle_takes_the_key_for_its_age() {
    let keys: Vec<u32> = (0..100).collect();
    let p = Particle {
        colour_keys: Some(&keys),
        ..still_particle(2.0)
    };
    let slots = [Some(with_kind(PartKind::Particle(p)))];
    let values = [0; 200];
    let mut draws = Draws::new(&values);
    let mut fx = started(bundle(&slots), &mut draws);
    let argb: Vec<u32> = (0..3)
        .map(|_| particles(&fx.advance(0.5, CAMERA, &(), &mut draws).unwrap())[0].corners[0].argb)
        .collect();
    assert_eq!(argb, [0, 25, 50]);
}

/// Distance thinning: the limit is max_particles × (30 − d) ÷ 30, truncated, from 10 m on; at 0 none are drawn.
#[test]
fn particles_thin_out_from_ten_metres() {
    let p = Particle {
        no_thinning: false,
        ..still_particle(5.0)
    };
    let slots = [Some(with_kind(PartKind::Particle(p)))];
    for (eye, drawn) in [(5.0, 1), (9.9, 1), (10.0, 0), (20.0, 0)] {
        let values = [0; 200];
        let mut draws = Draws::new(&values);
        let mut fx = started(bundle(&slots), &mut draws);
        let camera = Camera {
            eye: [0.0, 0.0, -eye],
            ..CAMERA
        };
        let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
        assert_eq!(particles(&frame).len(), drawn, "{eye}");
    }
}

/// Step 3 with upright: RotY by the 51a 5.5 yaw rule for d = eye − W, which turns +z away from the eye,
/// except along z (d.x = 0, unguarded) where it ends half a turn off, toward the eye.
#[test]
fn an_upright_particle_turns_about_y_toward_the_eye() {
    let p = Particle {
        upright: true,
        ..still_particle(5.0)
    };
    let slots = [Some(with_kind(PartKind::Particle(p)))];
    for (eye, forward) in [
        ([5.0, 3.0, 0.0], [-1.0, 0.0, 0.0]),
        ([-5.0, 3.0, 0.0], [1.0, 0.0, 0.0]),
        ([3.0, 3.0, 4.0], [-0.6, 0.0, -0.8]),
        ([-3.0, 3.0, -4.0], [0.6, 0.0, 0.8]),
        ([0.0, 3.0, 5.0], [0.0, 0.0, 1.0]),
        ([0.0, 3.0, -5.0], [0.0, 0.0, -1.0]),
        ([0.0, 7.0, 0.0], [0.0, 0.0, 1.0]),
    ] {
        let values = [0; 200];
        let mut draws = Draws::new(&values);
        let mut fx = started(bundle(&slots), &mut draws);
        let camera = Camera { eye, ..CAMERA };
        let frame = fx.advance(0.5, camera, &(), &mut draws).unwrap();
        let q = particles(&frame)[0];
        vector(q.orientation[2], forward);
        vector(q.orientation[1], UP);
    }
}

/// Placement: with an effect scale the velocity is scaled too (spread, unlike gather). Drawing: the sort
/// distance is from the eye to the average of the first three corners.
#[test]
fn a_spread_particle_moves_at_the_scaled_speed_and_sorts_by_three_corners() {
    let p = Particle {
        speed: 1.0,
        ..still_particle(5.0)
    };
    let slots = [Some(with_kind(PartKind::Particle(p)))];
    let values = [0; 200];
    let mut draws = Draws::new(&values);
    let mut fx = started(bundle(&slots), &mut draws);
    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    // Corners (−0.5, 0.5), (0.5, 0.5), (0.5, −0.5) average (1/6, 1/6, 0), seen from (0, 0, −10).
    near(
        particles(&frame)[0].sort_distance,
        (100.0_f32 + 2.0 / 36.0).sqrt(),
    );
    let mut fx = started(bundle(&slots), &mut draws);
    fx.placement.scale = 2.0;
    fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    vector(particles(&frame)[0].centre, [0.0, 0.0, 1.0]);
}

/// 51e 5.5: an enemy-area hit shakes within the radius + 1 m.
#[test]
fn an_area_shake_reaches_one_metre_past_its_radius() {
    let bundle = Bundle {
        quake_delay: Some(0.25),
        ..Bundle::default()
    };
    for (distance, applies) in [(3.5, true), (4.0, true), (4.01, false)] {
        let mut shake = Shake::default();
        let hit = ShakeHit::EnemyArea {
            eligible_zone: true,
            distance,
            radius: 3.0,
        };
        assert_eq!(shake.schedule(bundle, 255, hit).unwrap(), applies, "{distance}");
    }
}

/// The phase runs on while it is below 3π: past 2π it still takes another step.
#[test]
fn a_shake_runs_until_its_phase_passes_three_half_turns() {
    let bundle = Bundle {
        quake_delay: Some(0.25),
        ..Bundle::default()
    };
    let mut shake = Shake::default();
    assert!(shake.schedule(bundle, 255, ShakeHit::LocalPlayer).unwrap());
    let phases: Vec<Option<f32>> = (0..6).map(|_| shake.advance(0.5, false).unwrap().phase).collect();
    // Due on the first frame at phase 0, then steps of 2π × 0.5 = π, none inside the slow band π/6..π/2.
    for (got, want) in phases.iter().zip([0.0, PI, 2.0 * PI, 3.0 * PI]) {
        near(got.unwrap(), want);
    }
    assert_eq!(phases[4..], [None, None]);
}

#[test]
fn a_plug_shows_unless_its_owner_hides_it() {
    let slots = [Some(board())];
    let mut draws = Draws::new(&[]);
    let joints = [matrix(IDENTITY, [0.0; 3])];
    for (behaviour, costume, moving, weapon_effects, visible) in [
        (Behaviour::Periodic, false, false, false, true),
        (Behaviour::Periodic, true, false, true, true),
        (Behaviour::Moving, false, true, false, true),
        (Behaviour::Moving, true, true, true, true),
        (Behaviour::Periodic, true, true, false, false),
        (Behaviour::Moving, false, false, true, false),
    ] {
        let entry = PlugEntry {
            joint: 0,
            offset: [0.0; 3],
            direction: FORWARD,
            scale: 1.0,
            behaviour,
            costume,
        };
        let mut plug = Attachment::new(bundle(&slots), entry, &mut draws).unwrap();
        let owner = PlugOwner {
            moving,
            weapon_effects,
            ..owner()
        };
        let frame = plug
            .advance(0.25, &joints, owner, CAMERA, &(), &mut draws)
            .unwrap()
            .unwrap();
        assert_eq!(
            frame.visible, visible,
            "{behaviour:?} {costume} {moving} {weapon_effects}"
        );
    }
    // A stopped plug's bundle is dying.
    let entry = PlugEntry {
        joint: 0,
        offset: [0.0; 3],
        direction: FORWARD,
        scale: 1.0,
        behaviour: Behaviour::Periodic,
        costume: false,
    };
    let mut plug = Attachment::new(bundle(&slots), entry, &mut draws).unwrap();
    plug.advance(0.25, &joints, owner(), CAMERA, &(), &mut draws)
        .unwrap();
    plug.stop();
    let frame = plug
        .advance(0.25, &joints, owner(), CAMERA, &(), &mut draws)
        .unwrap()
        .unwrap();
    assert_eq!(frame.bundle.state, State::Dying);
}

/// 51e 4: the glow is X with no column effect or no X; a staff takes the strongest of fire, ice and
/// lightning (ties to the earlier), and none of the three gives no glow; others take X with a base, else E.
#[test]
fn a_weapon_s_glow_follows_its_columns_and_damage() {
    let item = WeaponItem {
        class: 50,
        effect_column: 30_765,
        extension_effect: 94,
        extension_has_base: false,
        damage: [1, 2, 0, 0],
        magic_kind: 0,
    };
    let glow = |item: WeaponItem| item.visuals().unwrap().glow;
    assert_eq!(glow(item), 30);
    assert_eq!(
        glow(WeaponItem {
            extension_has_base: true,
            ..item
        }),
        94
    );
    assert_eq!(
        glow(WeaponItem {
            effect_column: 500,
            ..item
        }),
        94
    );
    assert_eq!(
        glow(WeaponItem {
            extension_effect: 0,
            ..item
        }),
        0
    );
    let staff = WeaponItem { class: 110, ..item };
    assert_eq!(
        glow(WeaponItem {
            damage: [5, 0, 0, 0],
            ..staff
        }),
        30
    );
    assert_eq!(
        glow(WeaponItem {
            damage: [3, 2, 5, 0],
            ..staff
        }),
        50
    );
    assert_eq!(
        glow(WeaponItem {
            damage: [3, 5, 5, 0],
            ..staff
        }),
        40
    );
    assert_eq!(
        glow(WeaponItem {
            damage: [0, 0, 0, 9],
            ..staff
        }),
        0
    );
}

/// 51e 4: glow layers add render flag 0x4; detail = distance × field of view; sort = distance + the mesh
/// box's height.
#[test]
fn glow_layers_add_their_flag_and_measure_from_the_eye() {
    let mut part = board();
    part.common.material.render_flags = 0x1;
    let skin = [Some(part)];
    let tails = [Some(board())];
    let mesh = GlowMesh {
        bounds: Bounds {
            min: [-2.0, 0.0, 0.0],
            max: [2.0, 2.0, 4.0],
        },
        first_normal: UP,
    };
    let mut draws = [Draws::new(&[0; 8]), Draws::new(&[0; 8]), Draws::new(&[0; 8])];
    let mut glow = Glow::new(bundle(&skin), bundle(&tails), mesh, &mut draws).unwrap();
    let world = matrix(IDENTITY, [10.0, 3.0, 5.0]);
    let frame = glow.advance(0.5, world, true, CAMERA, &(), &mut draws).unwrap();
    let distance = (100.0_f32 + 9.0 + 225.0).sqrt();
    for layer in frame.layers.unwrap() {
        assert_eq!(layer.material.render_flags, 0x5);
        near(layer.lod_distance, distance * CAMERA.fov);
        near(layer.sort_distance, distance + 2.0);
    }
}

/// 51e 1.9.5: the fan's centre and ring in the stated order; a vertex's height is read again whenever its
/// x or z changed; sort distance = eye to the average of the first four vertices + √(size_x² + size_z²).
#[test]
fn a_ground_board_lays_its_fan_on_the_terrain() {
    let ground = Ground {
        size: [2.0, 4.0],
        growth: [2.0, 0.0],
        lift: 0.5,
        loop_frames: true,
        on_objects: false,
    };
    let slots = [Some(with_kind(PartKind::Ground(ground)))];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    fx.placement.position = [10.0, 0.0, 20.0];
    // Where a character would stand (51e §1.9.5): the terrain itself, without the 0.1 of a billboard on the ground.
    let height = |x: f32, z: f32| x + 2.0 * z + 0.5;
    let ring = [
        [0.0, 0.0],
        [-0.5, -0.5],
        [-0.5, 0.0],
        [-0.5, 0.5],
        [0.0, 0.5],
        [0.5, 0.5],
        [0.5, 0.0],
        [0.5, -0.5],
        [0.0, -0.5],
        [-0.5, -0.5],
    ];
    for size_x in [3.0, 4.0] {
        let frame = fx.advance(0.5, CAMERA, &Slope, &mut draws).unwrap();
        let g = ground_frame(&frame);
        assert_eq!(g.size, [size_x, 4.0]);
        for (vertex, [x, z]) in g.vertices.iter().zip(ring) {
            let (x, z) = (10.0 + x * size_x, 20.0 + z * 4.0);
            vector(vertex.position, [x, height(x, z), z]);
        }
        let centre = g.vertices[..4]
            .iter()
            .fold([0.0; 3], |sum, v| add(sum, scale(v.position, 0.25)));
        near(
            g.sort_distance,
            length(sub(CAMERA.eye, centre)) + size_x.hypot(4.0),
        );
    }
}

fn one_board(b: Billboard, placement: Vec3, scale: f32, camera: Camera, scene: &impl Scene) -> QuadFrame {
    let slots = [Some(with_kind(PartKind::Billboard(Billboard {
        count: 1,
        size: [2.0, 4.0],
        ..b
    })))];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    fx.placement.position = placement;
    fx.placement.scale = scale;
    *bill(&fx.advance(0.25, camera, scene, &mut draws).unwrap())
}

/// 51e 1.9.4: away from the screen the corners are scaled in x and y by the effect scale.
#[test]
fn a_board_s_corners_take_the_effect_scale() {
    let q = one_board(Billboard::default(), [0.0; 3], 3.0, CAMERA, &());
    vector(q.corners[0].position, [-3.0, 6.0, 0.0]);
    vector(q.corners[2].position, [3.0, -6.0, 0.0]);
}

/// Upright: yaw = −atan2(Vx, −Vz), or ∓π/2 when Vz = 0 by the sign of Vx (Vx = 0 counting as positive).
#[test]
fn an_upright_board_takes_the_yaw_toward_the_eye() {
    let upright = Billboard {
        upright: true,
        ..Billboard::default()
    };
    for (eye, forward) in [
        ([5.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
        ([-5.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([0.0, 5.0, 0.0], [-1.0, 0.0, 0.0]),
        ([3.0, 0.0, 4.0], [-0.6, 0.0, -0.8]),
        ([-3.0, 0.0, -4.0], [0.6, 0.0, 0.8]),
    ] {
        let q = one_board(upright, [0.0; 3], 1.0, Camera { eye, ..CAMERA }, &());
        vector(q.orientation[2], forward);
    }
}

/// On the ground every corner rises by ground(centre) − (centre.y − V.y) + the first corner's scaled y,
/// which puts the lower edge on the ground. An on-screen board is never grounded.
#[test]
fn a_grounded_board_stands_its_lower_edge_on_the_ground() {
    let grounded = Billboard {
        on_ground: true,
        ..Billboard::default()
    };
    // Ground at (2, 3) is 2 + 6 + 0.1.
    let q = one_board(grounded, [2.0, 2.0, 3.0], 1.0, CAMERA, &Slope);
    let heights = q.corners.map(|corner| corner.position[1]);
    for (got, want) in heights.into_iter().zip([12.1, 12.1, 8.1, 8.1]) {
        near(got, want);
    }
    let on_screen = Billboard {
        on_screen: true,
        on_ground: true,
        ..Billboard::default()
    };
    let q = one_board(on_screen, [0.0; 3], 1.0, CAMERA, &Slope);
    vector(q.corners[0].position, [-1.0, 2.0, -8.995]);
}

fn plain_mesh<'a>(shape: &'a Shape<'a>) -> Mesh<'a> {
    Mesh {
        shape,
        shape_fps: 0.0,
        base_scale: None,
        growth: [0.0; 3],
        grow_acceleration: [0.0; 3],
        uv_scroll: [0.0; 2],
        loop_shape: false,
        loop_frames: false,
        face_camera: false,
        blink_fade: false,
    }
}

fn mesh_frames(part: Part<'_>, steps: &[f32], camera: Camera) -> Vec<Option<MeshFrame>> {
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    steps
        .iter()
        .map(|&dt| {
            let frame = fx.advance(dt, camera, &(), &mut draws).unwrap();
            let Geometry::Mesh(sections) = &frame.parts[0].geometry else {
                panic!("not a mesh")
            };
            sections.first().copied()
        })
        .collect()
}

/// 51e 1.9.6: shape frame = part clock × shape fps; past F − 1 it holds at F − 1, or with loop_shape
/// wraps by floor((frame + 1) ÷ F) × F. Four keys at 15 a second make F = 2.
#[test]
fn a_mesh_s_shape_frame_holds_or_wraps_past_its_last() {
    let values = [[0.0; 3]; 4];
    let sections = [ShapeSection {
        pivot: [0.0; 3],
        bounds: ZERO_BOX,
        textures: SHEET,
    }];
    let shape = Shape {
        position_keys: Some(crate::joints::Keys {
            rate: 15.0,
            values: &values,
        }),
        ..shape(&sections)
    };
    let held = Mesh {
        shape_fps: 4.0,
        ..plain_mesh(&shape)
    };
    let looped = Mesh {
        loop_shape: true,
        ..held
    };
    let frames = |mesh, steps: &[f32]| {
        mesh_frames(with_kind(PartKind::Mesh(mesh)), steps, CAMERA)
            .into_iter()
            .map(|frame| frame.unwrap().shape_frame)
            .collect::<Vec<f32>>()
    };
    assert_eq!(frames(held, &[0.125, 0.125, 0.25]), [0.5, 1.0, 1.0]);
    // At exactly F − 1 a looping shape stays; past it, 3 − floor(4 ÷ 2) × 2 = −1.
    assert_eq!(frames(looped, &[0.25, 0.5]), [1.0, -1.0]);
}

/// 51e 1.8: render flags gain 0x2 and 0x80; one texture never advances; without loop_frames the part is
/// not drawn once int(index) reaches the count.
#[test]
fn a_mesh_s_flip_book_stops_at_its_count_without_looping() {
    let one = [ShapeSection {
        pivot: [0.0; 3],
        bounds: ZERO_BOX,
        textures: Textures {
            count: 1,
            missing: &[],
        },
    }];
    let shape_one = shape(&one);
    let mut part = with_kind(PartKind::Mesh(plain_mesh(&shape_one)));
    part.common.fps = 1.0;
    part.common.material.render_flags = 0x1;
    for frame in mesh_frames(part, &[0.5, 1.0, 1.0], CAMERA) {
        let frame = frame.unwrap();
        assert_eq!(
            (frame.texture.index, frame.material.render_flags),
            (Some(0), 0x83)
        );
    }
    let two = [ShapeSection {
        textures: Textures {
            count: 2,
            missing: &[],
        },
        ..one[0]
    }];
    let shape_two = shape(&two);
    part.kind = PartKind::Mesh(plain_mesh(&shape_two));
    let indices: Vec<Option<u32>> = mesh_frames(part, &[0.5, 0.5, 0.5, 0.5], CAMERA)
        .into_iter()
        .map(|frame| frame.map(|frame| frame.texture.index.unwrap()))
        .collect();
    assert_eq!(indices, [Some(0), Some(1), Some(1), None]);
}

/// A blinking mesh that is not blended is blended during its fade-in only.
#[test]
fn a_blinking_mesh_blends_while_it_fades_in() {
    let sections = [ShapeSection {
        pivot: [0.0; 3],
        bounds: ZERO_BOX,
        textures: SHEET,
    }];
    let shape = shape(&sections);
    let mut part = with_kind(PartKind::Mesh(Mesh {
        blink_fade: true,
        ..plain_mesh(&shape)
    }));
    part.common.show_time = 1.0;
    part.common.hide_time = 0.5;
    part.common.fade_in = 0.25;
    part.common.fade_out = 0.25;
    part.common.material.blended = false;
    let blended: Vec<bool> = mesh_frames(part, &[0.125, 0.375], CAMERA)
        .into_iter()
        .map(|frame| frame.unwrap().material.blended)
        .collect();
    assert_eq!(blended, [true, false]);
}

/// 51e 1.8 culling radius: 1.5 × the section box's diagonal. A box whose sphere reaches 5.0 m past a side
/// plane (radius 5.11) is still drawn.
#[test]
fn a_mesh_section_is_culled_with_one_and_a_half_diagonals() {
    let sections = [ShapeSection {
        pivot: [0.0; 3],
        bounds: Bounds {
            min: [-1.0, -1.0, -0.95],
            max: [1.0, 1.0, 0.95],
        },
        textures: SHEET,
    }];
    let shape = shape(&sections);
    let part = with_kind(PartKind::Mesh(plain_mesh(&shape)));
    let camera = Camera {
        far: 100.0,
        aspect: Some(1.0),
        ..CAMERA
    };
    let slope = (camera.fov * 0.5).tan();
    for (past, drawn) in [(5.0, true), (5.2, false)] {
        let x = 10.0 * slope + past * slope.hypot(1.0);
        let aside = Camera {
            eye: [-x, 0.0, -10.0],
            look_at: [-x, 0.0, 0.0],
            ..camera
        };
        assert_eq!(mesh_frames(part, &[0.25], aside)[0].is_some(), drawn, "{past}");
    }
}

/// 51e 1.9.4: nothing is drawn while the frame is at or past the texture count, nor with no boards.
#[test]
fn a_board_draws_nothing_past_its_frames_or_with_no_boards() {
    let drawn = |b: Billboard, fps: f32| {
        let mut part = with_kind(PartKind::Billboard(Billboard {
            size: [2.0, 4.0],
            ..b
        }));
        part.common.fps = fps;
        let slots = [Some(part)];
        let mut draws = Draws::new(&[]);
        let mut fx = started(bundle(&slots), &mut draws);
        let frame = fx.advance(2.0, CAMERA, &(), &mut draws).unwrap();
        let Geometry::Billboards { count, quad } = &frame.parts[0].geometry else {
            panic!("not a billboard")
        };
        (*count, quad.is_some())
    };
    let one = Billboard {
        count: 1,
        ..Billboard::default()
    };
    // Frame int(2 × 1) = 2 of three textures, then int(2 × 2) = 4.
    assert_eq!(drawn(one, 1.0), (1, true));
    assert_eq!(drawn(one, 2.0), (0, false));
    assert_eq!(
        drawn(
            Billboard {
                loop_frames: true,
                ..one
            },
            2.0
        ),
        (1, true)
    );
    assert_eq!(drawn(Billboard::default(), 1.0), (0, false));
}

/// 51e 1.9.6: a stopped mesh part that does not blink plays its fade-out before it ends.
#[test]
fn a_stopped_mesh_fades_out_before_it_ends() {
    let sections = [ShapeSection {
        pivot: [0.0; 3],
        bounds: ZERO_BOX,
        textures: SHEET,
    }];
    let shape = shape(&sections);
    let mut part = with_kind(PartKind::Mesh(plain_mesh(&shape)));
    part.common.fade_in = 0.5;
    part.common.fade_out = 0.5;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[]);
    let mut fx = started(bundle(&slots), &mut draws);
    fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    fx.stop();
    let states: Vec<State> = (0..2)
        .map(|_| fx.advance(0.25, CAMERA, &(), &mut draws).unwrap().parts[0].state)
        .collect();
    assert_eq!(states, [State::Dying, State::Dead]);
}

/// 51e 1.9.3: the emitter shape's frame is part clock × emitter_shape_fps, modulo F.
#[test]
fn an_emitter_shape_runs_at_its_own_frame_rate() {
    let keys = [[0.0; 3], [4.0, 0.0, 0.0], [8.0, 0.0, 0.0], [12.0, 0.0, 0.0]];
    let emitter = Shape {
        bounds: Bounds {
            min: [0.0; 3],
            max: [2.0, 0.0, 0.0],
        },
        scale: [2.0, 3.0, 4.0],
        position_keys: Some(crate::joints::Keys {
            values: &keys,
            rate: 30.0,
        }),
        ..shape(&[])
    };
    let mut part = with_kind(PartKind::Particle(Particle {
        capacity: 1,
        burst: 1,
        no_thinning: true,
        emitter: Some((&emitter, 2.0)),
        life: [2.0; 2],
        size: [1.0; 2],
        emission: Emission::Gather { point: [0.0; 3] },
        emit_direction: FORWARD,
        spawn_min: FORWARD,
        spawn_max: FORWARD,
        ..Particle::default()
    }));
    part.common.offset = UP;
    let slots = [Some(part)];
    let mut draws = Draws::new(&[0; 10]);
    let mut fx = started(
        Bundle {
            depends_on_target_size: true,
            ..bundle(&slots)
        },
        &mut draws,
    );
    fx.placement = Placement {
        position: [10.0, 0.0, 0.0],
        scale: 12.0,
        target_scale: 3.0,
        ..Placement::default()
    };
    // Clock 0.5 × 2 = frame 1: the shape at x = 4, its box centre at 4 + 2 × 1, scaled by 3 from x = 10.
    let frame = fx.advance(0.5, CAMERA, &(), &mut draws).unwrap();
    vector(particles(&frame)[0].centre, [28.0, 1.0, 4.0]);
}
