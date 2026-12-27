//! MAP-198F `info_box` (Q-2401): the later information box's four tabs. All shows every line; State the lines for hit
//! points and mana lost and gained and for damage dealt; Item coins and items; System every other line. They need the
//! engine's HUD-109 keys `hud.info.groups` and `hud.info.tabs`: with an engine that does not declare them the tabs stay
//! out, as items 5 and 6 leave them.

use toml::{Table, Value};

/// The tabs, by button, and the groups each shows (none: every line).
const TABS: [(&str, &[&str]); 4] = [
    ("btn_all", &[]),
    ("btn_state", &["state"]),
    ("btn_item", &["item"]),
    ("btn_system", &["system"]),
];

/// The `state` group: HUD-022's lines and the damage line, by their string IDs.
const STATE: [&str; 6] = [
    "hud.vitals.hp_gained",
    "hud.vitals.hp_lost",
    "hud.vitals.hp_lost_from",
    "hud.vitals.mp_gained",
    "hud.vitals.mp_used",
    "hud.target.damaged",
];

/// The `item` group's texts: coins and items received, picked up, paid, spent, lost, sold and bought.
const ITEM_TEXTS: [u32; 17] = [
    6067, 6069, 6088, 6089, 6091, 6092, 6093, 6099, 7613, 7682, 7683, 7703, 16600, 43713, 43740, 43741, 43742,
];

/// MAP-198E item 6: the tabs' labels, should a button hold a Korean sample.
pub(super) const LABELS: [(&str, &str); 4] = [
    ("btn_all", "All"),
    ("btn_state", "State"),
    ("btn_item", "Item"),
    ("btn_system", "System"),
];

/// The engine keys the tabs need.
const KEYS: [&str; 2] = ["hud.info.groups", "hud.info.tabs"];

/// Whether the pinned engine declares the tabs' keys.
pub(super) fn declared() -> bool {
    cs_profile::engine::profile_schema()
        .is_ok_and(|schema| KEYS.iter().all(|key| schema.entry(key).is_some()))
}

fn strings(items: impl IntoIterator<Item = String>) -> Value {
    Value::Array(items.into_iter().map(Value::String).collect())
}

/// The `state` group's string IDs: HUD-022's, with the profile's own mana-set lines (`hud.vitals.mp_sets`).
fn state_strings(hud: &Table) -> Vec<String> {
    let mut ids: Vec<String> = STATE.iter().map(|id| (*id).to_owned()).collect();
    let sets = hud
        .get("vitals")
        .and_then(|vitals| vitals.get("mp_sets"))
        .and_then(Value::as_array);
    for set in sets.into_iter().flatten() {
        for key in ["gained", "used"] {
            if let Some(id) = set.get(key).and_then(Value::as_str)
                && !ids.iter().any(|seen| seen == id)
            {
                ids.push(id.to_owned());
            }
        }
    }
    ids
}

/// The `item` group's string IDs: each text as the engine string it binds (MAP-423) and as its `ko.text.` string.
fn item_strings() -> Vec<String> {
    let mut ids = Vec::new();
    for text in ITEM_TEXTS {
        for (key, id) in crate::strings::ITEM_TEXTS {
            if *id == text && !ids.iter().any(|seen| seen == key) {
                ids.push((*key).to_owned());
            }
        }
        ids.push(format!("ko.text.{text}"));
    }
    ids
}

/// MAP-198F (Q-2401): `hud` (the package's `hud.toml`) with the information box's groups and tabs.
pub(super) fn info_values(hud: &Table) -> Table {
    let mut hud = hud.clone();
    let groups = [("state", state_strings(&hud)), ("item", item_strings())]
        .into_iter()
        .map(|(name, ids)| {
            Value::Table(Table::from_iter([
                ("name".to_owned(), Value::String(name.to_owned())),
                ("strings".to_owned(), strings(ids)),
            ]))
        })
        .collect();
    let tabs = TABS
        .iter()
        .map(|(button, groups)| {
            Value::Table(Table::from_iter([
                ("button".to_owned(), Value::String((*button).to_owned())),
                (
                    "groups".to_owned(),
                    strings(groups.iter().map(|group| (*group).to_owned())),
                ),
            ]))
        })
        .collect();
    if let Some(info) = hud
        .entry("info")
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
    {
        info.insert("groups".into(), Value::Array(groups));
        info.insert("tabs".into(), Value::Array(tabs));
    }
    hud
}

/// `hud` without the tabs' values, for an information box that keeps the look's layout.
pub(super) fn without_info_values(hud: &mut Table) {
    if let Some(info) = hud.get_mut("info").and_then(Value::as_table_mut) {
        info.remove("groups");
        info.remove("tabs");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MAP-198F (Q-2401): four tabs, State and Item by their groups; the mana sets' own lines join State, and each item
    /// text is in Item under its engine string and its `ko.text.` string.
    #[test]
    fn map_198f_the_later_information_box_has_four_tabs() {
        let hud: Table = toml::from_str(
            "[vitals]\nmp_sets = [{ classes = [101], gained = 'hud.vitals.sp_gained', used = 'hud.vitals.sp_used' }]\n\
             [info]\nsnap = 10.0\n",
        )
        .unwrap();
        let mut values = info_values(&hud);
        let info = values["info"].as_table().unwrap();
        assert_eq!(info["snap"].as_float(), Some(10.0));
        let tabs = info["tabs"].as_array().unwrap();
        assert_eq!(tabs.len(), 4);
        assert!(tabs[0]["groups"].as_array().unwrap().is_empty());
        assert_eq!(tabs[3]["groups"].as_array().unwrap()[0].as_str(), Some("system"));
        let group = |name: &str| -> Vec<String> {
            info["groups"]
                .as_array()
                .unwrap()
                .iter()
                .find(|group| group["name"].as_str() == Some(name))
                .unwrap()["strings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_str().unwrap().to_owned())
                .collect()
        };
        let state = group("state");
        assert_eq!(state.len(), 8);
        assert!(state.contains(&"hud.vitals.sp_used".to_owned()));
        let item = group("item");
        for id in [
            "items.money.gained",
            "ko.text.6088",
            "items.shop.bought",
            "ko.text.43742",
        ] {
            assert!(item.contains(&id.to_owned()), "{id}");
        }
        without_info_values(&mut values);
        assert_eq!(values, hud);
    }
}
