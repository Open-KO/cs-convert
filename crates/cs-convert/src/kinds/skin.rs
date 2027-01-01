//! MAP-064 geometry shared by visible parts and MAP-065 collision parts.

use std::collections::BTreeMap;

use crate::index::DataFile;

use cs_formats::{
    character::part::{self, PartData, PartJoint, PartPrimitive},
    mesh::{Indices, Material},
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    characters::n3cskin::{Influence, Skin, SkinSet},
    coordinates,
};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, DeviationNote, Format, FormatResult, Parsed},
};

pub struct CollisionSkinFormat;
pub struct SkinSetFormat;

impl Format for CollisionSkinFormat {
    type Data = Skin;
    const KIND: &'static str = "n3cskin";
    const EXTENSIONS: &'static [&'static str] = &["n3cskin"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Skin>> {
        let data = Skin::read(file)?;
        Ok(Parsed {
            known_defects: skin_warnings(std::slice::from_ref(&data)),
            data,
            references: Vec::new(),
        })
    }

    fn convert(&self, source: &str, data: &Skin, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        write_part(source, Material::default(), std::slice::from_ref(data), false)
    }

    fn inspect(&self, data: &Skin) -> FormatResult<Value> {
        Ok(inspect_skin(data))
    }
}

impl Format for SkinSetFormat {
    type Data = SkinSet;
    const KIND: &'static str = "n3cskins";
    const EXTENSIONS: &'static [&'static str] = &["n3cskins"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<SkinSet>> {
        let data = SkinSet::read(file)?;
        Ok(Parsed {
            known_defects: skin_warnings(&data.lods),
            data,
            references: Vec::new(),
        })
    }

    fn convert(&self, _: &str, _: &SkinSet, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        // Owning parts apply their materials and emit the GLB.
        Ok(Converted::default())
    }

    fn inspect(&self, data: &SkinSet) -> FormatResult<Value> {
        Ok(json!({ "name": data.name, "lods": data.lods.iter().map(inspect_skin).collect::<Vec<_>>() }))
    }
}

pub(crate) const STOCK_DRAW_FACE_LIMIT: i32 = 3333;

fn skin_warnings(skins: &[Skin]) -> Vec<String> {
    let mut warnings = Vec::new();
    for (lod, skin) in skins.iter().enumerate() {
        if skin.counts[0] >= STOCK_DRAW_FACE_LIMIT {
            warnings.push(format!("skin LOD {lod} reaches the stock face limit for drawing"));
        }
        let invalid = skin
            .vertices
            .iter()
            .filter(|vertex| vertex.normal.iter().any(|component| !component.is_finite()))
            .count();
        if invalid != 0 {
            warnings.push(format!(
                "skin LOD {lod} has {invalid} non-finite normals; using zero normals"
            ));
        }
    }
    warnings
}

fn inspect_skin(skin: &Skin) -> Value {
    json!({
        "name": skin.name,
        "face_count": skin.counts[0],
        "vertex_count": skin.counts[1],
        "uv_count": skin.counts[2],
        "position_indices": skin.position_indices,
        "uvs": skin.uvs,
        "uv_indices": skin.uv_indices,
        "vertices": skin.vertices.iter().map(|vertex| json!({
            "position": vertex.position,
            "normal": vertex.normal,
            "bind_position": vertex.bind_position,
            "influences": vertex.influences.iter().map(|i| json!({
                "joint": i.joint, "weight": i.weight
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

pub(super) fn write_part(
    source: &str,
    material: Material,
    skins: &[Skin],
    visible: bool,
) -> FormatResult<Converted> {
    let mut part = PartData::new(Vec::new());
    part.materials.push(material);
    part.static_normals = true;

    let mut joint_count = 0;
    let mut shadow_corners = [0; part::LOD_COUNT];
    let mut any_trimmed = false;
    for ((lod, skin), corners) in part.lods.iter_mut().zip(skins).zip(&mut shadow_corners) {
        if skin.vertices.is_empty() || (visible && skin.counts[0] >= STOCK_DRAW_FACE_LIMIT) {
            continue;
        }
        let (primitive, required_joints, trimmed) = make_primitive(skin)?;
        any_trimmed |= trimmed;
        joint_count = joint_count.max(required_joints);
        *lod = Some(vec![primitive]);
        // MAP-064 (Q-1383): the stock shadow casts the skin's first V corners (V = its vertex count), at most 3F.
        *corners = u32::try_from(skin.vertices.len().min(skin.position_indices.len()))?;
    }
    if visible {
        part.shadow_corners = Some(shadow_corners);
    }
    // The skeleton owns the authoritative inverse binds and hierarchy. These
    // unnamed nodes let a shared part address its owner's skeleton by index.
    part.joints = vec![
        PartJoint {
            name: None,
            parent: None,
            inverse_bind_matrix: part::IDENTITY
        };
        joint_count
    ];
    Ok(Converted {
        assets: vec![Asset {
            id: Target::Part.asset_id(source)?,
            kind: AssetKind::Part,
            role: Role::Client,
            bytes: part.to_glb()?,
        }],
        // MAP-064 (Q-2633): the part whose vertices kept only their 64 strongest influences.
        deviations: any_trimmed
            .then(|| DeviationNote {
                requirement: "MAP-064".into(),
                reason: format!(
                    "Q-2633: vertices with more than {MAX_INFLUENCES} influences keep the {MAX_INFLUENCES} strongest, \
                     scaled to the stored sum"
                ),
            })
            .into_iter()
            .collect(),
    })
}

/// CHR-021's limit on one vertex's influences: the engine's influence sets of four.
const MAX_INFLUENCES: usize = part::MAX_INFLUENCE_SETS * 4;

/// MAP-064 (Q-2633): a vertex's influences within CHR-021's limit. Beyond it, the 64 of greatest weight (of equal
/// ones the earlier) are kept in stored order, each multiplied by the stored sum over the kept sum.
fn kept_influences(influences: &[Influence]) -> Vec<Influence> {
    if influences.len() <= MAX_INFLUENCES {
        return influences.to_vec();
    }
    let mut order: Vec<usize> = (0..influences.len()).collect();
    order.sort_by(|&a, &b| {
        influences[b]
            .weight
            .total_cmp(&influences[a].weight)
            .then(a.cmp(&b))
    });
    let mut kept = order[..MAX_INFLUENCES].to_vec();
    kept.sort_unstable();
    let stored: f64 = influences
        .iter()
        .map(|influence| f64::from(influence.weight))
        .sum();
    let left: f64 = kept.iter().map(|&at| f64::from(influences[at].weight)).sum();
    let scale = if left == 0.0 { 1.0 } else { stored / left };
    kept.into_iter()
        .map(|at| {
            let mut influence = influences[at];
            influence.weight = (f64::from(influence.weight) * scale) as f32;
            influence
        })
        .collect()
}

fn make_primitive(skin: &Skin) -> FormatResult<(PartPrimitive, usize, bool)> {
    let mut primitive = PartPrimitive::new(Vec::new(), Vec::new(), Vec::new(), 0);
    let mut normals = Vec::new();
    let mut normal_scales = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::with_capacity(skin.position_indices.len());
    let mut corners = BTreeMap::new();
    let mut max_joint = 0;
    let mut trimmed = false;

    // Use stock corner order to assign stable vertex indices, then mirror winding.
    for (corner, &position_index) in skin.position_indices.iter().enumerate() {
        let uv_index = skin.uv_indices.get(corner).copied();
        let new_index = u32::try_from(primitive.positions.len())?;
        let index = *corners.entry((position_index, uv_index)).or_insert(new_index);
        indices.push(index);
        if index != new_index {
            continue;
        }
        let vertex = &skin.vertices[usize::from(position_index)];
        let position = if vertex.influences.is_empty() {
            vertex.position
        } else if vertex.influences.iter().all(|influence| influence.weight == 0.0) {
            // Stock sums these influences to zero. The engine leaves such a
            // vertex at POSITION, so encode the result of the stock sum.
            [0.0; 3]
        } else {
            vertex.bind_position
        };
        primitive.positions.push(coordinates::model_point(position));
        let stock_normal = if vertex.normal.iter().all(|component| component.is_finite()) {
            vertex.normal
        } else {
            [0.0; 3]
        };
        let normal = coordinates::model_direction(stock_normal).map(f64::from);
        let length = normal
            .into_iter()
            .map(|component| component * component)
            .sum::<f64>()
            .sqrt();
        normals.push(if length == 0.0 {
            [0.0, 1.0, 0.0]
        } else {
            normal.map(|component| (component / length) as f32)
        });
        normal_scales.push(length as f32);
        uvs.push(uv_index.map_or([0.0; 2], |uv| coordinates::uv(skin.uvs[usize::from(uv)])));

        // MAP-064 (Q-2633): at most 64 influences, the strongest, scaled to the stored sum.
        let influences = kept_influences(&vertex.influences);
        trimmed |= influences.len() < vertex.influences.len();
        let required_sets = influences.len().div_ceil(4);
        while primitive.joints.len() < required_sets {
            primitive.joints.push(vec![[0; 4]; index as usize]);
            primitive.weights.push(vec![[0.0; 4]; index as usize]);
        }
        let mut influences = influences.iter();
        for (joints, weights) in primitive.joints.iter_mut().zip(&mut primitive.weights) {
            let mut packed_joints = [0; 4];
            let mut packed_weights = [0.0; 4];
            for ((joint, weight), influence) in packed_joints
                .iter_mut()
                .zip(&mut packed_weights)
                .zip(&mut influences)
            {
                *joint = influence.joint;
                *weight = influence.weight;
                max_joint = max_joint.max(influence.joint);
            }
            joints.push(packed_joints);
            weights.push(packed_weights);
        }
    }
    for triangle in indices.as_chunks_mut::<3>().0 {
        *triangle = coordinates::triangle(*triangle);
    }
    primitive.normals = Some(normals);
    primitive.normal_scales = Some(normal_scales);
    primitive.uv0 = Some(uvs);
    primitive.indices = match indices
        .iter()
        .copied()
        .map(u16::try_from)
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(indices) => Indices::U16(indices),
        Err(_) => Indices::U32(indices),
    };
    Ok((primitive, usize::from(max_joint) + 1, trimmed))
}
