//! MAP-205 and T-KOP-04 checks against the full conversion.

use cs_formats::{
    character::{clips, descriptor},
    layout::{self, registry},
    strings,
};
use cs_profile::engine::front::{CameraPath, SCREENS_FILE};

use super::{ConversionReport, Package, Verification};
use crate::{plugin::FormatResult, profile::front::text_ids};

pub(super) fn check(package: &Package, report: &ConversionReport, result: &mut Verification) {
    result.record("MAP-205 camera paths", cameras(package));
    result.record("MAP-205 select clips", select_clips(package));
    result.record("MAP-205 layout bounds", layouts(package, report));
    result.record("MAP-205 creation rows", creation(package));
    result.record("MAP-205 front-end texts", texts(package, report));
    result.record("MAP-200 message box roles", message_box_roles(package));
    result.record("T-KOP-04 absent optional controls", controls(report));
}

fn message_box_roles(package: &Package) -> FormatResult<usize> {
    let screens: toml::Table = toml::from_slice(&package.read_id(SCREENS_FILE)?)?;
    let roles = screens
        .get("message_box")
        .and_then(toml::Value::as_table)
        .ok_or("message box roles missing")?;
    let windows = registry::read(&package.read_id(registry::ASSET_ID)?)?;
    let Some(registry::WindowLayout::Shared(id)) = windows
        .get("message_box")
        .and_then(|window| window.layout.as_ref())
    else {
        return Err("shared message box layout missing".into());
    };
    let layout = layout::read(&package.read_id(id)?)?;
    for (role, id) in [
        ("message", "Text_Message"),
        ("title", "Text_Title"),
        ("entry", "Edit_Common"),
        ("ok", "Btn_OK"),
        ("yes", "Btn_Yes"),
        ("no", "Btn_No"),
        ("cancel", "Btn_Cancel"),
    ] {
        if !roles.get(role).and_then(toml::Value::as_str).is_some_and(|path| {
            path.eq_ignore_ascii_case(id) && layout.root.find_path(path.split('/')).is_some()
        }) {
            return Err(format!("message box role {role} must resolve to {id}").into());
        }
    }
    Ok(7)
}

fn cameras(package: &Package) -> FormatResult<usize> {
    let close = |actual: [f32; 3], expected: [f32; 3]| {
        glam::Vec3::from_array(actual).distance(glam::Vec3::from_array(expected)) < 0.01
    };
    for (nation, eye, look) in [
        (
            "ka",
            [[186.16, 41.10, -6.79], [128.01, 0.53, -85.92]],
            [[112.94, 20.89, -194.53], [128.08, 4.09, -105.86]],
        ),
        (
            "el",
            [[283.36, 40.83, -190.23], [200.23, 0.86, -132.08]],
            [[95.62, 19.86, -117.00], [184.29, 2.31, -132.14]],
        ),
    ] {
        for (movement, len) in [
            ("lording", 180),
            ("center_left", 120),
            ("center_right", 120),
            ("left_center", 120),
            ("right_center", 120),
            ("left_right", 90),
            ("right_left", 90),
        ] {
            let id = format!("profile/front/camera/{nation}_{movement}.toml");
            let path = CameraPath::parse(&id, &package.read_id(&id)?)?;
            if (path.eye.len(), path.look_at.len(), path.keys_per_second) != (len, len, 30.0) {
                return Err(format!("{id}: key count or rate differs").into());
            }
            if movement == "lording" {
                for (track, expected) in [(&path.eye, eye), (&path.look_at, look)] {
                    if !close(track[0], expected[0]) || !close(track[len - 1], expected[1]) {
                        return Err(format!("{id}: opening endpoint differs").into());
                    }
                }
            }
        }
    }
    Ok(14)
}

fn select_clips(package: &Package) -> FormatResult<usize> {
    for (race, expected) in [
        ("el_ba", [(350., 390., 30.), (150., 450., 40.), (500., 572., 23.)]),
        ("el_rm", [(350., 390., 30.), (150., 450., 40.), (500., 572., 23.)]),
        ("el_rf", [(180., 220., 30.), (100., 300., 30.), (40., 78., 24.)]),
        ("ka_at", [(180., 220., 25.), (20., 300., 30.), (394., 466., 25.)]),
        ("ka_tu", [(180., 220., 25.), (20., 300., 30.), (394., 466., 25.)]),
        ("ka_wt", [(240., 280., 30.), (100., 320., 30.), (340., 416., 30.)]),
        ("ka_pu", [(220., 260., 30.), (100., 300., 30.), (40., 78., 24.)]),
    ] {
        let id = format!("chrselect/upc_{race}.cschr");
        let character = descriptor::parse(&package.read_id(&id)?)?;
        if !character.parts.is_empty() || !character.plugs.is_empty() {
            return Err(format!("{id}: select rig has parts or plugs").into());
        }
        for asset in [&character.skeleton, &character.timeline] {
            let asset: cs_pack_core::AssetId = asset.parse()?;
            if !super::read_file_exists(&package.0.join(asset.as_str())) {
                return Err(format!("{id}: missing {asset}").into());
            }
        }
        let clips = clips::parse(&package.read_id(&character.clips)?)?;
        if clips.clips().len() != expected.len() {
            return Err(format!("{id}: clip count differs").into());
        }
        for (index, expected) in expected.into_iter().enumerate() {
            let clip = clips
                .by_name(&format!("clip_{index}"))
                .ok_or("missing select clip")?;
            if (clip.start, clip.end, clip.rate) != expected {
                return Err(format!("{id}: clip {index} range or rate differs").into());
            }
        }
    }
    Ok(21)
}

fn layouts(package: &Package, report: &ConversionReport) -> FormatResult<usize> {
    let windows = registry::read(&package.read_id(registry::ASSET_ID)?)?;
    let mut checked = 0;
    for (window, size) in [
        ("splash", [1024, 768]),
        ("character_select", [1024, 113]),
        ("nation_confirm", [271, 105]),
        ("rename", [358, 227]),
        ("message_box", [327, 156]),
        ("loading_karus", [556, 768]),
        ("loading_elmorad", [556, 768]),
        ("loading_event", [1024, 512]),
        ("loading", [1024, 768]),
    ] {
        for nation in [1, 2] {
            let id = windows
                .get(window)
                .and_then(|window| window.layout.as_ref())
                .and_then(|layout| layout.for_nation(nation))
                .ok_or_else(|| format!("layout for {window} is missing"))?;
            let layout = layout::read(&package.read_id(id)?)?;
            let [left, top, right, bottom] = layout.root.rect.map(i64::from);
            // MAP-205 allows the reported authored common-loading bounds.
            if window == "loading"
                && layout.design_size == size
                && report
                    .warnings
                    .iter()
                    .any(|w| w.file == id && w.reason.starts_with("MAP-205:"))
            {
                continue;
            }
            if [right - left, bottom - top] != size.map(i64::from) {
                return Err(format!("{window}: root size differs").into());
            }
            checked += 1;
        }
    }
    Ok(checked)
}

#[derive(serde::Deserialize)]
struct Creation {
    row: Vec<CreationRow>,
}

#[derive(serde::Deserialize)]
struct CreationRow {
    id: u32,
    points: u32,
    base: [u32; 5],
}

fn creation(package: &Package) -> FormatResult<usize> {
    let creation: Creation = toml::from_slice(&package.read_id("tables/creation.toml")?)?;
    let [warrior, rogue, mage, priest] = [
        [65, 65, 60, 50, 50],
        [60, 60, 70, 50, 50],
        [50, 50, 70, 70, 50],
        [50, 60, 60, 70, 50],
    ];
    let expected = [
        (10101, warrior),
        (20102, rogue),
        (20104, priest),
        (30103, mage),
        (40103, mage),
        (40104, priest),
        (110201, warrior),
        (120201, warrior),
        (120202, rogue),
        (120203, mage),
        (120204, priest),
        (130201, warrior),
        (130202, rogue),
        (130203, mage),
        (130204, priest),
    ];
    if creation.row.len() != expected.len() {
        return Err("creation row count differs".into());
    }
    for (row, (id, base)) in creation.row.iter().zip(expected) {
        if (row.id, row.points, row.base) != (id, 10, base) {
            return Err(format!("creation row {id}: key, points or base stats differ").into());
        }
    }
    Ok(expected.len())
}

fn texts(package: &Package, report: &ConversionReport) -> FormatResult<usize> {
    let ko = strings::parse_source("en", "ko", &package.read_id("strings/en/ko.toml")?)?;
    let mut present = 0;
    for id in text_ids() {
        let key = format!("ko.text.{id}");
        let text = ko
            .entries
            .get(key.as_str())
            .ok_or_else(|| format!("{key} absent"))?;
        if id == 6956 {
            if !text.is_empty() {
                return Err(format!("{key} should be empty").into());
            }
        } else {
            present += 1;
        }
    }
    if !report
        .references
        .get("front.texts")
        .is_some_and(|counts| counts.resolved == present && counts.nulled == 1)
    {
        return Err("unexpected front-end text coverage in conversion report".into());
    }
    Ok(present)
}

fn controls(report: &ConversionReport) -> FormatResult<usize> {
    let controls: Vec<_> = report
        .warnings
        .iter()
        .map(|warning| &warning.reason)
        .filter(|reason| reason.starts_with("MAP-200:"))
        .collect();
    if controls.len() != 80
        || !controls
            .iter()
            .all(|path| path.contains("server_img_left_") || path.contains("server_img_right_"))
    {
        return Err("unexpected unresolved front-end control paths".into());
    }
    Ok(controls.len())
}
