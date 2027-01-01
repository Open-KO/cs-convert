//! MAP-066 rigid attachments and MAP-067 cloak grids.

use crate::index::DataFile;

use cs_formats::{
    character::{
        cloak::Cloak,
        plug::{self, JointRef, Plug, Trail},
    },
    mesh::Material,
};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::{
    characters::n3cplug::Plug as StockPlug,
    coordinates,
    meshes::{n3mesh::PlainMesh, n3pmesh::ProgressiveMesh},
};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    index::ClientIndex,
    mesh::write_progressive,
    part::{character_material, inspect_material},
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
};

pub struct PlugFormat;

impl Format for PlugFormat {
    type Data = StockPlug;
    const KIND: &'static str = "n3cplug";
    const EXTENSIONS: &'static [&'static str] = &["n3cplug"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<StockPlug>> {
        let data = StockPlug::read(file)?;
        let references = [&data.mesh, &data.texture]
            .into_iter()
            .filter(|path| !path.is_empty())
            .cloned()
            .collect();
        let mut known_defects = Vec::new();
        if let Some(mesh) = &data.effect_mesh
            && mesh.negative_positions_starts != 0
        {
            known_defects.push(format!(
                "{} negative embedded progressive positions_start fields set to zero as on stock load",
                mesh.negative_positions_starts,
            ));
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
        data: &StockPlug,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let Some(mesh) = mesh_source(data, context) else {
            return Ok(Converted::default());
        };
        let mut plug = Plug::new(
            Target::Mesh.asset_id(mesh)?.to_string(),
            JointRef::Index(u32::from(u16::try_from(data.joint)?)),
        );
        plug.offset = coordinates::model_point(data.offset);
        plug.rotation = rotation(data.orientation)?;
        plug.scale = data.scale;
        plug.material = character_material(&data.material, &data.texture, context)?;
        if let (Some(steps), Some(trail)) = (data.trail_steps, &data.trail) {
            let [a, r, g, b] = trail.argb.to_be_bytes();
            plug.trail = Some(Trail {
                steps: u32::try_from(steps)?,
                point_a: trail.point_a,
                point_b: trail.point_b,
                colour: [r, g, b, a],
            });
        }

        let mut converted = Converted::default();
        let plug_id = Target::Plug.asset_id(source)?;
        if let Some(grid) = context.reference::<PlainMesh>(mesh) {
            if !valid_cloak_grid(grid) {
                return Ok(converted);
            }
            plug.mesh = None;
            plug.cloak = Some(cloak(
                &Target::Mesh.asset_id(mesh)?,
                uses_cloth(&plug_id),
                CloakShape::of(grid).ok_or("cloak grid shape")?,
            )?);
        }

        if let Some(mesh) = &data.effect_mesh {
            let id: AssetId =
                format!("{}.effect.glb", plug_id.as_str().trim_end_matches(".csplug")).parse()?;
            plug.effect_mesh = Some(id.to_string());
            converted.assets.push(Asset {
                id,
                kind: AssetKind::Mesh,
                role: Role::Client,
                bytes: write_progressive(mesh, &Material::default())?,
            });
        }
        converted.assets.push(Asset {
            id: plug_id,
            kind: AssetKind::Plug,
            role: Role::Client,
            bytes: plug.to_toml().into_bytes(),
        });
        Ok(converted)
    }

    fn conversion_warnings(&self, _: &str, data: &StockPlug, context: &ConversionContext<'_>) -> Vec<String> {
        if context
            .reference::<PlainMesh>(&data.mesh)
            .is_some_and(|grid| !valid_cloak_grid(grid))
        {
            return vec![
                "cloak grid has neither the stock 45 vertices and 192 indices nor the older 49 and 216, and will not draw".into(),
            ];
        }
        Vec::new()
    }

    fn inspect(&self, data: &StockPlug) -> FormatResult<Value> {
        Ok(json!({
            "name": data.name,
            "kind": data.kind,
            "joint": data.joint,
            "offset": data.offset,
            "orientation": data.orientation,
            "scale": data.scale,
            "material": inspect_material(&data.material),
            "mesh": data.mesh,
            "texture": data.texture,
            "trail_steps": data.trail_steps,
            "trail": data.trail.as_ref().map(|trail| json!({"argb": trail.argb, "point_a": trail.point_a, "point_b": trail.point_b})),
            "effect_mesh": data.effect_mesh.as_ref().map(inspect_effect_mesh),
        }))
    }
}

pub(super) fn mesh_source<'a>(plug: &StockPlug, context: &'a ConversionContext<'_>) -> Option<&'a str> {
    let source = context.resolve(&plug.mesh)?;
    (context.reference::<ProgressiveMesh>(source).is_some()
        || context.reference::<PlainMesh>(source).is_some())
    .then_some(source)
}

/// MAP-067: the cloak grid shapes that convert: 1534's 5 × 9 (45 vertices, 192 indices) and the older 7 × 7 (49
/// vertices, 216 indices, Q-2186).
#[derive(Clone, Copy, Debug, PartialEq)]
enum CloakShape {
    Stock,
    Older,
}

impl CloakShape {
    fn of(grid: &PlainMesh) -> Option<Self> {
        [Self::Stock, Self::Older].into_iter().find(|shape| {
            let (columns, rows) = shape.size();
            grid.vertices.len() == (columns * rows) as usize
                && grid.indices.len() == ((columns - 1) * (rows - 1) * 6) as usize
        })
    }

    fn size(self) -> (u32, u32) {
        match self {
            Self::Stock => (5, 9),
            Self::Older => (7, 7),
        }
    }
}

/// MAP-067 (Q-2625): the four grid cells (column, row of the bottom-first mesh) that carry the clan symbol. The stock
/// patch is grid rows 2 to 4 from the top, so rows 4 to 6 of the bottom-first mesh; the older grid's seven rows are
/// symmetric about the patch.
fn emblem_cells(shape: CloakShape) -> [[u32; 2]; 4] {
    match shape {
        CloakShape::Stock => [[1, 4], [2, 4], [1, 5], [2, 5]],
        CloakShape::Older => [[1, 2], [2, 2], [1, 3], [2, 3]],
    }
}

fn valid_cloak_grid(grid: &PlainMesh) -> bool {
    CloakShape::of(grid).is_some()
}

/// MAP-067 (Q-2186): an older 7 × 7 cloak grid, stored row-major with its top row first, with its rows reversed into
/// CHR-040's bottom-first order and its indices following its vertices; `None` for any other mesh.
pub(crate) fn older_cloak_bottom_first(grid: &PlainMesh) -> Option<PlainMesh> {
    if CloakShape::of(grid) != Some(CloakShape::Older) {
        return None;
    }
    let (columns, rows) = CloakShape::Older.size();
    let (columns, rows) = (columns as usize, rows as usize);
    let moved = |index: usize| (rows - 1 - index / columns) * columns + index % columns;
    let mut vertices = grid.vertices.clone();
    for (index, vertex) in grid.vertices.iter().enumerate() {
        vertices[moved(index)] = *vertex;
    }
    let indices = grid
        .indices
        .iter()
        .map(|&index| u16::try_from(moved(usize::from(index))).expect("a grid index"))
        .collect();
    Some(PlainMesh { vertices, indices })
}

fn uses_cloth(plug: &AssetId) -> bool {
    // MAP-067 and 51g §2.9 use the long cloak plug for classes 8 to 12.
    plug.as_str()
        .strip_prefix("item/cloak_1")
        .and_then(|race| race.strip_suffix(".csplug"))
        .is_some_and(|race| race.len() == 2 && race.bytes().all(|byte| byte.is_ascii_digit()))
}

fn cloak(grid: &AssetId, cloth: bool, shape: CloakShape) -> FormatResult<Cloak> {
    // The pin exposes the cloak only through the descriptor reader. The
    // rows address the bottom-first mesh and must appear in increasing order.
    let model = if cloth { "cloth" } else { "simple" };
    let no_z_limit = f32::MAX;
    // Wind speed and z limits are expressed as acceleration, incorporating the 35×
    // wind multiplier. Z offsets and clamps are reflected to match the converted mesh.
    // Locked vertices are indexed in bottom-first mesh order.
    let cloth_params = if cloth {
        format!(
            r#"
[cloak.cloth]
cloth_lods = [0, 1]
max_dt = 0.01
damping_base = 0.5
link_k = 1050.0
gravity = [0.0, -70.0, 0.0]
locked_x = [25, 29, 30, 34, 35, 39]
stand = {{ interval = 2.0, angle = [-2.5, 2.5], speed = [10.5, 28.0], z_offset = 7.0, z_clamp = [-{no_z_limit:e}, {no_z_limit:e}], move_rate = 0.2 }}
walk = {{ interval = 3.0, angle = [-2.5, 2.5], speed = [10.5, 28.0], z_offset = 35.0, z_clamp = [-{no_z_limit:e}, {no_z_limit:e}], move_rate = 0.1 }}
run = {{ interval = 1.0, angle = [-2.5, 2.5], speed = [10.5, 28.0], z_offset = 70.0, z_clamp = [3.5, 70.0], move_rate = 0.2 }}
back = {{ interval = 3.0, angle = [-2.5, 2.5], speed = [10.5, 28.0], z_offset = 1.75, z_clamp = [-{no_z_limit:e}, {no_z_limit:e}], move_rate = 0.1 }}
"#
        )
    } else {
        String::new()
    };
    let (columns, rows) = shape.size();
    // MAP-067: 51b §9's LOD grids for the stock grid; the older grid's whole mesh at every character LOD, the v1068
    // client's only live LOD (Q-2186).
    let lod_grids = match shape {
        CloakShape::Stock => r#"[
  { columns = [0, 1, 2, 3, 4], rows = [0, 1, 2, 3, 4, 5, 6, 7, 8] },
  { columns = [0, 1, 2, 3, 4], rows = [0, 1, 2, 3, 4, 5, 6, 7, 8] },
  { columns = [0, 2, 4], rows = [0, 1, 2, 5, 8] },
  "none"
]"#
        .to_owned(),
        CloakShape::Older => {
            let all = "{ columns = [0, 1, 2, 3, 4, 5, 6], rows = [0, 1, 2, 3, 4, 5, 6] }";
            format!("[\n  {all},\n  {all},\n  {all},\n  {all}\n]")
        }
    };
    let emblem_cells = format!("{:?}", emblem_cells(shape));
    let descriptor = format!(
        r#"
joint = 0

[cloak]
grid = "{grid}"
columns = {columns}
rows = {rows}
lod_grids = {lod_grids}
fixed_rows = 2
anchor_row = 2
model = "{model}"
emblem_cells = {emblem_cells}

[cloak.simple]
mass = 0.5
damping = 0.97
spring_k = 0.4
angle_base = 0.7
angle_step = 0.03
stand = {{ gravity = [0.0, -0.0015, 0.0], force = 0.0, angle_scale = 0.0 }}
# Negate the angle and the magnitude to reflect the force's Z component.
walk = {{ gravity = [0.0, -0.0015, 0.0], force = 0.0003, angle_scale = -0.31416 }}
run = {{ gravity = [0.0, -0.0005, 0.0], force = 0.001, angle_scale = -1.0472 }}
back = {{ gravity = [0.0, -0.0015, 0.0], force = 0.0, angle_scale = 0.0 }}
{cloth_params}

[cloak.render]
lights = [
  {{ direction = [0.0, 0.0, 1.0], colour = [1.0, 1.0, 1.0, 1.0] }},
  {{ direction = [0.0, -0.7071, -0.7071], colour = [1.0, 1.0, 1.0, 1.0] }}
]
"#
    );
    plug::parse(descriptor.as_bytes())?
        .cloak
        .ok_or_else(|| "cloak template has no cloak".into())
}

/// MAP-066 (Q-2633): how far a plug's rows may be from a rotation's and still be made one.
const ROTATION_TOLERANCE: f64 = 0.01;

/// MAP-066 (Q-2633): the rows made orthonormal in their order (Gram–Schmidt): the first normalised, each later one
/// without its parts along the earlier ones, normalised.
fn orthonormal(rows: [[f64; 4]; 3]) -> [[f64; 4]; 3] {
    let dot = |u: [f64; 4], v: [f64; 4]| (0..3).map(|i| u[i] * v[i]).sum::<f64>();
    let mut out = [[0.0; 4]; 3];
    for (index, row) in rows.into_iter().enumerate() {
        let mut row = [row[0], row[1], row[2], 0.0];
        for earlier in &out[..index] {
            let along = dot(row, *earlier);
            for axis in 0..3 {
                row[axis] -= along * earlier[axis];
            }
        }
        let length = dot(row, row).sqrt();
        out[index] = row.map(|value| value / length);
    }
    out
}

pub(super) fn rotation(stock: [[f32; 4]; 4]) -> FormatResult<[f32; 4]> {
    let [a, b, c, d] = coordinates::model_matrix(stock).map(|column| column.map(f64::from));
    let dot = |u: [f64; 4], v: [f64; 4]| (0..3).map(|i| u[i] * v[i]).sum::<f64>();
    let cross = |u: [f64; 4], v: [f64; 4]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
            0.0,
        ]
    };
    // The homogeneous terms, which no rotation changes.
    let homogeneous = [a[3], b[3], c[3], d[3] - 1.0]
        .into_iter()
        .any(|error| error.abs() > 0.0005);
    // MAP-066 (Q-2633): the squared lengths, products and determinant within 0.01 of a rotation's.
    let rotation = [
        dot(a, a) - 1.0,
        dot(b, b) - 1.0,
        dot(c, c) - 1.0,
        dot(a, b),
        dot(a, c),
        dot(b, c),
        dot(cross(a, b), c) - 1.0,
    ]
    .into_iter()
    .any(|error| error.abs() > ROTATION_TOLERANCE);
    if homogeneous || rotation {
        return Err("plug orientation is not a representable rotation".into());
    }
    // MAP-066 (Q-2633): made orthonormal first, in the order of the rows.
    let [a, b, c] = orthonormal([a, b, c]);
    // Use the largest quaternion component to stay stable near half turns.
    let trace = a[0] + b[1] + c[2];
    let q = if trace > 0.0 {
        [b[2] - c[1], c[0] - a[2], a[1] - b[0], 1.0 + trace]
    } else if a[0] > b[1] && a[0] > c[2] {
        [1.0 + a[0] - b[1] - c[2], a[1] + b[0], c[0] + a[2], b[2] - c[1]]
    } else if b[1] > c[2] {
        [a[1] + b[0], 1.0 + b[1] - a[0] - c[2], b[2] + c[1], c[0] - a[2]]
    } else {
        [c[0] + a[2], b[2] + c[1], 1.0 + c[2] - a[0] - b[1], a[1] - b[0]]
    };
    let length = q.into_iter().map(|value| value * value).sum::<f64>().sqrt();
    Ok(q.map(|value| (value / length) as f32))
}

fn inspect_effect_mesh(data: &ProgressiveMesh) -> Value {
    json!({
        "name": data.name,
        "vertices": data.vertices.iter().map(|v| json!({"position": v.position, "normal": v.normal, "uv": v.uv})).collect::<Vec<_>>(),
        "indices": data.indices,
        "min_vertices": data.min_vertices,
        "min_indices": data.min_indices,
        "records": data.records.iter().map(|record| json!({
            "indices_delta": record.indices_delta,
            "positions_count": record.positions_count,
            "vertices_delta": record.vertices_delta,
            "positions_start": record.positions_start,
            "collapse_target": record.collapse_target,
            "must_continue": record.must_continue,
        })).collect::<Vec<_>>(),
        "index_positions": data.index_positions,
        "lod_table": data.lod.iter().map(|entry| json!({"distance_value": entry.distance_value, "vertex_count": entry.vertex_count})).collect::<Vec<_>>(),
        "negative_positions_starts": data.negative_positions_starts,
    })
}

#[cfg(test)]
mod tests {
    use cs_formats::character::{
        cloak::CloakModel,
        plug::{self, JointRef},
    };
    use cs_formats::mesh::MeshAsset;

    use crate::test_support::{Client, all, character_fixture as fixture, convert_with};

    /// MAP-066: a `.n3cplug` → `.csplug` with the joint, the mirrored offset, the rotation part of the orientation
    /// (its translation discarded), the scale, mesh, trail (ARGB → RGBA8) and the effect mesh as its own asset.
    /// An older cloak grid (MAP-067, Q-2186) as a plain mesh file: 7 × 7, row-major with the top row first (row
    /// `r` at height `-r`).
    fn older_grid() -> Vec<u8> {
        let mut bytes = 49_u32.to_le_bytes().to_vec();
        for row in 0..7 {
            for column in 0..7 {
                let values = [
                    column as f32,
                    -(row as f32),
                    4.0,
                    0.0,
                    0.0,
                    1.0,
                    column as f32 / 6.0,
                    row as f32 / 6.0,
                ];
                bytes.extend(values.into_iter().flat_map(f32::to_le_bytes));
            }
        }
        bytes.extend(216_u32.to_le_bytes());
        for row in 0..6_u16 {
            for column in 0..6_u16 {
                let index = row * 7 + column;
                bytes.extend(
                    [index, index + 8, index + 7, index, index + 1, index + 8]
                        .into_iter()
                        .flat_map(u16::to_le_bytes),
                );
            }
        }
        bytes
    }

    /// MAP-067 (Q-2186): an older cloak plug's 7 × 7 grid converts bottom first, with two fixed rows and its whole
    /// mesh at every character LOD; a grid of any other shape is still skipped with its warning.
    #[test]
    fn map_067_q_2186_the_older_cloak_grid_converts() {
        let older = super::PlainMesh::from_slice(&older_grid()).unwrap();
        let converted = super::older_cloak_bottom_first(&older).unwrap();
        // The top row (height 0) comes last, the bottom row (height -6) first; columns keep their order.
        assert_eq!(converted.vertices[0].position[..2], [0.0, -6.0]);
        assert_eq!(converted.vertices[6].position[..2], [6.0, -6.0]);
        assert_eq!(converted.vertices[42].position[..2], [0.0, 0.0]);
        // Each triangle keeps its corners: the same positions, in the same order.
        for (old, new) in older.indices.iter().zip(&converted.indices) {
            assert_eq!(
                older.vertices[usize::from(*old)].position,
                converted.vertices[usize::from(*new)].position
            );
        }
        let stock = super::PlainMesh::from_slice(&fixture::grid()).unwrap();
        assert!(super::older_cloak_bottom_first(&stock).is_none());

        let client = Client::new();
        client
            .file(
                "ItEm/ClOaK_001.N3CPlug",
                fixture::plug("Item\\Cloak_001.N3Mesh", false),
            )
            .file("Item/Cloak_001.N3Mesh", older_grid());
        let (package, report) = convert_with(&client, all());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("will not draw")),
            "{:?}",
            report.warnings
        );
        let plug = plug::parse(
            &package
                .asset(&"item/cloak_001.csplug".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let cloak = plug.cloak.unwrap();
        assert_eq!(
            (cloak.columns, cloak.rows, cloak.fixed_rows, cloak.anchor_row),
            (7, 7, 2, 2)
        );
        for grid in &cloak.lod_grids {
            let grid = grid.as_ref().unwrap();
            assert_eq!((grid.columns.len(), grid.rows.len()), (7, 7));
        }
        let mesh = package.asset(&cloak.grid.parse().unwrap()).unwrap();
        MeshAsset::from_slice(&mesh.bytes).unwrap();
    }

    /// MAP-066 (Q-2633): a plug whose orientation is a rotation give or take 0.03 % (rows scaled and slightly skewed)
    /// converts, made orthonormal to a unit rotation; one 2 % off is still refused.
    #[test]
    fn map_066_q_2633_a_nearly_orthonormal_orientation_converts() {
        // The orientation's 16 floats follow the name (4 + 4 bytes), two integers and the offset.
        let with = |orientation: [[f32; 4]; 4]| {
            let mut bytes = fixture::plug("Demo\\Held.N3PMesh", false);
            let at = 4 + 4 + 8 + 12;
            let floats: Vec<u8> = orientation
                .into_iter()
                .flatten()
                .flat_map(f32::to_le_bytes)
                .collect();
            bytes[at..at + 64].copy_from_slice(&floats);
            bytes
        };
        let near = [
            [0.0003, 0.0, -1.0003, 0.0],
            [0.0, 0.9997, 0.0002, 0.0],
            [1.0002, 0.0, 0.0, 0.0],
            [17.0, 18.0, 19.0, 1.0],
        ];
        let far = [
            [0.0, 0.0, -1.02, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [17.0, 18.0, 19.0, 1.0],
        ];
        let client = Client::new();
        client
            .file("Demo/Near.N3CPlug", with(near))
            .file("Demo/Far.N3CPlug", with(far))
            .file("Demo/Held.N3PMesh", fixture::progressive());
        let (package, report) = convert_with(&client, all());
        let near = plug::parse(&package.asset(&"demo/near.csplug".parse().unwrap()).unwrap().bytes).unwrap();
        let length = near
            .rotation
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt();
        assert!((length - 1.0).abs() < 1e-6, "{:?}", near.rotation);
        let exact = super::rotation(fixture::ORIENTATION).unwrap();
        let turn = near
            .rotation
            .iter()
            .zip(exact)
            .map(|(a, b)| a * b)
            .sum::<f32>()
            .abs();
        assert!(turn > 0.999_99, "{:?} against {exact:?}", near.rotation);
        assert!(package.asset(&"demo/far.csplug".parse().unwrap()).is_none());
        assert!(
            report.errors.iter().any(|error| error.file == "demo/far.n3cplug"
                && error.reason.contains("not a representable rotation")),
            "{:?}",
            report.errors
        );
        let rows = super::orthonormal([[3.0, 0.0, 0.0, 0.0], [1.0, 2.0, 0.0, 0.0], [1.0, 1.0, 5.0, 0.0]]);
        assert_eq!(
            rows,
            [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]
        );
    }

    /// MAP-067 (Q-1057): cloak plugs with the 5 × 9 grid, LOD grids, fixed rows, the simple model's stock values per
    /// state, `cloth` for cloak classes 8 to 12 and `simple` otherwise, and CHR-043's default lights.
    #[test]
    fn map_066_067_plugs_and_cloaks() {
        let client = Client::new();
        client
            .file("Demo/Grip.N3CPlug", fixture::plug("Demo\\Held.N3PMesh", true))
            .file("Demo/Held.N3PMesh", fixture::progressive())
            .file("Demo/Base.DXT", fixture::dxt())
            .file("Demo/Cape.N3CPlug", fixture::plug("Demo\\Grid.N3Mesh", false))
            .file(
                "ItEm/ClOaK_142.N3CPlug",
                fixture::plug("Demo\\Grid.N3Mesh", false),
            )
            .file("Demo/Grid.N3Mesh", fixture::grid());
        let (package, report) = convert_with(&client, all());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let bytes = |id: &str| {
            package
                .asset(&id.parse().unwrap())
                .unwrap_or_else(|| panic!("{id}"))
                .bytes
                .clone()
        };

        let grip = plug::parse(&bytes("demo/grip.csplug")).unwrap();
        assert_eq!(grip.joint, JointRef::Index(2));
        assert_eq!(grip.offset, [-1.0, -2.0, 3.0]);
        let s = std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            grip.rotation
                .iter()
                .zip([0.0, -s, 0.0, s])
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{:?}",
            grip.rotation
        );
        assert_eq!(grip.scale, fixture::SCALE);
        // The plug transform moves by the scaled offset only; the orientation's translation (17, 18, 19) is dropped.
        assert_eq!(grip.matrix()[12..15], [-2.0, -6.0, 12.0]);
        assert_eq!(grip.mesh.as_deref(), Some("demo/held.glb"));
        let trail = grip.trail.unwrap();
        assert_eq!(
            (trail.steps, trail.point_a, trail.point_b, trail.colour),
            (3, 1.25, 0.25, [0x12, 0x34, 0x56, 0xAB])
        );
        assert_eq!(grip.effect_mesh.as_deref(), Some("demo/grip.effect.glb"));
        MeshAsset::from_slice(&bytes("demo/grip.effect.glb")).unwrap();

        for (id, uses_cloth) in [("demo/cape.csplug", false), ("item/cloak_142.csplug", true)] {
            let plug = plug::parse(&bytes(id)).unwrap();
            assert!(plug.mesh.is_none());
            let cloak = plug.cloak.unwrap();
            assert_eq!(cloak.grid, "demo/grid.glb");
            MeshAsset::from_slice(&bytes(&cloak.grid)).unwrap();
            assert_eq!(
                (cloak.columns, cloak.rows, cloak.fixed_rows, cloak.anchor_row),
                (5, 9, 2, 2)
            );
            assert_eq!(cloak.lod_grids[0], cloak.lod_grids[1]);
            assert_eq!(cloak.lod_grids[2].as_ref().unwrap().rows, [0, 1, 2, 5, 8]);
            assert_eq!(cloak.lod_grids[2].as_ref().unwrap().columns, [0, 2, 4]);
            assert!(cloak.lod_grids[3].is_none());
            let lights = cloak.render.lights.unwrap();
            assert_eq!(lights[0].direction, [0.0, 0.0, 1.0]);
            #[allow(clippy::approx_constant, reason = "51b §9 states the rounded value")]
            let down_back = [0.0, -0.7071, -0.7071];
            assert_eq!(lights[1].direction, down_back);
            assert!(lights.iter().all(|light| light.colour == [1.0; 4]));

            let simple = cloak.simple;
            assert_eq!((simple.mass, simple.damping, simple.spring_k), (0.5, 0.97, 0.4));
            let states = simple.states;
            assert_eq!(states.stand.gravity, states.walk.gravity);
            assert_eq!(states.stand.gravity, [0.0, -0.0015, 0.0]);
            assert_eq!(states.back.force, 0.0);
            assert_eq!((states.walk.force, states.run.force), (0.0003, 0.001));
            match (uses_cloth, cloak.model) {
                (false, CloakModel::Simple) => {}
                (true, CloakModel::Cloth(cloth)) => {
                    assert_eq!(cloth.cloth_lods, [0, 1]);
                    assert_eq!(
                        (cloth.max_dt, cloth.damping_base, cloth.link_k),
                        (0.01, 0.5, 1050.0)
                    );
                    assert_eq!(cloth.gravity, [0.0, -70.0, 0.0]);
                    assert_eq!(cloth.states.run.z_clamp, [3.5, 70.0]);
                }
                (_, model) => panic!("unexpected cloak model {model:?} for {id}"),
            }
        }
    }

    /// A file under `dir` named by a client path (backslashes, any case), as the client finds it.
    fn client_file(dir: &std::path::Path, path: &str) -> Option<std::path::PathBuf> {
        path.split(['\\', '/'])
            .filter(|part| !part.is_empty())
            .try_fold(dir.to_path_buf(), |at, part| {
                std::fs::read_dir(&at)
                    .ok()?
                    .flatten()
                    .map(|entry| entry.path())
                    .find(|found| {
                        found
                            .file_name()
                            .is_some_and(|name| name.eq_ignore_ascii_case(part))
                    })
            })
    }

    /// Every file under `dir` whose extension is `extension`, any case.
    fn files_with(dir: &std::path::Path, extension: &str, found: &mut Vec<std::path::PathBuf>) {
        for path in std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
        {
            if path.is_dir() {
                files_with(&path, extension, found);
            } else if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
            {
                found.push(path);
            }
        }
    }

    /// MAP-067 (Q-2625), over the real clients (`CS_KO_CLIENTS_DIR`, folders `<version>/client`): on every cloak grid a
    /// plug names, bottom first as converted, each corner of the clan symbol's cells stands on the upper half of the
    /// cloak by the grid's own heights, not only by its row numbers.
    #[test]
    fn map_067_q_2625_the_symbol_lies_on_the_upper_half_of_each_cloak() {
        let Some(root) = std::env::var_os("CS_KO_CLIENTS_DIR") else {
            eprintln!("SKIPPED: CS_KO_CLIENTS_DIR is not set");
            return;
        };
        let mut versions: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|entry| entry.path().join("client"))
            .filter(|client| client.is_dir())
            .collect();
        versions.sort();
        let (mut checked, mut problems) = (std::collections::BTreeMap::<String, usize>::new(), Vec::new());
        for client in &versions {
            let mut plugs = Vec::new();
            files_with(client, "n3cplug", &mut plugs);
            plugs.sort();
            // Named by version and place in the sorted list only: stock file names stay out of the output.
            let version = client
                .parent()
                .and_then(|dir| dir.file_name())
                .unwrap()
                .to_string_lossy();
            for (place, path) in plugs.iter().enumerate() {
                let Ok(plug) = super::StockPlug::from_slice(&std::fs::read(path).unwrap()) else {
                    continue;
                };
                let Some(grid) = client_file(client, &plug.mesh)
                    .and_then(|mesh| super::PlainMesh::from_slice(&std::fs::read(mesh).ok()?).ok())
                else {
                    continue;
                };
                let Some(shape) = super::CloakShape::of(&grid) else {
                    continue;
                };
                let grid = match shape {
                    super::CloakShape::Stock => grid,
                    super::CloakShape::Older => super::older_cloak_bottom_first(&grid).unwrap(),
                };
                let heights: Vec<f32> = grid.vertices.iter().map(|vertex| vertex.position[1]).collect();
                let (low, high) = heights
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(low, high), &y| (low.min(y), high.max(y)));
                let middle = (low + high) / 2.0;
                let columns = shape.size().0 as usize;
                let lowest = super::emblem_cells(shape)
                    .iter()
                    .flat_map(|&[column, row]| {
                        let (column, row) = (column as usize, row as usize);
                        [
                            (column, row),
                            (column + 1, row),
                            (column, row + 1),
                            (column + 1, row + 1),
                        ]
                    })
                    .map(|(column, row)| heights[row * columns + column])
                    .fold(f32::MAX, f32::min);
                *checked.entry(format!("{shape:?}")).or_default() += 1;
                if lowest <= middle {
                    problems.push(format!(
                        "{version} plug {place}: {shape:?} grid, symbol down to {:.0}% of the cloak's height",
                        (lowest - low) / (high - low) * 100.0
                    ));
                }
            }
        }
        eprintln!("cloak grids checked, by shape: {checked:?}");
        assert!(
            !checked.is_empty(),
            "no cloak grid in {}",
            std::path::Path::new(&root).display()
        );
        assert!(problems.is_empty(), "{problems:#?}");
    }
}
