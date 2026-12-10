use cs_convert::verify::joints as map_102;

use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

use cs_convert::{
    asset::Target,
    index::ClientIndex,
    skeleton::{reference::bind_matrices, reference_joints},
};
use cs_formats::character::{ClipTable, Skeleton, Timeline, clips, skeleton::mat4_inverse};
use ko_formats::{
    n3anim::AnimationTable,
    n3joint::{Layout, Skeleton as StockSkeleton},
};
use serde_json::Value;

#[test]
fn skeleton_animation_stock_t_conv_01_02_03_map_102() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        writeln!(
            io::stdout().lock(),
            "SKIPPED skeleton_animation_stock_t_conv_01_02_03_map_102 (CS_KO_CLIENT_DIR unset)"
        )
        .unwrap();
        return;
    };
    let client = Path::new(&client);
    let outputs = tempfile::tempdir().unwrap();
    let first = outputs.path().join("first");
    let second = outputs.path().join("second");
    let first_ok = run(client, &first, "1");
    let second_ok = run(client, &second, "8");

    let index = ClientIndex::build(client).unwrap_or_else(|_| panic!("stock index failed"));
    let package = first.join("ko1534.base");
    let mut failures = BTreeMap::new();
    let mut counts = BTreeMap::from([("unexplained joint matrix mismatches", 0)]);
    let mut skeletons = Vec::new();
    for file in index.files() {
        let key = file.key();
        let Some((_, suffix)) = key.rsplit_once('.') else {
            continue;
        };
        match suffix {
            "n3anim" => {
                *counts.entry("stock animation tables").or_insert(0) += 1;
                match read_table(&index, &package, key, &mut counts) {
                    Ok(table) => {
                        *counts.entry("validated clip tables").or_insert(0) += 1;
                        *counts.entry("validated clips").or_insert(0) += table.clips().len();
                        if table.clips().is_empty() {
                            *counts.entry("empty animation tables").or_insert(0) += 1;
                        }
                    }
                    Err(reason) => *failures.entry(reason).or_insert(0) += 1,
                }
            }
            "n3joint" => skeletons.push(key),
            _ => {}
        }
    }
    for key in skeletons {
        *counts.entry("stock skeletons").or_insert(0) += 1;
        if let Err(reason) = check_skeleton(&index, &package, key, &mut counts) {
            *failures.entry(reason).or_insert(0) += 1;
        }
    }

    assert_eq!(failures, BTreeMap::new(), "stock failures by check");
    assert!(first_ok && second_ok, "at least one stock conversion run failed");
    let report: Value = serde_json::from_slice(&fs::read(first.join("report.json")).unwrap()).unwrap();
    for (kind, found, converted) in [
        ("n3joint", "stock skeletons", "validated skeletons"),
        ("n3anim", "stock animation tables", "validated clip tables"),
    ] {
        assert_eq!(
            report["kinds"][kind]["found"].as_u64(),
            Some(counts[found] as u64)
        );
        assert_eq!(
            report["kinds"][kind]["converted"].as_u64(),
            Some(counts[converted] as u64)
        );
        assert_eq!(report["kinds"][kind]["failed"].as_u64(), Some(0));
    }
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(
        warnings
            .iter()
            .filter(|w| w["reason"]
                .as_str()
                .is_some_and(|r| r.starts_with("legacy skeleton")))
            .count(),
        counts.get("legacy skeletons").copied().unwrap_or(0),
    );
    assert_eq!(
        warnings
            .iter()
            .filter(|warning| warning["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("label adjusted to meet engine limits")))
            .count(),
        counts.get("adjusted clip labels").copied().unwrap_or(0),
    );
    let first_files = file_list(&first);
    let second_files = file_list(&second);
    assert!(first_files == second_files, "stock file sets differ");
    let differing = first_files
        .iter()
        .filter(|file| {
            let read = |root: &Path| {
                fs::read(root.join(file)).unwrap_or_else(|_| panic!("stock output read failed"))
            };
            read(&first) != read(&second)
        })
        .count();
    assert_eq!(differing, 0, "stock outputs differ across job counts");
    assert!(counts["validated skeletons"] > 0 && counts["validated clips"] > 0);
    assert_eq!(counts["MAP-102 skeletons"], counts["validated skeletons"]);
    println!("Stock skeleton and animation counts {counts:?}. Output byte-identical across jobs");
}

fn run(client: &Path, out: &Path, jobs: &str) -> bool {
    Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(["convert", "--client"])
        .arg(client)
        .arg("--out")
        .arg(out)
        .args(["--only", "n3joint,n3anim", "--all", "--jobs", jobs])
        .output()
        .unwrap()
        .status
        .success()
}

fn file_list(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap_or_else(|_| panic!("stock output scan failed")) {
            let entry = entry.unwrap_or_else(|_| panic!("stock output directory entry failed"));
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                dirs.push(path);
            } else {
                files.push(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files.sort();
    files
}

fn output(package: &Path, source: &str, kind: Target) -> Result<PathBuf, &'static str> {
    let id = kind.asset_id(source).map_err(|_| "target asset ID")?;
    Ok(package.join(id.as_str()))
}

fn read_table(
    index: &ClientIndex,
    package: &Path,
    key: &str,
    counts: &mut BTreeMap<&'static str, usize>,
) -> Result<ClipTable, &'static str> {
    let stock = AnimationTable::read(index.open(key).map_err(|_| "open animation")?)
        .map_err(|_| "parse animation")?;
    let path = output(package, key, Target::Clips)?;
    let bytes = fs::read(path).map_err(|_| "read clip output")?;
    let table = clips::parse(&bytes).map_err(|_| "validate clips")?;
    if stock.clips.len() != table.clips().len() {
        return Err("clip count");
    }
    for (i, (stock, actual)) in stock.clips.iter().zip(table.clips()).enumerate() {
        let label: String = stock
            .name
            .chars()
            .filter(|character| !character.is_control())
            .collect();
        let label = &label[..label.floor_char_boundary(clips::MAX_LABEL_BYTES)];
        if label != stock.name {
            *counts.entry("adjusted clip labels").or_insert(0) += 1;
        }
        if actual.name != format!("clip_{i}")
            || actual.label.as_deref() != Some(label)
            || [stock.start, stock.end, stock.rate, stock.blend_time]
                != [actual.start, actual.end, actual.rate, actual.blend_time]
            || (stock.blend_flags & 1 != 0) != (actual.loop_mode == clips::LoopMode::PauseBlend)
        {
            return Err("clip slot, label or playback fields");
        }
        let [trail_start, trail_end] = stock.trail;
        let events = [
            (clips::EventKind::Sound0, stock.sound[0], stock.sound[0] > 0.0),
            (clips::EventKind::Sound1, stock.sound[1], stock.sound[1] > 0.0),
            (clips::EventKind::Hit0, stock.hit[0], stock.hit[0] > 0.0),
            (clips::EventKind::Hit1, stock.hit[1], stock.hit[1] > 0.0),
            (
                clips::EventKind::TrailStart,
                trail_start,
                trail_start != trail_end,
            ),
            (clips::EventKind::TrailEnd, trail_end, trail_start != trail_end),
        ];
        if actual.events.iter().map(|e| (e.kind, e.frame)).ne(events
            .into_iter()
            .filter_map(|(kind, frame, present)| present.then_some((kind, frame))))
        {
            return Err("clip events");
        }
    }
    Ok(table)
}

fn check_skeleton(
    index: &ClientIndex,
    package: &Path,
    key: &str,
    counts: &mut BTreeMap<&'static str, usize>,
) -> Result<(), &'static str> {
    let stock =
        StockSkeleton::read(index.open(key).map_err(|_| "open skeleton")?).map_err(|_| "parse skeleton")?;
    let skel_path = output(package, key, Target::Skeleton)?;
    let timeline_path = output(package, key, Target::Timeline)?;
    if stock.layout == Layout::Legacy {
        *counts.entry("legacy skeletons").or_insert(0) += 1;
        return if skel_path.exists() || timeline_path.exists() {
            Err("unexpected legacy output")
        } else {
            Ok(())
        };
    }
    let skeleton = Skeleton::from_slice(&fs::read(skel_path).map_err(|_| "read skeleton output")?)
        .map_err(|_| "validate skeleton")?;
    let timeline = Timeline::from_slice(&fs::read(timeline_path).map_err(|_| "read timeline output")?)
        .map_err(|_| "validate timeline")?;
    timeline
        .check_skeleton(&skeleton)
        .map_err(|_| "timeline joint order")?;
    if skeleton.len() != stock.joints.len() {
        return Err("joint count");
    }
    *counts.entry("validated skeletons").or_insert(0) += 1;
    *counts.entry("validated timelines").or_insert(0) += 1;
    let joints = reference_joints(&stock);
    let bind = bind_matrices(&joints).ok_or("reference bind")?;
    for ((actual, stock), expected) in skeleton.joints().iter().zip(&stock.joints).zip(bind) {
        if actual.parent != stock.parent || actual.name.as_deref().unwrap_or_default() != stock.name {
            return Err("joint hierarchy or order");
        }
        let actual_bind = mat4_inverse(&actual.inverse_bind).ok_or("inverse bind singular")?;
        if !map_102::matrices_match(&actual_bind, expected) {
            return Err("bind matrices differ");
        }
    }

    let length = timeline.length_frames();
    map_102::compare_joint_matrices(
        &stock,
        &skeleton,
        &timeline,
        vec![0.0, length / 2.0, length],
        counts,
    )?;
    *counts.entry("MAP-102 skeletons").or_insert(0) += 1;
    Ok(())
}
