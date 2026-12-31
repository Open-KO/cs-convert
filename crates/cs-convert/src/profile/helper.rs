//! MAP-700–721, MAP-875–879 (MAP-550's help topics are written with the other §28 tables in `profile::npc`).
use std::collections::{BTreeMap, BTreeSet};

use cs_pack_core::{AssetKind, Role};
use ko_formats::{tables::texts::TextTable, tbl::Cell, text::decode_cp949_lossy};
use toml::{Table, Value};

use crate::{
    asset::ValidatedAsset,
    plugin::{ConversionContext, FormatResult},
    raw_table::Sources,
    report::{Report, Warning, WarningClass},
    writer::Package,
};

use super::skill_tables::package_rows;

mod chat;
mod ui;

/// Q-2018: the held information box follow values the pinned engine does not take.
pub(crate) use ui::waiting as hud_waiting;
mod world;

type Strings = BTreeMap<String, String>;

pub(crate) fn omit_asset(key: &str) -> bool {
    matches!(
        key.rsplit('/').next(),
        Some(
            "co_help_us.uif"
                | "co_notice_us.uif"
                | "co_map_note_us.uif"
                | "co_map_note_1024_us.uif"
                | "cmdlist_dxt_us.dxt"
        )
    )
}

pub(crate) const END_IMAGES: [[&str; 2]; 2] = [
    ["ui/endingdisplay01.dxt", "ui/endingdisplay02.dxt"],
    ["ui/endingdisplay03.dxt", "ui/endingdisplay04.dxt"],
];
const NOTE_IMAGES: [&str; 4] = [
    "ui/mark_memo.dxt",
    "ui/mark_mob.dxt",
    "ui/mark_flag.dxt",
    "ui/mark_knight.dxt",
];
const NPC_IMAGES: [&str; 2] = ["ui/mark_npc.dxt", "ui/mark_npc_select.dxt"];
const ARROWS: [&str; 4] = [
    "misc/recastobject/arrow1.dxt",
    "misc/recastobject/arrow2.dxt",
    "misc/recastobject/arrow3.dxt",
    "misc/recastobject/arrow4.dxt",
];

pub(crate) fn textures() -> impl Iterator<Item = &'static str> {
    END_IMAGES
        .into_iter()
        .flatten()
        .chain(NOTE_IMAGES)
        .chain(NPC_IMAGES)
        .chain(ARROWS)
}

pub(crate) fn has_sources(raw: &Sources, package: &Package) -> FormatResult<bool> {
    for name in [
        "ui_help",
        "help_large_class",
        "help_medium_class",
        "help_small_class",
        "faq",
        "npcmopmap_info",
        "tiptable",
        "caption",
    ] {
        if raw.table(name).is_some() {
            return Ok(true);
        }
    }
    ui::has_windows(package)
}

pub(crate) fn write(
    raw: &Sources,
    context: &ConversionContext<'_>,
    strings: &mut Strings,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let pages = help_pages(raw, strings);
    let (map_pages, opening) = world::pages(package)?;
    let finds = world::finds(raw, strings, report);
    let quests = package_rows(package, "quests")?
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_integer))
        .collect();
    let tips = tips(raw, &quests, strings, report);
    let scenes = scenes(raw, strings, report);
    for (name, rows) in [
        ("help_pages", pages),
        ("world_map_pages", map_pages),
        ("world_map_finds", finds),
        ("tips", tips),
        ("story_scenes", scenes),
    ] {
        report.helper_rows.insert(name, rows.len());
        if !rows.is_empty() {
            emit(
                package,
                &format!("tables/{name}.toml"),
                AssetKind::Table,
                &record([("row", array(rows))]),
            )?;
        }
    }
    chat::write_tables(context.index, raw, strings, report, package)?;
    // MAP-583 (Q-2619, Q-2622): the messages read the client's texts as renumbered and filled for 1.264 and 1.298.
    let client = crate::strings::client_texts(context);
    let texts = client.as_ref().map(crate::strings::ClientTexts::table);
    ui::write_messages(texts, strings, report);
    ui::write_hud_strings(texts, strings, report);
    ui::write(context, strings, report, package, opening)
}

fn record<const N: usize>(fields: [(&str, Value); N]) -> Table {
    fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

fn array<T: Into<Value>>(items: impl IntoIterator<Item = T>) -> Value {
    Value::Array(items.into_iter().map(Into::into).collect())
}

fn emit(package: &mut Package, path: &str, kind: AssetKind, doc: &Table) -> FormatResult<()> {
    package.add(vec![ValidatedAsset::toml(path, kind, Role::Client, doc)?])
}

fn issue(report: &mut Report, file: &str, class: WarningClass, reason: impl Into<String>) {
    report.warnings.insert(Warning {
        file: file.into(),
        class,
        reason: reason.into(),
    });
}

fn stock_text(row: &[Cell], col: usize, key: String, strings: &mut Strings) -> Value {
    let text = match row.get(col - 1) {
        Some(Cell::String(bytes)) => crate::strings::escape_braces(&decode_cp949_lossy(bytes)),
        _ => String::new(),
    };
    strings.insert(key.clone(), text);
    key.into()
}

fn ensure_text(texts: Option<&TextTable>, strings: &mut Strings, report: &mut Report, id: u32) {
    if !texts.is_some_and(|texts| texts.rows.iter().any(|row| row.id == id)) {
        strings.insert(format!("ko.text.{id}"), String::new());
        // Q-2120: with no text table at all, one line names it (the front end's, the same line).
        if texts.is_none() {
            issue(
                report,
                "data/texts_us.tbl",
                WarningClass::Absent,
                crate::profile::front::NO_TEXT_TABLE,
            );
            return;
        }
        issue(
            report,
            "data/texts_us.tbl",
            WarningClass::Absent,
            format!("MAP-499A: text {id} is absent"),
        );
    }
}

fn rows<'a>(raw: &'a Sources, name: &str) -> impl Iterator<Item = (u32, &'a [Cell])> {
    raw.table(name)
        .into_iter()
        .flat_map(|table| &table.rows)
        .map(|(&id, row)| (id, row.as_slice()))
}

fn help_pages(raw: &Sources, strings: &mut Strings) -> Vec<Table> {
    rows(raw, "ui_help")
        .map(|(id, row)| {
            record([
                ("id", i64::from(id).into()),
                (
                    "title",
                    stock_text(row, 2, format!("ko.help.{id}.title"), strings),
                ),
                ("body", stock_text(row, 3, format!("ko.help.{id}.body"), strings)),
            ])
        })
        .collect()
}

fn tips(raw: &Sources, quests: &BTreeSet<i64>, strings: &mut Strings, report: &mut Report) -> Vec<Table> {
    let mut ids = BTreeSet::new();
    let mut result = Vec::new();
    for (key, row) in rows(raw, "tiptable") {
        let [
            _,
            Cell::String(_),
            Cell::String(body),
            Cell::I32(low),
            Cell::I32(high),
            Cell::I32(exp_low),
            Cell::I32(exp_high),
            Cell::I32(quest),
            Cell::I32(state),
            Cell::U32(id),
        ] = row
        else {
            issue(
                report,
                "data/tiptable_us.tbl",
                WarningClass::KnownDefect,
                format!("MAP-876: malformed source row {key}"),
            );
            continue;
        };
        let skip = |report: &mut Report, reason| {
            issue(
                report,
                "data/tiptable_us.tbl",
                WarningClass::KnownDefect,
                format!("MAP-876: source row {key} omitted: {reason}"),
            )
        };
        if *low < 0 || *high < *low || *high > i32::from(u16::MAX) || exp_high.max(&0) < exp_low.max(&0) {
            skip(report, "invalid level or experience bounds");
            continue;
        }
        let mut tip = record([
            ("id", i64::from(*id).into()),
            ("levels", array([*low, *high].map(i64::from))),
            (
                "experience",
                array([*exp_low, *exp_high].map(|value| i64::from(value.max(0)))),
            ),
        ]);
        if *quest != -1 {
            let Some(status) = ["available", "active", "done", "ready"].get(*state as usize) else {
                skip(report, "unknown quest state");
                continue;
            };
            if !quests.contains(&i64::from(*quest)) {
                skip(report, "quest reference unavailable");
                continue;
            }
            tip.insert(
                "quest".into(),
                record([("quest", i64::from(*quest).into()), ("status", (*status).into())]).into(),
            );
        }
        if !ids.insert(*id) {
            skip(report, "duplicate tip ID");
            continue;
        }
        tip.insert(
            "title".into(),
            stock_text(row, 2, format!("ko.tip.{id}.title"), strings),
        );
        let decoded = decode_cp949_lossy(body);
        let lines = decoded
            .split('|')
            .filter(|line| !line.is_empty())
            .take(3)
            .enumerate()
            .map(|(i, line)| {
                let key = format!("ko.tip.{id}.{i}");
                strings.insert(key.clone(), crate::strings::escape_braces(line));
                key
            });
        tip.insert("lines".into(), array(lines));
        result.push(tip);
    }
    result
}

fn scenes(raw: &Sources, strings: &mut Strings, report: &mut Report) -> Vec<Table> {
    let Some(table) = raw.table("caption") else {
        return Vec::new();
    };
    let groups = [(10, 400), (20, 300), (210, 700), (710, 500), (720, 600)];
    let outside = table
        .rows
        .keys()
        .filter(|&&id| !groups.iter().any(|&(_, first)| (first..first + 20).contains(&id)))
        .count();
    if outside > 0 {
        issue(
            report,
            "data/caption_us.tbl",
            WarningClass::KnownDefect,
            format!("MAP-878: {outside} captions outside scene ranges omitted"),
        );
    }
    groups
        .into_iter()
        .map(|(zone, first)| {
            let captions = table.rows.range(first..first + 20).filter_map(|(&id, row)| {
                if let [_, Cell::String(_), Cell::F32(start), Cell::F32(end)] = row.as_slice()
                    && start.is_finite()
                    && end.is_finite()
                    && *start >= 0.0
                    && end > start
                {
                    return Some(record([
                        ("text", stock_text(row, 2, format!("ko.caption.{id}"), strings)),
                        ("start", f64::from(*start).into()),
                        ("end", f64::from(*end).into()),
                    ]));
                }
                issue(
                    report,
                    "data/caption_us.tbl",
                    WarningClass::KnownDefect,
                    format!("MAP-878: invalid caption {id} omitted"),
                );
                None
            });
            record([
                ("id", i64::from(zone).into()),
                ("captions", array(captions)),
                ("music", 20034.into()),
                ("music_volume", 0.8.into()),
                ("music_fade", 3.0.into()),
                ("top_visible", 30.into()),
            ])
        })
        .collect()
}

/// MAP-701 (Q-1797): the world map's unused cultivation page, `Group_cultivation_new_old`, which no page row names
/// and the stock client never shows (51t section 6), written hidden wherever it is.
pub(crate) fn hide_cultivation(node: &mut cs_formats::layout::LayoutNode) {
    if node.id.eq_ignore_ascii_case("Group_cultivation_new_old") {
        node.hidden = true;
    }
    for child in &mut node.children {
        hide_cultivation(child);
    }
}

/// The registry windows that draw the world map, and the registry's file.
const MAP_WINDOWS: [&str; 3] = ["world_map", "world_map_1280", "world_map_1600"];
const REGISTRY: &str = "profile/ui/windows.toml";

/// MAP-701 (Q-1797): a world map layout's page groups that are drawn though no `world_map_pages` row names them, so
/// that nothing ever hides them: the root's groups as large as the map that hold only pictures and areas.
fn shown_unnamed_pages(root: &cs_formats::layout::LayoutNode, named: &BTreeSet<String>) -> Vec<String> {
    use cs_formats::layout::NodeKind;
    let size = |rect: [i32; 4]| (rect[2] - rect[0], rect[3] - rect[1]);
    let (width, height) = size(root.rect);
    root.children
        .iter()
        .filter(|group| {
            let (w, h) = size(group.rect);
            matches!(group.kind, NodeKind::Window { .. })
                && !group.hidden
                && w * 10 >= width * 9
                && h * 10 >= height * 9
                && group
                    .children
                    .iter()
                    .any(|child| matches!(child.kind, NodeKind::Image { .. }))
                && group
                    .children
                    .iter()
                    .all(|child| matches!(child.kind, NodeKind::Image { .. } | NodeKind::Area { .. }))
                && !named.contains(&group.id.to_ascii_lowercase())
        })
        .map(|group| group.id.clone())
        .collect()
}

/// The chat room window and its title's background (Q-2478).
const ROOM: &str = "room";
const ROOM_TITLE_BACKGROUND: &str = "img_room_name_bg";

/// The layouts the registry's `windows` draw, for every nation and width.
fn window_layouts(registry: &Table, windows: &[&str]) -> BTreeSet<String> {
    let mut layouts = BTreeSet::new();
    for entry in windows.iter().filter_map(|window| registry.get(*window)) {
        match entry.get("layout") {
            Some(Value::String(id)) => {
                layouts.insert(id.clone());
            }
            Some(Value::Table(nations)) => {
                layouts.extend(nations.values().filter_map(Value::as_str).map(str::to_owned));
            }
            _ => {}
        }
        let widths = entry
            .get("place")
            .and_then(|place| place.get("by_width"))
            .and_then(Value::as_array);
        layouts.extend(
            widths
                .into_iter()
                .flatten()
                .filter_map(|row| row.get("layout")?.as_str())
                .map(str::to_owned),
        );
    }
    layouts
}

/// Writes every shown control `id` below `node` hidden; whether there was one.
fn hide_by_id(node: &mut cs_formats::layout::LayoutNode, id: &str) -> bool {
    let mut hid = false;
    for child in &mut node.children {
        if child.id.eq_ignore_ascii_case(id) && !child.hidden {
            child.hidden = true;
            hid = true;
        }
        hid |= hide_by_id(child, id);
    }
    hid
}

/// The world map's group of area glows, the helper file whose links name each glow, and where the links are in it.
const MAP_GLOWS: &str = "Group_select";
const HELPER_FILE: &str = "profile/ui/helper.toml";
const MAP_LINKS: [&str; 3] = ["hlp", "world_map", "links"];

/// MAP-701: a world map's area glows that no link names, which nothing would ever hide, written hidden; returns their
/// ids.
fn hide_unlinked_glows(root: &mut cs_formats::layout::LayoutNode, linked: &BTreeSet<String>) -> Vec<String> {
    let mut hidden = Vec::new();
    for group in root
        .children
        .iter_mut()
        .filter(|child| child.id.eq_ignore_ascii_case(MAP_GLOWS))
    {
        let prefix = group.id.to_ascii_lowercase();
        for glow in &mut group.children {
            if !glow.hidden && !linked.contains(&format!("{prefix}/{}", glow.id.to_ascii_lowercase())) {
                glow.hidden = true;
                hidden.push(glow.id.clone());
            }
        }
    }
    hidden
}

/// MAP-701: the area glows of a world map that are drawn though no link names them.
fn shown_unlinked_glows(root: &cs_formats::layout::LayoutNode, linked: &BTreeSet<String>) -> Vec<String> {
    root.children
        .iter()
        .filter(|child| child.id.eq_ignore_ascii_case(MAP_GLOWS))
        .flat_map(|group| group.children.iter().map(move |glow| (group, glow)))
        .filter(|(group, glow)| {
            !glow.hidden && !linked.contains(&format!("{}/{}", group.id, glow.id).to_ascii_lowercase())
        })
        .map(|(_, glow)| glow.id.clone())
        .collect()
}

/// The glows `hlp.world_map.links` names, as paths from the map's root, in lower case.
fn linked_glows(package: &Package) -> FormatResult<BTreeSet<String>> {
    let Some(file) = package.peek(HELPER_FILE) else {
        return Ok(BTreeSet::new());
    };
    let doc: Table = toml::from_slice(&file.bytes)?;
    let links = MAP_LINKS
        .iter()
        .try_fold(&Value::Table(doc.clone()), |value, key| value.get(*key))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(links
        .iter()
        .filter_map(|link| link.get("highlight")?.as_str())
        .map(str::to_ascii_lowercase)
        .collect())
}

/// Q-2478, once every layout is written: the chat room's title background is hidden in every look's room layouts.
/// MAP-701 (Q-1797), then, for each world map layout of the registry in every look: the area
/// glows no link names are written hidden, and a report line names each page group of [`shown_unnamed_pages`] and
/// each glow still drawn with no link.
pub(crate) fn settle_layouts(package: &mut Package, report: &mut Report) -> FormatResult<()> {
    let Some(registry) = package.peek(REGISTRY) else {
        return Ok(());
    };
    let registry: Table = toml::from_slice(&registry.bytes)?;
    let named: BTreeSet<String> = package_rows(package, "world_map_pages")?
        .iter()
        .filter_map(|row| row.get("group")?.as_str())
        .map(str::to_ascii_lowercase)
        .collect();
    // Q-2478: the room's title background, which the stock clients hide whenever the window shows.
    for id in window_layouts(&registry, &[ROOM]) {
        let Some(asset) = package.peek(&id) else {
            continue;
        };
        let mut parsed = cs_formats::layout::read(&asset.bytes)?;
        if hide_by_id(&mut parsed.root, ROOM_TITLE_BACKGROUND) {
            let (kind, role) = (asset.kind, asset.role);
            package.replace(ValidatedAsset::new(crate::asset::Asset {
                id: id.parse()?,
                kind,
                role,
                bytes: cs_formats::layout::write(&parsed)?.into_bytes(),
            })?)?;
        }
    }
    let linked = linked_glows(package)?;
    for id in window_layouts(&registry, &MAP_WINDOWS) {
        let Some(asset) = package.peek(&id) else {
            continue;
        };
        let mut parsed = cs_formats::layout::read(&asset.bytes)?;
        if !linked.is_empty() && !hide_unlinked_glows(&mut parsed.root, &linked).is_empty() {
            let (kind, role) = (asset.kind, asset.role);
            package.replace(ValidatedAsset::new(crate::asset::Asset {
                id: id.parse()?,
                kind,
                role,
                bytes: cs_formats::layout::write(&parsed)?.into_bytes(),
            })?)?;
        }
        let glows = shown_unlinked_glows(&parsed.root, &linked);
        if !glows.is_empty() {
            issue(
                report,
                &id,
                WarningClass::KnownDefect,
                format!(
                    "MAP-701: the world map's area glows `{}` are drawn though no link names them, so nothing hides \
                     them",
                    glows.join("`, `")
                ),
            );
        }
        let shown = shown_unnamed_pages(&parsed.root, &named);
        if !shown.is_empty() {
            issue(
                report,
                &id,
                WarningClass::KnownDefect,
                format!(
                    "MAP-701 (Q-1797): the world map's page groups `{}` are drawn though no `world_map_pages` row \
                     names them, so nothing hides them",
                    shown.join("`, `")
                ),
            );
        }
    }
    Ok(())
}

/// MAP-701 and MAP-720 use one-button world map messages; MAP-701 (Q-1797) hides the unused cultivation page.
pub(crate) fn hide_unused_map_controls(source: &str, root: &mut cs_formats::layout::LayoutNode) {
    if !matches!(
        source.rsplit('/').next(),
        Some("co_map1024_us.uif" | "co_map1280_us.uif" | "co_map1600_us.uif")
    ) {
        return;
    }
    hide_cultivation(root);
    if let Some(group) = root
        .children
        .iter_mut()
        .rev()
        .find(|node| node.id.eq_ignore_ascii_case("Group_MsgBox"))
    {
        for child in &mut group.children {
            if ["str_msg02", "btn_ok_dual", "btn_cancel_dual"]
                .iter()
                .any(|id| child.id.eq_ignore_ascii_case(id))
            {
                child.hidden = true;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::index::IndexCounts;
    use ko_formats::tbl::Table as Stock;

    pub(super) fn report() -> Report {
        Report::new(Default::default(), IndexCounts::default(), BTreeMap::new())
    }

    fn string(s: &str) -> Cell {
        Cell::String(s.as_bytes().to_vec())
    }

    fn fixture(raw: &mut Sources, name: &'static str, rows: impl IntoIterator<Item = (u32, Vec<Cell>)>) {
        raw.insert_fixture(
            name,
            Stock {
                columns: vec![],
                rows: rows.into_iter().collect(),
                row_order: Vec::new(),
                duplicate_rows: 0,
                trailing_bytes: 0,
            },
        );
    }

    #[test]
    fn map_705_service_pages() {
        let mut raw = Sources::default();
        let mut strings = Strings::new();
        fixture(
            &mut raw,
            "help_large_class",
            [
                (1, vec![Cell::U32(1), string("Category"), Cell::U32(0)]),
                (2, vec![Cell::U32(2), string("Questions"), Cell::U32(2)]),
            ],
        );
        fixture(
            &mut raw,
            "help_medium_class",
            [(5, vec![Cell::U32(5), Cell::U32(1), string("Nested")])],
        );
        fixture(
            &mut raw,
            "help_small_class",
            [
                (
                    9,
                    vec![Cell::U32(9), Cell::U32(5), string("Topic"), string("Body")],
                ),
                (
                    10,
                    vec![Cell::U32(10), Cell::U32(4), string("Orphan"), string("")],
                ),
            ],
        );
        fixture(
            &mut raw,
            "faq",
            [(4, vec![Cell::U32(4), string("Question?"), string("Answer.")])],
        );
        fixture(
            &mut raw,
            "ui_help",
            [(3, vec![Cell::U32(3), string("Service"), string("Details")])],
        );
        let help = help_pages(&raw, &mut strings);
        assert_eq!(help[0]["body"].as_str(), Some("ko.help.3.body"));
        assert_eq!(strings["ko.help.3.body"], "Details");
    }

    #[test]
    fn map_708_map_709_map_712_map_pages_opening_and_finder() {
        let mut package = Package::default();
        emit(
            &mut package,
            "tables/zones.toml",
            AssetKind::Table,
            &record([(
                "row",
                array([record([("id", 710.into()), ("ko_free_for_all", true.into())])]),
            )]),
        )
        .unwrap();
        let (pages, opening) = world::pages(&package).unwrap();
        assert_eq!(pages.len(), 16);
        assert_eq!(pages[0]["kind"].as_str(), Some("world"));
        assert_eq!(pages[11]["zones"], array(Vec::<i64>::new()));
        assert_eq!(pages[11]["minimap_zones"], array([710]));
        assert_eq!(pages[13]["world"], array([104.0, -1908.0, 684.0, -1488.0]));
        assert_eq!(opening[0]["areas"], array([10114, 10133]));
        assert_eq!(
            opening.iter().find(|row| row["zones"] == array([710])).unwrap()["page"].as_integer(),
            Some(10)
        );
        let (_, ordinary) = world::pages(&Package::default()).unwrap();
        assert_eq!(
            ordinary.iter().find(|row| row["zones"] == array([710])).unwrap()["page"].as_integer(),
            Some(11)
        );

        let mut raw = Sources::default();
        fixture(
            &mut raw,
            "npcmopmap_info",
            [
                (
                    0,
                    vec![
                        Cell::U32(0),
                        Cell::U32(900),
                        Cell::U32(11),
                        Cell::I32(140),
                        Cell::I32(1700),
                        string("Synthetic"),
                        Cell::U8(0),
                    ],
                ),
                (
                    1,
                    vec![
                        Cell::U32(1),
                        Cell::U32(900),
                        Cell::U32(80),
                        Cell::I32(20),
                        Cell::I32(25),
                        string("Another"),
                        Cell::U8(4),
                    ],
                ),
            ],
        );
        let mut strings = Strings::new();
        let finds = world::finds(&raw, &mut strings, &mut report());
        assert_eq!(finds[0]["id"].as_integer(), Some(0));
        assert_eq!(finds[0]["z"].as_float(), Some(-1700.0));
        assert_eq!(finds[1]["id"].as_integer(), Some(2));
        assert_eq!(finds[1]["page"].as_integer(), Some(13));
        assert_eq!(finds[1]["name"].as_str(), Some("ko.find.0"));
        assert_eq!(finds[2]["kind"].as_str(), Some("monster"));
    }

    #[test]
    fn map_876_map_878_map_879_tips_and_overlapping_captions() {
        let mut raw = Sources::default();
        let tip = |key, level, quest, state, id| {
            (
                key,
                vec![
                    Cell::U32(key),
                    string("Title"),
                    string("One||Two|Three|Ignored"),
                    Cell::I32(level),
                    Cell::I32(14),
                    Cell::I32(-50),
                    Cell::I32(500),
                    Cell::I32(quest),
                    Cell::I32(state),
                    Cell::U32(id),
                ],
            )
        };
        fixture(
            &mut raw,
            "tiptable",
            [
                tip(1, 3, -1, 9, 10),
                tip(2, 4, -1, 9, 10),
                tip(3, -1, -1, 0, 11),
                tip(4, 3, 500, 3, 12),
                tip(5, 3, 500, 8, 13),
                tip(6, 3, 502, 2, 14),
            ],
        );
        fixture(
            &mut raw,
            "caption",
            [
                (
                    1,
                    vec![Cell::U32(1), string("Unused"), Cell::F32(0.0), Cell::F32(1.0)],
                ),
                (
                    606,
                    vec![
                        Cell::U32(606),
                        string("Earlier"),
                        Cell::F32(20.0),
                        Cell::F32(30.0),
                    ],
                ),
                (
                    607,
                    vec![Cell::U32(607), string("Later"), Cell::F32(28.5), Cell::F32(35.0)],
                ),
            ],
        );
        let (mut strings, mut report) = (Strings::new(), report());
        let tips = tips(&raw, &BTreeSet::from([500]), &mut strings, &mut report);
        assert_eq!(tips.len(), 2);
        assert_eq!(tips[0]["levels"], array([3, 14]));
        assert_eq!(tips[0]["experience"], array([0, 500]));
        assert_eq!(
            tips[0]["lines"],
            array(["ko.tip.10.0", "ko.tip.10.1", "ko.tip.10.2"])
        );
        assert_eq!(strings["ko.tip.10.1"], "Two");
        assert!(tips[0].get("quest").is_none());
        assert_eq!(tips[1]["quest"]["status"].as_str(), Some("ready"));
        assert_eq!(report.warnings.len(), 4);
        let scenes = scenes(&raw, &mut strings, &mut report);
        assert_eq!(scenes.len(), 5);
        let scene = &scenes[4];
        assert_eq!(scene["id"].as_integer(), Some(720));
        assert_eq!(scene["music"].as_integer(), Some(20034));
        assert_eq!(scene["captions"][0]["end"].as_float(), Some(30.0));
        assert_eq!(scene["captions"][1]["start"].as_float(), Some(28.5));
        assert!(!strings.contains_key("ko.caption.1"));
        assert_eq!(report.warnings.len(), 5);
    }
    /// The controls, HUD and helper profiles written for an empty client with a few synthetic tables, loaded
    /// through the pinned loader.
    pub(crate) fn written_hud_profile() -> (Package, cs_profile::Profile) {
        let dir = tempfile::tempdir().unwrap();
        let index = crate::index::ClientIndex::build(dir.path()).unwrap();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let mut package = Package::default();
        let effects = [30011, 30722, 30723, 30724, 30725, 30726, 30727].map(|id| record([("id", id.into())]));
        // KOP-091's `window:` bindings name the inventory, status, skill, command list, mail, helper and familiar
        // windows.
        let registry = [
            "trade",
            "world_map",
            "room",
            "item_seal",
            "inventory",
            "status",
            "skills",
            "command_list",
            "mail",
            "helper",
            "familiar",
        ]
        .map(|name| (name.into(), Value::Table(Table::new())));
        let sounds = [(900, "snd/el_rf_dead_0.opus"), (901, "snd/chainarmor1.opus")]
            .map(|(id, asset)| record([("id", id.into()), ("asset", asset.into())]));
        for (id, kind, doc) in [
            (
                "tables/effects.toml",
                AssetKind::Table,
                Table::from_iter([("row".into(), array(effects))]),
            ),
            (
                "tables/sound.toml",
                AssetKind::Table,
                Table::from_iter([("row".into(), array(sounds))]),
            ),
            (
                cs_formats::layout::registry::ASSET_ID,
                AssetKind::Profile,
                Table::from_iter(registry),
            ),
        ] {
            package
                .add(vec![
                    crate::asset::ValidatedAsset::toml(id, kind, Role::Client, &doc).unwrap(),
                ])
                .unwrap();
        }
        super::super::controls::write(&Sources::default(), &context, None, &mut report(), &mut package)
            .unwrap();
        write(
            &Sources::default(),
            &context,
            &mut Strings::new(),
            &mut report(),
            &mut package,
        )
        .unwrap();
        let manifest = format!(
            "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['hud', 'helper_ui', 'boards', 'boards_ui', 'quests_party_ui', 'controls']",
            cs_profile::PROFILE_API
        );
        let mut source = cs_profile::MemorySource::new()
            .with_deferred_references()
            .with(cs_profile::MANIFEST_ID, manifest.into_bytes());
        for (file, board) in crate::profile::sale_board_files().unwrap() {
            source.insert(&file, toml::to_string(&board).unwrap().into_bytes());
        }
        for id in [
            cs_formats::layout::registry::ASSET_ID,
            cs_profile::engine::controls::CONTROLS_FILE,
            cs_profile::engine::controls::BINDINGS_FILE,
            cs_profile::engine::controls::MESSAGES_FILE,
            "profile/hud.toml",
            "profile/ui/helper.toml",
            "profile/ui/boards.toml",
            "profile/ui/quests_party.toml",
        ] {
            source.insert(id, package.asset(&id.parse().unwrap()).unwrap().bytes.clone());
        }
        let tables = cs_profile::engine::engine_tables().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        let profile = cs_profile::Profile::load(&source, &schema, &tables).unwrap();
        (package, profile)
    }

    /// The loaded value of `key` as the engine's typed rows, so that unstated fields take the engine's defaults.
    fn typed<T: serde::de::DeserializeOwned>(profile: &cs_profile::Profile, key: &str) -> T {
        crate::profile::toml_value(profile.get(key).unwrap())
            .try_into()
            .unwrap()
    }

    /// KOP-082 (51j §9.2 to §9.4, HUD-100): the chat channels in order, with the stated columns; the others take
    /// HUD-100's defaults on both sides.
    #[test]
    fn kop_082_chat_channels() {
        use cs_profile::engine::hud::ChatChannel;
        let (_, profile) = written_hud_profile();
        let expected: toml::Table = toml::from_str(
            r##"
            row = [
                { name = "say", receive = ["say"], send = "say", colour = 0xffffffff, button = "btn_normal", filter_toggle = "btn_check_normal", blocked_text = "ko.text.7641", balloon = true, word_filter = true, garble = true, gm_colour = true, route = "chat" },
                { name = "whisper", receive = ["whisper"], send = "whisper", prefix = "@", colour = 0xffc0c000, button = "btn_private", filter_toggle = "btn_check_private", blocked_text = "ko.text.7635", balloon = false, word_filter = true, garble = true, gm_colour = true, route = "whisper" },
                { name = "shout", receive = ["shout"], send = "shout", prefix = "!", colour = 0xfff86605, button = "btn_shout", filter_toggle = "btn_check_shout", blocked_text = "ko.text.7637", balloon = true, word_filter = true, garble = true, gm_colour = true, route = "chat" },
                { name = "gm", receive = ["gm"], send = "gm", colour = 0xffffffff, balloon = false, word_filter = true, garble = false, gm_colour = true, route = "chat" },
                { name = "nation", receive = ["nation"], colour = 0xffffffff, balloon = false, word_filter = true, garble = false, gm_colour = true, route = "chat" },
                { name = "public", colour = 0xffffff00, balloon = false, word_filter = false, garble = false, gm_colour = false, route = "chat" },
                { name = "system", colour = 0xffffffff, balloon = false, word_filter = false, garble = false, gm_colour = false, route = "info" },
                { name = "party", receive = ["party"], send = "party", prefix = "#", colour = 0xff00c0c0, button = "btn_party_force", filter_toggle = "btn_check_party_force", blocked_text = "ko.text.7638", requires = "party", balloon = false },
                { name = "clan", receive = ["clan"], send = "clan", prefix = "$", colour = 0xff00ff00, button = "btn_clan", filter_toggle = "btn_check_clan", blocked_text = "ko.text.7639", requires = "own_clan", balloon = false },
                { name = "alliance", receive = ["alliance"], send = "alliance", prefix = "&", colour = 0xff80ffff, button = "btn_union", filter_toggle = "btn_check_union", blocked_text = "ko.text.7640", requires = "allied_clan", balloon = false },
                { name = "command", receive = ["command"], send = "command", prefix = "%", colour = 0xff00ff00, requires = "clan_duty:100", balloon = false, route = "top_notice" },
                { name = "stall", receive = ["stall"], colour = 0xffc6c6fb, balloon = true, word_filter = true, garble = true, gm_colour = true, repeat_block = false, route = "chat" },
            ]
            "##,
        )
        .unwrap();
        let expected: Vec<ChatChannel> = expected["row"].clone().try_into().unwrap();
        assert_eq!(typed::<Vec<ChatChannel>>(&profile, "hud.chat.channels"), expected);
    }

    /// KOP-086 (HUD-108, Q-1886): the chat window's and information box's follow rules, in order, each re-placing a
    /// control from an edge of another, read back through the pinned engine's loader. The scroll button and bar nested in
    /// `scroll` are named by path (Q-1968). Q-2282: five of the chat's rules also take the handle's right edge, and the
    /// entry and its frame follow it with `edge = "none"`.
    #[test]
    fn kop_086_follow_rules_q_1886() {
        type Rule = (String, String, String, i64, bool, bool);
        let (_, profile) = written_hud_profile();
        let rules = |value: &Value| -> Vec<Rule> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|rule| {
                    let text = |field: &str| rule[field].as_str().unwrap().to_owned();
                    let offset = rule.get("offset").and_then(Value::as_integer).unwrap_or(0);
                    let keep = rule.get("keep_height").and_then(Value::as_bool).unwrap_or(false);
                    let right = rule.get("right").and_then(Value::as_bool).unwrap_or(false);
                    (text("control"), text("to"), text("edge"), offset, keep, right)
                })
                .collect()
        };
        let expected = |rules: &[(&str, &str, &str, i64, bool, bool)]| -> Vec<Rule> {
            rules
                .iter()
                .map(|&(control, to, edge, offset, keep, right)| {
                    (
                        control.to_owned(),
                        to.to_owned(),
                        edge.to_owned(),
                        offset,
                        keep,
                        right,
                    )
                })
                .collect()
        };
        let chat = expected(&[
            ("img_scroll2", "img_sizechange", "top", 1, true, false),
            ("img_scroll3", "img_sizechange", "bottom", 0, false, false),
            ("btn_filter", "img_sizechange", "top", 3, true, false),
            ("scroll/btn_scroll_Up", "btn_filter", "bottom", 3, true, false),
            ("scroll", "btn_filter", "bottom", -3, false, false),
            ("scroll/scroll_bar", "img_scroll2", "bottom", -4, false, false),
            ("img_background", "img_sizechange", "top", 0, false, true),
            ("img_sizeline", "img_sizechange", "top", 0, true, true),
            ("base_chat", "img_sizechange", "top", 0, false, true),
            ("base_area", "img_sizechange", "top", 0, false, true),
            ("text0", "img_sizechange", "bottom", 0, false, true),
            // Q-2282: the entry's frame and the entry widen with the window, their tops and bottoms kept.
            ("img_edit_bg", "img_sizechange", "none", 0, false, true),
            ("edit0", "img_sizechange", "none", 0, false, true),
        ]);
        let info = expected(&[
            ("img_scroll2", "img_sizechange", "top", 1, true, false),
            ("img_scroll3", "img_sizechange", "bottom", 0, false, false),
            ("scroll/btn_scroll_Up", "img_sizechange", "top", 3, true, false),
            ("scroll", "img_sizechange", "top", 0, false, false),
            ("scroll/scroll_bar", "img_scroll2", "bottom", -1, false, false),
            ("img_background", "img_sizechange", "top", 0, false, false),
            ("img_sizeline", "img_sizechange", "top", 0, true, false),
            ("base_msgwnd", "img_sizechange", "top", 0, false, false),
            ("base_area", "img_sizechange", "top", 0, false, false),
            ("text_message", "img_sizechange", "bottom", 0, false, false),
        ]);
        for (group, expected) in [("chat", chat), ("info", info)] {
            let key = format!("hud.{group}.follow");
            let found = crate::profile::toml_value(profile.get(&key).unwrap_or_else(|| panic!("{key}")));
            assert_eq!(rules(&found), expected, "{key}");
        }
    }

    /// KOP-083 (51j §9.2; Q-1403): the notice kinds, with `word_filter` only on `war`, `command`, `command_named` and
    /// `announcement`; KOP-216 adds `box` for the graduation's OK box (Q-1667).
    #[test]
    fn kop_083_notice_kinds() {
        use cs_profile::engine::hud::NoticeKind;
        let (_, profile) = written_hud_profile();
        let expected: BTreeMap<String, NoticeKind> = toml::from_str(
            r#"
            gm = { show = "top", queue = 3, passes = 1, colour = 0xff32f640 }
            system = { show = "top", queue = 3, passes = 1, colour = 0xff32f640 }
            announcement = { show = "top", queue = 3, passes = 1, colour = 0xff32f640, word_filter = true }
            war = { show = "top", queue = 2, passes = 2, colour = 0xffffff00, word_filter = true }
            command = { show = "top", queue = 3, passes = 2, colour = 0xff00ff00, word_filter = true }
            command_named = { show = "top", queue = 0, passes = 1, colour = 0xff00ff00, named = true, word_filter = true }
            public = { show = "chat", channel = "public", named = true }
            ticker = { show = "ticker", colour = 0xffffff00 }
            centre = { show = "centre", colour = 0xffffff00 }
            box = { show = "box" }
            "#,
        )
        .unwrap();
        assert_eq!(
            typed::<BTreeMap<String, NoticeKind>>(&profile, "hud.notices"),
            expected
        );
    }

    /// The loaded `hud.cmd.list` row of `word`: its action, argument, GM level and whether it is listed.
    fn command(profile: &cs_profile::Profile, word: &str) -> (String, Option<toml::Value>, i64, bool) {
        let rows = crate::profile::toml_value(profile.get("hud.cmd.list").unwrap());
        let row = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["word"].as_str() == Some(word))
            .unwrap_or_else(|| panic!("no command {word}"));
        (
            row["action"].as_str().unwrap().to_owned(),
            row.get("arg").cloned(),
            row.get("gm_level").and_then(toml::Value::as_integer).unwrap_or(0),
            row.get("listed").and_then(toml::Value::as_bool).unwrap_or(true),
        )
    }

    /// KOP-097: the camera words are unlisted GM-2 commands, and KOP-084's 9000 to 9021 rows send CS server commands
    /// through `gm_template` where specs/44 has one, else the line as typed (`gm`); `goto` stays open to everyone.
    #[test]
    fn kop_097_camera_words_and_gm_templates() {
        let (_, profile) = written_hud_profile();
        let arg = |text: &str| Some(toml::Value::from(text));
        assert_eq!(
            command(&profile, "ko.cmd.moviemode"),
            ("free_camera".into(), None, 2, false)
        );
        for (word, factor) in [("ko.cmd.m", "move"), ("ko.cmd.r", "turn"), ("ko.cmd.z", "zoom")] {
            assert_eq!(
                command(&profile, word),
                ("free_factor".into(), arg(factor), 2, false)
            );
        }
        for (id, template) in [
            (9000, "invisible off"),
            (9001, "invisible on"),
            // Q-1585: VIEW and UNVIEW.
            (9014, "invisible off"),
            (9015, "invisible on"),
            (9002, "weather clear {1}"),
            (9003, "weather rain {1}"),
            (9004, "weather snow {1}"),
            (9005, "time {1}"),
            (9007, "notice {rest}"),
            (9012, "notice {rest}"),
            (9013, "kick {1}"),
            (9017, "summon {1}"),
            (9008, "goto {1}"),
        ] {
            let (action, argument, _, _) = command(&profile, &format!("ko.text.{id}"));
            assert_eq!(
                (action.as_str(), argument),
                ("gm_template", arg(template)),
                "{id}"
            );
        }
        for id in [9006, 9009, 9010, 9011, 9016, 9018, 9019, 9020, 9021] {
            assert_eq!(command(&profile, &format!("ko.text.{id}")).0, "gm", "{id}");
        }
        assert_eq!(
            command(&profile, "ko.cmd.goto"),
            ("gm_template".into(), arg("goto {zone} {x} {z}"), 0, false)
        );
    }

    /// KOP-280 (51v §1; MAP-789): words 8200 to 8203 are the `server` commands `trade`, `trade_block`,
    /// `trade_allow` and `stall`.
    #[test]
    fn kop_280_trade_commands() {
        let (_, profile) = written_hud_profile();
        for (id, arg) in [
            (8200, "trade"),
            (8201, "trade_block"),
            (8202, "trade_allow"),
            (8203, "stall"),
        ] {
            let (action, argument, _, _) = command(&profile, &format!("ko.text.{id}"));
            assert_eq!(
                (action.as_str(), argument),
                ("server", Some(toml::Value::from(arg))),
                "{id}"
            );
        }
    }

    /// KOP-207: the clan and alliance words of `hud.cmd.list` and their actions.
    #[test]
    fn kop_207_clan_commands() {
        let (_, profile) = written_hud_profile();
        for (id, action, argument) in [
            (8600, "social", Some("clan_invite")),
            (8601, "social", Some("clan_leave")),
            (8602, "social", Some("clan_remove")),
            (8604, "social", Some("clan_war")),
            (8605, "social", Some("clan_surrender")),
            (8606, "social", Some("clan_appoint")),
            (8607, "social", Some("clan_chat")),
            (8608, "social", Some("clan_battle")),
            (8609, "social", Some("clan_notice")),
            (8610, "print", Some("ko.text.1916")),
            (8800, "social", Some("alliance_invite")),
            (8801, "social", Some("alliance_remove")),
            (8802, "social", Some("alliance_leave")),
            (8015, "social", Some("friend_add")),
            (8016, "social", Some("room_create")),
        ] {
            let (loaded, loaded_arg, _, _) = command(&profile, &format!("ko.text.{id}"));
            assert_eq!(
                (loaded.as_str(), loaded_arg),
                (action, argument.map(toml::Value::from)),
                "{id}"
            );
        }
    }

    /// KOP-330 (51x §1.7): the sale board values, read back from the two files they are split into (BLS-050).
    #[test]
    fn kop_330_sale_board_values() {
        let (_, profile) = written_hud_profile();
        crate::profile::assert_values(
            &profile,
            r#"
            "sale_board.enabled" = false
            "sale_board.anywhere" = false
            "sale_board.posts" = 500
            "sale_board.page_rows" = 23
            "sale_board.title_max" = 20
            "sale_board.memo_max" = 40
            "sale_board.price_max" = 99999999
            "sale_board.fees" = { buy = 500, sell = 1000 }
            "sale_board.trade_fee" = 5000
            "sale_board.per_character" = 0
            "sale_board.gm_level" = 2
            "sale_board.lifetime" = 36000
            "sale_board.sweep" = 300
            "#,
        );
    }

    /// KOP-332 (51x §1.2 to §1.4): the board window values.
    #[test]
    fn kop_332_board_window_values() {
        let (_, profile) = written_hud_profile();
        crate::profile::assert_values(
            &profile,
            r#"
            "blc.board.rows" = 23
            "blc.board.select_colour" = 0xff00ff00
            "blc.board.row_colour" = 0xffffffff
            "blc.board.refresh_interval" = 3
            "blc.board.price_digits" = 8
            "blc.board.fail_colour" = 0xffff0000
            "blc.board.wait" = 10
            "#,
        );
    }

    /// KOP-040 (HUD-050, HUD-052; Q-1606): an NPC target stays selected until it becomes a corpse, and losing the
    /// target ends the attack, read back through the pinned loader (defaults `death` and false).
    #[test]
    fn kop_040_target_clear_dead_corpse_and_attack_stop_on_loss_q_1606() {
        let (_, profile) = written_hud_profile();
        crate::profile::assert_values(
            &profile,
            r#"
            "hud.target.clear_dead" = "corpse"
            "controls.attack_stop_on_loss" = true
            "#,
        );
        for key in ["hud.target.clear_dead", "controls.attack_stop_on_loss"] {
            assert!(crate::profile::is_written(&profile, key), "{key}");
        }
        assert_eq!(
            cs_profile::engine::hud::HudSettings::from_profile(&profile).target_clear_dead,
            cs_profile::engine::hud::TargetClearDead::Corpse
        );
    }

    #[test]
    fn map_702_map_708_map_875_map_877_pinned_profile_loads() {
        let (package, profile) = written_hud_profile();
        let tables = cs_profile::engine::engine_tables().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        assert_eq!(profile.int("hlp.world_map.gm_level"), Some(1));
        // KOP-040 keys (Q-1111, Q-1317, Q-1319, Q-1349, Q-1393, Q-1396, Q-1397, Q-1399,
        // Q-1401, Q-1443): the input, chat and information box keys read back through the pinned loader.
        {
            use cs_profile::ProfileValue;
            let strings = |key: &str| -> Vec<&str> {
                profile
                    .list(key)
                    .unwrap_or_else(|| panic!("{key}"))
                    .iter()
                    .map(|value| match value {
                        ProfileValue::Str(value) => value.as_str(),
                        other => panic!("{key}: {other:?}"),
                    })
                    .collect()
            };
            let handles = |key: &str| -> Vec<(String, Vec<i64>)> {
                profile
                    .list(key)
                    .unwrap_or_else(|| panic!("{key}"))
                    .iter()
                    .map(|row| {
                        let ProfileValue::Record(row) = row else {
                            panic!("{key}: {row:?}")
                        };
                        let Some(ProfileValue::Str(control)) = row.get("control") else {
                            panic!("{key}: no control")
                        };
                        let views = match row.get("views") {
                            Some(ProfileValue::List(views)) => views
                                .iter()
                                .map(|view| match view {
                                    ProfileValue::Int(view) => *view,
                                    other => panic!("{key}: {other:?}"),
                                })
                                .collect(),
                            _ => Vec::new(),
                        };
                        (control.clone(), views)
                    })
                    .collect()
            };
            assert_eq!(profile.str("controls.drag_motion"), Some("cursor"));
            assert_eq!(profile.bool("controls.edge_turn_alive"), Some(false));
            assert_eq!(profile.bool("hotkeys.drag_keep_offset"), Some(true));
            assert_eq!(profile.str("hud.chat.whisper_fail_select"), Some("say"));
            assert_eq!(profile.bool("hud.chat.filter_on_arrival"), Some(true));
            assert_eq!(profile.bool("hud.chat.reset_on_zone"), Some(true));
            assert_eq!(strings("hud.chat.entry_controls"), ["edit0", "img_edit1"]);
            assert_eq!(
                strings("hud.chat.hit"),
                ["base_chat", "base_chat", "btn_option", "btn_option"]
            );
            assert_eq!(
                strings("hud.info.hit"),
                ["base_msgwnd", "base_msgwnd", "btn_option", "btn_option"]
            );
            assert_eq!(strings("hud.chat.pass_through"), ["base_area"]);
            assert_eq!(strings("hud.info.pass_through"), ["text_message", "base_area"]);
            let mut chat_handles: Vec<_> = [
                "btn_normal",
                "btn_private",
                "btn_party_force",
                "btn_clan",
                "btn_knights",
                "btn_shout",
                "btn_union",
            ]
            .map(|control| (control.to_owned(), vec![0, 1]))
            .into();
            chat_handles.push(("btn_option".to_owned(), Vec::new()));
            assert_eq!(handles("hud.chat.drag_handles"), chat_handles);
            assert_eq!(
                handles("hud.info.drag_handles"),
                [("btn_option".to_owned(), Vec::new())]
            );
            for key in ["hud.chat.snap", "hud.info.snap", "hud.info.dock"] {
                assert_eq!(profile.float(key), Some(10.0), "{key}");
            }
            let key = "hlp.minimap.note_tip_offset";
            assert_eq!(
                profile.list(key),
                Some([ProfileValue::Int(32), ProfileValue::Int(32)].as_slice())
            );
            assert!(crate::profile::is_written(&profile, key));
        }
        // KOP-084, KOP-085, MAP-704 (Q-1395, Q-1442): the PM command names its partner by its second word, and
        // both task bars' party buttons invite quietly.
        {
            use cs_profile::ProfileValue;
            let row = |key: &str, field: &str, name: &str| -> (String, Option<String>) {
                let text = |row: &BTreeMap<String, ProfileValue>, field: &str| match row.get(field) {
                    Some(ProfileValue::Str(value)) => Some(value.clone()),
                    _ => None,
                };
                profile
                    .list(key)
                    .unwrap_or_else(|| panic!("{key}"))
                    .iter()
                    .find_map(|row| match row {
                        ProfileValue::Record(row) if text(row, field).as_deref() == Some(name) => {
                            Some((text(row, "action").unwrap(), text(row, "arg")))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{key}: {name}"))
            };
            assert_eq!(
                row("hud.cmd.list", "word", "ko.text.8000"),
                ("whisper_name".into(), None)
            );
            let quiet = ("server".to_owned(), Some("party_invite_quiet".to_owned()));
            assert_eq!(row("hud.taskbar.buttons", "control", "btn_02"), quiet);
            assert_eq!(row("hlp.subbar.buttons", "control", "btn_party"), quiet);
            // KOP-085's whole table, in its order, ahead of MAP-703's buttons.
            let kop_085: toml::Value = toml::from_str(
                r#"buttons = [
  { control = "btn_00", action = "posture", show_when = "sitting" },
  { control = "btn_01", action = "posture", show_when = "standing" },
  { control = "btn_02", action = "server", arg = "party_invite_quiet" },
  { control = "btn_03", action = "server", arg = "trade" },
  { control = "btn_04", action = "window", arg = "skills" },
  { control = "btn_05", action = "window", arg = "status" },
  { control = "btn_06", action = "window", arg = "inventory" },
  { control = "btn_07", action = "command", arg = "ko.text.8001", delay = 1.0 },
  { control = "btn_powerup", action = "server", arg = "mall", confirm = "ko.mall.confirm_open" },
]"#,
            )
            .unwrap();
            let key = "hud.taskbar.buttons";
            let Some(ProfileValue::List(expected)) = cs_profile::engine::profile_schema()
                .unwrap()
                .entry(key)
                .unwrap()
                .ty
                .from_toml(&kop_085["buttons"])
                .ok()
            else {
                panic!("{key}")
            };
            assert_eq!(&profile.list(key).unwrap()[..expected.len()], expected.as_slice());
            // KOP-085 (Q-1733): a standing character's posture button is btn_01, the sit-down button; a sitting
            // character's is btn_00, the stand-up button.
            let posture = |state: &str| -> Vec<String> {
                cs_profile::engine::hud::taskbar_buttons(&profile)
                    .into_iter()
                    .filter(|button| {
                        matches!(button.action, cs_profile::engine::hud::Action::Posture)
                            && button.show_when.iter().any(|term| term == state)
                    })
                    .map(|button| button.control)
                    .collect()
            };
            assert_eq!(posture("standing"), ["btn_01"]);
            assert_eq!(posture("sitting"), ["btn_00"]);
        }
        assert_eq!(profile.str("nqp.helper.reopen.escape"), Some("first_keep_talk"));
        assert_eq!(profile.list("blc.end_screen.sets").unwrap().len(), 0);
        assert_eq!(profile.int("blc.board.rows"), Some(23));
        assert_eq!(profile.list("blc.board.columns").unwrap().len(), 3);
        assert_eq!(profile.list("hud.cmd.categories").unwrap().len(), 7);
        let notices = cs_profile::engine::hud::notices(&profile);
        assert!(notices.contains_key("war"));
        assert!(notices.contains_key("public"));
        assert!(notices.contains_key("centre"));
        // TST-044 (Q-1392, Q-1398, Q-1403): KOP-082's balloons (say, shout and stall only), the garbled stall
        // adverts and KOP-083's filtered notice kinds.
        let channels = cs_profile::engine::hud::chat_channels(&profile);
        let balloons: Vec<_> = channels
            .iter()
            .filter(|channel| channel.balloon)
            .map(|channel| channel.name.as_str())
            .collect();
        assert_eq!(balloons, ["say", "shout", "stall"]);
        let channel = |name: &str| channels.iter().find(|channel| channel.name == name).unwrap();
        assert!(channel("stall").garble);
        assert!(!channel("public").word_filter && !channel("system").word_filter);
        assert!(!channel("public").gm_colour && !channel("system").gm_colour);
        let mut filtered: Vec<_> = notices
            .iter()
            .filter(|(_, kind)| kind.word_filter)
            .map(|(name, _)| name.as_str())
            .collect();
        filtered.sort_unstable();
        assert_eq!(filtered, ["announcement", "command", "command_named", "war"]);
        let expected: Table = toml::from_str(r#"
"hud.alerts.enabled" = false
"hud.alerts.sounds" = { death = 900, attacked = 901 }
"hud.buffs.minutes_plus_one" = true
"hud.plate.npc.unload_from" = 10
"hud.plate.npc.unload_to" = 20
"hud.target.hp_from_events" = false
"hud.combat.damage_lines" = "target_hp"
"hud.combat.missed_skills" = false
"hud.chat.filter_lowercase" = true
"hud.chat.garble_enemy" = true
"hud.chat.whisper_plain" = "first_word_cut"
"hud.relation.neutral_types" = [
  { zones = [210], uses = ["target", "name"], min_type = 10 },
  { zones = [300], uses = ["name"], min_type = 10 },
  { zones = [], nations = [3], uses = ["target"], min_type = 10 },
  { zones = [], nations = [3], uses = ["name"], min_type = 0 },
]
"hud.alias" = [{ zones = [310], names = ["ko.text.1450", "ko.text.1451"] }]
"hud.minimap.hide_hidden_zones" = [10, 20, 30, 40]
"hud.banner.arrival_on_enter" = false
"hud.banner.line_gap" = 50.0
"hud.names.exempt" = ["npc"]
"hud.names.keep" = ["party"]
"hud.names.balloon_plate" = true
"hud.world_text.pass" = "with_characters"
"hud.target.marker_classes" = [
  { width = 2.0, height = 1.3, lift = 0.1 },
  { width = 0.8, height = 0.5, lift = 0.5, ring_ground = "centre" },
]
"hud.minimap.zoom_by_class" = [{ classes = [102, 107, 108, 202, 207, 208], zoom = 3.0 }]
"hud.vitals.mp_sets" = [
  { classes = [101, 105, 106, 102, 107, 108, 201, 205, 206, 202, 207, 208], used = "hud.vitals.sp_used", gained = "hud.vitals.sp_gained" },
]
"hud.vitals.layers" = [
  { control = "Progress_HP_lasting", layer = 1, delay = 0.3, rate = 100.0 },
  { control = "Progress_HP_drop", layer = 2, delay = 0.0, rate = 100.0 },
  { control = "Progress_HP_slow", layer = 3, delay = 0.0, rate = 100.0 },
  { control = "", layer = 4, effect = 30011 },
]
"hud.target.objects" = [
  { kind = 5, nation = 1, name = "ko.text.12701" },
  { kind = 5, nation = 2, name = "ko.text.12702" },
  { kind = 5, name = "ko.text.12700" },
]
"hud.plate.npc_title_types" = [15]
"hud.plate.clan_min_grade" = 1
"hud.plate.hide_social_zones" = [310]
"hud.plate.dead_players" = true
"hud.death.killed_by_strikes_only" = true
"hud.respawn.scroll_zones_excluded" = [690, 550, 840]
"controls.attack_facing_dot" = 0.7
"hud.level_up.blink" = ["btn_04", "btn_05"]
"hud.exp.bonus_effects" = [
  { times = 2, effect = 30727 }, { times = 10, effect = 30726 },
  { times = 50, effect = 30725 }, { times = 100, effect = 30724 },
  { times = 500, effect = 30723 }, { times = 1000, effect = 30722 },
]
"hud.chat.views" = [
  { hide = [] },
  { hide = ["img_background", "img_scroll1", "img_scroll2", "img_scroll3", "img_scrollback", "img_sizeline", "img_sizechange"] },
  { output_only = true, fade = true },
  { hidden = true },
]
"hud.chat.stretch" = []
"hud.whisper.max" = 64
"hud.cmd.multi_word" = true
"#).unwrap();
        for (key, value) in expected {
            let entry = schema
                .entry(&key)
                .unwrap_or_else(|| panic!("missing schema for {key}"));
            assert_eq!(
                profile.get(&key),
                Some(&entry.ty.from_toml(&value).unwrap()),
                "{key}"
            );
        }
        assert_eq!(
            cs_profile::engine::hud::WindowRole::Minimap.control_id(&profile, "scroll_alpha"),
            "scroll_Alpah_line"
        );
        assert_eq!(
            cs_profile::engine::controls::targeting_miss_clears(&profile).collect::<Vec<_>>(),
            ["target_nearest_party", "target_nearest_npc", "target_next_party"]
        );
        // KOP line 130, MAP-222: the HUD shows the stock z.
        assert_eq!(profile.int("hud.coords.z_sign"), Some(-1));

        let path = "tables/world_map_pages.toml";
        let bytes = &package.asset(&path.parse().unwrap()).unwrap().bytes;
        let compiled = cs_formats::table::compile_with_schema(
            tables.get("world_map_pages").unwrap(),
            path,
            bytes,
            &cs_formats::table::NoResolver,
            &cs_formats::table::SourceOptions::default(),
        )
        .unwrap();
        assert_eq!(
            profile
                .tables()
                .open("world_map_pages", &compiled.bytes)
                .unwrap()
                .len(),
            16
        );
    }

    // MAP-701 (Q-1797): the world maps' `Group_cultivation_new_old` page is written hidden; the other pages and
    // other layouts keep theirs shown.
    #[test]
    fn map_701_cultivation_page_hidden_q_1797() {
        let layout = r#"format = 1
design_size = [1024, 768]

[root]
kind = "window"
id = "map"
rect = [0, 0, 1024, 768]

[[root.children]]
kind = "window"
id = "Group_cultivation"
rect = [0, 0, 1024, 768]

[[root.children]]
kind = "window"
id = "Group_cultivation_new_old"
rect = [0, 0, 1024, 768]
"#;
        for source in [
            "ui_us/co_map1024_us.uif",
            "ui_us/co_map1280_us.uif",
            "ui_us/co_map1600_us.uif",
            "ui_us/co_other_us.uif",
        ] {
            let mut root = cs_formats::layout::read(layout.as_bytes()).unwrap().root;
            hide_unused_map_controls(source, &mut root);
            let map = source.contains("co_map");
            assert_eq!(
                root.find_child("Group_cultivation_new_old").unwrap().hidden,
                map,
                "{source}"
            );
            assert!(!root.find_child("Group_cultivation").unwrap().hidden, "{source}");
        }
    }

    // MAP-701 (Q-1797): a world map page group that is drawn though no page row names it is listed; a named one, a
    // hidden one, a group with other controls and a smaller one are not.
    #[test]
    fn map_701_q1797_unnamed_shown_map_pages_are_listed() {
        let group = |id: &str, rect: &str, hidden: bool, child: &str| {
            format!(
                "[[root.children]]\nkind = \"window\"\nid = \"{id}\"\nrect = {rect}\nhidden = {hidden}\n\
                 [[root.children.children]]\nkind = \"{child}\"\nid = \"\"\nrect = {rect}\n"
            )
        };
        let full = "[0, 0, 1024, 768]";
        let layout = [
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nid = \"map\"\nrect = [0, 0, 1024, 768]\n"
                .to_owned(),
            group("Group_page", full, false, "image"),
            group("Group_cultivation_new_old", full, false, "image"),
            group("Group_old", full, true, "image"),
            group("Group_select", full, false, "button"),
            group("Group_note", "[0, 0, 200, 100]", false, "image"),
        ]
        .concat();
        let mut root = cs_formats::layout::read(layout.as_bytes()).unwrap().root;
        let named = BTreeSet::from(["group_page".to_owned()]);
        assert_eq!(shown_unnamed_pages(&root, &named), ["Group_cultivation_new_old"]);
        hide_cultivation(&mut root);
        assert!(shown_unnamed_pages(&root, &named).is_empty());
    }

    // Q-2478: the room's title background is hidden wherever it is in the layout, and a second pass changes nothing;
    // the registry's room layouts are its own, by nation and width.
    #[test]
    fn q2478_the_room_title_background_is_hidden() {
        let layout = r#"format = 1
design_size = [1024, 768]
[root]
kind = "window"
id = "room"
rect = [0, 0, 300, 400]
[[root.children]]
kind = "window"
id = "base_top"
rect = [0, 0, 300, 40]
[[root.children.children]]
kind = "image"
id = "img_room_name_bg"
rect = [0, 0, 300, 20]
"#;
        let mut root = cs_formats::layout::read(layout.as_bytes()).unwrap().root;
        assert!(hide_by_id(&mut root, ROOM_TITLE_BACKGROUND));
        assert!(root.children[0].children[0].hidden);
        assert!(!hide_by_id(&mut root, ROOM_TITLE_BACKGROUND));
        let registry: Table = toml::from_str(
            "[room]\nlayout = { 1 = 'ui/a.cslayout', 2 = 'ui/b.cslayout' }\n[other]\nlayout = 'ui/c.cslayout'\n",
        )
        .unwrap();
        assert_eq!(
            window_layouts(&registry, &[ROOM]),
            BTreeSet::from(["ui/a.cslayout".to_owned(), "ui/b.cslayout".to_owned()])
        );
    }

    // MAP-701: an area glow no link names is written hidden and is no longer listed; a linked one stays drawn.
    #[test]
    fn map_701_unlinked_map_glows_are_hidden() {
        let layout = r#"format = 1
design_size = [1024, 768]
[root]
kind = "window"
id = "map"
rect = [0, 0, 1024, 768]
[[root.children]]
kind = "window"
id = "Group_select"
rect = [0, 0, 1024, 768]
[[root.children.children]]
kind = "image"
id = "glow_linked"
rect = [0, 0, 512, 512]
[[root.children.children]]
kind = "image"
id = "glow_unlinked"
rect = [512, 32, 1024, 544]
"#;
        let mut root = cs_formats::layout::read(layout.as_bytes()).unwrap().root;
        let linked = BTreeSet::from(["group_select/glow_linked".to_owned()]);
        assert_eq!(shown_unlinked_glows(&root, &linked), ["glow_unlinked"]);
        assert_eq!(hide_unlinked_glows(&mut root, &linked), ["glow_unlinked"]);
        assert!(shown_unlinked_glows(&root, &linked).is_empty());
        let glows = &root.find_child("Group_select").unwrap().children;
        assert!(!glows[0].hidden && glows[1].hidden);
        assert!(hide_unlinked_glows(&mut root, &linked).is_empty());
    }

    // MAP-720: the world maps' two-button message box is hidden, its one-button form kept; the sub task bar's
    // `btn_minihome` is never shown and the video-recording button does nothing.
    #[test]
    fn map_720_unconverted_controls() {
        let layout = r#"format = 1
design_size = [1024, 768]

[root]
kind = "window"
id = "map"
rect = [0, 0, 100, 100]

[[root.children]]
kind = "window"
id = "Group_MsgBox"
rect = [0, 0, 100, 100]

[[root.children.children]]
kind = "static"
id = "str_msg01"
rect = [0, 0, 10, 10]

[[root.children.children]]
kind = "static"
id = "str_msg02"
rect = [0, 0, 10, 10]

[[root.children.children]]
kind = "button"
id = "btn_ok"
rect = [0, 0, 10, 10]

[[root.children.children]]
kind = "button"
id = "btn_ok_dual"
rect = [0, 0, 10, 10]

[[root.children.children]]
kind = "button"
id = "btn_cancel_dual"
rect = [0, 0, 10, 10]
"#;
        for (source, hidden) in [("ui/co_map1280_us.uif", true), ("ui/co_other_us.uif", false)] {
            let mut root = cs_formats::layout::read(layout.as_bytes()).unwrap().root;
            hide_unused_map_controls(source, &mut root);
            let group = root.find_child("Group_MsgBox").unwrap();
            for child in &group.children {
                let dual = ["str_msg02", "btn_ok_dual", "btn_cancel_dual"].contains(&child.id.as_str());
                assert_eq!(child.hidden, hidden && dual, "{source} {}", child.id);
            }
        }
        let helper: Table = toml::from_str(include_str!("helper/helper.toml")).unwrap();
        let button = |control: &str| {
            helper["hlp"]["subbar"]["buttons"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["control"].as_str() == Some(control))
                .unwrap()
                .clone()
        };
        assert_eq!(button("btn_minihome")["show_when"], Value::from(vec!["never"]));
        assert_eq!(button("btn_movie_record")["action"].as_str(), Some("none"));
    }
}
