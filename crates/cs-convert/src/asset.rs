//! MAP-001 names and engine validation for converted assets.

use cs_formats::{audio, character, effect, environment, mesh, shape, table, terrain, texture};
use cs_pack_core::{AssetId, AssetKind, Role, folder::TextureSource};
use ko_formats::audio::Wav;

use crate::{
    index::{fold, relative_key},
    plugin::FormatResult,
};

/// Stock files that can emit more than one target choose a suffix for each output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Texture,
    TextureSequence,
    Mesh,
    Shape,
    Skeleton,
    Timeline,
    Clips,
    Part,
    Plug,
    /// A skeletal plug (51b §5.6, CHR-035), apart from a rigid plug of the same stem.
    SkeletalPlug,
    Character,
    Terrain,
    Layout,
    Audio,
    Effect,
    EffectPlug,
    Glow,
    Environment,
}

impl Target {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Texture => "ktx2",
            Self::TextureSequence => "cstexseq",
            Self::Mesh => "glb",
            Self::Shape => "shape.glb",
            Self::Skeleton => "skel.glb",
            Self::Timeline => "timeline.glb",
            Self::Clips => "csclips",
            Self::Part => "part.glb",
            Self::Plug => "csplug",
            Self::SkeletalPlug => "skeletal.csplug",
            Self::Character => "cschr",
            Self::Terrain => "csterrain",
            Self::Layout => "cslayout",
            Self::Audio => "opus",
            Self::Effect => "cseffect",
            Self::EffectPlug => "csfxplug",
            Self::Glow => "csglow",
            Self::Environment => "csenv",
        }
    }

    /// Keep the stock-relative folders and replace only the final extension.
    pub fn asset_id(self, source: &str) -> FormatResult<AssetId> {
        if matches!(self, Self::Texture)
            && let Some(alias) = crate::server::clans::texture_alias(source)
        {
            return Ok(alias.parse()?);
        }
        with_extension(source, self.extension())
    }
}

/// Asset ID of a numbered texture record (MAP-001).
pub fn texture_record_id(source: &str, record: usize) -> FormatResult<AssetId> {
    with_extension(source, &format!("{record}.ktx2"))
}

/// A compiled table's output path, including tables whose names are chosen by a mapping.
pub fn compiled_table_id(name: &str) -> FormatResult<AssetId> {
    if !table::ids::is_valid_table_name(name) {
        return Err(format!("invalid compiled table name {name:?}").into());
    }
    Ok(cs_profile::compiled_table_id(name).parse()?)
}

pub(crate) fn with_extension(source: &str, extension: &str) -> FormatResult<AssetId> {
    let keyed = escape_path(&fold(source));
    let path = relative_key(&keyed).ok_or_else(|| format!("invalid stock-relative path {source:?}"))?;
    let (directory, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let (name, _) = name
        .rsplit_once('.')
        .filter(|(stem, suffix)| !stem.is_empty() && !suffix.is_empty())
        .ok_or_else(|| format!("stock filename {source:?} has no extension"))?;
    let id = if directory.is_empty() {
        format!("{name}.{extension}")
    } else {
        format!("{directory}/{name}.{extension}")
    };
    Ok(id.parse()?)
}

/// CONV-020 (Q-1212): after lower-casing, every character outside `[a-z0-9_.-]` (and the `/` separator)
/// becomes `_`, spaces included. References to a file go through the same transform.
pub(crate) fn escape_path(path: &str) -> String {
    path.chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '.' | '-' | '_' | '/' => c,
            _ => '_',
        })
        .collect()
}

/// The CONV-020 target class of a stock extension: files of one class and one escaped stem give one asset ID.
pub(crate) fn naming_class(extension: &str) -> &str {
    match extension {
        "dxt" | "tga" | "bmp" => "ktx2",
        "wav" | "mp3" | "ogg" => "opus",
        other => other,
    }
}

#[derive(Debug)]
pub struct Asset {
    pub id: AssetId,
    pub kind: AssetKind,
    pub role: Role,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub(crate) struct ValidatedAsset(Asset);

impl ValidatedAsset {
    // Generated folder sources are serialized as TOML for cs-pack to compile or load.
    pub(crate) fn toml(
        id: &str,
        kind: AssetKind,
        role: Role,
        document: &impl serde::Serialize,
    ) -> FormatResult<Self> {
        Self::source(id, kind, role, toml::to_string(document)?)
    }

    /// A generated folder source written as text, which cs-pack compiles or loads.
    pub(crate) fn source(id: &str, kind: AssetKind, role: Role, text: String) -> FormatResult<Self> {
        Ok(Self(Asset {
            id: id.parse()?,
            kind,
            role,
            bytes: text.into_bytes(),
        }))
    }

    pub(crate) fn new(asset: Asset) -> FormatResult<Self> {
        let id = asset.id.as_str();
        let bytes = &asset.bytes;
        match asset.kind {
            AssetKind::Texture if id.ends_with(".cstexseq") => texture::sequence::validate(bytes)?,
            AssetKind::Texture if TextureSource::resolve(&asset.id)?.is_none() => {
                texture::validate(bytes)?;
            }
            AssetKind::Mesh if id.ends_with(".shape.glb") => shape::validate(bytes)?,
            AssetKind::Mesh if id.ends_with(".glb") => {
                mesh::validate(bytes)?;
            }
            AssetKind::Skeleton if id.ends_with(".skel.glb") => {
                character::skeleton::validate(bytes)?;
            }
            AssetKind::Animation if id.ends_with(".timeline.glb") => {
                character::timeline::validate(bytes)?;
            }
            AssetKind::Animation if id.ends_with(".csclips") => {
                character::clips::validate(bytes)?;
            }
            AssetKind::Character if id.ends_with(".cschr") => {
                character::descriptor::validate(bytes)?;
            }
            AssetKind::Part if id.ends_with(".part.glb") => {
                character::part::validate(bytes)?;
            }
            AssetKind::Plug if id.ends_with(".csplug") => {
                character::plug::validate(bytes)?;
            }
            AssetKind::Events if id.ends_with(cs_formats::events::SUFFIX) && asset.role == Role::Server => {
                cs_formats::events::validate(bytes)?;
            }
            AssetKind::Layout => cs_formats::layout::validate(bytes)?,
            AssetKind::Profile if id == cs_formats::layout::registry::ASSET_ID => {
                cs_formats::layout::registry::read(bytes)?;
            }
            AssetKind::Profile if id == cs_profile::engine::environment::WORLD_WEATHER_FILE => {
                cs_formats::zone_server::parse_world_weather(bytes)?;
            }
            AssetKind::Font => {
                cs_formats::font::validate(bytes)?;
            }
            // A font family's licence text, OFL or (KOP-030, Q-2585) the made-over DejaVu Sans's.
            AssetKind::Raw if id.ends_with("/ofl.txt") || id.ends_with("/licence.txt") => {
                std::str::from_utf8(bytes)?;
            }
            AssetKind::Zone if id.ends_with(".cszone") => cs_formats::zone::validate(bytes)?,
            AssetKind::Zone if id.ends_with(".cszsrv") => {
                crate::server::zones::parse_zone_server(bytes)?;
            }
            AssetKind::Zone if id.ends_with(".cswalk") => cs_formats::walk::validate(bytes)?,
            AssetKind::Terrain if id.ends_with(".csterrain") => terrain::validate(bytes)?,
            AssetKind::Table if id.ends_with(".cstbl") => {
                table::validate(bytes)?;
            }
            AssetKind::Sound | AssetKind::Music if id.ends_with(".wav") => {
                let wav = Wav::from_slice(bytes)?;
                if !matches!(wav.channels(), 1 | 2)
                    || wav.sample_rate() > 1_048_575
                    || wav.frame_count() == 0
                    || u64::try_from(wav.frame_count())?
                        > audio::MAX_DURATION_SECONDS * u64::from(wav.sample_rate())
                {
                    return Err("WAV source exceeds the packer's audio limits or has no samples".into());
                }
            }
            AssetKind::Effect if id.ends_with(effect::BUNDLE_SUFFIX) => effect::validate(bytes)?,
            AssetKind::Effect if id.ends_with(effect::PLUG_SUFFIX) => effect::plug::validate(id, bytes)?,
            AssetKind::Effect if id.ends_with(effect::GLOW_SUFFIX) => effect::glow::validate(id, bytes)?,
            AssetKind::Script if id.ends_with(".luau") => {
                std::str::from_utf8(bytes)?;
            }
            AssetKind::Environment if id.ends_with(".csenv") => {
                environment::validate(id, bytes, environment::DEFAULT_DAY_LENGTH)?;
            }
            _ => return Err(format!("no engine validator for {} asset {id}", asset.kind).into()),
        }
        Ok(Self(asset))
    }

    pub(crate) fn asset(&self) -> &Asset {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // CONV-023: a converted asset passes its kind's `cs-formats` validator before the package takes it. A texture
    // converted from a synthetic DXT by the texture reader and writer passes; the same bytes cut short, the same bytes
    // under a mesh ID, and an asset whose kind has no validator are refused.
    #[test]
    fn conv_023_assets_pass_their_kind_validator_before_they_are_written() {
        use crate::{
            plugin::RegisteredFormat,
            test_support::{Client, Parsed},
            texture::TextureFormat,
        };

        let client = Client::new();
        client.file("UI/Icon.dxt", crate::zone::zone_fixture::dxt());
        let index = client.index();
        let format: Box<dyn RegisteredFormat> = Box::new(TextureFormat);
        let mut parsed = Parsed::default();
        parsed.read(&index, format.as_ref(), "ui/icon.dxt");
        let (converted, _) = parsed
            .convert(&index, format.as_ref(), "ui/icon.dxt", &Default::default())
            .unwrap();
        let asset = converted.assets.into_iter().next().unwrap();
        assert_eq!(asset.id.as_str(), "ui/icon.ktx2");
        let bytes = asset.bytes.clone();
        let mut package = crate::writer::Package::default();
        package.add(vec![ValidatedAsset::new(asset).unwrap()]).unwrap();
        assert!(package.asset(&"ui/icon.ktx2".parse().unwrap()).is_some());

        let refused = |id: &str, kind: AssetKind, bytes: Vec<u8>| {
            ValidatedAsset::new(Asset {
                id: id.parse().unwrap(),
                kind,
                role: Role::Client,
                bytes,
            })
            .is_err()
        };
        assert!(refused(
            "ui/icon.ktx2",
            AssetKind::Texture,
            bytes[..bytes.len() / 2].to_vec()
        ));
        assert!(refused("ui/icon.glb", AssetKind::Mesh, bytes.clone()));
        assert!(refused("ui/icon.cslayout", AssetKind::Layout, bytes.clone()));
        assert!(refused("ui/icon.bin", AssetKind::Raw, bytes));
    }

    #[test]
    fn conv_020_map_001_asset_id_uses_stock_folders_and_cs_suffix() {
        assert_eq!(
            Target::Part.asset_id("Items\\MiX.N3CPART").unwrap().as_str(),
            "items/mix.part.glb",
        );
        assert_eq!(
            Target::Timeline.asset_id("Demo/Name.N3Joint").unwrap().as_str(),
            "demo/name.timeline.glb",
        );
        assert_eq!(
            texture_record_id("Demo\\Sheet.GTT", 4).unwrap().as_str(),
            "demo/sheet.4.ktx2",
        );
        assert_eq!(
            compiled_table_id("demo_rows").unwrap().as_str(),
            "tables/demo_rows.cstbl"
        );
        assert!(Target::Mesh.asset_id("../escaped.n3mesh").is_err());
        // CONV-020 (Q-1212): characters outside the grammar, a space before the extension included, become `_`.
        assert_eq!(
            Target::Mesh.asset_id("Odd Name .n3mesh").unwrap().as_str(),
            "odd_name_.glb"
        );
        assert_eq!(escape_path("ui/a b#c.dxt"), "ui/a_b_c.dxt");
    }
}
