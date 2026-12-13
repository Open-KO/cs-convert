//! Registry, input index and folder-package pipeline for cs-convert.

#[path = "kinds/animation.rs"]
pub mod animation;
pub mod asset;
#[path = "kinds/character.rs"]
pub mod character;
pub mod cli;
#[path = "kinds/effect.rs"]
pub mod effect;
mod effects_table;
#[path = "kinds/fxplug.rs"]
pub mod fxplug;
#[path = "kinds/glow.rs"]
mod glow;
pub mod index;
#[path = "kinds/items.rs"]
pub mod items;
#[path = "kinds/layout.rs"]
pub mod layout;
#[path = "kinds/looks.rs"]
pub mod looks;
#[path = "kinds/mesh.rs"]
pub mod mesh;
#[path = "kinds/part.rs"]
pub mod part;
#[path = "kinds/plug.rs"]
pub mod plug;
pub mod plugin;
pub mod report;
#[path = "kinds/skeleton.rs"]
pub mod skeleton;
#[path = "kinds/skin.rs"]
pub mod skin;
#[path = "kinds/sky.rs"]
pub mod sky;
#[path = "kinds/strings.rs"]
pub mod strings;
#[path = "kinds/terrain.rs"]
pub mod terrain;
#[path = "kinds/texture.rs"]
pub mod texture;

#[path = "kinds/collision.rs"]
pub mod collision;
#[path = "kinds/shape.rs"]
pub mod shape;

mod pipeline;
mod profile;
mod program_text;
mod raw_table;
mod references;
mod server;
#[cfg(test)]
mod test_support;
pub mod verify;
mod writer;
mod zone;

pub mod studio;

pub use ko_formats;

/// The registry of every stock format `cs-convert` reads, as the command line and the studio use it.
pub fn stock_registry() -> plugin::FormatResult<plugin::Registry> {
    let mut registry = plugin::Registry::default();
    registry.cover_all_by_default();
    mesh::register(&mut registry)?;
    terrain::register(&mut registry)?;
    effect::register(&mut registry)?;
    cli::audio::register_audio(&mut registry)?;
    registry.register(texture::TextureFormat)?;
    registry.register(skeleton::SkeletonFormat)?;
    registry.register(animation::AnimationFormat)?;
    registry.register(character::CharacterFormat)?;
    registry.register(looks::LooksFormat)?;
    registry.register(part::PartFormat)?;
    registry.register(plug::PlugFormat)?;
    registry.register(skin::CollisionSkinFormat)?;
    registry.register(skin::SkinSetFormat)?;
    registry.register(sky::SkyFormat)?;
    layout::register(&mut registry)?;
    registry.register(strings::StringsFormat)?;
    registry.register(collision::CollisionFormat)?;
    registry.register(shape::ShapeFormat::with_part_meshes(shape::ProgressivePartMeshes))?;
    Ok(registry)
}

/// ARCH-043: the profile API version the ko1534 profile states. The pinned engine (98e2c1ae) implements 1.28, whose
/// only addition is `client.window_icon` (PLAT-013, Q-1567); the KO profile leaves that key unset and stays at 1.27,
/// which the pinned engine still loads (same major, older minor).
pub const PROFILE_API_TARGET: cs_profile::ApiVersion = cs_profile::ApiVersion { major: 1, minor: 27 };
const _: () = assert!(
    PROFILE_API_TARGET.major == cs_profile::PROFILE_API.major
        && PROFILE_API_TARGET.minor <= cs_profile::PROFILE_API.minor
);

#[doc(hidden)]
pub mod server_zone_test_support {
    pub use crate::server::zones::{
        ArrivalKind, ClientZoneData, ZoneNumbering, ZonesOutput, kept_template_keys, verify,
    };
    use std::{
        collections::{BTreeMap, BTreeSet},
        path::Path,
    };

    use ko_formats::server_export::ServerExport;

    use crate::plugin::FormatResult;

    /// Exercise zone mapping independently of the converter CLI. `still_templates`: the template keys whose looks
    /// row has `turns` false (MAP-255, Q-1574).
    pub fn convert_zones_for_test(
        export: &ServerExport,
        server_dir: &Path,
        zones: &ZoneNumbering,
        client_zones: &BTreeMap<u16, ClientZoneData<'_>>,
        kept_templates: &BTreeSet<u32>,
        still_templates: &BTreeSet<u32>,
    ) -> FormatResult<ZonesOutput> {
        crate::server::zones::convert(
            export,
            zones,
            server_dir,
            client_zones,
            kept_templates,
            &BTreeSet::new(),
            still_templates,
            &Default::default(),
            None,
        )
    }
}
