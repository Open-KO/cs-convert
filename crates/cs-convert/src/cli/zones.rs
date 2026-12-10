//! Inspection adapters for stock zone formats (CONV-002).

use std::path::Path;

use ko_formats::{
    n3shape::{Shape, Track, Transform},
    zones::*,
};
use serde_json::{Value, json};

use crate::{
    index::{extension, open_data_file},
    plugin::{Format, FormatResult},
    sky::SkyFormat,
};

macro_rules! fields {
    ($data:expr; $($field:ident),+ $(,)?) => {{
        let record = $data;
        Value::Object([ $((stringify!($field).to_owned(), json!(record.$field))),+ ].into_iter().collect())
    }};
}

pub(super) fn inspect(key: &str, path: &Path) -> FormatResult<Option<Value>> {
    let read = || read_bytes(open_data_file(path)?);
    let value = match extension(key) {
        Some("tbl") if key == "zones.tbl" => {
            let table = ZonesTable::from_slice(&read()?)?;
            json!({
                "duplicate_rows": table.duplicate_rows, "trailing_bytes": table.trailing_bytes,
                "rows": table.rows.iter().map(|row| fields!(row;
                    full_zone_id, terrain_file, zone_check_name, colour_map_file, light_map_file,
                    placement_file, extra_collision_file, minimap_file, sky_file, show_enemy_players,
                    fixed_sun_hour, light_file, event_cell_file, npc_collision, area_sound_file,
                    view_distance_scale, flag_file, field_music_other, unused_music,
                    field_music_karus, town_music, object_effect_file, far_names, event_area_file,
                    monster_list_file,
                )).collect::<Vec<_>>(),
            })
        }
        Some("opd") => {
            let map = ObjectPlacement::from_slice(&read()?)?;
            json!({
                "header": header(map.header),
                "grid": map.grid.map(|grid| grid_value(grid, |cell| fields!(cell; cell_type, objects, faces))),
                "objects": map.objects.iter().map(|object| json!({
                    "object_kind": object.kind, "shape": shape(&object.shape),
                    "shape_bytes": object.shape_bytes,
                })).collect::<Vec<_>>(),
            })
        }
        Some("opdext") => {
            let map = ExtraCollision::from_slice(&read()?)?;
            json!({
                "header": header(map.header), "inner_version": map.inner_version,
                "grid": map.grid.map(|grid| grid_value(grid, |cell| fields!(cell; cell_type, version, faces))),
                "ordinary_face_count": map.ordinary_face_count,
            })
        }
        Some("opdsub") => {
            let effects = ObjectEffects::from_slice(&read()?)?;
            json!({
                "version": effects.version, "ignored_bytes": effects.ignored_bytes,
                "entries": effects.entries.iter().map(|entry| entry.as_ref().map(|effect|
                    fields!(effect; effect_file, offset, scale, rotation)
                )).collect::<Vec<_>>(),
            })
        }
        Some("gev") => json!({
            "cells": EventCells::from_slice(&read()?)?.0.iter().map(|cell| json!({
                "event_type": cell.event_type, "rect": rect(&cell.rect),
                "bounds_metres": cell.bounds_metres(),
            })).collect::<Vec<_>>(),
        }),
        Some("evtsub") => {
            let file = EventAreas::from_slice(&read()?)?;
            json!({
                "version": file.version, "areas": file.areas.iter().map(|area| json!({
                    "name": area.name, "event_type": area.event_type, "legacy_byte": area.legacy_byte,
                    "rect": rect(&area.rect), "bounds_metres": area.bounds_metres(),
                })).collect::<Vec<_>>(),
            })
        }
        Some("ens") => {
            let file = AreaSounds::from_slice(&read()?)?;
            json!({
                "version": file.version,
                "rows": file.rows.iter().map(|row| fields!(row;
                    name, row_id, loop_sounds, loop_intervals, point_sounds, point_intervals, music,
                )).collect::<Vec<_>>(),
                "areas": file.areas.iter().map(|area| json!({
                    "unused": area.unused, "row_id": area.row_id,
                    "rect": rect(&area.rect), "bounds_metres": area.bounds_metres(),
                })).collect::<Vec<_>>(),
            })
        }
        Some("glo") => {
            let file = ZoneLights::from_slice(&read()?)?;
            json!({
                "version": file.version,
                "lights": file.lights.iter().map(|light| {
                    let mut value = fields!(light; light_type, diffuse, specular, ambient,
                        position, direction, range, falloff, attenuation, inner_cone, outer_cone,
                        enabled, slot);
                    value["transform"] = transform(&light.transform);
                    value
                }).collect::<Vec<_>>(),
            })
        }
        Some("mob") => fields!(MonsterList::from_slice(&read()?)?; version, ids),
        Some("flag" | "gfo") => {
            let file = Flags::from_slice(&read()?)?;
            json!({
                "version": file.version, "ignored_bytes": file.ignored_bytes,
                "flags": file.flags.iter().map(|flag| json!({
                    "id": flag.id, "transform": transform(&flag.transform),
                    "texture": flag.texture, "texture_filename": flag.texture_filename(),
                    "cloth_type": flag.cloth_type,
                })).collect::<Vec<_>>(),
            })
        }
        Some("lst") => json!({ "bird_files": BirdList::from_slice(&read()?)?.0 }),
        Some("brd") => fields!(Bird::from_slice(&read()?)?; resource_name, pivot, radius, radius_y, speed),
        Some("n3sky") => SkyFormat.inspect(&Sky::from_slice(&read()?)?)?,
        // These references may name either an NTF container or a generic image.
        // The conversion registry retains its existing handling for both.
        Some("dxt")
            if std::iter::once(SNOW_TEXTURE)
                .chain(PETAL_TEXTURES)
                .any(|reference| reference.rsplit('/').next() == Some(key)) =>
        {
            match read_sky_image(&read()?)? {
                SkyImage::Bmp(image) | SkyImage::Tga(image) => json!({
                    "width": image.width, "height": image.height, "format": "RGBA8",
                    "premultiplied_alpha": image.premultiplied, "byte_len": image.rgba.len(),
                }),
                SkyImage::Dxt(record) => json!({
                    "name": record.name, "magic": record.magic, "version": record.version,
                    "format": format!("{:?}", record.format).to_ascii_uppercase(),
                    "has_mips": record.has_mips, "levels": record.levels.iter()
                        .map(|level| fields!(level.layout; width, height, byte_len)).collect::<Vec<_>>(),
                    "fallback_levels": record.fallback.iter()
                        .map(|level| fields!(level; width, height, byte_len)).collect::<Vec<_>>(),
                    "extra": record.extra.map(|level| fields!(level; width, height, byte_len)),
                }),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn header<V: serde::Serialize>(header: MapHeader<V>) -> Value {
    match header {
        MapHeader::Legacy { name } => json!({ "layout": "legacy", "map_name": name }),
        MapHeader::Current { version, names } => json!({
            "layout": "current", "version": version,
            "check_names": fields!(names; first, second, last),
        }),
    }
}

fn grid_value<C>(grid: Grid<C>, cell_value: impl Fn(&C) -> Value) -> Value {
    json!({
        "size": grid.size, "columns": grid.columns, "rows": grid.rows, "vertices": grid.vertices,
        "cells": grid.cells.iter().map(|cell| cell.as_deref().map(&cell_value)).collect::<Vec<_>>(),
    })
}

fn rect(rect: &TileRect) -> Value {
    fields!(rect; left, top, right, bottom)
}

fn transform(transform: &Transform) -> Value {
    fn track<const N: usize>(track: Option<&Track<N>>) -> Option<Value>
    where
        [f32; N]: serde::Serialize,
    {
        track.map(|track| fields!(track; keys_per_second, keys))
    }
    let mut value = fields!(transform; name, oversized_name, position, rotation, scale);
    value["position_track"] = json!(track(transform.position_track.as_ref()));
    value["rotation_track"] = json!(track(transform.rotation_track.as_ref()));
    value["scale_track"] = json!(track(transform.scale_track.as_ref()));
    value
}

fn shape(shape: &Shape) -> Value {
    json!({
        "transform": transform(&shape.transform),
        "collision_mesh": shape.collision_mesh, "climb_mesh": shape.climb_mesh,
        "parts": shape.parts.iter().map(|part| json!({
            "pivot": part.pivot, "mesh": part.mesh, "texture_fps": part.texture_fps,
            "textures": part.textures, "material": fields!(part.material; diffuse, ambient, specular,
                emissive, specular_power, colour_op, colour_arg1, colour_arg2, render_flags,
                source_blend, dest_blend),
        })).collect::<Vec<_>>(),
        "placement": fields!(&shape.placement; affiliation, event_id, event_type, npc_id,
            npc_state, fields_present),
    })
}
