use std::f64::consts::{FRAC_PI_2, TAU};

use ko_eval::{
    zone_collision::{Cell, Collision, Extra, Grid, Hit, PartTriangle, VisibleObject, pick_object},
    zone_motion::{Cloth, Flight, flag_matrix},
    zone_sky::{Argb, Change, Clock, CloudTextures, Date, Interpolator, SkyCycle, Stars},
};

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "{actual} differs from {expected}"
    );
}

#[test]
fn t_conv_03_map_104_camera_movement_and_arrival_use_winding() {
    // Vertical face at x = 2. Its stored normal faces toward negative x.
    let vertices = [[2.0, -1.0, 0.0], [2.0, -1.0, 4.0], [2.0, 3.0, 0.0]];
    let faces = std::array::from_fn(|i| if i == 0 { vec![[0, 1, 2]] } else { vec![] });
    let excluded = |_, _| {
        Some(Cell {
            kind: 2,
            faces: Some(&faces),
        })
    };
    let ordinary = |_, _| {
        Some(Cell {
            kind: 1,
            faces: Some(&faces),
        })
    };
    let make_grid = |cell| Grid::new(1, 1, &vertices, cell).unwrap();
    let look = [0.5, 0.0, 1.0];
    let eye = [3.5, 0.0, 1.0];
    let wall = [2.0, 0.0, 1.0];
    let direction = [1.0, 0.0, 0.0];
    let world = Collision {
        placement: make_grid(&excluded),
        extra: None,
    };
    assert_eq!(world.camera_eye(look, eye, 0.1), eye);
    assert_eq!(
        world.movement(look, direction, 3.0, &[]).unwrap(),
        Hit {
            distance: 1.5,
            point: wall,
            normal: [-1.0, 0.0, 0.0]
        }
    );
    assert_eq!(world.movement(look, direction, 1.5, &[]), None);
    assert_eq!(world.movement(eye, [-1.0, 0.0, 0.0], 3.0, &[]), None);
    // The ground pick front-tests the wall: seen from behind it is missed, and seen from the front it is steep and
    // faces the camera, so it is skipped.
    assert_eq!(world.pick_ground(eye, [-1.0, 0.0, 0.0]), None);
    assert_eq!(world.pick_ground(look, direction), None);

    let placement = make_grid(&ordinary);
    let world = Collision {
        placement,
        extra: None,
    };
    assert_eq!(world.camera_eye(look, eye, 0.1), wall);
    assert_eq!(world.camera_eye(look, eye, 0.75), eye);
    let position = [2.4, 0.0, 1.0];
    let facing = [-1.0, 0.0, 0.0];
    assert_eq!(world.arrival(position, facing, |_, _| 8.0), position);

    let world = Collision {
        placement,
        extra: Some(Extra {
            grid: placement,
            ordinary_face_count: 0,
        }),
    };
    assert_eq!(world.arrival(position, facing, |_, _| 8.0), [3.4, 8.0, 1.0]);

    // An empty extra mesh still enables the ordinary-face fallback.
    let empty = |_, _| None;
    let grid = Grid::new(1, 1, &[], &empty).unwrap();
    let world = Collision {
        placement,
        extra: Some(Extra {
            grid,
            ordinary_face_count: 1,
        }),
    };
    assert_eq!(world.arrival(position, facing, |_, _| 8.0), [3.4, 8.0, 1.0]);
    assert_eq!(
        world.arrival([6.0, 0.0, 6.0], facing, |_, _| 8.0),
        [6.0, 0.0, 6.0]
    );
}

#[test]
fn t_conv_03_map_104_visible_object_order_and_event_filter() {
    let empty = |_, _| None;
    let grid = Grid::new(1, 1, &[], &empty).unwrap();
    let world = Collision {
        placement: grid,
        extra: None,
    };
    let origin = [1.0, 1.0, 1.0];
    let direction = [1.0, 0.0, 0.0];
    let hit = |distance| Hit {
        distance,
        point: [1.0 + distance, 1.0, 1.0],
        normal: [-1.0, 0.0, 0.0],
    };
    let make_triangle = |distance| {
        [
            [1.0 + distance, 0.0, 0.0],
            [1.0 + distance, 0.0, 4.0],
            [1.0 + distance, 4.0, 0.0],
        ]
    };
    let collisions = [1.0, 2.0, 0.5].map(make_triangle);
    let parts = collisions.map(|vertices| PartTriangle {
        vertices,
        two_sided: false,
    });
    let objects = std::array::from_fn::<_, 3, _>(|i| VisibleObject {
        index: 4 + i,
        event_id: [3, 1, 0][i],
        centre: origin,
        radius: 2.0,
        camera_distance: [10.0, 6.0, 5.0][i],
        collision: &collisions[i..=i],
        parts: &parts[i..=i],
    });
    assert_eq!(world.movement(origin, direction, 3.0, &objects), Some(hit(2.0)));
    assert_eq!(
        pick_object(origin, direction, &objects, false),
        Some((6, hit(0.5)))
    );
    assert_eq!(
        pick_object(origin, direction, &objects, true),
        Some((4, hit(1.0)))
    );
}

#[test]
fn t_conv_03_map_139_flag_mesh_and_wave() {
    let cloth = Cloth::from_type(0).unwrap();
    let phase = cloth.advance(0.0, 60.0);
    near(phase, 0.01);
    near(cloth.advance(TAU * 2.0, 30.0), 0.02);
    assert_eq!(cloth.vertex(0, 3, phase).unwrap().position, [0.0, 0.91, 0.0]);
    let tip = cloth.vertex(6, 6, phase).unwrap();
    near(tip.position[0], 3.31 * 0.995);
    near(tip.position[2], (6.0_f64 - 0.06).sin() * 3.0 / 7.0);
    assert_eq!(cloth.triangles(1, 2), Some([[16, 10, 9], [16, 17, 10]]));
    assert_eq!(
        Cloth::from_type(2).unwrap().vertex(1, 0, phase).unwrap().position[2],
        0.0
    );
    assert_eq!(Cloth::from_type(3), None);
    let matrix = flag_matrix([2.0, 3.0, 4.0], [0.0, 0.0, 0.0, 1.0], [1.0, 2.0, 3.0]);
    assert_eq!(matrix[1], [0.0, 2.0, 0.0, 0.0]);
    assert_eq!(matrix[3], [2.0, 3.0, 4.0, 1.0]);
}

#[test]
fn t_conv_03_map_140_bird_position_heading_and_sound_timer() {
    let mut flight = Flight::new([2.0, 3.0, 4.0], 10.0, 4.0, 5.0, || 0).unwrap();
    let initial = flight.tick(0.0, || 0);
    assert_eq!(initial.position, [2.0, 5.0, 4.0]);
    near(initial.rotation_y, FRAC_PI_2);
    let pose = flight.tick(1.0, || 0);
    near(pose.position[0], 2.0 + 10.0 * 0.1_f64.sin() * 0.5_f64.cos());
    near(pose.position[1], 3.0 + 2.0 * (0.35_f64.sin() + 0.18_f64.cos()));
    near(pose.position[2], 4.0 + 10.0 * 0.02_f64.sin() * 0.5_f64.sin());
    assert!(!flight.tick(29.0, || 19).call);
    assert!(flight.tick(0.125, || 19).call);
    assert!(!flight.tick(49.0, || 0).call);
    assert!(flight.tick(0.125, || 0).call);
    assert!(Flight::new([0.0; 3], 0.0, 1.0, 2.0, || 0).is_none());
}

#[test]
fn t_conv_03_map_105_clock_and_interpolators() {
    let mut clock = Clock::default();
    assert_eq!(clock.seconds(), 36_000.0);
    assert!(clock.set(
        Date {
            year: 4,
            month: 12,
            day: 30
        },
        86_399.0
    ));
    assert_eq!(clock.advance(0.25), Some(1));
    assert_eq!(
        clock.date(),
        Date {
            year: 5,
            month: 0,
            day: 0
        }
    );
    assert_eq!(clock.seconds(), 1.5);

    let mut colour = Interpolator::new(Argb(0xff01_0201));
    colour.start(Argb(0xff04_0104), 1.0);
    colour.advance(0.1);
    assert_eq!(colour.value(), Argb(0xff01_0201));
    colour.advance(0.4);
    assert_eq!(colour.value(), Argb(0xff02_0202));
    colour.set_progress(1.1);
    assert_eq!(colour.value(), Argb(0xff02_0202));
    colour.advance(1.0);
    assert_eq!(colour.value(), Argb(0xff04_0104));

    let mut stars = Stars::default();
    stars.start(300, 10.0);
    stars.advance(0.2);
    assert_eq!(stars.count(), 4);
    stars.advance(10.0);
    assert_eq!(stars.count(), 200);
    stars.start(0, 0.0);
    assert_eq!(stars.count(), 0);

    let mut clouds = CloudTextures::default();
    clouds.start([2, 3], 4.0);
    clouds.advance(1.0);
    assert_eq!(clouds.incoming(), Some((0, 2, 0.5)));
    clouds.advance(1.0);
    assert_eq!(clouds.current(), [2, 1]);
    assert_eq!(clouds.uv_sets(), [1, 0]);
    assert_eq!(clouds.incoming(), Some((1, 3, 0.0)));
    clouds.advance(2.0);
    assert_eq!(clouds.current(), [2, 3]);
    assert_eq!(clouds.incoming(), None);
}

#[test]
fn t_conv_03_map_105_schedule_seek_equal_times_midnight_and_weather() {
    let change = |when, kind, param1, param2, duration| Change {
        kind,
        when,
        param1,
        param2,
        duration,
    };
    let mut cycle = SkyCycle::new(
        vec![
            change(100, 4, 0xff10_1010, 300, 4.0),
            change(0, 3, 0, 0, 0.0),
            change(80_000, 4, 0xff00_0000, 100, 0.0),
            change(100, 0, 0xff11_1111, 0, 0.0),
            change(100, 0, 0xff22_2222, 0, 0.0),
            change(100, 10, 0xff11_2233, 0xff44_5566, 0.0),
        ],
        Some(6),
    );
    assert_eq!(cycle.clock().seconds(), 21_600.0);
    near(cycle.angles()[0], 0.0);
    assert!(cycle.set_time(Date::default(), 120.0));
    near(cycle.state.sun_size[0].value(), 0.2);
    assert_eq!(cycle.state.sun[0].value(), Argb(0xff08_0808));
    assert_eq!(cycle.state.sky.value(), Argb(0xff22_2222));
    assert!(cycle.set_time(
        Date {
            year: 5,
            month: 2,
            day: 3
        },
        86_399.0
    ));
    cycle.advance(0.1, 1);
    assert_eq!(cycle.state.moon_phase, 65);
    cycle.state.sky.start(Argb(0xff33_3333), 0.0);
    cycle.state.diffuse[0].start(Argb(0xff44_4444), 0.0);
    cycle.advance(12.0, 2);
    assert_eq!(cycle.state.sky.value(), Argb(0xff33_3333));
    assert_eq!(cycle.state.diffuse[0].value(), Argb(0xff11_2233));
    near(cycle.state.sun_size[0].value(), 0.1);
    near(cycle.angles()[0], 0.0);
    assert!(cycle.set_server_time([5, 6, 8, 23, 59]));
    assert_eq!(cycle.clock().seconds(), 86_340.0);
}

#[test]
fn clock_51d_16_1_reads_game_time_from_the_frame_time_and_rebases_at_midnight() {
    let mut clock = Clock::default();
    assert!(clock.set(
        Date {
            year: 1,
            month: 12,
            day: 30
        },
        86_399.0
    ));
    // T₀ + (now − t₀) × 10, not a sum of frame steps.
    assert_eq!(clock.advance_to(0.05), Some((0.05, 0)));
    assert_eq!(clock.seconds(), 86_399.0 + 0.05 * 10.0);
    assert_eq!(clock.advance_to(0.25), Some((0.25 - 0.05, 1)));
    assert_eq!(clock.seconds(), (86_399.0 + 0.25 * 10.0) - 86_400.0);
    assert_eq!(
        clock.date(),
        Date {
            year: 2,
            month: 0,
            day: 0
        }
    );
    // The reference was rebased at the midnight frame.
    assert_eq!(clock.advance_to(1.25), Some((1.0, 0)));
    assert_eq!(clock.seconds(), 1.5 + 10.0);
    assert_eq!(clock.advance_to(1.0), None);

    let changes = vec![Change {
        kind: 0,
        when: 30,
        param1: 0xff40_8020,
        param2: 0,
        duration: 4.0,
    }];
    let mut by_time = SkyCycle::new(changes.clone(), None);
    let mut by_step = SkyCycle::new(changes, None);
    assert!(by_time.set_time(Date::default(), 0.0) && by_step.set_time(Date::default(), 0.0));
    for frame in 1..=64 {
        assert!(by_time.advance_to(f64::from(frame) * 0.125, 1) && by_step.advance(0.125, 1));
        assert_eq!(by_time.clock().seconds(), by_step.clock().seconds());
        assert_eq!(by_time.state, by_step.state);
    }
    assert_eq!(by_time.state.sky.value(), Argb(0xff40_8020));
}
