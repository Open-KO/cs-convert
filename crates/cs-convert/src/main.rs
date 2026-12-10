use std::{
    io::{self, Write},
    process::ExitCode,
};

fn main() -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let mut registry = cs_convert::plugin::Registry::default();
    registry.cover_all_by_default();
    let registered = cs_convert::mesh::register(&mut registry)
        .and_then(|()| cs_convert::terrain::register(&mut registry))
        .and_then(|()| cs_convert::effect::register(&mut registry))
        .and_then(|()| cs_convert::cli::audio::register_audio(&mut registry))
        .and_then(|()| registry.register(cs_convert::texture::TextureFormat))
        .and_then(|()| registry.register(cs_convert::skeleton::SkeletonFormat))
        .and_then(|()| registry.register(cs_convert::animation::AnimationFormat))
        .and_then(|()| registry.register(cs_convert::character::CharacterFormat))
        .and_then(|()| registry.register(cs_convert::looks::LooksFormat))
        .and_then(|()| registry.register(cs_convert::part::PartFormat))
        .and_then(|()| registry.register(cs_convert::plug::PlugFormat))
        .and_then(|()| registry.register(cs_convert::skin::CollisionSkinFormat))
        .and_then(|()| registry.register(cs_convert::skin::SkinSetFormat))
        .and_then(|()| registry.register(cs_convert::sky::SkyFormat))
        .and_then(|()| cs_convert::layout::register(&mut registry))
        .and_then(|()| registry.register(cs_convert::strings::StringsFormat))
        .and_then(|()| registry.register(cs_convert::collision::CollisionFormat))
        .and_then(|()| {
            registry.register(cs_convert::shape::ShapeFormat::with_part_meshes(
                cs_convert::shape::ProgressivePartMeshes,
            ))
        });
    if let Err(error) = registered {
        let _ = writeln!(stderr, "cs-convert: {error}");
        return ExitCode::FAILURE;
    }
    cs_convert::cli::run(&registry, std::env::args_os(), &mut stdout, &mut stderr).into()
}
