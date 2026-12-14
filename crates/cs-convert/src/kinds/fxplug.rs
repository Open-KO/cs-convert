//! Stock joint-attached effect plugs (MAP-160).

use std::io;

use crate::index::DataFile;

use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::{
    coordinates::{model_direction, model_point},
    effects::{FxPlug, PlugBehaviour},
};
use serde::Serialize;
use serde_json::Value;

use crate::{
    asset::{Asset, Target},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
};

pub struct FxPlugFormat;

#[derive(Serialize)]
struct Plug {
    entry: Vec<Entry>,
}

#[derive(Serialize)]
struct Entry {
    effect: AssetId,
    joint: i32,
    offset: [f32; 3],
    direction: [f32; 3],
    scale: f32,
    show: &'static str,
    period: Option<u8>,
}

impl Format for FxPlugFormat {
    type Data = FxPlug;
    const KIND: &'static str = "n3fxplug";
    const EXTENSIONS: &'static [&'static str] = &["n3fxplug"];

    /// CONV-012 (Q-1567): effect plugs from the looks columns that name them (MAP-327). A full-client run adds the
    /// costume items' plugs (MAP-344, `references::table_roots`); characters name theirs as references.
    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        crate::looks::effect_plug_references(index)
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<FxPlug>> {
        let data = FxPlug::read(file)?;
        let references = data.entries.iter().map(|entry| entry.bundle.clone()).collect();
        let mut known_defects = Vec::new();
        if data.oversized_name || data.entries.iter().any(|entry| entry.oversized_name) {
            known_defects.push("ignored oversized effect plug name header".into());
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
        data: &FxPlug,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let mut entry = Vec::with_capacity(data.entries.len().min(16));
        if data.entries.len() > 16 {
            return Err(
                io::Error::new(io::ErrorKind::InvalidData, "effect plug has more than 16 entries").into(),
            );
        }
        for stock in &data.entries {
            let Some(effect) = bundle_id(context, &stock.bundle)? else {
                continue;
            };
            let (show, period) = match stock.behaviour {
                PlugBehaviour::Always => ("always", None),
                PlugBehaviour::Moving => ("moving", None),
                PlugBehaviour::Periodic => ("periodic", Some(6)),
            };
            entry.push(Entry {
                effect,
                joint: stock.joint,
                offset: model_point(stock.offset),
                direction: model_direction(stock.direction),
                scale: stock.scale,
                show,
                period,
            });
        }
        if entry.is_empty() {
            return Err("effect plug has no available bundle entries".into());
        }
        Ok(Converted {
            assets: vec![Asset {
                id: Target::EffectPlug.asset_id(source)?,
                kind: AssetKind::Effect,
                role: Role::Client,
                bytes: toml::to_string(&Plug { entry })?.into_bytes(),
            }],
            ..Converted::default()
        })
    }

    fn conversion_warnings(&self, _: &str, data: &FxPlug, context: &ConversionContext<'_>) -> Vec<String> {
        data.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| matches!(bundle_id(context, &entry.bundle), Ok(None)))
            .map(|(i, entry)| {
                format!(
                    "MAP-160: omitted entry {i} with unavailable bundle {:?}",
                    entry.bundle
                )
            })
            .collect()
    }

    fn inspect(&self, data: &FxPlug) -> FormatResult<Value> {
        Ok(crate::cli::effects::plug_value(data))
    }
}

fn bundle_id(context: &ConversionContext<'_>, name: &str) -> FormatResult<Option<AssetId>> {
    let Some(source) = context.resolve(name) else {
        return Ok(None);
    };
    if context
        .reference::<ko_formats::effects::FxBundle>(source)
        .is_none()
    {
        return Ok(None);
    }
    let id = Target::Effect.asset_id(source)?;
    Ok(context.package.and_then(|package| package.asset(&id)).map(|_| id))
}
