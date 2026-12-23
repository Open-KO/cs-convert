//! MAP-129 and KOP-345 cursor textures and profile.

use std::collections::BTreeMap;

use cs_formats::texture::{
    self, AlphaHint, ColorSpace, Metadata, Payload, PixelFormat, Supercompression, TextureInfo, TextureShape,
    WriteTexture,
};
use cs_pack_core::{AssetKind, Role};
use cs_profile::engine::ui::CURSORS_FILE;
use ko_formats::cursors::{Image, SIDE};
use serde::Serialize;

use crate::{
    asset::{Asset, ValidatedAsset},
    index::{CURSOR_PROGRAM, ClientIndex},
    plugin::FormatResult,
    report::{ErrorStage, Report},
    writer::Package,
};

const KIND: &str = "cursor_resources";
pub(crate) const MISSING_PROGRAM: &str = "MAP-129: stock cursor program missing";

/// MAP-129 (Q-2058): the stock texture-mode cursors that stand in when the program's cursor resources can't be read:
/// the program group each takes the place of, its client file and the hot spot of that group in the stock program.
const TEXTURE_CURSORS: [(u16, &str, [u16; 2]); 7] = [
    (4, "ui/cursorka01.dxt", [0, 0]),
    (5, "ui/cursorel01.dxt", [0, 0]),
    (2, "ui/cursorka02.dxt", [0, 0]),
    (3, "ui/cursorel02.dxt", [0, 0]),
    (1, "ui/cursorattack.dxt", [3, 6]),
    (7, "ui/cursorrepair01.dxt", [6, 17]),
    (6, "ui/cursorrepair02.dxt", [7, 25]),
];

#[derive(Serialize)]
struct CursorMap {
    shared: BTreeMap<&'static str, Entry>,
    nations: BTreeMap<&'static str, BTreeMap<&'static str, Entry>>,
}

#[derive(Serialize)]
struct Entry {
    shape: &'static str,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    image: Option<CursorImage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    frames: Vec<Frame>,
}

#[derive(Clone, Serialize)]
struct CursorImage {
    image: String,
    hotspot: [u16; 2],
}

#[derive(Serialize)]
struct Frame {
    #[serde(flatten)]
    image: CursorImage,
    time: f64,
}

pub(crate) fn write(index: &ClientIndex, report: &mut Report, package: &mut Package) -> FormatResult<()> {
    report.kinds.entry(KIND).or_default().found += 1;
    let mut images = BTreeMap::new();
    let mut assets = Vec::new();
    let failure = match index.read_program_cursors() {
        Ok(groups) => {
            let mut failures = Vec::new();
            for (group, image) in groups {
                match image {
                    Ok(image) => {
                        let id = format!("program/cursors/{group}.ktx2");
                        assets.push(texture_asset(&id, &image)?);
                        images.insert(
                            group,
                            CursorImage {
                                image: id,
                                hotspot: image.hotspot,
                            },
                        );
                    }
                    Err(error) => failures.push(format!("group {group}: {error}")),
                }
            }
            (!failures.is_empty()).then(|| format!("MAP-129: {}", failures.join(", ")))
        }
        Err(_) if index.lookup(CURSOR_PROGRAM).is_none() => Some(MISSING_PROGRAM.into()),
        Err(error) => Some(format!("MAP-129: {error}")),
    };
    // MAP-129 (Q-2058, Q-2151): when none of the program's cursors could be read, the client's texture cursors,
    // converted as its other UI textures (they are texture roots then, `stand_in_roots`), stand in for them with the
    // hot spots of the groups they replace, for a client of any version (1.506, fingerprinted as 1534, declares its
    // cursors past its program's file data).
    let mut stand_ins = 0;
    if failure.is_some() && images.is_empty() && index.lookup(CURSOR_PROGRAM).is_some() {
        for (group, file, hotspot) in TEXTURE_CURSORS {
            if index.lookup(file).is_some() {
                let image = crate::asset::with_extension(file, "ktx2")?.to_string();
                images.insert(group, CursorImage { image, hotspot });
                stand_ins += 1;
            }
        }
    }
    // CONV-062: the program of a client of another version may keep its cursors otherwise than the 1534 program
    // (MAP-129 is written for it): the cursors are absent, with a warning, and the cursor map names none. A 1534
    // client's unreadable cursors stay an error unless the texture cursors stand in for them.
    if let Some(failure) = &failure
        && (index.version() != crate::version::ClientVersion::Ko1534 || stand_ins > 0)
        && index.lookup(CURSOR_PROGRAM).is_some()
    {
        let version = index.version();
        let reason = if stand_ins == 0 {
            format!("{failure}; the {version} client's cursors are not converted (CONV-062)")
        } else {
            format!(
                "{failure}; the {version} client's {stand_ins} texture cursors stand in for them (Q-2058)"
            )
        };
        report.warnings.insert(crate::report::Warning {
            file: CURSOR_PROGRAM.to_owned(),
            class: crate::report::WarningClass::Absent,
            reason,
        });
    } else if let Some(failure) = failure {
        report.fail(KIND, CURSOR_PROGRAM, ErrorStage::Read, failure);
        if report.options.strict {
            report.stopped_early = true;
            return Ok(());
        }
    } else {
        report.kinds.entry(KIND).or_default().converted += 1;
    }
    assets.push(ValidatedAsset::toml(
        CURSORS_FILE,
        AssetKind::Profile,
        Role::Client,
        &cursor_map(&images),
    )?);
    package.add(assets)
}

/// MAP-129 (Q-2058, CONV-012): the client's texture cursors that stand in for its program's, as texture roots, so that a
/// conversion that reads only what roots reach (no `--all`) still converts the textures the cursor map names. None
/// when the program's cursors can be read in part or the program is absent, as [`write`] decides.
pub(crate) fn stand_in_roots(index: &ClientIndex) -> Vec<String> {
    if index.lookup(CURSOR_PROGRAM).is_none() {
        return Vec::new();
    }
    let unreadable = match index.read_program_cursors() {
        Ok(groups) => groups.iter().all(|(_, image)| image.is_err()),
        Err(_) => true,
    };
    if !unreadable {
        return Vec::new();
    }
    TEXTURE_CURSORS
        .iter()
        .filter_map(|(_, file, _)| index.lookup(file))
        .filter(|file| file.class() == crate::index::FileClass::Data)
        .map(|file| file.key().to_owned())
        .collect()
}

pub(crate) fn verify_missing_program(package: &std::path::Path, bytes: &[u8]) -> FormatResult<usize> {
    let actual: toml::Value = toml::from_slice(bytes)?;
    let expected = toml::Value::try_from(cursor_map(&BTreeMap::new()))?;
    if actual != expected || package.join("program/cursors").try_exists()? {
        return Err("cursor map or textures differ from the MAP-129 missing-program fallback".into());
    }
    Ok(1)
}

fn cursor_map(images: &BTreeMap<u16, CursorImage>) -> CursorMap {
    let entries = |pairs: &[(&'static str, u16)]| -> BTreeMap<_, _> {
        pairs
            .iter()
            .map(|&(state, group)| {
                (
                    state,
                    Entry {
                        shape: "default",
                        image: images.get(&group).cloned(),
                        frames: Vec::new(),
                    },
                )
            })
            .collect()
    };
    let mut shared = entries(&[
        ("normal", 4),
        ("click", 2),
        ("attack", 1),
        ("repair", 7),
        ("repairing", 6),
        ("skill_target", 122),
    ]);
    let frames = [(123, 0.05), (124, 0.05), (122, 0.033)].map(|(group, time)| {
        Some(Frame {
            image: images.get(&group)?.clone(),
            time,
        })
    });
    if let [Some(first), Some(second), Some(last)] = frames {
        shared.insert(
            "skill_picked",
            Entry {
                shape: "default",
                image: None,
                frames: vec![first, second, last],
            },
        );
    }
    CursorMap {
        shared,
        nations: BTreeMap::from([("2", entries(&[("normal", 5), ("click", 3)]))]),
    }
}

fn texture_asset(id: &str, image: &Image) -> FormatResult<ValidatedAsset> {
    let bytes = texture::write(&WriteTexture {
        info: TextureInfo {
            width: SIDE as u32,
            height: SIDE as u32,
            shape: TextureShape::D2,
            payload: Payload::Native(PixelFormat::Rgba8),
            color_space: ColorSpace::Srgb,
            color_primaries: 1,
            premultiplied_alpha: false,
            metadata: Metadata {
                alpha: Some(AlphaHint::Mask),
                orientation: Some("rd"),
                ..Metadata::default()
            },
        },
        supercompression: Supercompression::None,
        levels: &[&image.rgba],
        global_data: &[],
    })?;
    ValidatedAsset::new(Asset {
        id: id.parse()?,
        kind: AssetKind::Texture,
        role: Role::Client,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_formats::cursor::CursorState;
    use cs_profile::engine::cursors::{CursorEntry, CursorMap as EngineCursorMap};

    /// MAP-129 (Q-2151): a client fingerprinted as 1534 whose program's cursor resources can't be read takes the same
    /// texture-cursor fallback, with a warning; without the textures it stays an error.
    #[test]
    fn map_129_a_1534_client_takes_the_texture_cursor_fallback_q_2151() {
        for with_textures in [true, false] {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join(CURSOR_PROGRAM), b"MZ not a readable program").unwrap();
            if with_textures {
                std::fs::create_dir(root.path().join("UI")).unwrap();
                for (_, file, _) in TEXTURE_CURSORS {
                    let name = file.strip_prefix("ui/").unwrap().replace("cursor", "Cursor");
                    std::fs::write(root.path().join("UI").join(name), b"texture").unwrap();
                }
            }
            let mut index = ClientIndex::build(root.path()).unwrap();
            index.set_version(crate::version::ClientVersion::Ko1534);
            let mut report = Report::new(Default::default(), index.counts(), Default::default());
            let mut package = Package::default();
            write(&index, &mut report, &mut package).unwrap();
            let warned = report.warnings.iter().any(|warning| {
                warning.file == CURSOR_PROGRAM
                    && warning
                        .reason
                        .contains("the ko1534 client's 7 texture cursors stand in for them (Q-2058)")
            });
            assert_eq!(warned, with_textures);
            assert_eq!(report.errors.is_empty(), with_textures, "{:?}", report.errors);
        }
    }

    /// MAP-129 (Q-2058): a ko1298 client whose program's cursor resources can't be read uses its texture cursors in
    /// their place, with the hot spots of the groups they replace, under one warning; the engine's cursor map reads
    /// the result. Without the textures the states keep the default shape.
    /// MAP-129 (Q-2058) with CONV-066: a scoped run that writes the front end (the Character tab's dressing, not its
    /// items' own files) converts the texture cursors that stand in for an unreadable cursor program, since its cursor
    /// map names them and the scope's entries replace the roots. A 1.298 look failed to export without it.
    #[test]
    fn map_129_a_scoped_run_converts_the_stand_in_cursors() {
        use crate::test_support::{character_fixture, front_fixture};
        let temp = tempfile::tempdir().unwrap();
        let client = temp.path().join("client");
        front_fixture::write(&client);
        crate::test_support::write_program(&client);
        for (_, file, _) in TEXTURE_CURSORS {
            let name = file.strip_prefix("ui/").unwrap().replace("cursor", "Cursor");
            character_fixture::write(&client, &format!("UI/{name}"), character_fixture::dxt());
        }
        let registry = crate::stock_registry().unwrap();
        let out = temp.path().join("dressing");
        let scope = crate::pipeline::Scope {
            // As the Character tab's character data run (`studio::character::data`): its looks table, the text and
            // effect tables as context, and the front end's own inputs, so the run writes the front end (Q-1859).
            entries: ["data/upc_defaultlooks.tbl".to_owned()].into(),
            context: vec!["strings", crate::effects_table::KIND],
            files_only: false,
            front: true,
            ..Default::default()
        };
        let args = ["cs-convert", "convert", "--client"]
            .map(std::ffi::OsString::from)
            .into_iter()
            .chain([
                client.into_os_string(),
                "--out".into(),
                out.clone().into_os_string(),
            ]);
        crate::cli::convert_scoped(&registry, args, Some(scope), Default::default()).unwrap();
        let package = out.join(crate::writer::PACKAGE_NAME);
        let report = std::fs::read_to_string(out.join("report.json")).unwrap();
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        let cursors = std::fs::read_to_string(package.join(CURSORS_FILE)).unwrap_or_else(|_| {
            panic!(
                "no cursor map: errors {} front_omitted {}",
                report["errors"], report["front_omitted"]
            )
        });
        assert!(cursors.contains("ui/cursorka01.ktx2"), "{cursors}");
        for (_, file, _) in TEXTURE_CURSORS {
            let id = crate::asset::with_extension(file, "ktx2").unwrap().to_string();
            assert!(package.join(&id).is_file(), "{id}");
        }
    }

    /// MAP-129 (Q-2058, CONV-012): when the texture cursors stand in for an unreadable cursor program, they are
    /// texture roots, so a conversion without `--all` still converts what the cursor map names; with no program,
    /// nothing is added. The texture format's roots are these.
    #[test]
    fn map_129_stand_in_cursors_are_texture_roots() {
        use crate::plugin::Format;
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("UI")).unwrap();
        for (_, file, _) in TEXTURE_CURSORS {
            let name = file.strip_prefix("ui/").unwrap().replace("cursor", "Cursor");
            std::fs::write(root.path().join("UI").join(name), b"texture").unwrap();
        }
        let index = ClientIndex::build(root.path()).unwrap();
        assert!(stand_in_roots(&index).is_empty(), "no program: nothing stands in");

        std::fs::write(root.path().join(CURSOR_PROGRAM), b"MZ not a readable program").unwrap();
        let index = ClientIndex::build(root.path()).unwrap();
        let mut roots = stand_in_roots(&index);
        roots.sort();
        let mut expected: Vec<String> = TEXTURE_CURSORS
            .iter()
            .map(|(_, file, _)| index.lookup(file).unwrap().key().to_owned())
            .collect();
        expected.sort();
        assert_eq!(roots, expected);
        assert_eq!(roots.len(), 7);
        let mut texture_roots = crate::texture::TextureFormat.roots(&index);
        texture_roots.sort();
        assert_eq!(texture_roots, expected);
    }

    #[test]
    fn map_129_texture_cursors_stand_in_for_an_unreadable_program_q_2058() {
        for with_textures in [true, false] {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join(CURSOR_PROGRAM), b"MZ not a readable program").unwrap();
            if with_textures {
                std::fs::create_dir(root.path().join("UI")).unwrap();
                for (_, file, _) in TEXTURE_CURSORS {
                    let name = file.strip_prefix("ui/").unwrap().replace("cursor", "Cursor");
                    std::fs::write(root.path().join("UI").join(name), b"texture").unwrap();
                }
            }
            let mut index = ClientIndex::build(root.path()).unwrap();
            index.set_version(crate::version::ClientVersion::Ko1298);
            let mut report = Report::new(Default::default(), index.counts(), Default::default());
            let mut package = Package::default();
            write(&index, &mut report, &mut package).unwrap();

            assert!(report.errors.is_empty());
            let warnings: Vec<_> = report
                .warnings
                .iter()
                .filter(|warning| warning.file == CURSOR_PROGRAM)
                .collect();
            assert_eq!(warnings.len(), 1);
            assert_eq!(
                warnings[0]
                    .reason
                    .contains("the ko1298 client's 7 texture cursors stand in for them (Q-2058)"),
                with_textures,
                "{}",
                warnings[0].reason
            );
            let doc =
                toml::from_slice(&package.asset(&CURSORS_FILE.parse().unwrap()).unwrap().bytes).unwrap();
            let map = EngineCursorMap::from_document(&doc).unwrap();
            let image = |nation, state| match map.entries().get(&(nation, state)) {
                Some(CursorEntry::Image { image, .. }) => Some((image.asset.to_string(), image.hotspot)),
                _ => None,
            };
            if with_textures {
                assert_eq!(
                    image(None, CursorState::Normal),
                    Some(("ui/cursorka01.ktx2".to_owned(), [0, 0]))
                );
                assert_eq!(
                    image(Some(2), CursorState::Normal),
                    Some(("ui/cursorel01.ktx2".to_owned(), [0, 0]))
                );
                assert_eq!(
                    image(Some(2), CursorState::Click),
                    Some(("ui/cursorel02.ktx2".to_owned(), [0, 0]))
                );
                assert_eq!(
                    image(None, CursorState::Attack),
                    Some(("ui/cursorattack.ktx2".to_owned(), [3, 6]))
                );
                assert_eq!(
                    image(None, CursorState::Repair),
                    Some(("ui/cursorrepair01.ktx2".to_owned(), [6, 17]))
                );
                assert_eq!(
                    image(None, CursorState::Repairing),
                    Some(("ui/cursorrepair02.ktx2".to_owned(), [7, 25]))
                );
            } else {
                assert_eq!(image(None, CursorState::Normal), None);
            }
            assert_eq!(image(None, CursorState::SkillTarget), None);
            assert!(!map.entries().contains_key(&(None, CursorState::SkillPicked)));
            // The textures are the UI conversion's; this step writes no cursor texture of its own.
            assert_eq!(
                package.ids().filter(|id| id.as_str().ends_with(".ktx2")).count(),
                0
            );
        }
    }

    #[test]
    fn t_kop_100_cursor_profile_and_partial_fallback() {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join(CURSOR_PROGRAM);
        let fixture =
            include_bytes!("../../../ko-formats/fuzz/seed_corpus/cursor_resources_read/synthetic.pe");
        let mut partial = fixture.to_vec();
        // The last resource in the fixture is the final animation group's entry.
        let image_id = partial.last_chunk_mut::<2>().unwrap();
        assert_eq!(*image_id, 12u16.to_le_bytes());
        *image_id = [0; 2];
        for (bytes, textures, referenced) in [
            (fixture.as_slice(), 10, 10),
            (partial.as_slice(), 9, 8),
            (&fixture[..100], 0, 0),
        ] {
            let animated = textures == 10;
            std::fs::write(&program, bytes).unwrap();
            let index = ClientIndex::build(root.path()).unwrap();
            let mut report = Report::new(Default::default(), index.counts(), Default::default());
            let mut package = Package::default();
            write(&index, &mut report, &mut package).unwrap();

            assert_eq!(report.errors.len(), usize::from(!animated));
            let source = package.asset(&CURSORS_FILE.parse().unwrap()).unwrap();
            let doc = toml::from_slice(&source.bytes).unwrap();
            let map = EngineCursorMap::from_document(&doc).unwrap();
            let entries = map.entries();
            assert_eq!(entries.len(), 8 + usize::from(animated));
            assert_eq!(entries.contains_key(&(None, CursorState::SkillPicked)), animated);
            assert_eq!(
                entries
                    .get(&(Some(2), CursorState::Normal))
                    .map(|entry| matches!(entry, CursorEntry::Image { .. })),
                Some(textures > 0),
            );
            let mut checked = std::collections::BTreeSet::new();
            map.validate_images(|image| {
                let asset = package.asset(&image.asset).unwrap();
                let parsed = texture::read(&asset.bytes).unwrap();
                assert_eq!(parsed.info().metadata.alpha, Some(AlphaHint::Mask));
                assert_eq!(image.hotspot, [11, 19]);
                checked.insert(image.asset.clone());
                Ok(())
            })
            .unwrap();
            assert_eq!(checked.len(), referenced);
            let emitted = [1, 2, 3, 4, 5, 6, 7, 122, 123, 124]
                .into_iter()
                .filter(|group| {
                    package
                        .asset(&format!("program/cursors/{group}.ktx2").parse().unwrap())
                        .is_some()
                })
                .count();
            assert_eq!(emitted, textures);
        }
    }
}
