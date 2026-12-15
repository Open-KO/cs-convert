//! 51b §5.6 skeletal plugs (later clients): a `.n3chrplug` → a skeletal `.csplug` (CHR-035) carrying the inner
//! character on the hand joint, with the clip map from the wearer's clip.

use cs_formats::{
    character::plug::{ClipMapRow, JointRef, Plug, PlugClip, Trail},
    mesh::Material,
};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::{
    characters::{n3chr::Character as StockCharacter, n3chrplug::SkeletalPlug as StockSkeletalPlug},
    coordinates,
};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    index::{ClientIndex, DataFile},
    mesh::write_progressive,
    plug::rotation,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
};

/// 51b §5.6's clip map: the wearer's clip index (§8.2) → the plug character's clip, looped or once. 0–13, 104–106
/// and 112–135 → clip 0, looped; 16–25 → clip 5, once; 14–15, 26–103, 107–111 and 136 and above → clip 1, once.
const CLIP_MAP: [(u32, u32, u32, bool); 8] = [
    (0, 13, 0, false),
    (14, 15, 1, true),
    (16, 25, 5, true),
    (26, 103, 1, true),
    (104, 106, 0, false),
    (107, 111, 1, true),
    (112, 135, 0, false),
    (136, cs_formats::character::plug::MAX_CLIP_SLOT, 1, true),
];

/// The clip map rows of every skeletal plug (51b §5.6).
pub fn clip_map() -> Vec<ClipMapRow> {
    CLIP_MAP
        .iter()
        .map(|&(from, to, slot, once)| ClipMapRow {
            from,
            to,
            slot: PlugClip::Index(slot),
            once,
        })
        .collect()
}

pub struct SkeletalPlugFormat;

impl Format for SkeletalPlugFormat {
    type Data = StockSkeletalPlug;
    const KIND: &'static str = "n3chrplug";
    const EXTENSIONS: &'static [&'static str] = &["n3chrplug"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<StockSkeletalPlug>> {
        let data = StockSkeletalPlug::read(file)?;
        let mut known_defects = Vec::new();
        if data.unread_tail_bytes != 0 {
            known_defects.push(format!(
                "51b §5.6 (Q-1873): ignored {} bytes past the texture block (a copy of the plug record), which the \
                 stock client does not read",
                data.unread_tail_bytes
            ));
        }
        if let Some(mesh) = &data.effect_mesh
            && mesh.negative_positions_starts != 0
        {
            known_defects.push(format!(
                "{} negative embedded progressive positions_start fields set to zero as on stock load",
                mesh.negative_positions_starts,
            ));
        }
        Ok(Parsed {
            references: vec![data.character.clone()],
            data,
            known_defects,
        })
    }

    fn convert(
        &self,
        source: &str,
        data: &StockSkeletalPlug,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let mut converted = Converted::default();
        let Some(character) = context
            .resolve(&data.character)
            .filter(|key| context.reference::<StockCharacter>(key).is_some())
        else {
            return Ok(converted);
        };
        let mut plug = Plug::skeletal(
            Target::Character.asset_id(character)?.to_string(),
            JointRef::Index(data.joint),
            clip_map(),
        );
        plug.offset = coordinates::model_point(data.offset);
        plug.rotation = rotation(data.orientation)?;
        plug.scale = data.scale;
        if let Some(trail) = &data.trail {
            let [a, r, g, b] = trail.argb.to_be_bytes();
            plug.trail = Some(Trail {
                steps: data.trail_steps,
                point_a: trail.point_a,
                point_b: trail.point_b,
                colour: [r, g, b, a],
            });
        }
        let plug_id = Target::SkeletalPlug.asset_id(source)?;
        // 51b §5.6: the item's weapon effect draws on the embedded effect mesh as for a rigid plug.
        if let Some(mesh) = &data.effect_mesh {
            let id: AssetId =
                format!("{}.effect.glb", plug_id.as_str().trim_end_matches(".csplug")).parse()?;
            plug.effect_mesh = Some(id.to_string());
            converted.assets.push(Asset {
                id,
                kind: AssetKind::Mesh,
                role: Role::Client,
                bytes: write_progressive(mesh, &Material::default())?,
            });
        }
        converted.assets.push(Asset {
            id: plug_id,
            kind: AssetKind::Plug,
            role: Role::Client,
            bytes: plug.to_toml().into_bytes(),
        });
        Ok(converted)
    }

    fn conversion_warnings(
        &self,
        _: &str,
        data: &StockSkeletalPlug,
        context: &ConversionContext<'_>,
    ) -> Vec<String> {
        let character = context
            .resolve(&data.character)
            .filter(|key| context.reference::<StockCharacter>(key).is_some());
        if character.is_none() {
            return vec![format!(
                "51b §5.6: the inner character {} is unavailable; the skeletal plug is not written",
                data.character
            )];
        }
        Vec::new()
    }

    fn inspect(&self, data: &StockSkeletalPlug) -> FormatResult<Value> {
        Ok(json!({
            "name": data.name,
            "joint": data.joint,
            "offset": data.offset,
            "orientation": data.orientation,
            "scale": data.scale,
            "mesh": data.mesh,
            "texture": data.texture,
            "trail_steps": data.trail_steps,
            "trail": data.trail.as_ref().map(|trail| json!({"argb": trail.argb, "point_a": trail.point_a, "point_b": trail.point_b})),
            "effect_mesh": data.effect_mesh.is_some(),
            "character": data.character,
            "texture_block": data.texture_block,
            "unread_tail_bytes": data.unread_tail_bytes,
        }))
    }
}
