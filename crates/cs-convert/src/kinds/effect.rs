//! Stock effect bundles (MAP-150 through MAP-159).

use crate::index::DataFile;

use cs_formats::{
    effect::{
        self, BillboardMode, BillboardPart, Effect, EffectPart, EmitKind, FaceCamera, GroundPart, MeshPart,
        PartCommon, PartKind, ParticlePart,
    },
    mesh::BlendFactor,
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    coordinates::point, // MAP-151 bundle frame (forward = -1).
    effects::{Billboard, Drawn, Emission, FxBundle, FxPart, FxSlot, PartData, Particle},
    n3shape::Shape,
};
use serde_json::Value;

use crate::{
    asset::{Asset, Target},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed, Registry},
    shape::ShapeFormat,
    texture::{TextureFormat, referenced_asset_id},
};

const MAX_FRAMES: u32 = 256;
const KNOWN_FLAGS: u32 = 0x17c7;

pub struct EffectFormat;

pub fn register(registry: &mut Registry) -> FormatResult<()> {
    registry.register(EffectFormat)?;
    registry.register(crate::fxplug::FxPlugFormat)?;
    registry.register(crate::effects_table::TableFormat)
}

impl Format for EffectFormat {
    type Data = FxBundle;
    const KIND: &'static str = "fxb";
    const EXTENSIONS: &'static [&'static str] = &["fxb"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<FxBundle>> {
        let data = FxBundle::read(file)?;
        let mut known_defects = Vec::new();
        if matches!(data.version, 1 | 2) && data.slots.len() < 26 {
            known_defects.push(format!(
                "MAP-096: legacy slot table stops at EOF after {} slots",
                data.slots.len()
            ));
        }
        // 51e §1.11 (Q-1879): a bundle of version 4 or above reports the bytes after its last field and still draws;
        // a lower version keeps §1.10's reading.
        if let Some(tail) = data.later_tail() {
            known_defects.push(format!(
                "51e §1.11: {} bytes after the last field, {}; not read",
                tail.bytes,
                if tail.non_zero { "some not 0" } else { "all 0" }
            ));
        } else if data.trailing_bytes != 0 {
            known_defects.push(format!("ignored {} trailing bundle bytes", data.trailing_bytes));
        }
        // 51e §1.11: a field whose meaning is not settled is named when it holds anything but 0: a number is drawn as
        // if 0 (Q-1879). The second texture and shape are the later client's HDR copies, drawn as with that option
        // off, and need no line; `later_8` is a fixed tilt, named only where its flag is set (Q-2582).
        for unsettled in data.unsettled() {
            let place = unsettled
                .part
                .map_or_else(|| "the bundle".to_owned(), |part| format!("part {part}"));
            match unsettled.field {
                "texture_2" | "shape_2" => continue,
                "later_8" => {
                    if unsettled
                        .part
                        .and_then(|part| data.parts().nth(part))
                        .is_some_and(|part| fixed_tilt(&part.data))
                    {
                        known_defects.push(format!(
                            "51e §1.11: {place}: later_8 sets a fixed tilt; drawn facing the camera (Q-2582)"
                        ));
                    }
                    continue;
                }
                _ => {}
            }
            known_defects.push(match unsettled.drawn {
                Drawn::AsZero => format!(
                    "51e §1.11: {place}: unsettled field {} is not 0; drawn as if 0",
                    unsettled.field
                ),
                Drawn::Absent => format!(
                    "51e §1.11: {place}: unsettled field {} names a file; drawn as absent",
                    unsettled.field
                ),
            });
        }
        // MAP-154 (Q-2582): a part with a picture sheet stores one texture; one that stores more is cut from texture 0.
        for (index, part) in data.parts().enumerate() {
            if sheet_grid(part).is_some() && part.common.texture_count > 1 {
                known_defects.push(format!(
                    "MAP-154: part {index}: a picture sheet with {} textures; texture 0's is cut (Q-2582)",
                    part.common.texture_count
                ));
            }
        }
        for (slot, entry) in data.slots.iter().enumerate() {
            match entry {
                FxSlot::Unknown(kind) => {
                    known_defects.push(format!("slot {slot}: ignored unknown type {kind}"));
                }
                FxSlot::Part(part) if part.common.version >= 2 => {
                    let unknown = part.common.render_flags & !KNOWN_FLAGS;
                    if unknown != 0 {
                        known_defects.push(format!("MAP-154: slot {slot}: dropped render bits {unknown:#x}"));
                    }
                }
                _ => {}
            }
        }
        let references = data
            .parts()
            .flat_map(|part| {
                part.data.shape_reference().map(str::to_owned).into_iter().chain(
                    (!matches!(part.data, PartData::Mesh(_)))
                        .then(|| frame_references(part))
                        .into_iter()
                        .flatten(),
                )
            })
            .collect();
        Ok(Parsed {
            data,
            references,
            known_defects,
        })
    }

    fn convert(
        &self,
        source: &str,
        data: &FxBundle,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        // MAP-150 (Q-2633): a mesh part whose shape the client lacks is left out; the others keep their own numbers.
        let parts = data
            .parts()
            .enumerate()
            .filter_map(|(i, part)| {
                convert_part(part, context)
                    .map_err(|error| format!("part {i}: {error}").into())
                    .transpose()
            })
            .collect::<FormatResult<_>>()?;
        let effect = Effect {
            life: data.loaded_life(),
            speed: data.speed,
            shake_delay: data.quake_delay,
            forward: -1,
            flags: flags(data.depends_on_target_size, data.quake_flag),
            parts,
        };
        Ok(Converted {
            assets: vec![Asset {
                id: Target::Effect.asset_id(source)?,
                kind: AssetKind::Effect,
                role: Role::Client,
                bytes: effect::write(&effect)?,
            }],
            ..Converted::default()
        })
    }

    fn conversion_warnings(&self, _: &str, data: &FxBundle, context: &ConversionContext<'_>) -> Vec<String> {
        shapeless_parts(data, context)
            .unwrap_or_default()
            .into_iter()
            .map(|index| {
                format!(
                    "MAP-150 (Q-2633): part {index}: mesh part shape is unavailable; the part is left out, as the stock \
                     client draws nothing for it"
                )
            })
            .collect()
    }

    fn inspect(&self, data: &FxBundle) -> FormatResult<Value> {
        Ok(crate::cli::effects::bundle_value(data))
    }
}

/// MAP-154 (Q-2582): a particle's or billboard's picture sheet, from its `later_grid`: columns, rows and its N frames,
/// the smaller of its frame count and columns × rows (at most [`MAX_FRAMES`]); none for 1, 1, 1 and for an empty grid.
pub(crate) fn sheet_grid(part: &FxPart) -> Option<(u32, u32, u32)> {
    let grid = part.data.later_grid()?;
    let [columns, rows, frames] = grid;
    if grid == ko_formats::effects::PLAIN_GRID || columns == 0 || rows == 0 {
        return None;
    }
    let count = frames.min(columns.saturating_mul(rows)).min(MAX_FRAMES);
    (count > 0).then_some((columns, rows, count))
}

/// MAP-154 (Q-2582): whether a part's sheet is a stored texture record, which [`cut_sheets`] cuts; a part whose sheet
/// isn't draws it whole, as before.
fn sheet_is_record(part: &FxPart, context: &ConversionContext<'_>) -> bool {
    frame_references(part).next().is_some_and(|reference| {
        matches!(
            context.reference::<crate::texture::TextureInput>(&reference),
            Some(crate::texture::TextureInput::Dxt(_))
        )
    })
}

/// MAP-154 (Q-2582): the ID of cell `cell` of the sheet `sheet` cut in `columns` × `rows`, beside it:
/// `<sheet>_cell_<columns>x<rows>_<nn>`, so that a sheet that parts cut in two grids is cut once in each.
pub(crate) fn cell_id(
    sheet: &cs_pack_core::AssetId,
    (columns, rows): (u32, u32),
    cell: u32,
) -> FormatResult<cs_pack_core::AssetId> {
    let sheet = sheet.as_str();
    let id = match sheet.rsplit_once('.') {
        Some((stem, extension)) => format!("{stem}_cell_{columns}x{rows}_{cell:02}.{extension}"),
        None => format!("{sheet}_cell_{columns}x{rows}_{cell:02}"),
    };
    Ok(id.parse()?)
}

/// MAP-154 (Q-2582): cuts each picture sheet the converted effects use into its cells, once per sheet, columns and
/// rows, at the most frames any part takes of it; then leaves the sheet's own texture out where nothing uses it whole:
/// no part without a sheet, and no file of another kind that names it. A cell chain that ends with sides above 8
/// texels is named in the report: it may shimmer from afar.
pub(crate) fn cut_sheets(
    context: &ConversionContext<'_>,
    package: &mut crate::writer::Package,
    report: &mut crate::report::Report,
) -> FormatResult<()> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut cuts: BTreeMap<(String, u32, u32), u32> = BTreeMap::new();
    let mut whole: BTreeSet<String> = BTreeSet::new();
    let mut cut_sources: BTreeSet<String> = BTreeSet::new();
    for (key, entry) in context.parsed {
        let Some(bundle) = entry.data.downcast_ref::<FxBundle>() else {
            for reference in &entry.references {
                if let Some(source) = context.resolve(reference) {
                    whole.insert(source.to_owned());
                }
            }
            continue;
        };
        if !entry.available || package.asset(&Target::Effect.asset_id(key)?).is_none() {
            continue;
        }
        for part in bundle.parts() {
            let grid = sheet_grid(part).filter(|_| sheet_is_record(part, context));
            for (index, reference) in frame_references(part).enumerate() {
                let Some(source) = context.resolve(&reference) else {
                    continue;
                };
                match grid {
                    Some((columns, rows, count)) if index == 0 => {
                        let most = cuts.entry((source.to_owned(), columns, rows)).or_default();
                        *most = (*most).max(count);
                        cut_sources.insert(source.to_owned());
                    }
                    Some(_) => {}
                    None => {
                        whole.insert(source.to_owned());
                    }
                }
            }
            if let Some(shape) = part.data.shape_reference()
                && let Some(source) = context.resolve(shape)
            {
                whole.insert(source.to_owned());
            }
        }
    }
    // One cut per sheet and grid (MAP-154): two source keys naming the same sheet are one.
    let mut sheets: BTreeMap<(String, u32, u32), (String, u32)> = BTreeMap::new();
    for ((source, columns, rows), count) in cuts {
        let Some(sheet) = referenced_asset_id(context, &source, None)? else {
            continue;
        };
        let entry = sheets
            .entry((sheet.to_string(), columns, rows))
            .or_insert_with(|| (source.clone(), 0));
        entry.1 = entry.1.max(count);
    }
    let mut assets = Vec::new();
    let mut written = BTreeSet::new();
    for ((sheet, columns, rows), (source, count)) in sheets {
        let Some(crate::texture::TextureInput::Dxt(record)) =
            context.reference::<crate::texture::TextureInput>(&source)
        else {
            report.warnings.insert(crate::report::Warning {
                file: source.clone(),
                class: crate::report::WarningClass::KnownDefect,
                reason:
                    "MAP-154: the picture sheet isn't a stored texture record; its cells aren't cut (Q-2582)"
                        .into(),
            });
            continue;
        };
        let sheet: cs_pack_core::AssetId = sheet.parse()?;
        for cell in 0..count {
            let id = cell_id(&sheet, (columns, rows), cell)?;
            if package.asset(&id).is_some() || !written.insert(id.to_string()) {
                continue;
            }
            let (asset, chain) =
                crate::texture::convert_cell(id.clone(), &source, record, (columns, rows), cell)?;
            if chain.copied > 0 && (chain.smallest.0 > 8 || chain.smallest.1 > 8) {
                report.warnings.insert(crate::report::Warning {
                    file: source.clone(),
                    class: crate::report::WarningClass::KnownDefect,
                    reason: format!(
                        "MAP-154: cell {cell} of {columns} × {rows} ends its levels at {} × {} texels (Q-2591)",
                        chain.smallest.0, chain.smallest.1
                    ),
                });
            }
            assets.push(crate::asset::ValidatedAsset::new(asset)?);
        }
    }
    package.add(assets)?;
    for source in cut_sources.difference(&whole) {
        if let Some(sheet) = referenced_asset_id(context, source, None)? {
            package.remove(sheet.as_str());
        }
    }
    Ok(())
}

fn frame_references(part: &FxPart) -> impl Iterator<Item = String> + '_ {
    // A count outside FXF-010's range fails conversion without unbounded discovery.
    (0..part.common.texture_count.min(MAX_FRAMES)).filter_map(|index| part.common.frame_reference(index))
}

/// MAP-150 (Q-2633): the mesh parts whose shape the client lacks, by their place in the bundle.
fn shapeless_parts(data: &FxBundle, context: &ConversionContext<'_>) -> FormatResult<Vec<usize>> {
    let mut shapeless = Vec::new();
    for (index, part) in data.parts().enumerate() {
        if let PartData::Mesh(mesh) = &part.data
            && resolve_shape(&mesh.shape, context)?.is_none()
        {
            shapeless.push(index);
        }
    }
    Ok(shapeless)
}

/// One stock part, or none for a mesh part whose shape the client lacks (MAP-150, Q-2633).
fn convert_part(part: &FxPart, context: &ConversionContext<'_>) -> FormatResult<Option<EffectPart>> {
    let stock = &part.common;
    let src_factor = blend_factor(stock.source_blend)?;
    let dst_factor = blend_factor(stock.destination_blend)?;
    let frames = if matches!(part.data, PartData::Mesh(_)) {
        Vec::new()
    } else if let Some((columns, rows, count)) = sheet_grid(part).filter(|_| sheet_is_record(part, context)) {
        // MAP-154 (Q-2582): the sheet's cells, cut by [`cut_sheets`], one frame each.
        let sheet = frame_references(part)
            .next()
            .map(|reference| referenced_asset_id(context, &reference, None))
            .transpose()?
            .flatten()
            .filter(|id| context.output_available(id, TextureFormat::KIND));
        match sheet {
            Some(sheet) => (0..count)
                .map(|cell| cell_id(&sheet, (columns, rows), cell).map(|id| Some(id.to_string())))
                .collect::<FormatResult<_>>()?,
            None => vec![None],
        }
    } else {
        if stock.texture_count > MAX_FRAMES {
            return Err("effect frame count exceeds 256".into());
        }
        frame_references(part)
            .map(|reference| {
                Ok(referenced_asset_id(context, &reference, None)?
                    .filter(|id| context.output_available(id, TextureFormat::KIND))
                    .map(|id| id.to_string()))
            })
            .collect::<FormatResult<_>>()?
    };

    let [x, y, z] = stock.spin_rate;
    let (kind, spin, loop_frames) = match &part.data {
        PartData::Particle(p) => (PartKind::Particle(particle(p, context)?), [-x, -y, z], true),
        PartData::Billboard(b) => (
            PartKind::Billboard(billboard(b, stock.on_ground)?),
            [x, y, z],
            b.loop_frames,
        ),
        PartData::Mesh(m) => {
            let Some((id, shape)) = resolve_shape(&m.shape, context)? else {
                return Ok(None);
            };
            let base_scale = m.base_scale.unwrap_or_else(|| {
                let t = &shape.transform;
                t.scale_track
                    .as_ref()
                    .and_then(|track| track.keys.first().copied())
                    .unwrap_or(t.scale)
            });
            (
                PartKind::Mesh(MeshPart {
                    shape: id,
                    shape_rate: m.shape_fps.unwrap_or_default(),
                    flags: flags(m.loop_shape, m.blink_fade),
                    // MAP-157 (Q-1248): the stock part's +z ends along the camera's horizontal view direction.
                    face_camera: if m.face_camera {
                        FaceCamera::Back
                    } else {
                        FaceCamera::None
                    },
                    uv_scroll: if m.uv_scroll != 0 {
                        [m.scroll_u, m.scroll_v]
                    } else {
                        [0.0; 2]
                    },
                    base_scale,
                    grow: m.grow_rate,
                    grow_acceleration: m.grow_acceleration,
                }),
                [-x, -y, z],
                m.loop_frames,
            )
        }
        PartData::GroundBoard(g) => (PartKind::Ground(ground(g)), [x, -y, z], g.loop_frames),
    };
    let (hide_time, show_time) = stock
        .blink
        .as_ref()
        .map_or((0.0, 0.0), |b| (b.hide_time, b.show_time));
    Ok(Some(EffectPart {
        common: PartCommon {
            state: render_state(stock),
            src_factor,
            dst_factor,
            start_time: part.start_time,
            // 51e §1.11: from 2145 on a part's life is not clamped.
            life: if unclamped_parts(context) {
                stock.life
            } else {
                stock.loaded_life()
            },
            fade_in: stock.fade_in,
            fade_out: stock.fade_out,
            hide_time,
            show_time,
            offset: point(stock.offset),
            velocity: point(stock.velocity),
            acceleration: point(stock.acceleration),
            spin,
            frame_rate: stock.frames_per_second,
            frame_flags: u8::from(loop_frames),
            frames,
        },
        kind,
    }))
}

/// 51e §1.11: whether the run reads a client of 2145 or later, whose parts' lives are not clamped to ten seconds: the
/// character studio's run on such a client (CONV-070). Every other run reads the client as 1534 does, a later client's
/// `convert` too: only its tables take their later layouts there (Q-2295).
fn unclamped_parts(context: &ConversionContext<'_>) -> bool {
    use crate::version::LaterLayouts;
    context.options.scope.is_some()
        && context
            .options
            .versions
            .as_ref()
            .and_then(|versions| versions.later.as_ref())
            .is_some_and(|later| matches!(later.layouts, LaterLayouts::Ko2145 | LaterLayouts::Ko2613))
}

fn flags(low: bool, high: bool) -> u8 {
    u8::from(low) | u8::from(high) << 1
}

fn render_state(stock: &ko_formats::effects::PartCommon) -> u8 {
    let legacy = flags(stock.alpha_blend, true);
    if stock.version == 1 {
        return legacy;
    }
    let bits = stock.render_flags;
    let enabled = |mask| u8::from(bits & mask != 0);
    enabled(0x1)
        | enabled(0x4) << 1
        | (1 - enabled(0x40)) << 2
        | enabled(0x400) << 3
        | enabled(0x100) << 4
        | (1 - enabled(0x2)) << 5
        | enabled(0x200) << 6
        | enabled(0x1000) << 7
}

fn blend_factor(value: u32) -> FormatResult<BlendFactor> {
    use BlendFactor::*;
    Ok(match value {
        1 => Zero,
        2 => One,
        3 => SrcColour,
        4 => InvSrcColour,
        5 => SrcAlpha,
        6 => InvSrcAlpha,
        7 => DstAlpha,
        8 => InvDstAlpha,
        9 => DstColour,
        10 => InvDstColour,
        _ => return Err(format!("unsupported blend factor {value}").into()),
    })
}

fn resolve_shape<'a>(
    reference: &str,
    context: &'a ConversionContext<'_>,
) -> FormatResult<Option<(String, &'a Shape)>> {
    let Some(shape) = context.reference::<Shape>(reference) else {
        return Ok(None);
    };
    let Some(source) = context.resolve(reference) else {
        return Ok(None);
    };
    let id = Target::Shape.asset_id(source)?;
    Ok(context
        .output_available(&id, ShapeFormat::KIND)
        .then(|| (id.to_string(), shape)))
}

fn particle(p: &Particle, context: &ConversionContext<'_>) -> FormatResult<ParticlePart> {
    let (emit_kind, spread, gather_point) = match p.emission {
        Emission::None => (EmitKind::None, 0.0, [0.0; 3]),
        Emission::Spread { angle } => (EmitKind::Spread, angle, [0.0; 3]),
        Emission::Gather { point: gather } => (EmitKind::Gather, 0.0, point(gather)),
    };
    let mut keys = Vec::new();
    if let Some(argb) = &p.colour_keys {
        keys.extend(argb.iter().map(|argb| argb.rotate_left(8).to_be_bytes()));
        keys.resize(100, [255; 4]);
    }
    let (emitter_shape, emitter_rate) = match &p.emitter_shape {
        Some(emitter) => (
            resolve_shape(&emitter.shape, context)?.map(|(id, _)| id),
            emitter.fps,
        ),
        None => (None, 0.0),
    };
    Ok(ParticlePart {
        max_particles: u16::try_from(p.max_particles).map_err(|_| "max_particles exceeds u16")?,
        burst: u16::try_from(p.burst_count).map_err(|_| "burst exceeds u16")?,
        emit_kind,
        flags: flags(p.no_distance_thinning, p.upright),
        size_min: p.size_min,
        size_max: p.size_max,
        life_min: p.particle_life_min,
        life_max: p.particle_life_max,
        box_min: point(p.spawn_box_min),
        box_max: point(p.spawn_box_max),
        emit_interval: p.emit_interval,
        spread,
        gather_point,
        emit_direction: point(p.emit_direction),
        speed: p.particle_speed,
        particle_spin: -p.particle_spin,
        gravity: p.particle_gravity,
        texture_spin: p.texture_spin,
        grow: p.growth,
        keys,
        emitter_shape,
        emitter_rate,
        // MAP-155 (Q-2582): the part's own thinning range, in effect format 2.
        thin_near: thinning(p).0,
        thin_far: thinning(p).1,
    })
}

/// MAP-155 (Q-2582): a particle's thinning range as written: none where it doesn't thin by distance; where both ends
/// are set and near isn't below far, far is near + 0.01, which gives the client's result (every particle up to near,
/// no new one beyond it).
fn thinning(p: &Particle) -> (f32, f32) {
    if p.no_distance_thinning {
        return (0.0, 0.0);
    }
    let (near, far) = (p.thin_near, p.thin_far);
    if near != 0.0 && far != 0.0 && near >= far {
        (near, near + 0.01)
    } else {
        (near, far)
    }
}

/// 51e §1.11 (Q-2582): whether a particle's or billboard's `later_8` sets its fixed tilt.
fn fixed_tilt(part: &PartData) -> bool {
    match part {
        PartData::Particle(particle) => particle.later_8.0 != 0,
        PartData::Billboard(board) => board.later_8.0 != 0,
        _ => false,
    }
}

/// MAP-158: a ground board. Its CS `on_objects` flag is set whatever the file's own (Q-2347): a stock board always rests
/// on the terrain or the walkable object under it, and the file's flag changes only its UVs, which are not carried.
fn ground(g: &ko_formats::effects::GroundBoard) -> GroundPart {
    GroundPart {
        size: [g.size_x, g.size_z],
        grow: [g.grow_x, g.grow_z],
        lift: g.lift,
        flags: 1,
    }
}

fn billboard(b: &Billboard, on_ground: bool) -> FormatResult<BillboardPart> {
    let orientation = b
        .orientation
        .map_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], |m| {
            [m[0], m[1], -m[2], m[4], m[5], -m[6], -m[8], -m[9], m[10]]
        });
    Ok(BillboardPart {
        board_count: u8::try_from(b.board_count).map_err(|_| "board_count exceeds u8")?,
        mode: if b.on_screen {
            BillboardMode::Screen
        } else if b.upright {
            BillboardMode::Upright
        } else {
            BillboardMode::Facing
        },
        flags: u8::from(on_ground),
        width: b.width,
        height: b.height,
        camera_pull: b.camera_pull,
        grow: b.grow_rate,
        grow_acceleration: b.grow_acceleration,
        orientation,
        turn_rate: if b.turning { 50.0 } else { 0.0 },
        turn_axis: if b.turning {
            turn_axis(b.orientation)
        } else {
            [0.0; 3]
        },
    })
}

/// MAP-156 (Q-1255): the turning axis is the vector part of the stored orientation's quaternion, not normalised,
/// mirrored as an axial vector. With the stored row form M (Mij at `m[4 (i - 1) + j - 1]`), w = √(1 + trace) ÷ 2
/// and the vector part is (M23 − M32, M31 − M13, M12 − M21) ÷ 4w (51e §1.9.4). Identity (no stored orientation)
/// gives no axis. A matrix whose trace is −1 or less has no such w; it also gives no axis (no stock part has one).
fn turn_axis(orientation: Option<[f32; 16]>) -> [f32; 3] {
    let Some(m) = orientation else {
        return [0.0; 3];
    };
    let w = (1.0 + m[0] + m[5] + m[10]).sqrt() / 2.0;
    let axis = [m[6] - m[9], m[8] - m[2], m[1] - m[4]].map(|v| v / (4.0 * w));
    if !axis.iter().all(|v| v.is_finite()) {
        return [0.0; 3];
    }
    let [x, y, z] = axis;
    [-x, -y, z]
}

#[cfg(test)]
mod tests {
    use super::turn_axis;
    use crate::test_support::fx_bundle as bundle;

    // MAP-156 (Q-1255): a rotation of angle θ about a unit axis u has quaternion vector part u sin(θ / 2); the
    // converted axis is that vector, unnormalised, with x and y negated by the Z mirror.
    #[test]
    fn map_156_turn_axis_is_the_mirrored_quaternion_vector_part() {
        // A row-form rotation of +90° about +z: rows (0, 1, 0), (−1, 0, 0), (0, 0, 1).
        let mut m = [0.0_f32; 16];
        (m[1], m[4], m[10], m[15]) = (1.0, -1.0, 1.0, 1.0);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let [x, y, z] = turn_axis(Some(m));
        assert!(
            x.abs() < 1e-6 && y.abs() < 1e-6 && (z - half).abs() < 1e-6,
            "{:?}",
            [x, y, z]
        );
        // A row-form rotation of +90° about +x: rows (1, 0, 0), (0, 0, 1), (0, −1, 0); the mirror negates x.
        let mut m = [0.0_f32; 16];
        (m[0], m[6], m[9], m[15]) = (1.0, 1.0, -1.0, 1.0);
        let [x, y, z] = turn_axis(Some(m));
        assert!(
            (x + half).abs() < 1e-6 && y.abs() < 1e-6 && z.abs() < 1e-6,
            "{:?}",
            [x, y, z]
        );
        // Identity, a missing orientation and a half turn (trace −1) have no axis.
        let mut identity = [0.0_f32; 16];
        (identity[0], identity[5], identity[10], identity[15]) = (1.0, 1.0, 1.0, 1.0);
        assert_eq!(turn_axis(Some(identity)), [0.0; 3]);
        assert_eq!(turn_axis(None), [0.0; 3]);
        let mut half_turn = identity;
        (half_turn[0], half_turn[5]) = (-1.0, -1.0);
        assert_eq!(turn_axis(Some(half_turn)), [0.0; 3]);
    }

    /// A stock `.n3shape` (51a §5) with no parts, the legacy one-integer trailer.
    fn empty_shape() -> Vec<u8> {
        let mut bytes = 1_i32.to_le_bytes().to_vec();
        bytes.push(b's');
        bytes.extend(
            [0.0_f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
                .iter()
                .flat_map(|v| v.to_le_bytes()),
        );
        bytes.extend([0_i32, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        bytes
    }

    fn mirrored([x, y, z]: [f32; 3]) -> [f32; 3] {
        [x, y, -z]
    }

    /// MAP-150 (Q-2633): a bundle whose mesh part names a shape the client lacks converts without that part, with a
    /// warning naming it; the other parts keep their times. With the shape there, every part converts.
    #[test]
    fn map_150_q_2633_a_mesh_part_without_its_shape_is_left_out() {
        use cs_formats::effect::{self, PartKind};
        use ko_formats::effects::{FxBundle, PartData};

        use crate::{
            report::RunOptions,
            test_support::{Client, convert_with},
        };

        const PARTS: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/fxb_read/v3-parts.fxb");
        let stock = FxBundle::from_slice(PARTS).unwrap();
        let mesh = stock
            .parts()
            .position(|part| matches!(part.data, PartData::Mesh(_)))
            .unwrap();
        for with_shape in [true, false] {
            let client = Client::new();
            client
                .file("fx/parts.fxb", PARTS)
                .file("fx/shapes/emitter.n3shape", empty_shape());
            if with_shape {
                client.file("fx/shapes/mesh.n3shape", empty_shape());
            }
            let options = RunOptions {
                all: true,
                only: ["fxb".to_owned()].into(),
                ..RunOptions::default()
            };
            let (package, report) = convert_with(&client, options);
            assert!(
                !report.errors.iter().any(|error| error.file == "fx/parts.fxb"),
                "{with_shape}: {:?}",
                report.errors
            );
            let converted = effect::read(
                &package
                    .asset(&"fx/parts.cseffect".parse().unwrap())
                    .unwrap()
                    .bytes,
            )
            .unwrap();
            let meshes = converted
                .parts
                .iter()
                .filter(|part| matches!(part.kind, PartKind::Mesh(_)))
                .count();
            let warned = report.warnings.iter().any(|warning| {
                warning.file == "fx/parts.fxb"
                    && warning
                        .reason
                        .starts_with(&format!("MAP-150 (Q-2633): part {mesh}: mesh part shape"))
            });
            let kept: Vec<f32> = stock
                .parts()
                .enumerate()
                .filter(|&(index, _)| with_shape || index != mesh)
                .map(|(_, part)| part.start_time)
                .collect();
            assert_eq!(
                converted
                    .parts
                    .iter()
                    .map(|part| part.common.start_time)
                    .collect::<Vec<_>>(),
                kept
            );
            assert_eq!((meshes, warned), if with_shape { (1, false) } else { (0, true) });
        }
    }

    /// MAP-096, MAP-097, MAP-151, MAP-153 to MAP-155, MAP-158 and MAP-159: synthetic bundles (all four part kinds,
    /// a 16-slot legacy bundle, version-0 billboards and version-3 particles) through the stock reader and a run in
    /// process; every converted field against the stock field it comes from.
    #[test]
    fn map_096_097_151_to_159_bundles_to_effects() {
        use cs_formats::{
            effect::{self, EmitKind, PartKind},
            mesh::BlendFactor,
        };
        use ko_formats::effects::{Emission, FxBundle, PartData};

        use crate::{
            report::RunOptions,
            test_support::{Client, convert_with},
            zone::zone_fixture,
        };

        const PARTS: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/fxb_read/v3-parts.fxb");
        const SHORT: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/fxb_read/v1-short.fxb");
        let client = Client::new();
        client
            .file("fx/parts.fxb", PARTS)
            .file("fx/short.fxb", SHORT)
            .file("fx/board.fxb", bundle(2, 0, 7))
            .file("fx/spray.fxb", bundle(1, 3, 8))
            .file("fx/saturated.fxb", bundle(2, 0, 11))
            .file("fx/shapes/emitter.n3shape", empty_shape())
            .file("fx/shapes/mesh.n3shape", empty_shape());
        for frame in 0..4 {
            client.file(&format!("fx/frames/p{frame:04}.dxt"), zone_fixture::dxt());
        }
        let options = RunOptions {
            all: true,
            only: ["fxb".to_owned(), "texture".to_owned()].into(),
            ..RunOptions::default()
        };
        let (package, report) = convert_with(&client, options);
        let effect = |id: &str| {
            effect::read(
                &package
                    .asset(&id.parse().unwrap())
                    .unwrap_or_else(|| panic!("{id}"))
                    .bytes,
            )
            .unwrap()
        };
        let warned = |file: &str, text: &str| {
            report
                .warnings
                .iter()
                .any(|w| w.file == file && w.reason.contains(text))
        };

        // MAP-150: the bundle at its stock path; MAP-154: blend factor 11 fails the part, reported.
        assert!(package.asset(&"fx/saturated.cseffect".parse().unwrap()).is_none());
        assert!(
            report.errors.iter().any(|error| error.file == "fx/saturated.fxb"
                && error.reason.contains("unsupported blend factor 11"))
        );

        // MAP-096: a 16-slot legacy bundle reads with the slot table ending at EOF, reported per file.
        let short = FxBundle::from_slice(SHORT).unwrap();
        assert_eq!(short.slots.len(), 16);
        assert!(warned(
            "fx/short.fxb",
            "MAP-096: legacy slot table stops at EOF after 16 slots"
        ));
        let converted = effect("fx/short.cseffect");
        assert_eq!(converted.parts.len(), short.parts().count());
        assert_eq!(converted.flags & 2, 0);

        // MAP-153: the header of a version-3 bundle.
        let stock = FxBundle::from_slice(PARTS).unwrap();
        let converted = effect("fx/parts.cseffect");
        assert_eq!(converted.forward, -1);
        assert_eq!((converted.life, stock.life), (10.0, 12.0));
        assert_eq!(converted.speed, stock.speed);
        assert_eq!(converted.flags, 0b11);
        assert_eq!(converted.shake_delay, 0.75);
        let parts: Vec<_> = stock.parts().collect();
        assert_eq!(converted.parts.len(), 4);
        for (part, stock) in converted.parts.iter().zip(&parts) {
            let (common, s) = (&part.common, &stock.common);
            // MAP-151 and MAP-154.
            assert_eq!(common.start_time, stock.start_time);
            assert_eq!(common.life, s.loaded_life());
            assert_eq!((common.fade_in, common.fade_out), (s.fade_in, s.fade_out));
            assert_eq!(common.offset, mirrored(s.offset));
            assert_eq!(common.velocity, mirrored(s.velocity));
            assert_eq!(common.acceleration, mirrored(s.acceleration));
            assert_eq!(common.frame_rate, s.frames_per_second);
            // MAP-159: spin by part kind.
            let [x, y, z] = s.spin_rate;
            let spin = match &stock.data {
                PartData::Particle(_) | PartData::Mesh(_) => [-x, -y, z],
                PartData::Billboard(_) => [x, y, z],
                PartData::GroundBoard(_) => [x, -y, z],
            };
            assert_eq!(common.spin, spin);
        }
        assert_eq!(parts[0].common.blink.as_ref().unwrap().show_time, 4.0);
        assert_eq!(converted.parts[0].common.show_time, 4.0);
        // MAP-154 and MAP-097: frames from the texture base and the four-digit index; the missing P0004 stays an
        // empty entry; mesh parts have none.
        assert_eq!(
            converted.parts[0].common.frames,
            [
                Some("fx/frames/p0000.ktx2"),
                Some("fx/frames/p0001.ktx2"),
                Some("fx/frames/p0002.ktx2"),
                Some("fx/frames/p0003.ktx2"),
                None
            ]
            .map(|frame| frame.map(str::to_owned))
        );
        assert!(converted.parts[2].common.frames.is_empty());

        // MAP-155.
        let (PartKind::Particle(particle), PartData::Particle(p)) =
            (&converted.parts[0].kind, &parts[0].data)
        else {
            panic!("particle first")
        };
        assert_eq!(converted.parts[0].common.frame_flags, 1);
        assert_eq!(
            (particle.max_particles as u32, particle.burst as u32),
            (p.max_particles, p.burst_count)
        );
        assert_eq!(particle.emit_kind, EmitKind::Gather);
        let Emission::Gather { point } = p.emission else {
            panic!("gather")
        };
        assert_eq!(particle.gather_point, mirrored(point));
        assert_eq!(particle.emit_direction, mirrored(p.emit_direction));
        assert_eq!(
            (particle.box_min, particle.box_max),
            (mirrored(p.spawn_box_min), mirrored(p.spawn_box_max))
        );
        assert_eq!(
            (particle.speed, particle.gravity),
            (p.particle_speed, p.particle_gravity)
        );
        assert_eq!((particle.size_min, particle.size_max), (p.size_min, p.size_max));
        assert_eq!(
            (particle.life_min, particle.life_max),
            (p.particle_life_min, p.particle_life_max)
        );
        assert_eq!((particle.texture_spin, particle.grow), (p.texture_spin, p.growth));
        assert_eq!(particle.particle_spin, -p.particle_spin);
        assert_eq!(particle.flags, 0b11);
        assert_eq!(particle.keys.len(), 100);
        assert_eq!(
            particle.keys[..3],
            [[0xff, 0xff, 0xfe, 0xff], [0x11, 0x22, 0x33, 0x80], [0xff; 4]]
        );
        assert_eq!(
            particle.emitter_shape.as_deref(),
            Some("fx/shapes/emitter.shape.glb")
        );
        assert_eq!(particle.emitter_rate, p.emitter_shape.as_ref().unwrap().fps);

        // MAP-158.
        let (PartKind::Ground(ground), PartData::GroundBoard(g)) = (&converted.parts[3].kind, &parts[3].data)
        else {
            panic!("ground board last")
        };
        assert_eq!(
            (ground.size, ground.grow),
            ([g.size_x, g.size_z], [g.grow_x, g.grow_z])
        );
        assert_eq!((ground.lift, ground.flags), (0.25, 1));
        // Q-2347: a board without the file's flag rests on objects too.
        let flat = ko_formats::effects::GroundBoard {
            size_x: g.size_x,
            size_z: g.size_z,
            grow_x: g.grow_x,
            grow_z: g.grow_z,
            loop_frames: g.loop_frames,
            lift: g.lift,
            on_objects: false,
            later_3: g.later_3,
        };
        assert_eq!(super::ground(&flat).flags, 1);

        // MAP-154: version-2 render bits and blend factors; the unknown bit 0x800 dropped and reported.
        let board = effect("fx/board.cseffect");
        assert_eq!(board.parts[0].common.state, 0b1101_1011);
        assert_eq!(board.parts[0].common.src_factor, BlendFactor::DstAlpha);
        assert!(warned(
            "fx/board.fxb",
            "MAP-154: slot 0: dropped render bits 0x800"
        ));
        assert_eq!(
            effect("fx/spray.cseffect").parts[0].common.src_factor,
            BlendFactor::InvDstAlpha
        );
        // MAP-155: particles always loop their frames; version 3 has one size and no texture spin or growth.
        let spray = effect("fx/spray.cseffect");
        let PartKind::Particle(particle) = &spray.parts[0].kind else {
            panic!("particle")
        };
        assert_eq!(spray.parts[0].common.frame_flags, 1);
        assert_eq!(particle.size_min, particle.size_max);
        assert_eq!(
            (particle.texture_spin, particle.grow, particle.flags),
            (0.0, [0.0; 2], 0)
        );
        assert_eq!(particle.keys[0], [0x12, 0x34, 0x56, 0x80]);
        assert!(particle.keys[1..].iter().all(|key| *key == [0xff; 4]));
    }

    /// MAP-150: in a default run rooted at an NPC looks row (51g §2.10: column 16 a part, column 17 an effect plug,
    /// CONV-012), the plug becomes `chr/<name>.csfxplug`, its bundle an effect at its stock path and the bundle's
    /// frames textures; a frame the character part also uses is kept whole (SET-021: effect textures are in no
    /// texture group) and reported. The unreferenced files under `fx\` are listed as unused. Stock readers,
    /// synthetic files, in process.
    #[test]
    fn map_150_effect_assets_shared_frames_and_unused_fx_files() {
        use ko_formats::tbl::{Cell, Column};

        use crate::{
            test_support::{Client, character_fixture as fixture, convert, tbl, text},
            zone::zone_fixture,
        };

        const PARTS: &[u8] = include_bytes!("../../../ko-formats/fuzz/seed_corpus/fxb_read/v3-parts.fxb");
        let sized = |text: &str| {
            let mut bytes = (text.len() as i32).to_le_bytes().to_vec();
            bytes.extend(text.as_bytes());
            bytes
        };
        // The character part's first texture is the bundle's first frame.
        let part = fixture::part();
        let base = sized("Demo\\Base.DXT");
        let at = part
            .windows(base.len())
            .position(|window| window == base)
            .unwrap();
        let part = [&part[..at], &sized("FX\\Frame0000.DXT"), &part[at + base.len()..]].concat();
        // An effect plug (51e §3.2) of one entry hanging `Fx\Board.fxb` (one frame) on joint 9.
        let mut plug = sized("plug name");
        plug.extend(1_i32.to_le_bytes());
        plug.extend(sized("entry name"));
        plug.extend(sized("Fx\\Board.fxb"));
        plug.extend(9_i32.to_le_bytes());
        plug.extend(
            [1.0_f32, 2.0, 3.0, 3.0, 2.0, 1.0, 0.5]
                .iter()
                .flat_map(|v| v.to_le_bytes()),
        );
        plug.extend((-1_i32).to_le_bytes());
        // One NPC looks row (37 columns): column 16 the part, column 17 the effect plug.
        let columns: Vec<_> = [Column::U32]
            .into_iter()
            .chain([Column::String; 16])
            .chain([Column::I32; 18])
            .chain([Column::U8; 3])
            .collect();
        let row: Vec<_> = std::iter::once(Cell::U32(301))
            .chain((2..=17).map(|column| {
                text(match column {
                    16 => "Demo\\Body.N3CPart",
                    17 => "Chr\\Named.n3fxplug",
                    _ => "",
                })
            }))
            .chain((0..18).map(|_| Cell::I32(0)))
            .chain([Cell::U8(0), Cell::U8(100), Cell::U8(100)])
            .collect();
        let client = Client::new();
        client
            .file("data/npc_looks.tbl", tbl(&columns, &[row]))
            .file("chr/named.n3fxplug", plug)
            .file("fx/board.fxb", bundle(2, 0, 5))
            .file("fx/frame0000.dxt", zone_fixture::dxt())
            .file("demo/body.n3cpart", part)
            .file("demo/alternate.dxt", fixture::dxt())
            .file("demo/body.n3cskins", fixture::skins())
            .file("fx/stray.fxb", PARTS)
            .file("fx/stray.n3vmesh", [0; 8])
            .file("fx/stray.tga", [0; 18]);
        let (package, report) = convert(&client);
        for id in ["chr/named.csfxplug", "fx/board.cseffect", "fx/frame0000.ktx2"] {
            assert!(package.asset(&id.parse().unwrap()).is_some(), "{id}");
        }
        let deviations = |requirement: &str| -> Vec<&String> {
            report
                .deviations
                .iter()
                .filter(|deviation| deviation.requirement == requirement)
                .flat_map(|deviation| &deviation.files)
                .collect()
        };
        assert_eq!(deviations("MAP-150"), ["fx/frame0000.dxt"]);
        assert!(!deviations("MAP-025").contains(&&"fx/frame0000.dxt".to_owned()));
        for file in ["fx/stray.fxb", "fx/stray.n3vmesh", "fx/stray.tga"] {
            assert!(
                report.unused_files.contains(file),
                "{file}: {:?}",
                report.unused_files
            );
        }
        assert!(!report.unused_files.contains("fx/board.fxb"));
    }

    /// MAP-160 (Q-2633): a plug entry with a zero direction is left out with a warning, and a plug with no entry left
    /// makes no asset, with a warning, not an error.
    #[test]
    fn map_160_q_2633_a_plug_with_no_entry_left_makes_no_asset() {
        use cs_formats::effect::plug as plugs;

        use crate::{
            report::RunOptions,
            test_support::{Client, convert_with},
        };

        let sized = |bytes: &mut Vec<u8>, text: &str| {
            bytes.extend((text.len() as i32).to_le_bytes());
            bytes.extend(text.as_bytes());
        };
        let plug = |entries: &[(&str, [f32; 3])]| {
            let mut plug = Vec::new();
            sized(&mut plug, "plug name");
            plug.extend((entries.len() as i32).to_le_bytes());
            for (bundle, direction) in entries {
                sized(&mut plug, "entry name");
                sized(&mut plug, bundle);
                plug.extend(9_i32.to_le_bytes());
                plug.extend(
                    [1.0_f32, 2.0, 3.0]
                        .into_iter()
                        .chain(*direction)
                        .chain([0.5])
                        .flat_map(f32::to_le_bytes),
                );
                plug.extend(1_i32.to_le_bytes());
            }
            plug
        };
        let client = Client::new();
        client
            .file("fx/board.fxb", bundle(2, 0, 5))
            .file(
                "chr/empty.n3fxplug",
                plug(&[("fx/board.fxb", [0.0; 3]), ("fx/none.fxb", [1.0, 0.0, 0.0])]),
            )
            .file(
                "chr/half.n3fxplug",
                plug(&[("fx/board.fxb", [0.0; 3]), ("fx/board.fxb", [0.0, 1.0, 0.0])]),
            );
        let options = RunOptions {
            all: true,
            only: ["fxb".to_owned(), "n3fxplug".to_owned()].into(),
            ..RunOptions::default()
        };
        let (package, report) = convert_with(&client, options);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let warned = |file: &str, text: &str| {
            report
                .warnings
                .iter()
                .any(|w| w.file == file && w.reason.contains(text))
        };
        assert!(package.asset(&"chr/empty.csfxplug".parse().unwrap()).is_none());
        assert!(warned(
            "chr/empty.n3fxplug",
            "omitted entry 0 with a zero direction"
        ));
        assert!(warned(
            "chr/empty.n3fxplug",
            "omitted entry 1 with unavailable bundle"
        ));
        assert!(warned(
            "chr/empty.n3fxplug",
            "no entry is left, so the plug makes no asset"
        ));
        let half = plugs::parse(
            "chr/half.csfxplug",
            &package
                .asset(&"chr/half.csfxplug".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        assert_eq!(half.entry.len(), 1);
        assert_eq!(half.entry[0].direction, [0.0, 1.0, 0.0]);
        assert!(warned(
            "chr/half.n3fxplug",
            "omitted entry 0 with a zero direction"
        ));
        assert!(!warned("chr/half.n3fxplug", "no entry is left"));
    }

    /// MAP-160: effect plugs drop the name headers; each entry names its bundle's effect, keeps the joint, mirrors
    /// offset and direction on x (the joint frame), keeps the scale and maps the behaviour. MAP-162: the glow
    /// descriptor's fixed values, with and without a tail, a non-billboard skin refused, and the glow numbers items
    /// can show (class 110: the strongest of fire, ice and lightning picks G, G + 10 or G + 20, and none of the three
    /// no glow, Q-1896) from the stock item tables.
    #[test]
    fn map_160_162_effect_plugs_and_glows() {
        use std::collections::BTreeMap;

        use cs_formats::effect::{PlugShow, glow as glows, plug as plugs};
        use ko_formats::{
            effects::{ItemBaseEffects, ItemExtensionEffects},
            tbl::Table,
        };

        use crate::{
            glow,
            report::RunOptions,
            test_support::{Client, convert_with},
        };

        let sized = |bytes: &mut Vec<u8>, text: &str| {
            bytes.extend((text.len() as i32).to_le_bytes());
            bytes.extend(text.as_bytes());
        };
        let mut plug = Vec::new();
        sized(&mut plug, "plug name");
        plug.extend(4_i32.to_le_bytes());
        for (bundle, show) in [
            ("FX\\Board.FXB", 2_i32),
            ("fx/spray.fxb", -1),
            ("fx/board.fxb", 1),
            ("fx/none.fxb", 1),
        ] {
            sized(&mut plug, "entry name");
            sized(&mut plug, bundle);
            plug.extend(9_i32.to_le_bytes());
            plug.extend(
                [1.0_f32, 2.0, 3.0, 3.0, 2.0, 1.0, 0.5]
                    .iter()
                    .flat_map(|v| v.to_le_bytes()),
            );
            plug.extend(show.to_le_bytes());
        }
        let client = Client::new();
        client
            .file("fx/board.fxb", bundle(2, 0, 5))
            .file("fx/spray.fxb", bundle(1, 3, 5))
            .file("chr/joint.n3fxplug", plug);
        let options = RunOptions {
            all: true,
            only: ["fxb".to_owned(), "n3fxplug".to_owned()].into(),
            ..RunOptions::default()
        };
        let (package, report) = convert_with(&client, options);
        let bytes = |id: &str| {
            package
                .asset(&id.parse().unwrap())
                .unwrap_or_else(|| panic!("{id}"))
                .bytes
                .clone()
        };

        let converted = plugs::parse("chr/joint.csfxplug", &bytes("chr/joint.csfxplug")).unwrap();
        assert_eq!(
            converted
                .entry
                .iter()
                .map(|entry| (entry.effect.as_str(), entry.show))
                .collect::<Vec<_>>(),
            [
                ("fx/board.cseffect", PlugShow::Periodic),
                ("fx/spray.cseffect", PlugShow::Always),
                ("fx/board.cseffect", PlugShow::Moving)
            ]
        );
        assert_eq!(converted.entry[0].period, 6.0);
        for entry in &converted.entry {
            assert_eq!((entry.joint, entry.scale), (9, 0.5));
            assert_eq!(
                (entry.offset, entry.direction),
                ([-1.0, 2.0, 3.0], [-3.0, 2.0, 1.0])
            );
        }
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.file == "chr/joint.n3fxplug"
                    && warning.reason == "MAP-160: omitted entry 3 with unavailable bundle \"fx/none.fxb\"")
        );

        let skin: cs_pack_core::AssetId = "fx/board.cseffect".parse().unwrap();
        let tail: cs_pack_core::AssetId = "fx/spray.cseffect".parse().unwrap();
        assert!(glow::has_billboard(&bytes(skin.as_str())).unwrap());
        assert!(!glow::has_billboard(&bytes(tail.as_str())).unwrap());
        let yaw = std::f32::consts::PI / 36.0;
        for (id, tail, count) in [(61, Some(&tail), 2), (10041, None, 0)] {
            let asset = glow::asset(id, &skin, tail, count, &package).unwrap();
            let asset = asset.asset();
            assert_eq!(asset.id.as_str(), format!("fx/glow/{id}.csglow"));
            let parsed = glows::parse(asset.id.as_str(), &asset.bytes).unwrap();
            assert_eq!(
                (parsed.effect.as_str(), parsed.skin_part),
                ("fx/board.cseffect", 0)
            );
            assert_eq!((parsed.jitter_steps, parsed.jitter_step), (1000, 0.01));
            assert_eq!(
                (parsed.pulse.amplitude, parsed.pulse.offset, parsed.pulse.rate),
                (0.07, 0.035, 1.2)
            );
            assert_eq!(
                parsed
                    .layer
                    .iter()
                    .map(|layer| (layer.yaw, layer.push, layer.frame_offset))
                    .collect::<Vec<_>>(),
                [(0.0, 0, 0), (yaw, 1, 1), (-yaw, -1, 2)]
            );
            assert_eq!(parsed.tail.effect.as_deref(), tail.map(|id| id.as_str()));
            assert_eq!((parsed.tail.count, parsed.tail.scale), (count, 0.7));
            assert_eq!(parsed.tail.region_start, [0.75, 0.25, 0.25]);
            assert_eq!(
                (parsed.tail.region_steps, parsed.tail.region_step),
                (50, [-0.01, 0.01, 0.01])
            );
        }

        let base = Table::from_slice(include_bytes!(
            "../../../ko-formats/src/effects/fixtures/item_org_us.tbl"
        ))
        .unwrap();
        let base = ItemBaseEffects::from_table(&base).unwrap();
        let ext_table = Table::from_slice(include_bytes!(
            "../../../ko-formats/src/effects/fixtures/item_ext_7_us.tbl"
        ))
        .unwrap();
        let ext = ItemExtensionEffects::from_table(&ext_table).unwrap();
        assert_eq!((base[0].item_kind, base[0].element_effect / 1000), (110, 9876));
        assert_eq!(ext[0].elemental_damage, [3, 4, 5, 6]);
        let hit = ext[0].weapon_effect + 2;
        let (glow_ids, hits) = glow::item_effects(&base, &BTreeMap::from([(7, ext)]));
        // Lightning (5) beats fire (3) and ice (4): G + 20. The hit effect is X + 2.
        assert_eq!(glow_ids.into_iter().collect::<Vec<_>>(), [9876 + 20]);
        assert_eq!(hits.into_iter().collect::<Vec<_>>(), [hit]);
        // Q-1896: the same row with no fire, ice or lightning damage (its poison kept) has no glow; the hit stays X + 2.
        let mut ext = ItemExtensionEffects::from_table(&ext_table).unwrap();
        ext[0].elemental_damage[..3].fill(0);
        let extensions = BTreeMap::from([(7, ext)]);
        let (glow_ids, hits) = glow::item_effects(&base, &extensions);
        assert_eq!(glow_ids.len(), 0, "{glow_ids:?}");
        assert_eq!(hits.into_iter().collect::<Vec<_>>(), [hit]);
        let named = glow::named_effects(&base, &extensions);
        assert!(
            !named.is_empty()
                && named
                    .iter()
                    .all(|named| named.glow.is_none() && named.extension + 2 == hit),
            "{named:?}"
        );
    }

    /// MAP-154 (Q-2582): two effects whose parts take 3 frames of a 2 × 2 sheet name its three cells, which are cut
    /// once; the sheet's own texture goes, as nothing uses it whole. With a third effect that uses it whole, it stays.
    #[test]
    fn map_154_q_2582_picture_sheets_are_cut_once() {
        use cs_formats::effect;
        use ko_formats::effects::fixture::SyntheticBundle;

        use crate::{
            report::RunOptions,
            test_support::{Client, convert_with},
        };

        // The sheet every synthetic part names: `fx/frame0000.dxt`, 16 × 16 DXT1 without mips, 2 × 2 cells of 8.
        let mut sheet = 4_i32.to_le_bytes().to_vec();
        sheet.extend(b"testNTF\x03");
        for word in [16, 16, u32::from_le_bytes(*b"DXT1"), 0] {
            sheet.extend(word.to_le_bytes());
        }
        sheet.extend((0..16_u8).flat_map(|block| [block, 0, 0, 0, 0, 0, 0, 0]));
        // The 16-bit fallback copy at half size, which a DXT file without mips stores (51a §1).
        sheet.extend([0; 8 * 8 * 2]);
        let mut particle = SyntheticBundle::new(6, 1, 11);
        particle.grid = [2, 2, 3];
        let mut board = SyntheticBundle::new(6, 2, 9);
        board.grid = [2, 2, 3];
        let run = |whole: bool| {
            let client = Client::new();
            client
                .file("fx/frame0000.dxt", sheet.clone())
                .file("fx/sheet_particle.fxb", particle.bytes())
                .file("fx/sheet_board.fxb", board.bytes());
            if whole {
                client.file("fx/plain.fxb", SyntheticBundle::new(6, 2, 8).bytes());
            }
            convert_with(
                &client,
                RunOptions {
                    all: true,
                    only: ["fxb".to_owned(), "texture".to_owned()].into(),
                    ..RunOptions::default()
                },
            )
        };
        let (package, report) = run(false);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let effect = |id: &str| {
            effect::read(
                &package
                    .asset(&id.parse().unwrap())
                    .unwrap_or_else(|| panic!("{id}"))
                    .bytes,
            )
            .unwrap()
        };
        let sheet_id = "fx/frame0000.ktx2";
        let cells: Vec<String> = (0..3)
            .map(|n| format!("fx/frame0000_cell_2x2_{n:02}.ktx2"))
            .collect();
        for id in ["fx/sheet_particle.cseffect", "fx/sheet_board.cseffect"] {
            let frames: Vec<Option<String>> = effect(id).parts[0].common.frames.clone();
            assert_eq!(
                frames,
                cells.iter().cloned().map(Some).collect::<Vec<_>>(),
                "{id}"
            );
        }
        for cell in &cells {
            assert!(package.asset(&cell.parse().unwrap()).is_some(), "{cell}");
        }
        assert!(
            package
                .asset(&"fx/frame0000_cell_2x2_03.ktx2".parse().unwrap())
                .is_none()
        );
        assert!(
            package.asset(&sheet_id.parse().unwrap()).is_none(),
            "the sheet no part uses whole goes"
        );
        let (package, report) = run(true);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(
            package.asset(&sheet_id.parse().unwrap()).is_some(),
            "the sheet used whole stays"
        );
        assert!(package.asset(&cells[2].parse().unwrap()).is_some());
    }

    /// 51e §1.11 (Q-1876): later bundles convert. Version 5's `long_life` keeps the effect's life above ten seconds;
    /// each unsettled field holding anything but 0 is a warning naming the bundle and the field, and the bundle still
    /// converts, a second texture or shape drawn as absent (Q-1879). Bytes after a later bundle's last field are a
    /// warning giving their count and whether any is not 0, and the bundle draws as without them (Q-1879). Particle
    /// type 11 and billboard type 9 draw as type 10 and type 8: a grid of 1, 1, 1 silently, another named with its
    /// values and not applied, and inspect shows it (Q-1895). A part's life is clamped to ten seconds unless the run
    /// is the character studio's on a client of 2145 or later.
    #[test]
    fn map_150_later_bundles_convert() {
        use cs_formats::effect;
        use ko_formats::effects::fixture::SyntheticBundle;

        use crate::{
            report::RunOptions,
            test_support::{Client, convert_with},
            version::{LaterLayouts, LaterReport, VersionReport},
        };

        let mut long = SyntheticBundle::new(5, 2, 7);
        long.long_life = true;
        let mut unsettled = SyntheticBundle::new(6, 1, 10);
        unsettled.common_version = 4;
        unsettled.unsettled = 3;
        let mut named = SyntheticBundle::new(6, 3, 9);
        named.common_version = 4;
        let mut tailed = SyntheticBundle::new(6, 2, 8);
        let client = Client::new();
        client
            .file("fx/long.fxb", long.bytes())
            .file("fx/plain.fxb", SyntheticBundle::new(4, 2, 7).bytes())
            .file("fx/unsettled.fxb", unsettled.bytes())
            .file("fx/untailed.fxb", tailed.bytes())
            .file("fx/object/shape.n3shape", empty_shape())
            .file("fx/unnamed.fxb", named.bytes());
        named.unsettled = 3;
        client.file("fx/named.fxb", named.bytes());
        for (file, tail) in [("fx/zeros.fxb", vec![0; 4]), ("fx/tailed.fxb", vec![0, 2, 9])] {
            tailed.tail = tail;
            client.file(file, tailed.bytes());
        }
        // MAP-155 (Q-2582): a particle's own thinning range, the right way round and the wrong.
        for (file, thin) in [
            ("fx/thin_wrong.fxb", [50.0, 40.0]),
            ("fx/thin_right.fxb", [10.0, 50.0]),
        ] {
            let mut part = SyntheticBundle::new(6, 1, 10);
            part.thin = thin;
            client.file(file, part.bytes());
        }
        // Q-1895: each kind at its type 10 or type 8, and at type 11 or type 9 with a grid of 1, 1, 1 and another.
        let grids = [("particle", 1, 10, [4, 4, 15]), ("billboard", 2, 8, [8, 8, 20])];
        for (name, kind, base, grid) in grids {
            let mut part = SyntheticBundle::new(6, kind, base);
            part.common_version = 4;
            client.file(&format!("fx/{name}.fxb"), part.bytes());
            part.type_version = base + 1;
            client.file(&format!("fx/{name}_plain.fxb"), part.bytes());
            part.grid = grid;
            client.file(&format!("fx/{name}_grid.fxb"), part.bytes());
        }
        let run_in = |versions, scope| {
            convert_with(
                &client,
                RunOptions {
                    all: true,
                    only: ["fxb".to_owned()].into(),
                    versions,
                    scope,
                    ..RunOptions::default()
                },
            )
        };
        let run = |versions| run_in(versions, None);
        let (package, report) = run(None);
        let effect = |package: &crate::writer::Package, id: &str| {
            effect::read(
                &package
                    .asset(&id.parse().unwrap())
                    .unwrap_or_else(|| panic!("{id}"))
                    .bytes,
            )
            .unwrap()
        };
        let long = effect(&package, "fx/long.cseffect");
        assert_eq!(long.life, 12.0, "long_life keeps the bundle's life");
        assert_eq!(
            long.parts[0].common.life, 10.0,
            "a 1534 run clamps the part's life"
        );
        assert_eq!(effect(&package, "fx/plain.cseffect").life, 10.0);
        // Drawn as if 0: the unsettled names are left out, the bundle converts and each field is named.
        let converted = effect(&package, "fx/unsettled.cseffect");
        assert_eq!(converted.parts.len(), 1);
        let warned: Vec<&str> = report
            .warnings
            .iter()
            .filter(|warning| warning.file == "fx/unsettled.fxb")
            .map(|warning| warning.reason.as_str())
            .collect();
        for field in [
            "the bundle: unsettled field later_4a is not 0; drawn as if 0",
            "the bundle: unsettled field later_4b is not 0; drawn as if 0",
            "the bundle: unsettled field later_6 is not 0; drawn as if 0",
            // Q-2582: the fixed tilt is named as such; the second texture needs no line.
            "part 0: later_8 sets a fixed tilt; drawn facing the camera",
            "part 0: unsettled field later_10 is not 0; drawn as if 0",
        ] {
            assert!(
                warned.iter().any(|reason| reason.contains(field)),
                "{field}: {warned:?}"
            );
        }
        assert!(report.warnings.iter().all(|warning| {
            [
                "fx/unsettled.fxb",
                "fx/named.fxb",
                "fx/particle_grid.fxb",
                "fx/billboard_grid.fxb",
            ]
            .contains(&warning.file.as_str())
                || !warning.reason.contains("unsettled")
        }));
        let warns = |file: &str, text: &str| {
            report
                .warnings
                .iter()
                .any(|warning| warning.file == file && warning.reason.contains(text))
        };
        // Q-1879, Q-2582: a mesh part naming a second texture and a second shape (the later client's HDR copies)
        // draws as the part naming neither, and neither is reported.
        assert_eq!(
            effect(&package, "fx/named.cseffect"),
            effect(&package, "fx/unnamed.cseffect")
        );
        for field in ["texture_2", "shape_2"] {
            assert!(
                !report
                    .warnings
                    .iter()
                    .any(|warning| warning.reason.contains(field)),
                "{field}"
            );
        }
        // MAP-155 (Q-2582): the thinning range is carried, far made near + 0.01 where it isn't above near.
        for (id, range) in [
            ("fx/thin_wrong.cseffect", (50.0, 50.01)),
            ("fx/thin_right.cseffect", (10.0, 50.0)),
        ] {
            let converted = effect(&package, id);
            let effect::PartKind::Particle(particle) = &converted.parts[0].kind else {
                panic!("{id}: not a particle");
            };
            assert_eq!((particle.thin_near, particle.thin_far), range, "{id}");
        }
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("thinning range"))
        );
        // Q-1879: the bytes after a later bundle's last field are reported, and it draws as without them.
        let untailed = effect(&package, "fx/untailed.cseffect");
        for (file, id, text) in [
            (
                "fx/zeros.fxb",
                "fx/zeros.cseffect",
                "4 bytes after the last field, all 0; not read",
            ),
            (
                "fx/tailed.fxb",
                "fx/tailed.cseffect",
                "3 bytes after the last field, some not 0; not read",
            ),
        ] {
            assert_eq!(effect(&package, id), untailed, "{file}");
            assert!(warns(file, text), "{file}: {:?}", report.warnings);
        }
        assert!(!warns("fx/untailed.fxb", "after the last field"));
        // Q-1895: particle type 11 and billboard type 9 convert to their type 10 and type 8 effect; a grid of 1, 1, 1
        // is silent, another is named with its values and not applied. inspect shows the grid.
        for (name, _, _, [a, b, c]) in grids {
            let drawn = effect(&package, &format!("fx/{name}.cseffect"));
            assert_eq!(drawn.parts.len(), 1, "{name}");
            let plain = format!("fx/{name}_plain.fxb");
            let grid = format!("fx/{name}_grid.fxb");
            assert_eq!(
                effect(&package, &format!("fx/{name}_plain.cseffect")),
                drawn,
                "{name}"
            );
            assert_eq!(
                effect(&package, &format!("fx/{name}_grid.cseffect")),
                drawn,
                "{name}"
            );
            assert!(
                report.warnings.iter().all(|warning| warning.file != plain),
                "{plain}: {:?}",
                report.warnings
            );
            let reasons: Vec<&str> = report
                .warnings
                .iter()
                .filter(|warning| warning.file == grid)
                .map(|warning| warning.reason.as_str())
                .collect();
            // Q-2582: a part with a sheet and one texture has no line; without the sheet converted it draws as the
            // part without one.
            assert!(reasons.is_empty(), "{grid}: {reasons:?}");
            let bytes = std::fs::read(client.root().join(&grid)).unwrap();
            let inspected = crate::cli::effects::bundle_value(
                &ko_formats::effects::FxBundle::from_slice(&bytes).unwrap(),
            );
            assert_eq!(
                inspected["slots"][0]["data"]["later_grid"],
                serde_json::json!([a, b, c]),
                "{grid}"
            );
        }
        assert!(report.errors.is_empty(), "{:?}", report.errors);

        // The character studio's run on a 2145 client keeps the part's life too; `convert` on that client reads its
        // tables in their layouts but clamps the life as 1534 does (Q-2295).
        let later = || VersionReport {
            later: Some(LaterReport {
                layouts: LaterLayouts::Ko2145,
                tables: Default::default(),
                stand_ins: Default::default(),
                quests: None,
            }),
            ..VersionReport::default()
        };
        let scope = crate::pipeline::Scope {
            entries: ["fx/long.fxb".to_owned()].into(),
            ..Default::default()
        };
        let (package, _) = run_in(Some(later()), Some(scope));
        assert_eq!(effect(&package, "fx/long.cseffect").parts[0].common.life, 12.0);
        let (package, _) = run(Some(later()));
        assert_eq!(effect(&package, "fx/long.cseffect").parts[0].common.life, 10.0);
    }
}
