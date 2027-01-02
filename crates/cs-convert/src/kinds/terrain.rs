//! MAP-110 to MAP-118. Stock arrays are x-major, except the TLT offset table.

#[path = "terrain/maps.rs"]
mod maps;
#[path = "terrain/water.rs"]
pub(crate) mod water;

use std::{collections::BTreeMap, io::Read};

use cs_formats::terrain::{self, Cell, Header, LayerBlend, Terrain};
use cs_pack_core::{AssetKind, Role};
use ko_eval::terrain::{self as reference, CELL_SIZE};
use ko_formats::{
    coordinates,
    terrain::{Error, MAX_FILE_BYTES, gtd, tct, tlt},
    zones::ZonesTable,
};
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target, texture_record_id},
    index::{ClientIndex, DataFile, extension, fold},
    plugin::{ConversionContext, Converted, ErasedParsed, Format, FormatResult, Parsed, Registry},
    report::{Report, Warning, WarningClass},
    texture,
    version::ClientVersion,
};

pub struct TerrainFormat;

/// CONV-061: whether a version's client reads the old terrain, placement and extra collision layouts (51c §2.6,
/// 51d §3.4, §4.3). The 1534 client does not (MAP-118); the 1.298 and 1.264 clients' zone tables name them, and the
/// 1.097 client's terrain is the old layout's body without its header.
pub(crate) fn reads_old_layout(version: ClientVersion) -> bool {
    matches!(
        version,
        ClientVersion::Ko1298 | ClientVersion::Ko1264 | ClientVersion::Ko1268 | ClientVersion::Ko1097
    )
}
pub struct Source {
    pub(crate) data: Option<gtd::TerrainData>,
    old_layout: bool,
    /// An old-layout terrain's data (51c §2.6), kept apart until the client's version says it is read (CONV-061).
    old_data: Option<gtd::TerrainData>,
    maps: [String; 2],
    /// MAP-118 (Q-2633): the zones an unread old-layout terrain leaves out.
    excluded_zones: Vec<u32>,
}

/// MAP-118 (Q-2633): the old-layout terrains the client's version doesn't read, and the zones that name them.
pub(crate) fn old_layout_zones(
    parsed: &BTreeMap<String, ErasedParsed>,
) -> (
    std::collections::BTreeSet<String>,
    std::collections::BTreeSet<u32>,
) {
    let mut files = std::collections::BTreeSet::new();
    let mut zones = std::collections::BTreeSet::new();
    for (key, data) in parsed {
        if let Some(source) = data.data.downcast_ref::<Source>()
            && source.old_layout
        {
            files.insert(key.clone());
            zones.extend(source.excluded_zones.iter().copied());
        }
    }
    (files, zones)
}

/// MAP-118 (Q-2633): the one report line for every old-layout terrain the client's version doesn't read.
pub(crate) fn old_layout_line(files: usize, zones: &std::collections::BTreeSet<u32>) -> String {
    let reason = "old terrain layout, which the stock client can't load either";
    let plural = if files == 1 { "" } else { "s" };
    if zones.is_empty() {
        format!("MAP-118: {files} terrain file{plural} left out: {reason}")
    } else {
        let list: Vec<String> = zones.iter().map(u32::to_string).collect();
        format!(
            "MAP-118: zones {} left out ({files} terrain file{plural}): {reason}",
            list.join(", ")
        )
    }
}

pub fn register(registry: &mut Registry) -> FormatResult<()> {
    registry.register(TerrainFormat)?;
    registry.register(ColourMapFormat)?;
    registry.register(LightMapFormat)
}

pub(crate) fn read_stock(input: impl Read) -> FormatResult<Source> {
    let bytes = read_bytes(input)?;
    match gtd::read(&bytes) {
        Ok(file) => Ok(Source {
            data: file.data,
            old_layout: false,
            old_data: None,
            maps: Default::default(),
            excluded_zones: Vec::new(),
        }),
        Err(Error::OldLayout { .. }) => Ok(Source {
            data: None,
            old_layout: true,
            old_data: gtd::read_old(&bytes).ok().and_then(|terrain| terrain.data),
            maps: Default::default(),
            excluded_zones: Vec::new(),
        }),
        // CONV-061: the old layout's body without its header (1.097), kept apart as the old layout is.
        Err(error) => match gtd::read_headerless(&bytes) {
            Ok(terrain) => Ok(Source {
                data: None,
                old_layout: true,
                old_data: terrain.data,
                maps: Default::default(),
                excluded_zones: Vec::new(),
            }),
            Err(_) => Err(error.into()),
        },
    }
}

pub(crate) fn read_stock_colour(input: impl Read) -> FormatResult<tct::ColourMap> {
    Ok(tct::read(&read_bytes(input)?)?)
}

pub(crate) fn read_stock_light(input: impl Read) -> FormatResult<tlt::LightMap> {
    Ok(tlt::read(&read_bytes(input)?)?)
}

fn read_bytes(input: impl Read) -> FormatResult<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Format for TerrainFormat {
    type Data = Source;

    const KIND: &'static str = "gtd";
    const EXTENSIONS: &'static [&'static str] = &["gtd"];

    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        zone_terrains(index)
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Source>> {
        let stock = read_stock(file)?;
        let mut references = Vec::new();
        if let Some(data) = &stock.data {
            references.extend(data.source_names.iter().filter(|name| !name.is_empty()).cloned());
            references.extend(water::texture_references(data));
        }
        // MAP-118 (Q-2633): an old-layout terrain is reported once per run, with the zones it leaves out.
        Ok(Parsed {
            references,
            known_defects: Vec::new(),
            data: stock,
        })
    }

    fn is_available(&self, stock: &Source) -> bool {
        stock.data.is_some()
    }

    fn convert(
        &self,
        source: &str,
        stock: &Source,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let data = stock.data.as_ref().ok_or("terrain has no height field")?;
        let side = data.samples_per_side;
        if !(terrain::MIN_SAMPLES as usize..=terrain::MAX_SAMPLES as usize).contains(&side) {
            return Err("terrain sample side is outside engine limits".into());
        }
        let colours = context.reference::<tct::ColourMap>(&stock.maps[0]);
        let lights = context.reference::<tlt::LightMap>(&stock.maps[1]);

        let mut output = Converted::default();
        let mut heights = Vec::with_capacity(data.samples.len());
        let mut normals = Vec::with_capacity(data.samples.len());
        let reference = reference_terrain(data).ok_or("invalid terrain height field")?;
        for z in (0..side).rev() {
            for x in 0..side {
                let index = x * side + z;
                heights.push(data.samples[index].height);
                // NRML stores three signed components, including the stock averaged length.
                let normal = coordinates::direction(reference.stored_normals()[index]);
                normals.push(terrain::encode_normal(normal).ok_or("terrain has an invalid sample normal")?);
            }
        }

        let tiles = data
            .tile_refs
            .iter()
            .map(|tile| {
                let path = &data.source_names[tile.source];
                // MAP-113: discovery reports the missing group. Keep its tile slot in place.
                if context.index.lookup(path).is_none() {
                    return Ok(String::new());
                }
                let id = texture::referenced_asset_id(context, path, Some(tile.record))?
                    .map_or_else(|| texture_record_id(path, tile.record), Ok)?;
                Ok(id.to_string())
            })
            .collect::<FormatResult<Vec<_>>>()?;
        let orientation = orientations()?;
        let mut cells = Vec::with_capacity((side - 1) * (side - 1));
        for z in (0..side - 1).rev() {
            for x in 0..side - 1 {
                let sample = data.samples[x * side + z];
                let [a, b] = sample.orientations().map(usize::from);
                cells.push(Cell {
                    tiles: sample.tiles().map(|tile| {
                        if tile == gtd::NO_TILE {
                            terrain::NO_TILE
                        } else {
                            tile
                        }
                    }),
                    orientations: [
                        *orientation.get(a).ok_or("undefined stock tile orientation")?,
                        *orientation.get(b).ok_or("undefined stock tile orientation")?,
                    ],
                    colour_map_cell: !sample.full_flag(),
                });
            }
        }

        let id = asset_id(source)?;
        let stem = id
            .as_str()
            .strip_suffix(".csterrain")
            .ok_or("unexpected terrain asset ID")?;
        let colour_map = colours
            .map(|map| maps::colour(stem, source, data.patches_per_side(), map, &mut output))
            .transpose()?;
        let light_map = lights
            .map(|map| maps::light(stem, data.patches_per_side(), map, &mut output))
            .transpose()?;
        let water = water::convert(data, context, &mut output.deviations)?;
        let terrain = Terrain {
            header: Header {
                samples_per_side: side as u32,
                cell_size: CELL_SIZE,
                origin: [0.0, -CELL_SIZE * (side - 1) as f32],
                layer_blend: LayerBlend::Add,
                colour_map_double_inset: true,
            },
            heights,
            normals: Some(normals),
            cells,
            tiles: (!tiles.is_empty()).then_some(tiles),
            colour_map,
            light_map,
            water: (!water.is_empty()).then_some(water),
        };
        output.assets.push(Asset {
            id,
            kind: AssetKind::Terrain,
            role: Role::Both,
            bytes: terrain::write(&terrain)?,
        });
        Ok(output)
    }

    fn inspect(&self, data: &Source) -> FormatResult<Value> {
        Ok(json!({"samples_per_side": data.data.as_ref().map(|gtd| gtd.samples_per_side)}))
    }
}

struct ColourMapFormat;
struct LightMapFormat;

impl Format for ColourMapFormat {
    type Data = tct::ColourMap;
    const KIND: &'static str = "tct";
    const EXTENSIONS: &'static [&'static str] = &["tct"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        Vec::new()
    }
    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        Ok(sidecar(read_stock_colour(file)?))
    }
    fn convert(&self, _: &str, _: &Self::Data, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        Ok(Converted::default())
    }
    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(json!({"records_per_side": data.records_per_side}))
    }
}

impl Format for LightMapFormat {
    type Data = tlt::LightMap;
    const KIND: &'static str = "tlt";
    const EXTENSIONS: &'static [&'static str] = &["tlt"];

    fn roots(&self, _: &ClientIndex) -> Vec<String> {
        Vec::new()
    }
    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        Ok(sidecar(read_stock_light(file)?))
    }
    fn convert(&self, _: &str, _: &Self::Data, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        Ok(Converted::default())
    }
    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(json!({"patches_per_side": data.patches_per_side}))
    }
}

fn sidecar<T>(data: T) -> Parsed<T> {
    Parsed {
        data,
        references: Vec::new(),
        known_defects: Vec::new(),
    }
}

pub(crate) fn asset_id(source: &str) -> FormatResult<cs_pack_core::AssetId> {
    let name = source.rsplit('/').next().ok_or("missing terrain filename")?;
    Target::Terrain.asset_id(&format!("zones/{name}"))
}

pub(crate) fn reference_terrain(data: &gtd::TerrainData) -> Option<reference::Terrain> {
    reference::Terrain::new(
        data.samples_per_side,
        data.samples.iter().map(|sample| sample.height).collect(),
    )
}

// Stock LT, RT, LB, RB are exactly CS A, B, C, D after mirroring the cell.
pub(crate) const STOCK_TILE_UVS: [[[f32; 2]; 4]; 8] = {
    let a = [0.0, 0.0];
    let b = [1.0, 0.0];
    let c = [0.0, 1.0];
    let d = [1.0, 1.0];
    [
        [a, b, c, d],
        [c, a, d, b],
        [d, c, b, a],
        [b, d, a, c],
        [b, a, d, c],
        [a, c, b, d],
        [c, d, a, b],
        [d, b, c, a],
    ]
};

fn orientations() -> FormatResult<[u8; 8]> {
    let mut mapped = [0; 8];
    for (index, stock) in STOCK_TILE_UVS.into_iter().enumerate() {
        mapped[index] = (0..8)
            .find(|&code| terrain::tile_uvs(code) == Some(stock))
            .ok_or("stock orientation has no matching engine orientation")?;
    }
    Ok(mapped)
}

/// CONV-012 (Q-1567): terrains from the zone list: the terrain file of each zone-table row but the placeholder row 0
/// (MAP-130), the roots of the `gtd` kind. Only indexed files: the zone reader reports a missing or unreadable one.
pub(crate) fn zone_terrains(index: &ClientIndex) -> Vec<String> {
    let Some(table) = index
        .open(ZONE_TABLE)
        .ok()
        .and_then(|file| read_bytes(file).ok())
        .and_then(|bytes| ZonesTable::from_slice(&bytes).ok())
    else {
        return Vec::new();
    };
    let terrains: std::collections::BTreeSet<_> = table
        .rows
        .iter()
        .filter(|row| row.full_zone_id != 0)
        .filter_map(|row| crate::zone::resolve(index, &row.terrain_file))
        .filter(|key| extension(key) == Some("gtd"))
        .map(str::to_owned)
        .collect();
    terrains.into_iter().collect()
}

pub(crate) const ZONE_TABLE: &str = "data/zones.tbl";
pub(crate) type ZoneMaps = BTreeMap<String, Vec<(u32, [String; 2])>>;

pub(crate) fn zone_maps(index: &ClientIndex, report: &mut Report) -> ZoneMaps {
    match load_zone_maps(index) {
        Ok(maps) => maps,
        Err(error) => {
            report.warnings.insert(Warning {
                file: ZONE_TABLE.into(),
                class: WarningClass::KnownDefect,
                reason: format!("terrain companions inferred from their GTD stems: {error}"),
            });
            BTreeMap::new()
        }
    }
}

pub(crate) fn load_zone_maps(index: &ClientIndex) -> FormatResult<ZoneMaps> {
    let mut maps = ZoneMaps::new();
    if index.lookup(ZONE_TABLE).is_some() {
        let table = ZonesTable::from_slice(&read_bytes(index.open(ZONE_TABLE)?)?)?;
        for row in table.rows {
            let Some(terrain) = index.lookup(&row.terrain_file) else {
                continue;
            };
            maps.entry(terrain.key().to_owned()).or_default().push((
                row.full_zone_id,
                [fold(&row.colour_map_file), fold(&row.light_map_file)],
            ));
        }
    }
    Ok(maps)
}

pub(crate) fn attach_companions(
    key: &str,
    parsed: &mut ErasedParsed,
    links: &ZoneMaps,
    version: ClientVersion,
) -> FormatResult<()> {
    let Some(stock) = parsed.data.downcast_mut::<Source>() else {
        return Ok(());
    };
    // CONV-061: a version whose client reads the old terrain layout converts it (MAP-118 applies to ko1534).
    if stock.old_layout
        && reads_old_layout(version)
        && let Some(data) = stock.old_data.take()
    {
        stock.data = Some(data);
        stock.old_layout = false;
        parsed.available = true;
        if let Some(data) = &stock.data {
            parsed
                .references
                .extend(data.source_names.iter().filter(|name| !name.is_empty()).cloned());
            parsed.references.extend(water::texture_references(data));
        }
    }
    if stock.old_layout
        && let Some(rows) = links.get(key)
    {
        stock.excluded_zones = rows.iter().map(|(id, _)| *id).collect();
    }
    if stock.data.is_some() {
        stock.maps = companion_paths(key, links)?;
        parsed
            .references
            .extend(stock.maps.iter().filter(|name| !name.is_empty()).cloned());
    }
    Ok(())
}

pub(crate) fn companion_paths(key: &str, links: &ZoneMaps) -> FormatResult<[String; 2]> {
    if let Some(rows) = links.get(key)
        && let Some((_, first)) = rows.first()
    {
        if rows.iter().any(|(_, maps)| maps != first) {
            return Err("zones naming the same terrain disagree on its companion maps".into());
        }
        return Ok(first.clone());
    }
    let stem = key
        .strip_suffix(".gtd")
        .ok_or("invalid terrain source extension")?;
    Ok([format!("{stem}.tct"), format!("{stem}.tlt")])
}

pub(crate) fn texture_dependencies<'a>(
    index: &'a ClientIndex,
    parsed: &'a BTreeMap<String, ErasedParsed>,
) -> impl Iterator<Item = &'a str> {
    parsed
        .values()
        .filter(|file| file.data.is::<Source>())
        .flat_map(|file| &file.references)
        .filter_map(|path| index.lookup(path))
        .filter(|file| matches!(extension(file.key()), Some("gtt" | "dxt")))
        .map(|file| file.key())
}

pub(crate) fn has_rivers(parsed: &BTreeMap<String, ErasedParsed>) -> bool {
    parsed
        .values()
        .filter_map(|file| file.data.downcast_ref::<Source>())
        .filter_map(|file| file.data.as_ref())
        .any(|data| !data.rivers.bodies.is_empty())
}

pub(crate) use water::{CAUSTICS_ID, caustics};

/// T-CONV-01, CONV-003 (Q-1545): the binary test's synthetic terrain, converted and verified in process through the
/// stock readers and the CS writers. MAP-110 heights, MAP-111 normals, MAP-112 cell layers and orientations, MAP-113
/// tile entries, MAP-114 colour map, MAP-115 light map, MAP-116 rivers, MAP-117 ponds and MAP-103's query points, each also failing
/// when the written terrain is changed.
#[cfg(test)]
mod in_process_tests {
    use std::fs;

    use serde_json::Value;

    use crate::test_support;

    #[test]
    fn t_conv_01_conv_003_map_103_110_to_117_convert_and_verify_in_process() {
        use cs_formats::{
            terrain as cs,
            texture::{self, ColorSpace, Packed16, Payload, PixelFormat},
        };

        const SIDE: i32 = 65;
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("client");
        let out = root.path().join("out");
        fs::create_dir_all(input.join("Zones")).unwrap();
        fs::create_dir_all(input.join("DTex")).unwrap();
        fs::create_dir_all(input.join("Misc/River")).unwrap();
        test_support::write_program(&input);

        let mut gtd = ints([0, 0, SIDE]);
        for x in 0..SIDE {
            for z in 0..SIDE {
                let height = 2.0 * x as f32 + z as f32 + f32::from((x + z) % 2 == 1);
                gtd.extend(height.to_le_bytes());
                let first = (x % 8) as u32;
                let second = (z % 8) as u32;
                let layer_2 = if z % 2 == 0 { 1 } else { 1023 };
                let full = u32::from(x % 2 == 0);
                let bits = 1u32 << 31 | full | first << 1 | second << 6 | 2 << 11 | layer_2 << 21;
                gtd.extend(bits.to_le_bytes());
            }
        }
        gtd.extend([0; 8 * 8 * 8 + 65 * 65 + 260]);
        gtd.extend(ints([3, 2]));
        gtd.extend(padded(b"DTex\\Tiles.GTT"));
        gtd.extend(padded(b"DTex\\Missing.GTT"));
        // Two records in reverse order, with an absent group in between.
        gtd.extend([0i16, 1, 1, 0, 0, 0].into_iter().flat_map(i16::to_le_bytes));
        // A zero field, then MAP-116's one river of two rows of four (51c §9.4), then one pond.
        gtd.extend(ints([0, 0, 0, 1, 8]));
        // Its rows advance along −z, as the stock rivers' do, so its triangles face up once mirrored.
        for i in 0..8 {
            let (x, row) = ((i % 4) as f32, (i / 4) as f32);
            gtd.extend(
                [x, 10.0, -row, 0.0, 1.0, 0.0]
                    .into_iter()
                    .flat_map(f32::to_le_bytes),
            );
            gtd.extend(0xffff_ffff_u32.to_le_bytes());
            gtd.extend([x, row, x, row].into_iter().flat_map(f32::to_le_bytes));
        }
        gtd.extend(ints([18, 9]));
        gtd.extend(b"wave.dxt\0");
        gtd.extend(ints([0, 0, 1, 9, 3, 9]));
        gtd.extend(b"wave.dxt\0");
        let mut vertices = water_vertices(3, 9);
        // Move the middle vertex across the left edge to fold the grid.
        vertices[4 * 44..][..4].copy_from_slice(&(-2.0_f32).to_le_bytes());
        gtd.extend(vertices);
        gtd.extend(1.0_f32.to_le_bytes());
        gtd.extend(ints([8]));
        fs::write(input.join("Zones/Synthetic.gtd"), gtd).unwrap();
        fs::write(input.join("Misc/River/wave.dxt"), texture(25, 0x801f)).unwrap();

        let group: Vec<_> = [0x801f, 0xfc00]
            .into_iter()
            .flat_map(|pixel| packed_terrain_texture(32, 25, |_, _, _| pixel))
            .collect();
        fs::write(input.join("DTex/Tiles.GTT"), group).unwrap();
        let tct: Vec<_> = (0..4)
            .flat_map(|record| {
                packed_terrain_texture(128, 25, |level, row, _| {
                    0x8000 | ((record + 1) << 10) | (u16::from(row != 0) << 5) | level as u16
                })
            })
            .collect();
        fs::write(input.join("Zones/Synthetic.tct"), tct).unwrap();
        let mut tlt = ints([0]).into_iter().chain([0; 64 * 4]).collect::<Vec<_>>();
        // The stock table is z-major. Place one asymmetric block in patch (2, 1),
        // quarter (1, 0), with different first and last rows at every mip.
        tlt[4 + (2 + 8) * 4..4 + (3 + 8) * 4].copy_from_slice(&(4i32 + 64 * 4).to_le_bytes());
        tlt.extend(ints([1, 1, 0]));
        tlt.extend(packed_terrain_texture(32, 26, |level, row, column| {
            let alpha = 8 + level as u16 + u16::from(row != 0);
            (alpha << 12) | 0x0570 | (column % 16) as u16
        }));
        fs::write(input.join("Zones/Synthetic.tlt"), tlt).unwrap();

        let run = |command: &str| {
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            let mut args = vec![
                "cs-convert".into(),
                command.into(),
                "--client".into(),
                input.clone().into_os_string(),
            ];
            args.extend(["--out".into(), out.clone().into_os_string()]);
            if command == "convert" {
                // CONV-012 (Q-1567): terrains are rooted at the zone list, which this client lacks.
                args.extend(["--all", "--only", "gtd", "--jobs", "1"].map(Into::into));
            }
            let code = crate::cli::run(&test_support::registry(), args, &mut stdout, &mut stderr);
            (code, stdout, stderr)
        };
        let (code, _, stderr) = run("convert");
        assert_eq!(
            code,
            0,
            "{} {}",
            String::from_utf8_lossy(&stderr),
            fs::read_to_string(out.join("report.json")).unwrap_or_default()
        );
        let package = out.join("ko1534.base");
        let path = package.join("zones/synthetic.csterrain");
        let mut terrain = cs::read(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(terrain.header.origin, [0.0, -256.0]);
        assert_eq!(terrain.heights[0], 64.0);
        assert_eq!(terrain.heights[64], 192.0);
        assert_eq!(terrain.heights[64 * 65], 0.0);
        let water = terrain.water.as_ref().unwrap();
        assert_eq!(water.len(), 2);
        // MAP-116: W = 4, H = V / 4, columns reversed, uv = uv0, bank columns bob_dir 0, the stock bob offsets and
        // culling sphere (centre (1.5, 10, −0.5), radius 6) mirrored, the caustics sequence.
        let river = &water[0];
        assert_eq!(river.kind, cs::WaterKind::River);
        assert_eq!((river.columns, river.rows), (4, 2));
        assert_eq!(river.vertices[0].position, [3.0, 10.0, 0.0]);
        assert_eq!(river.vertices[0].uv, [3.0, 0.0]);
        assert_eq!(river.vertices[0].bob_dir, 0);
        assert_eq!(
            (river.vertices[2].bob_offset, river.vertices[2].bob_dir),
            (0.002, -1)
        );
        assert_eq!(
            (river.vertices[6].bob_offset, river.vertices[6].bob_dir),
            (0.004, -1)
        );
        assert_eq!(
            (river.bounds.centre, river.bounds.radius),
            ([1.5, 10.0, 0.5], 6.0)
        );
        assert!(!river.caustics.is_empty());
        let pond = &water[1];
        assert_eq!(pond.kind, cs::WaterKind::Pond);
        assert_eq!(pond.vertices[4].position, [-2.0, 10.0, -1.0]);
        assert_eq!(
            terrain.tiles.as_deref().unwrap(),
            ["dtex/tiles.1.ktx2", "", "dtex/tiles.0.ktx2"]
        );
        assert!(terrain.tile_texture(1).is_none());
        assert!(!terrain.cells[63 * 64].uses_colour_map(&terrain));
        for id in terrain
            .tiles
            .as_deref()
            .unwrap()
            .iter()
            .filter(|id| !id.is_empty())
        {
            texture::validate(&fs::read(package.join(id)).unwrap()).unwrap();
        }
        let report: Value = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
        assert!(
            report["missing_references"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!({
                    "file": "zones/synthetic.gtd",
                    "reference": "DTex\\Missing.GTT",
                    "reason": "not_indexed",
                    "code": "reference_not_indexed",
                }))
        );
        let mirrored_codes = [0, 3, 2, 1, 4, 5, 6, 7];
        for (stock_code, engine_code) in mirrored_codes.into_iter().enumerate() {
            let first = terrain.cells[63 * 64 + stock_code];
            let second = terrain.cells[(63 - stock_code) * 64];
            assert_eq!(first.orientations, [engine_code, 0]);
            assert_eq!(first.colour_map_cell, stock_code % 2 == 1);
            assert_eq!(second.orientations, [0, engine_code]);
            assert_eq!(
                second.tiles,
                [2, if stock_code % 2 == 0 { 1 } else { cs::NO_TILE }],
            );
        }

        let colours = terrain.colour_map.as_ref().unwrap();
        assert_eq!(colours.records_per_side, 2);
        assert_eq!(
            colours.records,
            [
                "zones/synthetic.cmap.0_0.ktx2",
                "zones/synthetic.cmap.1_0.ktx2",
                "zones/synthetic.cmap.0_1.ktx2",
                "zones/synthetic.cmap.1_1.ktx2",
            ]
        );
        for (id, stock_record) in colours.records.iter().zip([1, 3, 0, 2]) {
            let bytes = fs::read(package.join(id)).unwrap();
            let texture = texture::read(&bytes).unwrap();
            assert_eq!(texture.info().payload, Payload::Native(PixelFormat::Rgba8));
            assert_eq!(texture.levels().len(), 6);
            let red = cs_formats::texture::expand_packed_pixel(
                cs_formats::texture::Packed16::A1R5G5B5,
                (stock_record + 1) << 10,
            )[0];
            for (level, mip) in texture.levels().iter().enumerate() {
                let last_row = (mip.height - 1) * mip.width * 4;
                assert_eq!(&mip.stored_bytes[..2], &[red, 0]);
                assert_eq!(&mip.stored_bytes[last_row as usize..][..2], &[red, 8]);
                assert_eq!(mip.stored_bytes[2], ((level << 3) | (level >> 2)) as u8);
            }
        }
        let light = terrain.light_map.as_ref().unwrap();
        assert_eq!(
            (light.texels_per_cell, light.used_texels, light.darkness),
            (8, 6, 1.0)
        );
        let light_path = package.join(&light.texture);
        let mut light_bytes = fs::read(&light_path).unwrap();
        let atlas = texture::read(&light_bytes).unwrap();
        assert_eq!(
            atlas.info().payload,
            Payload::Native(PixelFormat::Packed16(Packed16::A4R4G4B4))
        );
        assert_eq!(atlas.info().color_space, ColorSpace::Srgb);
        assert_eq!(atlas.levels().len(), 4);
        let mut last_mip_texel_offset = 0;
        for (level, mip) in atlas.levels().iter().enumerate() {
            let width = mip.width as usize;
            let edge = 32 >> level;
            let start = (width - 3 * edge) * width + 5 * edge;
            let texels = mip.stored_bytes.as_chunks::<2>().0;
            assert_eq!(texels[start - 1], [0; 2]);
            assert_eq!(texels[start], [0x70, 0x85 + 16 * level as u8]);
            assert_eq!(texels[start + width + 1], [0x71, 0x95 + 16 * level as u8]);
            assert_eq!(texels[start + edge], [0; 2]);
            last_mip_texel_offset =
                mip.stored_bytes.as_ptr() as usize - light_bytes.as_ptr() as usize + 2 * start;
        }

        let verify = |expected| {
            let (code, stdout, _) = run("verify");
            assert_eq!(code, expected, "{}", String::from_utf8_lossy(&stdout));
            serde_json::from_slice::<Value>(&stdout).unwrap()
        };
        let check = verify(0);
        assert_eq!(check["counts"]["MAP-103 terrain query points"], 10_000);
        assert_eq!(check["counts"]["MAP-111 stored normal directions"], 4225);
        assert_eq!(check["counts"]["MAP-111 stored normal lengths"], 4225);
        assert_eq!(check["counts"]["MAP-112 cell layers and orientations"], 4096);
        assert_eq!(check["counts"]["MAP-113 empty tile entries"], 1);
        assert_eq!(check["counts"]["MAP-114 colour-map cells"], 4096);
        assert_eq!(check["counts"]["MAP-114 colour-map records"], 4);
        assert_eq!(check["counts"]["MAP-114 stored colour-map texels"], 87_360);
        assert_eq!(check["counts"]["MAP-115 stored light-map texels"], 1360);
        assert_eq!(check["counts"]["MAP-115 empty light-map texels"], 255 * 1360);
        assert!(
            check["counts"]["MAP-115 differing light-map boundary taps"]
                .as_u64()
                .unwrap()
                > 0
        );
        assert_eq!(
            check["counts"]["MAP-117 pond grids with non-front-facing triangles"],
            1
        );
        assert!(check["failures"].as_object().unwrap().is_empty());

        let colour_path = package.join(&colours.records[0]);
        let mut colour_bytes = fs::read(&colour_path).unwrap();
        let colour_offset = texture::read(&colour_bytes).unwrap().levels()[5]
            .stored_bytes
            .as_ptr() as usize
            - colour_bytes.as_ptr() as usize;
        colour_bytes[colour_offset] ^= 1;
        fs::write(&colour_path, &colour_bytes).unwrap();
        assert_eq!(
            verify(1)["failures"]["MAP-114 stored colour-map texels differ"],
            1
        );
        colour_bytes[colour_offset] ^= 1;
        fs::write(&colour_path, &colour_bytes).unwrap();

        light_bytes[last_mip_texel_offset] ^= 1;
        fs::write(&light_path, &light_bytes).unwrap();
        assert_eq!(verify(1)["failures"]["MAP-115 light-map texels differ"], 1);
        light_bytes[last_mip_texel_offset] ^= 1;
        fs::write(&light_path, &light_bytes).unwrap();

        let original_height = terrain.heights[0];
        terrain.heights[0] += 1.0;
        fs::write(&path, cs::write(&terrain).unwrap()).unwrap();
        assert_eq!(verify(1)["failures"]["MAP-110 sample heights differ"], 1);

        terrain.heights[0] = original_height;
        terrain.normals.as_mut().unwrap()[0][1] /= 2;
        fs::write(&path, cs::write(&terrain).unwrap()).unwrap();
        let check = verify(1);
        assert_eq!(check["failures"]["MAP-111 stored normal lengths differ"], 1);
        assert!(
            check["failures"]
                .get("MAP-111 stored normal directions differ")
                .is_none()
        );
    }

    fn ints<const N: usize>(values: [i32; N]) -> Vec<u8> {
        values.into_iter().flat_map(i32::to_le_bytes).collect()
    }

    fn padded(name: &[u8]) -> [u8; 260] {
        let mut bytes = [0xff; 260];
        bytes[..name.len()].copy_from_slice(name);
        bytes[name.len()] = 0;
        bytes
    }

    fn water_vertices(width: usize, count: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        for i in 0..count {
            let x = (i % width) as f32;
            let z = (i / width) as f32;
            bytes.extend([x, 10.0, z, 0.0, 1.0, 0.0].into_iter().flat_map(f32::to_le_bytes));
            bytes.extend(0xffff_ffff_u32.to_le_bytes());
            bytes.extend([x, z, x, z].into_iter().flat_map(f32::to_le_bytes));
        }
        bytes
    }

    fn texture(format: i32, pixel: u16) -> Vec<u8> {
        let mut bytes = ints([0]);
        bytes.extend(b"NTF\x03");
        bytes.extend(ints([4, 4, format, 0]));
        bytes.extend(pixel.to_le_bytes().repeat(16));
        bytes
    }

    fn packed_terrain_texture(
        side: usize,
        format: i32,
        pixel: impl Fn(usize, usize, usize) -> u16,
    ) -> Vec<u8> {
        let mut bytes = ints([0]);
        bytes.extend(b"NTF\x03");
        bytes.extend(ints([side as i32, side as i32, format, 1]));
        for (level, width) in std::iter::successors(Some(side), |width| Some(width / 2))
            .take_while(|&width| width >= 4)
            .enumerate()
        {
            for row in 0..width {
                for column in 0..width {
                    bytes.extend(pixel(level, row, column).to_le_bytes());
                }
            }
        }
        bytes
    }

    /// MAP-118: a terrain in the old layout (51c §2.6) is read as such, reported and not converted.
    #[test]
    fn map_118_old_layout_terrain_is_not_converted() {
        let name = b"Synthetic";
        let mut legacy = ints([2, name.len() as i32]);
        legacy.extend(name);
        legacy.extend(ints([9]));
        legacy.resize(legacy.len() + 9 * 9 * 9 + 8 + 260 + 16, 0);
        let client = test_support::Client::new();
        client.file("Zones/Old.gtd", &legacy);
        let options = crate::report::RunOptions {
            all: true,
            only: ["gtd".to_owned()].into(),
            ..Default::default()
        };
        let (package, report) = test_support::convert_with(&client, options);
        assert!(package.asset(&"zones/old.csterrain".parse().unwrap()).is_none());
        // MAP-118 (Q-2633): one line for the run, and no failed reference for the file.
        let lines: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.starts_with("MAP-118"))
            .collect();
        assert_eq!(lines.len(), 1, "{:?}", report.warnings);
        assert_eq!(
            lines[0].reason,
            "MAP-118: 1 terrain file left out: old terrain layout, which the stock client can't load either"
        );
        assert!(
            report
                .missing_references
                .iter()
                .all(|missing| missing.reference != "zones/old.gtd")
        );
        let zones = [740, 401].into_iter().collect();
        assert_eq!(
            super::old_layout_line(2, &zones),
            "MAP-118: zones 401, 740 left out (2 terrain files): old terrain layout, which the stock client can't \
             load either"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CONV-061: a headerless old-layout terrain (1.097) is kept as old-layout data, read only for a version whose
    /// client reads the old layout; bytes that read as neither layout still fail.
    #[test]
    fn conv_061_headerless_terrain_is_kept_as_old_layout() {
        let mut body: Vec<u8> = 9_i32.to_le_bytes().to_vec();
        body.resize(body.len() + 9 * 9 * 8 + 8 + 9 * 9 + 260, 0);
        body.extend([0_u8; 16]);
        let source = read_stock(body.as_slice()).unwrap();
        assert!(source.old_layout && source.data.is_none());
        assert_eq!(source.old_data.unwrap().samples_per_side, 9);
        body.push(0);
        assert!(read_stock(body.as_slice()).is_err());
    }
}
