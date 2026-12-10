//! Count-only real-data checks on the environment assets in the full stock release.

use std::{collections::BTreeSet, fs, path::Path};

use cs_convert::{asset::Target, index::ClientIndex};
use cs_formats::{environment, texture};
use cs_pack_core::{AssetKind, BlobStore, Limits, PackageManifest, ReleaseManifest, Role};
use ko_formats::zones::{ZonesTable, read_bytes};
use serde_json::Value;

pub fn t_conv_01_map_180_185_environments_in_release(
    client: &Path,
    package: &Path,
    store: &Path,
    report: &Value,
) {
    let index = ClientIndex::build(client).expect("index stock client");
    let table = index.open("data/zones.tbl").expect("open stock zone table");
    let zones = ZonesTable::from_slice(&read_bytes(table).expect("read stock zone table"))
        .expect("parse stock zone table");
    let ids: BTreeSet<_> = zones
        .rows
        .iter()
        .filter(|row| row.full_zone_id != 0)
        .filter_map(|row| index.lookup(row.sky_file.trim_end_matches(' ')))
        .filter(|file| file.key().ends_with(".n3sky"))
        .map(|file| {
            Target::Environment
                .asset_id(file.key())
                .expect("mapped environment ID")
        })
        .collect();
    assert!(!ids.is_empty(), "expected environments from stock zone rows");

    let release = fs::read(store.join("channels/looks-validation.release")).expect("read stock release");
    let release = ReleaseManifest::decode_zstd(&release, &Limits::default()).expect("decode stock release");
    let [published] = release.packages() else {
        panic!("expected a single released stock package");
    };
    let store = BlobStore::new(store, Limits::default());
    let manifest =
        PackageManifest::read(&store, published.manifest_hash).expect("read stock package manifest");
    let mut converted = 0;
    let mut textures = BTreeSet::new();
    for entry in manifest
        .assets()
        .iter()
        .filter(|entry| entry.kind == AssetKind::Environment)
    {
        assert!(
            ids.contains(&entry.id),
            "released environment was not named by the zone table"
        );
        assert_eq!(
            (entry.format, entry.role),
            (environment::FORMAT_VERSION, Role::Both)
        );
        let raw = fs::read(package.join(entry.id.as_str())).expect("read converted environment");
        let released = store.read_asset(entry).expect("read released environment");
        assert!(released == raw, "package changed environment bytes");
        let parsed = environment::parse(entry.id.as_str(), &raw, environment::DEFAULT_DAY_LENGTH)
            .unwrap_or_else(|_| panic!("ENV-011 rejected a stock environment"));
        assert!(parsed.sky.moon_offset == std::f32::consts::PI);
        assert_eq!(parsed.weather.presets.len(), 5);
        textures.extend(parsed.sky.clouds);
        textures.extend(parsed.weather.petal_textures);
        textures.extend([
            parsed.sky.sun_disc,
            parsed.sky.sun_glow,
            parsed.sky.sun_flare,
            parsed.sky.moon,
            parsed.weather.snow_texture,
        ]);
        converted += 1;
    }
    for id in &textures {
        let entry = manifest
            .assets()
            .iter()
            .find(|entry| entry.id.as_str() == id && entry.kind == AssetKind::Texture)
            .expect("referenced texture in stock release");
        let raw = store
            .read_asset(entry)
            .expect("read released sky or weather texture");
        texture::validate(&raw).unwrap_or_else(|_| panic!("invalid released sky or weather texture"));
    }
    assert_eq!(converted, ids.len());
    assert_eq!(report["source_formats"]["n3sky"]["parsed"], ids.len());
    assert_eq!(report["source_formats"]["n3sky"]["converted"], converted);
    assert_eq!(report["kinds"]["n3sky"]["failed"], 0);
    println!(
        "PASSED MAP-180 through MAP-185 and ENV-011 ({converted} released environments, {} referenced textures)",
        textures.len()
    );
}
