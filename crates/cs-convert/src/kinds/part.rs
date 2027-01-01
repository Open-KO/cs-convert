//! MAP-064 character parts and their classic materials.

use crate::index::DataFile;

use cs_formats::mesh::Material;
use ko_formats::{
    characters::{n3cpart::Part, n3cskin::SkinSet},
    meshes::material::Material as StockMaterial,
};
use serde_json::{Value, json};

use crate::{
    index::ClientIndex,
    mesh::{MaterialOwner, map_material},
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
    skin::write_part,
    texture::referenced_asset_id,
};

pub struct PartFormat;

impl Format for PartFormat {
    type Data = Part;
    const KIND: &'static str = "n3cpart";
    const EXTENSIONS: &'static [&'static str] = &["n3cpart"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Part>> {
        let data = Part::read(file)?;
        let references = std::iter::once(&data.texture)
            .chain(&data.alternate_texture)
            .chain(std::iter::once(&data.skins))
            .filter(|path| !path.is_empty())
            .cloned()
            .collect();
        Ok(Parsed {
            data,
            references,
            known_defects: Vec::new(),
        })
    }

    fn convert(&self, source: &str, data: &Part, context: &ConversionContext<'_>) -> FormatResult<Converted> {
        let texture = data.alternate_texture.as_deref().unwrap_or(&data.texture);
        let material = character_material(&data.material, texture, context)?;
        let lods = context
            .reference::<SkinSet>(&data.skins)
            .map_or(&[][..], |set| &set.lods);
        // A stock part whose skin set is missing draws nothing at every LOD.
        write_part(source, material, lods, true)
    }

    fn inspect(&self, data: &Part) -> FormatResult<Value> {
        Ok(json!({
            "name": data.name,
            "flags": data.flags,
            "material": inspect_material(&data.material),
            "texture": data.texture,
            "alternate_texture": data.alternate_texture,
            "skins": data.skins,
        }))
    }
}

pub(super) fn character_material(
    stock: &StockMaterial,
    texture: &str,
    context: &ConversionContext<'_>,
) -> FormatResult<Material> {
    // A mapped texture ID already has the target extension, so the material
    // mapper keeps it, including escapes and collision disambiguation.
    let texture = referenced_asset_id(context, texture, None)?;
    map_material(
        stock,
        MaterialOwner::CharacterPartOrPlug,
        &[texture.as_ref().map(|id| id.as_str())],
        0.0,
    )
}

pub(super) fn inspect_material(data: &StockMaterial) -> Value {
    json!({
        "diffuse": data.diffuse,
        "ambient": data.ambient,
        "specular": data.specular,
        "emissive": data.emissive,
        "specular_power": data.specular_power,
        "colour_op": data.colour_op,
        "colour_arg1": data.colour_arg1,
        "colour_arg2": data.colour_arg2,
        "render_flags": data.render_flags,
        "source_blend": data.source_blend,
        "dest_blend": data.dest_blend,
    })
}

#[cfg(test)]
mod tests {
    use cs_formats::{
        character::part,
        mesh::{MeshAsset, TextureSource},
    };

    use crate::test_support::{Client, all, character_fixture as fixture, convert_with};

    /// MAP-064 (Q-2633): a vertex of 68 influences, one of 0.99 and 67 of 0.00015, keeps the 64 strongest (of equal
    /// ones the earlier) in stored order, scaled to the stored sum, and the report names the part. A vertex within
    /// the limit keeps its own.
    #[test]
    fn map_064_q_2633_a_vertex_over_the_influence_limit_keeps_the_strongest_64() {
        // The first LOD's vertex 0: bind position (4, 5, 6), then its count, two unused words, joints and weights.
        let mut skins = fixture::skins();
        let bind: Vec<u8> = [4.0_f32, 5.0, 6.0]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let at = skins.windows(12).position(|window| window == bind).unwrap() + 12;
        let mut weights = vec![0.99_f32];
        weights.extend([0.000_15_f32; 67]);
        let mut block = Vec::new();
        block.extend(68_i32.to_le_bytes());
        block.extend([15_i32, 16].into_iter().flat_map(i32::to_le_bytes));
        block.extend((0..68).flat_map(|index: i32| (index % 3).to_le_bytes()));
        block.extend(weights.iter().flat_map(|weight| weight.to_le_bytes()));
        skins.splice(at..at + 4 * 8 + 4 * 5, block);
        let client = Client::new();
        client
            .file("Demo/Body.N3CPart", fixture::part())
            .file("Demo/Body.N3CSkins", skins)
            .file("Demo/Base.DXT", fixture::dxt())
            .file("Demo/Alternate.DXT", fixture::dxt());
        let (package, report) = convert_with(&client, all());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let body = part::read(
            &package
                .asset(&"demo/body.part.glb".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let primitive = &body.lods[0].as_ref().unwrap()[0];
        assert_eq!(primitive.joints.len(), 16);
        let kept: Vec<f32> = primitive.weights.iter().flat_map(|set| set[0]).collect();
        let joints: Vec<u16> = primitive.joints.iter().flat_map(|set| set[0]).collect();
        // The first 64 stored, the last four of the equal weights left out.
        assert_eq!(
            joints,
            (0..64).map(|index| (index % 3) as u16).collect::<Vec<_>>()
        );
        let scale = (0.99_f64 + 67.0 * 0.000_15) / (0.99 + 63.0 * 0.000_15);
        assert!((f64::from(kept[0]) - 0.99 * scale).abs() < 1e-6, "{kept:?}");
        let sum: f64 = kept.iter().copied().map(f64::from).sum();
        assert!((sum - (0.99 + 67.0 * 0.000_15)).abs() < 1e-5, "{sum}");
        // The last LOD is the fixture's own: within the limit, its weights as stored.
        let last = &body.lods[3].as_ref().unwrap()[0];
        assert_eq!(last.weights[0][0], [0.28, 0.25, 0.0, 0.07]);
        let deviation = report
            .deviations
            .iter()
            .find(|deviation| deviation.requirement == "MAP-064")
            .unwrap();
        assert!(
            deviation.reason.contains("keep the 64 strongest"),
            "{}",
            deviation.reason
        );
        assert_eq!(deviation.files.iter().collect::<Vec<_>>(), ["demo/body.n3cpart"]);
    }

    /// MAP-064: a `.n3cpart` with its `.n3cskins` → a part with `lod0` to `lod3`: corners expanded to unique
    /// vertices, bind positions for vertices with influences, stored triangle order (mirrored winding), each skin's
    /// V (at most 3F) in `shadow_corners`, MAP-030 normals, stored influences and weights, `static_normals`, and the
    /// alternate texture when the part flags are exactly 1. MAP-065: a `.n3cskin` → a single-LOD collision part.
    #[test]
    fn map_064_065_parts_and_collision_parts() {
        let client = Client::new();
        client
            .file("Demo/Body.N3CPart", fixture::part())
            .file("Demo/Body.N3CSkins", fixture::skins())
            .file("Demo/Hull.N3CSkin", fixture::skin(false))
            .file("Demo/Base.DXT", fixture::dxt())
            .file("Demo/Alternate.DXT", fixture::dxt());
        let (package, report) = convert_with(&client, all());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let read = |id: &str| part::read(&package.asset(&id.parse().unwrap()).unwrap().bytes).unwrap();

        let body = read("demo/body.part.glb");
        assert!(body.static_normals);
        assert_eq!(
            body.lods.each_ref().map(Option::is_some),
            [true, false, false, true]
        );
        // Two triangles over three vertices: V = 3 ≤ 3F = 6, at LOD 0 and LOD 3.
        assert_eq!(body.shadow_corners, Some([3, 0, 0, 3]));
        let material = &body.materials[0];
        assert_eq!(
            material.texture,
            TextureSource::Single("demo/alternate.ktx2".into())
        );
        let primitive = &body.lods[0].as_ref().unwrap()[0];
        // Corners (0, uv 0) (1, uv 1) (2, uv 2) (2, uv 2) (1, uv 1) (0, uv 3): four unique vertices.
        assert_eq!(primitive.positions.len(), 4);
        assert_eq!(primitive.indices.to_u32(), [0, 2, 1, 2, 3, 1]);
        // Vertex 0 has influences: its bind position (4, 5, 6); vertex 1 has none: its mesh position (1, 3, 7).
        assert_eq!(primitive.positions[0], [-4.0, 5.0, 6.0]);
        assert_eq!(primitive.positions[1], [-1.0, 3.0, 7.0]);
        assert_eq!(primitive.normals.as_ref().unwrap()[0], [0.0, 0.0, 1.0]);
        assert_eq!(primitive.normal_scales.as_ref().unwrap(), &[2.0, 0.0, 1.0, 2.0]);
        assert_eq!(primitive.uv0.as_ref().unwrap()[3], [1.5, 0.5]);
        assert_eq!(primitive.joints[0][0], [1, 2, 1, 2]);
        assert_eq!(primitive.weights[0][0], [0.28, 0.25, 0.0, 0.07]);
        assert_eq!(primitive.joints[1][0], [0; 4]);
        assert_eq!(primitive.weights[1][0], [0.2, 0.0, 0.0, 0.0]);

        let hull = read("demo/hull.part.glb");
        assert!(hull.static_normals);
        assert_eq!(
            hull.lods.each_ref().map(Option::is_some),
            [true, false, false, false]
        );
        assert_eq!(
            hull.lods[0].as_ref().unwrap()[0].uv0.as_ref().unwrap(),
            &[[0.0; 2]; 3]
        );
        assert_eq!(hull.shadow_corners, None);
        assert!(
            MeshAsset::from_slice(
                &package
                    .asset(&"demo/hull.part.glb".parse().unwrap())
                    .unwrap()
                    .bytes
            )
            .is_ok()
        );
    }
}
