//! MAP-172A (Q-2221): the older login scene, the roaring orc. A client with `Intro\Intro.N3Chr` gets the scene
//! descriptor `profile/front/scenes/login_intro.toml` (GST-040A): no zone, a black backdrop, a fixed view, the
//! folder's three lights, the moon as a screen image, the orc as a figure playing its first clip, and the roar. A part
//! that is missing or does not read is reported and left out; the rest still goes.

use cs_pack_core::AssetKind;
use cs_profile::engine::front::SCENES_PREFIX;
use ko_formats::light::Light;
use toml::{Table, Value};

use super::{profile_asset, read_source, scene};
use crate::{
    asset::{Target, ValidatedAsset},
    index::ClientIndex,
    plugin::FormatResult,
    report::Report,
    version::ClientVersion,
    writer::Package,
};

/// The scene's character: the orc, with its parts, skins, joint, animation and axe plug.
pub(crate) const CHARACTER: &str = "intro/intro.n3chr";
/// The moon, drawn as a screen image.
pub(crate) const MOON: &str = "intro/moon.dxt";
/// The descriptor's name, as `front.login.scene` names it.
pub(crate) const NAME: &str = "login_intro";
/// The sound table's row of the roar (the 26-second monster roar), and how often it starts again.
const ROAR: i64 = 35;
const RESTART_EVERY: f64 = 21.66;
/// The fixed camera (the v1068 client's login screen).
const CAMERA: (f64, f64, f64) = (0.96, 0.1, 32.0);
const EYE: [f64; 3] = [0.22, 0.91, -1.63];
const AT: [f64; 3] = [-0.19, 1.1, 0.09];
/// The moon's top-left on a 1024 × 768 screen, and its scale.
const MOON_AT: [i64; 2] = [100, 50];
const MOON_SCALE: f64 = 1.3;

/// The descriptor's asset ID.
pub(crate) fn asset_id() -> String {
    format!("{SCENES_PREFIX}{NAME}.toml")
}

/// Whether the client has the login scene's folder (its character).
pub(crate) fn present(index: &ClientIndex) -> bool {
    index.lookup(CHARACTER).is_some()
}

/// The scene's roots: the character and the moon, those the client has.
pub(crate) fn roots(index: &ClientIndex) -> Vec<String> {
    [CHARACTER, MOON]
        .into_iter()
        .filter_map(|file| index.lookup(file).map(|file| file.key().to_owned()))
        .collect()
}

fn light_file(slot: usize) -> String {
    format!("intro/{slot}.n3light")
}

fn absent(report: &mut Report, file: &str, part: &str) {
    super::scene::warn_absent(
        report,
        file,
        &format!("MAP-172A (Q-2221): the login scene's {part} is missing or does not read; it is left out"),
    );
}

/// Writes the login scene's descriptor when the client has its folder. Returns whether it did.
pub(crate) fn write(
    index: &ClientIndex,
    package: &Package,
    report: &mut Report,
    assets: &mut Vec<ValidatedAsset>,
) -> FormatResult<bool> {
    if !present(index) {
        return Ok(false);
    }
    let mut scene = Table::new();
    scene.insert("backdrop".into(), Value::Integer(0xff00_0000));
    let (fov, near, far) = CAMERA;
    scene.insert(
        "camera".into(),
        Value::Table(Table::from_iter([
            ("fov".to_owned(), Value::Float(fov)),
            ("near".to_owned(), Value::Float(near)),
            ("far".to_owned(), Value::Float(far)),
        ])),
    );
    let point = |xyz: [f64; 3]| Value::Array(xyz.into_iter().map(Value::Float).collect());
    scene.insert(
        "view".into(),
        Value::Table(Table::from_iter([
            ("eye".to_owned(), point(EYE)),
            ("at".to_owned(), point(AT)),
        ])),
    );
    // As MAP-193's select lights: each of the three as a scene light, an off one left out.
    let mut lights = Vec::new();
    for slot in 0..3 {
        let file = light_file(slot);
        let light = match index.lookup(&file) {
            Some(_) => read_source(index, &file, Light::read).ok(),
            None => None,
        };
        match light {
            Some(light) => {
                let enabled = light.enabled != 0;
                if enabled {
                    lights.push(Value::try_from(scene::SceneLight::from(light))?);
                }
                scene::record_source(report, &file, "n3light", enabled);
            }
            None => absent(report, &file, &format!("light {slot}")),
        }
    }
    scene.insert("lights".into(), Value::Array(lights));
    let moon = Target::Texture.asset_id(MOON)?;
    let images = if package
        .asset(&moon)
        .is_some_and(|asset| asset.kind == AssetKind::Texture)
    {
        vec![Value::Table(Table::from_iter([
            ("texture".to_owned(), Value::String(moon.to_string())),
            (
                "at".to_owned(),
                Value::Array(MOON_AT.into_iter().map(Value::Integer).collect()),
            ),
            ("scale".to_owned(), Value::Float(MOON_SCALE)),
        ]))]
    } else {
        absent(report, MOON, "moon");
        Vec::new()
    };
    scene.insert("images".into(), Value::Array(images));
    let character = Target::Character.asset_id(CHARACTER)?;
    let figures = if package.asset(&character).is_some() {
        vec![Value::Table(Table::from_iter([
            ("model".to_owned(), Value::String(character.to_string())),
            ("clip".to_owned(), Value::Integer(0)),
        ]))]
    } else {
        absent(report, CHARACTER, "figure");
        Vec::new()
    };
    scene.insert("figures".into(), Value::Array(figures));
    let rows = crate::profile::skill_tables::package_rows(package, "sound")?;
    let roar = rows
        .iter()
        .find(|row| row.get("id").and_then(Value::as_integer) == Some(ROAR));
    // Q-2237: the row's file is converted with the scene, so a row without its asset is an error. The sound table
    // names a row's asset only when the package holds the row's file.
    let roar_asset = roar.is_some_and(|row| row.contains_key("asset"));
    if roar.is_some() && !roar_asset {
        report.errors.insert(crate::report::FileError {
            file: "data/sound.tbl".to_owned(),
            stage: crate::report::ErrorStage::Validate,
            reason: format!(
                "MAP-172A (Q-2237): the login scene's roar (sound row {ROAR}) has no sound asset; it is left out"
            ),
        });
    }
    if roar_asset {
        scene.insert(
            "sound".into(),
            Value::Table(Table::from_iter([
                ("sound".to_owned(), Value::Integer(ROAR)),
                ("restart_every".to_owned(), Value::Float(RESTART_EVERY)),
            ])),
        );
    } else if roar.is_none() {
        absent(report, "data/sound.tbl", &format!("roar (sound row {ROAR})"));
    }
    assets.push(profile_asset(&asset_id(), &scene)?);
    Ok(true)
}

/// MAP-172A (Q-2225): `front.login.scene` for a client of `version` whose package holds the descriptor: the scene for
/// ko1097 to ko1268, whose login panel stands over it; nothing from ko1298 on, whose login screen is a full-screen
/// nation picture (the `*_login_intro*` layouts), though they ship the folder.
pub(crate) fn set_scene(
    values: &mut Table,
    version: ClientVersion,
    has_descriptor: bool,
) -> FormatResult<()> {
    let older = matches!(
        version,
        ClientVersion::Ko1097 | ClientVersion::Ko1264 | ClientVersion::Ko1268
    );
    if has_descriptor && older {
        super::table_mut(values, "login")?.insert("scene".into(), Value::String(NAME.into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::*;
    use crate::test_support::{character_fixture, front_fixture};

    const SPOT: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/n3light_read/spot.n3light");

    fn string(bytes: &mut Vec<u8>, text: &str) {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text.as_bytes());
    }

    fn floats(bytes: &mut Vec<u8>, values: &[f32]) {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }

    fn integers(bytes: &mut Vec<u8>, values: &[i32]) {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }

    /// One joint with a two-key position track (51b §2).
    fn joint() -> Vec<u8> {
        let mut bytes = Vec::new();
        string(&mut bytes, "root");
        floats(&mut bytes, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        integers(&mut bytes, &[2, 0]);
        floats(&mut bytes, &[30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        integers(&mut bytes, &[0, 0, 0, 0]);
        bytes
    }

    /// A character naming the joint alone (51b §1).
    fn orc() -> Vec<u8> {
        let mut bytes = Vec::new();
        string(&mut bytes, "intro");
        floats(&mut bytes, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        integers(&mut bytes, &[0, 0, 0, 0, 0]);
        string(&mut bytes, "Intro\\Intro.N3Joint");
        integers(&mut bytes, &[0, 0]);
        string(&mut bytes, "");
        integers(&mut bytes, &[-1, -1, -1, -1]);
        string(&mut bytes, "");
        string(&mut bytes, "");
        bytes
    }

    /// A client with a front end and an `Intro\` folder: the orc and its joint, the three lights and the moon.
    fn client(root: &Path) {
        front_fixture::write(root);
        crate::test_support::write_program(root);
        for (path, bytes) in [
            ("Intro/Intro.N3Chr", orc()),
            ("Intro/Intro.N3Joint", joint()),
            ("Intro/moon.DXT", character_fixture::dxt()),
            ("Intro/0.n3light", SPOT.to_vec()),
            ("Intro/1.n3light", SPOT.to_vec()),
            ("Intro/2.n3light", SPOT.to_vec()),
        ] {
            character_fixture::write(root, path, bytes);
        }
    }

    const MPEG1: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seeds/mp3_read/tone-mpeg1.mp3");

    /// The front fixture's sound table (51g §1) with the roar's row naming `Snd\bgm_login.MP3`, and that file when
    /// given.
    fn roar(root: &Path, file: Option<&[u8]>) {
        use ko_formats::tbl::{Cell, Column};
        let row = |id: u32, file: &[u8]| {
            vec![
                Cell::U32(id),
                Cell::String(file.to_vec()),
                Cell::I32(2),
                Cell::I32(0),
            ]
        };
        let mut rows: Vec<_> = [5, 6, 8, 9].map(|id| row(id, b"")).into();
        rows.push(row(ROAR as u32, b"Snd\\bgm_login.MP3"));
        let table = crate::test_support::tbl(&[Column::U32, Column::String, Column::I32, Column::I32], &rows);
        character_fixture::write(root, "data/Sound.tbl", table);
        if let Some(bytes) = file {
            character_fixture::write(root, "Snd/bgm_login.MP3", bytes);
        }
    }

    fn convert(client: &Path, out: &Path) -> (toml::Table, toml::Table, serde_json::Value) {
        let args = ["cs-convert", "convert", "--client"]
            .map(std::ffi::OsString::from)
            .into_iter()
            .chain([client.as_os_str().into(), "--out".into(), out.as_os_str().into()]);
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        crate::cli::run(&crate::test_support::registry(), args, &mut stdout, &mut stderr);
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
        let package = out.join(crate::writer::PACKAGE_NAME);
        let read = |id: &str| -> toml::Table {
            let text = fs::read_to_string(package.join(id))
                .unwrap_or_else(|_| panic!("no {id}: {}", report["errors"]));
            toml::from_str(&text).unwrap()
        };
        (
            read(&asset_id()),
            read(cs_profile::engine::front::FRONT_FILE),
            report,
        )
    }

    /// MAP-172A (Q-2221): a synthetic `Intro\` folder gives the descriptor: no zone and no fog, the black backdrop,
    /// the camera and view, its three lights, the moon at (100, 50) at 1.3, and the orc converted as a character
    /// playing clip 0. A ko1534 client gets no `front.login.scene`.
    #[test]
    fn map_172a_the_intro_folder_gives_the_login_scene() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("client");
        client(&root);
        let (scene, front, report) = convert(&root, &temp.path().join("out"));
        assert!(
            !scene.contains_key("zone") && !scene.contains_key("fog"),
            "{scene}"
        );
        assert_eq!(scene["backdrop"].as_integer(), Some(0xff00_0000));
        let camera = scene["camera"].as_table().unwrap();
        assert_eq!(
            (
                camera["fov"].as_float(),
                camera["near"].as_float(),
                camera["far"].as_float()
            ),
            (Some(0.96), Some(0.1), Some(32.0))
        );
        let view = scene["view"].as_table().unwrap();
        assert_eq!(view["eye"], toml::Value::try_from([0.22, 0.91, -1.63]).unwrap());
        assert_eq!(view["at"], toml::Value::try_from([-0.19, 1.1, 0.09]).unwrap());
        assert_eq!(scene["lights"].as_array().unwrap().len(), 3);
        let image = &scene["images"].as_array().unwrap()[0];
        assert_eq!(image["texture"].as_str(), Some("intro/moon.ktx2"));
        assert_eq!(image["at"], toml::Value::try_from([100, 50]).unwrap());
        assert_eq!(image["scale"].as_float(), Some(1.3));
        let figure = &scene["figures"].as_array().unwrap()[0];
        assert_eq!(
            figure["model"].as_str(),
            Some(
                Target::Character
                    .asset_id(CHARACTER)
                    .unwrap()
                    .to_string()
                    .as_str()
            )
        );
        assert_eq!(figure["clip"].as_integer(), Some(0));
        let login = front.get("login").and_then(toml::Value::as_table).unwrap();
        assert!(!login.contains_key("scene"), "{login:?}");
        assert!(
            !report["front_omitted"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|file| file.as_str().is_some_and(|file| file.starts_with("intro/"))),
            "{}",
            report["front_omitted"]
        );
    }

    /// MAP-172A: a missing light and a missing moon are reported and left out; the rest of the scene still goes.
    #[test]
    fn map_172a_a_missing_light_or_moon_is_reported_and_left_out() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("client");
        client(&root);
        fs::remove_file(root.join("Intro/1.n3light")).unwrap();
        fs::remove_file(root.join("Intro/moon.DXT")).unwrap();
        let (scene, _, report) = convert(&root, &temp.path().join("out"));
        assert_eq!(scene["lights"].as_array().unwrap().len(), 2);
        assert!(scene["images"].as_array().unwrap().is_empty());
        assert_eq!(scene["figures"].as_array().unwrap().len(), 1);
        let warned = |file: &str| {
            report["warnings"].as_array().unwrap().iter().any(|warning| {
                warning["file"] == file && warning["reason"].as_str().unwrap().starts_with("MAP-172A")
            })
        };
        assert!(
            warned("intro/1.n3light") && warned(MOON),
            "{}",
            report["warnings"]
        );
    }

    /// MAP-172A (Q-2225): `front.login.scene` is the scene for ko1097 to ko1268 with the descriptor, and nothing for
    /// ko1298 and later or without the descriptor.
    #[test]
    fn map_172a_the_setting_is_the_older_clients() {
        for (version, has, set) in [
            (ClientVersion::Ko1097, true, true),
            (ClientVersion::Ko1264, true, true),
            (ClientVersion::Ko1268, true, true),
            (ClientVersion::Ko1268, false, false),
            (ClientVersion::Ko1298, true, false),
            (ClientVersion::Ko1453, true, false),
            (ClientVersion::Ko1534, true, false),
        ] {
            let mut values: Table = toml::from_str("[login]\n").unwrap();
            set_scene(&mut values, version, has).unwrap();
            assert_eq!(
                values["login"].get("scene").and_then(Value::as_str),
                set.then_some(NAME),
                "{version}"
            );
        }
    }

    /// Q-2237: with the scene, `Snd\bgm_login.MP3`, which MAP-202 otherwise leaves out, is converted, and the
    /// descriptor plays its row every 21.66 s.
    #[test]
    fn map_172a_q_2237_the_roar_is_converted_with_the_scene() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("client");
        client(&root);
        roar(&root, Some(MPEG1));
        let (scene, _, report) = convert(&root, &temp.path().join("out"));
        let sound = scene
            .get("sound")
            .and_then(toml::Value::as_table)
            .unwrap_or_else(|| panic!("{}", report["errors"]));
        assert_eq!(sound["sound"].as_integer(), Some(ROAR));
        assert_eq!(sound["restart_every"].as_float(), Some(RESTART_EVERY));
        let omitted = report["front_omitted"].as_array().cloned().unwrap_or_default();
        assert!(
            !omitted.iter().any(|file| file == "snd/bgm_login.mp3"),
            "{omitted:?}"
        );
        assert!(
            !report["errors"].to_string().contains("Q-2237"),
            "{}",
            report["errors"]
        );
    }

    /// Q-2237: a roar row left without its sound asset is an error, and the descriptor plays no sound.
    #[test]
    fn map_172a_q_2237_a_roar_row_without_its_asset_is_an_error() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("client");
        client(&root);
        roar(&root, None);
        let (scene, _, report) = convert(&root, &temp.path().join("out"));
        assert!(!scene.contains_key("sound"), "{scene}");
        let errors = report["errors"].as_array().cloned().unwrap_or_default();
        assert!(
            errors.iter().any(|error| error["file"] == "data/sound.tbl"
                && error["reason"]
                    .as_str()
                    .is_some_and(|reason| reason.contains("Q-2237"))),
            "{errors:?}"
        );
    }
}
