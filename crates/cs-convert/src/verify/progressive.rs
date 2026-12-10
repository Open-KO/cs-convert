use cs_formats::mesh::{MeshAsset, PrimitiveData, Target};
use ko_formats::{coordinates, meshes::n3pmesh::ProgressiveMesh};

use ko_eval::progressive as reference;

fn with_reference<R>(source: &ProgressiveMesh, run: impl FnOnce(&reference::Mesh<'_>) -> R) -> R {
    let records: Vec<_> = source
        .records
        .iter()
        .map(|record| reference::Record {
            indices_delta: record.indices_delta,
            vertices_delta: record.vertices_delta,
            positions_start: record.positions_start,
            positions_count: record.positions_count,
            collapse_target: record.collapse_target,
            must_continue: record.must_continue,
        })
        .collect();
    let lod: Vec<_> = source
        .lod
        .iter()
        .map(|entry| reference::LodEntry {
            distance: entry.distance_value,
            vertices: entry.vertex_count,
        })
        .collect();
    run(&reference::Mesh {
        min_vertices: source.min_vertices,
        min_indices: source.min_indices,
        indices: &source.indices,
        positions: &source.index_positions,
        records: &records,
        lod: &lod,
    })
}

pub fn primitive(asset: &MeshAsset) -> &PrimitiveData {
    &asset.meshes()[0].primitives[0]
}

pub fn compare(source: &ProgressiveMesh, asset: &MeshAsset) -> Result<(), &'static str> {
    let [mesh] = asset.meshes() else {
        return Err("MAP-100 expected one mesh");
    };
    let [output] = mesh.primitives.as_slice() else {
        return Err("MAP-100 expected one primitive");
    };
    let progressive = output
        .progressive
        .as_ref()
        .ok_or("missing progressive extension")?;
    if !output.positions.iter().copied().eq(source
        .vertices
        .iter()
        .map(|v| coordinates::model_point(v.position)))
    {
        return Err("mirrored positions or activation order differ");
    }
    if !progressive
        .indices()
        .iter()
        .copied()
        .eq(triangles(&source.indices))
    {
        return Err("lowest-state index array differs");
    }
    if !progressive
        .lod()
        .iter()
        .map(|e| (e.distance_value.to_bits(), e.vertex_count))
        .eq(source
            .lod
            .iter()
            .map(|e| (e.distance_value.to_bits(), e.vertex_count)))
    {
        return Err("LOD table differs");
    }

    if progressive.steps().len() != source.records.len()
        || progressive
            .steps()
            .iter()
            .zip(&source.records)
            .any(|(step, record)| {
                step.indices_added as usize != record.indices_delta
                    || step.vertices_added as usize != record.vertices_delta
                    || step.positions_start as usize != record.positions_start
                    || step.positions_count as usize != record.positions_count
                    || step.collapse_target != u32::from(record.collapse_target)
                    || step.must_continue != record.must_continue
            })
    {
        return Err("progressive records differ");
    }
    if !progressive
        .positions()
        .iter()
        .map(|&position| position as usize)
        .eq(source.index_positions.iter().map(|&position| {
            let triangle = position / 3;
            3 * triangle + [0, 2, 1][position % 3]
        }))
    {
        return Err("progressive rewrite positions differ after the winding swap");
    }

    let min = source.min_vertices as i64;
    let max = source.vertices.len() as i64;
    let sample = min + (max - min) / 3;
    let targets = [
        min,
        sample,
        max + 1,
        sample,
        min - 1,
        max,
        max - 1,
        min,
        min + 1,
        sample,
    ];
    with_reference(source, |mesh| {
        let mut stock = reference::State::lowest(mesh)?;
        let mut cs = progressive.lowest();
        for target in targets {
            stock.go_to(target)?;
            cs.go_to(progressive, target);
            if stock.vertex_count() != cs.vertex_count() as usize {
                return Err("target-count stepping activated a different number of vertices");
            }
            if !cs
                .active_indices()
                .iter()
                .copied()
                .eq(triangles(stock.active_indices()))
            {
                return Err("target-count stepping produced different active triangles");
            }
            if cs.draws_opaque(3) != (stock.active_indices().len() > 3) {
                return Err("opaque draw threshold differs");
            }
        }
        Ok(())
    })
}

pub fn compare_distances(
    source: &ProgressiveMesh,
    asset: &MeshAsset,
    distances: impl IntoIterator<Item = f32>,
) -> Result<(), &'static str> {
    let progressive = asset
        .meshes()
        .first()
        .and_then(|mesh| mesh.primitives.first())
        .and_then(|primitive| primitive.progressive.as_ref())
        .ok_or("missing progressive extension")?;
    with_reference(source, |mesh| {
        for distance in distances {
            let engine_target = progressive.target(distance);
            let target = match engine_target {
                Target::Everything => reference::DistanceTarget::Everything,
                Target::Count(count) => reference::DistanceTarget::Count(count),
                Target::Unchanged => reference::DistanceTarget::Unchanged,
            };
            if target != mesh.distance_target(distance) {
                return Err("distance rules selected different vertex targets");
            }

            let mut stock = reference::State::lowest(mesh)?;
            let mut cs = progressive.lowest();
            stock.set_distance(distance)?;
            cs.apply(progressive, engine_target);
            if stock.vertex_count() != cs.vertex_count() as usize {
                return Err("distance stepping activated a different number of vertices");
            }
            if !cs
                .active_indices()
                .iter()
                .copied()
                .eq(triangles(stock.active_indices()))
            {
                return Err("distance stepping produced different active triangles");
            }
        }
        Ok(())
    })
}

fn triangles(indices: &[u16]) -> impl Iterator<Item = u32> {
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .copied()
        .flat_map(coordinates::triangle)
        .map(u32::from)
}

#[cfg(test)]
mod tests {
    use cs_formats::mesh::{Material, MeshAsset};
    use ko_formats::meshes::n3pmesh::ProgressiveMesh;

    use super::{compare, compare_distances};

    /// A stock progressive mesh (51a §3): seven vertices, twelve indices, three collapse records and two distance
    /// entries.
    fn progressive() -> Vec<u8> {
        let ints =
            |bytes: &mut Vec<u8>, values: &[i32]| bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        let floats =
            |bytes: &mut Vec<u8>, values: &[f32]| bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        let mut bytes = Vec::new();
        ints(&mut bytes, &[9]);
        bytes.extend(b"synthetic");
        ints(&mut bytes, &[3, 3, 7, 12, 3, 3]);
        for n in 0..7 {
            let normal = if n == 1 { [0.0; 3] } else { [0.0, 0.0, 0.25] };
            floats(&mut bytes, &[n as f32, 2.0, 3.0]);
            floats(&mut bytes, &normal);
            floats(&mut bytes, &[0.25, 0.75]);
        }
        bytes.extend(
            [0u16, 1, 2, 0, 2, 1, 0, 2, 1, 0, 1, 2]
                .into_iter()
                .flat_map(u16::to_le_bytes),
        );
        for (fields, must_continue) in [([3, 1, 1, -4, 2], 0), ([3, 1, 2, 1, 1], 73), ([3, 1, 1, 2, 1], 0)] {
            ints(&mut bytes, &fields);
            bytes.extend([must_continue, 27, 88, 255]);
        }
        ints(&mut bytes, &[4, 8, 10, 2]);
        floats(&mut bytes, &[1.0]);
        ints(&mut bytes, &[7]);
        floats(&mut bytes, &[5.0]);
        ints(&mut bytes, &[3]);
        bytes
    }

    /// MAP-100: at every target count and at distances inside and between the LOD intervals, the triangles the
    /// engine's stepping draws from the converted mesh equal the reference evaluator's on the stock mesh (after
    /// MAP-010 and MAP-012); a stock mesh with a moved vertex fails. The stock reader and the
    /// converter's mesh writer.
    #[test]
    fn map_100_progressive_mesh_stepping_matches_the_reference() {
        let source = ProgressiveMesh::from_slice(&progressive()).unwrap();
        let asset =
            MeshAsset::from_slice(&crate::mesh::write_progressive(&source, &Material::default()).unwrap())
                .unwrap();
        compare(&source, &asset).unwrap();
        compare_distances(&source, &asset, [0.0, 1.0, 1.5, 3.0, 5.0, 6.0]).unwrap();
        let mut other = ProgressiveMesh::from_slice(&progressive()).unwrap();
        other.vertices[0].position[0] += 1.0;
        assert_eq!(
            compare(&other, &asset),
            Err("mirrored positions or activation order differ")
        );
    }
}
