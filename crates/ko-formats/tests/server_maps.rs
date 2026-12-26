use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

use ko_formats::server_maps::{
    EvtCheckError, EvtError, EvtUnreadable, SmdCheckError, SmdError, check_smd, evt, parse_evt_int, read_evt,
    read_quests_evt, read_smd, smd,
};

struct SmdOffsets {
    heights: usize,
    extent: usize,
    collision_faces: usize,
    collision_cells: usize,
    cell_shapes: usize,
    sub_cells: usize,
    objects: usize,
    tiles: usize,
    respawn_areas: usize,
    warps: usize,
    warp0_name: usize,
    warp0_announcement: usize,
    sub_cell_first_index: usize,
}

fn push_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_i32(buf: &mut Vec<u8>, v: i32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_fixed_text(buf: &mut Vec<u8>, len: usize, text: &[u8]) {
    assert!(text.len() < len);
    buf.extend_from_slice(text);
    buf.resize(buf.len() + (len - text.len()), 0);
}

/// Build a synthetic `n = 4` `.smd` matching 51k §2.2 with every block non-empty.
fn build_synthetic_smd() -> (Vec<u8>, SmdOffsets) {
    let n: usize = 4;
    let unit: f32 = 4.0;
    let extent: f32 = (n - 1) as f32 * unit; // 12.0 m -> 1x1 16m collision cell
    let mut buf = Vec::new();

    // 2.2.1 Terrain header
    push_i32(&mut buf, n as i32);
    push_f32(&mut buf, unit);

    // 2.2.2 Heights (z-major: entry vz * n + vx)
    let heights = buf.len();
    for vz in 0..n {
        for vx in 0..n {
            push_f32(&mut buf, (vz * 10 + vx) as f32 + 0.25);
        }
    }

    // 2.2.3 Map extent
    let extent_offset = buf.len();
    push_f32(&mut buf, extent);
    push_f32(&mut buf, extent);

    // 2.2.4 Collision faces (2 triangles = 6 vertices)
    let collision_faces = buf.len();
    push_i32(&mut buf, 2);
    let verts = [
        [1.0, 2.0, 3.0],
        [4.0, 5.0, 6.0],
        [7.0, 8.0, 9.0],
        [2.0, 3.0, 4.0],
        [5.0, 6.0, 7.0],
        [8.0, 9.0, 10.0],
    ];
    for [x, y, z] in verts {
        push_f32(&mut buf, x);
        push_f32(&mut buf, y);
        push_f32(&mut buf, z);
    }

    // 2.2.5 Collision cell grid (ceil(12/16) = 1 x 1 cell)
    let collision_cells = buf.len();
    push_i32(&mut buf, 2); // non-zero present flag (observed 1 and 2)
    let cell_shapes = buf.len();
    push_i32(&mut buf, 2); // 2 shape ids
    push_u16(&mut buf, 17);
    push_u16(&mut buf, 42);
    let sub_cells = buf.len();
    let mut sub_cell_first_index = 0;
    for sub_idx in 0..16 {
        if sub_idx == 9 {
            // sub_z = 2, sub_x = 1: 2 faces referencing indices 0..=5
            push_i32(&mut buf, 2);
            sub_cell_first_index = buf.len();
            push_u32(&mut buf, 0);
            push_u32(&mut buf, 1);
            push_u32(&mut buf, 2);
            push_u32(&mut buf, 3);
            push_u32(&mut buf, 4);
            push_u32(&mut buf, 5);
        } else {
            push_i32(&mut buf, 0);
        }
    }

    // 2.2.6 Objects (2 records, 24 bytes each)
    let objects = buf.len();
    push_i32(&mut buf, 2);
    // Object 0: nation-1 bind point
    push_i32(&mut buf, 1); // nation
    push_i16(&mut buf, 101); // index
    push_i16(&mut buf, 0); // kind = bind point
    push_i16(&mut buf, 0); // controlled_number
    push_i16(&mut buf, 1); // status
    push_f32(&mut buf, 4.0);
    push_f32(&mut buf, 1.5);
    push_f32(&mut buf, 8.0);
    // Object 1: Warp point
    push_i32(&mut buf, 0); // nation = any
    push_i16(&mut buf, 205); // index
    push_i16(&mut buf, 5); // kind = warp point
    push_i16(&mut buf, 11); // controlled_number = warp group
    push_i16(&mut buf, 1); // status
    push_f32(&mut buf, 10.0);
    push_f32(&mut buf, 2.0);
    push_f32(&mut buf, 6.0);

    // 2.2.7 Walkability and event grid (x-major: entry tx * n + tz)
    let tiles = buf.len();
    // Choose distinct values at all four corners and interior to prove x-major order:
    // (0,0)=0, (3,0)=1001, (0,3)=31, (3,3)=2001, others distinct.
    let tile_at = |tx: usize, tz: usize| -> i16 {
        match (tx, tz) {
            (0, 0) => 0,
            (3, 0) => 1001,
            (0, 3) => 31,
            (3, 3) => 2001,
            (1, 2) => 36,
            _ => 1,
        }
    };
    for tx in 0..n {
        for tz in 0..n {
            push_i16(&mut buf, tile_at(tx, tz));
        }
    }

    // 2.2.8 Respawn areas (2 records, 20 bytes each)
    let respawn_areas = buf.len();
    push_i32(&mut buf, 2);
    for (x, y, z, depth, width) in [(2.0, 0.5, 3.0, 6.0, 8.0), (9.0, 1.0, 10.0, 4.0, 5.0)] {
        push_f32(&mut buf, x);
        push_f32(&mut buf, y);
        push_f32(&mut buf, z);
        push_f32(&mut buf, depth);
        push_f32(&mut buf, width);
    }

    // 2.2.9 Warp list (2 records, 320 bytes each)
    let warps = buf.len();
    push_i32(&mut buf, 2);

    // Warp 0 with CP949 bytes [0x81, 0x41] ("갂") and non-zero trailing padding 207
    push_i16(&mut buf, 111); // id -> group 11
    let warp0_name = buf.len();
    push_fixed_text(&mut buf, 32, b"Test Keep");
    let warp0_announcement = buf.len();
    push_fixed_text(&mut buf, 256, b"Warp \x81\x41");
    push_u16(&mut buf, 0); // padding 290
    push_u32(&mut buf, 500); // price
    push_i16(&mut buf, 21); // destination_zone
    push_u16(&mut buf, 0); // padding 298
    push_f32(&mut buf, 300.0);
    push_f32(&mut buf, 12.5);
    push_f32(&mut buf, 400.0);
    push_f32(&mut buf, 5.0);
    push_i16(&mut buf, 1); // nation
    push_u16(&mut buf, 207); // non-zero trailing padding (51k §2.2.9: ignore)

    // Warp 1
    push_i16(&mut buf, 112);
    push_fixed_text(&mut buf, 32, b"Synthetic Field");
    push_fixed_text(&mut buf, 256, b"");
    push_u16(&mut buf, 0);
    push_u32(&mut buf, 0);
    push_i16(&mut buf, 1);
    push_u16(&mut buf, 0);
    push_f32(&mut buf, 512.0);
    push_f32(&mut buf, 0.0);
    push_f32(&mut buf, 640.0);
    push_f32(&mut buf, 10.0);
    push_i16(&mut buf, 2);
    push_u16(&mut buf, 322);

    (
        buf,
        SmdOffsets {
            heights,
            extent: extent_offset,
            collision_faces,
            collision_cells,
            cell_shapes,
            sub_cells,
            objects,
            tiles,
            respawn_areas,
            warps,
            warp0_name,
            warp0_announcement,
            sub_cell_first_index,
        },
    )
}

#[test]
fn svd_116_synthetic_smd_round_trips_every_block() {
    let (bytes, _) = build_synthetic_smd();
    let parsed = read_smd(&bytes).expect("synthetic SMD should parse");

    assert_eq!(parsed.grid_size, 4);
    assert_eq!(parsed.grid_unit, 4.0);
    assert_eq!(parsed.map_width, 12.0);
    assert_eq!(parsed.map_length, 12.0);
    assert_eq!(parsed.heights.len(), 16);
    assert_eq!(parsed.height(0, 0), Some(0.25));
    assert_eq!(parsed.height(3, 0), Some(3.25));
    assert_eq!(parsed.height(0, 3), Some(30.25));
    assert_eq!(parsed.height(3, 3), Some(33.25));
    assert_eq!(parsed.height(4, 0), None);
    assert_eq!(parsed.height(0, 4), None);

    assert_eq!(parsed.collision.face_count(), 2);
    assert_eq!(parsed.collision.vertices.len(), 6);
    assert_eq!(parsed.collision.vertices[0], [1.0, 2.0, 3.0]);
    assert_eq!(parsed.collision.vertices[5], [8.0, 9.0, 10.0]);
    assert_eq!((parsed.collision.columns, parsed.collision.rows), (1, 1));
    let cell = parsed.collision.cell(0, 0).expect("cell (0,0) present");
    assert_eq!(cell.present_flag, 2);
    assert_eq!(cell.shape_ids, vec![17, 42]);
    assert_eq!(cell.sub_cells[9], vec![[0, 1, 2], [3, 4, 5]]);
    assert!(cell.sub_cells[0].is_empty());

    assert_eq!(parsed.objects.len(), 2);
    assert_eq!(parsed.objects[0].nation, 1);
    assert_eq!(parsed.objects[0].index, 101);
    assert_eq!(parsed.objects[0].kind, 0);
    assert_eq!(parsed.objects[0].position(), [4.0, 1.5, 8.0]);
    assert_eq!(parsed.objects[1].index, 205);
    assert_eq!(parsed.objects[1].kind, 5);
    assert_eq!(parsed.objects[1].controlled_number, 11);

    // Tile grid corners and interior (x-major: entry tx * n + tz)
    assert_eq!(parsed.tile(0, 0), Some(0));
    assert_eq!(parsed.tile(3, 0), Some(1001));
    assert_eq!(parsed.tile(0, 3), Some(31));
    assert_eq!(parsed.tile(3, 3), Some(2001));
    assert_eq!(parsed.tile(1, 2), Some(36));
    assert_eq!(parsed.tile(2, 1), Some(1));
    assert_eq!(parsed.tile(4, 0), None);
    assert_eq!(parsed.tile(0, 4), None);

    assert_eq!(parsed.respawn_areas.len(), 2);
    assert_eq!(parsed.respawn_areas[0].position(), [2.0, 0.5, 3.0]);
    assert_eq!(
        (parsed.respawn_areas[0].depth, parsed.respawn_areas[0].width),
        (6.0, 8.0)
    );
    assert_eq!(parsed.respawn_areas[1].position(), [9.0, 1.0, 10.0]);

    assert_eq!(parsed.warps.len(), 2);
    assert_eq!(parsed.warps[0].id, 111);
    assert_eq!(parsed.warps[0].group(), 11);
    assert_eq!(parsed.warps[0].name, "Test Keep");
    assert_eq!(parsed.warps[0].announcement, "Warp 갂");
    // Q-2288: each text's bytes before its zero are kept as stored.
    assert_eq!(parsed.warps[0].name_bytes, b"Test Keep");
    assert_eq!(parsed.warps[0].announcement_bytes, b"Warp \x81\x41");
    assert_eq!(parsed.warps[0].price, 500);
    assert_eq!(parsed.warps[0].destination_zone, 21);
    assert_eq!(parsed.warps[0].destination(), [300.0, 12.5, 400.0]);
    assert_eq!(parsed.warps[0].radius, 5.0);
    assert_eq!(parsed.warps[0].nation, 1);
    assert_eq!(parsed.warps[1].id, 112);
    assert_eq!(parsed.warps[1].announcement, "");
    assert_eq!(parsed.warps[1].nation, 2);

    assert!(check_smd(&parsed).is_empty());
}

#[test]
fn svd_116_smd_multi_cell_grid_handles_empty_and_present_cells() {
    // n = 6, unit = 4.0 -> extent = 20.0 -> ceil(20/16) = 2x2 collision cells
    let n = 6usize;
    let mut buf = Vec::new();
    push_i32(&mut buf, n as i32);
    push_f32(&mut buf, 4.0);
    for _ in 0..(n * n) {
        push_f32(&mut buf, 0.0);
    }
    push_f32(&mut buf, 20.0);
    push_f32(&mut buf, 20.0);
    // 1 face
    push_i32(&mut buf, 1);
    for _ in 0..9 {
        push_f32(&mut buf, 1.0);
    }
    // 4 cells (z outer, x inner): (0,0)=empty, (1,0)=present(1), (0,1)=empty, (1,1)=present(2)
    push_i32(&mut buf, 0);
    push_i32(&mut buf, 1);
    push_i32(&mut buf, 0); // 0 shapes
    for _ in 0..16 {
        push_i32(&mut buf, 0);
    }
    push_i32(&mut buf, 0);
    push_i32(&mut buf, 2);
    push_i32(&mut buf, 1);
    push_u16(&mut buf, 9);
    for sub in 0..16 {
        if sub == 0 {
            push_i32(&mut buf, 1);
            push_u32(&mut buf, 0);
            push_u32(&mut buf, 1);
            push_u32(&mut buf, 2);
        } else {
            push_i32(&mut buf, 0);
        }
    }
    push_i32(&mut buf, 0); // objects
    for _ in 0..(n * n) {
        push_i16(&mut buf, 1);
    }
    push_i32(&mut buf, 0); // respawn areas
    push_i32(&mut buf, 0); // warps

    let parsed = read_smd(&buf).unwrap();
    assert_eq!((parsed.collision.columns, parsed.collision.rows), (2, 2));
    assert!(parsed.collision.cell(0, 0).is_none());
    assert_eq!(parsed.collision.cell(1, 0).unwrap().present_flag, 1);
    assert!(parsed.collision.cell(0, 1).is_none());
    let c11 = parsed.collision.cell(1, 1).unwrap();
    assert_eq!(c11.present_flag, 2);
    assert_eq!(c11.shape_ids, vec![9]);
    assert_eq!(c11.sub_cells[0], vec![[0, 1, 2]]);
}

#[test]
fn svd_116_smd_rejects_every_51k_2_5_check_failure() {
    let (base, offsets) = build_synthetic_smd();

    // 1a. Extent mismatch (width)
    let mut bad_width = base.clone();
    bad_width[offsets.extent..offsets.extent + 4].copy_from_slice(&16.0_f32.to_le_bytes());
    assert_eq!(
        read_smd(&bad_width),
        Err(SmdError::CheckFailed(SmdCheckError::ExtentMismatch {
            width: 16.0,
            length: 12.0,
            expected: 12.0,
        }))
    );

    // 1b. Extent mismatch (length)
    let mut bad_length = base.clone();
    bad_length[offsets.extent + 4..offsets.extent + 8].copy_from_slice(&8.0_f32.to_le_bytes());
    assert_eq!(
        read_smd(&bad_length),
        Err(SmdError::CheckFailed(SmdCheckError::ExtentMismatch {
            width: 12.0,
            length: 8.0,
            expected: 12.0,
        }))
    );

    // 2. Face vertex index >= 3 * face_count (6)
    let mut bad_index = base.clone();
    bad_index[offsets.sub_cell_first_index..offsets.sub_cell_first_index + 4]
        .copy_from_slice(&6_u32.to_le_bytes());
    assert_eq!(
        read_smd(&bad_index),
        Err(SmdError::CheckFailed(SmdCheckError::FaceIndexOutOfRange {
            cell_x: 0,
            cell_z: 0,
            sub_x: 1,
            sub_z: 2,
            index: 6,
            vertex_count: 6,
        }))
    );

    // 3a. Unterminated warp name
    let mut bad_name = base.clone();
    bad_name[offsets.warp0_name..offsets.warp0_name + 32].fill(b'A');
    assert_eq!(
        read_smd(&bad_name),
        Err(SmdError::CheckFailed(SmdCheckError::UnterminatedText {
            warp_index: 0,
            field: "name",
        }))
    );

    // 3b. Unterminated warp announcement
    let mut bad_ann = base.clone();
    bad_ann[offsets.warp0_announcement..offsets.warp0_announcement + 256].fill(b'B');
    assert_eq!(
        read_smd(&bad_ann),
        Err(SmdError::CheckFailed(SmdCheckError::UnterminatedText {
            warp_index: 0,
            field: "announcement",
        }))
    );

    // 4. Trailing bytes
    let mut trailing = base.clone();
    trailing.extend_from_slice(&[1, 2, 3]);
    assert_eq!(
        read_smd(&trailing),
        Err(SmdError::CheckFailed(SmdCheckError::TrailingBytes {
            count: 3,
            offset: base.len(),
        }))
    );

    // Direct check_smd on mutated in-memory Smd
    let mut mutated = read_smd(&base).unwrap();
    mutated.map_width = 99.0;
    mutated.collision.cells[0].as_deref_mut().unwrap().sub_cells[9][0][2] = 99;
    let checks = check_smd(&mutated);
    assert_eq!(checks.len(), 2);
    assert!(matches!(checks[0], SmdCheckError::ExtentMismatch { .. }));
    assert!(matches!(
        checks[1],
        SmdCheckError::FaceIndexOutOfRange { index: 99, .. }
    ));
}

#[test]
fn svd_116_smd_rejects_truncation_at_every_boundary_and_oversized_counts() {
    let (base, offsets) = build_synthetic_smd();

    // Every block boundary (truncated right at or inside each block) must fail.
    for boundary in [
        0,
        4,
        offsets.heights,
        offsets.heights + 1,
        offsets.extent,
        offsets.extent + 4,
        offsets.collision_faces,
        offsets.collision_faces + 4,
        offsets.collision_cells,
        offsets.cell_shapes,
        offsets.cell_shapes + 4,
        offsets.sub_cells,
        offsets.sub_cell_first_index,
        offsets.objects,
        offsets.objects + 4,
        offsets.tiles,
        offsets.tiles + 2,
        offsets.respawn_areas,
        offsets.respawn_areas + 4,
        offsets.warps,
        offsets.warps + 4,
        base.len() - 1,
    ] {
        assert!(
            read_smd(&base[..boundary]).is_err(),
            "truncation at offset {boundary} should fail"
        );
    }

    // Exhaustive prefix truncation check across the entire synthetic SMD.
    for len in 0..base.len() {
        assert!(read_smd(&base[..len]).is_err(), "prefix len {len} should fail");
    }

    // Oversized and negative counts at every counted block.
    for (name, offset) in [
        ("collision_faces", offsets.collision_faces),
        ("cell_shapes", offsets.cell_shapes),
        ("sub_cells", offsets.sub_cells),
        ("objects", offsets.objects),
        ("respawn_areas", offsets.respawn_areas),
        ("warps", offsets.warps),
    ] {
        let mut huge = base.clone();
        huge[offset..offset + 4].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(
            matches!(read_smd(&huge), Err(SmdError::CountExceedsRemaining { .. })),
            "{name} oversized count should fail with CountExceedsRemaining"
        );

        let mut negative = base.clone();
        negative[offset..offset + 4].copy_from_slice(&(-1_i32).to_le_bytes());
        assert!(
            matches!(read_smd(&negative), Err(SmdError::NegativeCount { .. })),
            "{name} negative count should fail with NegativeCount"
        );
    }

    // Oversized and invalid grid_size / grid_unit.
    let mut huge_n = base.clone();
    huge_n[0..4].copy_from_slice(&i32::MAX.to_le_bytes());
    assert!(matches!(
        read_smd(&huge_n),
        Err(SmdError::CountExceedsRemaining { .. })
    ));

    let mut zero_n = base.clone();
    zero_n[0..4].copy_from_slice(&0_i32.to_le_bytes());
    assert!(matches!(
        read_smd(&zero_n),
        Err(SmdError::InvalidGridSize { grid_size: 0 })
    ));

    let mut bad_unit = base.clone();
    bad_unit[4..8].copy_from_slice(&0.0_f32.to_le_bytes());
    assert!(matches!(
        read_smd(&bad_unit),
        Err(SmdError::InvalidGridUnit { .. })
    ));

    // Non-finite float in heights.
    let mut nan_height = base.clone();
    nan_height[offsets.heights..offsets.heights + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(matches!(
        read_smd(&nan_height),
        Err(SmdError::NonFiniteFloat { .. })
    ));

    // Exceeding MAX_BYTES input limit.
    let too_large = vec![0u8; smd::MAX_BYTES + 1];
    assert!(matches!(
        read_smd(&too_large),
        Err(SmdError::InputTooLarge { .. })
    ));
}

#[test]
fn svd_116_synthetic_evt_reads_events_and_enforces_rules() {
    let mut script = Vec::new();
    script.extend_from_slice(b"; CP949 comment \x81\x41\r\n");
    script.extend_from_slice(b"// slash comment\r\n");
    script.extend_from_slice(b"\r\n");
    script.extend_from_slice(b"EVENT 1100 ; main entry\r\n");
    script.extend_from_slice(b"  E SELECT_MSG 3 4188 6002 1210 -1 -1 ; menu\r\n");
    script.extend_from_slice(b"END\r\n");
    script.extend_from_slice(b"EVENT 1210\r\n");
    script.extend_from_slice(b"\tA CHECK_NATION 1;inline\r\n");
    script.extend_from_slice(b"\tA CHECK_EXIST_ITEM 910085000 1\r\n");
    script.extend_from_slice(b"\tE GIVE_ITEM 910085000 1\r\n");
    script.extend_from_slice(b"\tE RETURN\r\n");
    script.extend_from_slice(b"END\r\n");

    let parsed = read_evt(&script).expect("synthetic EVT should parse");
    assert_eq!(parsed.comment_count, 2);
    assert_eq!(parsed.events.len(), 2);

    let e0 = parsed.event(1100).unwrap();
    assert_eq!(e0.id, 1100);
    assert_eq!(e0.line, 4);
    assert!(e0.closed);
    assert!(e0.conditions.is_empty());
    assert_eq!(e0.actions.len(), 1);
    assert_eq!(e0.actions[0].verb, "SELECT_MSG");
    assert_eq!(e0.actions[0].arg_i32(0), 3);
    assert_eq!(e0.actions[0].arg_i32(1), 4188);
    assert_eq!(e0.actions[0].arg_i32(2), 6002);
    assert_eq!(e0.actions[0].arg_i32(3), 1210);
    assert_eq!(e0.actions[0].arg_i32(4), -1);
    assert_eq!(e0.actions[0].arg_i32(6), 0); // `;` reads as 0 (51r §3.1)
    assert_eq!(e0.actions[0].arg_i32(99), 0); // missing reads as 0

    let e1 = parsed.event(1210).unwrap();
    assert_eq!(e1.conditions.len(), 2);
    assert_eq!(e1.conditions[0].verb, "CHECK_NATION");
    assert_eq!(e1.conditions[0].arg_i32(0), 1); // `1;inline` -> 1 (51r §3.1)
    assert_eq!(e1.conditions[1].verb, "CHECK_EXIST_ITEM");
    assert_eq!(e1.conditions[1].arg_i32(0), 910085000);
    assert_eq!(e1.conditions[1].arg_i32(1), 1);
    assert_eq!(e1.actions.len(), 2);
    assert_eq!(e1.actions[0].verb, "GIVE_ITEM");
    assert_eq!(e1.actions[1].verb, "RETURN");

    // Repeated event number fails
    let duplicate = b"EVENT 10\r\nE RETURN\r\nEND\r\nEVENT 10\r\nEND\r\n";
    assert_eq!(
        read_evt(duplicate),
        Err(EvtError::CheckFailed(EvtCheckError::DuplicateEvent {
            line: 4,
            event_id: 10,
        }))
    );

    // A, E, END outside an event each fail
    assert_eq!(
        read_evt(b"A CHECK_NATION 1\r\n"),
        Err(EvtError::CheckFailed(EvtCheckError::LineOutsideEvent {
            line: 1,
            kind: "A",
        }))
    );
    assert_eq!(
        read_evt(b"E RETURN\r\n"),
        Err(EvtError::CheckFailed(EvtCheckError::LineOutsideEvent {
            line: 1,
            kind: "E",
        }))
    );
    assert_eq!(
        read_evt(b"END\r\n"),
        Err(EvtError::CheckFailed(EvtCheckError::LineOutsideEvent {
            line: 1,
            kind: "END",
        }))
    );

    // Nested EVENT while open fails (51r §3.1, §8)
    assert_eq!(
        read_evt(b"EVENT 10\r\nEVENT 20\r\nEND\r\n"),
        Err(EvtError::CheckFailed(EvtCheckError::NestedEvent {
            line: 2,
            open_event: 10,
            new_event: 20,
        }))
    );

    // Open event at EOF is accepted (51r §3.1)
    let open_eof = read_evt(b"EVENT 77\r\nE RETURN\r\n").unwrap();
    assert_eq!(open_eof.events.len(), 1);
    assert!(!open_eof.events[0].closed);

    // Number parser edge cases
    assert_eq!(parse_evt_int("12;x"), 12);
    assert_eq!(parse_evt_int(";"), 0);
    assert_eq!(parse_evt_int("-42"), -42);
    assert_eq!(parse_evt_int("+7abc"), 7);
    assert_eq!(parse_evt_int(""), 0);
    assert_eq!(parse_evt_int("-"), 0);

    // Invalid CP949 fails
    assert_eq!(read_evt(&[0x81, 0x20]), Err(EvtError::InvalidCp949));

    // Oversized input fails
    let too_large = vec![b';'; evt::MAX_BYTES + 1];
    assert!(matches!(
        read_evt(&too_large),
        Err(EvtError::InputTooLarge { .. })
    ));
}

fn find_maps_dir(root: &Path) -> PathBuf {
    for entry in fs::read_dir(root).expect("read CS_KO_SERVER_DIR") {
        let entry = entry.expect("dir entry");
        if entry.file_name().to_string_lossy().eq_ignore_ascii_case("maps") && entry.path().is_dir() {
            return entry.path();
        }
    }
    root.join("maps")
}

#[test]
fn svd_116_stock_server_maps_and_events_match_51k_2_5() {
    let Some(root) = env::var_os("CS_KO_SERVER_DIR") else {
        println!("SKIPPED: CS_KO_SERVER_DIR unset");
        return;
    };
    let maps_dir = find_maps_dir(Path::new(&root));
    let mut smd_paths = Vec::new();
    let mut evt_paths = Vec::new();
    for entry in fs::read_dir(&maps_dir).expect("read maps directory") {
        let path = entry.expect("maps entry").path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if ext.eq_ignore_ascii_case("smd") {
            smd_paths.push(path);
        } else if ext.eq_ignore_ascii_case("evt") {
            evt_paths.push(path);
        }
    }
    smd_paths.sort();
    evt_paths.sort();

    // 51k §2.1, §2.5, §5: 19 .smd files, all parse and pass §2.5 checks.
    assert_eq!(smd_paths.len(), 19, "expected 19 stock .smd files");
    let mut total_warps = 0usize;
    let mut nonzero_warp_counts = Vec::new();
    let mut grid_sizes = BTreeMap::<usize, usize>::new();
    for path in &smd_paths {
        let bytes = fs::read(path).expect("read .smd");
        let parsed = read_smd(&bytes).unwrap_or_else(|err| {
            panic!("failed to parse {}: {err}", path.display());
        });
        assert!(
            check_smd(&parsed).is_empty(),
            "check_smd failed for {}",
            path.display()
        );
        assert!(
            matches!(parsed.grid_size, 65 | 129 | 257 | 513),
            "{}: unexpected grid_size {}",
            path.display(),
            parsed.grid_size
        );
        *grid_sizes.entry(parsed.grid_size).or_default() += 1;
        assert_eq!(parsed.grid_unit, 4.0, "{}: expected unit 4.0", path.display());
        for cell in parsed.collision.cells.iter().flatten() {
            assert!(
                matches!(cell.present_flag, 1 | 2),
                "{}: unexpected present_flag {}",
                path.display(),
                cell.present_flag
            );
        }
        assert!(
            parsed.tiles.iter().all(|&tile| tile >= 0),
            "{}: negative tile value",
            path.display()
        );
        assert!(
            parsed.respawn_areas.len() <= 3,
            "{}: unexpected respawn area count {}",
            path.display(),
            parsed.respawn_areas.len()
        );
        total_warps += parsed.warps.len();
        if !parsed.warps.is_empty() {
            nonzero_warp_counts.push(parsed.warps.len());
        }
    }
    nonzero_warp_counts.sort_unstable();
    assert_eq!(total_warps, 101, "51k §2.5 expects 101 total warp records");
    assert_eq!(
        nonzero_warp_counts,
        vec![2, 2, 4, 4, 5, 6, 10, 12, 28, 28],
        "51k §2.2.9 per-map non-zero warp counts"
    );

    // 51k §2.1, §2.5, §5; 51r §5: 3 identical .evt files, 9 events, 12 comments, 4 A, 19 E.
    assert_eq!(evt_paths.len(), 3, "expected 3 stock .evt files");
    let first_bytes = fs::read(&evt_paths[0]).expect("read first .evt");
    for path in &evt_paths {
        let bytes = fs::read(path).expect("read .evt");
        assert_eq!(
            bytes,
            first_bytes,
            "{} differs from {}",
            path.display(),
            evt_paths[0].display()
        );
        let parsed = read_evt(&bytes).unwrap_or_else(|err| {
            panic!("failed to parse {}: {err}", path.display());
        });
        assert_eq!(parsed.events.len(), 9);
        assert_eq!(parsed.comment_count, 12);
        assert!(parsed.events.iter().all(|event| event.closed));
        let conditions: usize = parsed.events.iter().map(|e| e.conditions.len()).sum();
        let actions: usize = parsed.events.iter().map(|e| e.actions.len()).sum();
        assert_eq!((conditions, actions), (4, 19));
    }
}

/// 51k §2.3 (Q-2065): a `;` ends the line's tokens wherever it stands, so a comment's text is never a token, even
/// with no space before it.
#[test]
fn q_2065_a_semicolon_ends_the_tokens_wherever_it_stands() {
    let parsed =
        read_evt(b"EVENT 7742;note 9\r\nE ROB_NOAH 50000;5 6\r\nA CHECK_NATION 1 ; 2\r\nEND\r\n").unwrap();
    let event = parsed.event(7742).unwrap();
    assert_eq!(event.actions[0].verb, "ROB_NOAH");
    assert_eq!(event.actions[0].args, ["50000"]);
    assert_eq!(event.conditions[0].args, ["1"]);
    assert!(parsed.unreadable.is_empty());
}

/// SVD-146 (Q-2065): a `quests/` script that is valid UTF-8 (its byte-order mark dropped) is read as UTF-8. A U+FFFD
/// inside a comment is ignored; outside one it makes its line unreadable: an `A` line stays as an unreadable
/// condition, an `E` line is dropped, and an `EVENT` line drops its event to its `END`. The same file as a `maps/`
/// script is CP949 and fails.
#[test]
fn svd_146_quests_scripts_read_utf8_and_mark_unreadable_lines_q_2065() {
    let script = "\u{FEFF}; \u{D55C}\u{AE00} comment \u{FFFD}\r\n\
                  EVENT 7742;\u{FFFD}\r\n\
                  A CHECK_NATION \u{FFFD}\r\n\
                  A CHECK_NATION 2\r\n\
                  E GIVE_ITEM \u{FFFD} 1\r\n\
                  E ROB_NOAH 50000;\u{FFFD}\r\n\
                  END\r\n\
                  EVENT 8 \u{FFFD}\r\n\
                  E RETURN\r\n\
                  END\r\n\
                  EVENT 9\r\n\
                  E RETURN\r\n\
                  END\r\n";
    let parsed = read_quests_evt(script.as_bytes()).unwrap();
    assert_eq!(parsed.comment_count, 1);
    assert_eq!(
        parsed.events.iter().map(|event| event.id).collect::<Vec<_>>(),
        [7742, 9]
    );
    let event = parsed.event(7742).unwrap();
    assert_eq!(event.conditions.len(), 2);
    assert!(event.conditions[0].unreadable && event.conditions[0].verb.is_empty());
    assert_eq!(
        (event.conditions[1].verb.as_str(), event.conditions[1].unreadable),
        ("CHECK_NATION", false)
    );
    assert_eq!(event.actions.len(), 1);
    assert_eq!(event.actions[0].args, ["50000"]);
    let line = |line, kind| EvtUnreadable { line, kind };
    assert_eq!(parsed.unreadable, [line(3, "A"), line(5, "E"), line(8, "EVENT")]);

    // Not valid UTF-8: CP949, where a byte it rejects outside a comment makes its line unreadable.
    let cp949 = b"; \xB0\xA1 \x81\r\nEVENT 1\r\nA CHECK_NATION 1\x81\r\nE RETURN ;\x81\r\nEND\r\n";
    let parsed = read_quests_evt(cp949).unwrap();
    assert_eq!(parsed.unreadable, [line(3, "A")]);
    assert_eq!(parsed.event(1).unwrap().actions[0].verb, "RETURN");
    assert_eq!(read_evt(cp949), Err(EvtError::InvalidCp949));
}

#[test]
fn svd_116_evt_stock_line_rule_joins_one_byte_lines_and_bounds_length() {
    // 51r §3.1: a line that stored one byte keeps it and joins the next line ("E" + "ND" = "END").
    let parsed = read_evt(b"EVENT 7\r\n\tE RETURN\r\nE\r\nND\r\n").expect("joined END should parse");
    assert_eq!(parsed.events.len(), 1);
    assert!(parsed.events[0].closed);
    assert_eq!(parsed.events[0].actions.len(), 1);

    // A line of exactly the stored room is accepted; one byte more is refused with its line number.
    let mut fits = b"EVENT 8\n; ".to_vec();
    fits.extend(std::iter::repeat_n(b'x', evt::MAX_LINE_BYTES - 2));
    fits.extend_from_slice(b"\nEND\n");
    assert!(read_evt(&fits).is_ok());
    let mut long = b"EVENT 9\n; ".to_vec();
    long.extend(std::iter::repeat_n(b'x', evt::MAX_LINE_BYTES - 1));
    long.extend_from_slice(b"\nEND\n");
    assert_eq!(
        read_evt(&long),
        Err(EvtError::LineTooLong {
            line: 2,
            limit: evt::MAX_LINE_BYTES
        })
    );
}

#[test]
fn smd_undecodable_warp_text_uses_empty_fields() {
    let (mut bytes, offsets) = build_synthetic_smd();
    for start in [offsets.warp0_name, offsets.warp0_announcement] {
        bytes[start..start + 2].copy_from_slice(&[0x81, 0]);
    }
    let parsed = read_smd(&bytes).unwrap();
    assert!(parsed.warps[0].name.is_empty());
    assert!(parsed.warps[0].announcement.is_empty());
    // Q-2288: the stored bytes of a text cp949 cannot read are kept for the warp text table.
    assert_eq!(parsed.warps[0].name_bytes, [0x81]);
    assert_eq!(parsed.warps[0].announcement_bytes, [0x81]);
    assert_eq!(
        parsed.warp_text_warnings,
        [
            smd::WarpTextWarning {
                warp_index: 0,
                field: "name"
            },
            smd::WarpTextWarning {
                warp_index: 0,
                field: "announcement"
            },
        ]
    );
}

/// A 2 x 2 collision cell grid (n = 6, unit 4 m, extent 20 m): cells (1, 0) and (1, 1) present, (1, 1) with one face.
fn two_by_two_smd() -> Vec<u8> {
    let n = 6usize;
    let mut buf = Vec::new();
    push_i32(&mut buf, n as i32);
    push_f32(&mut buf, 4.0);
    for _ in 0..(n * n) {
        push_f32(&mut buf, 0.0);
    }
    push_f32(&mut buf, 20.0);
    push_f32(&mut buf, 20.0);
    push_i32(&mut buf, 1);
    for _ in 0..9 {
        push_f32(&mut buf, 1.0);
    }
    for (flag, faces) in [(0, false), (1, false), (0, false), (2, true)] {
        push_i32(&mut buf, flag);
        if flag == 0 {
            continue;
        }
        push_i32(&mut buf, 0);
        for sub in 0..16 {
            if faces && sub == 0 {
                push_i32(&mut buf, 1);
                for index in 0..3 {
                    push_u32(&mut buf, index);
                }
            } else {
                push_i32(&mut buf, 0);
            }
        }
    }
    push_i32(&mut buf, 0);
    for _ in 0..(n * n) {
        push_i16(&mut buf, 1);
    }
    push_i32(&mut buf, 0);
    push_i32(&mut buf, 0);
    buf
}

#[test]
fn svd_116_a_cell_outside_the_grid_on_either_axis_is_none() {
    let parsed = read_smd(&two_by_two_smd()).unwrap();
    assert_eq!(parsed.collision.cell(1, 1).unwrap().present_flag, 2);
    for (x, z) in [(2, 0), (0, 2), (2, 1), (1, 2), (2, 2)] {
        assert!(parsed.collision.cell(x, z).is_none(), "({x}, {z})");
    }
}

#[test]
fn svd_116_an_out_of_range_face_names_its_cell_and_sub_cell() {
    let mut parsed = read_smd(&two_by_two_smd()).unwrap();
    parsed.collision.cells[1].as_deref_mut().unwrap().sub_cells[5].push([0, 1, 99]);
    parsed.collision.cells[3].as_deref_mut().unwrap().sub_cells[14].push([7, 1, 2]);
    assert_eq!(
        check_smd(&parsed),
        [
            SmdCheckError::FaceIndexOutOfRange {
                cell_x: 1,
                cell_z: 0,
                sub_x: 1,
                sub_z: 1,
                index: 99,
                vertex_count: 3,
            },
            SmdCheckError::FaceIndexOutOfRange {
                cell_x: 1,
                cell_z: 1,
                sub_x: 2,
                sub_z: 3,
                index: 7,
                vertex_count: 3,
            },
        ]
    );
}

#[test]
fn svd_116_smd_and_evt_size_limits_are_64_and_16_mib() {
    assert_eq!(smd::MAX_BYTES, 64 * 1024 * 1024);
    assert_eq!(smd::MAX_BYTES, 67_108_864);
    let mut at_limit = vec![0; smd::MAX_BYTES];
    assert_eq!(
        read_smd(&at_limit),
        Err(SmdError::InvalidGridSize { grid_size: 0 })
    );
    at_limit.push(0);
    assert_eq!(
        read_smd(&at_limit),
        Err(SmdError::InputTooLarge {
            len: 67_108_865,
            limit: 67_108_864,
        })
    );

    assert_eq!(evt::MAX_BYTES, 16_777_216);
    // Comment lines of 4000 bytes up to the limit.
    let mut script = vec![b'x'; evt::MAX_BYTES];
    for start in (0..script.len()).step_by(4000) {
        script[start] = b';';
        if let Some(end) = script.get_mut(start + 3999) {
            *end = b'\n';
        }
    }
    let parsed = read_evt(&script).unwrap();
    assert_eq!(parsed.comment_count, evt::MAX_BYTES.div_ceil(4000));
    script.push(b'x');
    assert_eq!(
        read_evt(&script),
        Err(EvtError::InputTooLarge {
            len: 16_777_217,
            limit: 16_777_216,
        })
    );
}

#[test]
fn svd_116_a_one_by_one_grid_reads_and_a_zero_grid_does_not() {
    let mut buf = Vec::new();
    push_i32(&mut buf, 1);
    push_f32(&mut buf, 4.0);
    push_f32(&mut buf, 7.5);
    push_f32(&mut buf, 0.0);
    push_f32(&mut buf, 0.0);
    push_i32(&mut buf, 0); // collision faces; no cells for a 0 m extent
    push_i32(&mut buf, 0); // objects
    push_i16(&mut buf, 3); // the one tile
    push_i32(&mut buf, 0); // respawn areas
    push_i32(&mut buf, 0); // warps
    let parsed = read_smd(&buf).unwrap();
    assert_eq!(
        (parsed.grid_size, parsed.heights.as_slice()),
        (1, [7.5].as_slice())
    );
    assert_eq!((parsed.collision.columns, parsed.collision.rows), (0, 0));
    assert_eq!(parsed.tile(0, 0), Some(3));

    buf[..4].copy_from_slice(&0_i32.to_le_bytes());
    assert_eq!(read_smd(&buf), Err(SmdError::InvalidGridSize { grid_size: 0 }));
}

#[test]
fn svd_116_a_count_past_the_remaining_bytes_is_refused_before_reading() {
    let mut buf = Vec::new();
    push_i32(&mut buf, 4);
    push_f32(&mut buf, 4.0);
    buf.extend([0; 20]);
    assert_eq!(
        read_smd(&buf),
        Err(SmdError::CountExceedsRemaining {
            offset: 8,
            field: "heights",
            count: 16,
            remaining: 20,
        })
    );
}

#[test]
fn svd_116_the_collision_cell_grid_is_at_most_4096_cells_a_side() {
    // 51k §2.2.3 requires width and length to equal the grid's extent, so the two axes always hold as many cells.
    let sized = |unit: f32, width: f32, length: f32| {
        let mut buf = Vec::new();
        push_i32(&mut buf, 2);
        push_f32(&mut buf, unit);
        for _ in 0..4 {
            push_f32(&mut buf, 0.0);
        }
        push_f32(&mut buf, width);
        push_f32(&mut buf, length);
        push_i32(&mut buf, 0);
        read_smd(&buf)
    };
    let grid = |unit: f32| sized(unit, unit, unit);
    // 4097 cells a side: refused as too large a grid.
    assert!(matches!(
        grid(65_552.0),
        Err(SmdError::CountExceedsRemaining {
            field: "collision cell grid",
            count: usize::MAX,
            ..
        })
    ));
    // 4096 a side is a grid, refused only because its 4096 x 4096 cells are not there.
    assert!(matches!(
        grid(65_536.0),
        Err(SmdError::CountExceedsRemaining {
            field: "collision cell grid",
            count: 16_777_216,
            ..
        })
    ));
}

#[test]
fn svd_116_non_finite_collision_vertices_are_kept_and_counted() {
    let (mut bytes, offsets) = build_synthetic_smd();
    let vertex = |index: usize, axis: usize| offsets.collision_faces + 4 + index * 12 + axis * 4;
    bytes[vertex(1, 1)..][..4].copy_from_slice(&f32::NAN.to_le_bytes());
    bytes[vertex(3, 0)..][..4].copy_from_slice(&f32::INFINITY.to_le_bytes());
    bytes[vertex(3, 2)..][..4].copy_from_slice(&f32::NEG_INFINITY.to_le_bytes());
    let parsed = read_smd(&bytes).unwrap();
    assert_eq!(parsed.non_finite_collision_vertices, 2);
    assert!(parsed.collision.vertices[1][1].is_nan());
    assert_eq!(
        parsed.collision.vertices[3],
        [f32::INFINITY, 3.0, f32::NEG_INFINITY]
    );
    let (clean, _) = build_synthetic_smd();
    assert_eq!(read_smd(&clean).unwrap().non_finite_collision_vertices, 0);
}

#[test]
fn svd_116_smd_errors_and_warnings_say_what_failed() {
    use std::error::Error as _;

    let (mut bytes, offsets) = build_synthetic_smd();
    bytes[offsets.warp0_name..][..3].copy_from_slice(&[0x81, 0x20, 0]);
    let parsed = read_smd(&bytes).unwrap();
    assert_eq!(
        parsed.warp_text_warnings[0].to_string(),
        "warp record 0 field 'name': invalid CP949 text; using empty text"
    );

    let check = SmdCheckError::FaceIndexOutOfRange {
        cell_x: 1,
        cell_z: 2,
        sub_x: 3,
        sub_z: 0,
        index: 9,
        vertex_count: 6,
    };
    assert_eq!(
        check.to_string(),
        "collision face vertex index 9 out of range (vertex count 6) in cell (1, 2) sub-cell (3, 0)"
    );
    for (check, text) in [
        (
            SmdCheckError::ExtentMismatch {
                width: 16.0,
                length: 12.0,
                expected: 12.0,
            },
            "map extent (16, 12) does not equal (n - 1) * unit (12)",
        ),
        (
            SmdCheckError::UnterminatedText {
                warp_index: 1,
                field: "name",
            },
            "warp record 1 field 'name' is not NUL-terminated",
        ),
        (
            SmdCheckError::TrailingBytes { count: 3, offset: 40 },
            "3 trailing bytes at offset 40",
        ),
    ] {
        assert_eq!(check.to_string(), text);
    }
    let failed = SmdError::CheckFailed(check.clone());
    assert_eq!(failed.to_string(), format!("SMD check failed: {check}"));
    assert_eq!(
        failed
            .source()
            .and_then(|source| source.downcast_ref::<SmdCheckError>()),
        Some(&check)
    );
    for (error, text) in [
        (
            SmdError::InputTooLarge { len: 9, limit: 8 },
            "SMD input size 9 exceeds limit 8",
        ),
        (
            SmdError::Truncated {
                offset: 4,
                field: "grid unit",
            },
            "truncated grid unit at byte 4",
        ),
        (
            SmdError::InvalidGridSize { grid_size: 0 },
            "invalid SMD grid size 0",
        ),
        (
            SmdError::InvalidGridUnit { grid_unit: -1.0 },
            "invalid SMD grid unit -1",
        ),
        (
            SmdError::NonFiniteFloat {
                offset: 8,
                field: "height",
            },
            "non-finite float in height at byte 8",
        ),
        (
            SmdError::NegativeCount {
                offset: 12,
                field: "objects",
                value: -2,
            },
            "negative objects (-2) at byte 12",
        ),
        (
            SmdError::CountExceedsRemaining {
                offset: 8,
                field: "heights",
                count: 16,
                remaining: 20,
            },
            "heights count 16 exceeds remaining 20 bytes at byte 8",
        ),
    ] {
        assert_eq!(error.to_string(), text);
        assert!(error.source().is_none(), "{text}");
    }
}

#[test]
fn svd_116_evt_errors_say_what_failed() {
    use std::error::Error as _;

    for (check, text) in [
        (
            EvtCheckError::NestedEvent {
                line: 2,
                open_event: 10,
                new_event: 20,
            },
            "line 2: EVENT 20 started while EVENT 10 is still open",
        ),
        (
            EvtCheckError::DuplicateEvent { line: 5, event_id: 7 },
            "line 5: duplicate EVENT number 7",
        ),
        (
            EvtCheckError::LineOutsideEvent { line: 1, kind: "A" },
            "line 1: A line outside an event",
        ),
    ] {
        assert_eq!(check.to_string(), text);
    }
    let check = EvtCheckError::DuplicateEvent { line: 5, event_id: 7 };
    let failed = EvtError::CheckFailed(check.clone());
    assert_eq!(
        failed.to_string(),
        "EVT check failed: line 5: duplicate EVENT number 7"
    );
    assert_eq!(
        failed
            .source()
            .and_then(|source| source.downcast_ref::<EvtCheckError>()),
        Some(&check)
    );
    for (error, text) in [
        (
            EvtError::InputTooLarge { len: 9, limit: 8 },
            "EVT input size 9 exceeds limit 8",
        ),
        (EvtError::InvalidCp949, "invalid CP949 text in EVT file"),
        (
            EvtError::LineTooLong { line: 3, limit: 4096 },
            "line 3: stored line exceeds 4096 bytes",
        ),
    ] {
        assert_eq!(error.to_string(), text);
        assert!(error.source().is_none(), "{text}");
    }
}

#[test]
fn svd_116_a_last_line_of_one_byte_is_not_read() {
    let parsed = read_evt(b"; first\n/").unwrap();
    assert_eq!(parsed.comment_count, 1);
    let parsed = read_evt(b"; first\n//").unwrap();
    assert_eq!(parsed.comment_count, 2);
}
