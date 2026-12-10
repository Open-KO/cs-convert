use std::io;

use crate::{
    n3vmesh::invalid,
    tbl::{Cell, Column, Table},
    text::decode_cp949,
};

#[derive(Debug, PartialEq)]
pub struct ZonesTable {
    pub rows: Vec<ZoneRow>,
    pub duplicate_rows: usize,
    pub trailing_bytes: usize,
}

#[derive(Debug, PartialEq)]
pub struct ZoneRow {
    pub full_zone_id: u32,
    pub terrain_file: String,
    pub zone_check_name: String,
    pub colour_map_file: String,
    pub light_map_file: String,
    pub placement_file: String,
    pub extra_collision_file: String,
    pub minimap_file: String,
    pub sky_file: String,
    pub show_enemy_players: i32,
    pub fixed_sun_hour: i32,
    pub light_file: String,
    pub event_cell_file: String,
    pub npc_collision: i32,
    pub area_sound_file: String,
    pub view_distance_scale: f32,
    pub flag_file: String,
    pub field_music_other: u32,
    pub unused_music: u32,
    pub field_music_karus: u32,
    pub town_music: u32,
    pub object_effect_file: String,
    pub far_names: i32,
    pub event_area_file: String,
    pub monster_list_file: String,
}

pub const ZONE_COLUMNS: [Column; 25] = {
    use Column::*;
    [
        U32, String, String, String, String, String, String, String, String, I32, I32, String, String, I32,
        String, F32, String, U32, U32, U32, U32, String, I32, String, String,
    ]
};

impl ZonesTable {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let table = Table::from_slice(bytes)?;
        if table.columns != ZONE_COLUMNS {
            return Err(invalid("unexpected Zones.tbl column schema"));
        }
        let rows = table
            .rows
            .into_values()
            .map(ZoneRow::read)
            .collect::<io::Result<_>>()?;
        Ok(Self {
            rows,
            duplicate_rows: table.duplicate_rows,
            trailing_bytes: table.trailing_bytes,
        })
    }
}

impl ZoneRow {
    fn read(cells: Vec<Cell>) -> io::Result<Self> {
        use Cell::{F32, I32, String, U32};
        let [
            U32(full_zone_id),
            String(terrain_file),
            String(zone_check_name),
            String(colour_map_file),
            String(light_map_file),
            String(placement_file),
            String(extra_collision_file),
            String(minimap_file),
            String(sky_file),
            I32(show_enemy_players),
            I32(fixed_sun_hour),
            String(light_file),
            String(event_cell_file),
            I32(npc_collision),
            String(area_sound_file),
            F32(view_distance_scale),
            String(flag_file),
            U32(field_music_other),
            U32(unused_music),
            U32(field_music_karus),
            U32(town_music),
            String(object_effect_file),
            I32(far_names),
            String(event_area_file),
            String(monster_list_file),
        ] = cells.as_slice()
        else {
            return Err(invalid("unexpected Zones.tbl row schema"));
        };
        if !view_distance_scale.is_finite() {
            return Err(invalid("non-finite Zones.tbl view distance"));
        }
        fn text(bytes: &[u8]) -> io::Result<std::string::String> {
            decode_cp949(bytes)
                .map(|s| s.into_owned())
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        }
        Ok(Self {
            full_zone_id: *full_zone_id,
            terrain_file: text(terrain_file)?,
            zone_check_name: text(zone_check_name)?,
            colour_map_file: text(colour_map_file)?,
            light_map_file: text(light_map_file)?,
            placement_file: text(placement_file)?,
            extra_collision_file: text(extra_collision_file)?,
            minimap_file: text(minimap_file)?,
            sky_file: text(sky_file)?,
            show_enemy_players: *show_enemy_players,
            fixed_sun_hour: *fixed_sun_hour,
            light_file: text(light_file)?,
            event_cell_file: text(event_cell_file)?,
            npc_collision: *npc_collision,
            area_sound_file: text(area_sound_file)?,
            view_distance_scale: *view_distance_scale,
            flag_file: text(flag_file)?,
            field_music_other: *field_music_other,
            unused_music: *unused_music,
            field_music_karus: *field_music_karus,
            town_music: *town_music,
            object_effect_file: text(object_effect_file)?,
            far_names: *far_names,
            event_area_file: text(event_area_file)?,
            monster_list_file: text(monster_list_file)?,
        })
    }
}
