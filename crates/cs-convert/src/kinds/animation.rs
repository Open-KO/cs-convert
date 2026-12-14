//! MAP-063 animation clips. The stock slot stays the clip index.

use crate::index::DataFile;

use cs_formats::character::{Clip, ClipEvent, ClipTable, EventKind, LoopMode, clips::MAX_LABEL_BYTES};
use cs_pack_core::{AssetKind, Role};
use ko_formats::n3anim::AnimationTable;
use serde_json::{Value, json};

use crate::{
    asset::{Asset, Target},
    index::ClientIndex,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
};

pub struct AnimationFormat;

impl Format for AnimationFormat {
    type Data = AnimationTable;
    const KIND: &'static str = "n3anim";
    const EXTENSIONS: &'static [&'static str] = &["n3anim"];

    fn roots(&self, _index: &ClientIndex) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = AnimationTable::read(file)?;
        let mut known_defects = Vec::new();
        if data.clips.iter().any(|clip| clip.blend_flags & !1 != 0) {
            known_defects.push("ignored blend flag bits above bit 0 as on stock load".into());
        }
        for (index, clip) in data.clips.iter().enumerate() {
            if clip.name.len() > MAX_LABEL_BYTES || clip.name.chars().any(char::is_control) {
                known_defects.push(format!(
                    "clip_{index} label adjusted to meet engine limits (no control characters, at most {MAX_LABEL_BYTES} bytes)"
                ));
            }
        }
        Ok(Parsed {
            data,
            references: Vec::new(),
            known_defects,
        })
    }

    fn convert(
        &self,
        source: &str,
        data: &Self::Data,
        _context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        Ok(Converted {
            assets: vec![Asset {
                id: Target::Clips.asset_id(source)?,
                kind: AssetKind::Animation,
                role: Role::Client,
                bytes: map_clips(data)?.to_toml().into_bytes(),
            }],
            ..Converted::default()
        })
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        let clips: Vec<_> = data
            .clips
            .iter()
            .map(|clip| {
                json!({
                    "unused": clip.unused,
                    "start": clip.start,
                    "end": clip.end,
                    "rate": clip.rate,
                    "trail": clip.trail,
                    "sound": clip.sound,
                    "blend_time": clip.blend_time,
                    "blend_flags": clip.blend_flags,
                    "hit": clip.hit,
                    "name": clip.name,
                })
            })
            .collect();
        Ok(json!({"kind": Self::KIND, "clip_count": clips.len(), "clips": clips}))
    }
}

/// Build an engine clip table in stock slot order, preserving the stored display labels.
pub fn map_clips(data: &AnimationTable) -> FormatResult<ClipTable> {
    let clips = data
        .clips
        .iter()
        .enumerate()
        .map(|(index, stock)| {
            let mut clip = Clip::new(format!("clip_{index}"), stock.start, stock.end);
            let mut label = stock.name.clone();
            label.retain(|character| !character.is_control());
            label.truncate(label.floor_char_boundary(MAX_LABEL_BYTES));
            clip.label = Some(label);
            clip.rate = stock.rate;
            clip.blend_time = stock.blend_time;
            if stock.blend_flags & 1 != 0 {
                clip.loop_mode = LoopMode::PauseBlend;
            }
            for (kind, frame) in [
                (EventKind::Sound0, stock.sound[0]),
                (EventKind::Sound1, stock.sound[1]),
                (EventKind::Hit0, stock.hit[0]),
                (EventKind::Hit1, stock.hit[1]),
            ] {
                if frame > 0.0 {
                    clip.events.push(ClipEvent { kind, frame });
                }
            }
            let [start, end] = stock.trail;
            if start != end {
                clip.events.extend([
                    ClipEvent {
                        kind: EventKind::TrailStart,
                        frame: start,
                    },
                    ClipEvent {
                        kind: EventKind::TrailEnd,
                        frame: end,
                    },
                ]);
            }
            clip
        })
        .collect();
    Ok(ClipTable::new(clips)?)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cs_formats::character::{EventKind, LoopMode, clips};

    use super::AnimationFormat;
    use crate::test_support::{Client, Parsed, n3::clip};

    /// MAP-063: one clip per record in order, `clip_<index>` with the stored name as `label`; start, end, rate and
    /// blend time copied; `pause_blend` for blend-flag bit 0, else `wrap`; sound and hit events for frames above 0;
    /// the trail events when the window is not empty. The stock reader and the registered format.
    #[test]
    fn map_063_clip_table_from_n3anim() {
        let mut bytes = 3_i32.to_le_bytes().to_vec();
        clip(
            &mut bytes,
            [0.0, 6.0, 15.0, 0.0, 4.0, 2.0, -1.0, 0.25],
            1,
            [0.0, 11.0],
            b"Motion",
        );
        clip(
            &mut bytes,
            [8.0, 5.0, 0.0, 7.0, 7.0, 0.0, 3.0, 0.0],
            8,
            [1.0, 0.0],
            b"Pose",
        );
        clip(
            &mut bytes,
            [1.0, 2.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.5],
            3,
            [0.0; 2],
            b"Third",
        );
        let client = Client::new();
        client.file("demo/clips.n3anim", bytes);
        let index = client.index();
        let mut parsed = Parsed::default();
        parsed.read(&index, &AnimationFormat, "demo/clips.n3anim");
        let (converted, _) = parsed
            .convert(&index, &AnimationFormat, "demo/clips.n3anim", &BTreeMap::new())
            .unwrap();
        assert_eq!(converted.assets[0].id.as_str(), "demo/clips.csclips");
        let table = clips::parse(&converted.assets[0].bytes).unwrap();
        assert_eq!(table.clips().len(), 3);

        let a = table.get(0).unwrap();
        assert_eq!((a.name.as_str(), a.label.as_deref()), ("clip_0", Some("Motion")));
        assert_eq!([a.start, a.end, a.rate, a.blend_time], [0.0, 6.0, 15.0, 0.25]);
        assert_eq!(a.loop_mode, LoopMode::PauseBlend);
        assert_eq!(
            a.events
                .iter()
                .map(|event| (event.kind, event.frame))
                .collect::<Vec<_>>(),
            [
                (EventKind::Sound0, 2.0),
                (EventKind::Hit1, 11.0),
                (EventKind::TrailStart, 0.0),
                (EventKind::TrailEnd, 4.0)
            ]
        );
        let b = table.get(1).unwrap();
        assert_eq!((b.name.as_str(), b.label.as_deref()), ("clip_1", Some("Pose")));
        assert_eq!(b.loop_mode, LoopMode::Wrap);
        assert_eq!(
            b.events
                .iter()
                .map(|event| (event.kind, event.frame))
                .collect::<Vec<_>>(),
            [(EventKind::Sound1, 3.0), (EventKind::Hit0, 1.0)]
        );
        let c = table.get(2).unwrap();
        assert_eq!(
            (c.name.as_str(), c.loop_mode, c.blend_time),
            ("clip_2", LoopMode::PauseBlend, 0.5)
        );
        assert!(c.events.is_empty());
    }
}
