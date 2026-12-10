use std::{fs, process::Command};

use serde_json::{Value, json};

fn build_synthetic_smd() -> Vec<u8> {
    let n: usize = 4;
    let mut buf = Vec::new();
    // Header
    buf.extend_from_slice(&(n as i32).to_le_bytes());
    buf.extend_from_slice(&4.0_f32.to_le_bytes());
    // Heights (z-major: row 0 all 1.0, row 1 all 2.0, row 2 [0,1,2,3], row 3 all 4.0)
    for vz in 0..n {
        for vx in 0..n {
            let h = match vz {
                0 => 1.0_f32,
                1 => 2.0_f32,
                2 => vx as f32,
                _ => 4.0_f32,
            };
            buf.extend_from_slice(&h.to_le_bytes());
        }
    }
    // Map extent
    buf.extend_from_slice(&12.0_f32.to_le_bytes());
    buf.extend_from_slice(&12.0_f32.to_le_bytes());
    // Collision faces (1 triangle)
    buf.extend_from_slice(&1_i32.to_le_bytes());
    for [x, y, z] in [[0.0_f32, 1.0, 2.0], [3.0, 4.0, 5.0], [6.0, 7.0, 8.0]] {
        buf.extend_from_slice(&x.to_le_bytes());
        buf.extend_from_slice(&y.to_le_bytes());
        buf.extend_from_slice(&z.to_le_bytes());
    }
    // Collision cell grid (1x1 cell, present = 1)
    buf.extend_from_slice(&1_i32.to_le_bytes());
    buf.extend_from_slice(&1_i32.to_le_bytes());
    buf.extend_from_slice(&7_u16.to_le_bytes());
    for sub in 0..16 {
        if sub == 0 {
            buf.extend_from_slice(&1_i32.to_le_bytes());
            buf.extend_from_slice(&0_u32.to_le_bytes());
            buf.extend_from_slice(&1_u32.to_le_bytes());
            buf.extend_from_slice(&2_u32.to_le_bytes());
        } else {
            buf.extend_from_slice(&0_i32.to_le_bytes());
        }
    }
    // Objects (1 bind point)
    buf.extend_from_slice(&1_i32.to_le_bytes());
    buf.extend_from_slice(&1_i32.to_le_bytes());
    buf.extend_from_slice(&101_i16.to_le_bytes());
    buf.extend_from_slice(&0_i16.to_le_bytes());
    buf.extend_from_slice(&0_i16.to_le_bytes());
    buf.extend_from_slice(&1_i16.to_le_bytes());
    buf.extend_from_slice(&4.0_f32.to_le_bytes());
    buf.extend_from_slice(&1.0_f32.to_le_bytes());
    buf.extend_from_slice(&8.0_f32.to_le_bytes());
    // Tiles (x-major: entry tx * n + tz)
    // tz=0: [0, 0, 1, 1001]
    // tz=1: [1, 1, 1, 1]
    // tz=2: [1, 0, 0, 1]
    // tz=3: [31, 1, 1, 2001]
    let grid: [[i16; 4]; 4] = [[0, 0, 1, 1001], [1, 1, 1, 1], [1, 0, 0, 1], [31, 1, 1, 2001]];
    for tx in 0..grid[0].len() {
        for row in &grid {
            buf.extend_from_slice(&row[tx].to_le_bytes());
        }
    }
    // Respawn areas (1)
    buf.extend_from_slice(&1_i32.to_le_bytes());
    for f in [2.0_f32, 0.5, 3.0, 6.0, 8.0] {
        buf.extend_from_slice(&f.to_le_bytes());
    }
    // Warps (1)
    buf.extend_from_slice(&1_i32.to_le_bytes());
    buf.extend_from_slice(&111_i16.to_le_bytes());
    let mut name = [0u8; 32];
    name[..9].copy_from_slice(b"Test Keep");
    buf.extend_from_slice(&name);
    let mut ann = [0u8; 256];
    ann[..4].copy_from_slice(b"Town");
    buf.extend_from_slice(&ann);
    buf.extend_from_slice(&0_u16.to_le_bytes());
    buf.extend_from_slice(&500_u32.to_le_bytes());
    buf.extend_from_slice(&21_i16.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes());
    for f in [300.0_f32, 12.5, 400.0, 5.0] {
        buf.extend_from_slice(&f.to_le_bytes());
    }
    buf.extend_from_slice(&1_i16.to_le_bytes());
    buf.extend_from_slice(&207_u16.to_le_bytes());
    buf
}

#[test]
fn conv_002_inspects_synthetic_smd_and_evt() {
    let dir = tempfile::tempdir().unwrap();

    // Synthetic .smd
    let smd_path = dir.path().join("Sample.SMD");
    fs::write(&smd_path, build_synthetic_smd()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("inspect")
        .arg(&smd_path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "inspect smd failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let smd_json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(smd_json.pointer("/format"), Some(&json!("smd")));
    assert_eq!(smd_json.pointer("/grid_size"), Some(&json!(4)));
    assert_eq!(smd_json.pointer("/grid_unit"), Some(&json!(4.0)));
    assert_eq!(smd_json.pointer("/map_width"), Some(&json!(12.0)));
    assert_eq!(smd_json.pointer("/heights/count"), Some(&json!(16)));
    assert_eq!(smd_json.pointer("/heights/min"), Some(&json!(0.0)));
    assert_eq!(smd_json.pointer("/heights/max"), Some(&json!(4.0)));
    assert_eq!(smd_json.pointer("/heights/rows/0"), Some(&json!("1*4")));
    assert_eq!(smd_json.pointer("/heights/rows/2"), Some(&json!("0 1 2 3")));
    assert_eq!(smd_json.pointer("/collision/face_count"), Some(&json!(1)));
    assert_eq!(smd_json.pointer("/collision/non_empty_cells"), Some(&json!(1)));
    assert_eq!(smd_json.pointer("/objects/0/index"), Some(&json!(101)));
    assert_eq!(
        smd_json.pointer("/tile_grid/rows"),
        Some(&json!(["0*2 1 1001", "1*4", "1 0*2 1", "31 1*2 2001"]))
    );
    assert_eq!(smd_json.pointer("/respawn_areas/0/width"), Some(&json!(8.0)));
    assert_eq!(smd_json.pointer("/warps/0/id"), Some(&json!(111)));
    assert_eq!(smd_json.pointer("/warps/0/group"), Some(&json!(11)));
    assert_eq!(smd_json.pointer("/warps/0/name"), Some(&json!("Test Keep")));

    // Synthetic .evt
    let evt_path = dir.path().join("101.EVT");
    fs::write(
        &evt_path,
        b"; header\r\nEVENT 1100\r\n  E SELECT_MSG 3 4188 6002 1210\r\nEND\r\nEVENT 1210\r\n  A CHECK_NATION 1\r\n  E RETURN\r\nEND\r\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("inspect")
        .arg(&evt_path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "inspect evt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let evt_json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(evt_json.pointer("/format"), Some(&json!("evt")));
    assert_eq!(evt_json.pointer("/comment_count"), Some(&json!(1)));
    assert_eq!(evt_json.pointer("/events/0/id"), Some(&json!(1100)));
    assert_eq!(
        evt_json.pointer("/events/0/actions/0/verb"),
        Some(&json!("SELECT_MSG"))
    );
    assert_eq!(evt_json.pointer("/events/1/id"), Some(&json!(1210)));
    assert_eq!(
        evt_json.pointer("/events/1/conditions/0/verb"),
        Some(&json!("CHECK_NATION"))
    );
    assert_eq!(
        evt_json.pointer("/events/1/actions/0/verb"),
        Some(&json!("RETURN"))
    );

    // Invalid files return exit code 1 with a descriptive error
    let bad_smd_path = dir.path().join("bad.smd");
    let mut bad_smd = build_synthetic_smd();
    bad_smd.push(0); // trailing byte
    fs::write(&bad_smd_path, bad_smd).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("inspect")
        .arg(&bad_smd_path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("trailing bytes"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let bad_evt_path = dir.path().join("bad.evt");
    fs::write(&bad_evt_path, b"EVENT 5\r\nEND\r\nEVENT 5\r\nEND\r\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("inspect")
        .arg(&bad_evt_path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("duplicate EVENT"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
