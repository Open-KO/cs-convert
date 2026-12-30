//! MAP-410A (IWN-058, Q-2596): the later client's sectioned item tooltip. Where the engine takes
//! `tooltip.sections`, `item_info` draws the later window table's sectioned file instead of the old one of its own
//! column, and the profile's tooltip rows are given their header control or their section, alignment and colour.
//! A row keeps its condition and its values.

use cs_formats::layout::{self, LayoutNode};
use toml::{Table, Value};

use super::child_at;

/// The item tooltip's window, and the later window table's column of its sectioned file (MAP-198's 335).
pub(super) const ITEM_INFO: &str = "item_info";
pub(super) const COLUMN: usize = 336;
/// The profile file of the tooltip's rows and `sections`.
pub(super) const FILE: &str = "profile/tooltip.toml";

/// Whether the pinned engine draws a sectioned tooltip (IWN-058's `tooltip.sections`).
pub(super) fn sections_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("tooltip.sections").is_some())
}

/// The heading above the box, the group of the header's controls and those controls by their header field.
const HEADING: &str = "str_equip";
const MAIN: &str = "base_main";
const HEADER: [(&str, &str); 6] = [
    ("name", "str_Name"),
    ("grade", "str_Grade"),
    ("kind", "str_type"),
    ("durability", "str_Durabillity"),
    ("durability_bar", "pro_Durabillity"),
    ("icon", "img_icon"),
];
/// The group of the line texts, the stem of their names and their count.
const LINES: (&str, &str, usize) = ("Base_str", "string_", 30);
/// The bars between sections (`img_bar_0` and `img_bar_1` always show), the backgrounds, and the sections a bar
/// follows.
const BARS: [&str; 5] = ["img_bar_2", "img_bar_3", "img_bar_4", "img_bar_5", "img_bar_6"];
const BACKS: [&str; 2] = ["img_back2", "img_back"];
const BAR_AFTER: [i64; 6] = [1, 2, 3, 4, 5, 6];
/// The width: narrow, wide past this many characters; the root's and the backgrounds' extra width.
const WIDTH: (i64, i64, i64) = (290, 400, 40);
const ROOT_EXTRA: i64 = 20;
const BACK_EXTRA: i64 = 10;
/// The worn item's box beside the hovered one, while Ctrl is held, under the heading "Equipment".
const COMPARE: (&str, u32) = ("ctrl", 42054);

/// What the report says the sectioned tooltip leaves out: the later client's lines CS has no value for.
pub(super) const LEFT_OUT: &str = "the later tooltip's skill option (4594), class defence, binding (19015, 19016, 4613), \
     one-time trade and set weight and contribution lines are left out, CS having no value for them; its colours are \
     the defaults, not the player's own";

/// The old file's background, which a sectioned tooltip does without: it sizes its backs instead (IWN-058).
pub(super) const BLANK: [&str; 1] = ["mins"];

/// The controls `item_info`'s entry needs, with an engine that takes `tooltip.sections`; none without.
pub(super) fn item_info_names() -> Vec<String> {
    names_with(sections_declared())
}

fn names_with(declared: bool) -> Vec<String> {
    if !declared {
        return Vec::new();
    }
    let (group, stem, count) = LINES;
    let mut names = vec![HEADING.to_owned()];
    names.extend(HEADER.iter().map(|(_, id)| format!("{MAIN}/{id}")));
    names.extend((0..count).map(|n| format!("{group}/{stem}{n}")));
    names.extend(BARS.iter().chain(&BACKS).map(|id| (*id).to_owned()));
    names
}

/// `item_info` (MAP-410A): all sample texts go; the engine writes the header's and the lines'.
pub(super) fn rewrite_item_info(root: &mut LayoutNode) -> Result<(), String> {
    rewrite_with(root, sections_declared())
}

fn rewrite_with(root: &mut LayoutNode, declared: bool) -> Result<(), String> {
    if !declared {
        return Ok(());
    }
    clear_texts(root, HEADING)?;
    let at = child_at(root, MAIN)?;
    let main = &mut root.children[at];
    for (_, id) in HEADER {
        clear_texts(main, id)?;
    }
    let (group, stem, count) = LINES;
    let at = child_at(root, group)?;
    let lines = &mut root.children[at];
    for n in 0..count {
        clear_texts(lines, &format!("{stem}{n}"))?;
    }
    Ok(())
}

/// Empties the text of `parent`'s child `id`, if it is a text.
fn clear_texts(parent: &mut LayoutNode, id: &str) -> Result<(), String> {
    let at = child_at(parent, id)?;
    if let layout::NodeKind::Text(text) = &mut parent.children[at].kind {
        text.text = None;
    }
    Ok(())
}

/// `tooltip.sections` (IWN-058) for the later file.
pub(super) fn sections() -> Value {
    let strings = |ids: &mut dyn Iterator<Item = String>| Value::Array(ids.map(Value::String).collect());
    let mut header = Table::new();
    header.insert("heading".into(), Value::String(HEADING.into()));
    for (field, id) in HEADER {
        header.insert(field.into(), Value::String(format!("{MAIN}/{id}")));
    }
    let (group, stem, count) = LINES;
    let (narrow, wide, chars) = WIDTH;
    let (key, heading) = COMPARE;
    Value::Table(Table::from_iter([
        ("header".to_owned(), Value::Table(header)),
        (
            "lines".to_owned(),
            strings(&mut (0..count).map(|n| format!("{group}/{stem}{n}"))),
        ),
        (
            "bars".to_owned(),
            strings(&mut BARS.iter().map(|id| (*id).to_owned())),
        ),
        (
            "bar_after".to_owned(),
            Value::Array(BAR_AFTER.iter().map(|n| Value::Integer(*n)).collect()),
        ),
        (
            "width".to_owned(),
            Value::Table(Table::from_iter([
                ("narrow".to_owned(), Value::Integer(narrow)),
                ("wide".to_owned(), Value::Integer(wide)),
                ("chars".to_owned(), Value::Integer(chars)),
            ])),
        ),
        ("root_extra".to_owned(), Value::Integer(ROOT_EXTRA)),
        ("back_extra".to_owned(), Value::Integer(BACK_EXTRA)),
        (
            "backs".to_owned(),
            strings(&mut BACKS.iter().map(|id| (*id).to_owned())),
        ),
        (
            "compare".to_owned(),
            Value::Table(Table::from_iter([
                ("key".to_owned(), Value::String(key.into())),
                ("heading".to_owned(), Value::String(format!("ko.text.{heading}"))),
            ])),
        ),
    ]))
}

/// MAP-410A's colours.
const RED: i64 = 0xFFF1_5F5F;
const YELLOW: i64 = 0xFFFF_FF00;
/// The colour MAP-410 gives a requirement not met and a restriction, which the later look draws as [`RED`].
const OLD_RED: i64 = 0xFFFF_3C3C;
/// Section 6: the grade lines in the grade's colour, by `rarity`.
const GRADE_COLOURS: [(i64, i64); 4] = [
    (4, 0xFFDC_C77C),
    (5, 0xFF7F_FF00),
    (11, 0xFFFF_83A6),
    (12, 0xFFFF_AD4D),
];
/// The header's grade text, by `rarity`, in the name's colours.
const GRADES: [(i64, u32); 9] = [
    (0, 2402),
    (1, 2404),
    (2, 2403),
    (3, 2401),
    (4, 2405),
    (5, 2406),
    (6, 2407),
    (11, 2409),
    (12, 2408),
];
/// The kind's suffix where the player's race or class doesn't fit, and the line naming the worn item compared.
const UNFIT: u32 = 3036;
const COMPARED: u32 = 18500;
/// The condition another step puts before every row the mall's tooltip doesn't show.
const MALL_GUARD: &str = "ctx != mall & ";

/// Each section's rows by their key (a rule row's `part`, an `extras` row's "extras", else its text), in the
/// section's order, with its alignment; keys sharing a place keep the rows' own order.
const SECTIONS: [(i64, &str, &[&[&str]]); 7] = [
    (
        1,
        "centre",
        &[&[
            "ko.tooltip.4523",
            "ko.tooltip.15715",
            "ko.tooltip.4552",
            "items.mall.price",
            "ko.stall.price",
        ]],
    ),
    (
        2,
        "left",
        &[
            &["line6"],
            &["line7"],
            &["ko.tooltip.4507"],
            &["line9"],
            &["line10"],
            &["ko.tooltip.4526"],
            &["extras", "{state}"],
            &["line16"],
            &["line15"],
            &["line14"],
            &["line17"],
            &["line22"],
        ],
    ),
    (
        3,
        "left",
        &[
            &["line11"],
            &["ko.tooltip.4541", "ko.tooltip.4558"],
            &["line21"],
            &["line19"],
            &["line20"],
            &["ko.tooltip.4324", "ko.tooltip.4326"],
        ],
    ),
    (4, "centre", &[&["line25"], &["line23"], &["line28"], &["line24"]]),
    (5, "left", &[&["ko.tooltip.10737"]]),
    (
        6,
        "centre",
        &[
            &[
                "ko.text.4562",
                "ko.text.4563",
                "ko.text.4564",
                "line35",
                "ko.text.4583",
                "ko.text.4561",
                "ko.text.4585",
                "ko.text.4584",
            ],
            &["ko.text.15117"],
            &["*{description}*"],
        ],
    ),
    (7, "right", &[&["ko.text.4580", "ko.text.4581"]]),
];

/// Section 6's grade rows, drawn in the grade's colours.
const GRADE_ROWS: [&str; 8] = [
    "ko.text.4562",
    "ko.text.4563",
    "ko.text.4564",
    "line35",
    "ko.text.4583",
    "ko.text.4561",
    "ko.text.4585",
    "ko.text.4584",
];
/// The kind names (51m §3.4.4), the header's `kind`.
const KINDS: std::ops::RangeInclusive<u32> = 2501..=2536;
/// The rows whose lines the header stands for or MAP-410A leaves out: the set and grade-word line, and the
/// durability rows, which the header's `durability` takes.
const DROPPED: [&str; 2] = ["ko.text.6815", "ko.text.6820"];
const DURABILITY_ROWS: [&str; 2] = ["ko.tooltip.4536", "ko.tooltip.4524"];
/// The race names and the class names (51m §3.4.4), whose rows go; where they are drawn red the kind is unfit.
const RACES: [u32; 8] = [3602, 3603, 3604, 3605, 3606, 3607, 3608, 3103];
const CLASSES: [std::ops::RangeInclusive<u32>; 2] = [1304..=1316, 1401..=1421];

/// Where a row goes.
enum Place {
    Header(&'static str),
    Section(i64, &'static str, usize),
    /// Left out; with the condition under which it showed the item unfit, for the kind's suffix.
    Dropped(Option<String>),
    /// A durability row, which the header's `durability` takes, with its condition.
    Durability(String),
}

fn text_number(text: &str) -> Option<u32> {
    text.strip_prefix("ko.text.")?.parse().ok()
}

fn key_of(row: &Table) -> String {
    if row.get("rule").and_then(Value::as_bool) == Some(true) {
        return row
            .get("part")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
    }
    if row.get("extras").and_then(Value::as_bool) == Some(true) {
        return "extras".to_owned();
    }
    row.get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The condition under which a race or class row is drawn red: its own `when` and its first colour's.
fn unfit_when(row: &Table) -> Result<String, String> {
    let when = row.get("when").and_then(Value::as_str).unwrap_or("true");
    let colour = row
        .get("colours")
        .and_then(Value::as_array)
        .and_then(|colours| colours.first())
        .and_then(|colour| colour.get("when"))
        .and_then(Value::as_str)
        .unwrap_or("true");
    if when.contains('|') || colour.contains('|') {
        return Err(format!("the race or class row `{when}` has an alternative"));
    }
    Ok(if colour == "true" {
        when.to_owned()
    } else {
        format!("{when} & {colour}")
    })
}

fn place_of(row: &Table) -> Result<Place, String> {
    let key = key_of(row);
    let when = row.get("when").and_then(Value::as_str).unwrap_or("true");
    if key == "{name}" {
        return Ok(Place::Header("name"));
    }
    if DROPPED.contains(&key.as_str()) {
        return Ok(Place::Dropped(None));
    }
    if DURABILITY_ROWS.contains(&key.as_str()) {
        return Ok(Place::Durability(when.to_owned()));
    }
    if let Some(number) = text_number(&key) {
        if KINDS.contains(&number) {
            return Ok(Place::Header("kind"));
        }
        if RACES.contains(&number) || CLASSES.iter().any(|range| range.contains(&number)) {
            return Ok(Place::Dropped(Some(unfit_when(row)?)));
        }
    }
    if key.is_empty() {
        // The rows without a text: an unknown kind's, an unknown class's and the blank line before the
        // description, which the later look leaves out.
        if when.contains("ko_class not in") {
            return Ok(Place::Dropped(Some(unfit_when(row)?)));
        }
        if when.contains("kind not in") {
            return Ok(Place::Header("kind"));
        }
        if when.contains("description != null") {
            return Ok(Place::Dropped(None));
        }
    }
    for (section, align, places) in SECTIONS {
        if let Some(at) = places.iter().position(|keys| keys.contains(&key.as_str())) {
            return Ok(Place::Section(section, align, at));
        }
    }
    Err(format!(
        "MAP-410A: the tooltip row `{key}` (`{when}`) has no place in the later tooltip"
    ))
}

fn colour(when: &str, colour: i64) -> Value {
    Value::Table(Table::from_iter([
        ("when".to_owned(), Value::String(when.into())),
        ("colour".to_owned(), Value::Integer(colour)),
    ]))
}

/// The row's colours with MAP-410's red as the later look's.
fn redden(row: &mut Table) {
    if let Some(colours) = row.get_mut("colours").and_then(Value::as_array_mut) {
        for entry in colours {
            if let Some(value) = entry.get_mut("colour")
                && value.as_integer() == Some(OLD_RED)
            {
                *value = Value::Integer(RED);
            }
        }
    }
}

fn row(when: String, text: String, to: Option<&str>, colours: Vec<Value>) -> Value {
    let mut row = Table::new();
    row.insert("when".into(), Value::String(when));
    row.insert("text".into(), Value::String(text));
    if let Some(to) = to {
        row.insert("to".into(), Value::String(to.into()));
    }
    if !colours.is_empty() {
        row.insert("colours".into(), Value::Array(colours));
    }
    Value::Table(row)
}

/// A row of the rule's `part` filling the header control of the same name (Q-2598).
fn rule_row(when: String, part: &str) -> Value {
    Value::Table(Table::from_iter([
        ("when".to_owned(), Value::String(when)),
        ("text".to_owned(), Value::String(String::new())),
        ("rule".to_owned(), Value::Boolean(true)),
        ("part".to_owned(), Value::String(part.into())),
        ("to".to_owned(), Value::String(part.into())),
    ]))
}

/// MAP-410A: the profile's tooltip rows for the later file: the header's rows first, then each section's rows in
/// its order. A row that has no place is an error, so none is lost unseen.
pub(super) fn sectioned_lines(lines: &[Value]) -> Result<Vec<Value>, String> {
    let guard = if lines
        .iter()
        .filter_map(|line| line.get("when").and_then(Value::as_str))
        .any(|when| when.starts_with(MALL_GUARD))
    {
        MALL_GUARD
    } else {
        ""
    };
    let mut name = None;
    let mut kinds = Vec::new();
    let mut unfit = Vec::new();
    let mut durability: Vec<String> = Vec::new();
    let mut placed: Vec<(i64, usize, usize, Value)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Some(table) = line.as_table() else {
            return Err("MAP-410A: a tooltip row is not a table".into());
        };
        let mut table = table.clone();
        match place_of(&table)? {
            Place::Header(to) => {
                table.remove("align");
                table.remove("style");
                if to == "kind" {
                    table.remove("colours");
                } else {
                    name = Some(table.get("colours").cloned());
                }
                table.insert("to".into(), Value::String(to.into()));
                if to == "kind" {
                    kinds.push(Value::Table(table));
                } else {
                    placed.push((0, 0, index, Value::Table(table)));
                }
            }
            Place::Dropped(when) => unfit.extend(when),
            Place::Durability(when) => {
                if !durability.contains(&when) {
                    durability.push(when);
                }
            }
            Place::Section(section, align, at) => {
                let rule = table.get("rule").and_then(Value::as_bool) == Some(true);
                redden(&mut table);
                // Section 2's own rows are white; the rule's lines take their colours from the rule.
                if section == 2 && !rule {
                    table.remove("colours");
                }
                if GRADE_ROWS.contains(&key_of(&table).as_str()) && !rule {
                    table.insert(
                        "colours".into(),
                        Value::Array(
                            GRADE_COLOURS
                                .iter()
                                .map(|(rarity, value)| colour(&format!("rarity = {rarity}"), *value))
                                .collect(),
                        ),
                    );
                }
                if key_of(&table) == "*{description}*" {
                    table.insert("wrap".into(), Value::Boolean(true));
                }
                if !rule {
                    table.insert("align".into(), Value::String(align.into()));
                }
                table.insert("section".into(), Value::Integer(section));
                placed.push((section, at, index, Value::Table(table)));
            }
        }
    }
    let Some(name) = name else {
        return Err("MAP-410A: the tooltip has no name row".into());
    };
    // The header: the heading, from the rule (Q-2598); the grade in the name's colours, then the kind, red with
    // its suffix where the item is unfit; the durability, from the rule, where the durability rows showed.
    let name_colours: Vec<Value> = name
        .and_then(|colours| colours.as_array().cloned())
        .unwrap_or_default();
    let mut header = vec![rule_row(format!("{guard}true"), "heading")];
    header.extend(GRADES.iter().map(|(rarity, text)| {
        row(
            format!("{guard}rarity = {rarity}"),
            format!("ko.text.{text}"),
            Some("grade"),
            name_colours.clone(),
        )
    }));
    header.extend(kinds);
    if !unfit.is_empty() {
        header.push(row(
            unfit.join(" | "),
            format!("ko.text.{UNFIT}"),
            Some("kind"),
            vec![colour("true", RED)],
        ));
    }
    if !durability.is_empty() {
        header.push(rule_row(durability.join(" | "), "durability"));
    }
    // Section 6 ends with the line naming the worn item the second box shows.
    let mut compared = row(
        format!("{guard}compare_with"),
        format!("ko.text.{COMPARED}"),
        None,
        vec![colour("true", YELLOW)],
    );
    if let Some(table) = compared.as_table_mut() {
        table.insert("align".into(), Value::String("centre".into()));
        table.insert("section".into(), Value::Integer(6));
    }
    placed.push((6, usize::MAX, usize::MAX, compared));
    placed.sort_by_key(|(section, at, index, _)| (*section, *at, *index));
    let mut out: Vec<Value> = Vec::new();
    let mut rest = placed.into_iter().peekable();
    while let Some((0, ..)) = rest.peek() {
        out.extend(rest.next().map(|(.., line)| line));
    }
    out.extend(header);
    out.extend(rest.map(|(.., line)| line));
    Ok(out)
}

/// The tooltip rule's file. Its later part takes the place of the chunk's export, so that 1534's chunk is as it was.
pub(super) const RULE: &str = "profile/rules/tooltip_extra.luau";
const RULE_EXPORT: &str = "return {tooltip_extra = tooltip_extra}";
const RULE_LATER: &str = include_str!("../../rules/tooltip_extra_later.luau");
/// The durability line (MAP-410A): text 4614, then the current and the maximum durability and the percent, white,
/// [`RED`] below 25 percent.
pub(super) const DURABILITY: (&str, &str) = (
    "ko.tooltip.durability",
    "{label} : {current} / {maximum} ({percent}%)",
);
const DURABILITY_LABEL: u32 = 4614;
const DURABILITY_LOW: i64 = 25;
/// The heading's texts: a worn item's, in the shop's buying and selling windows, the bag's and a magic bag's.
const HEADING_WORN: u32 = 42054;
const HEADING_SHOP: (u32, u32) = (37115, 37116);
const HEADING_BAG: u32 = 42052;
const HEADING_MAGIC_BAG: u32 = 42053;
/// The inventory's areas, whose keys name the bag and the magic bags.
const AREAS: &str = include_str!("../../inventory_areas.toml");

/// The rule's colours (KOP-127) and the later look's for them (MAP-410A).
const WHITE: i64 = 0xFFFF_FFFF;
const GREEN: i64 = 0xFF80_FF00;
const BLUE: i64 = 0xFF80_80FF;
const OLD_GREY: i64 = 0xFF96_9696;
const CYAN: i64 = 0xFF5C_D1E5;
const AZURE: i64 = 0xFF1E_90FF;
const GREY: i64 = 0xFF80_8080;
/// Each rule part's alignment and the colours its lines change from and to; `line35` is in the grade's colour.
/// A rule part, its alignment, and the colours its lines change from and to.
type Part = (&'static str, &'static str, &'static [(i64, i64)]);
const PARTS: [Part; 18] = [
    ("line6", "left", &[]),
    ("line7", "left", &[]),
    ("line9", "left", &[]),
    ("line10", "left", &[]),
    ("line11", "left", &[]),
    ("line14", "left", &[(GREEN, CYAN)]),
    ("line15", "left", &[(GREEN, CYAN)]),
    ("line16", "left", &[(GREEN, CYAN)]),
    ("line17", "left", &[(GREEN, CYAN)]),
    ("line22", "left", &[(GREEN, CYAN)]),
    ("line19", "left", &[(OLD_RED, RED)]),
    ("line20", "left", &[(OLD_RED, RED)]),
    ("line21", "left", &[(OLD_RED, RED)]),
    ("line23", "centre", &[(GREEN, AZURE)]),
    ("line24", "left", &[(GREEN, AZURE)]),
    ("line25", "centre", &[(GREEN, CYAN), (OLD_GREY, GREY)]),
    ("line28", "centre", &[(BLUE, AZURE)]),
    ("line35", "centre", &[]),
];

/// The heading's colour: its control's in the later file, grey.
pub(super) fn heading_colour(root: &LayoutNode) -> Result<u32, String> {
    let at = child_at(root, HEADING)?;
    match &root.children[at].kind {
        layout::NodeKind::Text(text) => Ok(text.colour),
        _ => Err(format!("MAP-410A: `{HEADING}` is not a text")),
    }
}

fn hex(colour: i64) -> String {
    format!("0x{colour:08X}")
}

/// The heading's text by area: the bag's and the magic bags'.
fn heading_areas() -> Result<Vec<(i64, u32)>, String> {
    let areas: Table = toml::from_str(AREAS).map_err(|error| error.to_string())?;
    let rows = areas.get("row").and_then(Value::as_array).into_iter().flatten();
    let areas: Vec<(i64, u32)> = rows
        .filter_map(|row| {
            let id = row.get("id")?.as_integer()?;
            let key = row.get("key")?.as_str()?;
            let text = if key == "bag" {
                HEADING_BAG
            } else if key.starts_with("magic_bag") {
                HEADING_MAGIC_BAG
            } else {
                return None;
            };
            Some((id, text))
        })
        .collect();
    if !areas.iter().any(|(_, text)| *text == HEADING_BAG) {
        return Err("MAP-410A: the inventory has no bag".into());
    }
    Ok(areas)
}

/// `LATER`, the rule's table by part for the later look (MAP-410A, Q-2598).
fn later_table(heading: u32) -> Result<String, String> {
    let areas: Vec<String> = heading_areas()?
        .iter()
        .map(|(area, text)| format!("[{area}] = {text}"))
        .collect();
    let (buy, sell) = HEADING_SHOP;
    let (text, _) = DURABILITY;
    let mut out = String::from(
        "\n-- MAP-410A (Q-2598): the later look's colours and alignments by part.\nlocal LATER = {\n",
    );
    out += &format!(
        "    heading = {{colour = {}, worn = {HEADING_WORN}, shop_buy = {buy}, shop_sell = {sell}, areas = {{{}}}}},\n",
        hex(heading.into()),
        areas.join(", ")
    );
    out += &format!(
        "    durability = {{text = \"{text}\", label = {DURABILITY_LABEL}, colour = {}, low = {}, below = {DURABILITY_LOW}}},\n",
        hex(WHITE),
        hex(RED)
    );
    out += "    parts = {\n";
    for (part, align, colours) in PARTS {
        out += &format!("        {part} = {{align = \"{align}\"");
        if !colours.is_empty() {
            let colours: Vec<String> = colours
                .iter()
                .map(|(from, to)| format!("[{}] = {}", hex(*from), hex(*to)))
                .collect();
            out += &format!(", colours = {{{}}}", colours.join(", "));
        }
        if part == "line35" {
            let rarity: Vec<String> = GRADE_COLOURS
                .iter()
                .map(|(rarity, colour)| format!("[{rarity}] = {}", hex(*colour)))
                .collect();
            out += &format!(", rarity = {{{}}}", rarity.join(", "));
        }
        out += "},\n";
    }
    out += "    },\n}\n\n";
    Ok(out)
}

/// The rule's chunk with its later part: the table by part, the `heading` and `durability` parts, and the other
/// parts' lines in the look's colours and alignments.
pub(super) fn later_rule(chunk: &str, heading: u32) -> Result<String, String> {
    let Some(body) = chunk.trim_end().strip_suffix(RULE_EXPORT) else {
        return Err("MAP-410A: the tooltip rule does not end with its export".into());
    };
    Ok(format!("{body}{}{RULE_LATER}", later_table(heading)?))
}

#[cfg(test)]
mod tests;
