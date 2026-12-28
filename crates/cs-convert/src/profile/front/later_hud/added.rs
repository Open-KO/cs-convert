//! MAP-198F (Q-2425, Q-2432, Q-2447): the later client's windows that the look has none of, which the step adds with a
//! column of the later window table: the alliance and the clan window at `status`'s place, drawn only with it, and the
//! ranking board, centred.

use toml::{Table, Value};

/// Where an added window opens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// At `status`'s place, with its styles and slide, and drawn only with it.
    Status,
    /// Centred, for both nations.
    Centre,
}

/// One added window: its name as the engine binds it, its column and place, whether the engine declares its keys, the
/// social profile with its values (given the string ID prefix of its layout's literals), and the pages it is shown in
/// the stead of.
pub(super) struct Added {
    pub(super) window: &'static str,
    pub(super) column: usize,
    pub(super) place: Place,
    pub(super) declared: fn() -> bool,
    pub(super) values: fn(&Table, &str) -> Option<Table>,
    pub(super) replaces: &'static [&'static str],
}

fn alliance_values(social: &Table, _: &str) -> Option<Table> {
    super::alliance::with_window(social)
}

fn clan_values(social: &Table, _: &str) -> Option<Table> {
    super::clan::with_window(social)
}

pub(super) const ADDED: [Added; 3] = [
    Added {
        window: super::alliance::ALLIANCE,
        column: super::alliance::COLUMN,
        place: Place::Status,
        declared: super::alliance::declared,
        values: alliance_values,
        replaces: &["alliance_leader", "alliance_member"],
    },
    Added {
        window: super::clan::CLAN,
        column: super::clan::COLUMN,
        place: Place::Status,
        declared: super::clan::declared,
        values: clan_values,
        replaces: &["clan", "clan_alt"],
    },
    Added {
        window: super::ranking::RANKING_BOARD,
        column: super::ranking::COLUMN,
        place: Place::Centre,
        declared: super::ranking::declared,
        values: super::ranking::with_window,
        replaces: &[],
    },
];

/// The window the added ones open in the place of, and whose later layout they are drawn with.
pub(super) const STATUS: &str = "status";
pub(super) const SOCIAL_FILE: &str = "profile/social.toml";
/// The later layouts' group that holds every control but the close button; the paths of the windows' values are
/// those on the root once it is lifted.
pub(super) const GROUP: &str = "group";
pub(super) const CLOSE: &str = "btn_close";

pub(super) fn added(window: &str) -> Option<&'static Added> {
    ADDED.iter().find(|added| added.window == window)
}

pub(super) fn program_text(id: u32) -> Value {
    Value::String(format!("ko.text.{id}"))
}

pub(super) fn record(fields: &[(&str, &str)]) -> Table {
    fields
        .iter()
        .map(|(key, path)| ((*key).to_owned(), Value::String((*path).to_owned())))
        .collect()
}

/// Every control path `value` names, string IDs left out; a tab's value is a control of `status`, and a class
/// picture's suffix is part of a name.
fn paths(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(path) if !path.starts_with("ko.") => out.push(path.clone()),
        Value::Table(table) => {
            for (key, value) in table {
                if key == "tabs" {
                    out.extend(value.as_table().into_iter().flat_map(|tabs| tabs.keys().cloned()));
                } else if key != "suffix" {
                    paths(value, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| paths(item, out)),
        _ => {}
    }
}

/// The window's controls as the rewritten layout has them: what `value` names, the renamed fields and the others.
pub(super) fn controls_after(value: &Value, renames: &[(&str, &str)], fields: &[&str]) -> Vec<String> {
    let mut names = Vec::new();
    paths(value, &mut names);
    names.extend(renames.iter().map(|(_, to)| (*to).to_owned()));
    names.extend(fields.iter().map(|field| (*field).to_owned()));
    names.sort();
    names.dedup();
    names
}

/// The same controls as paths in the later layout before it is rewritten: under [`GROUP`], by their old names.
pub(super) fn controls_before(value: &Value, renames: &[(&str, &str)], fields: &[&str]) -> Vec<String> {
    controls_after(value, renames, fields)
        .into_iter()
        .map(|path| {
            if path == CLOSE {
                return path;
            }
            let (first, rest) = path
                .split_once('/')
                .map_or((path.as_str(), None), |(first, rest)| (first, Some(rest)));
            let first = renames
                .iter()
                .find(|(_, to)| *to == first)
                .map_or(first, |(from, _)| *from);
            match rest {
                Some(rest) => format!("{GROUP}/{first}/{rest}"),
                None => format!("{GROUP}/{first}"),
            }
        })
        .collect()
}

/// The entry of a centred window, before its layouts.
pub(super) fn centred() -> Table {
    Table::from_iter([("place".to_owned(), Value::String("centre".into()))])
}

/// The registry entry: `base` (`status`'s, its place, styles and slide, or [`centred`]) with the later layouts by
/// nation.
pub(super) fn registry_entry(base: &Table, layouts: impl IntoIterator<Item = (u32, String)>) -> Value {
    let mut entry = base.clone();
    entry.insert(
        "layout".into(),
        Value::Table(
            layouts
                .into_iter()
                .map(|(nation, id)| (nation.to_string(), Value::String(id)))
                .collect(),
        ),
    );
    Value::Table(entry)
}

/// A layout with a node at each of `paths`: a text for the IDs in `texts`, a window for the others.
#[cfg(test)]
pub(super) fn layout_with(paths: &[String], texts: &[&str]) -> cs_formats::layout::LayoutNode {
    fn insert(children: &mut Vec<Value>, path: &[&str], texts: &[&str]) {
        let Some((first, rest)) = path.split_first() else {
            return;
        };
        let at = children
            .iter()
            .position(|child| child.get("id").and_then(Value::as_str) == Some(*first))
            .unwrap_or_else(|| {
                let mut node = Table::new();
                node.insert("id".into(), Value::String((*first).into()));
                node.insert("rect".into(), Value::Array(vec![Value::Integer(0); 4]));
                if rest.is_empty() && texts.contains(first) {
                    node.insert("kind".into(), Value::String("text".into()));
                    node.insert(
                        "font".into(),
                        toml::from_str::<Table>("role = \"ui\"\nsize = 9.0")
                            .unwrap()
                            .into(),
                    );
                    node.insert(
                        "text".into(),
                        toml::from_str::<Table>("literal = \"\"").unwrap().into(),
                    );
                } else {
                    node.insert("kind".into(), Value::String("window".into()));
                    node.insert("children".into(), Value::Array(Vec::new()));
                }
                children.push(Value::Table(node));
                children.len() - 1
            });
        if let Some(Value::Array(inner)) = children[at].get_mut("children") {
            insert(inner, rest, texts);
        }
    }
    let mut children = Vec::new();
    for path in paths {
        insert(&mut children, &path.split('/').collect::<Vec<_>>(), texts);
    }
    let mut root = Table::new();
    root.insert("kind".into(), Value::String("window".into()));
    root.insert("rect".into(), Value::Array(vec![Value::Integer(0); 4]));
    root.insert("children".into(), Value::Array(children));
    let mut file = Table::new();
    file.insert("format".into(), Value::Integer(1));
    file.insert(
        "design_size".into(),
        Value::Array(vec![Value::Integer(1024), Value::Integer(768)]),
    );
    file.insert("root".into(), Value::Table(root));
    cs_formats::layout::read(toml::to_string(&file).unwrap().as_bytes())
        .unwrap()
        .root
}
