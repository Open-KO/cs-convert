#[path = "../common/profile_loader.rs"]
mod profile_loader;

use std::{ffi::OsStr, fs, path::Path, process::Command};

use cs_pack_core::{AssetKind, BlobStore, Limits, PackageManifest, ReleaseManifest, Role};
use cs_profile::{
    MemorySource, Origin, PROFILE_API, PROFILE_PREFIX, Profile, ProfileSource,
    engine::{looks, render},
};

pub fn load_profile(source: &dyn ProfileSource, package: &Path) -> Profile {
    let profile = profile_loader::load(source, package);
    looks::validate_profile(&profile).unwrap();
    let manifest = profile.manifest().unwrap();
    assert_eq!(manifest.name, "ko1534");
    assert_eq!(manifest.version.to_string(), env!("CARGO_PKG_VERSION"));
    assert_eq!(manifest.profile_api, cs_convert::PROFILE_API_TARGET);
    assert!(
        ["looks", "render", "time", "weather"].iter().all(|part| manifest
            .parts
            .values
            .iter()
            .any(|value| value == part))
    );
    if profile.bool("water.pond_warmup_visible_only") == Some(true) {
        assert!(manifest.parts.values.iter().any(|value| value == "water"));
        assert_eq!(
            profile.origin("water.pond_warmup_visible_only"),
            Some(&Origin::File("profile/water.toml".into())),
        );
    }
    assert_eq!(
        profile.list(looks::PART_SLOTS).unwrap(),
        [
            "upper", "lower", "face", "hands", "feet", "hair", "extra1", "extra2", "extra3", "extra4"
        ]
        .map(cs_profile::ProfileValue::from)
    );
    assert_eq!(profile.str(looks::FACE_SLOT), Some("face"));
    assert_eq!(profile.str(looks::HAIR_SLOT), Some("hair"));
    let render_file = Origin::File("profile/render.toml".into());
    for (key, expected) in [
        (render::NORMALIZE_NORMALS, false.into()),
        (render::PIXEL_CENTER_OFFSET, 0.5.into()),
        (render::ALPHA_TEST, "greater 0".into()),
        (render::FILTER, "linear".into()),
        (render::MIP_FILTER, "linear".into()),
        (render::LOD_BIAS, (-1.0).into()),
    ] {
        assert_eq!(profile.get(key), Some(&expected), "{key}");
        assert_eq!(profile.origin(key), Some(&render_file), "{key}");
    }
    assert_eq!(profile.origin(render::ADDRESS), Some(&Origin::Default));
    profile
}

pub fn pack_looks(pack: &OsStr, package: &Path, store: &Path, stock: bool) -> (Profile, Vec<u8>) {
    for (verb, args) in [
        ("build", vec![package.as_os_str()]),
        (
            "release",
            [
                "--realm",
                "looks-validation",
                "--channel",
                "looks-validation",
                "--number",
                "1",
                "--created",
                "2000-01-01T00:00:00Z",
                "--package",
                concat!("ko1534.base@", env!("CARGO_PKG_VERSION")),
            ]
            .map(OsStr::new)
            .to_vec(),
        ),
    ] {
        let output = Command::new(pack)
            .arg(verb)
            .args(args)
            .arg("--out")
            .arg(store)
            .output()
            .expect("run cs-pack from the pinned revision (set CS_C1_PACK_BIN)");
        if stock {
            assert!(
                output.status.success(),
                "stock cs-pack {verb} failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        } else {
            assert!(
                output.status.success(),
                "cs-pack {verb} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
    let limits = Limits::default();
    let release = fs::read(store.join("channels/looks-validation.release")).unwrap();
    let release = ReleaseManifest::decode_zstd(&release, &limits).unwrap();
    let store = BlobStore::new(store, limits);
    let [published] = release.packages() else {
        panic!("expected one released package")
    };
    let manifest = PackageManifest::read(&store, published.manifest_hash).unwrap();
    assert_eq!(manifest.profile_api(), Some(PROFILE_API.major));

    // cs-pack release checked references against the full store before this profile-only read.
    let mut source = MemorySource::new().with_deferred_references();
    for asset in manifest
        .assets()
        .iter()
        .filter(|asset| asset.id.as_str().starts_with(PROFILE_PREFIX))
    {
        source.insert(asset.id.as_str(), store.read_asset(asset).unwrap());
    }
    let table = manifest
        .assets()
        .iter()
        .find(|asset| asset.id.as_str() == "tables/looks.cstbl")
        .expect("expected compiled looks table in the release");
    assert_eq!((table.kind, table.role), (AssetKind::Table, Role::Client));
    (load_profile(&source, package), store.read_asset(table).unwrap())
}
