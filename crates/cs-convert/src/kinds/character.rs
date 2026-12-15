//! MAP-068 character descriptors and dependency roots.

use crate::index::DataFile;

use cs_formats::character::{
    clips::ClipTable,
    descriptor::{Character, JointRange, Layers, LodThresholds, PlugEntry},
    plug::JointRef,
};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::{
    characters::{
        n3chr::{Character as StockCharacter, Track, TrackKeys},
        n3cpart::Part,
        n3cplug::Plug,
        n3cskin::Skin,
    },
    n3anim::AnimationTable,
    n3joint::Skeleton,
};
use serde_json::{Value, json};

use crate::{
    animation::map_clips,
    asset::{Asset, Target},
    index::{ClientIndex, extension},
    plug::mesh_source,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
    skeleton::map_skeleton,
};

pub struct CharacterFormat;

impl Format for CharacterFormat {
    type Data = StockCharacter;
    const KIND: &'static str = "n3chr";
    const EXTENSIONS: &'static [&'static str] = &["n3chr"];

    /// CONV-012 (Q-1567): character files from the NPC and monster looks tables (column 16, MAP-327). The front-end
    /// select rigs are MAP-194's roots (`profile::front::Sources::roots`); other characters are followed as references.
    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        crate::looks::whole_character_references(index)
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<StockCharacter>> {
        let mut bytes = Vec::new();
        // The reader refuses more than its 16 MiB limit; one byte past it is enough to tell.
        std::io::Read::read_to_end(&mut std::io::Read::take(file, 16 * 1024 * 1024 + 1), &mut bytes)?;
        // 51b §5.6 (Q-1873): a skeletal plug's inner character is read through its split ranges; the copy of the plug
        // record after them is not read, and its length is reported. A character that reads whole is read as before.
        let (data, inner) = match StockCharacter::from_slice(&bytes) {
            Ok(data) => (data, false),
            Err(error) => match StockCharacter::from_slice_head(&bytes) {
                Ok(data) if data.unread_tail_bytes != 0 => (data, true),
                _ => return Err(error.into()),
            },
        };
        let references = std::iter::once(&data.skeleton)
            .chain(&data.parts)
            .chain(&data.plugs)
            .chain([
                &data.animation,
                &data.effect_plug,
                &data.collision_skin,
                &data.collision_volume,
                &data.climb_volume,
            ])
            .filter(|path| !path.is_empty())
            .cloned()
            .collect();
        let mut known_defects = Vec::new();
        if inner {
            known_defects.push(format!(
                "51b §5.6: read through the split ranges as a skeletal plug's inner character; ignored the {} bytes \
                 after them",
                data.unread_tail_bytes
            ));
        } else if data.unread_tail_bytes != 0 {
            known_defects.push(format!(
                "ignored {} bytes past the character's two empty tail references",
                data.unread_tail_bytes
            ));
        }
        Ok(Parsed {
            data,
            references,
            known_defects,
        })
    }

    fn convert(
        &self,
        source: &str,
        data: &StockCharacter,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let mut converted = Converted::default();
        let Some(skeleton) = available::<Skeleton>(&data.skeleton, context) else {
            return Ok(converted);
        };
        let id = Target::Character.asset_id(source)?;
        let clips = if let Some(animation) = available::<AnimationTable>(&data.animation, context) {
            Target::Clips.asset_id(animation)?.to_string()
        } else {
            // MAP-068 (Q-1561): no `.n3anim`: an empty clip table, a rigid character (ENT-056).
            let asset = rigid_clips(&id)?;
            let clips = asset.id.to_string();
            converted.assets.push(asset);
            clips
        };
        let mut character = Character::new(
            Target::Skeleton.asset_id(skeleton)?.to_string(),
            Target::Timeline.asset_id(skeleton)?.to_string(),
            clips,
        );
        for (i, reference) in data.parts.iter().enumerate() {
            if let Some(key) = available::<Part>(reference, context) {
                character
                    .parts
                    .insert(format!("part_{i:02}"), Target::Part.asset_id(key)?.to_string());
            }
        }
        for (i, reference) in data.plugs.iter().enumerate() {
            if let Some(key) = context.resolve(reference)
                && let Some(plug) = context.reference::<Plug>(key)
                && let Some(mesh) = mesh_source(plug, context)
                && extension(mesh) == Some("n3pmesh")
            {
                // Whole-character slots use the ordinary plug loader. Cloth
                // grids are selected by the player back-slot loader.
                character.plugs.insert(
                    format!("plug_{i:02}"),
                    PlugEntry {
                        plug: Target::Plug.asset_id(key)?.to_string(),
                        joint: None,
                    },
                );
            }
        }
        if let Some(collision) = available::<Skin>(&data.collision_skin, context) {
            character.collision = Some(Target::Part.asset_id(collision)?.to_string());
        }
        character.layers = Layers {
            lower: joint_range(data.split_starts[0], data.split_ends[0])?,
            upper: joint_range(data.split_starts[1], data.split_ends[1])?,
        };
        character.lod = Some(LodThresholds::new(vec![
            vec![6.0, 18.0, 32.0, 128.0],
            vec![4.0, 12.0, 21.0, 85.0],
            vec![2.66, 8.0, 14.21, 56.8],
            vec![1.77, 5.33, 9.48, 37.9],
        ])?);
        converted.assets.push(descriptor_asset(id, &character));
        Ok(converted)
    }

    fn conversion_warnings(
        &self,
        _: &str,
        data: &StockCharacter,
        context: &ConversionContext<'_>,
    ) -> Vec<String> {
        let Some(skeleton) = context.reference::<Skeleton>(&data.skeleton) else {
            return vec!["character requires an available skeleton and will not be emitted".into()];
        };
        if data.animation.is_empty() {
            return Vec::new();
        }
        let Some(animation) = context.reference::<AnimationTable>(&data.animation) else {
            // CONV-056 (Q-1854): the warning names the animation table, so that it is never skipped silently.
            return vec![format!(
                "animation table {} is unavailable; using an empty clip table (rigid)",
                data.animation
            )];
        };
        // Asset conversion reports invalid source data through the corresponding format.
        if animation.clips.is_empty() {
            return Vec::new();
        }
        let (Ok(table), Ok((_, timeline, _))) = (map_clips(animation), map_skeleton(skeleton)) else {
            return Vec::new();
        };
        let length = timeline.length_frames();
        table
            .check_timeline(&timeline)
            .into_iter()
            .map(|(_, clip)| {
                format!(
                    "clip {} range {} to {} exceeds timeline length {length}. Sampling holds the last key",
                    clip.name, clip.start, clip.end
                )
            })
            .collect()
    }

    fn inspect(&self, data: &StockCharacter) -> FormatResult<Value> {
        Ok(json!({
            "name": data.name,
            "position": data.position,
            "rotation": data.rotation,
            "scale": data.scale,
            "position_keys": inspect_track(&data.position_keys),
            "rotation_keys": inspect_track(&data.rotation_keys),
            "scale_keys": inspect_track(&data.scale_keys),
            "collision_volume": data.collision_volume,
            "climb_volume": data.climb_volume,
            "skeleton": data.skeleton,
            "parts": data.parts,
            "plugs": data.plugs,
            "animation": data.animation,
            "split_starts": data.split_starts,
            "split_ends": data.split_ends,
            "effect_plug": data.effect_plug,
            "collision_skin": data.collision_skin,
            "unread_tail_bytes": data.unread_tail_bytes,
        }))
    }
}

pub(crate) fn available<'a, T: 'static>(
    reference: &str,
    context: &'a ConversionContext<'_>,
) -> Option<&'a str> {
    context.reference::<T>(reference)?;
    context.resolve(reference)
}

/// MAP-068 (Q-1561): the clip table of a character without an `.n3anim`: empty, so the character is rigid and
/// draws in its rest pose (ENT-056).
pub(crate) fn rigid_clips(character: &AssetId) -> FormatResult<Asset> {
    let id = format!("{}.static.csclips", character.as_str().trim_end_matches(".cschr")).parse()?;
    Ok(Asset {
        id,
        kind: AssetKind::Animation,
        role: Role::Client,
        bytes: ClipTable::new(Vec::new())?.to_toml().into_bytes(),
    })
}

pub(crate) fn descriptor_asset(id: AssetId, character: &Character) -> Asset {
    Asset {
        id,
        kind: AssetKind::Character,
        role: Role::Client,
        bytes: character.to_toml().into_bytes(),
    }
}

fn joint_range(first: i32, last: i32) -> FormatResult<Option<JointRange>> {
    if first <= 0 {
        return Ok(None);
    }
    Ok(Some(JointRange {
        first: JointRef::Index(u32::from(u16::try_from(first)?)),
        last: JointRef::Index(u32::from(u16::try_from(last)?)),
    }))
}

fn inspect_track(data: &Track) -> Value {
    let keys = match &data.keys {
        TrackKeys::Vectors(keys) => json!(keys),
        TrackKeys::Quaternions(keys) => json!(keys),
        TrackKeys::Empty => json!([]),
        TrackKeys::Unusable => Value::Null,
    };
    json!({"count": data.count, "kind": data.kind, "rate": data.rate, "keys": keys})
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cs_formats::character::{clips, descriptor};

    use super::*;
    use crate::{
        asset::ValidatedAsset,
        plugin::{ErasedParsed, RegisteredFormat},
        skeleton::SkeletonFormat,
        writer::Package,
    };

    fn string(bytes: &mut Vec<u8>, text: &str) {
        bytes.extend(i32::try_from(text.len()).unwrap().to_le_bytes());
        bytes.extend(text.as_bytes());
    }

    fn words(bytes: &mut Vec<u8>, values: &[f32]) {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }

    fn integers(bytes: &mut Vec<u8>, values: &[i32]) {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }

    /// One current-layout joint: a two-key position track, then empty rotation, scale and orientation tracks.
    fn rig() -> Vec<u8> {
        let mut bytes = Vec::new();
        string(&mut bytes, "root");
        words(&mut bytes, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        integers(&mut bytes, &[2, 0]);
        words(&mut bytes, &[30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        integers(&mut bytes, &[0, 0, 0, 0]);
        bytes
    }

    /// A character naming the rig and nothing else: no parts, no plugs and no `.n3anim`.
    fn character() -> Vec<u8> {
        let mut bytes = Vec::new();
        string(&mut bytes, "rigid");
        words(&mut bytes, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        integers(&mut bytes, &[0, 0, 0, 0, 0]);
        string(&mut bytes, "Demo\\Rig.N3Joint");
        integers(&mut bytes, &[0, 0]);
        string(&mut bytes, "");
        integers(&mut bytes, &[-1, -1, -1, -1]);
        string(&mut bytes, "");
        string(&mut bytes, "");
        bytes
    }

    #[test]
    fn map_068_q_1561_character_without_n3anim_links_an_empty_clip_table() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("demo");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Rig.N3Joint"), rig()).unwrap();
        std::fs::write(root.join("Rigid.N3Chr"), character()).unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let open = |path: &str| DataFile::from(std::fs::File::open(directory.path().join(path)).unwrap());
        let rig = index.lookup("demo\\rig.n3joint").unwrap().key().to_owned();
        let source = index.lookup("demo\\rigid.n3chr").unwrap().key().to_owned();
        let parsed: BTreeMap<String, ErasedParsed> = BTreeMap::from([
            (
                rig.clone(),
                RegisteredFormat::read(&SkeletonFormat, &rig, open("demo/Rig.N3Joint")).unwrap(),
            ),
            (
                source.clone(),
                RegisteredFormat::read(&CharacterFormat, &source, open("demo/Rigid.N3Chr")).unwrap(),
            ),
        ]);
        assert!(parsed.values().all(|parsed| parsed.available));
        let context = ConversionContext {
            index: &index,
            parsed: &parsed,
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let (converted, warnings) =
            RegisteredFormat::convert(&CharacterFormat, &source, &parsed[&source], &context).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut package = Package::default();
        package
            .add(
                converted
                    .assets
                    .into_iter()
                    .map(|asset| ValidatedAsset::new(asset).unwrap())
                    .collect(),
            )
            .unwrap();

        let id = Target::Character.asset_id(&source).unwrap();
        let character = descriptor::parse(&package.asset(&id).unwrap().bytes).unwrap();
        assert_eq!(character.clips, "demo/rigid.static.csclips");
        assert_eq!(
            character.skeleton,
            Target::Skeleton.asset_id(&rig).unwrap().as_str()
        );
        let table = clips::parse(&package.asset(&character.clips.parse().unwrap()).unwrap().bytes).unwrap();
        assert!(table.clips().is_empty());
    }
}
