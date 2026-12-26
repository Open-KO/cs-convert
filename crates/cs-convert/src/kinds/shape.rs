//! MAP-050 to MAP-054 shape conversion.

use crate::index::DataFile;

use cs_formats::{
    gltf::{
        self, AccessorData, AccessorSpec, CS_MATERIAL, CS_PART, CS_SHAPE, ElementType, GlbBuilder, TargetPath,
    },
    mesh::{Material, collision::CollisionKind},
    shape::{self, FaceAxis, PartBehavior, ShapeRoot, Sway},
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    coordinates,
    meshes::n3pmesh::ProgressiveMesh,
    n3shape::{Part, Shape, Track, Transform},
    n3vmesh::CollisionMesh,
};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    collision::{append_collision, set_scene},
    index::ClientIndex,
    mesh::{MaterialOwner, append_progressive, map_material, shape_colour_op},
    plugin::{ConversionContext, Converted, DeviationNote, Format, FormatResult, Parsed},
    texture::referenced_asset_id,
};

/// Bridge to the progressive mesh and classic material converters. Append the part's
/// mesh to the supplied builder and return its mesh index. Return `None` for an
/// unavailable mesh. Texture references are already resolved relative to the owner.
pub trait PartMeshWriter: Send + Sync + 'static {
    fn append_part(
        &self,
        builder: &mut GlbBuilder,
        context: &ConversionContext<'_>,
        part: &Part,
        mesh: &str,
        textures: &[String],
    ) -> FormatResult<Option<u32>>;
}

pub struct ProgressivePartMeshes;

impl PartMeshWriter for ProgressivePartMeshes {
    fn append_part(
        &self,
        builder: &mut GlbBuilder,
        context: &ConversionContext<'_>,
        part: &Part,
        mesh: &str,
        textures: &[String],
    ) -> FormatResult<Option<u32>> {
        let Some(mesh) = context.reference::<ProgressiveMesh>(mesh) else {
            return Ok(None);
        };
        let ids = textures
            .iter()
            .map(|texture| referenced_asset_id(context, texture, None))
            .collect::<FormatResult<Vec<_>>>()?;
        let paths: Vec<_> = ids.iter().map(|id| id.as_ref().map(|id| id.as_str())).collect();
        let material = map_material(&part.material, MaterialOwner::ShapePart, &paths, part.texture_fps)?;
        Ok(Some(append_progressive(builder, mesh, &material)?))
    }
}

#[derive(Default)]
pub struct ShapeFormat {
    parts: Option<Box<dyn PartMeshWriter>>,
}

impl ShapeFormat {
    pub fn with_part_meshes(writer: impl PartMeshWriter) -> Self {
        Self {
            parts: Some(Box::new(writer)),
        }
    }
}

/// 51d §3.5: a standalone shape file with no drawable part has nothing to draw, with a collision or climb mesh or
/// without (Q-2303, Q-2311); a placement carries its own copy of the shapes it places.
pub(crate) fn draws_nothing(shape: &Shape) -> bool {
    shape.parts.is_empty()
}

impl Format for ShapeFormat {
    type Data = Shape;
    const KIND: &'static str = "n3shape";
    const EXTENSIONS: &'static [&'static str] = &["n3shape"];

    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        // Direct resources named by 51d (birds and ground cover) and 51j (target marker).
        // The table, zone and effect readers supply any additional roots.
        [
            "misc/co_targetsymbol.n3shape",
            "misc/obj_co_eagle.n3shape",
            "misc/grasses0.n3shape",
            "misc/grasses1.n3shape",
            "misc/grasses2.n3shape",
            "misc/grasses3.n3shape",
            "misc/grasses4.n3shape",
            "misc/itembox.n3shape", // MAP-424
        ]
        .into_iter()
        .filter_map(|reference| Some(index.lookup(reference)?.key().to_owned()))
        .collect()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        self.read_named("", file)
    }

    fn read_named(&self, source: &str, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = Shape::read(file)?;
        let mut references = vec![data.collision_mesh.clone(), data.climb_mesh.clone()];
        for part in &data.parts {
            references.push(part_reference(source, &part.mesh));
            references.extend(part.textures.iter().map(|name| part_reference(source, name)));
        }
        references.retain(|reference| !reference.is_empty());
        let mut known_defects = Vec::new();
        if data.transform.oversized_name {
            known_defects.push("oversized shape object name header ignored".into());
        }
        if data.placement.fields_present < 5 {
            known_defects.push("missing legacy shape placement fields defaulted to zero".into());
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
        data: &Self::Data,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        // 51d §3.5 (Q-2303, Q-2311): a shape file with nothing to draw is left out; the pipeline reports it.
        if draws_nothing(data) {
            return Ok(Converted {
                assets: Vec::new(),
                deviations: Vec::new(),
            });
        }
        let mut material_fallbacks = 0;
        let bytes = write_shape(
            data,
            context.reference(&data.collision_mesh),
            context.reference(&data.climb_mesh),
            |builder, part| {
                let mesh = part_reference(source, &part.mesh);
                let textures = part
                    .textures
                    .iter()
                    .map(|name| part_reference(source, name))
                    .collect::<Vec<_>>();
                if let Some(adapter) = &self.parts {
                    material_fallbacks += usize::from(shape_colour_op(&part.material).is_none());
                    adapter.append_part(builder, context, part, &mesh, &textures)
                } else if context.index.lookup(&mesh).is_none() {
                    Ok(None)
                } else {
                    Err("shape part conversion requires the progressive mesh adapter".into())
                }
            },
        )?;
        let mut deviations = Vec::new();
        if material_fallbacks > 0 {
            deviations.push(DeviationNote {
                requirement: "MAP-040".into(),
                reason: format!(
                    "{material_fallbacks} parts use modulate for an unsupported material colour operation"
                ),
            });
        }
        if has_non_unit_rotation(&data.transform) {
            deviations.push(DeviationNote {
                requirement: "MAP-092".into(),
                reason: "shape rotation quaternions normalised for CS evaluation".into(),
            });
        }
        Ok(Converted {
            assets: vec![Asset {
                id: Target::Shape.asset_id(source)?,
                kind: AssetKind::Mesh,
                role: Role::Client,
                bytes,
            }],
            deviations,
        })
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        let t = &data.transform;
        let p = &data.placement;
        let parts: Vec<_> = data.parts.iter().map(|part| {
            let m = &part.material;
            json!({
                "pivot": part.pivot,
                "mesh": part.mesh,
                "material": {
                    "diffuse": m.diffuse, "ambient": m.ambient, "specular": m.specular,
                    "emissive": m.emissive, "specular_power": m.specular_power,
                    "colour_op": m.colour_op, "colour_arg1": m.colour_arg1, "colour_arg2": m.colour_arg2,
                    "render_flags": m.render_flags, "source_blend": m.source_blend, "dest_blend": m.dest_blend,
                },
                "texture_fps": part.texture_fps,
                "textures": part.textures,
            })
        }).collect();
        Ok(json!({
            "kind": Self::KIND,
            "transform": {
                "name": t.name, "oversized_name": t.oversized_name,
                "position": t.position, "rotation": t.rotation, "scale": t.scale,
                "position_track": inspect_track(t.position_track.as_ref()),
                "rotation_track": inspect_track(t.rotation_track.as_ref()),
                "scale_track": inspect_track(t.scale_track.as_ref()),
            },
            "collision_mesh": data.collision_mesh,
            "climb_mesh": data.climb_mesh,
            "parts": parts,
            "placement": {
                "affiliation": p.affiliation, "event_id": p.event_id, "event_type": p.event_type,
                "npc_id": p.npc_id, "npc_state": p.npc_state, "fields_present": p.fields_present,
            },
        }))
    }
}

fn inspect_track<const N: usize>(track: Option<&Track<N>>) -> Value
where
    [f32; N]: serde::Serialize,
{
    track.map_or(
        Value::Null,
        |track| json!({ "keys_per_second": track.keys_per_second, "keys": track.keys }),
    )
}

pub(crate) fn part_reference(source: &str, reference: &str) -> String {
    if !reference.is_empty()
        && source.starts_with("fx/")
        && let Some((directory, _)) = source.rsplit_once('/')
    {
        let basename = reference.rsplit(['/', '\\']).next().unwrap_or_default();
        format!("{directory}/{basename}")
    } else {
        reference.to_owned()
    }
}

/// Write a shape with meshes embedded by its owning converter.
pub fn write_shape(
    data: &Shape,
    collision: Option<&CollisionMesh>,
    climb: Option<&CollisionMesh>,
    append_part: impl FnMut(&mut GlbBuilder, &Part) -> FormatResult<Option<u32>>,
) -> FormatResult<Vec<u8>> {
    write_shape_with_root(
        data,
        collision,
        climb,
        rotation(data.transform.rotation),
        append_part,
    )
}

/// Write a shape shared by zone objects whose placement carries the half turn H (MAP-133, Q-1047): the stock
/// transform must be the identity, and the root is written as the identity too.
pub(crate) fn write_object_shape(
    data: &Shape,
    collision: Option<&CollisionMesh>,
    climb: Option<&CollisionMesh>,
    append_part: impl FnMut(&mut GlbBuilder, &Part) -> FormatResult<Option<u32>>,
) -> FormatResult<Vec<u8>> {
    let t = &data.transform;
    if t.position != [0.0; 3]
        || t.rotation != [0.0, 0.0, 0.0, 1.0]
        || t.scale != [1.0; 3]
        || t.position_track.is_some()
        || t.rotation_track.is_some()
        || t.scale_track.is_some()
    {
        return Err("a shared object shape must have an identity root".into());
    }
    write_shape_with_root(data, collision, climb, [0.0, 0.0, 0.0, 1.0], append_part)
}

fn write_shape_with_root(
    data: &Shape,
    collision: Option<&CollisionMesh>,
    climb: Option<&CollisionMesh>,
    root_rotation: [f32; 4],
    mut append_part: impl FnMut(&mut GlbBuilder, &Part) -> FormatResult<Option<u32>>,
) -> FormatResult<Vec<u8>> {
    let t = &data.transform;
    let mut builder = GlbBuilder::new();
    let mut root = gltf::Node::default();
    root.name = (!t.name.is_empty()).then(|| t.name.clone());
    root.translation = Some(coordinates::point(t.position));
    root.rotation = Some(root_rotation);
    root.scale = Some(t.scale);
    builder.document_mut().nodes.push(root);

    let mut children = Vec::with_capacity(data.parts.len() + 2);
    let mut empty_mesh = None;
    for part in &data.parts {
        let mesh = if let Some(mesh) = append_part(&mut builder, part)? {
            mesh
        } else if let Some(mesh) = empty_mesh {
            mesh
        } else {
            let mesh = append_empty_part_mesh(&mut builder)?;
            empty_mesh = Some(mesh);
            mesh
        };
        let mut node = gltf::Node::default();
        node.translation = Some(coordinates::model_point(part.pivot));
        node.mesh = Some(mesh);
        let flags = part.material.render_flags;
        let behavior = PartBehavior {
            face_camera_y: flags & 0x8 != 0,
            sway: (flags & 0x20 != 0).then_some(Sway {
                angles: [0.05, -0.02, -0.05],
                retarget_max: 3.0,
            }),
        };
        // MAP-051 (Q-1050): the stock part turns its local -z towards the eye, and the X mirror keeps z.
        let face_axis = if behavior.face_camera_y {
            FaceAxis::MinusZ
        } else {
            FaceAxis::PlusZ
        };
        if behavior != PartBehavior::default() {
            node.extensions
                .insert(CS_PART.into(), behavior.to_json_with_face_axis(face_axis));
        }
        let nodes = &mut builder.document_mut().nodes;
        children.push(nodes.len().try_into()?);
        nodes.push(node);
    }

    let extension = ShapeRoot {
        collision: collision
            .map(|mesh| append_collision(&mut builder, mesh, CollisionKind::Solid))
            .transpose()?,
        climb: climb
            .map(|mesh| append_collision(&mut builder, mesh, CollisionKind::Climb))
            .transpose()?,
    };
    // Collision accessors use the world mirror. Rotate them into the shape frame.
    for node in extension.collision.into_iter().chain(extension.climb) {
        builder.document_mut().nodes[node as usize].rotation = Some(coordinates::MODEL_HALF_TURN);
    }
    children.extend(extension.collision);
    children.extend(extension.climb);
    let root = &mut builder.document_mut().nodes[0];
    root.children = children;
    root.extensions.insert(CS_SHAPE.into(), extension.to_json());
    set_scene(&mut builder, 0);
    add_animation(&mut builder, t)?;
    Ok(shape::finish_glb(builder)?)
}

fn append_empty_part_mesh(builder: &mut GlbBuilder) -> FormatResult<u32> {
    // The shape format requires a mesh on each part. A zero-area triangle keeps
    // the pivot and part index of an unavailable mesh without drawing pixels.
    let position = builder.add_accessor(
        AccessorSpec::new(AccessorData::F32(vec![0.0; 9]), ElementType::Vec3)
            .vertex()
            .bounds(),
    )?;
    let index = builder
        .add_accessor(AccessorSpec::new(AccessorData::U16(vec![0, 1, 2]), ElementType::Scalar).index())?;
    builder.require_extension(CS_MATERIAL);
    let doc = builder.document_mut();
    let mut material = gltf::Material::default();
    material
        .extensions
        .insert(CS_MATERIAL.into(), Material::default().to_json());
    let mut primitive = gltf::Primitive::default();
    primitive.attributes.insert("POSITION".into(), position);
    primitive.indices = Some(index);
    primitive.material = Some(doc.materials.len().try_into()?);
    let mut mesh = gltf::Mesh::default();
    mesh.primitives.push(primitive);
    let mesh_index = doc.meshes.len().try_into()?;
    doc.materials.push(material);
    doc.meshes.push(mesh);
    Ok(mesh_index)
}

fn quaternion_length(q: [f32; 4]) -> f64 {
    q.iter()
        .map(|&value| f64::from(value).powi(2))
        .sum::<f64>()
        .sqrt()
}

fn has_non_unit_rotation(t: &Transform) -> bool {
    let non_unit = |q: [f32; 4]| q[3] != 0.0 && (quaternion_length(q) - 1.0).abs() > f64::from(f32::EPSILON);
    non_unit(t.rotation)
        || t.rotation_track
            .iter()
            .flat_map(|track| &track.keys)
            .copied()
            .any(non_unit)
}

fn rotation(q: [f32; 4]) -> [f32; 4] {
    if q[3] == 0.0 {
        return coordinates::MODEL_HALF_TURN;
    }
    let length = quaternion_length(q);
    coordinates::model_placement_quaternion(q.map(|value| (f64::from(value) / length) as f32))
}

fn duration<const N: usize>(track: Option<&Track<N>>) -> f64 {
    // Stock length is in frames, even for a rate other than the 30 fps clock.
    track.map_or(0.0, |track| {
        track.keys.len() as f64 * f64::from(track.keys_per_second) / 900.0
    })
}

fn add_animation(builder: &mut GlbBuilder, t: &Transform) -> FormatResult<()> {
    let length = duration(t.position_track.as_ref())
        .max(duration(t.rotation_track.as_ref()))
        .max(duration(t.scale_track.as_ref()));
    if length == 0.0 {
        return Ok(());
    }
    let mut end = length as f32;
    if f64::from(end) > length {
        end = end.next_down();
    }
    if !end.is_finite() || end == 0.0 {
        return Err("shape animation duration cannot be represented as a glTF key time".into());
    }
    let mut animation = gltf::Animation::default();
    if let Some(track) = &t.position_track {
        add_track(
            builder,
            &mut animation,
            end,
            track,
            (TargetPath::Translation, ElementType::Vec3),
            coordinates::point,
            lerp,
        )?;
    }
    if let Some(track) = &t.rotation_track {
        add_track(
            builder,
            &mut animation,
            end,
            track,
            (TargetPath::Rotation, ElementType::Vec4),
            rotation,
            slerp,
        )?;
    }
    if let Some(track) = &t.scale_track {
        add_track(
            builder,
            &mut animation,
            end,
            track,
            (TargetPath::Scale, ElementType::Vec3),
            |scale| scale,
            lerp,
        )?;
    }
    builder.document_mut().animations.push(animation);
    Ok(())
}

fn add_track<const N: usize>(
    builder: &mut GlbBuilder,
    animation: &mut gltf::Animation,
    end: f32,
    track: &Track<N>,
    (path, element): (TargetPath, ElementType),
    map: impl Fn([f32; N]) -> [f32; N],
    interpolate: impl Fn([f32; N], [f32; N], f64) -> [f32; N],
) -> FormatResult<()> {
    let rate = f64::from(track.keys_per_second);
    let mut times = Vec::new();
    let mut values = Vec::new();
    for (i, &key) in track.keys.iter().enumerate() {
        let time = (i as f64 / rate) as f32;
        if time >= end {
            break;
        }
        times.push(time);
        values.extend(map(key));
    }
    // MAP-050: this key marks the loop end at F / 30, where F counts the
    // stored keys at 30 Hz. Other rates can put the end inside the track.
    let end_index = f64::from(end) * rate;
    let left = end_index.floor() as usize;
    let last = *track.keys.last().ok_or("shape animation track has no keys")?;
    let a = map(track.keys.get(left).copied().unwrap_or(last));
    let b = map(track.keys.get(left.saturating_add(1)).copied().unwrap_or(last));
    times.push(end);
    values.extend(interpolate(a, b, end_index.fract()));
    let mut sampler = gltf::AnimationSampler::default();
    sampler.input =
        builder.add_accessor(AccessorSpec::new(AccessorData::F32(times), ElementType::Scalar).bounds())?;
    sampler.output = builder.add_accessor(AccessorSpec::new(AccessorData::F32(values), element))?;
    let mut channel = gltf::Channel::default();
    channel.sampler = animation.samplers.len().try_into()?;
    channel.target.node = Some(0);
    channel.target.path = path;
    animation.samplers.push(sampler);
    animation.channels.push(channel);
    Ok(())
}

fn lerp<const N: usize>(a: [f32; N], b: [f32; N], t: f64) -> [f32; N] {
    std::array::from_fn(|i| (f64::from(a[i]) * (1.0 - t) + f64::from(b[i]) * t) as f32)
}

fn slerp(a: [f32; 4], mut b: [f32; 4], t: f64) -> [f32; 4] {
    let mut dot = a
        .into_iter()
        .zip(b)
        .map(|(a, b)| f64::from(a) * f64::from(b))
        .sum::<f64>();
    if dot < 0.0 {
        b = b.map(|x| -x);
        dot = -dot;
    }
    if dot >= 1.0 {
        return a;
    }
    let angle = dot.acos();
    let weights = [
        ((1.0 - t) * angle).sin() / angle.sin(),
        (t * angle).sin() / angle.sin(),
    ];
    std::array::from_fn(|i| (f64::from(a[i]) * weights[0] + f64::from(b[i]) * weights[1]) as f32)
}
