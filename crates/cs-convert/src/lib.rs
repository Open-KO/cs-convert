//! Registry, input index and folder-package pipeline for cs-convert.

#[path = "kinds/animation.rs"]
pub mod animation;
pub mod asset;
#[path = "kinds/character.rs"]
pub mod character;
pub mod cli;
pub mod codes;
#[path = "kinds/effect.rs"]
pub mod effect;
mod effects_table;
#[path = "kinds/fxplug.rs"]
pub mod fxplug;
#[path = "kinds/glow.rs"]
mod glow;
pub mod index;
#[path = "kinds/items.rs"]
pub mod items;
#[path = "kinds/layout.rs"]
pub mod layout;
#[path = "kinds/looks.rs"]
pub mod looks;
#[path = "kinds/mesh.rs"]
pub mod mesh;
#[path = "kinds/part.rs"]
pub mod part;
#[path = "kinds/plug.rs"]
pub mod plug;
pub mod plugin;
pub mod report;
#[path = "kinds/skeletal_plug.rs"]
pub mod skeletal_plug;
#[path = "kinds/skeleton.rs"]
pub mod skeleton;
#[path = "kinds/skin.rs"]
pub mod skin;
#[path = "kinds/sky.rs"]
pub mod sky;
#[path = "kinds/strings.rs"]
pub mod strings;
#[path = "kinds/terrain.rs"]
pub mod terrain;
#[path = "kinds/texture.rs"]
pub mod texture;

#[path = "kinds/collision.rs"]
pub mod collision;
#[path = "kinds/shape.rs"]
pub mod shape;

mod formats;
mod look;
mod pipeline;
mod profile;
mod program_text;
mod raw_table;
mod references;
mod server;
pub mod sharing;
#[cfg(test)]
mod test_support;
pub mod verify;
pub mod version;
mod writer;
mod zone;

pub mod studio;

pub use ko_formats;

/// The registry of every stock format `cs-convert` reads, as the command line and the studio use it.
pub fn stock_registry() -> plugin::FormatResult<plugin::Registry> {
    let mut registry = plugin::Registry::default();
    registry.cover_all_by_default();
    mesh::register(&mut registry)?;
    terrain::register(&mut registry)?;
    effect::register(&mut registry)?;
    cli::audio::register_audio(&mut registry)?;
    registry.register(texture::TextureFormat)?;
    registry.register(skeleton::SkeletonFormat)?;
    registry.register(animation::AnimationFormat)?;
    registry.register(character::CharacterFormat)?;
    registry.register(looks::LooksFormat)?;
    registry.register(part::PartFormat)?;
    registry.register(plug::PlugFormat)?;
    registry.register(skeletal_plug::SkeletalPlugFormat)?;
    registry.register(skin::CollisionSkinFormat)?;
    registry.register(skin::SkinSetFormat)?;
    registry.register(sky::SkyFormat)?;
    layout::register(&mut registry)?;
    registry.register(strings::StringsFormat)?;
    registry.register(collision::CollisionFormat)?;
    registry.register(shape::ShapeFormat::with_part_meshes(shape::ProgressivePartMeshes))?;
    Ok(registry)
}

/// ARCH-043: the profile API version the ko1534 profile states. Profile API 2.0 adds the nullable `items.carry_weight`
/// column (TBL-011, Q-2009), a major change: the engine refuses every 1.x profile, so the KO profile states 2.0, and
/// its `items` schema restates the column through the engine's own schema. Profile API 2.1 adds the follow rules'
/// `left` (HUD-108, Q-2018), which the ko1534 information box sets. Profile API 2.2 adds the tooltip rows' `extras`
/// marker (IWN-051) and STR-010's `{x:W.N}` width (Q-2019), which the ko1534 tooltip and progress formats use.
/// Profile API 2.3 adds `blc.tips.effect` (BLC-033, Q-2020), which ko1534 sets to `none`. Profile API 3.0 adds the
/// nullable `items.server_durability` column (ITM-010, Q-2024), again a major change, with the seal window's
/// confirmation (IWN-088, Q-2021), the hot-key slot tooltip (SKC-032, Q-2022) and the signed repair quote (Q-2025).
pub const PROFILE_API_TARGET: cs_profile::ApiVersion = cs_profile::ApiVersion { major: 3, minor: 0 };
// The minor comparison is trivially true at minor 0; it is kept for the minors that follow.
#[allow(clippy::absurd_extreme_comparisons)]
const _: () = assert!(
    PROFILE_API_TARGET.major == cs_profile::PROFILE_API.major
        && PROFILE_API_TARGET.minor <= cs_profile::PROFILE_API.minor
);

/// ENG-163, ENG-164: the engine release series whose tool library APIs this converter is written against. The engine
/// versions those APIs with its crate version (`cs_pack::API_VERSION`), and before 1.0 a new minor version may break
/// them: a pin outside this series does not compile until the converter is checked against the engine's changelog.
pub const ENGINE_API_SERIES: &str = "0.2";
const _: () = assert!(
    in_series(cs_pack::API_VERSION, ENGINE_API_SERIES),
    "the pinned engine's cs-pack API is not of the series this converter is written against"
);
const _: () = assert!(
    in_series(cs_viewer::API_VERSION, ENGINE_API_SERIES),
    "the pinned engine's viewport API is not of the series this converter is written against"
);
const _: () = assert!(
    in_series(cs_tool_shell::API_VERSION, ENGINE_API_SERIES),
    "the pinned engine's tool shell API is not of the series this converter is written against"
);

/// Whether `version` is `series` followed by `.` and more.
const fn in_series(version: &str, series: &str) -> bool {
    let (version, series) = (version.as_bytes(), series.as_bytes());
    if version.len() <= series.len() || version[series.len()] != b'.' {
        return false;
    }
    let mut index = 0;
    while index < series.len() {
        if version[index] != series[index] {
            return false;
        }
        index += 1;
    }
    true
}

#[doc(hidden)]
pub mod server_zone_test_support {
    pub use crate::server::zones::{
        ArrivalKind, ClientZoneData, ZoneNumbering, ZonesOutput, kept_template_keys, verify,
    };
    use std::{
        collections::{BTreeMap, BTreeSet},
        path::Path,
    };

    use ko_formats::server_export::{MapSubstitution, ServerExport};

    use crate::plugin::FormatResult;

    /// Exercise zone mapping independently of the converter CLI. `still_templates`: the template keys whose looks
    /// row has `turns` false (MAP-255, Q-1574).
    pub fn convert_zones_for_test(
        export: &ServerExport,
        server_dir: &Path,
        zones: &ZoneNumbering,
        client_zones: &BTreeMap<u16, ClientZoneData<'_>>,
        kept_templates: &BTreeSet<u32>,
        still_templates: &BTreeSet<u32>,
    ) -> FormatResult<ZonesOutput> {
        convert_zones_with_maps_for_test(
            export,
            server_dir,
            None,
            zones,
            client_zones,
            kept_templates,
            still_templates,
        )
    }

    /// KOP-346 to KOP-354: the event rooms' waiting profile keys for a zone conversion's output and the given exchange
    /// rows (number, inputs, outputs), and the reasons of the findings their writer reports.
    pub fn room_events_for_test(
        zones: &ZoneNumbering,
        output: &ZonesOutput,
        exchanges: &[(
            i32,
            crate::server::room_events::Places,
            crate::server::room_events::Places,
        )],
    ) -> FormatResult<(BTreeMap<String, toml::Value>, Vec<String>)> {
        let data = crate::server::ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            crate::server::NpcHostility::Literal,
        );
        let mut report = data.report();
        let exchanges = crate::server::room_events::exchange_rows_from(exchanges);
        crate::server::room_events::write(
            zones,
            output,
            &exchanges,
            &crate::writer::Package::default(),
            &mut report,
        )?;
        let reasons = serde_json::to_value(&report)?["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|finding| Some(finding["reason"].as_str()?.to_owned()))
            .collect();
        let mut values = report.values_waiting;
        values.extend(report.values_declared);
        if !report.room_dialogues.is_empty() {
            values.insert(
                "room_event_dialogue".into(),
                toml::Value::Array(report.room_dialogues),
            );
        }
        Ok((values, reasons))
    }

    /// The contest's waiting profile keys, the reasons of its findings, and the strings it adds.
    pub type ContestForTest = (
        BTreeMap<String, toml::Value>,
        Vec<String>,
        BTreeMap<String, String>,
    );

    /// KOP-355, KOP-356: the contest's waiting profile keys for a zone conversion's output, with exchange 478's row
    /// (inputs, outputs) when given, the reasons of the findings its writer reports, and the strings it adds.
    pub fn contest_for_test(
        zones: &ZoneNumbering,
        output: &ZonesOutput,
        crystal: Option<(
            crate::server::room_events::Places,
            crate::server::room_events::Places,
        )>,
    ) -> FormatResult<ContestForTest> {
        let data = crate::server::ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            crate::server::NpcHostility::Literal,
        );
        let mut report = data.report();
        let crystal = crystal.map(|(inputs, outputs)| {
            crate::server::room_events::exchange_rows_from(&[(478, inputs, outputs)])
                .remove(&478)
                .expect("the row given")
        });
        let mut strings = BTreeMap::new();
        crate::server::contest::write(
            zones,
            output,
            crystal.as_ref(),
            &mut strings,
            &crate::writer::Package::default(),
            &mut report,
        )?;
        let reasons = serde_json::to_value(&report)?["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|finding| Some(finding["reason"].as_str()?.to_owned()))
            .collect();
        Ok((report.values_waiting, reasons, strings))
    }

    /// MAP-904: supplies the contest's monument and gate templates to `export` as its conversion does, and returns the
    /// reasons of the findings it reports.
    pub fn supply_contest_templates_for_test(export: &mut ServerExport) -> FormatResult<Vec<String>> {
        let data = crate::server::ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            crate::server::NpcHostility::Literal,
        );
        let mut report = data.report();
        crate::server::contest::supply_templates(export, &mut report);
        Ok(serde_json::to_value(&report)?["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|finding| Some(finding["reason"].as_str()?.to_owned()))
            .collect())
    }

    /// MAP-255 (Q-2014): whether the pinned zone server format declares the spawn field `id_index`.
    pub fn id_index_declared() -> bool {
        crate::server::zones::id_index_declared()
    }

    /// As [`convert_zones_for_test`], with the maps taken from another source (SVD-145).
    pub fn convert_zones_with_maps_for_test(
        export: &ServerExport,
        server_dir: &Path,
        maps: Option<&MapSubstitution>,
        zones: &ZoneNumbering,
        client_zones: &BTreeMap<u16, ClientZoneData<'_>>,
        kept_templates: &BTreeSet<u32>,
        still_templates: &BTreeSet<u32>,
    ) -> FormatResult<ZonesOutput> {
        crate::server::zones::convert(
            export,
            zones,
            server_dir,
            maps,
            client_zones,
            kept_templates,
            &BTreeSet::new(),
            still_templates,
            &Default::default(),
            None,
            &[],
            Vec::new(),
        )
    }

    /// As [`convert_zones_for_test`], with flags 0–6's areas in zone 640 (MAP-634) for the island's monuments.
    pub fn convert_zones_with_island_for_test(
        export: &ServerExport,
        server_dir: &Path,
        zones: &ZoneNumbering,
        client_zones: &BTreeMap<u16, ClientZoneData<'_>>,
        kept_templates: &BTreeSet<u32>,
        island_areas: &[Option<[f32; 4]>],
    ) -> FormatResult<ZonesOutput> {
        crate::server::zones::convert(
            export,
            zones,
            server_dir,
            None,
            client_zones,
            kept_templates,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &Default::default(),
            None,
            island_areas,
            Vec::new(),
        )
    }

    /// MAP-905: supplies the island's monument templates to `export` as its conversion does when the client has zone
    /// 640, and returns the reasons of the findings it reports.
    pub fn supply_island_templates_for_test(export: &mut ServerExport) -> FormatResult<Vec<String>> {
        let data = crate::server::ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            crate::server::NpcHostility::Literal,
        );
        let mut report = data.report();
        crate::server::island::supply_templates(export, true, &mut report);
        Ok(serde_json::to_value(&report)?["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|finding| Some(finding["reason"].as_str()?.to_owned()))
            .collect())
    }
}
