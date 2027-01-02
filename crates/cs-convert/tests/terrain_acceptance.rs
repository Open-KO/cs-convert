#[path = "common/program.rs"]
mod program;
use std::{fs, path::Path, process::Command};

use ko_eval::{terrain as eval, water as wave};
use ko_formats::terrain::{Error, gtd, tct, tlt, water};
use serde_json::Value;

#[test]
fn t_conv_02_arch_121_terrain_records_and_refusals() {
    let fixture = terrain_fixture();
    let file = gtd::read(&fixture).unwrap();
    let data = file.data.unwrap();
    assert_eq!(file.name, "Synthetic");
    assert_eq!(data.rivers.name, file.name);
    assert_eq!(data.ponds.name, file.name);
    assert_eq!(data.grass_list_name, "test_grass");
    assert_eq!(data.patches_per_side(), 1);
    assert_eq!(data.samples[2 * 9 + 1].height, 15.0);
    let sample = data.samples[0];
    assert!(sample.full_flag());
    assert_eq!(sample.orientations(), [7, 6]);
    assert_eq!(sample.tiles(), [0, gtd::NO_TILE]);
    assert_eq!(sample.tile_bits >> 31, 1);
    assert_eq!(data.source_names, ["dtex\\synthetic.gtt"]);
    assert_eq!(data.tile_refs[0].record, 2);
    assert_eq!(data.embedded_light_maps[0].coordinates, [0, 1]);
    assert_eq!(
        data.rivers.bodies[0].triangles().collect::<Vec<_>>(),
        [[4, 0, 1], [4, 1, 5], [5, 1, 2], [5, 2, 6], [6, 2, 3], [6, 3, 7],]
    );
    let pond = data.ponds.bodies[0].as_ref().unwrap();
    assert_eq!(
        pond.triangles().take(2).collect::<Vec<_>>(),
        [[0, 1, 3], [3, 1, 4]]
    );
    assert!(data.ponds.bodies[1].is_none());

    for prefix in 0..fixture.len() {
        assert!(gtd::read(&fixture[..prefix]).is_err(), "GTD prefix {prefix}");
    }
    let mut trailing = fixture.clone();
    trailing.push(0);
    assert!(gtd::read(&trailing).is_err());
    let mut nonfinite = fixture;
    nonfinite[21..25].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(gtd::read(&nonfinite).is_err());

    let old_name = b"Synthetic";
    for version in [1, 2] {
        let mut legacy = ints([version, old_name.len() as i32]);
        legacy.extend(old_name);
        legacy.extend(ints([9]));
        legacy.resize(legacy.len() + 9 * 9 * 9 + 8 + 260 + 16, 0);
        assert!(
            matches!(gtd::read(&legacy), Err(Error::OldLayout { version: v, samples_per_side: 9 }) if v == version)
        );
    }
    assert!(gtd::read(&ints([0, -1])).unwrap().data.is_none());
    assert!(gtd::read(&ints([0, 0, i32::MAX])).is_err());
    let mut river = river_fixture();
    assert!(water::read_rivers(&river).is_ok());
    let river_index_count = river.len() - 8;
    river[river_index_count..river_index_count + 4].copy_from_slice(&19_i32.to_le_bytes());
    assert!(water::read_rivers(&river).is_err());
    let pond = pond_fixture();
    assert!(water::read_ponds(&pond).is_ok());
    assert!(water::read_ponds(&ints([0, 0, i32::MAX])).is_err());
    assert!(water::read_ponds(&ints([0, 0, 1, 3, 0])).is_err());
    assert!(water::read_rivers(&ints([0, -1])).unwrap().bodies.is_empty());
    assert!(water::read_ponds(&ints([0, 0, -1])).unwrap().bodies.is_empty());
}

/// CONV-065: a 2613-era terrain of version 0 may hold one byte per 4 × 4 tiles after its grass mask, and otherwise
/// has the 1534 layout. Both read to the same terrain, the cells kept as stored; a 1534 terrain reads with none; a cut
/// or a trailing byte still fails, and a terrain one cell short is refused.
#[test]
fn conv_065_a_2613_terrain_holds_cell_bytes_after_its_grass_mask() {
    let plain = gtd::read(&terrain_fixture()).unwrap().data.unwrap();
    assert!(plain.cells.is_empty());
    for cells in [[0; 4], [1, 2, 3, 4]] {
        let fixture = terrain_fixture_with_cells(Some(cells));
        let file = gtd::read(&fixture).unwrap();
        assert_eq!(file.name, "Synthetic");
        let data = file.data.unwrap();
        assert_eq!(data.cells, cells);
        assert_eq!(data.grass_list_name, plain.grass_list_name);
        assert_eq!(data.source_names, plain.source_names);
        assert_eq!(data.tile_refs.len(), plain.tile_refs.len());
        assert_eq!(data.embedded_light_maps.len(), plain.embedded_light_maps.len());
        assert_eq!(data.rivers.bodies.len(), plain.rivers.bodies.len());
        assert_eq!(data.ponds.bodies.len(), plain.ponds.bodies.len());
        assert_eq!(data.samples.len(), plain.samples.len());
        for prefix in 0..fixture.len() {
            assert!(gtd::read(&fixture[..prefix]).is_err(), "GTD prefix {prefix}");
        }
        let mut trailing = fixture.clone();
        trailing.push(0);
        assert!(gtd::read(&trailing).is_err());
    }
    let mut short = terrain_fixture_with_cells(Some([0; 4]));
    let grass = short.len() - terrain_fixture().len()
        + terrain_fixture()
            .windows(10)
            .position(|w| w == b"test_grass")
            .unwrap();
    short.remove(grass - 1);
    assert!(gtd::read(&short).is_err());
}

/// CONV-065: a 2613-era water section of version 1 stores, after each river's texture name and after each pond's
/// triangle count, a second texture name and 20 `f32`; version 0 sections have neither. A cut fails, and a version 1
/// section without them is refused.
#[test]
fn conv_065_a_2613_water_section_holds_a_second_texture_and_parameters() {
    let extras = |bytes: &mut Vec<u8>| {
        bytes.extend(ints([6]));
        bytes.extend(b"n.dxt\0");
        bytes.extend((0..20).flat_map(|i| (i as f32 / 4.0).to_le_bytes()));
    };
    let mut river = name([0x1608, 0x0816, 0x6081]);
    river.extend(ints([1, 1, 8]));
    river.extend(water_vertices(4, 8));
    river.extend(ints([18, 0]));
    extras(&mut river);
    let section = water::read_rivers(&river).unwrap();
    assert_eq!(section.version, 1);
    let body = &section.bodies[0];
    assert_eq!(body.second_texture_name, "n.dxt");
    assert_eq!(body.parameters.len(), 20);
    assert_eq!(body.parameters[19], 4.75);
    for prefix in 0..river.len() {
        assert!(
            water::read_rivers(&river[..prefix]).is_err(),
            "river prefix {prefix}"
        );
    }
    let mut bare = name([0x1608, 0x0816, 0x6081]);
    bare.extend(ints([1, 1, 8]));
    bare.extend(water_vertices(4, 8));
    bare.extend(ints([18, 0]));
    assert!(water::read_rivers(&bare).is_err());

    let mut pond = name([0x6081, 0x1608, 0x0816]);
    pond.extend(ints([1, 2, 9, 3, 0]));
    pond.extend(water_vertices(3, 9));
    pond.extend(1.0_f32.to_le_bytes());
    pond.extend(ints([8]));
    extras(&mut pond);
    pond.extend(ints([0]));
    let section = water::read_ponds(&pond).unwrap();
    let body = section.bodies[0].as_ref().unwrap();
    assert_eq!(body.second_texture_name, "n.dxt");
    assert_eq!(body.parameters.len(), 20);
    assert!(section.bodies[1].is_none());
    for prefix in 0..pond.len() {
        assert!(
            water::read_ponds(&pond[..prefix]).is_err(),
            "pond prefix {prefix}"
        );
    }

    let current = water::read_rivers(&river_fixture()).unwrap();
    assert!(current.bodies[0].second_texture_name.is_empty() && current.bodies[0].parameters.is_empty());
    let current = water::read_ponds(&pond_fixture()).unwrap();
    let body = current.bodies[0].as_ref().unwrap();
    assert!(body.second_texture_name.is_empty() && body.parameters.is_empty());
}

/// 51c §2.8 (Q-2297): a later client's version 1 terrain stores its samples per side and its tile source count XOR the
/// constant, and its version 2 water sections their counts; it reads as the plain terrain does. The version alone
/// does not mask, a masked count out of range is refused, never guessed, and a cut fails.
#[test]
fn q_2297_a_version_1_terrain_reads_its_masked_counts() {
    const MASK: u32 = 0x1F4F_4D90;
    let mask_at = |bytes: &mut Vec<u8>, at: usize| {
        let value = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) ^ MASK;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    let plain = terrain_fixture_with_cells(Some([0; 4]));
    let (version, side) = (4 + 9, 4 + 9 + 4);
    let sources = side + 4 + 81 * 8 + 8 + 81 + 4 + 260 + 4;
    assert_eq!(&plain[sources - 4..sources + 4], &ints([1, 1])[..]);
    let mut masked = plain.clone();
    masked[version..version + 4].copy_from_slice(&1_i32.to_le_bytes());
    mask_at(&mut masked, side);
    mask_at(&mut masked, sources);
    let read = gtd::read(&masked).unwrap();
    let data = read.data.unwrap();
    let expected = gtd::read(&plain).unwrap().data.unwrap();
    assert_eq!(read.version, 1);
    assert_eq!(
        (data.samples_per_side, data.source_names.clone()),
        (9, expected.source_names)
    );
    assert_eq!(data.cells, [0; 4]);
    for prefix in 0..masked.len() {
        assert!(gtd::read(&masked[..prefix]).is_err(), "prefix {prefix}");
    }
    // A version 1 terrain with plain counts reads plain; version 0 never unmasks.
    let mut version_1 = plain.clone();
    version_1[version..version + 4].copy_from_slice(&1_i32.to_le_bytes());
    assert_eq!(gtd::read(&version_1).unwrap().data.unwrap().samples_per_side, 9);
    let mut version_0 = masked.clone();
    version_0[version..version + 4].copy_from_slice(&0_i32.to_le_bytes());
    assert!(gtd::read(&version_0).is_err());
    // An unmasked side of 10 is not a terrain side: refused.
    let mut damaged = masked;
    damaged[side..side + 4].copy_from_slice(&(10 ^ MASK).to_le_bytes());
    assert!(matches!(gtd::read(&damaged), Err(Error::Invalid { .. })));

    // Version 2 water sections: masked counts, then version 1's bodies.
    let extras = |bytes: &mut Vec<u8>| {
        bytes.extend(ints([6]));
        bytes.extend(b"n.dxt\0");
        bytes.extend((0..20).flat_map(|i| (i as f32).to_le_bytes()));
    };
    let mut river = name([0x1608, 0x0816, 0x6081]);
    river.extend(ints([2]));
    river.extend((1 ^ MASK).to_le_bytes());
    river.extend(ints([8]));
    river.extend(water_vertices(4, 8));
    river.extend(ints([18, 0]));
    extras(&mut river);
    let section = water::read_rivers(&river).unwrap();
    assert_eq!((section.version, section.bodies.len()), (2, 1));
    assert_eq!(section.bodies[0].second_texture_name, "n.dxt");
    let mut plain_count = river.clone();
    let count = 4 + 9 + 4;
    plain_count[count..count + 4].copy_from_slice(&1_i32.to_le_bytes());
    assert!(water::read_rivers(&plain_count).is_err());
    let mut pond = name([0x6081, 0x1608, 0x0816]);
    pond.extend(ints([2]));
    pond.extend(MASK.to_le_bytes());
    assert!(water::read_ponds(&pond).unwrap().bodies.is_empty());
}

/// CONV-061: the 1.097 client's terrain is 51c §2.6's version 1 body with no version and no name: it reads with an
/// empty name as version 1, the current reader refuses it, and a short or overlong file fails.
#[test]
fn conv_061_headerless_old_terrain() {
    let body = headerless_fixture();
    let terrain = gtd::read_headerless(&body).unwrap();
    assert!(terrain.name.is_empty());
    assert_eq!(terrain.version, 1);
    let data = terrain.data.unwrap();
    assert_eq!(data.samples_per_side, 9);
    assert!(data.rivers.bodies.is_empty() && data.ponds.bodies.is_empty());
    assert!(gtd::read(&body).is_err());
    for prefix in 0..body.len() {
        assert!(gtd::read_headerless(&body[..prefix]).is_err(), "prefix {prefix}");
    }
    let mut trailing = body;
    trailing.push(0);
    assert!(gtd::read_headerless(&trailing).is_err());
    // A file with the §2.6 header is not headerless.
    let mut headed = ints([1, 1]);
    headed.push(b'x');
    headed.extend(headerless_fixture());
    assert!(gtd::read_headerless(&headed).is_err());
}

/// Q-2117, Q-2118 (51c §2.6): a headerless file's ponds take the form's fixed raises. A pond whose third field is a
/// name length (0 to 49) is stored as usual; any other value starts the scale form, two `f32` and no texture, which
/// reads only when its triangle count fits its grid.
#[test]
fn conv_061_headerless_ponds_and_the_scale_form() {
    let pond = |texture: Option<&[u8]>, triangles: i32| {
        let mut body = headerless_fixture();
        let count = body.len() - 4;
        body[count..].copy_from_slice(&1_i32.to_le_bytes());
        body.extend(ints([9, 3]));
        match texture {
            Some(name) => {
                body.extend(ints([name.len() as i32]));
                body.extend(name);
            }
            None => body.extend([1.0_f32, 1.0].into_iter().flat_map(f32::to_le_bytes)),
        }
        body.extend(water_vertices(3, 9));
        body.extend(ints([triangles]));
        body
    };
    let read = |bytes: &[u8]| {
        let mut data = gtd::read_headerless(bytes).unwrap().data.unwrap();
        data.ponds.bodies.remove(0).unwrap()
    };
    let stored = read(&pond(Some(b"wave.dxt\0"), 8));
    assert_eq!(stored.texture_name, "wave.dxt");
    assert!(stored.fixed_raises);
    let scale = read(&pond(None, 8));
    assert!(scale.texture_name.is_empty());
    assert!(scale.fixed_raises);
    assert_eq!(scale.vertices.len(), 9);
    assert!(gtd::read_headerless(&pond(None, 7)).is_err());
    // The version 1 layout with its header keeps the stored form, with no raises of its own.
    let mut headed = ints([1, 1]);
    headed.push(b'x');
    headed.extend(pond(Some(b"wave.dxt\0"), 8));
    let headed = gtd::read_old(&headed).unwrap().data.unwrap();
    assert!(!headed.ponds.bodies[0].as_ref().unwrap().fixed_raises);
}

/// A 9 × 9 terrain body with no tiles, light maps, rivers or ponds.
fn headerless_fixture() -> Vec<u8> {
    let mut body = ints([9]);
    body.resize(body.len() + 9 * 9 * 8 + 8 + 9 * 9 + 260, 0);
    body.extend(ints([0, 0, 0, 0]));
    body
}

#[test]
fn t_conv_02_arch_121_map_grids_offsets_and_quarters() {
    let colour = texture(25, 0xffff);
    let four = colour.repeat(4);
    assert_eq!(tct::read(&four).unwrap().records_per_side, 2);
    assert!(tct::read_for_terrain(&four, 8).is_ok());
    assert!(tct::read_for_terrain(&four, 4).is_err());
    assert!(tct::read(&colour.repeat(2)).is_err());
    assert!(tct::read(&colour[..colour.len() - 1]).is_err());

    let light = light_fixture();
    let map = tlt::read(&light).unwrap();
    assert!(tlt::read_for_terrain(&light, 2).is_ok());
    assert!(tlt::read_for_terrain(&light, 1).is_err());
    assert_eq!(map.block(0, 1).unwrap().entries[0].sub_x, 1);
    assert_eq!(map.block(1, 0).unwrap().entries[0].sub_z, 1);
    assert!(map.block(0, 0).is_none());
    assert!(map.block(2, 0).is_none());
    assert_eq!(tlt::read(&ints([0, -1, 0, 0, -2])).unwrap().patches_per_side, 2);
    let mut invalid = light.clone();
    invalid[8..12].copy_from_slice(&20_i32.to_le_bytes());
    assert!(tlt::read_for_terrain(&invalid, 2).is_err());
    invalid[8..12].copy_from_slice(&2_i32.to_le_bytes());
    assert!(tlt::read(&invalid).is_err());
    invalid[8..12].copy_from_slice(&i32::MAX.to_le_bytes());
    assert!(tlt::read_for_terrain(&invalid, 2).is_err());
    assert!(tlt::read(&light[..light.len() - 1]).is_err());
    let mut duplicate = ints([0, 8, 2, 1, 0]);
    duplicate.extend(texture(26, 0));
    duplicate.extend(ints([1, 0]));
    duplicate.extend(texture(26, 0));
    assert!(tlt::read(&duplicate).is_err());
}

#[test]
fn t_conv_02_conv_002_inspects_all_51c_inputs() {
    let root = tempfile::tempdir().unwrap();
    let file = inspect(root.path(), "test.GTD", &terrain_fixture());
    assert_eq!(file["name"], "Synthetic");
    assert_eq!(file["data"]["samples_per_side"], 9);
    assert_eq!(file["data"]["samples"][0][3], serde_json::json!([7, 6]));
    assert_eq!(
        file["data"]["rivers"]["bodies"][0]["triangles"][0],
        serde_json::json!([4, 0, 1])
    );
    assert_eq!(file["data"]["ponds"]["bodies"][0]["triangle_count"], 8);
    let file = inspect(root.path(), "test.tct", &texture(25, 0xffff));
    assert_eq!(file["records_per_side"], 1);
    assert_eq!(file["records"][0]["format"], "A1R5G5B5");
    let file = inspect(root.path(), "test.tlt", &light_fixture());
    assert_eq!(file["blocks"][0]["patch"], serde_json::json!([0, 1]));
    assert_eq!(file["blocks"][0]["entries"][0]["sub_x"], 1);
    assert_eq!(file["blocks"][1]["patch"], serde_json::json!([1, 0]));
}

fn inspect(root: &Path, name: &str, bytes: &[u8]) -> Value {
    let path = root.join(name);
    fs::write(&path, bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("inspect")
        .arg(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn conv_040_map_110_111_terrain_numeric_reference() {
    assert_eq!(
        eval::tile_triangles(0, 0).unwrap(),
        [[[0, 0], [0, 1], [1, 1]], [[0, 0], [1, 1], [1, 0]],]
    );
    assert_eq!(
        eval::tile_triangles(1, 0).unwrap(),
        [[[1, 1], [2, 1], [2, 0]], [[1, 1], [2, 0], [1, 0]],]
    );
    let mut saddle = vec![0.0; 9];
    saddle[4] = 8.0;
    let saddle = eval::Terrain::new(3, saddle).unwrap();
    assert_eq!(saddle.height_at(1.0, 3.0), 2.0);
    assert_eq!(saddle.height_at(3.0, 1.0), 2.0);
    assert_eq!(saddle.height_at(5.0, 1.0), 2.0);
    assert_eq!(saddle.height_at(5.0, 3.0), 6.0);

    let heights = (0..9)
        .flat_map(|x| (0..9).map(move |z| 8.0 * x as f32 + 4.0 * z as f32))
        .collect();
    let plane = eval::Terrain::new(9, heights).unwrap();
    let ordinary = [-2.0_f32, 1.0, -1.0].map(|v| v / 6.0_f32.sqrt());
    let quirk = [-1.0_f32, 1.0, -1.0].map(|v| v / 3.0_f32.sqrt());
    for i in 0..3 {
        close(plane.stored_normals()[40][i], ordinary[i]);
        close(
            plane.normal_at(12.0, 16.0)[i],
            (3.0 * ordinary[i] + quirk[i]) / 4.0,
        );
    }
    assert_eq!(plane.normal_at(12.5, 16.5), [-32.0, 16.0, -16.0]);
    assert_eq!(plane.normal_at(10.0, 16.0), [0.0, 1.0, 0.0]);
    assert_eq!(plane.height_at(-3.0, 1.0), -5.0);
    assert_eq!(plane.height_at(-4.0, 1.0), eval::NO_GROUND);
    assert_eq!(plane.height_at(32.0, 1.0), eval::NO_GROUND);
    assert!(plane.is_inside(4.0, 28.0));
    assert!(!plane.is_inside(3.99, 28.0));
    assert!(plane.slope_blocks(12.5, 16.5, [1.0, 0.0, 0.0]));
    assert!(!plane.slope_blocks(12.5, 16.5, [-1.0, 0.0, 0.0]));
    assert_eq!(plane.clamp_camera([16.0, 0.0, 16.0], 0.5), [16.0, 48.5, 16.0]);
    assert_eq!(
        plane.projectile_hit([16.0, 50.0, 16.0], [0.0, -1.0, 0.0], 3.0, 1.0),
        Some([16.0, 48.1, 16.0])
    );
    assert_eq!(
        plane.pick([16.0, 70.0, 16.0], [0.0, -2.0, 0.0]),
        Some(eval::Pick::Ground([16.0, 48.0, 16.0]))
    );
    assert_eq!(
        plane.pick([16.0, 90.0, 16.0], [1.0, 0.0, 0.0]),
        Some(eval::Pick::Box([2016.0, 90.0, 16.0]))
    );
    let flat = eval::Terrain::new(33, vec![0.0; 33 * 33]).unwrap();
    assert_eq!(
        flat.pick([4.0, 24.0, 16.0], [1.0, -1.0, 0.0]),
        Some(eval::Pick::Ground([28.0, 0.0, 16.0]))
    );
}

#[test]
fn conv_040_map_116_river_numeric_reference() {
    let section = water::read_rivers(&river_fixture()).unwrap();
    let vertices: Vec<_> = section.bodies[0]
        .vertices
        .iter()
        .map(|v| wave::RiverVertex {
            position: v.position,
            uv: [v.uv0, v.uv1],
        })
        .collect();
    let mut rivers = [
        wave::River::new(vertices.clone()).unwrap(),
        wave::River::new(vertices).unwrap(),
    ];
    assert_eq!(
        rivers[0].bounds(),
        wave::Sphere {
            centre: [1.5, 10.0, 0.5],
            radius: 6.0
        }
    );
    assert_eq!(rivers[0].bob()[0].direction, 0);
    assert_eq!(
        rivers[0].bob()[1],
        wave::Bob {
            offset: 0.002,
            direction: -1
        }
    );
    assert_eq!(
        rivers[0].bob()[5],
        wave::Bob {
            offset: 0.004,
            direction: -1
        }
    );
    let mut clock = wave::Rivers::default();
    clock.advance(&mut rivers, 0.15, |_| true);
    assert_eq!(clock.caustic_frame(), 2);
    assert_eq!(rivers[0].vertices(), rivers[1].vertices());
    close(rivers[0].vertices()[1].position[1], 10.001);
    close(rivers[0].vertices()[2].position[1], 10.003);
    assert_eq!(rivers[0].vertices()[0].position[1], 10.0);
    close(rivers[0].vertices()[0].uv[0][1], 0.0015);
    close(rivers[0].vertices()[0].uv[1][1], 0.0015);
    clock.advance(&mut rivers, 0.05, |_| true);
    close(rivers[0].vertices()[1].position[1], 10.001);
    let mut selected = [false, true].into_iter();
    clock.advance(&mut rivers, 2.1, |_| selected.next().unwrap());
    assert_eq!(clock.caustic_frame(), 2);
    assert!(!rivers[0].visible());
    assert!(rivers[1].visible());
    close(rivers[0].vertices()[2].position[1], 10.003);
    close(rivers[1].vertices()[2].position[1], 10.007);
}

#[test]
fn conv_040_map_117_pond_numeric_reference() {
    let section = water::read_ponds(&pond_fixture()).unwrap();
    let pond = section.bodies[0].as_ref().unwrap();
    let mut positions: Vec<_> = pond.vertices.iter().map(|v| v.position).collect();
    positions[8][0] = 500.0;
    let build = || wave::Pond::new(pond.row_width, positions.clone(), pond.wave_height).unwrap();
    let mut state = build();
    assert_eq!(state.ceiling(), 12.0);
    close(state.ripple_limit(), 0.48);
    assert_eq!(state.vertices()[0][1], 12.0);
    assert_eq!(state.vertices()[3][1], 11.0);
    assert_eq!(
        state.bounds(),
        wave::Sphere {
            centre: [1.0, 10.0, 0.5],
            radius: 2.0
        }
    );
    state.step();
    close(state.velocity()[0], -0.48 * 4.949_747_6 * 0.001);
    close(state.velocity()[3], -0.48 * 0.001);
    close(state.velocity()[4], 0.48 * (1.0 + 4.949_747_6) * 0.001);
    assert_eq!(state.velocity()[8], 0.0);

    let mut clock = wave::Ponds::default();
    let mut ponds = [build(), build()];
    let mut visible = [true, false].into_iter();
    clock.warm_up(&mut ponds, |_| visible.next().unwrap());
    assert_ne!(ponds[0].vertices(), build().vertices());
    assert_eq!(ponds[1].vertices(), build().vertices());
    let mut manual = build();
    for _ in 0..2000 {
        manual.step();
    }
    assert_eq!(ponds[0].vertices(), manual.vertices());
    assert_eq!(clock.advance(&mut ponds, 36.0, |_| true), 0);
    assert_eq!(clock.advance(&mut ponds, 36.0, |_| true), 1);
    assert_eq!(clock.advance(&mut ponds, 18.0, |_| true), 3);
    assert_eq!(clock.advance(&mut ponds, 0.05, |_| false), 0);
    assert!(!ponds[0].visible());

    let view = wave::View {
        eye: [0.0; 3],
        far_plane: 10.0,
        planes: [[0.0, 1.0, 0.0, 0.0]; 6],
    };
    assert!(view.includes(wave::Sphere {
        centre: [11.0, 0.0, 0.0],
        radius: 1.0
    }));
    assert!(!view.includes(wave::Sphere {
        centre: [11.1, 0.0, 0.0],
        radius: 1.0
    }));
    assert!(!view.includes(wave::Sphere {
        centre: [0.0, -1.0, 0.0],
        radius: 1.0
    }));
}

fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.000_01, "{actual} != {expected}");
}

fn ints<const N: usize>(values: [i32; N]) -> Vec<u8> {
    values.into_iter().flat_map(i32::to_le_bytes).collect()
}

fn name([mut key, multiplier, addend]: [u16; 3]) -> Vec<u8> {
    let plain = b"Synthetic";
    let mut bytes = ints([plain.len() as i32]);
    for &p in plain {
        let c = p ^ (key >> 8) as u8;
        bytes.push(c);
        key = key
            .wrapping_add(u16::from(c))
            .wrapping_mul(multiplier)
            .wrapping_add(addend);
    }
    bytes
}

fn terrain_fixture() -> Vec<u8> {
    terrain_fixture_with_cells(None)
}

/// The synthetic terrain, with a 2613-era terrain's cell bytes after its grass mask when `cells` is given.
fn terrain_fixture_with_cells(cells: Option<[u8; 4]>) -> Vec<u8> {
    let mut bytes = name([0x0816, 0x6081, 0x1608]);
    bytes.extend(ints([0, 9]));
    for x in 0..9 {
        for z in 0..9 {
            bytes.extend((x as f32 * 7.0 + z as f32).to_le_bytes());
            bytes.extend((0x8000_0001_u32 | 7 << 1 | 6 << 6 | 1023 << 21).to_le_bytes());
        }
    }
    bytes.extend(32.0_f32.to_le_bytes());
    bytes.extend(1536.0_f32.sqrt().to_le_bytes());
    bytes.extend([0; 81]);
    if let Some(cells) = cells {
        bytes.extend(cells);
    }
    bytes.extend(padded(b"test_grass"));
    bytes.extend(ints([1, 1]));
    bytes.extend(padded(b"dtex\\synthetic.gtt"));
    bytes.extend(0_i16.to_le_bytes());
    bytes.extend(2_i16.to_le_bytes());
    bytes.extend(ints([1]));
    bytes.extend(0_i16.to_le_bytes());
    bytes.extend(1_i16.to_le_bytes());
    bytes.extend(texture(26, 0));
    bytes.extend(river_fixture());
    bytes.extend(pond_fixture());
    bytes
}

fn padded(name: &[u8]) -> [u8; 260] {
    let mut bytes = [0xff; 260];
    bytes[..name.len()].copy_from_slice(name);
    bytes[name.len()] = 0;
    bytes
}

fn water_vertices(width: usize, count: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for i in 0..count {
        let x = (i % width) as f32;
        let z = (i / width) as f32;
        bytes.extend([x, 10.0, z, 0.0, 1.0, 0.0].into_iter().flat_map(f32::to_le_bytes));
        bytes.extend(0xffff_ffff_u32.to_le_bytes());
        bytes.extend([x, z, x, z].into_iter().flat_map(f32::to_le_bytes));
    }
    bytes
}

fn river_fixture() -> Vec<u8> {
    let mut bytes = name([0x1608, 0x0816, 0x6081]);
    bytes.extend(ints([0, 1, 8]));
    bytes.extend(water_vertices(4, 8));
    bytes.extend(ints([18, 0]));
    bytes
}

fn pond_fixture() -> Vec<u8> {
    let mut bytes = name([0x6081, 0x1608, 0x0816]);
    bytes.extend(ints([0, 2, 9, 3, 0]));
    bytes.extend(water_vertices(3, 9));
    bytes.extend(1.0_f32.to_le_bytes());
    bytes.extend(ints([8, 0]));
    bytes
}

fn texture(format: i32, pixel: u16) -> Vec<u8> {
    let mut bytes = ints([0]);
    bytes.extend(b"NTF\x03");
    bytes.extend(ints([4, 4, format, 0]));
    bytes.extend(pixel.to_le_bytes().repeat(16));
    bytes
}

fn light_fixture() -> Vec<u8> {
    // The first block has a one-byte name. The next block starts at an unaligned offset.
    let mut record = texture(26, 0x3000);
    record[0] = 1;
    record.insert(4, b'x');
    let mut bytes = ints([0, 0, 32 + record.len() as i32, 20, -1, 1, 1, 0]);
    bytes.extend(&record);
    bytes.extend(ints([1, 0, 1]));
    bytes.extend(record);
    bytes
}

#[test]
fn t_conv_01_conv_003_map_110_113_115_117_convert_and_verify_terrain() {
    use cs_formats::{
        terrain as cs,
        texture::{self, ColorSpace, Packed16, Payload, PixelFormat},
    };

    const SIDE: i32 = 65;
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("client");
    let out = root.path().join("out");
    fs::create_dir_all(input.join("Zones")).unwrap();
    fs::create_dir_all(input.join("DTex")).unwrap();
    fs::create_dir_all(input.join("Misc/River")).unwrap();
    program::write_program(&input);

    let mut gtd = ints([0, 0, SIDE]);
    for x in 0..SIDE {
        for z in 0..SIDE {
            let height = 2.0 * x as f32 + z as f32 + f32::from((x + z) % 2 == 1);
            gtd.extend(height.to_le_bytes());
            let first = (x % 8) as u32;
            let second = (z % 8) as u32;
            let layer_2 = if z % 2 == 0 { 1 } else { 1023 };
            let full = u32::from(x % 2 == 0);
            let bits = 1u32 << 31 | full | first << 1 | second << 6 | 2 << 11 | layer_2 << 21;
            gtd.extend(bits.to_le_bytes());
        }
    }
    gtd.extend([0; 8 * 8 * 8 + 65 * 65 + 260]);
    gtd.extend(ints([3, 2]));
    gtd.extend(padded(b"DTex\\Tiles.GTT"));
    gtd.extend(padded(b"DTex\\Missing.GTT"));
    // Two records in reverse order, with an absent group in between.
    gtd.extend([0i16, 1, 1, 0, 0, 0].into_iter().flat_map(i16::to_le_bytes));
    gtd.extend(ints([0, 0, 0, 0, 0, 0, 1, 9, 3, 9]));
    gtd.extend(b"wave.dxt\0");
    let mut vertices = water_vertices(3, 9);
    // Move the middle vertex across the left edge to fold the grid.
    vertices[4 * 44..][..4].copy_from_slice(&(-2.0_f32).to_le_bytes());
    gtd.extend(vertices);
    gtd.extend(1.0_f32.to_le_bytes());
    gtd.extend(ints([8]));
    fs::write(input.join("Zones/Synthetic.gtd"), gtd).unwrap();
    fs::write(input.join("Misc/River/wave.dxt"), texture(25, 0x801f)).unwrap();

    let group: Vec<_> = [0x801f, 0xfc00]
        .into_iter()
        .flat_map(|pixel| packed_terrain_texture(32, 25, |_, _, _| pixel))
        .collect();
    fs::write(input.join("DTex/Tiles.GTT"), group).unwrap();
    let tct: Vec<_> = (0..4)
        .flat_map(|record| {
            packed_terrain_texture(128, 25, |level, row, _| {
                0x8000 | ((record + 1) << 10) | (u16::from(row != 0) << 5) | level as u16
            })
        })
        .collect();
    fs::write(input.join("Zones/Synthetic.tct"), tct).unwrap();
    let mut tlt = ints([0]).into_iter().chain([0; 64 * 4]).collect::<Vec<_>>();
    // The stock table is z-major. Place one asymmetric block in patch (2, 1),
    // quarter (1, 0), with different first and last rows at every mip.
    tlt[4 + (2 + 8) * 4..4 + (3 + 8) * 4].copy_from_slice(&(4i32 + 64 * 4).to_le_bytes());
    tlt.extend(ints([1, 1, 0]));
    tlt.extend(packed_terrain_texture(32, 26, |level, row, column| {
        let alpha = 8 + level as u16 + u16::from(row != 0);
        (alpha << 12) | 0x0570 | (column % 16) as u16
    }));
    fs::write(input.join("Zones/Synthetic.tlt"), tlt).unwrap();

    let binary = env!("CARGO_BIN_EXE_cs-convert");
    let output = std::process::Command::new(binary)
        .args(["convert", "--client"])
        .arg(&input)
        .arg("--out")
        .arg(&out)
        // CONV-012 (Q-1567): terrains are rooted at the zone list, which this client lacks.
        .args(["--all", "--only", "gtd", "--jobs", "8"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let package = out.join("ko1534.base");
    let path = package.join("zones/synthetic.csterrain");
    let mut terrain = cs::read(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(terrain.header.origin, [0.0, -256.0]);
    assert_eq!(terrain.heights[0], 64.0);
    assert_eq!(terrain.heights[64], 192.0);
    assert_eq!(terrain.heights[64 * 65], 0.0);
    let ponds = terrain.water.as_ref().unwrap();
    assert_eq!(ponds.len(), 1);
    assert_eq!(ponds[0].kind, cs::WaterKind::Pond);
    assert_eq!(ponds[0].vertices[4].position, [-2.0, 10.0, -1.0]);
    assert_eq!(
        terrain.tiles.as_deref().unwrap(),
        ["dtex/tiles.1.ktx2", "", "dtex/tiles.0.ktx2"]
    );
    assert!(terrain.tile_texture(1).is_none());
    assert!(!terrain.cells[63 * 64].uses_colour_map(&terrain));
    for id in terrain
        .tiles
        .as_deref()
        .unwrap()
        .iter()
        .filter(|id| !id.is_empty())
    {
        texture::validate(&fs::read(package.join(id)).unwrap()).unwrap();
    }
    let report: Value = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    assert!(
        report["missing_references"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!({
                "file": "zones/synthetic.gtd",
                "reference": "DTex\\Missing.GTT",
                "reason": "not_indexed",
                "code": "reference_not_indexed",
            }))
    );
    let mirrored_codes = [0, 3, 2, 1, 4, 5, 6, 7];
    for (stock_code, engine_code) in mirrored_codes.into_iter().enumerate() {
        let first = terrain.cells[63 * 64 + stock_code];
        let second = terrain.cells[(63 - stock_code) * 64];
        assert_eq!(first.orientations, [engine_code, 0]);
        assert_eq!(first.colour_map_cell, stock_code % 2 == 1);
        assert_eq!(second.orientations, [0, engine_code]);
        assert_eq!(
            second.tiles,
            [2, if stock_code % 2 == 0 { 1 } else { cs::NO_TILE }],
        );
    }

    let colours = terrain.colour_map.as_ref().unwrap();
    assert_eq!(colours.records_per_side, 2);
    assert_eq!(
        colours.records,
        [
            "zones/synthetic.cmap.0_0.ktx2",
            "zones/synthetic.cmap.1_0.ktx2",
            "zones/synthetic.cmap.0_1.ktx2",
            "zones/synthetic.cmap.1_1.ktx2",
        ]
    );
    for (id, stock_record) in colours.records.iter().zip([1, 3, 0, 2]) {
        let bytes = fs::read(package.join(id)).unwrap();
        let texture = texture::read(&bytes).unwrap();
        assert_eq!(texture.info().payload, Payload::Native(PixelFormat::Rgba8));
        assert_eq!(texture.levels().len(), 6);
        let red = cs_formats::texture::expand_packed_pixel(
            cs_formats::texture::Packed16::A1R5G5B5,
            (stock_record + 1) << 10,
        )[0];
        for (level, mip) in texture.levels().iter().enumerate() {
            let last_row = (mip.height - 1) * mip.width * 4;
            assert_eq!(&mip.stored_bytes[..2], &[red, 0]);
            assert_eq!(&mip.stored_bytes[last_row as usize..][..2], &[red, 8]);
            assert_eq!(mip.stored_bytes[2], ((level << 3) | (level >> 2)) as u8);
        }
    }
    let light = terrain.light_map.as_ref().unwrap();
    assert_eq!(
        (light.texels_per_cell, light.used_texels, light.darkness),
        (8, 6, 1.0)
    );
    let light_path = package.join(&light.texture);
    let mut light_bytes = fs::read(&light_path).unwrap();
    let atlas = texture::read(&light_bytes).unwrap();
    assert_eq!(
        atlas.info().payload,
        Payload::Native(PixelFormat::Packed16(Packed16::A4R4G4B4))
    );
    assert_eq!(atlas.info().color_space, ColorSpace::Srgb);
    assert_eq!(atlas.levels().len(), 4);
    let mut last_mip_texel_offset = 0;
    for (level, mip) in atlas.levels().iter().enumerate() {
        let width = mip.width as usize;
        let edge = 32 >> level;
        let start = (width - 3 * edge) * width + 5 * edge;
        let texels = mip.stored_bytes.as_chunks::<2>().0;
        assert_eq!(texels[start - 1], [0; 2]);
        assert_eq!(texels[start], [0x70, 0x85 + 16 * level as u8]);
        assert_eq!(texels[start + width + 1], [0x71, 0x95 + 16 * level as u8]);
        assert_eq!(texels[start + edge], [0; 2]);
        last_mip_texel_offset =
            mip.stored_bytes.as_ptr() as usize - light_bytes.as_ptr() as usize + 2 * start;
    }

    let verify = |code| {
        let output = std::process::Command::new(binary)
            .args(["verify", "--client"])
            .arg(&input)
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let check = verify(0);
    assert_eq!(check["counts"]["MAP-103 terrain query points"], 10_000);
    assert_eq!(check["counts"]["MAP-111 stored normal directions"], 4225);
    assert_eq!(check["counts"]["MAP-111 stored normal lengths"], 4225);
    assert_eq!(check["counts"]["MAP-112 cell layers and orientations"], 4096);
    assert_eq!(check["counts"]["MAP-113 empty tile entries"], 1);
    assert_eq!(check["counts"]["MAP-114 colour-map cells"], 4096);
    assert_eq!(check["counts"]["MAP-114 colour-map records"], 4);
    assert_eq!(check["counts"]["MAP-114 stored colour-map texels"], 87_360);
    assert_eq!(check["counts"]["MAP-115 stored light-map texels"], 1360);
    assert_eq!(check["counts"]["MAP-115 empty light-map texels"], 255 * 1360);
    assert!(
        check["counts"]["MAP-115 differing light-map boundary taps"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(
        check["counts"]["MAP-117 pond grids with non-front-facing triangles"],
        1
    );
    assert!(check["failures"].as_object().unwrap().is_empty());

    let colour_path = package.join(&colours.records[0]);
    let mut colour_bytes = fs::read(&colour_path).unwrap();
    let colour_offset = texture::read(&colour_bytes).unwrap().levels()[5]
        .stored_bytes
        .as_ptr() as usize
        - colour_bytes.as_ptr() as usize;
    colour_bytes[colour_offset] ^= 1;
    fs::write(&colour_path, &colour_bytes).unwrap();
    assert_eq!(
        verify(1)["failures"]["MAP-114 stored colour-map texels differ"],
        1
    );
    colour_bytes[colour_offset] ^= 1;
    fs::write(&colour_path, &colour_bytes).unwrap();

    light_bytes[last_mip_texel_offset] ^= 1;
    fs::write(&light_path, &light_bytes).unwrap();
    assert_eq!(verify(1)["failures"]["MAP-115 light-map texels differ"], 1);
    light_bytes[last_mip_texel_offset] ^= 1;
    fs::write(&light_path, &light_bytes).unwrap();

    let original_height = terrain.heights[0];
    terrain.heights[0] += 1.0;
    fs::write(&path, cs::write(&terrain).unwrap()).unwrap();
    assert_eq!(verify(1)["failures"]["MAP-110 sample heights differ"], 1);

    terrain.heights[0] = original_height;
    terrain.normals.as_mut().unwrap()[0][1] /= 2;
    fs::write(&path, cs::write(&terrain).unwrap()).unwrap();
    let check = verify(1);
    assert_eq!(check["failures"]["MAP-111 stored normal lengths differ"], 1);
    assert!(
        check["failures"]
            .get("MAP-111 stored normal directions differ")
            .is_none()
    );
}

fn packed_terrain_texture(side: usize, format: i32, pixel: impl Fn(usize, usize, usize) -> u16) -> Vec<u8> {
    let mut bytes = ints([0]);
    bytes.extend(b"NTF\x03");
    bytes.extend(ints([side as i32, side as i32, format, 1]));
    for (level, width) in std::iter::successors(Some(side), |width| Some(width / 2))
        .take_while(|&width| width >= 4)
        .enumerate()
    {
        for row in 0..width {
            for column in 0..width {
                bytes.extend(pixel(level, row, column).to_le_bytes());
            }
        }
    }
    bytes
}
