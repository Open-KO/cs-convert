//! KOP-030 and STR-026 font roles and their OFL assets.

use std::collections::BTreeMap;

use cs_formats::font::roles;
use cs_pack_core::{AssetKind, Role};
use serde::Serialize;

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
    writer::Package,
};

const LIBERATION: &str = "fonts/liberation-sans";
const HANGUL: &str = "fonts/nanum-gothic";

pub(crate) const LICENCE: &str = "OFL-1.1";
pub(crate) const GLOBS: &[&str] = &["fonts/liberation-sans/**", "fonts/nanum-gothic/**"];

macro_rules! source {
    ($family:literal, $file:literal) => {
        include_bytes!(concat!("../../profile-source/fonts/", $family, "/", $file))
    };
}

const FILES: &[(&str, &str, &[u8])] = &[
    (
        LIBERATION,
        "regular.ttf",
        source!("liberation-sans", "regular.ttf"),
    ),
    (LIBERATION, "bold.ttf", source!("liberation-sans", "bold.ttf")),
    (LIBERATION, "italic.ttf", source!("liberation-sans", "italic.ttf")),
    (
        LIBERATION,
        "bolditalic.ttf",
        source!("liberation-sans", "bolditalic.ttf"),
    ),
    (LIBERATION, "ofl.txt", source!("liberation-sans", "ofl.txt")),
    (HANGUL, "regular.ttf", source!("nanum-gothic", "regular.ttf")),
    (HANGUL, "bold.ttf", source!("nanum-gothic", "bold.ttf")),
    (HANGUL, "ofl.txt", source!("nanum-gothic", "ofl.txt")),
];

#[derive(Clone, Serialize)]
struct FontRole {
    regular: String,
    bold: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    italic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bold_italic: Option<String>,
    fallback: &'static [&'static str],
    size: u8,
    size_basis: &'static str,
    /// STR-026 (Q-1368): `size` advances a line by the pixel size P instead of the measured cell.
    line_feed: &'static str,
    shaping: &'static str,
    clip_to_cell: bool,
    mode: &'static str,
}

pub(crate) fn write(package: &mut Package, version: crate::version::ClientVersion) -> FormatResult<()> {
    let mut assets = Vec::new();
    for &(folder, file, bytes) in FILES {
        let kind = if file == "ofl.txt" {
            AssetKind::Raw
        } else {
            AssetKind::Font
        };
        assets.push(ValidatedAsset::new(Asset {
            id: format!("{folder}/{file}").parse()?,
            kind,
            role: Role::Client,
            bytes: bytes.to_vec(),
        })?);
    }
    // KOP-030 (Q-2287): the 1.264 and 1.298 programs ask for the point size as the em, and feed a line by the font's
    // own cell; shaping and the cell clip stay.
    let (size_basis, line_feed) = if crate::version::sizes_text_by_em(version) {
        ("em", "cell")
    } else {
        ("cell", "size")
    };
    let ui = FontRole {
        regular: format!("{LIBERATION}/regular.ttf"),
        bold: format!("{LIBERATION}/bold.ttf"),
        italic: Some(format!("{LIBERATION}/italic.ttf")),
        bold_italic: Some(format!("{LIBERATION}/bolditalic.ttf")),
        fallback: &["hangul"],
        size: 10,
        size_basis,
        line_feed,
        shaping: "plain",
        clip_to_cell: true,
        mode: "smooth",
    };
    let mut fonts = BTreeMap::new();
    for name in ["ui", "chat", "name_plate", "damage", "title", "balloon", "notice"] {
        fonts.insert(name, ui.clone());
    }
    fonts.insert(
        "ui_bold",
        FontRole {
            regular: ui.bold.clone(),
            italic: ui.bold_italic.clone(),
            ..ui.clone()
        },
    );
    fonts.insert(
        "banner",
        FontRole {
            regular: ui.bold.clone(),
            italic: ui.bold_italic.clone(),
            size: 33,
            size_basis: "em",
            // KOP-030 (Q-1368): only the cell roles take the pixel-size line feed; the event-notice role keeps the
            // older renderer's measured line.
            line_feed: "cell",
            ..ui.clone()
        },
    );
    fonts.insert(
        "hangul",
        FontRole {
            regular: format!("{HANGUL}/regular.ttf"),
            bold: format!("{HANGUL}/bold.ttf"),
            italic: None,
            bold_italic: None,
            fallback: &[],
            ..ui
        },
    );
    let asset = ValidatedAsset::toml(
        roles::ASSET_ID,
        AssetKind::Profile,
        Role::Client,
        &BTreeMap::from([("roles", fonts)]),
    )?;
    roles::read(&asset.asset().bytes)?;
    assets.push(asset);
    package.add(assets)
}

#[cfg(test)]
mod tests {
    use cs_formats::font::roles::{self, LineFeed};

    use super::*;

    // TST-044 (Q-1368): KOP-030's cell roles advance a line by the pixel size; the em-basis `banner` keeps the cell.
    #[test]
    fn kop_030_cell_roles_feed_lines_by_size_q_1368() {
        let mut package = Package::default();
        write(&mut package, crate::version::ClientVersion::Ko1534).unwrap();
        let asset = package.asset(&roles::ASSET_ID.parse().unwrap()).unwrap();
        let fonts = roles::read(&asset.bytes).unwrap();
        for name in [
            "ui",
            "ui_bold",
            "chat",
            "name_plate",
            "damage",
            "title",
            "balloon",
            "notice",
            "hangul",
        ] {
            let role = fonts.role(name).unwrap();
            assert!(role.size_basis.is_cell(), "{name}");
            assert_eq!(role.size_basis.line_feed(), LineFeed::Size, "{name}");
        }
        let banner = fonts.role("banner").unwrap();
        assert!(!banner.size_basis.is_cell());
        assert_eq!(banner.size_basis.line_feed(), LineFeed::Cell);
    }

    /// KOP-030 (Q-2287): for 1.264 and 1.298 the cell roles size their text by the em and feed a line by the font's
    /// cell, keeping plain shaping and the cell clip; `banner` is as for 1534, and only the size settings differ from
    /// 1534's roles. Read back through the font-role reader.
    #[test]
    fn kop_030_q_2287_older_clients_size_text_by_the_em() {
        use crate::version::ClientVersion;
        let roles_of = |version: ClientVersion| {
            let mut package = Package::default();
            write(&mut package, version).unwrap();
            let bytes = package
                .asset(&roles::ASSET_ID.parse().unwrap())
                .unwrap()
                .bytes
                .clone();
            (bytes.clone(), roles::read(&bytes).unwrap())
        };
        let (ours, own) = roles_of(ClientVersion::Ko1534);
        for version in [ClientVersion::Ko1264, ClientVersion::Ko1298] {
            let (bytes, fonts) = roles_of(version);
            assert_ne!(bytes, ours, "{version:?}");
            for name in [
                "ui",
                "ui_bold",
                "chat",
                "name_plate",
                "damage",
                "title",
                "balloon",
                "notice",
                "hangul",
            ] {
                let role = fonts.role(name).unwrap();
                assert!(!role.size_basis.is_cell(), "{version:?} {name}");
                assert_eq!(role.size_basis.line_feed(), LineFeed::Cell, "{version:?} {name}");
                assert_eq!(role.shaping, roles::Shaping::Plain, "{version:?} {name}");
                assert!(role.clip_to_cell, "{version:?} {name}");
                assert_eq!(role.size, own.role(name).unwrap().size, "{version:?} {name}");
            }
            let banner = fonts.role("banner").unwrap();
            assert!(!banner.size_basis.is_cell());
            assert_eq!(banner.size_basis.line_feed(), LineFeed::Cell);
            assert_eq!(banner.size, 33.0);
        }
        // 1534's roles are what they were: the cell basis with the pixel-size line feed.
        assert_eq!(
            String::from_utf8(ours)
                .unwrap()
                .matches("size_basis = \"cell\"")
                .count(),
            9
        );
    }

    /// KOP-030 and KOP-088 (STR-026): `ui` and the HUD roles `name_plate`, `balloon`, `notice` and `damage` take the
    /// Arial-metric OFL family's four faces, `smooth`, plain shaping and clipped cells, with the Korean family as
    /// fallback role `hangul`; `banner`, the event-notice face, is the same family bold at 33 pt on the em basis.
    /// Read back through the font-role reader; the package gives the font files `OFL-1.1`.
    #[test]
    fn kop_030_kop_088_faces_fallback_and_banner() {
        let mut package = Package::default();
        write(&mut package, crate::version::ClientVersion::Ko1534).unwrap();
        let asset = package.asset(&roles::ASSET_ID.parse().unwrap()).unwrap();
        let fonts = roles::read(&asset.bytes).unwrap();
        let face = |face: Option<&roles::Face>| face.map(|face| face.asset.clone());
        let ui = fonts.role("ui").unwrap();
        for name in ["ui", "name_plate", "balloon", "notice", "damage"] {
            let role = fonts.role(name).unwrap();
            assert_eq!(role.regular.asset, format!("{LIBERATION}/regular.ttf"), "{name}");
            assert_eq!(
                face(role.bold.as_ref()),
                Some(format!("{LIBERATION}/bold.ttf")),
                "{name}"
            );
            assert_eq!(
                face(role.italic.as_ref()),
                Some(format!("{LIBERATION}/italic.ttf")),
                "{name}"
            );
            assert_eq!(
                face(role.bold_italic.as_ref()),
                Some(format!("{LIBERATION}/bolditalic.ttf")),
                "{name}"
            );
            assert_eq!(role.fallback, ["hangul"], "{name}");
            assert_eq!(role.mode, roles::Mode::Smooth, "{name}");
            assert_eq!(role.shaping, roles::Shaping::Plain, "{name}");
            assert!(role.clip_to_cell, "{name}");
            assert_eq!(role.size, ui.size, "{name}");
        }
        let banner = fonts.role("banner").unwrap();
        assert_eq!(banner.regular.asset, format!("{LIBERATION}/bold.ttf"));
        assert_eq!(banner.size, 33.0);
        assert!(!banner.size_basis.is_cell());
        assert_eq!(banner.fallback, ["hangul"]);
        let hangul = fonts.role("hangul").unwrap();
        assert_eq!(hangul.regular.asset, format!("{HANGUL}/regular.ttf"));
        assert!(hangul.fallback.is_empty());
        for (folder, file, _) in FILES {
            assert!(
                package
                    .asset(&format!("{folder}/{file}").parse().unwrap())
                    .is_some()
            );
        }
        assert_eq!(LICENCE, "OFL-1.1");
        assert!(GLOBS.iter().all(|glob| glob.starts_with("fonts/")));
    }
}
