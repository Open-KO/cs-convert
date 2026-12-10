use cs_convert::verify::joints as map_102;

use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

use cs_convert::{asset::Target, index::ClientIndex};
use cs_formats::{
    character::{
        Skeleton, Timeline, clips,
        descriptor::{self, CharacterSet},
        part, plug,
    },
    mesh,
};
use ko_formats::{
    characters::n3chr::Character as StockCharacter,
    n3anim::AnimationTable,
    n3joint::{Layout, Skeleton as StockSkeleton},
};
use serde_json::Value;

const KINDS: [&str; 5] = ["n3chr", "n3cpart", "n3cplug", "n3cskin", "n3cskins"];
const OUTPUT_KINDS: &str = "n3chr,n3joint,n3anim,n3cpart,n3cplug,n3cskin,n3cskins";

#[test]
fn character_stock_t_conv_01_02_03_map_102_convert_validate_and_repeat() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        writeln!(
            io::stdout().lock(),
            "SKIPPED character_stock_t_conv_01_02_03_map_102 (CS_KO_CLIENT_DIR unset)"
        )
        .unwrap();
        return;
    };
    let client = Path::new(&client);
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    let (first_ok, report) = convert(client, &first, "1");
    let (second_ok, _) = convert(client, &second, "8");

    let index = ClientIndex::build(client).unwrap_or_else(|_| panic!("could not index stock characters"));
    let mut counts: BTreeMap<_, _> = KINDS.into_iter().map(|kind| (kind, 0_u64)).collect();
    for file in index.files() {
        if let Some((_, suffix)) = file.key().rsplit_once('.')
            && let Some(count) = counts.get_mut(suffix)
        {
            *count += 1;
        }
    }
    let package = first.join("ko1534.base");
    let mut character_counts = BTreeMap::from([("unexplained joint matrix mismatches", 0)]);
    let mut failures = BTreeMap::new();
    for file in index.files().filter(|file| file.key().ends_with(".n3chr")) {
        if let Err(reason) = check_character(&index, &package, file.key(), &mut character_counts) {
            *failures.entry(reason).or_insert(0) += 1;
        }
    }
    println!("Stock character integration counts {character_counts:?}");
    assert!(failures.is_empty(), "stock failures by check {failures:?}");
    let checked_characters = character_counts["CharacterSet passed"] as u64;
    assert!(checked_characters > 0 && character_counts["MAP-102 clips sampled"] > 0);
    let mut output_counts = BTreeMap::new();
    for (kind, found) in counts {
        assert!(found > 0, "no stock inputs for {kind}");
        let count = &report["kinds"][kind];
        assert_eq!(count["found"].as_u64(), Some(found), "{kind}");
        assert_eq!(count["failed"].as_u64(), Some(0), "{kind}");
        let converted = count["converted"].as_u64().unwrap();
        match kind {
            "n3cskins" => assert_eq!(converted, 0, "skin sets supply their owning parts"),
            "n3chr" => {
                assert_eq!(converted, checked_characters);
                assert_eq!(
                    found - converted,
                    character_counts.get("unavailable skeleton").copied().unwrap_or(0) as u64,
                );
            }
            _ => assert_eq!(converted, found, "{kind}"),
        }
        output_counts.insert(kind, (found, converted));
    }
    assert_eq!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|warning| warning["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("exceeds timeline length")))
            .count(),
        character_counts
            .get("clips past timeline limit")
            .copied()
            .unwrap_or(0),
    );

    let mut validated = BTreeMap::new();
    let files = relative_files(&first);
    assert!(
        files == relative_files(&second),
        "different stock output file sets"
    );
    for relative in files {
        let a = fs::read(first.join(&relative))
            .unwrap_or_else(|_| panic!("could not read first stock output file"));
        let b = fs::read(second.join(&relative))
            .unwrap_or_else(|_| panic!("could not read second stock output file"));
        assert!(a == b, "stock output bytes differ");
        let name = relative.file_name().and_then(|name| name.to_str()).unwrap();
        let (kind, valid) = if name.ends_with(".part.glb") {
            ("part", part::validate(&a).is_ok())
        } else if name.ends_with(".csplug") {
            ("plug", plug::validate(&a).is_ok())
        } else if name.ends_with(".cschr") {
            ("character", descriptor::validate(&a).is_ok())
        } else if name.ends_with(".skel.glb") {
            ("skeleton", Skeleton::from_slice(&a).is_ok())
        } else if name.ends_with(".timeline.glb") {
            ("timeline", Timeline::from_slice(&a).is_ok())
        } else if name.ends_with(".effect.glb") {
            ("effect mesh", mesh::validate(&a).is_ok())
        } else if name.ends_with(".csclips") {
            ("clip table", clips::validate(&a).is_ok())
        } else {
            continue;
        };
        assert!(valid, "stock output validation failed for {kind}");
        *validated.entry(kind).or_insert(0_u64) += 1;
    }
    assert_eq!(
        validated.get("part"),
        Some(&(output_counts["n3cpart"].1 + output_counts["n3cskin"].1))
    );
    assert_eq!(validated.get("plug"), Some(&output_counts["n3cplug"].1));
    assert_eq!(
        validated.get("character").copied().unwrap_or(0),
        output_counts["n3chr"].1
    );
    assert!(first_ok && second_ok, "stock conversion failed");
    writeln!(io::stdout().lock(),
        "Stock character input and conversion counts (found, converted) {output_counts:?}; validated assets {validated:?}; repeat byte-identical"
    ).unwrap();
}

fn check_character(
    index: &ClientIndex,
    package: &Path,
    source: &str,
    counts: &mut BTreeMap<&'static str, usize>,
) -> Result<(), &'static str> {
    let stock = StockCharacter::read(index.open(source).map_err(|_| "open character")?)
        .map_err(|_| "read character")?;
    let id = asset_id(Target::Character, source)?;
    let skeleton_key = stock_key(index, &stock.skeleton, "n3joint");
    let stock_skeleton = skeleton_key
        .map(|key| {
            StockSkeleton::read(index.open(key).map_err(|_| "open stock skeleton")?)
                .map_err(|_| "parse stock skeleton")
        })
        .transpose()?;
    let Some((skeleton_key, stock_skeleton)) = skeleton_key
        .zip(stock_skeleton)
        .filter(|(_, skeleton)| skeleton.layout == Layout::Current)
    else {
        return check_skipped(package, &id, counts, "unavailable skeleton");
    };
    let animation_key = stock_key(index, &stock.animation, "n3anim");
    let stock_table = animation_key
        .map(|key| {
            AnimationTable::read(index.open(key).map_err(|_| "open stock animation")?)
                .map_err(|_| "parse stock animation")
        })
        .transpose()?;
    let character = descriptor::parse(&read_asset(package, &id)?).map_err(|_| "parse converted character")?;
    if character.skeleton != asset_id(Target::Skeleton, skeleton_key)?
        || character.timeline != asset_id(Target::Timeline, skeleton_key)?
    {
        return Err("character skeleton or timeline ID");
    }
    let skeleton = Skeleton::from_slice(&read_asset(package, &character.skeleton)?)
        .map_err(|_| "parse linked skeleton")?;
    let timeline = Timeline::from_slice(&read_asset(package, &character.timeline)?)
        .map_err(|_| "parse linked timeline")?;
    timeline
        .check_skeleton(&skeleton)
        .map_err(|_| "linked timeline topology")?;
    let table =
        clips::parse(&read_asset(package, &character.clips)?).map_err(|_| "parse linked clip table")?;
    if let Some((key, stock_table)) = animation_key.zip(stock_table) {
        if character.clips != asset_id(Target::Clips, key)? || table.clips().len() != stock_table.clips.len()
        {
            return Err("character clip table ID or clip count");
        }
        *counts.entry("stock clip tables linked").or_insert(0) += 1;
        if table.clips().is_empty() {
            *counts.entry("empty clip tables linked").or_insert(0) += 1;
        }
        *counts.entry("MAP-102 clips sampled").or_insert(0) += table.clips().len();
    } else {
        // MAP-068 (Q-1561): no `.n3anim`: an empty clip table, a rigid character (ENT-056).
        if !table.clips().is_empty() {
            return Err("rigid character clip table not empty");
        }
        *counts.entry("rigid clip tables linked").or_insert(0) += 1;
    }
    let overruns = table.check_timeline(&timeline);
    if !overruns.is_empty() {
        *counts
            .entry("characters with clips past timeline limit")
            .or_insert(0) += 1;
        *counts.entry("clips past timeline limit").or_insert(0) += overruns.len();
    }

    let expected_parts = stock
        .parts
        .iter()
        .enumerate()
        .filter_map(|(i, reference)| Some((format!("part_{i:02}"), stock_key(index, reference, "n3cpart")?)))
        .map(|(slot, key)| Ok((slot, asset_id(Target::Part, key)?)))
        .collect::<Result<BTreeMap<_, _>, &'static str>>()?;
    let expected_collision = stock_key(index, &stock.collision_skin, "n3cskin")
        .map(|key| asset_id(Target::Part, key))
        .transpose()?;
    if character.parts != expected_parts || character.collision != expected_collision {
        return Err("character part or collision IDs");
    }
    let parts = character
        .parts
        .iter()
        .map(|(slot, id)| (slot.as_str(), id))
        .chain(character.collision.iter().map(|id| ("collision", id)))
        .map(|(slot, id)| {
            let part = part::read(&read_asset(package, id)?).map_err(|_| "parse linked part")?;
            Ok((slot, part))
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    let plugs = character
        .plugs
        .iter()
        .map(|(slot, entry)| {
            let plug = plug::parse(&read_asset(package, &entry.plug)?).map_err(|_| "parse linked plug")?;
            Ok((slot, plug))
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    let mut set = CharacterSet::new(&character, &skeleton);
    for (slot, part) in &parts {
        set = set.with_part(slot, part);
    }
    for (slot, plug) in &plugs {
        set = set.with_plug(slot, plug);
    }
    if !set.check().is_ok() {
        return Err("CharacterSet joint references");
    }
    *counts.entry("CharacterSet passed").or_insert(0) += 1;
    *counts.entry("part and collision links validated").or_insert(0) += parts.len();
    *counts.entry("plug links validated").or_insert(0) += plugs.len();

    if !table.clips().is_empty() {
        let frames = table
            .clips()
            .iter()
            .flat_map(|clip| [clip.start, (clip.start + clip.end) / 2.0, clip.end])
            .collect();
        map_102::compare_joint_matrices(&stock_skeleton, &skeleton, &timeline, frames, counts)?;
        *counts.entry("MAP-102 character joint checks passed").or_insert(0) += 1;
    }
    Ok(())
}

fn check_skipped(
    package: &Path,
    id: &str,
    counts: &mut BTreeMap<&'static str, usize>,
    reason: &'static str,
) -> Result<(), &'static str> {
    if package.join(id).exists() {
        return Err("unexpected descriptor for an unavailable dependency");
    }
    *counts.entry(reason).or_insert(0) += 1;
    Ok(())
}

fn stock_key<'a>(index: &'a ClientIndex, reference: &str, suffix: &str) -> Option<&'a str> {
    index
        .lookup(reference)
        .map(|file| file.key())
        .filter(|key| key.rsplit_once('.').is_some_and(|(_, ext)| ext == suffix))
}

fn asset_id(target: Target, source: &str) -> Result<String, &'static str> {
    Ok(target
        .asset_id(source)
        .map_err(|_| "target asset ID")?
        .to_string())
}

fn read_asset(package: &Path, id: &str) -> Result<Vec<u8>, &'static str> {
    fs::read(package.join(id)).map_err(|_| "read linked asset")
}

fn convert(client: &Path, out: &Path, jobs: &str) -> (bool, Value) {
    let process = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(["convert", "--client"])
        .arg(client)
        .arg("--out")
        .arg(out)
        .args(["--all", "--only", OUTPUT_KINDS, "--jobs", jobs])
        .output()
        .unwrap();
    let report = fs::read(out.join("report.json"))
        .unwrap_or_else(|_| panic!("stock character run produced no report"));
    (process.status.success(), serde_json::from_slice(&report).unwrap())
}

fn relative_files(root: &Path) -> Vec<PathBuf> {
    fn visit(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                visit(root, &entry.path(), files);
            } else {
                files.push(entry.path().strip_prefix(root).unwrap().into());
            }
        }
    }
    let mut files = Vec::new();
    visit(root, root, &mut files);
    files.sort();
    files
}
