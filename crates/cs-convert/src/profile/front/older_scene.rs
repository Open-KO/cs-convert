//! MAP-191A (Q-2260): the older select scenes. A client without zone rows 10000 and 10001 that ships
//! `ChrSelect\ka_chairs.n3shape` and `ChrSelect\el_chairs.n3shape` (1.264) gets scenes `ka` and `el` built from those
//! shapes, with the seats, spots, view and turns of the v1068 client's rules. Positions are in the stock frame and are
//! mirrored by MAP-010; headings convert by MAP-203.

use cs_pack_core::{AssetKind, Role};
use cs_profile::engine::front::SCENES_PREFIX;
use ko_formats::light::Light;
use toml::{Table, Value};

use super::scene::{Path, SceneLight, mirror, path_id, record_source, warn_absent};
use crate::{
    asset::{Target, ValidatedAsset},
    character::descriptor_asset,
    index::ClientIndex,
    plugin::FormatResult,
    report::Report,
    writer::Package,
};

/// A seat: its position, facing in degrees, the spot's position and the point it aims at.
type Seat = ([f32; 3], f32, [f32; 3], [f32; 3]);

/// One nation's scene: the view, the spot's cone values, the three seats and the turns to slots 1 and 2.
struct Nation {
    name: &'static str,
    eye: [f32; 3],
    look_at: [f32; 3],
    /// `outer`, `inner_max`, `open_rate`.
    spot: [f32; 3],
    slots: [Seat; 3],
    /// The turn to slot 1 and to slot 2, in radians.
    turns: [f32; 2],
}

const NATIONS: [Nation; 2] = [
    Nation {
        name: "ka",
        eye: [0.0, -0.2, 7.4],
        look_at: [0.0, -0.4, 0.0],
        spot: [0.6, 0.5, 0.02],
        slots: [
            ([0.0, -1.16, 2.72], 0.0, [0.0, 1.8, 7.4], [0.0, 0.0, 3.5]),
            ([1.86, -1.16, 2.1], 42.0, [5.87, 2.4, 4.73], [2.32, 0.0, 2.54]),
            ([-1.9, -1.16, 2.1], -42.0, [-5.87, 2.4, 4.73], [-2.32, 0.0, 2.54]),
        ],
        turns: [0.72, 0.70],
    },
    Nation {
        name: "el",
        eye: [0.0, -0.2, 7.0],
        look_at: [0.0, -0.4, 0.0],
        spot: [0.45, 0.38, 0.015],
        slots: [
            ([0.0, -1.20, 2.74], 0.0, [0.0, 1.8, 7.0], [0.0, -0.1, 3.0]),
            ([1.86, -1.20, 2.0], 42.0, [5.6, 2.4, 4.68], [2.2, -0.1, 2.36]),
            ([-1.9, -1.20, 2.0], -46.0, [-5.6, 2.4, 4.68], [-2.4, -0.1, 2.23]),
        ],
        turns: [0.74, 0.76],
    },
];

/// GST-080A (Q-2267): the sound row a turn plays as it starts.
const MOVE_SOUND: i64 = 2501;

/// The turns' camera paths: 60 keys a second, 0.02 rad a key (1.2 rad/s), the first key at the starting pose.
const KEYS_PER_SECOND: f32 = 60.0;
const STEP: f32 = 0.02;

/// The moves written (from, to, path name); the way back from a slot is the way there reversed.
const MOVES: [(usize, usize, &str); 4] = [
    (0, 1, "center_left"),
    (0, 2, "center_right"),
    (1, 0, "left_center"),
    (2, 0, "right_center"),
];

pub(super) fn shape_source(nation: &str) -> String {
    format!("chrselect/{nation}_chairs.n3shape")
}

/// Whether the client ships both nations' chair shapes.
pub(super) fn shipped(index: &ClientIndex) -> bool {
    NATIONS
        .iter()
        .all(|nation| index.lookup(&shape_source(nation.name)).is_some())
}

/// MAP-191A: the files the older scenes convert, when they are written: each chair shape and the meshes and textures
/// it names, as the client indexes them, the turn sound's file (Q-2267), and MAP-194A's rig files once the engine
/// declares their table. Empty for a client with the 1534 scenes' opening paths, without both shapes,
/// or whose pinned loader would refuse the scenes ([`supported`]).
pub(super) fn inputs(index: &ClientIndex) -> Vec<String> {
    use crate::plugin::Format;

    let opening = NATIONS.iter().any(|nation| {
        index
            .lookup(&format!("chrselect/data/{}_lording_camera.n3camera", nation.name))
            .is_some()
    });
    if opening || !shipped(index) || !supported().unwrap_or(false) {
        return Vec::new();
    }
    let mut files = if rigs_declared().unwrap_or(false) {
        rig_inputs(index)
    } else {
        Vec::new()
    };
    // Q-2267: the turn sound's file, named by its sound row.
    if let Ok(table) = index
        .open("data/sound.tbl")
        .and_then(ko_formats::audio::SoundTable::read)
        && let Some(row) = u32::try_from(MOVE_SOUND).ok().and_then(|id| table.rows.get(&id))
        && let Some(file) = index.lookup(&row.path)
    {
        files.push(file.key().to_owned());
    }
    for nation in &NATIONS {
        let source = shape_source(nation.name);
        let Some(file) = index.lookup(&source) else {
            continue;
        };
        files.push(file.key().to_owned());
        // A shape that does not read stays a root, and its conversion reports it.
        let Ok(parsed) = index
            .open(&source)
            .map_err(Into::into)
            .and_then(|input| crate::shape::ShapeFormat::default().read_named(&source, input))
        else {
            continue;
        };
        files.extend(
            parsed
                .references
                .iter()
                .filter_map(|reference| index.lookup(reference).map(|file| file.key().to_owned())),
        );
    }
    files
}

/// The eye keys of a turn from the view towards slot `slot` (1 or 2): the eye circles the look-at point's vertical
/// axis by the nation's angle, towards the slot's side, in the stock frame.
fn turn_keys(nation: &Nation, slot: usize) -> Vec<[f32; 3]> {
    let angle = nation.turns[slot - 1];
    let side = nation.slots[slot].0[0].signum();
    let count = (angle / STEP).round() as usize;
    let [dx, dy, dz] = std::array::from_fn(|axis| nation.eye[axis] - nation.look_at[axis]);
    (0..=count)
        .map(|key| {
            let phi = side * STEP * key as f32;
            let (sin, cos) = phi.sin_cos();
            [
                nation.look_at[0] + dx * cos + dz * sin,
                nation.look_at[1] + dy,
                nation.look_at[2] - dx * sin + dz * cos,
            ]
        })
        .collect()
}

/// The camera path of move `(from, to)`.
fn move_path(nation: &Nation, from: usize, to: usize) -> Path {
    let mut eye = turn_keys(nation, from.max(to));
    if to == 0 {
        eye.reverse();
    }
    Path {
        format: 1,
        keys_per_second: KEYS_PER_SECOND,
        eye: eye.into_iter().map(mirror).collect(),
        look_at: vec![mirror(nation.look_at)],
        up: [0.0, 1.0, 0.0],
    }
}

fn point(xyz: [f32; 3]) -> Value {
    Value::Array(
        xyz.into_iter()
            .map(|value| Value::Float(f64::from(value)))
            .collect(),
    )
}

fn less([x, y, z]: [f32; 3], [a, b, c]: [f32; 3]) -> [f32; 3] {
    [x - a, y - b, z - c]
}

/// The scene document of `nation` with the lights `lights`, its model the converted chair shape.
fn document(nation: &Nation, lights: Vec<Value>, move_sound: Option<i64>) -> FormatResult<Table> {
    let model = Target::Shape.asset_id(&shape_source(nation.name))?;
    let [outer, inner_max, open_rate] = nation.spot;
    let slots = nation
        .slots
        .iter()
        .enumerate()
        .map(|(index, &(position, facing, spot_from, spot_at))| {
            // MAP-203 (Q-1040): π − θ, since converted models face +Z.
            let heading = f64::from((180.0 - facing).rem_euclid(360.0).to_radians());
            Value::Table(Table::from_iter([
                ("index".to_owned(), Value::Integer(index as i64)),
                ("position".to_owned(), point(mirror(position))),
                ("heading".to_owned(), Value::Float(heading)),
                ("create_heading".to_owned(), Value::Float(heading)),
                ("spot_from".to_owned(), point(mirror(less(spot_from, position)))),
                ("spot_at".to_owned(), point(mirror(less(spot_at, position)))),
            ]))
        })
        .collect();
    let moves = MOVES
        .iter()
        .map(|&(from, to, name)| {
            Value::Table(Table::from_iter([
                ("from".to_owned(), Value::Integer(from as i64)),
                ("to".to_owned(), Value::Integer(to as i64)),
                ("path".to_owned(), Value::String(path_id(nation.name, name))),
            ]))
        })
        .collect();
    let scene = format!(
        "backdrop = 0xff000000\n\
         camera = {{ fov = 0.96, near = 0.1, far = 100.0 }}\n\
         fog = {{ colour = 0xffffffff, start = 10, end = 100 }}\n\
         environment_lights = false\n\
         start_region = [0.36, 0.44, 0.64, 0.86]\n\
         light_on = \"hover\"\n\
         slot_order = [1, 0, 2]\n\
         first_slot = 0\n\
         clips = {{ in_view = \"clip_0\", chosen = \"clip_1\", waiting = \"clip_2\" }}\n\
         chosen_blend = 0.6\n\
         fade_per_second = 0.17647\n\
         spot = {{ colour = 0xffffffff, range = 6, attenuation = [0.1, 0, 0], falloff = 20, outer = {outer}, \
         inner_max = {inner_max}, open_rate = {open_rate}, open_per = \"frame\" }}\n"
    );
    let mut scene: Table = toml::from_str(&scene)?;
    scene.insert(
        "objects".into(),
        Value::Array(vec![Value::Table(Table::from_iter([(
            "model".to_owned(),
            Value::String(model.to_string()),
        )]))]),
    );
    scene.insert(
        "view".into(),
        Value::Table(Table::from_iter([
            ("eye".to_owned(), point(mirror(nation.eye))),
            ("at".to_owned(), point(mirror(nation.look_at))),
        ])),
    );
    scene.insert("lights".into(), Value::Array(lights));
    // Q-2267: the turn sound, played as each move starts.
    if let Some(sound) = move_sound {
        scene.insert("move_sound".into(), Value::Integer(sound));
    }
    scene.insert("slots".into(), Value::Array(slots));
    scene.insert("moves".into(), Value::Array(moves));
    Ok(scene)
}

/// Each nation's scene (with `lights`) and its move paths, as profile files (id, document).
fn files(
    mut lights: impl FnMut(&Nation) -> FormatResult<Vec<Value>>,
    move_sound: Option<i64>,
) -> FormatResult<Vec<(String, Table)>> {
    let mut files = Vec::new();
    for nation in &NATIONS {
        files.push((
            format!("{SCENES_PREFIX}{}.toml", nation.name),
            document(nation, lights(nation)?, move_sound)?,
        ));
        for &(from, to, name) in &MOVES {
            files.push((
                path_id(nation.name, name),
                Value::try_from(move_path(nation, from, to))?
                    .as_table()
                    .cloned()
                    .ok_or("MAP-191A: a camera path is not a table")?,
            ));
        }
    }
    Ok(files)
}

/// Whether the pinned loader takes the older scenes: they use GST-080A's `objects`, GST-080B's `light_on` and a slot's
/// `spot_at`, which an engine before those rules refuses. Until it does, the scenes wait and are not written.
pub(super) fn supported() -> FormatResult<bool> {
    let manifest = format!(
        "name = 'older_scenes'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = []",
        cs_profile::PROFILE_API
    );
    let mut source = cs_profile::MemorySource::new().with(cs_profile::MANIFEST_ID, manifest.into_bytes());
    // The scenes wait for every key they may carry, the turn sound's included.
    for (id, doc) in files(|_| Ok(Vec::new()), Some(MOVE_SOUND))? {
        source = source.with(&id, toml::to_string(&doc)?.into_bytes());
    }
    Ok(cs_profile::Profile::load(
        &source,
        &cs_profile::engine::profile_schema()?,
        &cs_profile::engine::engine_tables()?,
    )
    .is_ok())
}

/// The older scenes and their move paths, with lights 0 and 1 of each nation by MAP-193 and none of KOP-076's
/// default lights. A chair shape the package lacks is an error.
pub(super) fn write(
    index: &ClientIndex,
    package: &Package,
    report: &mut Report,
    assets: &mut Vec<ValidatedAsset>,
) -> FormatResult<()> {
    for nation in &NATIONS {
        let model = Target::Shape.asset_id(&shape_source(nation.name))?;
        if package.asset(&model).is_none() {
            return Err(format!("MAP-191A: missing {model}").into());
        }
    }
    // Q-2267: the turn sound, when the sound table has its row and the row its file (the table names a row's asset
    // only when the package holds the file); else the key is left out.
    let rows = crate::profile::skill_tables::package_rows(package, "sound")?;
    let move_sound = rows
        .iter()
        .find(|row| row.get("id").and_then(Value::as_integer) == Some(MOVE_SOUND))
        .filter(|row| row.contains_key("asset"))
        .map(|_| MOVE_SOUND);
    if move_sound.is_none() {
        warn_absent(
            report,
            "data/sound.tbl",
            &format!(
                "MAP-191A (Q-2267): the turn sound (sound row {MOVE_SOUND}) or its file is absent; it is left out"
            ),
        );
    }
    let files = files(
        |nation| {
            let mut lights = Vec::new();
            for slot in 0..2 {
                let file = format!("chrselect/{}_light_{slot}.n3light", nation.name);
                let light = super::read_source(index, &file, Light::read)?;
                let enabled = light.enabled != 0;
                if enabled {
                    lights.push(Value::try_from(SceneLight::from(light))?);
                }
                record_source(report, &file, "n3light", enabled);
            }
            Ok(lights)
        },
        move_sound,
    )?;
    for (id, doc) in files {
        assets.push(ValidatedAsset::toml(&id, AssetKind::Profile, Role::Client, &doc)?);
    }
    Ok(())
}

/// MAP-194A (Q-2261): the older select rigs, one line per row of the table: race, class slot (1 warrior, 2 rogue,
/// 3 mage, 4 priest; `None` for every line of the race's nation), joints, animation and plugs, all under `ChrSelect\`.
type RigLine = (
    u32,
    Option<u32>,
    &'static str,
    &'static str,
    &'static [&'static str],
);

const RIGS: [RigLine; 14] = [
    (1, None, "upc_ka_at_wa", "upc_ka_at_wa", &["wea_ka_great_axe"]),
    (
        2,
        Some(2),
        "upc_ka_tu_rog",
        "upc_ka_at_wa",
        &["wea_ka_bow", "wea_ka_quiver"],
    ),
    (2, Some(4), "upc_ka_tu_pri", "upc_ka_at_wa", &["wea_ka_mace"]),
    (3, None, "upc_ka_wt_ma", "upc_ka_at_wa", &["wea_ka_staff"]),
    (4, None, "upc_el_rf_pri", "upc_el_rf_wa", &["wea_ka_mace"]),
    (11, None, "upc_el_ba_wa", "upc_el_ba_wa", &["wea_el_great_sword"]),
    (
        12,
        Some(1),
        "upc_el_rm_wa",
        "upc_el_rm_wa",
        &["wea_el_long_sword"],
    ),
    (
        12,
        Some(2),
        "upc_el_rm_rog",
        "upc_el_rm_rog",
        &["upc_el_rm_rog_bow", "wea_el_quiver"],
    ),
    (12, Some(3), "upc_el_rm_ma", "upc_el_rm_rog", &["upc_el_rm_wiz"]),
    (12, Some(4), "upc_el_rm_pri", "upc_el_rm_rog", &["wea_el_wand"]),
    (
        13,
        Some(1),
        "upc_el_rf_wa",
        "upc_el_rf_wa",
        &["wea_el_long_sword_left"],
    ),
    (
        13,
        Some(2),
        "upc_el_rf_rog",
        "upc_el_rf_wa",
        &["wea_el_rf_rog_bow", "wea_el_quiver"],
    ),
    (13, Some(3), "upc_el_rf_wiz", "upc_el_rf_wa", &["upc_el_rf_wiz"]),
    (13, Some(4), "upc_el_rf_pri", "upc_el_rf_wa", &["wea_el_wand"]),
];

/// A pair of joints and animation (source names), one character descriptor.
type RigPair = (&'static str, &'static str);

/// The table the older rigs are written to (GST-091A).
const RIGS_TABLE: &str = "select_rigs";

fn rig_file(name: &str, extension: &str) -> String {
    format!("chrselect/{name}.{extension}")
}

/// The source files of a rig line: its joints, its animation and its plugs.
fn line_files(&(_, _, joints, animation, plugs): &RigLine) -> Vec<String> {
    [rig_file(joints, "n3joint"), rig_file(animation, "n3anim")]
        .into_iter()
        .chain(plugs.iter().map(|plug| rig_file(plug, "n3cplug")))
        .collect()
}

/// Whether the pinned engine declares GST-091A's `select_rigs` table.
pub(super) fn rigs_declared() -> FormatResult<bool> {
    Ok(cs_profile::engine::engine_tables()?.get(RIGS_TABLE).is_some())
}

/// One `select_rigs` row.
#[derive(Debug, PartialEq, serde::Serialize)]
struct RigRow {
    id: u32,
    race: u32,
    line: u32,
    character: String,
    plugs: Vec<String>,
}

/// The rows the lines give, and each (joints, animation) pair a row uses. "Every" writes a row for each base class
/// line of the race's nation (classes 101 to 104, or 201 to 204). A line one of whose files `has` lacks is reported
/// once in `missing` and left out.
fn rig_rows(
    has: impl Fn(&str) -> bool,
    missing: &mut Vec<String>,
) -> FormatResult<(Vec<RigRow>, Vec<RigPair>)> {
    let mut rows = Vec::new();
    let mut pairs = Vec::new();
    for line in &RIGS {
        let &(race, slot, joints, animation, plugs) = line;
        let absent: Vec<_> = line_files(line).into_iter().filter(|file| !has(file)).collect();
        if !absent.is_empty() {
            missing.extend(absent);
            continue;
        }
        if !pairs.contains(&(joints, animation)) {
            pairs.push((joints, animation));
        }
        let nation = if race < 10 { 100 } else { 200 };
        let character = Target::Character
            .asset_id(&rig_file(joints, "n3joint"))?
            .to_string();
        let plugs = plugs
            .iter()
            .map(|plug| Ok(Target::Plug.asset_id(&rig_file(plug, "n3cplug"))?.to_string()))
            .collect::<FormatResult<Vec<_>>>()?;
        for slot in slot.map_or(1..=4, |slot| slot..=slot) {
            rows.push(RigRow {
                id: rows.len() as u32 + 1,
                race,
                line: nation + slot,
                character: character.clone(),
                plugs: plugs.clone(),
            });
        }
    }
    missing.sort();
    missing.dedup();
    Ok((rows, pairs))
}

/// MAP-194A: the older rigs' files, when they are written: those the client has of every line, and the mesh and
/// texture each plug names, which the front end would otherwise leave out with the rest of the select folder.
fn rig_inputs(index: &ClientIndex) -> Vec<String> {
    use crate::plugin::Format;

    let mut files: Vec<String> = RIGS
        .iter()
        .flat_map(line_files)
        .filter_map(|file| index.lookup(&file).map(|file| file.key().to_owned()))
        .collect();
    let plugs: Vec<_> = files
        .iter()
        .filter(|key| key.ends_with(".n3cplug"))
        .cloned()
        .collect();
    for plug in plugs {
        // A plug that does not read stays a root, and its conversion reports it.
        let Ok(parsed) = index
            .open(&plug)
            .map_err(Into::into)
            .and_then(|input| crate::plug::PlugFormat.read_named(&plug, input))
        else {
            continue;
        };
        files.extend(
            parsed
                .references
                .iter()
                .filter_map(|reference| index.lookup(reference).map(|file| file.key().to_owned())),
        );
    }
    files.sort();
    files.dedup();
    files
}

/// MAP-194A (Q-2261): beside the older scenes, `select_rigs` and a character descriptor for each pair of joints and
/// animation (each file holds exactly three clips, named by index, MAP-194). A listed file the client lacks is
/// reported once and its line left out. Until the pinned engine declares the table, the rigs wait and are not written.
pub(super) fn write_rigs(
    index: &ClientIndex,
    package: &Package,
    report: &mut Report,
    assets: &mut Vec<ValidatedAsset>,
) -> FormatResult<()> {
    if !rigs_declared()? {
        warn_absent(
            report,
            "chrselect",
            "MAP-194A (Q-2261): no select rigs: the older rigs wait for an engine that declares `select_rigs`",
        );
        if let Some(versions) = report.versions.as_mut() {
            versions
                .select_rigs_absent
                .extend(RIGS.iter().map(|&(_, _, joints, _, _)| joints.to_owned()));
        }
        return Ok(());
    }
    let mut missing = Vec::new();
    let (rows, pairs) = rig_rows(|file| index.lookup(file).is_some(), &mut missing)?;
    for file in &missing {
        warn_absent(
            report,
            file,
            "MAP-194A (Q-2261): a select rig file is missing; its line is left out",
        );
    }
    for (joints, animation) in pairs {
        let joint = rig_file(joints, "n3joint");
        let skeleton = Target::Skeleton.asset_id(&joint)?;
        let timeline = Target::Timeline.asset_id(&joint)?;
        let clip_id = Target::Clips.asset_id(&rig_file(animation, "n3anim"))?;
        let clip_asset = package
            .asset(&clip_id)
            .ok_or_else(|| format!("MAP-194A: missing {clip_id}"))?;
        if cs_formats::character::clips::parse(&clip_asset.bytes)?
            .clips()
            .len()
            != 3
        {
            return Err(format!("MAP-194A: {clip_id} must hold exactly three clips").into());
        }
        for id in [&skeleton, &timeline] {
            if package.asset(id).is_none() {
                return Err(format!("MAP-194A: missing {id}").into());
            }
        }
        let character = cs_formats::character::descriptor::Character::new(
            skeleton.to_string(),
            timeline.to_string(),
            clip_id.to_string(),
        );
        assets.push(ValidatedAsset::new(descriptor_asset(
            Target::Character.asset_id(&joint)?,
            &character,
        ))?);
    }
    #[derive(serde::Serialize)]
    struct Rows {
        row: Vec<RigRow>,
    }
    assets.push(ValidatedAsset::toml(
        &format!("tables/{RIGS_TABLE}.toml"),
        AssetKind::Table,
        Role::Client,
        &Rows { row: rows },
    )?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MAP-191A (Q-2260): a turn starts at the view, steps 0.02 rad a key about the look-at point's vertical axis
    /// towards the slot's side, ends at the table's angle, and comes back by the same keys reversed; everything is
    /// mirrored into the engine frame, and the look-at point stays put.
    #[test]
    fn map_191a_q_2260_turns_circle_the_look_at_point_towards_the_slot() {
        let ka = &NATIONS[0];
        let there = move_path(ka, 0, 1);
        assert_eq!(there.keys_per_second, 60.0);
        assert_eq!(there.eye.len(), 37);
        assert_eq!(there.look_at, [[0.0, -0.4, 0.0]]);
        assert_eq!(there.eye[0], mirror(ka.eye));
        let radius = |[x, _, z]: [f32; 3]| x.hypot(z);
        let last = there.eye[36];
        assert!((radius(last) - 7.4).abs() < 1e-4);
        // Slot 1 is on the stock +x side; the mirrored z keeps the eye in front of the seats.
        assert!((last[0] - 7.4 * 0.72_f32.sin()).abs() < 1e-4);
        assert!((last[2] + 7.4 * 0.72_f32.cos()).abs() < 1e-4);
        assert_eq!(last[1], -0.2);
        let back = move_path(ka, 1, 0);
        assert_eq!(back.eye, there.eye.iter().rev().copied().collect::<Vec<_>>());
        let right = move_path(ka, 0, 2);
        assert_eq!(right.eye.len(), 36);
        assert!(right.eye[35][0] < 0.0);
        let el = &NATIONS[1];
        assert_eq!(move_path(el, 0, 1).eye.len(), 38);
        assert_eq!(move_path(el, 0, 2).eye.len(), 39);
    }

    /// MAP-191A (Q-2260): the scene document: no zone, a black backdrop, the chair shape as its one object, the view,
    /// the stock camera without fog, the hover light, the 1.264 clip order and fade, each nation's spot cone, and the
    /// seats' mirrored positions, MAP-203 headings and spot points relative to the seat.
    #[test]
    fn map_191a_q_2260_the_scene_document() {
        let el = &NATIONS[1];
        let scene = document(el, Vec::new(), Some(MOVE_SOUND)).unwrap();
        assert_eq!(scene["move_sound"].as_integer(), Some(2501));
        assert!(!document(el, Vec::new(), None).unwrap().contains_key("move_sound"));
        // Q-2277: white fog from 10 to 100.
        assert_eq!(scene["fog"]["colour"].as_integer(), Some(0xffff_ffff));
        assert_eq!(scene["fog"]["start"].as_integer(), Some(10));
        assert_eq!(scene["fog"]["end"].as_integer(), Some(100));
        for key in ["zone", "shadow", "opening"] {
            assert!(!scene.contains_key(key), "{key}");
        }
        assert_eq!(scene["backdrop"].as_integer(), Some(0xff00_0000));
        assert_eq!(
            scene["objects"][0]["model"].as_str(),
            Some(
                Target::Shape
                    .asset_id("chrselect/el_chairs.n3shape")
                    .unwrap()
                    .to_string()
                    .as_str()
            )
        );
        assert_eq!(scene["camera"]["far"].as_float(), Some(100.0));
        assert_eq!(scene["light_on"].as_str(), Some("hover"));
        assert_eq!(scene["clips"]["in_view"].as_str(), Some("clip_0"));
        assert_eq!(scene["clips"]["chosen"].as_str(), Some("clip_1"));
        assert_eq!(scene["clips"]["waiting"].as_str(), Some("clip_2"));
        assert_eq!(scene["fade_per_second"].as_float(), Some(0.17647));
        assert_eq!(scene["spot"]["outer"].as_float(), Some(0.45));
        assert_eq!(scene["spot"]["open_rate"].as_float(), Some(0.015));
        let floats = |value: &Value| -> Vec<f32> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_float().unwrap() as f32)
                .collect()
        };
        assert_eq!(floats(&scene["view"]["eye"]), [0.0, -0.2, -7.0]);
        let slot = &scene["slots"][2];
        assert_eq!(floats(&slot["position"]), [-1.9, -1.2, -2.0]);
        // −46° faces 226°, π − θ.
        assert!((slot["heading"].as_float().unwrap() - 226_f64.to_radians()).abs() < 1e-6);
        let close =
            |left: Vec<f32>, right: [f32; 3]| left.iter().zip(right).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(close(floats(&slot["spot_from"]), [-3.7, 3.6, -2.68]));
        assert!(close(floats(&slot["spot_at"]), [-0.5, 1.1, -0.23]));
        let moves: Vec<_> = scene["moves"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["from"].as_integer().unwrap(), row["to"].as_integer().unwrap()))
            .collect();
        assert_eq!(moves, [(0, 1), (0, 2), (1, 0), (2, 0)]);
    }

    /// MAP-191A: the scenes wait only for the keys GST-080A, GST-080B and the slots' `spot_at` add: without those three
    /// keys the same documents and paths load through the pinned loader. With an engine that declares them,
    /// `supported` says so.
    #[test]
    fn map_191a_q_2260_the_scenes_wait_only_for_the_new_keys() {
        let files = files(|_| Ok(Vec::new()), Some(MOVE_SOUND)).unwrap();
        let written: Vec<_> = files
            .iter()
            .map(|(id, doc)| {
                let mut doc = doc.clone();
                doc.remove("objects");
                doc.remove("light_on");
                doc.remove("move_sound");
                if let Some(Value::Array(slots)) = doc.get_mut("slots") {
                    for slot in slots.iter_mut().filter_map(Value::as_table_mut) {
                        slot.remove("spot_at");
                    }
                }
                (id.clone(), toml::to_string(&doc).unwrap().into_bytes())
            })
            .collect();
        let profile = crate::profile::load_written(&[], &written);
        assert!(
            profile
                .structured_file(&format!("{SCENES_PREFIX}ka.toml"))
                .is_some()
        );
        // The pinned engine (65322284) declares the three keys, so it takes the scenes, the keys included.
        assert!(supported().unwrap());
        let whole: Vec<_> = files
            .iter()
            .map(|(id, doc)| (id.clone(), toml::to_string(doc).unwrap().into_bytes()))
            .collect();
        let profile = crate::profile::load_written(&[], &whole);
        assert!(
            profile
                .structured_file(&format!("{SCENES_PREFIX}ka.toml"))
                .is_some()
        );
    }

    /// MAP-194A (Q-2261): a rig plug's mesh and texture are inputs with the plug, so the plug converts and the row
    /// that names it resolves.
    #[test]
    fn map_194a_q_2261_a_rig_plug_brings_its_mesh_and_texture() {
        use crate::test_support::{Client, character_fixture as fixture};

        let client = Client::new();
        client
            .file(
                "ChrSelect/wea_ka_great_axe.n3cplug",
                fixture::plug("ChrSelect\\wea_ka_great_axe.n3pmesh", true),
            )
            .file("ChrSelect/wea_ka_great_axe.n3pmesh", fixture::progressive())
            .file("Demo/Base.DXT", fixture::dxt());
        let inputs = rig_inputs(&client.index());
        assert!(
            inputs.contains(&"chrselect/wea_ka_great_axe.n3cplug".to_owned()),
            "{inputs:?}"
        );
        assert!(
            inputs.contains(&"chrselect/wea_ka_great_axe.n3pmesh".to_owned()),
            "{inputs:?}"
        );
        assert!(inputs.contains(&"demo/base.dxt".to_owned()), "{inputs:?}");
    }

    /// MAP-194A (Q-2261): the 14 lines give 26 rows: an "every" line one row per base class line of the race's nation,
    /// the others their own line; each row names its joints' descriptor and its plugs, and a shared pair of joints and
    /// animation (race 4's and race 13's priest) is one descriptor. A line with a missing file is reported and left out.
    #[test]
    fn map_194a_q_2261_select_rig_rows() {
        let mut missing = Vec::new();
        let (rows, pairs) = rig_rows(|_| true, &mut missing).unwrap();
        assert!(missing.is_empty());
        assert_eq!(rows.len(), 26);
        assert_eq!(pairs.len(), 13);
        let lines = |race| {
            rows.iter()
                .filter(|row| row.race == race)
                .map(|row| row.line)
                .collect::<Vec<_>>()
        };
        assert_eq!(lines(1), [101, 102, 103, 104]);
        assert_eq!(lines(2), [102, 104]);
        assert_eq!(lines(4), [101, 102, 103, 104]);
        assert_eq!(lines(13), [201, 202, 203, 204]);
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            (1..=26).collect::<Vec<_>>()
        );
        let rogue = rows.iter().find(|row| row.race == 12 && row.line == 202).unwrap();
        assert_eq!(
            rogue.character,
            Target::Character
                .asset_id("chrselect/upc_el_rm_rog.n3joint")
                .unwrap()
                .to_string()
        );
        assert_eq!(
            rogue.plugs,
            ["upc_el_rm_rog_bow", "wea_el_quiver"].map(|plug| Target::Plug
                .asset_id(&rig_file(plug, "n3cplug"))
                .unwrap()
                .to_string())
        );
        let priest = |race| {
            rows.iter()
                .find(|row| row.race == race && row.line % 100 == 4)
                .unwrap()
        };
        assert_eq!(priest(4).character, priest(13).character);

        let (rows, _) = rig_rows(|file| file != "chrselect/wea_el_quiver.n3cplug", &mut missing).unwrap();
        assert_eq!(missing, ["chrselect/wea_el_quiver.n3cplug"]);
        assert_eq!(rows.len(), 24);
        assert!(
            !rows
                .iter()
                .any(|row| matches!((row.race, row.line), (12 | 13, 202)))
        );
        // The pinned engine (65322284) declares `select_rigs`.
        assert!(rigs_declared().unwrap());
    }
}
