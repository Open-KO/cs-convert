//! MAP-030, MAP-031, MAP-040 and MAP-041 mesh and classic material conversion.

use crate::index::DataFile;

use cs_formats::{
    gltf::{
        self, AccessorData, AccessorSpec, CS_MATERIAL, CS_PROGRESSIVE_MESH, ElementType, GlbBuilder,
        json::{Object, Value as GltfValue},
        meshopt::{MeshoptFilter, MeshoptMode},
    },
    mesh::{
        self, Address, AlphaSource, Blend, BlendFactor, ColourOp, Material, MipFilter, SecondStage,
        SortGroup, Texture2Mode, Texture2Uv, TextureSource,
    },
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    coordinates,
    meshes::{Vertex, material::Material as StockMaterial, n3mesh::PlainMesh, n3pmesh::ProgressiveMesh},
};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed, Registry},
};

pub fn register(registry: &mut Registry) -> FormatResult<()> {
    registry.register(Plain)?;
    registry.register(Progressive)
}

struct Plain;
struct Progressive;

impl Format for Plain {
    type Data = PlainMesh;
    const KIND: &'static str = "n3mesh";
    const EXTENSIONS: &'static [&'static str] = &["n3mesh"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        // Reached through cloak plugs (51b §5.5).
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = PlainMesh::read(file)?;
        let mut known_defects = Vec::new();
        if data.exceeds_stock_warning_threshold() {
            known_defects.push("plain mesh exceeds the stock vertex or index warning threshold".into());
        }
        Ok(Parsed {
            data,
            references: Vec::new(),
            known_defects,
        })
    }

    fn convert(&self, source: &str, data: &Self::Data, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        // MAP-067 (Q-2186): the older cloak grid is stored with its top row first; CHR-040 takes it bottom first.
        match crate::plug::older_cloak_bottom_first(data) {
            Some(grid) => converted(source, write_plain(&grid, &Material::default())?),
            None => converted(source, write_plain(data, &Material::default())?),
        }
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(json!({
            "kind": Self::KIND,
            "vertex_count": data.vertices.len(),
            "vertices": inspect_vertices(&data.vertices),
            "index_count": data.indices.len(),
            "indices": data.indices,
        }))
    }
}

impl Format for Progressive {
    type Data = ProgressiveMesh;
    const KIND: &'static str = "n3pmesh";
    const EXTENSIONS: &'static [&'static str] = &["n3pmesh"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        // Reached through shape parts, character plugs and effects (51a §4.1).
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = ProgressiveMesh::read(file)?;
        let mut known_defects = Vec::new();
        if data.negative_positions_starts != 0 {
            known_defects.push(format!(
                "{} negative progressive positions_start fields set to zero as on stock load",
                data.negative_positions_starts,
            ));
        }
        Ok(Parsed {
            data,
            references: Vec::new(),
            known_defects,
        })
    }

    fn convert(&self, source: &str, data: &Self::Data, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        converted(source, write_progressive(data, &Material::default())?)
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        let records: Vec<_> = data
            .records
            .iter()
            .map(|record| {
                json!({
                    "indices_delta": record.indices_delta,
                    "positions_count": record.positions_count,
                    "vertices_delta": record.vertices_delta,
                    "positions_start": record.positions_start,
                    "collapse_target": record.collapse_target,
                    "must_continue": record.must_continue,
                })
            })
            .collect();
        let lod: Vec<_> = data
            .lod
            .iter()
            .map(|entry| {
                json!({
                    "distance_value": entry.distance_value,
                    "vertex_count": entry.vertex_count,
                })
            })
            .collect();
        Ok(json!({
            "kind": Self::KIND,
            "name": data.name,
            "record_count": records.len(),
            "change_count": data.index_positions.len(),
            "max_vertices": data.vertices.len(),
            "max_indices": data.indices.len(),
            "min_vertices": data.min_vertices,
            "min_indices": data.min_indices,
            "vertices": inspect_vertices(&data.vertices),
            "indices": data.indices,
            "records": records,
            "index_positions": data.index_positions,
            "lod_count": lod.len(),
            "lod_table": lod,
            "negative_positions_starts": data.negative_positions_starts,
        }))
    }
}

fn inspect_vertices(vertices: &[Vertex]) -> Vec<Value> {
    vertices
        .iter()
        .map(|v| json!({"position": v.position, "normal": v.normal, "uv": v.uv}))
        .collect()
}

fn converted(source: &str, bytes: Vec<u8>) -> FormatResult<Converted> {
    Ok(Converted {
        assets: vec![Asset {
            id: Target::Mesh.asset_id(source)?,
            kind: AssetKind::Mesh,
            role: Role::Client,
            bytes,
        }],
        ..Converted::default()
    })
}

/// Write a plain mesh with the material selected by its owner.
pub fn write_plain(mesh: &PlainMesh, material: &Material) -> FormatResult<Vec<u8>> {
    write_mesh(&mesh.vertices, &mesh.indices, None, material)
}

/// Write a progressive mesh with the material selected by its owner.
pub fn write_progressive(mesh: &ProgressiveMesh, material: &Material) -> FormatResult<Vec<u8>> {
    write_mesh(&mesh.vertices, &mesh.indices, Some(mesh), material)
}

pub(crate) fn append_progressive(
    builder: &mut GlbBuilder,
    mesh: &ProgressiveMesh,
    material: &Material,
) -> FormatResult<u32> {
    append_mesh(builder, &mesh.vertices, &mesh.indices, Some(mesh), material)
}

fn write_mesh(
    vertices: &[Vertex],
    indices: &[u16],
    progressive: Option<&ProgressiveMesh>,
    material: &Material,
) -> FormatResult<Vec<u8>> {
    let mut builder = GlbBuilder::new();
    let mesh = append_mesh(&mut builder, vertices, indices, progressive, material)?;
    let doc = builder.document_mut();
    let mut node = gltf::Node::default();
    node.mesh = Some(mesh);
    doc.nodes.push(node);
    let mut scene = gltf::Scene::default();
    scene.nodes.push(0);
    doc.scenes.push(scene);
    doc.scene = Some(0);

    // The pipeline runs cs_formats::mesh::validate before publishing this asset.
    Ok(builder.finish()?)
}

fn append_mesh(
    builder: &mut GlbBuilder,
    vertices: &[Vertex],
    indices: &[u16],
    progressive: Option<&ProgressiveMesh>,
    material: &Material,
) -> FormatResult<u32> {
    if vertices.is_empty() || indices.is_empty() {
        return Err("indexed mesh has no vertices or triangles".into());
    }

    let (triangles, remainder) = indices.as_chunks::<3>();
    if !remainder.is_empty() {
        return Err("indices do not form a triangle list".into());
    }

    let mut positions = Vec::with_capacity(vertices.len() * 3);
    let mut normals = Vec::with_capacity(vertices.len() * 3);
    let mut scales = Vec::with_capacity(vertices.len());
    let mut uvs = Vec::with_capacity(vertices.len() * 2);
    for vertex in vertices {
        positions.extend(coordinates::model_point(vertex.position));
        uvs.extend(coordinates::uv(vertex.uv));
        let normal = coordinates::model_direction(vertex.normal).map(f64::from);
        let length = normal.into_iter().map(|value| value * value).sum::<f64>().sqrt();
        let unit = if length == 0.0 {
            [0.0, 1.0, 0.0]
        } else {
            normal.map(|value| (value / length) as f32)
        };
        normals.extend(unit);
        scales.push(length as f32);
    }

    let mut primitive = gltf::Primitive::default();
    for (semantic, values, element_type) in [
        ("POSITION", positions, ElementType::Vec3),
        ("NORMAL", normals, ElementType::Vec3),
        (mesh::CS_NORMAL_SCALE, scales, ElementType::Scalar),
        ("TEXCOORD_0", uvs, ElementType::Vec2),
    ] {
        let mut spec = AccessorSpec::new(AccessorData::F32(values), element_type)
            .vertex()
            .meshopt(MeshoptMode::Attributes, MeshoptFilter::None);
        if semantic == "POSITION" {
            spec = spec.bounds();
        }
        primitive
            .attributes
            .insert(semantic.into(), builder.add_accessor(spec)?);
    }

    let indices = triangles
        .iter()
        .copied()
        .flat_map(coordinates::triangle)
        .collect();
    primitive.indices = Some(
        builder.add_accessor(
            AccessorSpec::new(AccessorData::U16(indices), ElementType::Scalar)
                .index()
                .meshopt(MeshoptMode::Indices, MeshoptFilter::None),
        )?,
    );
    if let Some(progressive) = progressive {
        primitive.extensions.insert(
            CS_PROGRESSIVE_MESH.into(),
            progressive_extension(builder, progressive)?,
        );
        builder.require_extension(CS_PROGRESSIVE_MESH);
    }
    primitive.material = Some(builder.document().materials.len().try_into()?);
    builder.require_extension(CS_MATERIAL);

    let doc = builder.document_mut();
    let mut gltf_material = gltf::Material::default();
    gltf_material
        .extensions
        .insert(CS_MATERIAL.into(), material.to_json());
    doc.materials.push(gltf_material);
    let mut mesh = gltf::Mesh::default();
    mesh.name = progressive
        .map(|mesh| mesh.name.clone())
        .filter(|name| !name.is_empty());
    mesh.primitives.push(primitive);
    let index = doc.meshes.len().try_into()?;
    doc.meshes.push(mesh);
    Ok(index)
}

fn progressive_extension(builder: &mut GlbBuilder, source: &ProgressiveMesh) -> FormatResult<GltfValue> {
    let steps = source
        .records
        .iter()
        .map(|record| {
            Ok(mesh::Step {
                indices_added: i32::try_from(record.indices_delta)?,
                vertices_added: i32::try_from(record.vertices_delta)?,
                positions_start: u32::try_from(record.positions_start)?,
                positions_count: u32::try_from(record.positions_count)?,
                collapse_target: u32::from(record.collapse_target),
                must_continue: record.must_continue,
            })
        })
        .collect::<FormatResult<Vec<_>>>()?;
    let positions = source
        .index_positions
        .iter()
        .map(|&position| {
            let remapped =
                coordinates::triangle_index_position(position).ok_or("progressive position overflow")?;
            Ok(u32::try_from(remapped)?)
        })
        .collect::<FormatResult<Vec<_>>>()?;
    let lod: Vec<_> = source
        .lod
        .iter()
        .map(|entry| mesh::LodEntry {
            distance_value: entry.distance_value,
            vertex_count: entry.vertex_count,
        })
        .collect();

    let mut extension = Object::from([
        (
            "min_vertices".into(),
            GltfValue::uint(source.min_vertices.try_into()?),
        ),
        (
            "min_indices".into(),
            GltfValue::uint(source.min_indices.try_into()?),
        ),
    ]);
    for (name, words) in [
        ("steps", mesh::steps_to_words(&steps)),
        ("positions", positions),
        ("lod", mesh::lod_to_words(&lod)),
    ] {
        if !words.is_empty() {
            let accessor = builder.add_accessor(
                AccessorSpec::new(AccessorData::U32(words), ElementType::Scalar)
                    .meshopt(MeshoptMode::Attributes, MeshoptFilter::None),
            )?;
            extension.insert(name.into(), GltfValue::uint(accessor.into()));
        }
    }
    Ok(GltfValue::Object(extension))
}

/// The owner controls which flags and colour operations apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialOwner {
    ShapePart,
    CharacterPartOrPlug,
}

/// MAP-040 and MAP-041 apply the stored operation only to opaque shape parts.
pub(crate) fn shape_colour_op(stock: &StockMaterial) -> Option<ColourOp> {
    if stock.render_flags & 1 != 0 {
        return Some(ColourOp::Modulate);
    }
    Some(match (stock.colour_op, stock.colour_arg1, stock.colour_arg2) {
        (4, 0 | 1, 2) => ColourOp::Modulate,
        (4, 2, 2) => ColourOp::TextureSquared,
        (4, 3, 2) | (2, 2, _) | (3, _, 2) => ColourOp::Texture,
        (5, _, _) => ColourOp::Modulate2x,
        (7 | 18, _, _) => ColourOp::Add,
        (8, _, _) => ColourOp::AddSigned,
        (25, 2, 0) => ColourOp::ModulateAdd,
        (0 | 1, _, _) | (2, 0, _) => ColourOp::Diffuse,
        _ => return None,
    })
}

/// Construct the engine's classic material from an owning stock record.
/// Texture paths are client-relative; callers resolve owner-specific and missing
/// references first. Empty frame slots keep their position in the flipbook.
pub fn map_material(
    stock: &StockMaterial,
    owner: MaterialOwner,
    texture_paths: &[Option<&str>],
    fps: f32,
) -> FormatResult<Material> {
    if texture_paths.len() > mesh::MAX_TEXTURE_FRAMES {
        return Err("material exceeds the texture frame limit".into());
    }
    let frames = texture_paths
        .iter()
        .map(|path| {
            path.filter(|path| !path.is_empty())
                .map(|path| Target::Texture.asset_id(path).map(|id| id.to_string()))
                .transpose()
        })
        .collect::<FormatResult<Vec<_>>>()?;
    let texture = match frames.as_slice() {
        [] | [None] => TextureSource::None,
        [Some(id)] => TextureSource::Single(id.clone()),
        _ => TextureSource::Frames { fps, frames },
    };
    let flag = |bit: u32| stock.render_flags & bit != 0;
    let shape = owner == MaterialOwner::ShapePart;
    let blended = flag(0x1);
    let mut material = Material::default();
    material.diffuse = stock.diffuse;
    material.ambient = stock.ambient;
    material.specular = stock.specular;
    material.emissive = stock.emissive;
    material.specular_power = stock.specular_power;
    material.lit = !flag(0x40);
    material.fog = !flag(0x2);
    material.two_sided = flag(0x4);
    material.texture = texture;
    if blended {
        material.blend = Blend::Factors {
            src: blend_factor(stock.source_blend)?,
            dst: blend_factor(stock.dest_blend)?,
        };
    }
    if shape {
        material.colour_op = shape_colour_op(stock).unwrap_or(ColourOp::Modulate);
        if flag(0x1000) {
            material.sort_group = SortGroup::First;
        }
        if blended {
            material.diffuse = [1.0; 4];
            material.ambient = [0.5; 4];
            material.specular = [0.0; 4];
            material.emissive = [0.0; 4];
            material.specular_power = 0.0;
            material.mip_filter = flag(0x10).then_some(MipFilter::Point);
            if flag(0x80) {
                material.alpha_source = AlphaSource::VertexTimesTexture;
            }
            material.depth_write = !flag(0x100);
            material.address = flag(0x200).then_some(Address::Clamp);
            material.depth_test = !flag(0x400);
        }
    } else {
        material.emissive = [0.0, 0.0, 0.0, stock.diffuse[3]];
        if flag(0x800)
            && let TextureSource::Single(id) = &material.texture
        {
            // The renderer gates reflection by the profile switch.
            material.texture2 = Some(SecondStage {
                texture: id.clone(),
                mode: Texture2Mode::Modulate2x,
                uv: Texture2Uv::Reflection,
            });
        }
    }
    Material::from_json(&material.to_json()).map_err(Into::into)
}

fn blend_factor(code: u32) -> FormatResult<BlendFactor> {
    Ok(match code {
        1 => BlendFactor::Zero,
        2 => BlendFactor::One,
        3 => BlendFactor::SrcColour,
        4 => BlendFactor::InvSrcColour,
        5 => BlendFactor::SrcAlpha,
        6 => BlendFactor::InvSrcAlpha,
        7 => BlendFactor::DstAlpha,
        8 => BlendFactor::InvDstAlpha,
        9 => BlendFactor::DstColour,
        10 => BlendFactor::InvDstColour,
        _ => return Err("stock blend factor has no CS_material equivalent".into()),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cs_formats::mesh::{
        Blend, BlendFactor, ColourOp, MeshAsset, PrimitiveData,
        collision::{CollisionAsset, CollisionKind},
    };
    use ko_formats::meshes::{material::Material as StockMaterial, n3pmesh::ProgressiveMesh};

    use super::{MaterialOwner, Plain, Progressive, map_material};
    use crate::{
        collision::CollisionFormat,
        plugin::RegisteredFormat,
        test_support::{Client, Parsed},
    };

    fn words<T: Copy>(bytes: &mut Vec<u8>, values: &[T], encode: fn(T) -> [u8; 4]) {
        bytes.extend(values.iter().copied().flat_map(encode));
    }

    /// Stock vertices (51a §2): position, normal, UV; vertex 1 has a zero normal, the others length 0.25.
    fn vertices(bytes: &mut Vec<u8>, count: i32) {
        for n in 0..count {
            let normal = if n == 1 { [0.0; 3] } else { [0.0, 0.0, 0.25] };
            let values: Vec<f32> = [n as f32, 2.0, 3.0]
                .into_iter()
                .chain(normal)
                .chain([0.25, 0.75])
                .collect();
            words(bytes, &values, f32::to_le_bytes);
        }
    }

    /// A `.n3pmesh` (51a §4) of 7 vertices: a 3-vertex, 3-index lowest level, three steps (the first with a
    /// negative `positions_start`), the index-position list and a two-entry LOD table.
    fn progressive() -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, &[9, 0, 0, 0], i32::to_le_bytes);
        bytes.truncate(4);
        bytes.extend(b"synthetic");
        words(&mut bytes, &[3, 3, 7, 12, 3, 3], i32::to_le_bytes);
        vertices(&mut bytes, 7);
        bytes.extend(
            [0_u16, 1, 2, 0, 2, 1, 0, 2, 1, 0, 1, 2]
                .into_iter()
                .flat_map(u16::to_le_bytes),
        );
        for (fields, must_continue) in [([3, 1, 1, -4, 2], 0), ([3, 1, 2, 1, 1], 73), ([3, 1, 1, 2, 1], 0)] {
            words(&mut bytes, &fields, i32::to_le_bytes);
            bytes.extend([must_continue, 27, 88, 255]);
        }
        words(&mut bytes, &[4, 8, 10, 2], i32::to_le_bytes);
        words(&mut bytes, &[1.0], f32::to_le_bytes);
        words(&mut bytes, &[7], i32::to_le_bytes);
        words(&mut bytes, &[5.0], f32::to_le_bytes);
        words(&mut bytes, &[3], i32::to_le_bytes);
        bytes
    }

    fn convert(client: &Client, format: &dyn RegisteredFormat, path: &str) -> Vec<u8> {
        let index = client.index();
        let mut parsed = Parsed::default();
        parsed.read(&index, format, path);
        let (converted, _) = parsed.convert(&index, format, path, &BTreeMap::new()).unwrap();
        let [asset] = converted.assets.as_slice() else {
            panic!("one asset")
        };
        asset.bytes.clone()
    }

    fn primitive(asset: &MeshAsset) -> &PrimitiveData {
        let [mesh] = asset.meshes() else {
            panic!("one mesh")
        };
        &mesh.primitives[0]
    }

    /// MAP-030: vertices to `POSITION`, `NORMAL` (unit, with the length in `_CS_NORMAL_SCALE`; a zero normal is
    /// (0, 1, 0) with scale 0) and `TEXCOORD_0`; the lowest-detail indices, steps, index positions and LOD table in
    /// `CS_progressive_mesh`, a negative `positions_start` written as 0. MAP-031: `.n3mesh` → a plain mesh and
    /// `.n3vmesh` → a solid `CS_collision` mesh. Both through the stock readers and the registered formats.
    #[test]
    fn map_030_031_stock_meshes_to_gltf() {
        let client = Client::new();
        client.file("demo/steps.n3pmesh", progressive());
        let mut plain = Vec::new();
        words(&mut plain, &[3], i32::to_le_bytes);
        vertices(&mut plain, 3);
        words(&mut plain, &[3], i32::to_le_bytes);
        plain.extend([0_u16, 1, 2].into_iter().flat_map(u16::to_le_bytes));
        client.file("demo/plane.n3mesh", &plain);
        let mut solid = 0_i32.to_le_bytes().to_vec();
        words(&mut solid, &[3], i32::to_le_bytes);
        words(
            &mut solid,
            &[0.0, 0.0, 2.0, 1.0, 0.0, 2.0, 0.0, 1.0, 2.0],
            f32::to_le_bytes,
        );
        words(&mut solid, &[0], i32::to_le_bytes);
        client.file("demo/walls.n3vmesh", &solid);

        let stock = ProgressiveMesh::from_slice(&progressive()).unwrap();
        let asset = MeshAsset::from_slice(&convert(&client, &Progressive, "demo/steps.n3pmesh")).unwrap();
        let output = primitive(&asset);
        // MAP-010's model-frame (X) mirror on positions and normals.
        assert_eq!(output.positions.len(), 7);
        assert_eq!(output.positions[0], [0.0, 2.0, 3.0]);
        assert_eq!(output.positions[6], [-6.0, 2.0, 3.0]);
        let normals = output.normals.as_ref().unwrap();
        assert_eq!(normals[..2], [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0]]);
        assert_eq!(output.normal_scales.as_ref().unwrap()[..3], [0.25, 0.0, 0.25]);
        assert!(output.uv0.as_ref().unwrap().iter().all(|uv| *uv == [0.25, 0.75]));
        let details = output.progressive.as_ref().unwrap();
        assert_eq!(details.steps().len(), stock.records.len());
        for (step, record) in details.steps().iter().zip(&stock.records) {
            assert_eq!(step.indices_added as usize, record.indices_delta);
            assert_eq!(step.vertices_added as usize, record.vertices_delta);
            assert_eq!(step.positions_count as usize, record.positions_count);
            assert_eq!(step.collapse_target, u32::from(record.collapse_target));
            assert_eq!(step.must_continue, record.must_continue);
        }
        assert_eq!(details.steps()[0].positions_start, 0);
        assert_eq!(details.steps()[1].positions_start, 1);
        assert!(details.steps()[1].must_continue);
        assert_eq!(details.positions().len(), stock.index_positions.len());
        assert_eq!(
            details
                .lod()
                .iter()
                .map(|lod| (lod.distance_value, lod.vertex_count))
                .collect::<Vec<_>>(),
            [(1.0, 7), (5.0, 3)]
        );
        assert_eq!(details.lowest().vertex_count(), 3);

        let asset = MeshAsset::from_slice(&convert(&client, &Plain, "demo/plane.n3mesh")).unwrap();
        let output = primitive(&asset);
        assert!(output.progressive.is_none());
        assert_eq!(output.positions[1], [-1.0, 2.0, 3.0]);
        assert_eq!(output.normal_scales.as_ref().unwrap()[..2], [0.25, 0.0]);

        let collision =
            CollisionAsset::from_slice(&convert(&client, &CollisionFormat, "demo/walls.n3vmesh")).unwrap();
        let mesh = collision.meshes().next().unwrap();
        assert_eq!(mesh.kind, CollisionKind::Solid);
        // The world (Z) mirror (MAP-010).
        assert_eq!(mesh.geometry.primitives[0].positions[1], [1.0, 0.0, -2.0]);
    }

    /// MAP-041: a blended shape part gets the stock fixed default material: diffuse white, ambient half of it,
    /// specular and emissive zero, `colour_op = modulate`, whatever the record stores. An opaque part keeps its own.
    #[test]
    fn map_041_blended_shape_parts_take_the_default_material() {
        let mut bytes = Vec::new();
        words(&mut bytes, &[0.25_f32; 17], f32::to_le_bytes);
        words(&mut bytes, &[5_u32, 0, 2, 0x1, 5, 6], u32::to_le_bytes);
        let mut stock = StockMaterial::from_slice(&bytes).unwrap();
        let blended = map_material(&stock, MaterialOwner::ShapePart, &[], 0.0).unwrap();
        assert_eq!(
            (
                blended.diffuse,
                blended.ambient,
                blended.specular,
                blended.emissive
            ),
            ([1.0; 4], [0.5; 4], [0.0; 4], [0.0; 4])
        );
        assert_eq!(blended.colour_op, ColourOp::Modulate);
        assert_eq!(
            blended.blend,
            Blend::Factors {
                src: BlendFactor::SrcAlpha,
                dst: BlendFactor::InvSrcAlpha
            }
        );
        stock.render_flags = 0;
        let opaque = map_material(&stock, MaterialOwner::ShapePart, &[], 0.0).unwrap();
        assert_eq!(
            (opaque.diffuse, opaque.ambient, opaque.emissive),
            ([0.25; 4], [0.25; 4], [0.25; 4])
        );
        assert_eq!(opaque.colour_op, ColourOp::Modulate2x);
    }
}
