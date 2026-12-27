//! MAP-192–194 and MAP-203 select-scene assets.

use cs_formats::character::{clips, descriptor::Character};
use cs_pack_core::{AssetKind, Role};
use cs_profile::engine::front::{CAMERA_PREFIX, CameraPath, SCENES_PREFIX};
use ko_formats::{
    camera::{Camera, RotationTrack},
    light::{Light, LightType},
};
use serde::Serialize;
use toml::{Table, Value};

use super::{profile_asset, read_source, warn};
use crate::{
    asset::{Target, ValidatedAsset},
    character::descriptor_asset,
    index::ClientIndex,
    plugin::FormatResult,
    report::{Report, SourceCounts},
    writer::Package,
};

const MOVES: [(usize, usize, &str); 6] = [
    (0, 1, "center_left"),
    (0, 2, "center_right"),
    (1, 0, "left_center"),
    (2, 0, "right_center"),
    (1, 2, "left_right"),
    (2, 1, "right_left"),
];

pub(super) const NATIONS: [(u32, &str); 2] = [(10001, "ka"), (10000, "el")];

pub(super) const SELECT_RIGS: [(u32, &str); 7] = [
    (1, "ka_at"),
    (2, "ka_tu"),
    (3, "ka_wt"),
    (4, "ka_pu"),
    (11, "el_ba"),
    (12, "el_rm"),
    (13, "el_rf"),
];

pub(super) fn rig_source(race: &str, suffix: &str) -> String {
    format!("chrselect/upc_{race}.{suffix}")
}

fn camera_source(nation: &str, movement: &str) -> String {
    format!("chrselect/data/{nation}_{movement}_camera.n3camera")
}

pub(super) fn path_id(nation: &str, movement: &str) -> String {
    format!("{CAMERA_PREFIX}{nation}_{movement}.toml")
}

/// Whether `path` is one of the select scenes' files; with MAP-191B's scene (`later`), its own files instead.
pub(super) fn is_scene_input(path: &str, later: bool) -> bool {
    if later {
        return super::later_scene::is_input(path);
    }
    path.starts_with("chrselect/")
        && NATIONS.iter().any(|&(_, nation)| {
            path == camera_source(nation, "lording")
                || MOVES
                    .iter()
                    .any(|&(_, _, movement)| path == camera_source(nation, movement))
                || (0..2).any(|slot| path == format!("chrselect/{nation}_light_{slot}.n3light"))
        })
}

/// MAP-193, MAP-202: light 2 of each nation's set, which the stock client loads but never applies (51h §8.5).
/// MAP-191B's scene (`later`) applies it.
pub(super) fn is_unapplied_light(path: &str, later: bool) -> bool {
    !later
        && NATIONS
            .iter()
            .any(|&(_, nation)| path == format!("chrselect/{nation}_light_2.n3light"))
}

pub(super) fn is_select_rig(path: &str) -> bool {
    SELECT_RIGS
        .iter()
        .any(|&(_, race)| path == rig_source(race, "n3joint") || path == rig_source(race, "n3anim"))
}

#[derive(Serialize)]
pub(super) struct Path {
    pub(super) format: u8,
    pub(super) keys_per_second: f32,
    pub(super) eye: Vec<[f32; 3]>,
    pub(super) look_at: Vec<[f32; 3]>,
    pub(super) up: [f32; 3],
}

pub(super) fn mirror([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y, -z]
}

pub(super) fn map_camera(camera: Camera, file: &str, report: &mut Report) -> FormatResult<Path> {
    let look = match camera.rotation_track {
        Some(RotationTrack::LookAt(track)) => Some(track),
        _ => None,
    };
    let rate = camera
        .eye_track
        .as_ref()
        .or(look.as_ref())
        .map_or(30.0, |t| t.keys_per_second);
    let eye = camera
        .eye_track
        .map_or_else(|| vec![camera.eye], |track| track.keys);
    let look_at = match look {
        None => vec![camera.look_at],
        Some(track) if track.keys_per_second == rate => track.keys,
        Some(track) => {
            warn(
                report,
                file,
                "MAP-192: resampled the look-at track to the eye rate",
            );
            let count = (track.keys.len() as f64 * f64::from(rate) / f64::from(track.keys_per_second)).ceil();
            if count > 4096.0 {
                return Err(format!("{file}: MAP-192 resampled camera track exceeds its key limit").into());
            }
            let last = track.keys.len().saturating_sub(1);
            (0..count as usize)
                .map(|i| {
                    let key =
                        (i as f64 * f64::from(track.keys_per_second) / f64::from(rate)).min(last as f64);
                    let a = key.floor() as usize;
                    let b = (a + 1).min(last);
                    let t = key.fract() as f32;
                    std::array::from_fn(|axis| {
                        let start = track.keys[a][axis];
                        let end = track.keys[b][axis];
                        start * (1.0 - t) + end * t
                    })
                })
                .collect()
        }
    };
    Ok(Path {
        format: 1,
        keys_per_second: rate,
        eye: eye.into_iter().map(mirror).collect(),
        look_at: look_at.into_iter().map(mirror).collect(),
        up: mirror(camera.up),
    })
}

#[derive(Serialize)]
pub(super) struct SceneLight {
    kind: &'static str,
    position: [f32; 3],
    direction: [f32; 3],
    diffuse: [f32; 4],
    specular: [f32; 4],
    ambient: [f32; 4],
    range: f32,
    attenuation: [f32; 3],
    falloff: f32,
    inner: f32,
    outer: f32,
}

impl From<Light> for SceneLight {
    fn from(light: Light) -> Self {
        Self {
            kind: match light.light_type {
                LightType::Point => "point",
                LightType::Spot => "spot",
                LightType::Directional => "directional",
            },
            position: mirror(light.transform.position),
            direction: mirror(light.direction),
            diffuse: light.diffuse,
            specular: light.specular,
            ambient: light.ambient,
            range: light.range,
            attenuation: light.attenuation,
            falloff: light.falloff,
            inner: light.inner_cone,
            outer: light.outer_cone,
        }
    }
}

#[derive(Serialize)]
struct Slot {
    index: usize,
    position: [f32; 3],
    heading: f32,
    create_heading: f32,
    spot_from: [f32; 3],
}

fn slots(nation: &str) -> Vec<Slot> {
    let stock = if nation == "ka" {
        [
            ([128.0, 0.0, 91.0], 180.0_f32, 213.0_f32, [0.0, 2.0, -5.5]),
            ([108.7, 0.2, 62.9], 110.0, 143.0, [4.0, 1.5, -4.0]),
            ([141.3, 0.3, 68.5], 245.0, 283.0, [-4.0, 1.5, -4.0]),
        ]
    } else {
        [
            ([196.2, 0.1, 132.1], 90.0, 120.0, [5.5, 2.0, 0.0]),
            ([222.7, 0.1, 117.3], 23.0, 55.0, [4.0, 1.5, 4.0]),
            ([223.1, 0.1, 140.3], 148.0, 180.0, [4.0, 1.5, -4.0]),
        ]
    };
    stock
        .into_iter()
        .enumerate()
        .map(|(index, (position, heading, create_heading, spot_from))| Slot {
            index,
            position: mirror(position),
            // MAP-203 (Q-1040): π − θ, since converted models face +Z.
            heading: (180.0 - heading).rem_euclid(360.0).to_radians(),
            create_heading: (180.0 - create_heading).rem_euclid(360.0).to_radians(),
            spot_from: mirror(spot_from),
        })
        .collect()
}

#[derive(Serialize)]
struct Move {
    from: usize,
    to: usize,
    path: String,
}

pub(super) fn record_source(report: &mut Report, source: &str, extension: &str, converted: bool) {
    let counts: &mut SourceCounts = report.source_formats.entry(extension.into()).or_default();
    counts.parsed += 1;
    counts.converted += usize::from(converted);
    report.unused_files.remove(source);
}

/// KOP-076's scene document for `nation` before MAP-193's file lights are added.
fn scene_document(nation: &str, zone: &str) -> FormatResult<Table> {
    let mut scene: Table = toml::from_str(include_str!("scene.toml"))?;
    scene.insert("zone".into(), Value::String(zone.to_owned()));
    scene.insert("opening".into(), Value::String(path_id(nation, "lording")));
    scene.insert("slots".into(), Value::try_from(slots(nation))?);
    let moves = MOVES.map(|(from, to, name)| Move {
        from,
        to,
        path: path_id(nation, name),
    });
    scene.insert("moves".into(), Value::try_from(moves)?);
    Ok(scene)
}

/// The zone table the select scenes' rows come from.
const ZONE_TABLE: &str = "data/zones.tbl";

pub(super) fn warn_absent(report: &mut Report, file: &str, reason: &str) {
    report.warnings.insert(crate::report::Warning {
        file: file.to_owned(),
        class: crate::report::WarningClass::Absent,
        reason: reason.to_owned(),
    });
}

/// The select scenes and rigs; whether the scenes are MAP-191B's later scene, with its four slots.
pub(super) fn write(
    index: &ClientIndex,
    zones: &super::ZoneRows,
    package: &Package,
    report: &mut Report,
    assets: &mut Vec<ValidatedAsset>,
) -> FormatResult<bool> {
    // Q-2111: a client with neither row (1.264) has no select scenes; the front end clears to its backdrop
    // (GST-080). Its scene cameras and lights stay unread.
    let has_row = |zone_id| zones.row.iter().any(|row| row.id == zone_id);
    let older = !NATIONS.iter().any(|&(zone_id, _)| has_row(zone_id)) && super::older_scene::shipped(index);
    let mut older_written = false;
    let scenes = if NATIONS.iter().any(|&(zone_id, _)| has_row(zone_id)) {
        &NATIONS[..]
    } else if older && super::older_scene::supported()? {
        // MAP-191A (Q-2260): the chair shapes' scenes, and MAP-194A's rigs beside them.
        super::older_scene::write(index, package, report, assets)?;
        super::older_scene::write_rigs(index, package, report, assets)?;
        older_written = true;
        &[]
    } else if older {
        warn_absent(
            report,
            ZONE_TABLE,
            "MAP-191A (Q-2260): no select scenes: the chair scenes wait for an engine that declares `objects`, \
             `light_on` and a slot's `spot_at`",
        );
        if let Some(versions) = report.versions.as_mut() {
            versions
                .select_scenes_absent
                .extend(NATIONS.map(|(_, nation)| nation.to_owned()));
        }
        &[]
    } else {
        warn_absent(
            report,
            ZONE_TABLE,
            "MAP-191 (Q-2111): no select scenes: the zone table has neither row 10000 nor row 10001",
        );
        if let Some(versions) = report.versions.as_mut() {
            versions
                .select_scenes_absent
                .extend(NATIONS.map(|(_, nation)| nation.to_owned()));
        }
        &[]
    };
    // Q-2113: nor its select rigs; their files stay unread, and no 1534 rig stands in. The older scenes' rigs are
    // MAP-194A's, written with them.
    let rigs = if older_written {
        &[][..]
    } else if scenes.is_empty() {
        warn_absent(
            report,
            "chrselect",
            "MAP-194 (Q-2113): no select rigs: the client has no select scenes",
        );
        if let Some(versions) = report.versions.as_mut() {
            versions
                .select_rigs_absent
                .extend(SELECT_RIGS.map(|(_, race)| race.to_owned()));
        }
        &[][..]
    } else {
        &SELECT_RIGS[..]
    };
    // MAP-191B (Q-2331): a later client's own scene, in the same zones.
    let later = !scenes.is_empty() && super::later_scene::shipped(index);
    if later {
        let mut nations = Vec::new();
        for &(zone_id, nation) in scenes {
            let zone = zones.row.iter().find(|row| row.id == zone_id).ok_or_else(|| {
                format!("MAP-191: select scene {nation} has no converted zone row {zone_id}")
            })?;
            nations.push((nation, zone.zone.as_str()));
        }
        super::later_scene::write(index, &nations, report, assets)?;
    }
    for &(zone_id, nation) in scenes.iter().filter(|_| !later) {
        let zone =
            zones.row.iter().find(|row| row.id == zone_id).ok_or_else(|| {
                format!("MAP-191: select scene {nation} has no converted zone row {zone_id}")
            })?;
        let mut scene = scene_document(nation, &zone.zone)?;

        for name in std::iter::once("lording").chain(MOVES.map(|(_, _, name)| name)) {
            let file = camera_source(nation, name);
            let camera = read_source(index, &file, Camera::read)?;
            let id = path_id(nation, name);
            let asset = ValidatedAsset::toml(
                &id,
                AssetKind::Profile,
                Role::Client,
                &map_camera(camera, &file, report)?,
            )?;
            CameraPath::parse(&id, &asset.asset().bytes)?;
            assets.push(asset);
            record_source(report, &file, "n3camera", true);
        }

        let lights = scene
            .get_mut("lights")
            .and_then(Value::as_array_mut)
            .ok_or("KOP-076: default select-scene lights missing")?;
        for slot in 0..2 {
            let file = format!("chrselect/{nation}_light_{slot}.n3light");
            let light = read_source(index, &file, Light::read)?;
            let enabled = light.enabled != 0;
            if enabled {
                lights.push(Value::try_from(SceneLight::from(light))?);
            }
            record_source(report, &file, "n3light", enabled);
        }
        assets.push(profile_asset(&format!("{SCENES_PREFIX}{nation}.toml"), &scene)?);
    }

    for &(_, race) in rigs {
        let rig = rig_source(race, "n3joint");
        let skeleton = Target::Skeleton.asset_id(&rig)?;
        let timeline = Target::Timeline.asset_id(&rig)?;
        let clip_id = Target::Clips.asset_id(&rig_source(race, "n3anim"))?;
        let clip_asset = package
            .asset(&clip_id)
            .ok_or_else(|| format!("MAP-194: missing {clip_id}"))?;
        if clips::parse(&clip_asset.bytes)?.clips().len() != 3 {
            return Err(format!("MAP-194: {clip_id} must hold exactly three clips").into());
        }
        for id in [&skeleton, &timeline] {
            if package.asset(id).is_none() {
                return Err(format!("MAP-194: missing {id}").into());
            }
        }
        let character = Character::new(skeleton.to_string(), timeline.to_string(), clip_id.to_string());
        assets.push(ValidatedAsset::new(descriptor_asset(
            Target::Character.asset_id(&rig)?,
            &character,
        ))?);
    }
    Ok(later)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// KOP-076, MAP-192 (Q-1305): both scenes carry their own white fog from 50 to 500 m, read back through the
    /// pinned loader's scene validation (GST-080, GST-081).
    #[test]
    fn kop_076_scene_fog_q_1305() {
        let mut files = Vec::new();
        for (_, nation) in NATIONS {
            let scene = scene_document(nation, &format!("zones/{nation}.toml")).unwrap();
            files.push((
                format!("{SCENES_PREFIX}{nation}.toml"),
                toml::to_string(&scene).unwrap().into_bytes(),
            ));
            for name in std::iter::once("lording").chain(MOVES.map(|(_, _, name)| name)) {
                let path = Path {
                    format: 1,
                    keys_per_second: 30.0,
                    eye: vec![[0.0, 2.0, 0.0]],
                    look_at: vec![[0.0, 2.0, 1.0]],
                    up: [0.0, 1.0, 0.0],
                };
                files.push((
                    path_id(nation, name),
                    toml::to_string(&path).unwrap().into_bytes(),
                ));
            }
        }
        let profile = crate::profile::load_written(&[], &files);
        for (_, nation) in NATIONS {
            let scene = profile
                .structured_file(&format!("{SCENES_PREFIX}{nation}.toml"))
                .unwrap();
            let fog = scene["fog"].as_table().unwrap();
            assert_eq!(fog["colour"].as_integer(), Some(0xffff_ffff), "{nation}");
            assert_eq!(fog["start"].as_float(), Some(50.0), "{nation}");
            assert_eq!(fog["end"].as_float(), Some(500.0), "{nation}");
        }
    }

    /// MAP-192: a camera becomes a path of its eye track's keys at that track's rate, the look-at track resampled to
    /// that rate (reported), positions mirrored and `up` the mirrored transform scale; a quaternion rotation track
    /// gives the stored look-at point. MAP-193: a light becomes a scene light of its kind, with the mirrored transform
    /// position (not the stored one) and direction and the stored colours, range, attenuation, falloff and cones. The
    /// ko-formats seed files (51a §6, §7) through the stock readers.
    #[test]
    fn map_192_193_camera_paths_and_lights() {
        const LOOK_AT: &[u8] =
            include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3camera_read/look-at.n3camera");
        const QUATERNION: &[u8] =
            include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3camera_read/quaternion.n3camera");
        const SPOT: &[u8] =
            include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3light_read/spot.n3light");
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        // Eye track (2, 3, 4), (5, 6, 7) at 24 keys/s; look-at track (22, 3, 4) at 48; scale (0, 1, 0).
        let path = map_camera(
            Camera::from_slice(LOOK_AT).unwrap(),
            "look-at.n3camera",
            &mut report,
        )
        .unwrap();
        assert_eq!(path.keys_per_second, 24.0);
        assert_eq!(path.eye, [[2.0, 3.0, -4.0], [5.0, 6.0, -7.0]]);
        assert_eq!(path.look_at, [[22.0, 3.0, -4.0]]);
        assert_eq!(path.up, [0.0, 1.0, 0.0]);
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason == "MAP-192: resampled the look-at track to the eye rate")
        );
        // The same eye track with a quaternion rotation track: the stored look-at point (6, 4, 13).
        let path = map_camera(
            Camera::from_slice(QUATERNION).unwrap(),
            "quaternion.n3camera",
            &mut report,
        )
        .unwrap();
        assert_eq!(path.look_at, [[6.0, 4.0, -13.0]]);
        assert_eq!(path.eye.len(), 2);

        let light = Light::from_slice(SPOT).unwrap();
        assert_ne!(light.enabled, 0);
        let light = toml::Value::try_from(SceneLight::from(light)).unwrap();
        let floats = |key: &str| -> Vec<f64> {
            light[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_float().unwrap())
                .collect()
        };
        assert_eq!(light["kind"].as_str(), Some("spot"));
        assert_eq!(floats("position"), [2.0, 3.0, -4.0]);
        assert_eq!(floats("direction"), [0.0, 0.0, 1.0]);
        assert_eq!(floats("diffuse"), [0.25, 0.5, 0.75, 1.0]);
        assert_eq!(floats("attenuation"), [1.0, 0.25, 0.125]);
        assert_eq!(
            ["range", "falloff", "inner", "outer"].map(|key| light[key].as_float().unwrap()),
            [32.0, 2.0, 0.5, 1.0]
        );
    }

    /// MAP-191: scene `ka` takes the zone of zone-table row 10001 and `el` that of row 10000; without one of the rows
    /// the front end fails naming MAP-191, and without both (Q-2111) it has no select scenes. MAP-194: each of the seven select rigs gets a descriptor naming its
    /// skeleton, timeline and three-clip table with no parts and no plugs; a clip table without exactly three clips
    /// fails. Synthetic stock cameras and lights through the stock readers.
    #[test]
    fn map_191_194_scene_zones_and_select_characters() {
        use cs_formats::character::clips::{Clip, ClipTable};

        use crate::{asset::Asset, test_support::Client};

        const LOOK_AT: &[u8] =
            include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3camera_read/look-at.n3camera");
        const SPOT: &[u8] =
            include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3light_read/spot.n3light");
        let client = Client::new();
        for (_, nation) in NATIONS {
            for name in std::iter::once("lording").chain(MOVES.map(|(_, _, name)| name)) {
                client.file(&camera_source(nation, name), LOOK_AT);
            }
            for slot in 0..2 {
                client.file(&format!("chrselect/{nation}_light_{slot}.n3light"), SPOT);
            }
        }
        let index = client.index();
        let package = |clip_count: usize| {
            let mut package = Package::default();
            for (_, race) in SELECT_RIGS {
                let rig = rig_source(race, "n3joint");
                let placeholder = |target: Target, kind| {
                    ValidatedAsset::toml(
                        target.asset_id(&rig).unwrap().as_str(),
                        kind,
                        Role::Client,
                        &Table::new(),
                    )
                    .unwrap()
                };
                let clips = (0..clip_count)
                    .map(|index| Clip::new(format!("clip_{index}"), 0.0, 1.0))
                    .collect();
                package
                    .add(vec![
                        placeholder(Target::Skeleton, AssetKind::Skeleton),
                        placeholder(Target::Timeline, AssetKind::Animation),
                        ValidatedAsset::new(Asset {
                            id: Target::Clips.asset_id(&rig_source(race, "n3anim")).unwrap(),
                            kind: AssetKind::Animation,
                            role: Role::Client,
                            bytes: ClipTable::new(clips).unwrap().to_toml().into_bytes(),
                        })
                        .unwrap(),
                    ])
                    .unwrap();
            }
            package
        };
        let zones = |ids: &[u32]| super::super::ZoneRows {
            row: ids
                .iter()
                .map(|&id| super::super::ZoneRow {
                    id,
                    zone: format!("zones/row_{id}.cszone"),
                })
                .collect(),
        };
        let run = |zones: &super::super::ZoneRows, package: &Package| {
            let mut report = Report::new(Default::default(), Default::default(), Default::default());
            let mut assets = Vec::new();
            write(&index, zones, package, &mut report, &mut assets).map(|later| {
                assert!(!later);
                assets
            })
        };
        let assets = run(&zones(&[10000, 10001]), &package(3)).unwrap();
        let asset = |id: &str| {
            assets
                .iter()
                .map(ValidatedAsset::asset)
                .find(|asset| asset.id.as_str() == id)
                .unwrap_or_else(|| panic!("{id}"))
                .bytes
                .clone()
        };
        for (nation, row) in [("ka", 10001), ("el", 10000)] {
            let scene: Table = toml::from_slice(&asset(&format!("{SCENES_PREFIX}{nation}.toml"))).unwrap();
            assert_eq!(
                scene["zone"].as_str(),
                Some(format!("zones/row_{row}.cszone").as_str()),
                "{nation}"
            );
        }
        for (_, race) in SELECT_RIGS {
            let rig = rig_source(race, "n3joint");
            let id = Target::Character.asset_id(&rig).unwrap();
            let character = cs_formats::character::descriptor::parse(&asset(id.as_str())).unwrap();
            assert_eq!(
                character.skeleton,
                Target::Skeleton.asset_id(&rig).unwrap().as_str()
            );
            assert_eq!(
                character.timeline,
                Target::Timeline.asset_id(&rig).unwrap().as_str()
            );
            assert_eq!(
                character.clips,
                Target::Clips
                    .asset_id(&rig_source(race, "n3anim"))
                    .unwrap()
                    .as_str()
            );
            assert!(character.parts.is_empty() && character.plugs.is_empty(), "{race}");
        }
        let error = run(&zones(&[10000]), &package(3)).unwrap_err().to_string();
        assert_eq!(error, "MAP-191: select scene ka has no converted zone row 10001");
        // Q-2111: a client with neither row gets no select scenes and no scene cameras: one absent warning, both
        // scenes listed in the report's versions section. Q-2113: nor select-rig descriptors: one more warning, and
        // the rigs listed too.
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        report.versions = Some(crate::version::VersionReport::default());
        let mut assets = Vec::new();
        write(&index, &zones(&[]), &package(3), &mut report, &mut assets).unwrap();
        assert!(!assets.iter().any(|asset| {
            let id = asset.asset().id.as_str();
            id.starts_with(SCENES_PREFIX) || id.starts_with(CAMERA_PREFIX)
        }));
        assert!(assets.is_empty());
        let warnings: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.starts_with("MAP-191"))
            .collect();
        assert_eq!(warnings.len(), 1);
        let rigs: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.starts_with("MAP-194"))
            .collect();
        assert_eq!(rigs.len(), 1);
        assert_eq!(rigs[0].class, crate::report::WarningClass::Absent);
        assert_eq!(warnings[0].class, crate::report::WarningClass::Absent);
        assert_eq!(warnings[0].file, "data/zones.tbl");
        let versions = report.versions.unwrap();
        assert_eq!(
            versions.select_scenes_absent,
            ["el", "ka"].map(str::to_owned).into()
        );
        assert_eq!(
            versions.select_rigs_absent,
            SELECT_RIGS.map(|(_, race)| race.to_owned()).into()
        );
        let error = run(&zones(&[10000, 10001]), &package(2)).unwrap_err().to_string();
        assert!(
            error.starts_with("MAP-194: ") && error.ends_with("must hold exactly three clips"),
            "{error}"
        );
    }

    /// MAP-203 (Q-1040): a stock facing θ becomes the heading (180 − θ mod 360)° in radians; slot positions are
    /// mirrored (MAP-010).
    #[test]
    fn map_203_slot_headings() {
        let close =
            |actual: f32, degrees: f32| assert!((actual - degrees.to_radians()).abs() < 1e-6, "{actual}");
        let karus = slots("ka");
        assert_eq!(karus[0].position, [128.0, 0.0, -91.0]);
        close(karus[0].heading, 0.0);
        close(karus[0].create_heading, 327.0);
        close(karus[1].heading, 70.0);
        let el_morad = slots("el");
        close(el_morad[0].heading, 90.0);
        close(el_morad[2].create_heading, 0.0);
        assert_eq!(el_morad[1].spot_from, [4.0, 1.5, -4.0]);
    }
}
