use std::collections::{BTreeMap, btree_map::Entry};

use cs_formats::zone::{
    Area, AreaAction, AreaShape, Bird, Flag, Light, ObjectEffect, Rect, SoundArea, SoundSet, SoundSlot, Zone,
};
use cs_pack_core::{AssetKind, folder::AudioSource};
use ko_formats::{
    coordinates,
    zones::{self, AreaSounds, EventAreas, Flags, ObjectEffects, ZoneLights},
};

use crate::{
    asset::Target,
    cli::sound::{MappedSound, SoundFileFormat},
    index::extension,
    plugin::{ConversionContext, Format, FormatResult},
    report::{MissingReason, Report},
    texture::referenced_asset_id,
    writer::Package,
};

use super::{missing, resolve, warn};

const YELLOW: u32 = 0xff00_ffff;
const RED: u32 = 0xff00_00ff;

#[derive(Default)]
pub(super) struct Content {
    pub effects: Option<(String, ObjectEffects)>,
    pub areas: Option<(String, EventAreas)>,
    pub sounds: Option<(String, AreaSounds)>,
    pub lights: Option<(String, ZoneLights)>,
    pub flags: Option<(String, Flags)>,
    pub birds: Vec<(String, zones::Bird)>,
}

impl Content {
    pub fn references(&self) -> impl Iterator<Item = String> + '_ {
        self.flags
            .iter()
            .flat_map(|(_, flags)| {
                flags
                    .flags
                    .iter()
                    .filter(|flag| !flag.texture.is_empty())
                    .map(flag_texture)
            })
            .chain(self.birds.iter().map(|(_, bird)| bird.resource_name.clone()))
            .chain(self.effects.iter().flat_map(|(_, effects)| {
                effects
                    .entries
                    .iter()
                    .flatten()
                    .map(|effect| effect.effect_file.trim_end_matches(' '))
                    .filter(|path| {
                        !path.starts_with(' ')
                            && extension(path).is_some_and(|ext| ext.eq_ignore_ascii_case("fxb"))
                    })
                    .map(str::to_owned)
            }))
            .chain(self.sounds.iter().flat_map(|(_, sounds)| {
                sounds
                    .rows
                    .iter()
                    .flat_map(|row| row.loop_sounds.iter().chain(&row.point_sounds).chain(&row.music))
                    .filter_map(|name| sound_path(name))
            }))
    }

    pub fn convert(
        &self,
        row_id: u32,
        zone: &mut Zone,
        kept: &[Option<u32>],
        context: &ConversionContext<'_>,
        package: &Package,
        report: &mut Report,
    ) -> FormatResult<()> {
        if let Some((file, areas)) = &self.areas {
            let legacy = crate::terrain::reads_old_layout(context.index.version());
            zone.areas = event_areas(file, areas, row_id, legacy, report);
        }
        if let Some((file, input)) = &self.effects {
            zone.object_effects = object_effects(file, input, kept, context, package, report)?;
        }
        if let Some((file, input)) = &self.sounds {
            (zone.sound_sets, zone.sound_areas) = sounds(file, input, context, package, report)?;
        }
        if let Some((file, lights)) = &self.lights {
            zone.lights = lights
                .lights
                .iter()
                .enumerate()
                .filter_map(|(i, light)| {
                    if light.light_type != 1 {
                        warn(
                            report,
                            file,
                            format!("light {i} omitted because it is not a point light"),
                        );
                        return None;
                    }
                    Some(Light {
                        position: coordinates::point(light.transform.position),
                        diffuse: light.diffuse,
                        specular: light.specular,
                        ambient: light.ambient,
                        range: light.range,
                        attenuation: light.attenuation,
                    })
                })
                .collect();
        }
        if let Some((file, flags)) = &self.flags {
            for (i, flag) in flags.flags.iter().enumerate() {
                let (divisions, speed, amplitude) = match flag.cloth_type {
                    0 => (6, 0.02, 0.5),
                    1 => (12, 0.034, 0.5),
                    2 => (1, 0.0, 0.0),
                    n => (n / 4, 0.02, n as f32 / 100.0),
                };
                if !(1..=64).contains(&divisions) {
                    warn(
                        report,
                        file,
                        format!("flag {i} omitted because its cloth divisions are outside 1..=64"),
                    );
                    continue;
                }
                let texture =
                    referenced_asset_id(context, &flag_texture(flag), None)?.map(|id| id.to_string());
                let t = &flag.transform;
                zone.flags.push(Flag {
                    position: coordinates::point(t.position),
                    rotation: coordinates::quaternion(t.rotation),
                    scale: t.scale,
                    texture,
                    divisions: divisions as u8,
                    emblem_slot: flag
                        .id
                        .parse()
                        .ok()
                        .filter(|id| (1..=10).contains(id))
                        .unwrap_or(0),
                    is_static: flag.cloth_type == 2,
                    speed,
                    amplitude: -amplitude,
                    width: 3.31,
                    height: 1.82,
                    last_column_inset: 0.005,
                });
            }
        }
        for (file, bird) in &self.birds {
            let Some(shape) = context
                .resolve(&bird.resource_name)
                .filter(|key| extension(key) == Some("n3shape"))
            else {
                warn(report, file, "bird omitted because its shape is unavailable");
                continue;
            };
            zone.birds.push(Bird {
                shape: Target::Shape.asset_id(shape)?.to_string(),
                pivot: coordinates::point(bird.pivot),
                radius: bird.radius,
                radius_y: bird.radius_y,
                speed: -bird.speed,
                // Q-1045: the converted shape's front is already +Z (MAP-010's model frames).
                heading_offset: 0.0,
            });
            // The runtime plays the profile's audio.bird_sound for each bird (MAP-172).
        }
        Ok(())
    }

    pub fn count_references(&self, zone: &Zone, report: &mut Report) {
        if let Some((_, effects)) = &self.effects {
            let resolved = zone.object_effects.len();
            report.count_references(
                "zone.object_effect",
                resolved,
                effects.entries.iter().flatten().count() - resolved,
            );
        }
        let sets = &zone.sound_sets;
        if !sets.is_empty() {
            let loops = sets
                .iter()
                .flat_map(|set| &set.loops)
                .filter(|slot| slot.sound.is_some())
                .count();
            let points = sets
                .iter()
                .flat_map(|set| &set.points)
                .filter(|slot| slot.sound.is_some())
                .count();
            let music = sets.iter().filter(|set| set.music.is_some()).count();
            report.count_references("zone.area_loop_sound", loops, 4 * sets.len() - loops);
            report.count_references("zone.area_point_sound", points, 4 * sets.len() - points);
            report.count_references("zone.area_music", music, sets.len() - music);
        }
    }
}

fn object_effects(
    file: &str,
    input: &ObjectEffects,
    kept: &[Option<u32>],
    context: &ConversionContext<'_>,
    package: &Package,
    report: &mut Report,
) -> FormatResult<Vec<ObjectEffect>> {
    let mut effects = Vec::new();
    for (index, entry) in input.entries.iter().enumerate() {
        let Some(entry) = entry else {
            continue;
        };
        // An effect follows its object to the object's index in the zone. One whose object is left out has nowhere
        // to be drawn; until that is settled, its zone fails (Q-2303).
        let object = match kept.get(index) {
            Some(Some(object)) => *object,
            // 51d §3.5 (Q-2311): an effect whose own object is left out goes with it.
            Some(None) => {
                super::warn(
                    report,
                    file,
                    format!(
                        "Q-2311: placed object {index} is left out, and so is its object effect {:?}",
                        entry.effect_file
                    ),
                );
                continue;
            }
            None => return Err(format!("object effect {index} has no placed object").into()),
        };
        let path = &entry.effect_file;
        let Some(key) = resolve(context.index, path) else {
            missing(report, file, path, MissingReason::NotIndexed);
            continue;
        };
        if extension(key) != Some("fxb") {
            missing(report, file, path, MissingReason::UnsupportedFormat);
            continue;
        }
        let Ok(effect) = Target::Effect.asset_id(key) else {
            missing(report, file, path, MissingReason::FailedToConvert);
            continue;
        };
        if !package
            .asset(&effect)
            .is_some_and(|asset| asset.kind == AssetKind::Effect)
        {
            missing(report, file, path, MissingReason::FailedToConvert);
            continue;
        }
        effects.push(ObjectEffect {
            object,
            effect: effect.to_string(),
            offset: coordinates::point(entry.offset),
            scale: if entry.scale <= 0.0 { 1.0 } else { entry.scale },
            rotation: coordinates::quaternion(entry.rotation),
        });
    }
    Ok(effects)
}

fn flag_texture(flag: &zones::Flag) -> String {
    format!("misc/flag/{}", flag.texture_filename())
}

/// Event areas (51d §7). The legacy layout's areas convert for a version whose client reads it (CONV-061).
fn event_areas(file: &str, input: &EventAreas, id: u32, legacy: bool, report: &mut Report) -> Vec<Area> {
    if input.version.is_none() && !legacy {
        warn(report, file, "legacy event areas omitted");
        return Vec::new();
    }
    input
        .areas
        .iter()
        .enumerate()
        .map(|(i, area)| {
            if area.rect.left > area.rect.right || area.rect.top < area.rect.bottom {
                warn(report, file, format!("normalised event rectangle {i}"));
            }
            let [left, top, right, bottom] = area.bounds_metres().map(|v| v as f32);
            let code = area.event_type as u16;
            let (action, text, colour) = match code {
                30 => (AreaAction::Chat, 7642, YELLOW),
                31 => (AreaAction::Notice, 7643, YELLOW),
                32 => (AreaAction::Notice, 7644, YELLOW),
                35 => (AreaAction::Chat, 7645, 0),
                37 => (AreaAction::Chat, 7646, 0),
                38 | 39 => (AreaAction::Notice, 11619, YELLOW),
                42 => (AreaAction::Notice, 11618, RED),
                50 => (AreaAction::Notice, 11631, RED),
                _ => (AreaAction::None, 0, 0),
            };
            let mut area = Area {
                shape: AreaShape::Rectangle(Rect {
                    min: [left, -top],
                    max: [right, -bottom],
                }),
                action,
                code,
                colour,
                timing: if action == AreaAction::Notice {
                    [1.5, 3.0, 1.0]
                } else {
                    [0.0; 3]
                },
                keep_effect: matches!(code, 41 | 45),
                text: if text == 0 {
                    String::new()
                } else {
                    format!("ko.text.{text}")
                },
            };
            if (10101..=65533).contains(&code)
                && let Some(original) = place_text(id, code)
            {
                area.action = AreaAction::Notice;
                area.colour = YELLOW;
                area.timing = [0.5, 1.0, 1.0];
                area.text = format!("ko.zone.{id}.place.{code}");
                // MAP-136 (Q-1345): the string conversion writes the text with its first `/` as a line break.
                report.place_names.insert(area.text.clone(), original);
            }
            area
        })
        .collect()
}

pub(super) fn place_text(id: u32, code: u16) -> Option<u32> {
    let code = u32::from(code);
    Some(match id / 10 * 10 {
        10 | 30 => 12000 + code % 10000 % 100,
        20 | 40 => 12100 + code % 10000 % 200,
        210 => 12200 + code % 10000 % 2100,
        310 => 12300 + code % 20000,
        340 => 12902 + code % 12902,
        _ => return None,
    })
}

fn sounds(
    file: &str,
    input: &AreaSounds,
    context: &ConversionContext<'_>,
    package: &Package,
    report: &mut Report,
) -> FormatResult<(Vec<SoundSet>, Vec<SoundArea>)> {
    let mut ids = BTreeMap::new();
    let mut sets = Vec::with_capacity(input.rows.len());
    for (i, row) in input.rows.iter().enumerate() {
        if let Entry::Vacant(entry) = ids.entry(row.row_id) {
            entry.insert(u16::try_from(i)?);
        } else {
            warn(
                report,
                file,
                format!("duplicate sound row ID at entry {i}; areas use the first row"),
            );
        }
        let mut slots = |names: &[String; 4], intervals: [f32; 4]| {
            std::array::from_fn(|i| SoundSlot {
                sound: sound_asset(file, &names[i], context, package, report),
                interval: intervals[i],
            })
        };
        sets.push(SoundSet {
            loops: slots(&row.loop_sounds, row.loop_intervals),
            points: slots(&row.point_sounds, row.point_intervals),
            music: row
                .music
                .as_deref()
                .and_then(|name| sound_asset(file, name, context, package, report)),
        });
    }
    let mut areas = Vec::new();
    for (i, area) in input.areas.iter().enumerate() {
        let Some(&set) = ids.get(&area.row_id) else {
            warn(
                report,
                file,
                format!("sound area {i} omitted because its sound row is missing"),
            );
            continue;
        };
        let [left, top, right, bottom] = area.bounds_metres().map(|v| v as f32);
        if left > right {
            warn(
                report,
                file,
                format!("sound area {i} omitted because its x bounds are reversed"),
            );
            continue;
        }
        areas.push(SoundArea {
            rect: Rect {
                min: [left, 1.0 - bottom],
                max: [right, 1.0 - top],
            },
            set,
        });
    }
    Ok((sets, areas))
}

fn sound_path(name: &str) -> Option<String> {
    let name = name.trim_end_matches(' ');
    (!name.is_empty() && !name.eq_ignore_ascii_case("none")).then(|| format!("snd/{name}"))
}

fn sound_asset(
    file: &str,
    name: &str,
    context: &ConversionContext<'_>,
    package: &Package,
    report: &mut Report,
) -> Option<String> {
    let path = sound_path(name)?;
    let Some(key) = resolve(context.index, &path).filter(|key| key.starts_with("snd/")) else {
        missing(report, file, &path, MissingReason::NotIndexed);
        return None;
    };
    if !extension(key).is_some_and(|ext| SoundFileFormat::EXTENSIONS.contains(&ext)) {
        missing(report, file, &path, MissingReason::UnsupportedFormat);
        return None;
    }
    let encoded = MappedSound::new(context.index, key)
        .ok()
        .filter(|source| {
            package
                .asset(&source.id)
                .is_some_and(|asset| matches!(asset.kind, AssetKind::Sound | AssetKind::Music))
        })
        .and_then(|source| AudioSource::resolve(&source.id, false).ok().flatten())
        .map(|(_, id)| id.to_string());
    if encoded.is_none() {
        missing(report, file, &path, MissingReason::FailedToConvert);
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{index::ClientIndex, plugin::RegisteredFormat};

    const TEXTS: &str = "data/texts_us.tbl";

    /// 51d §7.1: version, count, then name, event type and tile rectangle per area.
    fn event_file(types: &[i16]) -> Vec<u8> {
        let mut bytes = vec![1_u8];
        bytes.extend((types.len() as i32).to_le_bytes());
        for (i, kind) in types.iter().enumerate() {
            bytes.extend([0_u8; 80]);
            bytes.extend(kind.to_le_bytes());
            let at = i as i32 * 10;
            for tile in [at, at + 5, at + 5, at] {
                bytes.extend(tile.to_le_bytes());
            }
        }
        bytes
    }

    /// 51g §1: a two-column text table under the table obfuscation.
    fn text_table(rows: &[(u32, &str)]) -> Vec<u8> {
        let mut bytes: Vec<_> = [2_u32, 6, 7, rows.len() as u32]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        for (id, text) in rows {
            bytes.extend(id.to_le_bytes());
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.bytes());
        }
        let mut key = 0x0816_u16;
        for byte in &mut bytes {
            *byte ^= (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(*byte))
                .wrapping_mul(0x6081)
                .wrapping_add(0x1608);
        }
        bytes
    }

    /// MAP-136 (Q-1345): place-name areas are notices whose strings carry the stock text 51d §7.3 computes, the
    /// first `/` a line break; a text the table lacks is empty and reported; a zone without a formula gets `none`.
    #[test]
    fn map_136_place_names_are_written_with_the_first_slash_as_a_line_break() {
        let input = EventAreas::from_slice(&event_file(&[10101, 10102, 30])).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let areas = event_areas("zone/sample.evtsub", &input, 211, false, &mut report);
        assert_eq!(areas[0].action, AreaAction::Notice);
        assert_eq!(areas[0].timing, [0.5, 1.0, 1.0]);
        assert_eq!(areas[0].text, "ko.zone.211.place.10101");
        assert_eq!(areas[1].text, "ko.zone.211.place.10102");
        assert_eq!(areas[2].text, "ko.text.7642");
        assert!(report.warnings.is_empty());
        let mut other = Report::new(Default::default(), Default::default(), BTreeMap::new());
        let none = event_areas("zone/sample.evtsub", &input, 500, false, &mut other);
        assert_eq!(none[0].action, AreaAction::None);
        assert!(none[0].text.is_empty());
        assert!(other.place_names.is_empty());

        // Zone 21: text 12200 + 10101 mod 10000 mod 2100 = 12301.
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        let path = directory.path().join(TEXTS);
        std::fs::write(
            &path,
            text_table(&[(7642, "Chat"), (12301, "Upper {town}/Lower/End")]),
        )
        .unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let parsed = BTreeMap::from([(
            TEXTS.to_owned(),
            RegisteredFormat::read(
                &crate::strings::StringsFormat,
                TEXTS,
                std::fs::File::open(path).unwrap().into(),
            )
            .unwrap(),
        )]);
        let context = ConversionContext {
            index: &index,
            parsed: &parsed,
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut package = Package::default();
        crate::strings::write(
            &context,
            Default::default(),
            false,
            Default::default(),
            &mut report,
            &mut package,
        )
        .unwrap();
        let asset = package.asset(&"strings/en/ko.toml".parse().unwrap()).unwrap();
        let table = cs_formats::strings::parse_source("en", "ko", &asset.bytes).unwrap();
        let text = |id: &str| table.entries[id].to_string();
        assert_eq!(text("ko.zone.211.place.10101"), "Upper {{town}}<br>Lower/End");
        assert_eq!(text("ko.zone.211.place.10102"), "");
        assert_eq!(text("ko.text.12302"), "");
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("text 12302 is absent"))
        );
    }
}
