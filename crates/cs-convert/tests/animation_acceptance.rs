#[path = "common/program.rs"]
mod program;
mod skeleton_support;

use std::fs;

use cs_formats::character::{EventKind, LoopMode, clips};
use ko_formats::n3anim::AnimationTable;
use serde_json::Value;
use skeleton_support::{cli, clip, convert};

#[test]
fn animation_t_conv_01_02_map_063_slot_order_events_and_inspect() {
    let client = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let empty = client.path().join("empty.n3anim");
    let source = client.path().join("Clips.N3ANIM");
    let mut bytes = Vec::from(3i32.to_le_bytes());
    clip(
        &mut bytes,
        [0.0, 6.0, 15.0, 0.0, 4.0, 2.0, -1.0, 0.25],
        1,
        [0.0, 11.0],
        b"Motion",
    );
    clip(
        &mut bytes,
        [8.0, 5.0, 0.0, 7.0, 7.0, 0.0, 3.0, 0.0],
        8,
        [1.0, 0.0],
        b"Po\x01se",
    );
    let mut long_name = vec![b'a'; 127];
    long_name.extend([0xB0, 0xA1]);
    clip(&mut bytes, [0.0; 8], 0, [0.0; 2], &long_name);
    fs::write(&source, &bytes).unwrap();
    fs::write(&empty, 0i32.to_le_bytes()).unwrap();
    program::write_program(client.path());
    assert!(convert(client.path(), output.path(), "2", true));
    let path = output.path().join("ko1534.base");
    let empty_table = fs::read(path.join("empty.csclips")).unwrap();
    assert!(clips::parse(&empty_table).unwrap().clips().is_empty());
    let emitted = fs::read(path.join("clips.csclips")).unwrap();
    let table = clips::parse(&emitted).unwrap();
    let a = table.get(0).unwrap();
    assert_eq!(a.name, "clip_0");
    assert_eq!(a.label.as_deref(), Some("Motion"));
    assert_eq!([a.start, a.end, a.rate, a.blend_time], [0.0, 6.0, 15.0, 0.25]);
    assert_eq!(a.loop_mode, LoopMode::PauseBlend);
    assert_eq!(
        a.events.iter().map(|e| (e.kind, e.frame)).collect::<Vec<_>>(),
        [
            (EventKind::Sound0, 2.0),
            (EventKind::Hit1, 11.0),
            (EventKind::TrailStart, 0.0),
            (EventKind::TrailEnd, 4.0)
        ],
    );
    assert_eq!(a.fired_events(0.0, 20.0).count(), 2);
    let b = table.get(1).unwrap();
    assert_eq!(b.name, "clip_1");
    assert_eq!(b.label.as_deref(), Some("Pose"));
    assert_eq!(b.loop_mode, LoopMode::Wrap);
    assert_eq!([b.start, b.end, b.rate], [8.0, 5.0, 0.0]);
    assert_eq!(b.events.len(), 2);
    assert_eq!(table.get(2).unwrap().label, Some("a".repeat(127)));

    let report: Value =
        serde_json::from_slice(&fs::read(output.path().join("report.json")).unwrap()).unwrap();
    assert_eq!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|warning| warning["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("label adjusted to meet engine limits")))
            .count(),
        2,
    );

    let inspected = cli(&["inspect"], &source);
    assert!(inspected.status.success());
    let data: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(data["clips"][0]["name"], "Motion");
    assert_eq!(data["clips"][0]["unused"], 7);
    assert_eq!(data["clips"][1]["blend_flags"], 8);
    assert_eq!(data["clips"][1]["name"], "Po\x01se");
    assert!(AnimationTable::from_slice(&bytes[..bytes.len() - 1]).is_err());
    bytes.push(0);
    assert!(AnimationTable::from_slice(&bytes).is_err());
}
