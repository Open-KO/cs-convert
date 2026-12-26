use std::collections::{BTreeMap, btree_map::Entry};

use cs_formats::zone::{Object, ObjectFlags};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    coordinates,
    n3shape::{Part, Shape},
    zones::ObjectPlacement,
};

use crate::{
    asset::{Asset, ValidatedAsset},
    mesh::shape_colour_op,
    plugin::{ConversionContext, FormatResult},
    shape::{PartMeshWriter, ProgressivePartMeshes, write_object_shape, write_shape},
};

const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

pub(super) struct Placement {
    pub data: ObjectPlacement,
    pub bytes: Vec<u8>,
}

impl Placement {
    pub fn references(&self) -> impl Iterator<Item = &str> {
        self.data.objects.iter().flat_map(|object| {
            let shape = &object.shape;
            [&*shape.collision_mesh, &*shape.climb_mesh]
                .into_iter()
                .chain(shape.parts.iter().flat_map(|part| {
                    std::iter::once(&*part.mesh).chain(part.textures.iter().map(String::as_str))
                }))
                .filter(|name| !name.is_empty())
        })
    }
}

pub(super) struct Objects {
    pub shapes: Vec<String>,
    pub objects: Vec<Object>,
    pub assets: Vec<ValidatedAsset>,
    pub material_fallbacks: usize,
    pub scale_fallbacks: usize,
    /// Placed objects in no cell of the grid, left out (Q-2127).
    pub homeless: usize,
    /// The indices of placed objects whose shape has no drawable part and no collision or climb mesh, left out
    /// (51d §3.5, Q-2303).
    pub empty: Vec<usize>,
    /// Each stock object's index among [`Self::objects`], `None` for one left out; the object effects refer to it.
    pub kept: Vec<Option<u32>>,
}

pub(super) fn convert(
    placement: &Placement,
    homes: &[Option<[u16; 2]>],
    prefix: &str,
    context: &ConversionContext<'_>,
) -> FormatResult<Objects> {
    let mut shapes = Vec::new();
    let mut objects = Vec::with_capacity(placement.data.objects.len());
    let mut assets = Vec::new();
    let mut seen = BTreeMap::new();
    let mut material_fallbacks = 0;
    let mut scale_fallbacks = 0;
    let mut homeless = 0;
    let mut empty = Vec::new();
    let mut kept = Vec::with_capacity(placement.data.objects.len());
    for (index, stock) in placement.data.objects.iter().enumerate() {
        kept.push(None);
        // 51d §3.5 (Q-2127): the stock client never draws an object in no cell of its grid, so it is left out.
        let Some(home_cell) = homes.get(index).copied().flatten() else {
            homeless += 1;
            continue;
        };
        // 51d §3.5 (Q-2303): a shape with no drawable part and no collision or climb mesh draws and blocks nothing.
        if stock.shape.parts.is_empty()
            && stock.shape.collision_mesh.is_empty()
            && stock.shape.climb_mesh.is_empty()
        {
            empty.push(index);
            continue;
        }
        let transform = &stock.shape.transform;
        let animated = transform.position_track.is_some()
            || transform.rotation_track.is_some()
            || transform.scale_track.is_some();
        let on_root = animated || transform.scale.iter().any(|&axis| axis <= 0.0);
        scale_fallbacks += usize::from(on_root && !animated);
        let raw = placement
            .bytes
            .get(stock.shape_bytes.clone())
            .ok_or("missing shape bytes")?;
        let name_len = i32::from_le_bytes(raw.get(..4).ok_or("missing shape header")?.try_into()?);
        let static_start = 4 + if (1..256).contains(&name_len) {
            name_len as usize
        } else {
            0
        };
        let body_end = raw
            .len()
            .checked_sub(20)
            .ok_or("missing shape placement fields")?;
        let key = (
            raw.get(..static_start).ok_or("invalid shape header")?,
            raw.get(static_start + 40..body_end).ok_or("invalid shape body")?,
        );
        let next = u32::try_from(shapes.len())?;
        let shape = if on_root {
            next
        } else {
            match seen.entry(key) {
                Entry::Vacant(entry) => *entry.insert(next),
                Entry::Occupied(entry) => *entry.get(),
            }
        };
        if shape == next {
            let mut static_body;
            let body = if on_root {
                &stock.shape
            } else {
                static_body = Shape::from_slice(raw)?;
                static_body.transform.position = [0.0; 3];
                static_body.transform.rotation = IDENTITY;
                static_body.transform.scale = [1.0; 3];
                &static_body
            };
            let collision = context.reference(&body.collision_mesh);
            let climb = context.reference(&body.climb_mesh);
            let append = |builder: &mut _, part: &Part| {
                material_fallbacks += usize::from(shape_colour_op(&part.material).is_none());
                ProgressivePartMeshes.append_part(builder, context, part, &part.mesh, &part.textures)
            };
            // MAP-133 (Q-1047): a shared shape leaves the half turn to its objects' records.
            let bytes = if on_root {
                write_shape(body, collision, climb, append)?
            } else {
                write_object_shape(body, collision, climb, append)?
            };
            let id = format!("{prefix}/shape.{shape}.shape.glb");
            assets.push(ValidatedAsset::new(Asset {
                id: id.parse()?,
                kind: AssetKind::Mesh,
                role: Role::Client,
                bytes,
            })?);
            shapes.push(id);
        }

        let p = &stock.shape.placement;
        let (position, rotation, scale) = if on_root {
            ([0.0; 3], IDENTITY, [1.0; 3])
        } else {
            (
                coordinates::point(transform.position),
                object_rotation(transform.rotation),
                transform.scale,
            )
        };
        kept[index] = Some(u32::try_from(objects.len())?);
        objects.push(Object {
            shape,
            position,
            rotation,
            scale,
            home_cell,
            flags: ObjectFlags {
                movable: stock.movable(),
                part_collision: p.event_id != 0,
                server_owned: p.event_id != 0 && !matches!(p.event_type, 0 | 5),
                never_culled: p.event_type == 50,
            },
            event_id: p.event_id.try_into()?,
            event_kind: p.event_type.try_into()?,
            nation: p.affiliation.try_into()?,
            link_id: p.npc_id as u32,
            link_state: p.npc_state as u32,
        });
    }
    Ok(Objects {
        shapes,
        objects,
        assets,
        material_fallbacks,
        scale_fallbacks,
        homeless,
        empty,
        kept,
    })
}

/// MAP-133 (Q-1047): the Z-mirrored stock rotation multiplied on the right by H; a stock rotation whose w is
/// exactly 0 is the identity first (51a §0.2), so it is written as H.
fn object_rotation(rotation: [f32; 4]) -> [f32; 4] {
    if rotation[3] == 0.0 {
        return coordinates::MODEL_HALF_TURN;
    }
    let length = rotation.map(|v| f64::from(v).powi(2)).iter().sum::<f64>().sqrt();
    coordinates::model_placement_quaternion(rotation.map(|v| (f64::from(v) / length) as f32))
}

#[cfg(test)]
mod tests {
    use cs_formats::shape::{FaceAxis, ShapeAsset};
    use glam::{Quat, Vec3};
    use ko_formats::n3shape::{Placement as ShapePlacement, Transform};

    use super::*;

    // MAP-133 (Q-1047): the object record carries the placement's half turn H and its shared shape's root is
    // the identity, so a part's world matrix is the Z-mirrored stock placement times H times the X-mirrored part.
    #[test]
    fn map_133_object_rotation_carries_the_half_turn() {
        let h = Quat::from_array(coordinates::MODEL_HALF_TURN);
        assert_eq!(
            object_rotation([0.0, 0.0, 0.0, 1.0]),
            coordinates::MODEL_HALF_TURN
        );
        assert_eq!(
            object_rotation([0.0, 0.0, 1.0, 0.0]),
            coordinates::MODEL_HALF_TURN
        );
        let stock = Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize(), 0.7);
        let written = Quat::from_array(object_rotation(stock.to_array()));
        let expected = Quat::from_array(coordinates::quaternion(stock.to_array())) * h;
        assert!(written.abs_diff_eq(expected, 1e-6), "{written} {expected}");
        // A stock part point p is at stock world q·p; MAP-010 mirrors that by z.
        let p = Vec3::new(0.3, -1.2, 2.5);
        let stock_world = Vec3::from_array(coordinates::point((stock * p).to_array()));
        let part = Vec3::from_array(coordinates::model_point(p.to_array()));
        assert!((written * part).abs_diff_eq(stock_world, 1e-5));
    }

    fn one_part_shape(render_flags: u32) -> Shape {
        let mut material = ko_formats::n3shape::Material::from_slice(&[0; 92]).unwrap();
        material.render_flags = render_flags;
        Shape {
            transform: Transform {
                name: String::new(),
                oversized_name: false,
                position: [0.0; 3],
                rotation: IDENTITY,
                scale: [1.0; 3],
                position_track: None,
                rotation_track: None,
                scale_track: None,
            },
            collision_mesh: String::new(),
            climb_mesh: String::new(),
            parts: vec![Part {
                pivot: [1.0, 2.0, 3.0],
                mesh: String::new(),
                material,
                texture_fps: 0.0,
                textures: Vec::new(),
            }],
            placement: ShapePlacement {
                affiliation: 0,
                event_id: 0,
                event_type: 0,
                npc_id: 0,
                npc_state: 0,
                fields_present: 0,
            },
        }
    }

    #[test]
    fn map_133_shared_object_shape_root_is_the_identity() {
        let mut shape = one_part_shape(0);
        let shared =
            ShapeAsset::from_slice(&write_object_shape(&shape, None, None, |_, _| Ok(None)).unwrap());
        assert_eq!(shared.unwrap().bind_transform().rotation, IDENTITY);
        // A shape placed by its own root (MAP-050) keeps H there.
        let own = ShapeAsset::from_slice(&write_shape(&shape, None, None, |_, _| Ok(None)).unwrap());
        assert_eq!(
            own.unwrap().bind_transform().rotation,
            coordinates::MODEL_HALF_TURN
        );
        shape.transform.rotation = [0.0, 0.0, 1.0, 0.0];
        assert!(write_object_shape(&shape, None, None, |_, _| Ok(None)).is_err());
    }

    // MAP-051 (Q-1050): a flag-0x8 part of a zone placement shape, shared (MAP-133) or placed by its own root, turns
    // its local -z towards the eye; a part without the flag does not face the camera.
    #[test]
    fn map_051_zone_placement_face_camera_part_is_written_minus_z() {
        let shape = one_part_shape(0x8);
        for bytes in [
            write_object_shape(&shape, None, None, |_, _| Ok(None)).unwrap(),
            write_shape(&shape, None, None, |_, _| Ok(None)).unwrap(),
        ] {
            let converted = ShapeAsset::from_slice(&bytes).unwrap();
            let part = converted.parts()[0];
            assert!(part.behavior.face_camera_y);
            assert_eq!(part.face_axis, FaceAxis::MinusZ);
            assert_eq!(crate::verify::shape::face_axis_check(&converted), (1, 0));
        }
        let plain = one_part_shape(0);
        let converted =
            ShapeAsset::from_slice(&write_object_shape(&plain, None, None, |_, _| Ok(None)).unwrap())
                .unwrap();
        assert!(!converted.parts()[0].behavior.face_camera_y);
        assert_eq!(converted.parts()[0].face_axis, FaceAxis::PlusZ);
        assert_eq!(crate::verify::shape::face_axis_check(&converted), (0, 0));
    }
}
