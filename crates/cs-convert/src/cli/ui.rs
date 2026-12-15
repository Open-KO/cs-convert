//! CONV-002 inspection for stock layouts, scene inputs and the M4 client tables.

use std::path::Path;

use ko_formats::{
    camera::{Camera, RotationTrack},
    light::Light,
    n3shape::Track,
    tables::{
        Rows,
        creation::CreationTable,
        items::{ItemBaseTable, ItemExtensionTable},
        texts::TextTable,
        uis::{COLUMN_COUNT, UiTable},
    },
    ui::{Control, Layout, Node},
};
use serde_json::{Value, json};

#[cfg(test)]
use ko_formats::ui::RootKind;

use crate::{
    index::{extension, open_data_file},
    layout::root_kind,
    plugin::FormatResult,
};

macro_rules! fields {
    ($data:expr; $($field:ident),+ $(,)?) => {{
        let record = $data;
        Value::Object([$( (stringify!($field).to_owned(), json!(&record.$field)) ),+].into_iter().collect())
    }};
}

/// `adapted`: a table rewritten into the 1534 layout from another version's (CONV-061, CONV-070), read in place of
/// the file.
pub(super) fn inspect(key: &str, path: &Path, adapted: Option<&[u8]>) -> FormatResult<Option<Value>> {
    let open = || super::open_table(path, adapted);
    let value = match (extension(key), key) {
        (Some("uif"), _) => {
            let layout = Layout::read_as(open_data_file(path)?, root_kind(key))?;
            json!({
                "node_count": layout.root.preorder().count(),
                "root": node(&layout.root),
            })
        }
        (Some("n3camera"), _) => camera(&Camera::read(open_data_file(path)?)?),
        (Some("n3light"), _) => light(&Light::read(open_data_file(path)?)?),
        (
            Some("tbl"),
            "skill_magic_main_us.tbl"
            | "skill_magic_1.tbl"
            | "skill_magic_2.tbl"
            | "skill_magic_3.tbl"
            | "skill_magic_4.tbl"
            | "skill_magic_6.tbl"
            | "skill_magic_7.tbl"
            | "skill_magic_9.tbl",
        ) => {
            let table = ko_formats::tbl::Table::read(open()?)?;
            json!({
                "requirements": ["MAP-480", "MAP-507"],
                "columns": table.columns.len(),
                "row_count": table.rows.len(),
                "duplicate_rows": table.duplicate_rows,
                "trailing_bytes": table.trailing_bytes,
                "first_id": table.rows.first_key_value().map(|(id, _)| id),
                "last_id": table.rows.last_key_value().map(|(id, _)| id),
            })
        }
        (Some("tbl"), "uis_us.tbl") => table(
            &UiTable::read(open()?)?,
            COLUMN_COUNT,
            |row| fields!(row; nation, paths),
        ),
        (Some("tbl"), "texts_us.tbl") => table(&TextTable::read(open()?)?, 2, |row| fields!(row; id, text)),
        (Some("tbl"), "newchrvalue.tbl") => table(
            &CreationTable::read(open()?)?,
            20,
            |row| fields!(row; key, race_name, stats, free_points, right_hand, left_hand, body_items),
        ),
        (Some("tbl"), "item_org_us.tbl") => {
            let items = ItemBaseTable::read(open()?)?;
            let mut value = table(&items, 39, |row| {
                let mut value = fields!(row;
                    item_id, extension_table, name, description, unused, shop_filter, model_resource,
                    icon_resource, attack_sound, struck_sound, item_kind, robe, wear_position, race,
                    class, damage, attack_interval, reach, weight, durability, price, sale_kind,
                    armour_class, stacking, use_skill, element_effect, level_min, level_max, rank,
                    title, required_stats, shop_group, grade, national_point_price, fixed_shop_slot
                );
                value["reachable_key"] = json!(row.has_reachable_key());
                value["variant_set"] = json!(row.variant_set());
                value
            });
            value["kept_rows"] = json!(items.kept_rows().count());
            value
        }
        (Some("tbl"), _) if item_extension(key) => table(&ItemExtensionTable::read(open()?)?, 53, |row| {
            fields!(row;
                extension_id, name, owning_base_item, designer_note, weapon_effect, model_resource,
                icon_resource, variant_kind, damage, attack_interval_percent, hit_rate, evasion_rate,
                durability, price_multiplier, armour_class, weapon_defence, elemental_damage,
                health_drain, mana_damage, mana_drain, physical_repel, grade_addend, bonus_stats,
                resistances, skill_or_grade, unused, level, rank, title, required_stats
            )
        }),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn item_extension(key: &str) -> bool {
    key.strip_prefix("item_ext_")
        .and_then(|name| name.strip_suffix("_us.tbl"))
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
}

fn table<R>(table: &Rows<R>, columns: usize, row_value: impl FnMut(&R) -> Value) -> Value {
    json!({
        "columns": columns,
        "rows_read": table.rows_read(),
        "duplicate_rows": table.duplicate_rows,
        "trailing_bytes": table.trailing_bytes,
        "rows": table.rows.iter().map(row_value).collect::<Vec<_>>(),
    })
}

fn node(record: &Node) -> Value {
    let mut value = fields!(record;
        name, version, id, region, drag_rect, style, role_index, tooltip_text, open_sound,
        close_sound, texture_residency
    );
    value["type_code"] = json!(record.control.type_code());
    value["children"] = json!(record.children.iter().map(node).collect::<Vec<_>>());
    let (kind, tail) = match &record.control {
        Control::Window => ("window", Value::Null),
        Control::Button {
            click_rect,
            hover_sound,
            click_sound,
        } => (
            "button",
            json!({ "click_rect": click_rect, "hover_sound": hover_sound, "click_sound": click_sound }),
        ),
        Control::Static { click_sound } => ("static", json!({ "click_sound": click_sound })),
        Control::Progress => ("progress", Value::Null),
        Control::Image {
            texture,
            uv,
            frame_rate,
        } => (
            "image",
            json!({ "texture": texture, "uv": uv, "frame_rate": frame_rate }),
        ),
        Control::ScrollBar => ("scroll_bar", Value::Null),
        Control::Text {
            font,
            color,
            text,
            text_had_errors,
            line_spacing,
        } => (
            "text",
            json!({
                "font": font.as_ref().map(|font| fields!(font; face, point_size, flags)),
                "color": color, "text": text, "text_had_errors": text_had_errors, "line_spacing": line_spacing,
            }),
        ),
        Control::TrackBar => ("track_bar", Value::Null),
        Control::Entry {
            click_sound,
            typing_sound,
        } => (
            "entry",
            json!({ "click_sound": click_sound, "typing_sound": typing_sound }),
        ),
        Control::HotArea { kind } => ("hot_area", json!({ "kind": kind })),
        Control::Tooltip {
            click_sound,
            omitted_tail,
        } => (
            "tooltip",
            json!({ "click_sound": click_sound, "omitted_tail": omitted_tail }),
        ),
        Control::List { font } => (
            "list",
            json!({
                "font": font.as_ref().map(|font| fields!(font; face, point_size, color, bold, italic)),
            }),
        ),
        Control::Tree => ("tree", Value::Null),
        Control::TreeNode => ("tree_node", Value::Null),
        Control::FrameBar => ("frame_bar", Value::Null),
        Control::Flash {
            uninterpreted,
            movie,
            uv,
        } => (
            "flash",
            json!({ "uninterpreted": uninterpreted, "movie": movie, "uv": uv }),
        ),
    };
    if let Some(byte) = record.version_3_byte {
        value["version_3_byte"] = json!(byte);
    }
    value["kind"] = json!(kind);
    value["tail"] = tail;
    value
}

fn track<const N: usize>(track: &Track<N>) -> Value
where
    [f32; N]: serde::Serialize,
{
    fields!(track; keys_per_second, keys)
}

fn camera(camera: &Camera) -> Value {
    let mut value = fields!(camera; name, eye, rotation, up, look_at, fog_enabled, fog_color);
    value["eye_track"] = json!(camera.eye_track.as_ref().map(track));
    value["rotation_track"] = match &camera.rotation_track {
        None => Value::Null,
        Some(RotationTrack::LookAt(keys)) => json!({ "kind": "look_at", "track": track(keys) }),
        Some(RotationTrack::Quaternion(keys)) => json!({ "kind": "quaternion", "track": track(keys) }),
    };
    value["scale_track"] = json!(camera.scale_track.as_ref().map(track));
    value["lens"] = fields!(&camera.lens; field_of_view, near_plane, far_plane);
    value["cached"] =
        fields!(&camera.cached; eye, look_at, up, aspect, view, inverse_view, projection, frustum);
    value["cached"]["viewport"] = fields!(&camera.cached.viewport; x, y, width, height, min_depth, max_depth);
    value
}

fn light(light: &Light) -> Value {
    let mut value = fields!(light;
        diffuse, specular, ambient, position, direction, range, falloff, attenuation, inner_cone,
        outer_cone, enabled, slot
    );
    let mut transform = fields!(&light.transform; name, position, rotation, scale);
    transform["position_track"] = json!(light.transform.position_track.as_ref().map(track));
    transform["rotation_track"] = json!(light.transform.rotation_track.as_ref().map(track));
    transform["scale_track"] = json!(light.transform.scale_track.as_ref().map(track));
    value["transform"] = transform;
    value["light_type"] = json!(light.light_type as u32);
    value
}

#[cfg(test)]
mod tests;
