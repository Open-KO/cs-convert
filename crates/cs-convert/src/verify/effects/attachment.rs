use std::{collections::BTreeMap, sync::Arc};

use cs_formats::{
    effect::{self, PlugShow},
    mesh::Bounds,
};
use cs_profile::Profile;
use cs_world::effects::{
    EffectSettings, Primitive,
    attach::EffectPlugInstance,
    glow::{GlowInstance, GlowMesh},
};
use glam::{Mat4, Vec3};
use ko_eval::effects as stock;
use ko_formats::{
    coordinates,
    effects::{FxPlug, FxTable, PlugBehaviour},
};

use super::{
    Bundle, DT, FRAMES, Replay, Scene, Sources, StockGround, Target, Verification, compare, mirrored_matrix,
    read_file_exists, runtime, target_id,
};
use crate::index::{FileClass, extension};

pub(super) fn plugs(
    sources: &Sources<'_>,
    profile: &Profile,
    report: &super::ConversionReport,
    result: &mut Verification,
) {
    let selected = report.options.only.is_empty() || report.options.only.contains("n3fxplug");
    let mut found = 0;
    let mut converted = 0;
    for file in sources
        .index
        .files()
        .filter(|f| f.class() == FileClass::Data && extension(f.key()) == Some("n3fxplug"))
    {
        found += 1;
        let key = file.key();
        if !selected
            || !(report.options.all || !report.unused_files.contains(key))
            || !target_id(Target::EffectPlug, key)
                .is_ok_and(|id| read_file_exists(&sources.package.0.join(id.as_str())))
        {
            continue;
        }
        converted += 1;
        if let Err(reason) = plug(sources, profile, key, result) {
            result.fail(reason, 1);
        }
    }
    if let Some(coverage) = report.kinds.get("n3fxplug") {
        result.fail(
            "MAP-166 stock plug inventory differs from conversion report",
            usize::from(found != coverage.found),
        );
        result.fail(
            "MAP-166 converted plug coverage differs from conversion report",
            usize::from(converted != coverage.converted),
        );
    }
}

fn available_bundle<'a>(
    sources: &'a Sources<'_>,
    reference: &str,
) -> Option<(&'a str, cs_pack_core::AssetId)> {
    let source = sources.index.lookup(reference)?.key();
    let id = target_id(Target::Effect, source).ok()?;
    read_file_exists(&sources.package.0.join(id.as_str())).then_some((source, id))
}

fn plug(
    sources: &Sources<'_>,
    profile: &Profile,
    key: &str,
    result: &mut Verification,
) -> Result<(), &'static str> {
    let raw = FxPlug::read(
        sources
            .index
            .open(key)
            .map_err(|_| "MAP-166 unreadable stock plug")?,
    )
    .map_err(|_| "MAP-166 invalid stock plug")?;
    let asset = effect::plug::parse(
        "MAP-166 plug",
        &sources.package.read_target(Target::EffectPlug, key)?,
    )
    .map_err(|_| "MAP-166 invalid converted plug")?;
    let entries: Vec<_> = raw
        .entries
        .iter()
        .filter_map(|entry| Some((entry, available_bundle(sources, &entry.bundle)?)))
        .collect();
    if entries.len() != asset.entry.len() {
        return Err("MAP-166 plug entry count differs");
    }
    let mut bundles = BTreeMap::new();
    for ((raw, (source, id)), actual) in entries.iter().zip(&asset.entry) {
        let show = match raw.behaviour {
            PlugBehaviour::Always => PlugShow::Always,
            PlugBehaviour::Moving => PlugShow::Moving,
            PlugBehaviour::Periodic => PlugShow::Periodic,
        };
        if id.as_str() != actual.effect
            || i32::from(actual.joint) != raw.joint
            || show != actual.show
            || (show == PlugShow::Periodic && actual.period != 6.0)
            || actual.offset != coordinates::model_point(raw.offset)
            || actual.direction != coordinates::model_direction(raw.direction)
            || actual.scale != raw.scale
        {
            return Err("MAP-166 mapped plug entry differs");
        }
        if !bundles.contains_key(id.as_str()) {
            bundles.insert(id.to_string(), sources.bundle(source)?);
        }
    }
    let shapes = sources.shapes(&bundles.values().collect::<Vec<_>>())?;
    let sections = shapes.sections();
    let stock_shapes = shapes.evaluator(&sections);
    let bundles: Vec<_> = asset
        .entry
        .iter()
        .map(|entry| bundles.get(&entry.effect).ok_or("MAP-166 missing plug bundle"))
        .collect::<Result<_, _>>()?;
    let slots = bundles
        .iter()
        .map(|bundle| bundle.slots(&stock_shapes))
        .collect::<Result<Vec<_>, _>>()?;
    let replays: Vec<_> = (0..entries.len())
        .map(|i| Replay {
            stream: i as u32,
            ..Replay::default()
        })
        .collect();
    let callbacks: Vec<_> = replays.iter().map(Replay::stock_draw).collect();
    let mut draws: Vec<_> = callbacks.iter().map(|f| stock::Draws::with_replay(f)).collect();
    let stock_entries: Vec<_> = entries
        .iter()
        .map(|(entry, _)| stock::PlugEntry {
            joint: entry.joint,
            offset: entry.offset,
            direction: entry.direction,
            scale: entry.scale,
            behaviour: match entry.behaviour {
                PlugBehaviour::Always => stock::Behaviour::Always,
                PlugBehaviour::Moving => stock::Behaviour::Moving,
                PlugBehaviour::Periodic => stock::Behaviour::Periodic,
            },
            costume: true,
        })
        .collect();
    let mut expected = start_attachments(&stock_entries, &bundles, &slots, &mut draws)?;
    let mut runtime = runtime::<()>(profile, &shapes)?;
    let tagged: BTreeMap<_, _> = asset
        .entry
        .iter()
        .zip(&bundles)
        .map(|(entry, bundle)| (entry.effect.as_str(), bundle.with_frame_indices()))
        .collect();
    let mut random = replays.iter();
    let mut actual = EffectPlugInstance::new_with(
        &mut runtime,
        &asset,
        true,
        |id| tagged.get(id).cloned(),
        |rng| match random.next() {
            Some(replay) => replay.engine(rng),
            None => rng,
        },
    )
    .map_err(|_| "MAP-166 runtime plug initialization failed")?;
    let joints = asset
        .entry
        .iter()
        .map(|entry| usize::from(entry.joint) + 1)
        .max()
        .unwrap_or(0);
    let period = asset.entry.iter().any(|entry| entry.show == PlugShow::Periodic);
    let frames = if period { 420 } else { FRAMES };
    let mut primitives = Vec::new();
    for tick in 0..frames {
        let scene = Scene::new(tick);
        let world = path(tick, 0);
        let joints: Vec<_> = (0..joints).map(|joint| path(tick, joint + 1)).collect();
        let stock_joints: Vec<_> = joints
            .iter()
            .map(|joint| mirrored_matrix(joint.to_cols_array_2d()).to_cols_array_2d())
            .collect();
        let moving = tick % 36 < 24;
        let weapon_effects = tick % 48 < 36;
        let owner = stock::PlugOwner {
            world: mirrored_matrix(world.to_cols_array_2d()).to_cols_array_2d(),
            moving,
            weapon_effects,
        };
        let frame = scene.engine_frame();
        let half_turn = Mat4::from_scale(Vec3::new(-1.0, 1.0, -1.0));
        let model_joints: Vec<_> = stock_joints
            .iter()
            .map(|&joint| Mat4::from_cols_array_2d(&coordinates::model_matrix(joint)))
            .collect();
        actual.update(DT, frame, world * half_turn, &model_joints);
        actual.draw(
            frame,
            moving,
            EffectSettings {
                weapon_effects,
                ..Default::default()
            },
            &mut primitives,
        );
        let advance = |entries: &mut [stock::Attachment<'_>], draws: &mut [stock::Draws<'_>]| {
            entries
                .iter_mut()
                .zip(draws)
                .map(|(entry, draws)| {
                    entry
                        .advance(DT, &stock_joints, owner, scene.stock, &StockGround, draws)
                        .map_err(|_| "MAP-166 stock plug step failed")?
                        .ok_or("MAP-166 scripted joint missing")
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let expected_frames = advance(&mut expected, &mut draws)?;
        for (expected, actual) in expected_frames.iter().zip(actual.instances()) {
            compare::instance(&expected.bundle, actual, result);
        }
        fn visible<'a>(
            bundles: &[&'a super::Bundle],
            frames: &'a [stock::AttachmentFrame],
        ) -> Vec<(&'a super::Bundle, &'a stock::Frame)> {
            bundles
                .iter()
                .zip(frames)
                .filter(|(_, f)| f.visible)
                .map(|(&bundle, f)| (bundle, &f.bundle))
                .collect()
        }
        let visible_frames = visible(&bundles, &expected_frames);
        compare::primitives(&visible_frames, &primitives, &shapes, tick, result);
        for (replay, draws) in replays.iter().zip(&draws) {
            replay.compare(draws, result);
        }
        primitives.clear();
    }
    result.count("MAP-166 plugs", 1);
    result.count("MAP-166 plug entries", entries.len());
    result.count("MAP-166 plug frames", frames);
    Ok(())
}

fn start_attachments<'a>(
    entries: &[stock::PlugEntry],
    bundles: &[&super::Bundle],
    slots: &'a [Vec<Option<stock::Part<'a>>>],
    draws: &mut [stock::Draws<'_>],
) -> Result<Vec<stock::Attachment<'a>>, &'static str> {
    entries
        .iter()
        .zip(bundles)
        .zip(slots)
        .zip(draws)
        .map(|(((&entry, bundle), slots), draws)| {
            stock::Attachment::new(bundle.evaluator(slots), entry, draws)
                .map_err(|_| "MAP-166 stock plug initialization failed")
        })
        .collect()
}

fn path(tick: usize, joint: usize) -> Mat4 {
    let t = tick as f32 * DT;
    let phase = t * 0.7 + joint as f32 * 0.03;
    Mat4::from_translation(Vec3::new(
        phase.sin() * 0.7,
        (phase * 0.9).cos() * 0.2,
        phase.cos() * 0.5,
    )) * Mat4::from_rotation_y(phase.sin() * 0.8)
        * Mat4::from_rotation_x(phase.cos() * 0.4)
}

pub(super) fn glows(
    sources: &Sources<'_>,
    profile: &Profile,
    coverage: &super::EffectCoverage,
    result: &mut Verification,
) -> Result<(), &'static str> {
    let table = FxTable::read(
        sources
            .index
            .open(crate::effects_table::STOCK)
            .map_err(|_| "MAP-166 unreadable stock effect table")?,
    )
    .map_err(|_| "MAP-166 invalid stock effect table")?;
    let rows: BTreeMap<_, _> = table.rows.iter().map(|row| (row.id, row)).collect();
    let mut found = 0;
    for row in table.rows.iter() {
        let descriptor: cs_pack_core::AssetId = format!("fx/glow/{}.csglow", row.id)
            .parse()
            .map_err(|_| "MAP-166 invalid glow descriptor ID")?;
        if !read_file_exists(&sources.package.0.join(descriptor.as_str())) {
            continue;
        }
        found += 1;
        // MAP-162 (Q-1254): the clan-rank glow has no tail.
        let tail = (row.id != crate::effects_table::CLAN_RANK_GLOW)
            .then_some(row.id)
            .and_then(|id| id.checked_add(1))
            .and_then(|i| rows.get(&i))
            .and_then(|row| row.bundle_reference());
        if let Err(reason) = glow(
            sources,
            profile,
            &descriptor,
            row.bundle_reference(),
            tail,
            result,
        ) {
            result.fail(reason, 1);
        }
    }
    result.fail(
        "MAP-166 converted glow coverage differs from conversion report",
        usize::from(found != coverage.glows),
    );
    Ok(())
}

fn glow(
    sources: &Sources<'_>,
    profile: &Profile,
    id: &cs_pack_core::AssetId,
    raw_skin: Option<&str>,
    raw_tail: Option<&str>,
    result: &mut Verification,
) -> Result<(), &'static str> {
    let asset = effect::glow::parse("MAP-166 glow", &sources.package.read(id)?)
        .map_err(|_| "MAP-166 invalid converted glow")?;
    let (skin_source, skin_id) = raw_skin
        .and_then(|reference| available_bundle(sources, reference))
        .ok_or("MAP-166 missing stock glow skin")?;
    let tail_ref = raw_tail.and_then(|reference| available_bundle(sources, reference));
    if asset.effect != skin_id.as_str()
        || asset.tail.effect.as_deref() != tail_ref.as_ref().map(|(_, id)| id.as_str())
    {
        return Err("MAP-166 mapped glow bundle reference differs");
    }
    let skin = sources.bundle(skin_source)?;
    let tail = tail_ref
        .as_ref()
        .map(|(source, _)| sources.bundle(source))
        .transpose()?;
    let bundles: Vec<_> = std::iter::once(&skin).chain(tail.iter()).collect();
    let shapes = sources.shapes(&bundles)?;
    let sections = shapes.sections();
    let stock_shapes = shapes.evaluator(&sections);
    let skin_slots = skin.slots(&stock_shapes)?;
    let tail_slots = tail
        .as_ref()
        .map(|tail| tail.slots(&stock_shapes))
        .transpose()?
        .unwrap_or_default();
    let stock_skin = skin.evaluator(&skin_slots);
    let stock_tail = tail
        .as_ref()
        .map_or(stock::Bundle::default(), |tail| tail.evaluator(&tail_slots));
    let replay = [3, 4, 5].map(|stream| Replay {
        stream,
        ..Replay::default()
    });
    let callbacks = replay.each_ref().map(Replay::stock_draw);
    let mut draws = callbacks.each_ref().map(|f| stock::Draws::with_replay(f));
    let stock_mesh = stock::GlowMesh {
        bounds: stock::Bounds {
            min: [-0.3, -0.2, -0.4],
            max: [0.8, 0.5, 1.6],
        },
        first_normal: [0.0, 0.8, 0.6],
    };
    let mut expected = stock::Glow::new(stock_skin, stock_tail, stock_mesh, &mut draws)
        .map_err(|_| "MAP-166 stock glow initialization failed")?;
    let [x0, y0, z0] = stock_mesh.bounds.min;
    let [x1, y1, z1] = stock_mesh.bounds.max;
    let mesh = GlowMesh {
        asset: "synthetic/effect-mesh".into(),
        bounds: Bounds {
            min: [-x1, y0, z0],
            max: [-x0, y1, z1],
        },
        first_normal: coordinates::model_direction(stock_mesh.first_normal).into(),
        // Source meshes are unquantised, so the node transform is identity (MESH-004).
        node: glam::Mat4::IDENTITY,
    };
    let mut runtime = runtime::<()>(profile, &shapes)?;
    let mut random = replay.iter();
    let tagged_skin = skin.with_frame_indices();
    let tagged_tail = tail.as_ref().map(Bundle::with_frame_indices);
    let mut actual = GlowInstance::new_with(
        &mut runtime,
        Arc::new(asset),
        mesh,
        |id| {
            if id == skin_id.as_str() {
                Some(tagged_skin.clone())
            } else {
                tagged_tail.clone()
            }
        },
        |rng| match random.next() {
            Some(replay) => replay.engine(rng),
            None => rng,
        },
    )
    .map_err(|_| "MAP-166 runtime glow initialization failed")?;
    if actual.tails().len() != usize::from(tail.is_some()) * 2 {
        return Err("MAP-166 glow tail count differs");
    }
    let mut primitives = Vec::new();
    for tick in 0..FRAMES {
        let scene = Scene::new(tick);
        let frame = scene.engine_frame();
        let world = path(tick, 0);
        let visible = tick % 50 < 39;
        let stock_world = mirrored_matrix(world.to_cols_array_2d());
        let expected = expected
            .advance(
                DT,
                stock_world.to_cols_array_2d(),
                visible,
                scene.stock,
                &StockGround,
                &mut draws,
            )
            .map_err(|_| "MAP-166 stock glow step failed")?;
        actual.update(
            DT,
            frame,
            world * Mat4::from_quat(glam::Quat::from_array(coordinates::MODEL_HALF_TURN)),
        );
        actual.draw(frame, visible, EffectSettings::default(), &mut primitives);
        let layer_count = primitives
            .iter()
            .take_while(|p| matches!(p, Primitive::GlowLayer { .. }))
            .count();
        let (layers, tails) = primitives.split_at(layer_count);
        let expected_layers = expected.layers.as_slice().iter().flatten();
        result.fail(
            "MAP-166 glow layer count differs",
            usize::from(layers.len() != expected.layers.as_ref().map_or(0, |layers| layers.len())),
        );
        for (expected, actual) in expected_layers.zip(layers) {
            if let Primitive::GlowLayer {
                world_from_mesh,
                lod,
                surface,
                ..
            } = actual
            {
                result.count("MAP-166 glow layers", 1);
                result.fail(
                    "MAP-166 glow layer matrix differs",
                    usize::from(!compare::model_matrix(expected.matrix, *world_from_mesh)),
                );
                result.fail(
                    "MAP-166 glow layer distances differ",
                    usize::from(
                        (expected.lod_distance - lod).abs() > compare::TOLERANCE
                            || (expected.sort_distance - surface.sort_distance).abs() > compare::TOLERANCE,
                    ),
                );
                compare::compare_texture(expected.texture.index, surface.texture.as_deref(), result);
            }
        }
        replay[0].compare(&draws[0], result);
        if let Some(tail) = &tail {
            for (index, (expected, actual)) in expected.tails.iter().zip(actual.tails()).enumerate() {
                compare::instance(expected, actual, result);
                replay[index + 1].compare(&draws[index + 1], result);
                result.count("MAP-166 glow tail placements", 1);
            }
            if visible {
                let expected = expected.tails.each_ref().map(|frame| (tail, frame));
                compare::primitives(&expected, tails, &shapes, tick, result);
            }
        }
        primitives.clear();
    }
    result.count("MAP-166 glows", 1);
    result.count("MAP-166 glow frames", FRAMES);
    Ok(())
}
