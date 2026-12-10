use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use cs_formats::{
    terrain,
    texture::{self, ColorSpace, Packed16, Payload, PixelFormat, sequence},
};
use cs_pack_core::{AssetKind, BlobStore, Limits, PackageManifest, ReleaseManifest};
use serde_json::Value;

/// The terrains a default run leaves unused, (current layout, old layout): CONV-012 (Q-1567) roots terrains at the
/// zone list, so a terrain no zone row names is unused. Of the 33 stock terrains 27 have the current layout and six
/// the old one (MAP-118).
#[derive(Clone, Copy)]
pub(super) struct UnusedTerrains {
    current: usize,
    old: usize,
}

impl UnusedTerrains {
    pub(super) fn new(client: &Path, report: &Value) -> Self {
        let index = cs_convert::index::ClientIndex::build(client).unwrap();
        let mut unused = Self { current: 0, old: 0 };
        for key in report["unused_files"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .filter(|key| key.ends_with(".gtd"))
        {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut index.open(key).unwrap(), &mut bytes).unwrap();
            match ko_formats::terrain::gtd::read(&bytes) {
                Err(ko_formats::terrain::Error::OldLayout { .. }) => unused.old += 1,
                _ => unused.current += 1,
            }
        }
        unused
    }

    fn converted(self) -> usize {
        27 - self.current
    }
}

pub(super) fn t_conv_01_stock_terrain_assets(
    package: &Path,
    store: &Path,
    files: &[PathBuf],
    report: &Value,
    unused: UnusedTerrains,
) -> usize {
    let converted = unused.converted();
    assert_eq!(
        report["kinds"]["gtd"],
        serde_json::json!({
            "found": 33, "converted": converted, "skipped": 33 - converted, "failed": 0,
        })
    );
    // CONV-012: the six old-layout terrains (MAP-118) refer to no colour or light map, so a default run reads
    // only the maps the converted terrains name and lists the others as unused.
    for suffix in ["tct", "tlt"] {
        assert_eq!(report["source_formats"][suffix]["found"], 33);
        assert_eq!(report["source_formats"][suffix]["parsed"], converted);
    }

    let release = fs::read(store.join("channels/looks-validation.release")).unwrap();
    let limits = Limits::default();
    let release = ReleaseManifest::decode_zstd(&release, &limits).unwrap();
    let manifest = PackageManifest::read(
        &BlobStore::new(store, limits),
        release.packages()[0].manifest_hash,
    )
    .unwrap();
    let packaged = manifest
        .assets()
        .iter()
        .filter(|asset| asset.kind == AssetKind::Terrain)
        .count();
    assert_eq!(packaged, converted);

    let read = |id: &str| fs::read(package.join(id)).expect("read converted terrain dependency");
    let caustics = read("misc/river/caust.cstexseq");
    let caustics = sequence::parse(&caustics).expect("validate caustics");
    assert_eq!(caustics.frames().len(), 32);
    assert_eq!(caustics.frame_rate(), 15.0);
    assert_eq!(caustics.loop_mode(), sequence::LoopMode::Loop);
    let mut textures: BTreeSet<_> = caustics.frames().iter().cloned().collect();
    let mut terrain_textures = 0;
    let mut empty_tiles = 0;
    let mut cells_with_empty_tiles = 0;
    let mut validated = 0;
    for path in files
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "csterrain"))
    {
        let path = path.strip_prefix("ko1534.base").unwrap();
        let bytes = read(path.to_str().unwrap());
        terrain::validate(&bytes).expect("engine terrain validator");
        let asset = terrain::read(&bytes).expect("engine terrain reader");
        if let Some(tiles) = &asset.tiles {
            let is_empty = |tile| tiles.get(usize::from(tile)).is_some_and(String::is_empty);
            for cell in &asset.cells {
                if cell.tiles.into_iter().any(is_empty) {
                    cells_with_empty_tiles += 1;
                    assert!(asset.tile_texture(cell.tiles[0]).is_some());
                    assert!(asset.tile_texture(cell.tiles[1]).is_none());
                    assert!(!cell.uses_colour_map(&asset));
                }
            }
        }
        for id in asset.tiles.unwrap_or_default() {
            if id.is_empty() {
                empty_tiles += 1;
            } else {
                textures.insert(id);
            }
        }
        textures.extend(
            asset
                .water
                .unwrap_or_default()
                .into_iter()
                .map(|body| body.texture),
        );
        let map = asset.colour_map.unwrap();
        for id in map.records {
            let data = read(&id);
            let info = texture::read(&data).expect("validate colour record").info();
            assert_eq!((info.width, info.height), (128, 128));
            assert_eq!(info.payload, Payload::Native(PixelFormat::Rgba8));
            terrain_textures += 1;
        }
        let light = asset.light_map.unwrap();
        let data = read(&light.texture);
        let atlas = texture::read(&data).expect("validate light atlas");
        let info = atlas.info();
        assert_eq!(
            info.payload,
            Payload::Native(PixelFormat::Packed16(Packed16::A4R4G4B4))
        );
        assert_eq!(info.color_space, ColorSpace::Srgb);
        assert_eq!(atlas.levels().len(), 4);
        assert_eq!(
            (info.width, info.height),
            (
                (asset.header.samples_per_side - 1) * 8,
                (asset.header.samples_per_side - 1) * 8
            )
        );
        terrain_textures += 1;
        validated += 1;
    }
    for id in &textures {
        texture::validate(&read(id)).expect("validate linked terrain texture");
    }
    assert_eq!(validated, packaged);
    assert_eq!(empty_tiles, 1);
    assert_eq!(cells_with_empty_tiles, 1);
    let missing_groups = report["missing_references"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| {
            entry["reason"] == "not_indexed"
                && entry["file"].as_str().is_some_and(|path| path.ends_with(".gtd"))
                && entry["reference"]
                    .as_str()
                    .is_some_and(|path| path.to_ascii_lowercase().ends_with(".gtt"))
        })
        .count();
    assert_eq!(empty_tiles, missing_groups);
    println!(
        "T-CONV-01 terrain: {validated} converted, {packaged} released, {terrain_textures} generated map textures, {} linked textures, {empty_tiles} reported empty tile entries in {cells_with_empty_tiles} cells",
        textures.len(),
    );
    terrain_textures
}

pub(super) fn check_verification(verification: &Value, unused: UnusedTerrains) {
    let counts = &verification["counts"];
    assert_eq!(counts["MAP-110 converted terrains"], unused.converted());
    assert_eq!(counts["MAP-118 unavailable terrains"], 6 - unused.old);
    // 10,000 query points a terrain.
    assert_eq!(
        counts["MAP-103 terrain query points"],
        unused.converted() * 10_000
    );
    assert_eq!(
        counts["MAP-110 sample heights"],
        counts["MAP-111 stored normal directions"]
    );
    assert_eq!(
        counts["MAP-110 sample heights"],
        counts["MAP-111 stored normal lengths"]
    );
    assert_eq!(
        counts["MAP-112 cell layers and orientations"],
        counts["MAP-110 cell diagonals"]
    );
    assert_eq!(
        counts["MAP-114 colour-map cells"],
        counts["MAP-110 cell diagonals"]
    );
    assert!(counts["MAP-114 colour-map records"].as_u64().unwrap() > 0);
    assert!(counts["MAP-114 stored colour-map texels"].as_u64().unwrap() > 0);
    assert_eq!(counts["MAP-113 empty tile entries"], 1);
    assert_eq!(
        counts["MAP-115 light-map atlases"],
        counts["MAP-110 converted terrains"]
    );
    for key in [
        "MAP-115 stored light-map texels",
        "MAP-115 empty light-map texels",
        "MAP-115 differing light-map boundary taps",
    ] {
        assert!(counts[key].as_u64().unwrap() > 0, "{key}");
    }
    assert!(counts["MAP-116 river vertices"].as_u64().unwrap() > 0);
    assert!(counts["MAP-117 pond vertices"].as_u64().unwrap() > 0);
    assert!(
        counts["MAP-117 pond grids with non-front-facing triangles"]
            .as_u64()
            .unwrap()
            > 0
    );

    let failures = verification["failures"].as_object().unwrap();
    assert!(
        failures.is_empty(),
        "CONV-003 numeric verification mismatch counts {failures:?}"
    );
}
