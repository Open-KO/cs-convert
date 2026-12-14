//! MAP-031 and MAP-052 collision geometry.

use crate::index::DataFile;

use cs_formats::{
    gltf::{self, AccessorData, AccessorSpec, CS_COLLISION, ElementType, GlbBuilder},
    mesh::collision::{self, CollisionKind},
};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::{coordinates, n3vmesh::CollisionMesh};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, DeviationNote, Format, FormatResult, Parsed},
};

pub struct CollisionFormat;

/// Keep the MAP-001 ID unless a render mesh already uses the same stem.
pub fn asset_id(index: &ClientIndex, source: &str) -> FormatResult<AssetId> {
    let default = Target::Mesh.asset_id(source)?;
    let stem = source
        .strip_suffix(".n3vmesh")
        .ok_or("invalid collision source")?;
    if ["n3mesh", "n3pmesh"]
        .iter()
        .any(|extension| index.lookup(&format!("{stem}.{extension}")).is_some())
    {
        return Ok(format!("{source}.glb").parse()?);
    }
    Ok(default)
}

impl Format for CollisionFormat {
    type Data = CollisionMesh;
    const KIND: &'static str = "n3vmesh";
    const EXTENSIONS: &'static [&'static str] = &["n3vmesh"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        // Owners declare collision references. Use --all for unreferenced volumes.
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = CollisionMesh::read(file)?;
        let mut parsed = Parsed {
            data,
            references: Vec::new(),
            known_defects: Vec::new(),
        };
        if parsed.data.oversized_name {
            parsed
                .known_defects
                .push("oversized collision object name header ignored".into());
        }
        Ok(parsed)
    }

    fn convert(
        &self,
        source: &str,
        data: &Self::Data,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let mut builder = GlbBuilder::new();
        let node = append_collision(&mut builder, data, CollisionKind::Solid)?;
        set_scene(&mut builder, node);
        let id = asset_id(context.index, source)?;
        let deviations = (id != Target::Mesh.asset_id(source)?)
            .then(|| DeviationNote {
                requirement: "MAP-001".into(),
                reason: "kept the collision source extension to distinguish it from a render mesh".into(),
            })
            .into_iter()
            .collect();
        Ok(Converted {
            assets: vec![Asset {
                id,
                kind: AssetKind::Mesh,
                role: Role::Client,
                bytes: collision::finish_glb(builder)?,
            }],
            deviations,
        })
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(json!({
            "kind": Self::KIND,
            "name": data.name,
            "oversized_name": data.oversized_name,
            "vertex_count": data.positions.len(),
            "positions": data.positions,
            "index_count": data.indices.len(),
            "indices": data.indices,
        }))
    }
}

pub(crate) fn append_collision(
    builder: &mut GlbBuilder,
    data: &CollisionMesh,
    kind: CollisionKind,
) -> FormatResult<u32> {
    if data.positions.is_empty() {
        return Err("empty collision mesh cannot be represented in a CS collision GLB".into());
    }
    let positions = data
        .positions
        .iter()
        .copied()
        .flat_map(coordinates::point)
        .collect();
    let position = builder.add_accessor(
        AccessorSpec::new(AccessorData::F32(positions), ElementType::Vec3)
            .vertex()
            .bounds(),
    )?;
    let indices = if data.indices.is_empty() {
        // glTF reserves the maximum component value for primitive restart.
        if data.positions.len() <= usize::from(u16::MAX) {
            AccessorData::U16(triangle_indices(0..u16::try_from(data.positions.len())?))
        } else {
            AccessorData::U32(triangle_indices(0..u32::try_from(data.positions.len())?))
        }
    } else if data.indices.contains(&u16::MAX) {
        let indices = data.indices.iter().copied().map(u32::from);
        AccessorData::U32(triangle_indices(indices))
    } else {
        AccessorData::U16(triangle_indices(data.indices.iter().copied()))
    };
    let index = builder.add_accessor(AccessorSpec::new(indices, ElementType::Scalar).index())?;
    let mut primitive = gltf::Primitive::default();
    primitive.attributes.insert("POSITION".into(), position);
    primitive.indices = Some(index);
    primitive.extensions.insert(CS_COLLISION.into(), kind.to_json());

    let doc = builder.document_mut();
    let mut mesh = gltf::Mesh::default();
    mesh.name = (!data.name.is_empty()).then(|| data.name.clone());
    mesh.primitives.push(primitive);
    let mut node = gltf::Node::default();
    node.mesh = Some(doc.meshes.len().try_into()?);
    let node_index = doc.nodes.len().try_into()?;
    doc.meshes.push(mesh);
    doc.nodes.push(node);
    Ok(node_index)
}

fn triangle_indices<T: Copy>(mut indices: impl Iterator<Item = T>) -> Vec<T> {
    let mut swapped = Vec::with_capacity(indices.size_hint().0);
    while let (Some(a), Some(b), Some(c)) = (indices.next(), indices.next(), indices.next()) {
        swapped.extend(coordinates::triangle([a, b, c]));
    }
    swapped
}

pub(crate) fn set_scene(builder: &mut GlbBuilder, root: u32) {
    let mut scene = gltf::Scene::default();
    scene.nodes.push(root);
    let doc = builder.document_mut();
    doc.scenes.push(scene);
    doc.scene = Some(0);
}
