mod program;

pub use program::write_program;

use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};

use cs_convert::{
    asset::{Asset, Target},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, DeviationNote, Format, FormatResult, Parsed, Registry},
};
use cs_formats::texture::{
    self, ColorSpace, Metadata, Payload, PixelFormat, Supercompression, TextureInfo, TextureShape,
    WriteTexture,
};
use cs_pack_core::{AssetKind, Role};
use serde_json::json;

struct Demo;

struct DemoData {
    color: u8,
    refs: Vec<String>,
    custom_suffix: bool,
    invalid_output: bool,
    deviation: bool,
}

impl Format for Demo {
    type Data = DemoData;

    const KIND: &'static str = "demo";
    const EXTENSIONS: &'static [&'static str] = &["demo"];

    fn roots(&self, _index: &ClientIndex) -> Vec<String> {
        vec![r"DATA\START.DEMO".into()]
    }

    fn read(&self, file: File) -> FormatResult<Parsed<DemoData>> {
        let mut text = String::new();
        file.take(1025).read_to_string(&mut text)?;
        if text.len() > 1024 {
            return Err("demo file is too large".into());
        }
        let mut lines = text.lines();
        let color = lines
            .next()
            .and_then(|line| line.parse().ok())
            .ok_or("invalid demo color")?;
        let mut data = DemoData {
            color,
            refs: Vec::new(),
            custom_suffix: false,
            invalid_output: false,
            deviation: false,
        };
        let mut known_defects = Vec::new();
        for line in lines {
            match line.split_once(' ').unwrap_or((line, "")) {
                ("ref", value) => data.refs.push(value.to_owned()),
                ("warn", value) => known_defects.push(value.to_owned()),
                ("custom", "") => data.custom_suffix = true,
                ("invalid-output", "") => data.invalid_output = true,
                ("deviation", "") => data.deviation = true,
                _ => return Err("invalid demo directive".into()),
            }
        }
        Ok(Parsed {
            references: data.refs.clone(),
            data,
            known_defects,
        })
    }

    fn convert(
        &self,
        source: &str,
        data: &DemoData,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let linked = data
            .refs
            .iter()
            .filter_map(|name| context.reference::<DemoData>(name))
            .next();
        let pixel = [data.color, linked.map_or(0, |entry| entry.color), 0, 255];
        let mut bytes = texture::write(&WriteTexture {
            info: TextureInfo {
                width: 1,
                height: 1,
                shape: TextureShape::D2,
                payload: Payload::Native(PixelFormat::Rgba8),
                color_space: ColorSpace::Srgb,
                color_primaries: 1,
                premultiplied_alpha: false,
                metadata: Metadata::default(),
            },
            supercompression: Supercompression::None,
            levels: &[&pixel],
            global_data: &[],
        })?;
        if data.invalid_output {
            bytes.clear();
        }
        let id = if data.custom_suffix {
            "extra/custom.demo-asset".parse()?
        } else {
            Target::Texture.asset_id(source)?
        };
        let deviations = data
            .deviation
            .then(|| DeviationNote {
                requirement: "DEMO-001".into(),
                reason: "synthetic deviation".into(),
            })
            .into_iter()
            .collect();
        Ok(Converted {
            assets: vec![Asset {
                id,
                kind: AssetKind::Texture,
                role: Role::Client,
                bytes,
            }],
            deviations,
        })
    }

    fn inspect(&self, data: &DemoData) -> FormatResult<serde_json::Value> {
        Ok(json!({ "color": data.color, "references": data.refs }))
    }
}

pub fn invoke(client: &Path, out: &Path, args: &[&str]) -> (u8, String, String) {
    run([
        "cs-convert".as_ref(),
        "convert".as_ref(),
        "--client".as_ref(),
        client.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ]
    .into_iter()
    .chain(args.iter().map(std::ffi::OsStr::new)))
}

pub fn run(args: impl IntoIterator<Item = impl Into<std::ffi::OsString> + Clone>) -> (u8, String, String) {
    let mut registry = Registry::default();
    registry.register(Demo).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cs_convert::cli::run(&registry, args, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

pub fn files(root: &Path, entries: impl IntoIterator<Item = (&'static str, &'static str)>) {
    for (relative, text) in entries {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}
