//! Inspection adapters for stock server map (`.smd`) and event script (`.evt`) files (CONV-002).

use std::{fmt::Write as _, io::Read, path::Path};

use ko_formats::server_maps::{
    Evt, EvtStatement, Smd,
    evt::{self, read_evt},
    smd::{self, read_smd},
};
use serde_json::{Value, json};

use crate::{
    index::{extension, open_data_file},
    plugin::FormatResult,
};

pub(super) fn inspect(key: &str, path: &Path) -> FormatResult<Option<Value>> {
    let value = match extension(key) {
        Some("smd") => {
            let bytes = read_capped(open_data_file(path)?, smd::MAX_BYTES)?;
            inspect_smd(&read_smd(&bytes)?)
        }
        Some("evt") => {
            let bytes = read_capped(open_data_file(path)?, evt::MAX_BYTES)?;
            inspect_evt(&read_evt(&bytes)?)
        }
        Some("toml")
            if matches!(
                key,
                "shops.toml"
                    | "shop_items.toml"
                    | "drop_tables.toml"
                    | "drop_entries.toml"
                    | "service_recipes.toml"
                    | "npc_menus.toml"
                    | "item_services.toml"
                    | "inventory_areas.toml"
                    | "form_choices.toml"
                    | "npc_combat.toml"
                    | "production.toml"
                    | "make_grade.toml"
                    | "make_weapon.toml"
                    | "make_defensive.toml"
                    | "make_code.toml"
            ) =>
        {
            let limit = cs_formats::table::SourceOptions::default().max_bytes;
            let file = open_data_file(path)?;
            if file.metadata()?.len() > limit as u64 {
                return Err("table source exceeds the engine size limit".into());
            }
            let bytes = read_capped(file, limit)?;
            if bytes.len() > limit {
                return Err("table source exceeds the engine size limit".into());
            }
            let source: toml::Table = toml::from_slice(&bytes)?;
            let rows = source
                .get("row")
                .and_then(toml::Value::as_array)
                .ok_or("expected table source rows")?;
            json!({"table": key.trim_end_matches(".toml"), "row_count": rows.len(), "rows": rows})
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn read_capped(input: impl Read, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn inspect_smd(smd: &Smd) -> Value {
    let min_height = smd.heights.iter().copied().reduce(f32::min);
    let max_height = smd.heights.iter().copied().reduce(f32::max);
    let non_empty_cells: Vec<Value> = smd
        .collision
        .cells
        .iter()
        .enumerate()
        .filter_map(|(index, cell)| {
            let cell = cell.as_deref()?;
            let cell_x = index.checked_rem(smd.collision.columns).unwrap_or(0);
            let cell_z = index.checked_div(smd.collision.columns).unwrap_or(0);
            Some(json!({
                "cell_x": cell_x,
                "cell_z": cell_z,
                "present_flag": cell.present_flag,
                "shape_ids": cell.shape_ids,
                "sub_cells": cell.sub_cells,
            }))
        })
        .collect();

    json!({
        "format": "smd",
        "grid_size": smd.grid_size,
        "grid_unit": smd.grid_unit,
        "map_width": smd.map_width,
        "map_length": smd.map_length,
        "heights": {
            "count": smd.heights.len(),
            "min": min_height,
            "max": max_height,
            "encoding": "rle_rows",
            "order": "rows by vz (0..n), columns by vx (0..n)",
            "rows": rle_height_rows(smd),
        },
        "collision": {
            "face_count": smd.collision.face_count(),
            "vertices": smd.collision.vertices,
            "columns": smd.collision.columns,
            "rows": smd.collision.rows,
            "non_empty_cells": non_empty_cells.len(),
            "cells": non_empty_cells,
        },
        "objects": smd.objects.iter().map(|object| json!({
            "nation": object.nation,
            "index": object.index,
            "kind": object.kind,
            "controlled_number": object.controlled_number,
            "status": object.status,
            "position": object.position(),
        })).collect::<Vec<_>>(),
        "tile_grid": {
            "encoding": "rle_rows",
            "order": "rows by tz (0..n), columns by tx (0..n)",
            "rows": rle_tile_rows(smd),
        },
        "respawn_areas": smd.respawn_areas.iter().map(|area| json!({
            "position": area.position(),
            "depth": area.depth,
            "width": area.width,
        })).collect::<Vec<_>>(),
        "warps": smd.warps.iter().map(|warp| json!({
            "id": warp.id,
            "group": warp.group(),
            "name": warp.name,
            "announcement": warp.announcement,
            "price": warp.price,
            "destination_zone": warp.destination_zone,
            "destination": warp.destination(),
            "radius": warp.radius,
            "nation": warp.nation,
        })).collect::<Vec<_>>(),
    })
}

fn rle_tile_rows(smd: &Smd) -> Vec<String> {
    let n = smd.grid_size;
    (0..n)
        .map(|tz| {
            let mut row = String::new();
            let mut tx = 0;
            while tx < n {
                let value = smd.tile(tx, tz).unwrap_or_default();
                let mut count = 1usize;
                while tx + count < n && smd.tile(tx + count, tz) == Some(value) {
                    count += 1;
                }
                if !row.is_empty() {
                    row.push(' ');
                }
                if count == 1 {
                    let _ = write!(row, "{value}");
                } else {
                    let _ = write!(row, "{value}*{count}");
                }
                tx += count;
            }
            row
        })
        .collect()
}

fn rle_height_rows(smd: &Smd) -> Vec<String> {
    let n = smd.grid_size;
    (0..n)
        .map(|vz| {
            let mut row = String::new();
            let mut vx = 0;
            while vx < n {
                let value = smd.height(vx, vz).unwrap_or_default();
                let bits = value.to_bits();
                let mut count = 1usize;
                while vx + count < n
                    && smd
                        .height(vx + count, vz)
                        .is_some_and(|next| next.to_bits() == bits)
                {
                    count += 1;
                }
                if !row.is_empty() {
                    row.push(' ');
                }
                if count == 1 {
                    let _ = write!(row, "{value}");
                } else {
                    let _ = write!(row, "{value}*{count}");
                }
                vx += count;
            }
            row
        })
        .collect()
}

fn inspect_evt(evt: &Evt) -> Value {
    let statement = |stmt: &EvtStatement| {
        json!({
            "line": stmt.line,
            "verb": stmt.verb,
            "args": stmt.args,
        })
    };
    json!({
        "format": "evt",
        "comment_count": evt.comment_count,
        "events": evt.events.iter().map(|event| json!({
            "id": event.id,
            "line": event.line,
            "closed": event.closed,
            "conditions": event.conditions.iter().map(statement).collect::<Vec<_>>(),
            "actions": event.actions.iter().map(statement).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_table_inspection_rejects_truncated_and_oversized_sources() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shops.toml");
        std::fs::write(&path, "[[row]\nid = 1").unwrap();
        assert!(inspect("shops.toml", &path).is_err());
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(cs_formats::table::SourceOptions::default().max_bytes as u64 + 1)
            .unwrap();
        let error = inspect("shops.toml", &path).unwrap_err();
        assert!(error.to_string().contains("size limit"));
    }
}
