use std::collections::BTreeMap;

use cs_formats::character::{
    ClipTable, Skeleton, Timeline, clips,
    descriptor::{CharacterSet, Layers, parse},
    part::{self, PartData, PartPrimitive},
    skeleton::{mat4_inverse, transform_point},
};
use cs_world::animation::{Animation, Playback, SpeedLimits};
use ko_eval::{joints::bind_matrices, skinning};
use ko_formats::{
    characters::{
        n3chr::Character,
        n3cpart::Part,
        n3cskin::{Skin, SkinSet, SkinVertex},
    },
    coordinates,
    n3anim::AnimationTable,
    n3joint::{Layout, Skeleton as StockSkeleton},
};

use crate::{
    animation::map_clips,
    asset::Target,
    index::{ClientIndex, extension},
    skeleton::reference_joints,
    skin::STOCK_DRAW_FACE_LIMIT,
};

use super::{
    Check, Counts, Package,
    joints::{self, Reference, TOLERANCE},
    target_id,
};

pub(super) const UNEXPLAINED_VERTICES: &str = "unexplained skinned vertex mismatches";

pub(super) fn check_skeleton(
    index: &ClientIndex,
    package: &Package,
    key: &str,
    counts: &mut Counts,
) -> Check {
    let stock = stock_skeleton(index, key)?;
    if stock.layout == Layout::Legacy {
        absent(package, Target::Skeleton, key)?;
        absent(package, Target::Timeline, key)?;
        *counts
            .entry("MAP-102 legacy skeletons unavailable on stock load")
            .or_default() += 1;
        return Ok(());
    }
    let (skeleton, timeline) = read_rig(package, key, &stock)?;
    let end = timeline.length_frames();
    joints::compare_joint_matrices(&stock, &skeleton, &timeline, vec![0.0, end / 2.0, end], counts)?;
    *counts.entry("MAP-102 standalone skeletons").or_default() += 1;
    joints::check_box(&stock, &skeleton)?;
    *counts.entry("MAP-236 character boxes").or_default() += 1;
    Ok(())
}

pub(super) fn check_part(
    index: &ClientIndex,
    package: &Package,
    key: &str,
    kind: &str,
    counts: &mut Counts,
) -> Check {
    let asset = read_part(package, key)?;
    let skins = read_skins(index, key, kind == "n3cpart")?;
    skin_lods(&asset, &skins, kind == "n3cpart")?;
    *counts
        .entry("MAP-102 standalone parts and collision skins")
        .or_default() += 1;
    Ok(())
}

pub(super) fn check_character(
    index: &ClientIndex,
    package: &Package,
    key: &str,
    counts: &mut Counts,
) -> Check {
    let stock = Character::read(
        index
            .open(key)
            .map_err(|_| "MAP-102 stock character unreadable")?,
    )
    .map_err(|_| "MAP-102 stock character invalid")?;
    let rig = stock_key(index, &stock.skeleton, "n3joint")
        .map(|key| Ok::<_, &'static str>((key, stock_skeleton(index, key)?)))
        .transpose()?;
    let Some((rig_key, rig)) = rig.filter(|(_, rig)| rig.layout == Layout::Current) else {
        absent(package, Target::Character, key)?;
        *counts
            .entry("MAP-102 characters without an available stock skeleton")
            .or_default() += 1;
        return Ok(());
    };
    let actual = parse(&package.read_target(Target::Character, key)?)
        .map_err(|_| "MAP-102 converted character invalid")?;
    if actual.skeleton != target_id(Target::Skeleton, rig_key)?.as_str()
        || actual.timeline != target_id(Target::Timeline, rig_key)?.as_str()
    {
        return Err("MAP-102 character rig links differ");
    }

    let Some(animation_key) = stock_key(index, &stock.animation, "n3anim") else {
        // MAP-068 (Q-1561): no `.n3anim`: an empty clip table, a rigid character (ENT-056).
        let id = actual
            .clips
            .parse()
            .map_err(|_| "MAP-068 rigid character clip table ID invalid")?;
        let table =
            clips::parse(&package.read(&id)?).map_err(|_| "MAP-068 rigid character clip table invalid")?;
        if !table.clips().is_empty() {
            return Err("MAP-068 rigid character clip table not empty");
        }
        *counts
            .entry("MAP-102 characters without an available stock animation table")
            .or_default() += 1;
        return Ok(());
    };
    if actual.clips != target_id(Target::Clips, animation_key)?.as_str() {
        return Err("MAP-102 character clip table link differs");
    }
    let stock_table = AnimationTable::read(
        index
            .open(animation_key)
            .map_err(|_| "MAP-102 stock animation unreadable")?,
    )
    .map_err(|_| "MAP-102 stock animation invalid")?;
    let table = clips::parse(&package.read_target(Target::Clips, animation_key)?)
        .map_err(|_| "MAP-102 converted clip table invalid")?;
    if table != map_clips(&stock_table).map_err(|_| "MAP-102 stock clips cannot be mapped")? {
        return Err("MAP-102 converted clip table differs");
    }
    *counts
        .entry("MAP-102 characters with a stock animation table")
        .or_default() += 1;
    if table.clips().is_empty() {
        *counts
            .entry("MAP-102 characters with an empty stock animation table")
            .or_default() += 1;
        return Ok(());
    }

    let (skeleton, timeline) = read_rig(package, rig_key, &rig)?;
    let expected_parts = stock
        .parts
        .iter()
        .enumerate()
        .filter_map(|(i, source)| Some((format!("part_{i:02}"), stock_key(index, source, "n3cpart")?)))
        .collect::<BTreeMap<_, _>>();
    let collision = stock_key(index, &stock.collision_skin, "n3cskin");
    if actual.parts.len() != expected_parts.len()
        || actual.collision.as_deref()
            != collision
                .map(|key| target_id(Target::Part, key).map(|id| id.to_string()))
                .transpose()?
                .as_deref()
    {
        return Err("MAP-102 character part or collision links differ");
    }
    let mut parts = Vec::new();
    for (slot, source) in &expected_parts {
        if actual.parts.get(slot).map(String::as_str) != Some(target_id(Target::Part, source)?.as_str()) {
            return Err("MAP-102 character part link differs");
        }
        parts.push((
            slot.as_str(),
            read_part(package, source)?,
            read_skins(index, source, true)?,
        ));
    }
    if let Some(source) = collision {
        parts.push((
            "collision",
            read_part(package, source)?,
            read_skins(index, source, false)?,
        ));
    }
    let mut set = CharacterSet::new(&actual, &skeleton);
    let mut lods = Vec::new();
    for (slot, part, skins) in &parts {
        set = set.with_part(slot, part);
        lods.extend(skin_lods(part, skins, *slot != "collision")?);
    }
    if !set.check().is_ok() {
        return Err("MAP-102 character part joint references differ");
    }
    let mut frames: Vec<_> = stock_table
        .clips
        .iter()
        .flat_map(|clip| [clip.start, clip.start.midpoint(clip.end), clip.end])
        .collect();
    frames.sort_by(f32::total_cmp);
    *counts.entry("MAP-102 clips sampled").or_default() += table.clips().len();
    *counts.entry("MAP-102 clip frame samples").or_default() += frames.len();
    *counts.entry("MAP-102 skinned LOD instances").or_default() += lods.len();
    compare_samples(&rig, &skeleton, &timeline, &table, &frames, &lods, counts)
}

fn absent(package: &Package, target: Target, key: &str) -> Check {
    let id = target_id(target, key)?;
    match std::fs::symlink_metadata(package.0.join(id.as_str())) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err("MAP-102 unexpected or unreadable asset for unavailable source"),
    }
}

fn stock_key<'a>(index: &'a ClientIndex, source: &str, suffix: &str) -> Option<&'a str> {
    let key = index.lookup(source)?.key();
    (extension(key) == Some(suffix)).then_some(key)
}

fn stock_skeleton(index: &ClientIndex, key: &str) -> Result<StockSkeleton, &'static str> {
    StockSkeleton::read(index.open(key).map_err(|_| "MAP-102 stock skeleton unreadable")?)
        .map_err(|_| "MAP-102 stock skeleton invalid")
}

fn read_rig(
    package: &Package,
    key: &str,
    stock: &StockSkeleton,
) -> Result<(Skeleton, Timeline), &'static str> {
    let skeleton = Skeleton::from_slice(&package.read_target(Target::Skeleton, key)?)
        .map_err(|_| "MAP-102 converted skeleton invalid")?;
    let timeline = Timeline::from_slice(&package.read_target(Target::Timeline, key)?)
        .map_err(|_| "MAP-102 converted timeline invalid")?;
    timeline
        .check_skeleton(&skeleton)
        .map_err(|_| "MAP-102 timeline topology differs")?;
    joints::check_bind(stock, &skeleton)?;
    Ok((skeleton, timeline))
}

fn read_part(package: &Package, key: &str) -> Result<PartData, &'static str> {
    part::read(&package.read_target(Target::Part, key)?).map_err(|_| "MAP-102 converted part invalid")
}

fn read_skins(index: &ClientIndex, key: &str, visible: bool) -> Result<Vec<Skin>, &'static str> {
    let file = index.open(key).map_err(|_| "MAP-102 stock part unreadable")?;
    if !visible {
        return Ok(vec![
            Skin::read(file).map_err(|_| "MAP-102 stock collision skin invalid")?,
        ]);
    }
    let part = Part::read(file).map_err(|_| "MAP-102 stock part invalid")?;
    let Some(key) = stock_key(index, &part.skins, "n3cskins") else {
        return Ok(Vec::new());
    };
    let skin = index.open(key).map_err(|_| "MAP-102 stock skin set unreadable")?;
    Ok(SkinSet::read(skin)
        .map_err(|_| "MAP-102 stock skin set invalid")?
        .lods
        .into())
}

struct Lod<'a> {
    engine: &'a PartPrimitive,
    stock: Vec<&'a SkinVertex>,
}

fn skin_lods<'a>(part: &'a PartData, skins: &'a [Skin], visible: bool) -> Result<Vec<Lod<'a>>, &'static str> {
    let mut lods = Vec::new();
    for (i, mesh) in part.lods.iter().enumerate() {
        let skin = skins
            .get(i)
            .filter(|skin| !skin.vertices.is_empty() && (!visible || skin.counts[0] < STOCK_DRAW_FACE_LIMIT));
        match (mesh.as_deref(), skin) {
            (None, None) => {}
            (Some([primitive]), Some(skin)) => lods.push(match_vertices(primitive, skin)?),
            _ => return Err("MAP-102 part LOD coverage differs"),
        }
    }
    Ok(lods)
}

fn match_vertices<'a>(engine: &'a PartPrimitive, skin: &'a Skin) -> Result<Lod<'a>, &'static str> {
    let indices = engine.indices.to_u32();
    if indices.len() != skin.position_indices.len() {
        return Err("MAP-102 part triangle count differs");
    }
    let mut sources = vec![None; engine.positions.len()];
    for (corner, &position) in skin.position_indices.iter().enumerate() {
        let mirrored = (corner / 3) * 3 + [0, 2, 1][corner % 3];
        let index = *indices
            .get(mirrored)
            .ok_or("MAP-102 invalid converted triangle index")? as usize;
        let source = sources
            .get_mut(index)
            .ok_or("MAP-102 part position index out of bounds")?;
        let pair = (position, skin.uv_indices.get(corner).copied());
        if source.replace(pair).is_some_and(|previous| previous != pair) {
            return Err("MAP-102 part vertex combines different stock corners");
        }
    }
    let mut vertices = Vec::with_capacity(sources.len());
    for (i, source) in sources.into_iter().enumerate() {
        let (position, uv) = source.ok_or("MAP-102 unreferenced converted part vertex")?;
        let vertex = skin
            .vertices
            .get(usize::from(position))
            .ok_or("MAP-102 stock vertex out of bounds")?;
        let stock_influences = influences(vertex).filter(|&(_, weight)| weight != 0.0);
        let position = if vertex.influences.is_empty() {
            vertex.position
        } else if stock_influences.clone().next().is_none() {
            [0.0; 3]
        } else {
            vertex.bind_position
        };
        let uv = uv.map_or([0.0; 2], |uv| coordinates::uv(skin.uvs[usize::from(uv)]));
        if engine.positions[i] != coordinates::model_point(position)
            || engine.uv0.as_ref().and_then(|values| values.get(i)) != Some(&uv)
            || !engine.influences(i).eq(stock_influences)
        {
            return Err("MAP-102 part positions, UVs or stored influences differ");
        }
        vertices.push(vertex);
    }
    Ok(Lod {
        engine,
        stock: vertices,
    })
}

fn influences(vertex: &SkinVertex) -> impl Iterator<Item = (u16, f32)> + Clone + '_ {
    vertex
        .influences
        .iter()
        .map(|influence| (influence.joint, influence.weight))
}

fn compare_samples(
    stock: &StockSkeleton,
    skeleton: &Skeleton,
    timeline: &Timeline,
    table: &ClipTable,
    frames: &[f32],
    lods: &[Lod<'_>],
    counts: &mut Counts,
) -> Check {
    let joints = reference_joints(stock);
    let mut reference = Reference::new(stock, &joints)?;
    reference.check_timeline(timeline)?;
    let inverse_binds = bind_matrices(&joints)
        .ok_or("MAP-102 invalid stock binds")?
        .into_iter()
        .map(|bind| {
            mat4_inverse(
                bind.as_flattened()
                    .try_into()
                    .map_err(|_| "MAP-102 invalid stock bind")?,
            )
            .map(|inverse| std::array::from_fn(|i| std::array::from_fn(|j| inverse[4 * i + j])))
            .ok_or("MAP-102 stock bind singular")
        })
        .collect::<Result<Vec<_>, _>>()?;

    // PoseAt samples every joint directly. The default layers leave controller
    // blends and split ranges out of this numeric check.
    let mut engine = Animation::new(
        skeleton,
        timeline,
        table,
        0,
        &Layers::default(),
        SpeedLimits::default(),
    )
    .map_err(|_| "MAP-102 engine animator rejected rig")?;
    let mut joints_match = true;
    let mut matched = 0;
    let mut explained = 0;
    let mut unexplained = 0;
    for &frame in frames {
        engine
            .advance(Playback::PoseAt(frame))
            .map_err(|_| "MAP-102 engine rejected sample frame")?;
        let pose = engine.pose();
        let expected = reference.sample(frame)?;
        joints_match &= expected.compare_joints(
            pose.joint_matrices().iter().map(|matrix| matrix.to_cols_array()),
            counts,
        );
        let palette: Vec<_> = pose
            .skin_matrices()
            .iter()
            .map(|matrix| matrix.to_cols_array())
            .collect();
        let stock_palette: Vec<_> = inverse_binds
            .iter()
            .zip(&expected.stock)
            .map(|(inverse, pose)| skinning::multiply(inverse, pose))
            .collect();

        for lod in lods {
            for (i, vertex) in lod.stock.iter().enumerate() {
                let stock = skinning::skin_position_in_palette(
                    vertex.position,
                    vertex.bind_position,
                    influences(vertex),
                    &stock_palette,
                )
                .ok_or("MAP-102 invalid stock vertex joint")?;
                let actual = engine_vertex(lod.engine, i, &palette)?;
                if positions_match(actual, coordinates::model_point(stock)) {
                    matched += 1;
                } else if lod
                    .engine
                    .influences(i)
                    .any(|(joint, _)| expected.affected[usize::from(joint)])
                    && positions_match(actual, engine_vertex(lod.engine, i, &expected.corrected_skin)?)
                {
                    explained += 1;
                } else {
                    unexplained += 1;
                }
            }
        }
    }
    *counts.entry("skinned vertices within tolerance").or_default() += matched;
    *counts
        .entry("skinned vertices explained by MAP-090 to MAP-092")
        .or_default() += explained;
    *counts.entry(UNEXPLAINED_VERTICES).or_default() += unexplained;
    if joints_match && unexplained == 0 {
        Ok(())
    } else {
        Err("MAP-102 animated joint matrices or skinned vertices differ")
    }
}

// cs-world supplies the CPU palette; cs-formats supplies the ordered nonzero
// influences and point transform. CHR-021 keeps POSITION when the sum is zero.
fn engine_vertex(part: &PartPrimitive, i: usize, palette: &[[f32; 16]]) -> Result<[f32; 3], &'static str> {
    let position = part.positions[i];
    let mut skinned = [0.0; 3];
    let mut sum = 0.0;
    for (joint, weight) in part.influences(i) {
        let matrix = palette
            .get(usize::from(joint))
            .ok_or("MAP-102 invalid converted vertex joint")?;
        for (result, component) in skinned.iter_mut().zip(transform_point(matrix, position)) {
            *result += weight * component;
        }
        sum += weight;
    }
    Ok(if sum == 0.0 { position } else { skinned })
}

fn positions_match(actual: [f32; 3], expected: [f32; 3]) -> bool {
    actual
        .into_iter()
        .zip(expected)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f32>()
        <= TOLERANCE * TOLERANCE
}
