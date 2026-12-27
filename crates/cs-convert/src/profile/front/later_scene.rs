//! MAP-191B (Q-2331): a later client's own select scene. Four places in a row, the same for both nations, and 13
//! camera paths between them; the `<n>_*` cameras it still ships are not used, nor its lights (Q-2333).

use std::f64::consts::{PI, TAU};

use cs_pack_core::{AssetKind, Role};
use cs_profile::engine::front::{CAMERA_PREFIX, CameraPath, SCENES_PREFIX};
use ko_formats::camera::Camera;
use toml::{Table, Value};

use super::{
    profile_asset, read_source,
    scene::{map_camera, mirror, record_source, warn_absent},
};
use crate::{asset::ValidatedAsset, index::ClientIndex, plugin::FormatResult, report::Report};

/// The scene's character slots.
pub(super) const SLOTS: usize = 4;

/// The camera paths `camera1` to `camera13`.
const CAMERAS: usize = 13;

/// Each move between two places, with the camera path it plays; `camera1` is the opening.
const MOVES: [(usize, usize, usize); 12] = [
    (0, 1, 2),
    (1, 2, 3),
    (2, 3, 4),
    (3, 2, 5),
    (2, 1, 6),
    (1, 0, 7),
    (0, 2, 8),
    (0, 3, 9),
    (1, 3, 10),
    (3, 1, 11),
    (3, 0, 12),
    (2, 0, 13),
];

/// A place in the client's frame: its position, its facing (radians, the client's own angle), its character's scale,
/// and where the create preview stands and its scale.
struct Place {
    position: [f32; 3],
    facing: f64,
    scale: f32,
    create_position: [f32; 3],
    create_scale: f32,
}

// The client's angles as written, one of them a quarter of pi to six places.
#[allow(clippy::approx_constant)]
const PLACES: [Place; SLOTS] = [
    Place {
        position: [141.868, -4.1791, 159.231],
        facing: 0.785398,
        scale: 0.8,
        create_position: [141.868, -4.1791, 159.231],
        create_scale: 0.8,
    },
    Place {
        position: [147.429, -4.1791, 143.89],
        facing: 0.785398,
        scale: 0.8,
        create_position: [147.429, -4.1791, 143.89],
        create_scale: 0.8,
    },
    Place {
        position: [153.405, -4.2791, 128.01],
        facing: 0.959931,
        scale: 0.8,
        create_position: [153.405, -4.2791, 128.01],
        create_scale: 0.8,
    },
    Place {
        position: [160.43, -3.9991, 111.642],
        facing: 1.13446,
        scale: 1.1,
        create_position: [161.53, -3.9991, 112.142],
        create_scale: 0.8,
    },
];

/// A slot's spot, (`spot_from`, `spot_at`), in the client's frame.
type Spot = ([f32; 3], [f32; 3]);

/// Each nation's spots per slot, relative to the place's position; slot 3's are relative to its create position in
/// the client.
const SPOTS: [(&str, [Spot; SLOTS]); 2] = [
    (
        "ka",
        [
            ([0.0, 2.0, -5.5], [0.0, 0.0, 0.0]),
            ([4.0, 1.5, -4.0], [0.0, 0.0, 0.0]),
            ([-4.0, 1.5, -4.0], [0.0, 0.0, 0.0]),
            ([-4.0, 1.5, -4.0], [0.0, 0.0, 0.0]),
        ],
    ),
    (
        "el",
        [
            ([5.5, 2.0, 0.0], [0.0, 0.0, 0.0]),
            ([4.0, 1.5, 4.0], [75.271, 4.2791, -25.59]),
            ([4.0, 1.5, -4.0], [69.695, 4.3791, 13.89]),
            ([4.0, 1.5, -4.0], [61.57, 4.0991, 29.758]),
        ],
    ),
];

fn camera_source(n: usize) -> String {
    format!("chrselect/data/camera{n}.n3camera")
}

fn path_id(n: usize) -> String {
    format!("{CAMERA_PREFIX}camera{n}.toml")
}

/// Whether the client has this scene: one detected as a later version that ships all 13 camera paths.
pub(super) fn shipped(index: &ClientIndex) -> bool {
    index.later() && (1..=CAMERAS).all(|n| index.lookup(&camera_source(n)).is_some())
}

/// Whether `path` is one of the scene's files, the 13 camera paths. Its lights light nothing and are not converted
/// (Q-2333): they stand at the world's origin, over 100 m from every place.
pub(super) fn is_input(path: &str) -> bool {
    (1..=CAMERAS).any(|n| path == camera_source(n))
}

fn point([x, y, z]: [f32; 3]) -> Value {
    Value::Array([x, y, z].map(|value| Value::Float(f64::from(value))).to_vec())
}

fn less([x, y, z]: [f32; 3], [a, b, c]: [f32; 3]) -> [f32; 3] {
    [x - a, y - b, z - c]
}

/// The slots of `nation`'s scene; GST-090A's size and create place only when `sizes`.
fn slots(nation: &str, sizes: bool) -> FormatResult<Vec<Value>> {
    let (_, spots) = SPOTS
        .iter()
        .find(|(name, _)| *name == nation)
        .ok_or_else(|| format!("MAP-191B: no spots for nation {nation}"))?;
    Ok(PLACES
        .iter()
        .zip(spots)
        .enumerate()
        .map(|(index, (place, &(spot_from, spot_at)))| {
            // MAP-203 (Q-1040): pi - theta, since converted models face +Z.
            let heading = Value::Float((PI - place.facing).rem_euclid(TAU));
            // The client's spot stands relative to the create position, the scene's relative to the position.
            let shift = less(place.create_position, place.position);
            let shifted = |offset: [f32; 3]| std::array::from_fn(|axis| offset[axis] + shift[axis]);
            let mut slot = Table::from_iter([
                ("index".to_owned(), Value::Integer(index as i64)),
                ("position".to_owned(), point(mirror(place.position))),
                ("heading".to_owned(), heading.clone()),
                ("create_heading".to_owned(), heading),
                ("spot_from".to_owned(), point(mirror(shifted(spot_from)))),
                ("spot_at".to_owned(), point(mirror(shifted(spot_at)))),
            ]);
            if sizes {
                slot.insert("scale".into(), Value::Float(f64::from(place.scale)));
                slot.insert("create_position".into(), point(mirror(place.create_position)));
                slot.insert("create_scale".into(), Value::Float(f64::from(place.create_scale)));
            }
            Value::Table(slot)
        })
        .collect())
}

/// KOP-076's scene document for `nation`, its two default lights alone (Q-2333), with this scene's slots, order and
/// paths.
fn document(nation: &str, zone: &str, sizes: bool) -> FormatResult<Table> {
    let mut scene: Table = toml::from_str(include_str!("scene.toml"))?;
    scene.insert("zone".into(), Value::String(zone.to_owned()));
    scene.insert("opening".into(), Value::String(path_id(1)));
    let order = Value::Array((0..SLOTS as i64).map(Value::Integer).collect());
    scene.insert("slot_order".into(), order.clone());
    scene.insert("create_order".into(), order);
    scene.insert("first_slot".into(), Value::Integer(0));
    scene.insert("slots".into(), Value::Array(slots(nation, sizes)?));
    let moves = MOVES
        .iter()
        .map(|&(from, to, camera)| {
            Value::Table(Table::from_iter([
                ("from".to_owned(), Value::Integer(from as i64)),
                ("to".to_owned(), Value::Integer(to as i64)),
                ("path".to_owned(), Value::String(path_id(camera))),
            ]))
        })
        .collect();
    scene.insert("moves".into(), Value::Array(moves));
    Ok(scene)
}

/// GST-090A: whether the pinned loader takes a slot's `scale`, `create_position` and `create_scale`. Until it does,
/// the slots are written without them and the scene still loads.
fn sizes_supported() -> FormatResult<bool> {
    let manifest = format!(
        "name = 'later_scene'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = []",
        cs_profile::PROFILE_API
    );
    let path = super::scene::Path {
        format: 1,
        keys_per_second: 30.0,
        eye: vec![[0.0, 2.0, 0.0]],
        look_at: vec![[0.0, 2.0, 1.0]],
        up: [0.0, 1.0, 0.0],
    };
    let mut scene = document("ka", "zones/probe.cszone", true)?;
    // One slot and no moves fit the default slot count.
    if let Some(Value::Array(slots)) = scene.get_mut("slots") {
        slots.truncate(1);
    }
    scene.remove("moves");
    scene.remove("slot_order");
    scene.remove("create_order");
    let source = cs_profile::MemorySource::new()
        .with(cs_profile::MANIFEST_ID, manifest.into_bytes())
        .with(path_id(1), toml::to_string(&path)?.into_bytes())
        .with(
            format!("{SCENES_PREFIX}probe.toml"),
            toml::to_string(&scene)?.into_bytes(),
        )
        // The loader refuses a scene whose zone is not in the profile's sources.
        .with("zones/probe.cszone", Vec::new());
    Ok(cs_profile::Profile::load(
        &source,
        &cs_profile::engine::profile_schema()?,
        &cs_profile::engine::engine_tables()?,
    )
    .is_ok())
}

/// A camera path by MAP-192 with `up` = [0, 1, 0]: the client sets the camera's up itself every frame, so the file's
/// up and up track never show (Q-2333).
fn camera_path(camera: Camera, file: &str, report: &mut Report) -> FormatResult<super::scene::Path> {
    let mut path = map_camera(camera, file, report)?;
    path.up = [0.0, 1.0, 0.0];
    Ok(path)
}

/// The 13 camera paths, once for both nations, and each nation's scene in its zone (`zones`, by nation).
pub(super) fn write(
    index: &ClientIndex,
    zones: &[(&str, &str)],
    report: &mut Report,
    assets: &mut Vec<ValidatedAsset>,
) -> FormatResult<()> {
    for n in 1..=CAMERAS {
        let file = camera_source(n);
        let camera = read_source(index, &file, Camera::read)?;
        let id = path_id(n);
        let asset = ValidatedAsset::toml(
            &id,
            AssetKind::Profile,
            Role::Client,
            &camera_path(camera, &file, report)?,
        )?;
        CameraPath::parse(&id, &asset.asset().bytes)?;
        assets.push(asset);
        record_source(report, &file, "n3camera", true);
    }
    let sizes = sizes_supported()?;
    if !sizes {
        warn_absent(
            report,
            "chrselect/data",
            "MAP-191B (Q-2331): the slots' scale and create place wait for an engine that declares GST-090A",
        );
    }
    for &(nation, zone) in zones {
        let scene = document(nation, zone, sizes)?;
        assets.push(profile_asset(&format!("{SCENES_PREFIX}{nation}.toml"), &scene)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floats(value: &Value) -> Vec<f64> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_float().unwrap())
            .collect()
    }

    fn close(actual: Vec<f64>, expected: [f64; 3]) -> bool {
        actual.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    /// MAP-191B (Q-2331): a later client that ships the 13 camera paths gets four slots in a row for both nations,
    /// mirrored (MAP-010), their headings pi - theta of the client's angle (MAP-203), slot 3's spot moved from the create
    /// position to the position, the 12 moves, `camera1` as the opening and KOP-076's two default lights alone, none
    /// of the light files (Q-2333); the paths are written once, each with `up` = [0, 1, 0]. A client not detected as
    /// later, or missing a path, does not have the scene.
    #[test]
    fn map_191b_later_select_scene() {
        const LOOK_AT: &[u8] =
            include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3camera_read/look-at.n3camera");
        let client = crate::test_support::Client::new();
        for n in 1..=CAMERAS {
            client.file(&camera_source(n), LOOK_AT);
        }
        let mut index = client.index();
        assert!(!shipped(&index), "not detected as later");
        index.set_later(crate::version::LaterLayouts::Ko2613);
        assert!(shipped(&index));
        assert!(is_input("chrselect/data/camera13.n3camera"));
        assert!(!is_input("chrselect/el_light_3.n3light"));
        assert!(!is_input("chrselect/data/ka_lording_camera.n3camera"));

        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        let mut assets = Vec::new();
        write(
            &index,
            &[("ka", "zones/ka.cszone"), ("el", "zones/el.cszone")],
            &mut report,
            &mut assets,
        )
        .unwrap();
        let ids: Vec<_> = assets.iter().map(|asset| asset.asset().id.to_string()).collect();
        assert_eq!(
            ids.iter().filter(|id| id.starts_with(CAMERA_PREFIX)).count(),
            CAMERAS
        );
        assert!(ids.contains(&format!("{CAMERA_PREFIX}camera13.toml")));
        let scene = |nation: &str| -> Table {
            let id = format!("{SCENES_PREFIX}{nation}.toml");
            let asset = assets
                .iter()
                .find(|asset| asset.asset().id.as_str() == id)
                .unwrap();
            toml::from_slice(&asset.asset().bytes).unwrap()
        };
        let nation_1 = scene("ka");
        assert_eq!(nation_1["zone"].as_str(), Some("zones/ka.cszone"));
        assert_eq!(
            nation_1["opening"].as_str(),
            Some("profile/front/camera/camera1.toml")
        );
        let order: Vec<i64> = nation_1["slot_order"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_integer().unwrap())
            .collect();
        assert_eq!(order, [0, 1, 2, 3]);
        assert_eq!(nation_1["create_order"], nation_1["slot_order"]);
        assert_eq!(nation_1["first_slot"].as_integer(), Some(0));
        let moves = nation_1["moves"].as_array().unwrap();
        assert_eq!(moves.len(), 12);
        let path = |from: i64, to: i64| {
            moves
                .iter()
                .find(|row| row["from"].as_integer() == Some(from) && row["to"].as_integer() == Some(to))
                .and_then(|row| row["path"].as_str())
                .unwrap()
                .to_owned()
        };
        assert_eq!(path(0, 1), "profile/front/camera/camera2.toml");
        assert_eq!(path(3, 0), "profile/front/camera/camera12.toml");
        assert_eq!(path(2, 0), "profile/front/camera/camera13.toml");
        let lights = nation_1["lights"].as_array().unwrap();
        assert_eq!(lights.len(), 2);
        assert!(
            lights
                .iter()
                .all(|light| light["kind"].as_str() == Some("directional"))
        );

        // A tilted up, as the files' own: written level.
        let mut camera = Camera::from_slice(LOOK_AT).unwrap();
        camera.up = [0.25, 0.9, 0.1];
        assert_eq!(
            camera_path(camera, "tilted", &mut report).unwrap().up,
            [0.0, 1.0, 0.0]
        );

        let slots = nation_1["slots"].as_array().unwrap();
        assert_eq!(slots.len(), SLOTS);
        assert!(close(floats(&slots[0]["position"]), [141.868, -4.1791, -159.231]));
        let heading = slots[0]["heading"].as_float().unwrap();
        assert!((heading - (PI - PLACES[0].facing)).abs() < 1e-9, "{heading}");
        assert!((heading - 2.356195).abs() < 1e-6, "{heading}");
        assert_eq!(slots[0]["create_heading"], slots[0]["heading"]);
        assert!(close(floats(&slots[0]["spot_from"]), [0.0, 2.0, 5.5]));
        // Slot 3: the client's spot is relative to (161.53, y, 112.142), 1.1 and 0.5 off its position.
        assert!(close(floats(&slots[3]["spot_from"]), [-2.9, 1.5, 3.5]));
        assert!(close(floats(&slots[3]["spot_at"]), [1.1, 0.0, -0.5]));
        let nation_2 = scene("el");
        let slots = nation_2["slots"].as_array().unwrap();
        assert!(close(floats(&slots[0]["spot_from"]), [5.5, 2.0, 0.0]));
        assert!(close(floats(&slots[1]["spot_at"]), [75.271, 4.2791, 25.59]));
        assert_eq!(slots[1]["position"], nation_1["slots"][1]["position"]);

        // A missing path: the client does not have the scene.
        let client = crate::test_support::Client::new();
        for n in 1..CAMERAS {
            client.file(&camera_source(n), LOOK_AT);
        }
        let mut index = client.index();
        index.set_later(crate::version::LaterLayouts::Ko2613);
        assert!(!shipped(&index));
    }

    /// GST-090A: the slots carry `scale`, `create_position` and `create_scale` exactly when the pinned loader takes
    /// them; without them, the scene and its 13 paths load through the pinned loader with four slots.
    #[test]
    fn gst_090a_sizes_follow_the_loader() {
        let sizes = sizes_supported().unwrap();
        assert!(sizes, "the pinned engine declares GST-090A");
        for sizes in [false, sizes] {
            let slots = slots("ka", sizes).unwrap();
            assert_eq!(slots[3].get("scale").is_some(), sizes);
            if sizes {
                assert_eq!(slots[3]["scale"].as_float(), Some(f64::from(1.1_f32)));
                assert!(close(
                    floats(&slots[3]["create_position"]),
                    [161.53, -3.9991, -112.142]
                ));
            }
        }
        let path = super::super::scene::Path {
            format: 1,
            keys_per_second: 30.0,
            eye: vec![[0.0, 2.0, 0.0]],
            look_at: vec![[0.0, 2.0, 1.0]],
            up: [0.0, 1.0, 0.0],
        };
        let mut files = Vec::new();
        for n in 1..=CAMERAS {
            files.push((path_id(n), toml::to_string(&path).unwrap().into_bytes()));
        }
        for (_, nation) in super::super::scene::NATIONS {
            let scene = document(nation, &format!("zones/{nation}.toml"), sizes).unwrap();
            files.push((
                format!("{SCENES_PREFIX}{nation}.toml"),
                toml::to_string(&scene).unwrap().into_bytes(),
            ));
        }
        files.push((
            cs_profile::engine::front::FRONT_FILE.to_owned(),
            format!("[characters]\nslots = {SLOTS}\n").into_bytes(),
        ));
        let profile = crate::profile::load_written(&["front"], &files);
        let scene = profile
            .structured_file(&format!("{SCENES_PREFIX}ka.toml"))
            .unwrap();
        assert_eq!(scene["slots"].as_array().unwrap().len(), SLOTS);
    }
}
