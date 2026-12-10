use cs_formats::zone::{CellType, Zone};
use cs_profile::Profile;
use cs_world::{
    collision::{CellKind, CollisionSettings, Face, Grid, MainCell, ZoneCollision},
    zone::{BirdFlight, BirdRates, FlagCloth},
};
use ko_eval::{
    terrain::Terrain,
    zone_collision::{Cell, Collision, Extra, Grid as StockGrid},
    zone_motion::{Cloth, Flight, flag_matrix},
};
use ko_formats::{
    terrain::gtd::TerrainData,
    zones::{Bird, ExtraCollision, Flag, ObjectPlacement},
};

const COLLISION_EPSILON: f64 = 1e-4;
const MOTION_EPSILON: f64 = 1e-5;

#[derive(Debug, Default)]
pub struct Counts {
    heights: usize,
    pub high_hits: usize,
    ground_differences: usize,
    segments: usize,
    movement_hits: usize,
    sight_hits: usize,
    pub arrival_corrections: usize,
    arrival_height_differences: usize,
    highest_errors: usize,
    movement_errors: usize,
    camera_errors: usize,
    sight_errors: usize,
    arrival_height_errors: usize,
    pub arrival_position_differences: usize,
}

impl Counts {
    pub fn add(&mut self, other: Self) {
        self.heights += other.heights;
        self.high_hits += other.high_hits;
        self.ground_differences += other.ground_differences;
        self.segments += other.segments;
        self.movement_hits += other.movement_hits;
        self.sight_hits += other.sight_hits;
        self.arrival_corrections += other.arrival_corrections;
        self.arrival_height_differences += other.arrival_height_differences;
        self.highest_errors += other.highest_errors;
        self.movement_errors += other.movement_errors;
        self.camera_errors += other.camera_errors;
        self.sight_errors += other.sight_errors;
        self.arrival_height_errors += other.arrival_height_errors;
        self.arrival_position_differences += other.arrival_position_differences;
    }

    pub fn mismatches(&self) -> usize {
        self.highest_errors
            + self.movement_errors
            + self.camera_errors
            + self.sight_errors
            + self.arrival_height_errors
    }
}

pub fn collision(
    zone: &Zone,
    placement: &ObjectPlacement,
    extra: Option<&ExtraCollision>,
    terrain: &TerrainData,
    profile: &Profile,
) -> Counts {
    let cs = runtime(zone);
    let settings = CollisionSettings::from_profile(profile).unwrap();
    assert_eq!(settings.step_up, Some(0.5));
    let ground = Terrain::new(
        terrain.samples_per_side,
        terrain.samples.iter().map(|p| p.height).collect(),
    )
    .unwrap();
    let loaded = placement.grid.as_ref().unwrap();
    let extra_grid = extra.and_then(|extra| extra.grid.as_ref());
    let ordinary = |x: usize, z: usize| {
        let cell = loaded.cells.get(z * loaded.columns + x)?.as_deref()?;
        Some(Cell {
            kind: cell.cell_type,
            faces: Some(&cell.faces),
        })
    };
    let additional = |x: usize, z: usize| {
        let grid = extra_grid?;
        let cell = grid.cells.get(z * grid.columns + x)?.as_deref()?;
        Some(Cell {
            kind: cell.cell_type,
            faces: cell.faces.as_ref(),
        })
    };
    let ko = Collision {
        placement: StockGrid::new(loaded.columns, loaded.rows, &loaded.vertices, &ordinary).unwrap(),
        extra: extra_grid.map(|grid| Extra {
            grid: StockGrid::new(grid.columns, grid.rows, &grid.vertices, &additional).unwrap(),
            ordinary_face_count: extra.and_then(|info| info.ordinary_face_count).unwrap_or(0),
        }),
    };
    let mut counts = Counts::default();
    let mut seed = 711_u32;
    let mut sample = |extent: f32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let cell = (seed >> 16) % ((extent / 4.0) as u32).max(1);
        let offset = 0.25 + (seed & 0xffff) as f32 / 65_536.0 * 3.5;
        cell as f32 * 4.0 + offset
    };
    for i in 0..10_000 {
        let [x, z] = [sample(loaded.size[0]), sample(loaded.size[1])];
        let y = ground.height_at(x, z);
        if y == ko_eval::terrain::NO_GROUND {
            continue;
        }
        let expected = ko.highest_height(x.into(), z.into());
        let surface = cs.surfaces([x, -z].into(), y, settings.step_up);
        counts.heights += 1;
        counts.high_hits += usize::from(expected.is_some());
        counts.highest_errors += usize::from(!near_option(surface.highest.map(f64::from), expected));

        let expected = ko
            .nearest_height(x.into(), z.into(), y.into())
            .unwrap_or(y.into())
            .max(y.into());
        let actual = cs
            .ground_height([x, -z].into(), y, &settings, |_| Some(y))
            .unwrap()
            .height;
        // The stock evaluator permits upward steps without a cap. Independently verify the
        // uncapped nearest surface when the profile's 0.5 m cap changes the outcome.
        if !near(actual.into(), expected, COLLISION_EPSILON) {
            let uncapped = cs.surfaces([x, -z].into(), y, None).nearest.unwrap_or(y).max(y);
            if expected > f64::from(y) + 0.5
                && near(uncapped.into(), expected, COLLISION_EPSILON)
                && near(actual.into(), y.into(), COLLISION_EPSILON)
            {
                counts.ground_differences += 1;
            } else {
                counts.highest_errors += 1;
            }
        }

        if i >= 1000 {
            continue;
        }
        let [dx, dz] = [[1.0_f32, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]][i % 4];
        let from = [x, y + 0.5, z];
        let to = [x + 4.0 * dx, y + 0.5, z + 4.0 * dz];
        let d = [dx, 0.0, dz];
        let original = ko.movement(from.map(f64::from), d.map(f64::from), 4.0, &[]);
        let hit = cs.movement_probe(mirror([x, y, z]).into(), mirror(d).into(), 4.0, &settings, None);
        counts.segments += 1;
        counts.movement_hits += usize::from(original.is_some());
        let distances_match = near_option(hit.hit.map(|hit| hit.t), original.map(|hit| hit.distance));
        let normals_match = match (hit.hit, original) {
            (Some(cs), Some(ko)) => cs
                .normal
                .to_array()
                .into_iter()
                .map(f64::from)
                .zip(mirror(ko.normal))
                .all(|(a, b)| near(a, b, COLLISION_EPSILON)),
            _ => true,
        };
        counts.movement_errors +=
            usize::from(!distances_match || !normals_match || hit.blocked != original.is_some());

        let reverse = ko.movement(to.map(f64::from), d.map(|v| -f64::from(v)), 4.0, &[]);
        let sight = cs.line_of_sight_blocked(mirror(from).into(), mirror(to).into(), &settings);
        let expected_sight = original.is_some() || reverse.is_some();
        counts.sight_hits += usize::from(expected_sight);
        counts.sight_errors += usize::from(sight != expected_sight);

        let expected_eye = ko.camera_eye(from.map(f64::from), to.map(f64::from), 0.5);
        let actual_eye = cs.camera_eye(mirror(from).into(), mirror(to).into(), 0.5, &settings, |_| None);
        counts.camera_errors += usize::from(!point_near(actual_eye.to_array(), mirror(expected_eye)));

        let expected = ko.arrival([x.into(), y.into(), z.into()], d.map(f64::from), |x, z| {
            ground.height_at(x as f32, z as f32).into()
        });
        let actual = cs
            .check_arrival(mirror([x, y, z]).into(), mirror(d).into(), &settings, |p| {
                let y = ground.height_at(p.x, -p.y);
                (y != ko_eval::terrain::NO_GROUND).then_some(y)
            })
            .to_array();
        counts.arrival_corrections += usize::from(expected != [x, y, z].map(f64::from));
        if !near(actual[0].into(), expected[0], COLLISION_EPSILON)
            || !near(actual[2].into(), -expected[2], COLLISION_EPSILON)
        {
            counts.arrival_position_differences += 1;
        } else if !near(actual[1].into(), expected[1], COLLISION_EPSILON) {
            let corrected_terrain = ground.height_at(actual[0], -actual[2]);
            // Arrival in the stock evaluator also uses unrestricted nearest height.
            // A correction can land next to a triangle edge, so test the original
            // f64 point before it is rounded for the engine's f32 query.
            let [ex, _, ez] = expected;
            let nearest = ko.nearest_height(ex, ez, y.into());
            if expected[1] > f64::from(y) + 0.5
                && near(actual[1].into(), corrected_terrain.into(), COLLISION_EPSILON)
                && near_option(nearest, Some(expected[1]))
            {
                counts.arrival_height_differences += 1;
            } else {
                counts.arrival_height_errors += 1;
            }
        }
    }
    counts
}

pub fn runtime(zone: &Zone) -> ZoneCollision {
    let head = &zone.header;
    let lists_per_cell = usize::from(head.sub_cells_per_cell).pow(2);
    let faces = |src: &[cs_formats::zone::Face]| {
        src.iter()
            .map(|face| Face {
                vertices: face.vertices.map(Into::into),
                flags: if face.wall { Face::WALL } else { 0 } | if face.arrival { Face::ARRIVAL } else { 0 },
            })
            .collect()
    };
    let cells = zone
        .grid
        .cell_types
        .iter()
        .enumerate()
        .map(|(i, kind)| {
            let lists = |grid: &cs_formats::zone::GridLists| {
                (0..lists_per_cell)
                    .filter_map(|j| grid.list(i, j).map(<[u32]>::to_vec))
                    .collect()
            };
            MainCell {
                kind: match kind {
                    CellType::Absent => CellKind::Absent,
                    CellType::Normal => CellKind::Normal,
                    CellType::NoCamera => CellKind::NoCamera,
                },
                face_lists: lists(&zone.grid.lists),
                arrival_face_lists: zone
                    .arrival
                    .as_ref()
                    .map(|arrival| lists(&arrival.lists))
                    .unwrap_or_default(),
            }
        })
        .collect();
    ZoneCollision {
        grid: Grid {
            origin: head.grid_origin.into(),
            sub_cell_size: head.sub_cell_size,
            sub_cells_per_cell: head.sub_cells_per_cell,
            cells_x: head.cells_x,
            cells_z: head.cells_z,
        },
        ray_top: head.ray_top,
        cells,
        faces: faces(&zone.faces),
        arrival_faces: zone.arrival.as_ref().map(|arrival| faces(&arrival.faces)),
    }
}

pub fn cloth(cs: &cs_formats::zone::Flag, stock: &Flag) -> usize {
    let ko = Cloth::from_type(stock.cloth_type).unwrap();
    let matrix = flag_matrix(
        stock.transform.position,
        stock.transform.rotation,
        stock.transform.scale,
    );
    let mut mismatches = 0;
    for fps in [30.0, 144.0] {
        let mut phase = 0.0;
        let mut flag = FlagCloth::new(cs);
        for frame in 1..=144 {
            flag.advance(1.0 / fps, false).unwrap();
            phase = ko.advance(phase, fps);
            if !matches!(frame, 1 | 12 | 60 | 144) {
                continue;
            }
            let side = u32::from(cs.divisions);
            for r in 0..=side {
                for c in 0..=side {
                    let [x, y, z] = ko.vertex(c, r, phase).unwrap().position;
                    let stock = std::array::from_fn(|i| {
                        x * matrix[0][i] + y * matrix[1][i] + z * matrix[2][i] + matrix[3][i]
                    });
                    let v = &flag.vertices()[(r * (side + 1) + c) as usize];
                    let actual = flag.world_matrix().transform_point3(v.position.into()).to_array();
                    // World positions at large stock coordinates lose one f32 rounding unit.
                    let equal = actual.into_iter().zip(mirror(stock)).all(|(a, b)| {
                        near(a.into(), b, MOTION_EPSILON.max(b.abs() * f64::from(f32::EPSILON)))
                    });
                    mismatches += usize::from(!equal);
                }
            }
        }
    }
    mismatches
}

pub fn flight(cs: &cs_formats::zone::Bird, stock: &Bird) -> usize {
    let mut mismatches = 0;
    for fps in [30.0, 144.0] {
        let random = [137_u16, 271, 502, 97];
        let mut seeds = random.into_iter();
        let mut ko = Flight::new(
            stock.pivot.map(f64::from),
            stock.radius.into(),
            stock.radius_y.into(),
            stock.speed.into(),
            || seeds.next().unwrap(),
        )
        .unwrap();
        let mut seeds = random.into_iter();
        let mut flight = BirdFlight::new(
            cs,
            BirdRates::new(cs_profile::engine::zone::DEFAULT_BIRD_RATES).unwrap(),
            &mut || seeds.next().unwrap().into(),
        );
        for _ in 0..144 {
            let dt = 1.0 / fps;
            let expected = ko.tick(dt, || 0);
            flight.advance(dt).unwrap();
            let position_ok = flight
                .position()
                .to_array()
                .into_iter()
                .zip(mirror(expected.position))
                .all(|(a, b)| near(a, b, MOTION_EPSILON));
            // MAP-140 (Q-1045): the shape's world +Z is within 1e-4 rad of the CS velocity, the stock
            // velocity (the stock front +z turned by rotation_y) after the Z mirror.
            let front = flight.world_matrix().transform_vector3(glam::DVec3::Z);
            let (sin, cos) = expected.rotation_y.sin_cos();
            let velocity = glam::DVec2::new(sin, -cos);
            let heading_ok = glam::DVec2::new(front.x, front.z).angle_to(velocity).abs() < 1e-4;
            mismatches += usize::from(!position_ok || !heading_ok);
        }
    }
    mismatches
}

fn mirror<T: std::ops::Neg<Output = T>>([x, y, z]: [T; 3]) -> [T; 3] {
    [x, y, -z]
}

fn point_near(actual: [f32; 3], expected: [f64; 3]) -> bool {
    actual
        .into_iter()
        .zip(expected)
        .all(|(a, b)| near(a.into(), b, COLLISION_EPSILON))
}

fn near_option(actual: Option<f64>, expected: Option<f64>) -> bool {
    match (actual, expected) {
        (Some(a), Some(b)) => near(a, b, COLLISION_EPSILON),
        (None, None) => true,
        _ => false,
    }
}

fn near(a: f64, b: f64, epsilon: f64) -> bool {
    (a - b).abs() <= epsilon
}

/// Check the whole arrival layer as well as the sampled runtime behaviour. A
/// traversal difference should never hide an encoding or index-order regression.
pub fn check_layout(zone: &Zone, placement: &ObjectPlacement, extra: Option<&ExtraCollision>) {
    let grid = placement.grid.as_ref().unwrap();
    let arrival = extra.and_then(|file| file.grid.as_ref());
    let ordinary = extra.and_then(|file| file.ordinary_face_count).unwrap_or(0);
    let check_faces = |stored: &[cs_formats::zone::Face], vertices: &[[f32; 3]], ordinary: usize| {
        let triangles = vertices.as_chunks::<3>().0;
        assert!(stored.len() >= triangles.len(), "lost original collision faces");
        for (i, (cs, ko)) in stored.iter().zip(triangles).enumerate() {
            assert!(
                cs.vertices == [mirror(ko[0]), mirror(ko[2]), mirror(ko[1])],
                "face winding or position differs"
            );
            assert_eq!(cs.wall, ordinary > 0 && i >= ordinary);
            assert_eq!(cs.arrival, ordinary > 0 && i <= ordinary);
        }
    };
    check_faces(&zone.faces, &grid.vertices, ordinary);
    assert_eq!(zone.arrival.is_some(), arrival.is_some());
    if let (Some(cs), Some(ko)) = (&zone.arrival, arrival) {
        check_faces(&cs.faces, &ko.vertices, 0);
    }
    for z in 0..grid.rows {
        for x in 0..grid.columns {
            let original = z * grid.columns + x;
            let mirrored = (grid.rows - 1 - z) * grid.columns + x;
            let src = grid.cells[original].as_deref();
            let ext = arrival.and_then(|grid| grid.cells[original].as_deref());
            let kind = ext
                .map(|cell| cell.cell_type)
                .or_else(|| src.map(|cell| cell.cell_type));
            let expected = match kind {
                None => CellType::Absent,
                Some(2) => CellType::NoCamera,
                _ => CellType::Normal,
            };
            assert_eq!(zone.grid.cell_types[mirrored], expected, "main cell type differs");
            if expected == CellType::Absent {
                continue;
            }
            for i in 0..16 {
                let cs_i = (3 - i / 4) * 4 + i % 4;
                let check =
                    |cs: &[u32], ko: &[[u32; 3]], vertices: &[[f32; 3]], faces: &[cs_formats::zone::Face]| {
                        assert_eq!(cs.len(), ko.len(), "collision list length differs");
                        for (&index, &[a, b, c]) in cs.iter().zip(ko) {
                            let vertex = |i: u32| mirror(vertices[i as usize]);
                            assert!(
                                faces[index as usize].vertices == [vertex(a), vertex(c), vertex(b)],
                                "collision list order differs"
                            );
                        }
                    };
                check(
                    zone.grid.lists.list(mirrored, cs_i).unwrap(),
                    src.map(|cell| cell.faces[i].as_slice()).unwrap_or_default(),
                    &grid.vertices,
                    &zone.faces,
                );
                if let (Some(cs), Some(ko)) = (&zone.arrival, arrival) {
                    check(
                        cs.lists.list(mirrored, cs_i).unwrap(),
                        ext.and_then(|cell| cell.faces.as_ref())
                            .map(|lists| lists[i].as_slice())
                            .unwrap_or_default(),
                        &ko.vertices,
                        &cs.faces,
                    );
                }
            }
        }
    }
}
