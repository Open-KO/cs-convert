mod zone_fixture;

use std::{fs, process::Command};

use ko_eval::zone_collision::{Cell, Collision, Grid};
use ko_formats::{n3shape::Shape, zones::*};
use serde_json::{Value, json};
use zone_fixture as fixture;

#[test]
fn conv_002_inspects_all_51d_inputs() {
    let cases = [
        (
            "Zones.TBL",
            fixture::table(),
            "/rows/0/view_distance_scale",
            json!(1.25),
        ),
        (
            "a.opd",
            fixture::placement(Layout::Current),
            "/header/check_names/second",
            json!("sample"),
        ),
        (
            "b.opd",
            fixture::placement(Layout::Legacy),
            "/objects/1/shape/placement/event_id",
            json!(16),
        ),
        // 1.097's placement: the legacy layout without its marker and name (four, four and six bytes).
        (
            "c.opd",
            fixture::placement(Layout::Legacy)[14..].to_vec(),
            "/objects/1/shape/placement/event_id",
            json!(16),
        ),
        (
            "a.opdext",
            fixture::extra(Layout::Current),
            "/grid/cells/0/cell_type",
            json!(2),
        ),
        (
            "b.opdext",
            fixture::extra(Layout::Legacy),
            "/header/layout",
            json!("legacy"),
        ),
        (
            "a.opdsub",
            fixture::effects(Layout::Current),
            "/entries/1/offset",
            json!([1.0, 3.0, 2.0]),
        ),
        (
            "b.opdsub",
            fixture::effects(Layout::Legacy),
            "/entries/1/effect_file",
            json!("fixture/flame.fxb"),
        ),
        (
            "a.gev",
            fixture::event_cells(),
            "/cells/0/bounds_metres",
            json!([8, 12, 24, 32]),
        ),
        (
            "a.evtsub",
            fixture::event_areas(Layout::Current),
            "/areas/0/bounds_metres",
            json!([8, 32, 24, 12]),
        ),
        (
            "b.evtsub",
            fixture::event_areas(Layout::Legacy),
            "/areas/0/legacy_byte",
            json!(1),
        ),
        ("a.ens", fixture::area_sounds(1), "/areas/0/row_id", json!(7)),
        (
            "b.ens",
            fixture::area_sounds(2),
            "/rows/0/music",
            json!("song.wav"),
        ),
        (
            "a.glo",
            fixture::lights(),
            "/lights/0/transform/position_track/keys_per_second",
            json!(30.0),
        ),
        ("a.mob", fixture::monsters(), "/ids/1", json!(u32::MAX)),
        (
            "a.flag",
            fixture::flags(),
            "/flags/0/texture_filename",
            json!("fabric.dxt"),
        ),
        ("a.gfo", fixture::flags(), "/flags/0/id", json!("cloth")),
        (
            "a.lst",
            fixture::BIRD_LIST.to_vec(),
            "/bird_files/0",
            json!("fixture/sample.brd"),
        ),
        ("a.brd", fixture::BIRD.to_vec(), "/speed", json!(6.0)),
        ("a.n3sky", fixture::sky(), "/changes/0/kind", json!(6)),
        ("a.bmp", fixture::bmp(), "/width", json!(1)),
        ("a.tga", fixture::tga(), "/height", json!(1)),
        (
            PETAL_TEXTURES[0].rsplit('/').next().unwrap(),
            fixture::dxt(),
            "/levels/0/byte_len",
            json!(4),
        ),
        (
            SNOW_TEXTURE.rsplit('/').next().unwrap(),
            fixture::tga(),
            "/byte_len",
            json!(4),
        ),
    ];
    let root = tempfile::tempdir().unwrap();
    for (name, bytes, pointer, expected) in cases {
        let path = root.path().join(name);
        fs::write(&path, bytes).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
            .arg("inspect")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json.pointer(pointer), Some(&expected), "{name} {pointer}");
    }
}

#[test]
fn arch_121_zone_count_offset_and_layout_checks() {
    let huge = i32::MAX.to_le_bytes();
    assert!(EventCells::from_slice(&huge).is_err());
    assert!(ObjectPlacement::from_slice(&huge).is_err());
    assert!(ExtraCollision::from_slice(&huge).is_err());
    assert!(ObjectEffects::from_slice(&huge).is_err());
    assert!(EventAreas::from_slice(&huge).is_err());
    for bytes in [
        [1_i32.to_le_bytes(), huge].concat(),
        [2_i32.to_le_bytes(), huge].concat(),
    ] {
        assert!(ZoneLights::from_slice(&bytes).is_err());
        assert!(AreaSounds::from_slice(&bytes).is_err());
        assert!(MonsterList::from_slice(&bytes).is_err());
    }
    assert!(Flags::from_slice(&[1_i32.to_le_bytes(), huge].concat()).is_err());
    assert!(BirdList::from_slice(b"count = 2147483647\nfixture/sample.brd\n").is_err());
    assert!(Bird::from_slice(b"ResourceName = fixture/sample.n3shape\nPivot = Inf 0 1").is_err());
    let mut bmp = fixture::bmp();
    bmp[10..14].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(read_sky_image(&bmp).is_err());
    let mut sky = fixture::sky();
    sky.pop();
    assert!(Sky::from_slice(&sky).is_err());

    let mut bad_index = fixture::placement(Layout::Current);
    // Check name, current version, map size, face count, vertices, type, object count.
    let object_offset = 10 + 4 + 8 + 4 + 36 + 4 + 4;
    bad_index[object_offset..object_offset + 2].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(ObjectPlacement::from_slice(&bad_index).is_err());
    let mut bad_face = fixture::extra(Layout::Legacy);
    // Legacy version, name, inner version, size, face count, vertices, type, cell version, face count.
    let vertex_offset = 2 + 10 + 2 + 8 + 4 + 36 + 4 + 2 + 4;
    bad_face[vertex_offset..vertex_offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(ExtraCollision::from_slice(&bad_face).is_err());

    let ambiguous_effects = [1_i32.to_le_bytes(), [0; 4]].concat();
    assert_eq!(
        ObjectEffects::from_slice(&ambiguous_effects).unwrap().entries,
        [None]
    );
    assert_eq!(
        ObjectEffects::read_layout(&ambiguous_effects, Layout::Current)
            .unwrap()
            .entries
            .len(),
        0
    );
}

#[test]
fn map_133_placement_exposes_exact_embedded_shape_bytes() {
    for layout in [Layout::Current, Layout::Legacy] {
        let bytes = fixture::placement(layout);
        let map = ObjectPlacement::from_slice(&bytes).unwrap();
        let [first, second] = map.objects.as_slice() else {
            panic!("fixture should contain two placed objects");
        };
        assert!(first.shape_bytes.end <= second.shape_bytes.start);
        for object in &map.objects {
            let standalone = Shape::from_slice(&bytes[object.shape_bytes.clone()]).unwrap();
            assert_eq!(standalone, object.shape);
        }
    }
}

#[test]
fn t_conv_03_map_104_parsed_grid_drives_reference_queries() {
    let map = ObjectPlacement::from_slice(&fixture::placement(Layout::Current)).unwrap();
    let grid = map.grid.unwrap();
    let cell = |x: usize, z: usize| {
        let cell = grid.cells.get(z * grid.columns + x)?.as_ref()?;
        Some(Cell {
            kind: cell.cell_type,
            faces: Some(&cell.faces),
        })
    };
    let grid = Grid::new(grid.columns, grid.rows, &grid.vertices, &cell).unwrap();
    let world = Collision {
        placement: grid,
        extra: None,
    };
    assert_eq!(world.highest_height(1.0, 1.0), Some(2.0));
    assert_eq!(world.nearest_height(1.0, 1.0, 0.0), Some(2.0));
    assert_eq!(world.highest_height(-1.0, 1.0), None);
    assert_eq!(world.highest_height(5.0, 5.0), None);
    assert_eq!(
        world
            .pick_ground([1.0, 5.0, 1.0], [0.0, -1.0, 0.0])
            .unwrap()
            .distance,
        3.0
    );
    // Only the face's front is picked.
    assert_eq!(world.pick_ground([1.0, 0.0, 1.0], [0.0, 1.0, 0.0]), None);
}

/// 51d §3.3, §4 (Q-2297): a later client's version 1 placement stores its object count and its last check name's
/// length XOR 51c §2.8's constant, and its version 2 extra collision that name's length; both read as the plain
/// files do. A version 1 placement with plain counts still reads, a masked count out of range is refused, and a cut
/// fails.
#[test]
fn q_2297_masked_placement_counts_read() {
    let later = fixture::later_placement();
    let placement = ObjectPlacement::from_slice(&later).unwrap();
    let plain = ObjectPlacement::from_slice(&fixture::placement(Layout::Current)).unwrap();
    assert_eq!(placement.objects, plain.objects);
    assert_eq!(placement.grid, plain.grid);
    let MapHeader::Current { version, names } = &placement.header else {
        panic!("current layout")
    };
    assert_eq!(*version, 1);
    assert!(names.matches("sample"));
    for prefix in 0..later.len() {
        assert!(
            ObjectPlacement::from_slice(&later[..prefix]).is_err(),
            "prefix {prefix}"
        );
    }
    // The version alone does not mask: version 1 with plain counts reads plain.
    let mut unmasked = fixture::placement(Layout::Current);
    unmasked[10..14].copy_from_slice(&1_i32.to_le_bytes());
    assert_eq!(
        ObjectPlacement::from_slice(&unmasked).unwrap().objects,
        plain.objects
    );
    // A masked last name length that unmasks past the reader's limit is refused.
    let mut damaged = later.clone();
    let last = damaged.len() - 10;
    damaged[last..last + 4].copy_from_slice(&(256 ^ fixture::LATER_COUNT_MASK).to_le_bytes());
    assert!(ObjectPlacement::from_slice(&damaged).is_err());

    let later = fixture::later_extra();
    let extra = ExtraCollision::from_slice(&later).unwrap();
    let plain = ExtraCollision::from_slice(&fixture::extra(Layout::Current)).unwrap();
    assert_eq!(
        (extra.grid, extra.ordinary_face_count),
        (plain.grid, plain.ordinary_face_count)
    );
    let MapHeader::Current { version, names } = &extra.header else {
        panic!("current layout")
    };
    assert_eq!(*version, 2);
    assert!(names.matches("sample"));
    for prefix in 0..later.len() {
        assert!(
            ExtraCollision::from_slice(&later[..prefix]).is_err(),
            "prefix {prefix}"
        );
    }
    // Version 1 never masks: the same bytes at version 1 are refused.
    let mut wrong = later;
    wrong[10..12].copy_from_slice(&1_i16.to_le_bytes());
    assert!(ExtraCollision::from_slice(&wrong).is_err());
}
