//! Resolve stock bundle fields and shape resources without using converted geometry.

use std::{collections::BTreeMap, sync::Arc};

use cs_formats::{
    effect,
    gltf::{CS_MATERIAL, write_glb},
    mesh::{Material, TextureSource},
    shape::ShapeAsset,
};
use cs_world::effects::{mesh_part::MeshShape, particle::EmitterShape};
use ko_eval::{effects as stock, joints::Keys};
use ko_formats::{
    effects::{FxBundle, FxPart, FxSlot, PartData},
    meshes::n3pmesh::ProgressiveMesh,
    n3shape::{Shape, Track},
};

use super::super::{Package, target_id};
use crate::{
    asset::Target,
    index::ClientIndex,
    plugin::{ConversionContext, RegisteredFormat},
    report::RunOptions,
    texture::{TextureFormat, referenced_asset_id},
};

type Input<T> = Result<T, &'static str>;

pub(super) struct Sources<'a> {
    pub index: &'a ClientIndex,
    pub package: &'a Package,
    pub options: &'a RunOptions,
}

#[derive(Default)]
pub(super) struct Textures {
    pub ids: Vec<Option<String>>,
    missing: Vec<u32>,
}

impl Textures {
    fn new(ids: Vec<Option<String>>) -> Self {
        let missing = ids
            .iter()
            .enumerate()
            .filter_map(|(i, id)| id.is_none().then_some(i as u32))
            .collect();
        Self { ids, missing }
    }

    fn evaluator(&self) -> stock::Textures<'_> {
        stock::Textures {
            count: self.ids.len() as u32,
            missing: &self.missing,
        }
    }
}

impl Sources<'_> {
    pub fn bundle(&self, source: &str) -> Input<Bundle> {
        let raw = FxBundle::read(
            self.index
                .open(source)
                .map_err(|_| "MAP-166 unreadable stock bundle")?,
        )
        .map_err(|_| "MAP-166 invalid stock bundle")?;
        let actual = effect::read(&self.package.read_target(Target::Effect, source)?)
            .map_err(|_| "MAP-166 invalid converted bundle")?;
        if raw
            .parts()
            .any(|p| !matches!(p.data, PartData::Mesh(_)) && p.common.texture_count > 256)
        {
            return Err("MAP-166 stock effect frame count exceeds converted format limit");
        }
        let textures = raw.parts().map(|p| self.part_textures(p)).collect();
        Ok(Bundle {
            asset: target_id(Target::Effect, source)?.as_str().to_owned(),
            raw,
            actual,
            textures,
        })
    }

    fn part_textures(&self, part: &FxPart) -> Textures {
        if matches!(part.data, PartData::Mesh(_)) {
            return Textures::default();
        }
        let common = &part.common;
        Textures::new(
            (0..common.texture_count)
                .map(|i| self.texture(&common.frame_reference(i)?))
                .collect(),
        )
    }

    fn texture(&self, reference: &str) -> Option<String> {
        let path = self.index.lookup(reference)?.key();
        let texture = RegisteredFormat::read(&TextureFormat, path, self.index.open(path).ok()?).ok()?;
        let parsed = BTreeMap::from([(path.to_owned(), texture)]);
        let context = ConversionContext {
            index: self.index,
            parsed: &parsed,
            texture_uses: &BTreeMap::new(),
            options: self.options,
            package: None,
            unresolved: None,
        };
        let id = referenced_asset_id(&context, path, None).ok()??;
        let selected = self.options.only.is_empty() || self.options.only.contains("texture");
        (!selected || super::super::read_file_exists(&self.package.0.join(id.as_str())))
            .then(|| id.to_string())
    }

    pub fn shapes(&self, bundles: &[&Bundle]) -> Input<Shapes> {
        let mut shapes = Shapes::default();
        for bundle in bundles {
            for (raw, actual) in bundle.raw.parts().zip(&bundle.actual.parts) {
                match (&raw.data, &actual.kind) {
                    (PartData::Mesh(raw), effect::PartKind::Mesh(actual)) => {
                        let shape = self.load_shape(&mut shapes, &raw.shape, &actual.shape)?;
                        if !shapes.meshes.contains_key(&actual.shape) {
                            let tagged = shapes.tag_mesh_frames(&actual.shape, &shape)?;
                            let runtime = MeshShape::new(&tagged);
                            shapes.meshes.insert(actual.shape.clone(), Arc::new(runtime));
                        }
                    }
                    (PartData::Particle(raw), effect::PartKind::Particle(actual)) => {
                        if let Some(raw) = &raw.emitter_shape {
                            let expected = self
                                .index
                                .lookup(&raw.shape)
                                .and_then(|file| target_id(Target::Shape, file.key()).ok())
                                .filter(|id| {
                                    super::super::read_file_exists(&self.package.0.join(id.as_str()))
                                });
                            if expected.as_ref().map(|id| id.as_str()) != actual.emitter_shape.as_deref() {
                                return Err("MAP-166 emitter shape reference differs");
                            }
                            if let Some(id) = &actual.emitter_shape {
                                let shape = self.load_shape(&mut shapes, &raw.shape, id)?;
                                if !shapes.emitters.contains_key(id) {
                                    let runtime = EmitterShape::new(shape);
                                    shapes.emitters.insert(id.clone(), Arc::new(runtime));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(shapes)
    }

    fn load_shape(&self, shapes: &mut Shapes, reference: &str, actual: &str) -> Input<Arc<ShapeAsset>> {
        let source = self
            .index
            .lookup(reference)
            .ok_or("MAP-166 missing stock effect shape")?
            .key();
        let id = target_id(Target::Shape, source)?;
        if id.as_str() != actual {
            return Err("MAP-166 effect shape reference differs");
        }
        if let Some(shape) = shapes.assets.get(actual) {
            return Ok(shape.clone());
        }
        let raw = Shape::read(
            self.index
                .open(source)
                .map_err(|_| "MAP-166 unreadable stock effect shape")?,
        )
        .map_err(|_| "MAP-166 invalid stock effect shape")?;
        let asset = Arc::new(
            ShapeAsset::from_slice(&self.package.read(&id)?)
                .map_err(|_| "MAP-166 invalid converted effect shape")?,
        );
        let mut sections = Vec::new();
        let mut textures = Vec::new();
        let mut bounds = None;
        for part in &raw.parts {
            let relative = |name| crate::shape::part_reference(source, name);
            let mesh = relative(&part.mesh);
            let Ok(file) = self.index.open(&mesh) else {
                continue;
            };
            let Ok(mesh) = ProgressiveMesh::read(file) else {
                continue;
            };
            let Some(part_bounds) = mesh
                .vertices
                .iter()
                .map(|v| v.position)
                .map(single_point)
                .reduce(union)
            else {
                continue;
            };
            let translated = stock::Bounds {
                min: std::array::from_fn(|i| part_bounds.min[i] + part.pivot[i]),
                max: std::array::from_fn(|i| part_bounds.max[i] + part.pivot[i]),
            };
            bounds = Some(bounds.map_or(translated, |old| union(old, translated)));
            let frames = Textures::new(
                part.textures
                    .iter()
                    .map(|name| self.texture(&relative(name)))
                    .collect(),
            );
            textures.push(frames);
            sections.push((part.pivot, part_bounds));
        }
        if sections.len() != asset.parts().len() {
            return Err("MAP-166 effect shape section count differs");
        }
        shapes.stock.insert(
            actual.to_owned(),
            ShapeSource {
                raw,
                sections,
                textures,
                bounds: bounds.unwrap_or_else(|| single_point([0.0; 3])),
            },
        );
        shapes.assets.insert(actual.to_owned(), asset.clone());
        Ok(asset)
    }
}

fn single_point(point: [f32; 3]) -> stock::Bounds {
    stock::Bounds {
        min: point,
        max: point,
    }
}

fn union(a: stock::Bounds, b: stock::Bounds) -> stock::Bounds {
    stock::Bounds {
        min: std::array::from_fn(|i| a.min[i].min(b.min[i])),
        max: std::array::from_fn(|i| a.max[i].max(b.max[i])),
    }
}

pub(super) struct Bundle {
    /// The converted bundle's asset path, for MAP-166's failure details.
    pub asset: String,
    raw: FxBundle,
    pub actual: effect::Effect,
    pub textures: Vec<Textures>,
}

impl Bundle {
    // The engine's draw API exposes a texture ID only. Unique tags let the verifier
    // distinguish repeated textures and empty frames by index after checking all IDs.
    pub fn with_frame_indices(&self) -> Arc<effect::Effect> {
        let mut asset = self.actual.clone();
        for part in &mut asset.parts {
            let draws_empty =
                !matches!(part.kind, effect::PartKind::Particle(_)) || part.common.state & 1 != 0;
            for (index, frame) in part.common.frames.iter_mut().enumerate() {
                if frame.is_some() || draws_empty {
                    *frame = Some(frame_tag(index));
                }
            }
        }
        Arc::new(asset)
    }

    pub fn slots<'a>(&'a self, shapes: &'a StockShapes<'a>) -> Input<Vec<Option<stock::Part<'a>>>> {
        if self.raw.parts().count() != self.actual.parts.len() {
            return Err("MAP-166 effect part count differs");
        }
        let mut data = self.actual.parts.iter().zip(&self.textures);
        self.raw
            .slots
            .iter()
            .map(|slot| {
                let FxSlot::Part(raw) = slot else { return Ok(None) };
                let (actual, textures) = data.next().ok_or("MAP-166 effect part missing")?;
                if actual.common.frames != textures.ids {
                    return Err("MAP-166 effect texture mapping differs");
                }
                part(raw, actual, textures, shapes).map(Some)
            })
            .collect()
    }

    pub fn evaluator<'a>(&self, slots: &'a [Option<stock::Part<'a>>]) -> stock::Bundle<'a> {
        stock::Bundle {
            slots,
            life: self.raw.loaded_life(),
            speed: self.raw.speed,
            depends_on_target_size: self.raw.depends_on_target_size,
            quake_delay: self.raw.quake_flag.then_some(self.raw.quake_delay),
        }
    }
}

#[derive(Default)]
pub(super) struct Shapes {
    assets: BTreeMap<String, Arc<ShapeAsset>>,
    stock: BTreeMap<String, ShapeSource>,
    pub meshes: BTreeMap<String, Arc<MeshShape>>,
    pub emitters: BTreeMap<String, Arc<EmitterShape>>,
}

struct ShapeSource {
    raw: Shape,
    sections: Vec<([f32; 3], stock::Bounds)>,
    textures: Vec<Textures>,
    bounds: stock::Bounds,
}

impl Shapes {
    pub fn sections(&self) -> BTreeMap<&str, Vec<stock::ShapeSection<'_>>> {
        self.stock
            .iter()
            .map(|(id, shape)| {
                let sections = shape
                    .sections
                    .iter()
                    .zip(&shape.textures)
                    .map(|(&(pivot, bounds), textures)| stock::ShapeSection {
                        pivot,
                        bounds,
                        textures: textures.evaluator(),
                    })
                    .collect();
                (id.as_str(), sections)
            })
            .collect()
    }

    pub fn evaluator<'a>(
        &'a self,
        sections: &'a BTreeMap<&str, Vec<stock::ShapeSection<'a>>>,
    ) -> StockShapes<'a> {
        sections
            .iter()
            .filter_map(|(&id, sections)| {
                let shape = self.stock.get(id)?;
                let t = &shape.raw.transform;
                Some((
                    id,
                    stock::Shape {
                        sections,
                        bounds: shape.bounds,
                        position: t.position,
                        rotation: t.rotation,
                        scale: t.scale,
                        position_keys: t.position_track.as_ref().map(keys),
                        rotation_keys: t.rotation_track.as_ref().map(keys),
                        scale_keys: t.scale_track.as_ref().map(keys),
                    },
                ))
            })
            .collect()
    }

    fn tag_mesh_frames(&self, id: &str, asset: &ShapeAsset) -> Input<ShapeAsset> {
        let expected = self.stock.get(id).ok_or("MAP-166 stock mesh textures missing")?;
        let gltf = asset.mesh_asset().gltf();
        let mut document = gltf.document().clone();
        for (part, stock_frames) in asset.parts().iter().zip(&expected.textures) {
            let material = asset
                .mesh_asset()
                .materials()
                .get(part.material)
                .ok_or("MAP-166 missing mesh material")?;
            let mut tagged = material.clone();
            let frames = &stock_frames.ids;
            tagged.texture = match (&material.texture, frames.as_slice()) {
                // MAP-097 discards an unresolved single texture; its only possible index is 0.
                (TextureSource::None, [] | [None]) => TextureSource::None,
                (TextureSource::Single(id), [Some(expected)]) if id == expected => {
                    TextureSource::Single(frame_tag(0))
                }
                (TextureSource::Frames { frames: actual, fps }, _) if actual == frames => {
                    TextureSource::Frames {
                        fps: *fps,
                        frames: (0..frames.len()).map(|index| Some(frame_tag(index))).collect(),
                    }
                }
                _ => return Err("MAP-166 mesh texture mapping differs"),
            };
            let item = document
                .materials
                .get_mut(part.material)
                .ok_or("MAP-166 missing glTF material")?;
            item.extensions
                .insert(CS_MATERIAL.into(), Material::to_json(&tagged));
        }
        let glb = write_glb(&document, gltf.bin()).map_err(|_| "MAP-166 mesh frame tagging failed")?;
        ShapeAsset::from_slice(&glb).map_err(|_| "MAP-166 tagged mesh shape invalid")
    }

    pub fn mesh_frame(&self, shape: &str, part: usize, frame: stock::TextureFrame) -> Option<u32> {
        let textures = self.stock.get(shape)?.textures.get(part)?;
        if textures.ids.as_slice() == [None] {
            None
        } else {
            frame.index
        }
    }
}

type StockShapes<'a> = BTreeMap<&'a str, stock::Shape<'a>>;

fn keys<const N: usize>(raw: &Track<N>) -> Keys<'_, N> {
    Keys {
        values: &raw.keys,
        rate: raw.keys_per_second,
    }
}

fn part<'a>(
    raw: &'a FxPart,
    actual: &effect::EffectPart,
    textures: &'a Textures,
    shapes: &'a StockShapes<'a>,
) -> Input<stock::Part<'a>> {
    let c = &raw.common;
    let common = stock::Common {
        start_time: raw.start_time,
        life: c.loaded_life(),
        show_time: c.blink.as_ref().map_or(0.0, |b| b.show_time),
        hide_time: c.blink.as_ref().map_or(0.0, |b| b.hide_time),
        fade_in: c.fade_in,
        fade_out: c.fade_out,
        offset: c.offset,
        velocity: c.velocity,
        acceleration: c.acceleration,
        spin: c.spin_rate,
        fps: c.frames_per_second,
        textures: textures.evaluator(),
        material: stock::Material {
            blended: c.alpha_blend,
            source_blend: c.source_blend,
            destination_blend: c.destination_blend,
            render_flags: c.render_flags,
        },
    };
    let kind = match (&raw.data, &actual.kind) {
        (PartData::Particle(p), effect::PartKind::Particle(actual)) => {
            stock::PartKind::Particle(stock::Particle {
                capacity: p.max_particles,
                burst: p.burst_count,
                interval: p.emit_interval,
                emission: match p.emission {
                    ko_formats::effects::Emission::None => stock::Emission::None,
                    ko_formats::effects::Emission::Spread { angle } => {
                        stock::Emission::Spread { degrees: angle }
                    }
                    ko_formats::effects::Emission::Gather { point } => stock::Emission::Gather { point },
                },
                emit_direction: p.emit_direction,
                spawn_min: p.spawn_box_min,
                spawn_max: p.spawn_box_max,
                life: [p.particle_life_min, p.particle_life_max],
                size: [p.size_min, p.size_max],
                speed: p.particle_speed,
                spin: p.particle_spin,
                gravity: p.particle_gravity,
                texture_spin: p.texture_spin,
                growth: p.growth,
                no_thinning: p.no_distance_thinning,
                upright: p.upright,
                colour_keys: p.colour_keys.as_deref(),
                emitter: actual
                    .emitter_shape
                    .as_deref()
                    .zip(p.emitter_shape.as_ref())
                    .and_then(|(id, e)| Some((shapes.get(id)?, e.fps))),
            })
        }
        (PartData::Billboard(b), effect::PartKind::Billboard(_)) => {
            stock::PartKind::Billboard(stock::Billboard {
                count: b.board_count,
                size: [b.width, b.height],
                growth: b.grow_rate,
                grow_acceleration: b.grow_acceleration,
                orientation: b
                    .orientation
                    .map(|m| [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]]),
                loop_frames: b.loop_frames,
                camera_pull: b.camera_pull,
                upright: b.upright,
                on_screen: b.on_screen,
                on_ground: c.on_ground,
                turning: b.turning,
            })
        }
        (PartData::Mesh(m), effect::PartKind::Mesh(actual)) => stock::PartKind::Mesh(stock::Mesh {
            shape: shapes
                .get(actual.shape.as_str())
                .ok_or("MAP-166 stock mesh shape unavailable")?,
            shape_fps: m.shape_fps.unwrap_or_default(),
            base_scale: m.base_scale,
            growth: m.grow_rate,
            grow_acceleration: m.grow_acceleration,
            uv_scroll: if m.uv_scroll != 0 {
                [m.scroll_u, m.scroll_v]
            } else {
                [0.0; 2]
            },
            loop_shape: m.loop_shape,
            loop_frames: m.loop_frames,
            face_camera: m.face_camera,
            blink_fade: m.blink_fade,
        }),
        (PartData::GroundBoard(g), effect::PartKind::Ground(_)) => stock::PartKind::Ground(stock::Ground {
            size: [g.size_x, g.size_z],
            growth: [g.grow_x, g.grow_z],
            lift: g.lift,
            loop_frames: g.loop_frames,
            on_objects: g.on_objects,
        }),
        _ => return Err("MAP-166 effect part kind differs"),
    };
    Ok(stock::Part { common, kind })
}

fn frame_tag(index: usize) -> String {
    format!("verify-effect-frame/{index}")
}

pub(super) fn frame_index(tag: &str) -> Option<u32> {
    tag.strip_prefix("verify-effect-frame/")?.parse().ok()
}
