//! Registry names and placement from MAP-126, MAP-198, and 51f §1.5.

use serde::Serialize;
use toml::{Table, Value};

use super::*;
use crate::asset::ValidatedAsset;
use crate::server::{clans, war};

#[derive(Clone, Default, Serialize)]
struct Window {
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    place: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    styles: Vec<WindowStyle>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    save_position: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    slide: Option<Slide>,
    // LAY-040 `template` (UIS-027): never shown itself; behaviour shows copies of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    template: bool,
    // LAY-040 `form` (Q-2196): `older` on an older client's own front-end window that MAP-198A registers, which
    // TST-041's way in checks by the older route; absent (`current`) otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    form: Option<&'static str>,
    // LAY-041 (Q-2205): the stock client centres these by halves, W ÷ 2 − w ÷ 2, each quotient truncated.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    centre_halves: bool,
}

/// MAP rows 43 and 31 (LAY-041, Q-2205): the windows the stock client centres by halves, the reset bill and the trade's
/// count and price box; the change menu, exit menu and warp list centre as (W − w) ÷ 2.
const CENTRED_BY_HALVES: [&str; 2] = ["reset_bill", "count_dialog"];

#[derive(Clone, Serialize)]
struct Slide {
    from: &'static str,
    speed: u32,
    min_step: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    speed_out: Option<u32>,
}

/// MAP-156 (Q-2172): the buff bar's generated layout, for a client without `co_buffer`: an empty, transparent
/// `img_bar` the size of 1534's.
pub(crate) const GENERATED_BUFF_BAR: &str = "ui/ko_buff_bar.cslayout";
pub(super) const GENERATED_BUFF_BAR_LAYOUT: &str = "format = 1\ndesign_size = [1024, 768]\n\n[root]\nkind = \"window\"\n\
    id = \"buff_bar\"\nrect = [0, 0, 15, 32]\n\n[[root.children]]\nkind = \"image\"\nid = \"img_bar\"\nrect = [0, 0, 15, 32]\n";

/// The window registry's bytes, whether MAP-672's report check substitute was taken and whether the buff bar takes
/// its generated layout (Q-2172).
pub(super) fn window_registry(
    table: &UiTable,
    context: &ConversionContext<'_>,
) -> FormatResult<(Vec<u8>, bool, bool)> {
    let mut windows = BTreeMap::new();
    let mut names = BTreeMap::new();
    let mut substituted_report_check = false;
    let mut generated_buff_bar = false;
    let reserved: BTreeSet<_> = (2..=COLUMN_COUNT).filter_map(window_name).collect();
    for column in (2..=COLUMN_COUNT).filter(|&column| !unregistered(column)) {
        let name = window_name(column).map_or_else(
            || {
                column_stem(table, column)
                    .filter(|stem| {
                        !stem.starts_with("column_")
                            && !reserved.contains(stem.as_str())
                            && !windows.contains_key(stem)
                    })
                    .unwrap_or_else(|| format!("column_{column}"))
            },
            str::to_owned,
        );
        let (mut place, mut styles, slide) = placement(&name);
        // MAP-126 (Q-1950, Q-1956): a version's own screen anchor for the window (the 1.298 task bar's, chat's, info
        // box's and hot-key bar's). Its offset's spans are added below, once every window's layout is known.
        if let Some((edge, _)) = crate::version::window_anchor(context.index.version(), &name) {
            place = Some(anchor(edge, [0, 0], None));
        }
        for style in client_styles(&name) {
            if !styles.contains(&style) {
                styles.push(style);
            }
        }
        // CONV-062 (Q-1836): a window whose own column the client version lacks takes the version's column for it
        // (the 1.298 HP bar and task bar, `docs/versions/ko1298.md`).
        let source = crate::version::window_column(context.index.version(), &name).unwrap_or(column);
        let mut layout = column_layout(table, source, context)?;
        // MAP-198A (Q-2129, Q-2131): a front-end window with no layout the client ships takes its older window. A
        // client that ships the shared create and select layouts draws those, although its table names separate
        // per-nation ones (the stock 1.298 client, MAP-198, Q-2257).
        let mut form = None;
        if let Some(older) = crate::version::older_front_column(&name, &table.rows)
            && layout.is_none()
            && let Some(older) = column_layout(table, older, context)?
        {
            layout = Some(older);
            // LAY-040 (Q-2196): the registry says so, for TST-041's way in.
            form = Some("older");
        }
        let mut window = Window {
            layout,
            place,
            styles,
            slide,
            save_position: matches!(name.as_str(), "chat" | "info_box" | "hotkeys" | "minimap"),
            // MAP-741 row 208: the familiar's speech balloon is a template.
            template: name == "familiar_balloon",
            form,
            centre_halves: CENTRED_BY_HALVES.contains(&name.as_str()),
        };
        if name == "report_check" && window.layout.is_none() {
            let fallback = Target::Layout.asset_id("ui_us/co_check_us.uif")?;
            if context
                .package
                .is_some_and(|package| package.asset(&fallback).is_some())
            {
                window.layout = Some(Value::String(fallback.to_string()));
                substituted_report_check = true;
            }
        }
        // MAP-156 (Q-2172): a client without `co_buffer` (1.298 and older) draws its buffs straight onto the screen;
        // the bar takes a generated layout so the buff list, tooltips, blinking and cancel work as on 1534.
        if name == "buff_bar"
            && window.layout.is_none()
            && matches!(
                context.index.version(),
                crate::version::ClientVersion::Ko1298
                    | crate::version::ClientVersion::Ko1264
                    | crate::version::ClientVersion::Ko1268
                    | crate::version::ClientVersion::Ko1097
            )
        {
            window.layout = Some(Value::String(GENERATED_BUFF_BAR.into()));
            generated_buff_bar = true;
        }
        // MAP-198B (Q-2258): the classic login (GST-052B) puts its window's bottom edge on the viewport's, once the
        // pinned schema declares the form; until then the older login keeps its place.
        if name == "login" && window.form.is_some() && classic_login(&window, context)? {
            window.place = Some(anchor("bottom", [0, 0], None));
        }
        keep_layout_x(&mut window, context)?;
        if name == "world_map" {
            let mut variants = Vec::new();
            for (width, column) in [(0, 147), (1280, 148), (1600, 149)] {
                if let Some(layout) =
                    layout_id(table.rows.iter().find(|row| row.nation == 2), column, context)?
                {
                    variants.push(Value::Table(Table::from_iter([
                        ("min_width".into(), Value::Integer(width)),
                        ("layout".into(), Value::String(layout)),
                    ])));
                }
            }
            if !variants.is_empty() {
                window.place = Some(Value::Table(Table::from_iter([(
                    "by_width".into(),
                    Value::Array(variants),
                )])));
            }
        }
        names.insert(column, name.clone());
        windows.insert(name, window);
    }
    version_anchor_spans(&mut windows, context)?;
    // MAP-402 (Q-1561): the pages shown as tabs of `status` (`status_page`, `friends`, CSC-020's clan and knights
    // pages, and MAP-580's alliance pages) are placed against the frame at their root's origin in the frame's file coordinates, so they follow it
    // through its slide (the stock pages are children of the frame). LAY-041 sets a `top-left` anchor with `after`
    // above its reference, so the page is anchored `bottom-left` with the frame's height taken off the offset: its
    // top lands at the frame's top plus the origin (MAP-402, Q-1562). The x is the page root's left x less the frame's,
    // and the frame's own anchor keeps the frame's x (MAP-126), so each page already keeps its layout's own x; these
    // anchors are written after `keep_layout_x` and take nothing more.
    // MAP-402 (Q-2082): MAP-797's 1.298 quest page (column 10, `btn_quest`'s page) is placed as the other tabs are.
    let quest_page = (context.index.version() == crate::version::ClientVersion::Ko1298)
        .then(|| names.get(&KO1298_QUEST_PAGE).cloned())
        .flatten()
        .unwrap_or_default();
    for (page, column) in [
        ("status_page", 8),
        ("friends", 11),
        ("clan", 9),
        ("clan_alt", 73),
        ("alliance_leader", 74),
        ("alliance_member", 75),
        (quest_page.as_str(), KO1298_QUEST_PAGE),
    ] {
        if let Some(window) = windows.get_mut(page)
            && let Some(offset) = page_offset(table, column, context)?
        {
            window.place = Some(anchor("bottom-left", offset, Some("status")));
        }
    }
    if let Some(shop) = windows.get("shop").cloned() {
        windows.insert("mall".into(), shop);
    }
    // MAP-636 (Q-2584, Q-2631): a registered window that would open in the screen's corner fails the conversion.
    let cornered = cornered_windows(&windows, context)?;
    if !cornered.is_empty() {
        return Err(format!(
            "MAP-636 (Q-2584): {} start within 8 px of the corner with no place, no dock style and no placing \
             behaviour",
            cornered.join(", ")
        )
        .into());
    }
    // MAP-636: the siege's child dialog uses the same layout (column 100) as the nation confirmation.
    if let Some(confirm) = windows.get("nation_confirm").cloned() {
        windows.insert("confirm_box".into(), confirm);
    }
    Ok((
        toml::to_string(&windows)?.into_bytes(),
        substituted_report_check,
        generated_buff_bar,
    ))
}

/// MAP-636 (Q-2584): the windows their behaviour places, which may start in the corner with no `place`: the
/// pinned client moves each when it shows it, or never shows it as a window.
const PLACED_BY_BEHAVIOUR: [&str; 34] = [
    // Centred by their own code.
    "arena_count",
    "arena_create",
    "arena_list",
    "arena_message",
    "arena_password",
    "catapult",
    "class_change",
    "mail_alarm",
    "map_vote",
    "party_board",
    "quest_complete",
    "report_check",
    "world_entry",
    // At the cursor.
    "item_info",
    "loot",
    "player_menu",
    "repair_tip",
    "tooltip",
    // Against the HUD or a screen edge.
    "buff_bar",
    "event_content",
    "event_strip_notice",
    "event_strip_premium",
    "event_strip_quest",
    "familiar_vitals",
    "quest_tracker",
    "war_timer",
    // Docked at the profile's `fam.bar.start_dock` until the player moves it (KOP-266, Q-2631).
    "familiar_bar",
    // In the whisper stack.
    "party_ask_bar",
    "whisper_folded",
    "whisper_open",
    // Over a character's head.
    "room_title",
    "stall_board",
    "stall_board_wide",
    // A template whose controls other windows copy.
    "check_button",
];

/// MAP-636 (Q-2584): the quest viewer is centred by its code once its rows are fitted, which needs the layout's
/// bottom group.
const QUEST_VIEWER: (&str, &str) = ("quest_viewer", "group_bottom");

/// MAP-636 (Q-2584): the registered windows whose layout starts within 8 px of the top-left corner, with neither a
/// `place` nor a dock style, and not on [`PLACED_BY_BEHAVIOUR`]: they would open in the screen's corner.
fn cornered_windows(
    windows: &BTreeMap<String, Window>,
    context: &ConversionContext<'_>,
) -> FormatResult<Vec<String>> {
    // Only the windows registered by name: a column a version names by its own stem places itself as that version
    // does.
    let registered: BTreeSet<&str> = (2..=COLUMN_COUNT).filter_map(window_name).collect();
    let mut cornered = Vec::new();
    for (name, window) in windows {
        if !registered.contains(name.as_str())
            || window.place.is_some()
            || window.template
            || window
                .styles
                .iter()
                .any(|style| matches!(style, WindowStyle::DockLeft | WindowStyle::DockRight))
            || PLACED_BY_BEHAVIOUR.contains(&name.as_str())
        {
            continue;
        }
        if let Some(layout) = window_root_layout(window, context)?
            && cornered_at(layout.root.rect)
            && !(name == QUEST_VIEWER.0 && layout.root.find_path([QUEST_VIEWER.1]).is_some())
        {
            cornered.push(name.clone());
        }
    }
    Ok(cornered)
}

/// MAP-636 (Q-2584): whether a layout's root starting at `rect` lies within 8 px of the top-left corner.
fn cornered_at([left, top, ..]: [i32; 4]) -> bool {
    (0..=8).contains(&left) && (0..=8).contains(&top)
}

/// The UI table column of MAP-797's 1.298 quest page (`ka_page_quest`, 51g §2.4).
const KO1298_QUEST_PAGE: usize = 10;

/// UI resource table columns that get no window.
fn unregistered(column: usize) -> bool {
    matches!(
        column,
        TARGET_SHAPE
            // MAP-230 and MAP-700: `Co_Help`.
            | 22
            // MAP-445: the exchange window nothing opens and the storage password window.
            | 34 | 107
            // MAP-636 (Q-2631): the older character selection window nothing opens.
            | 25
            // MAP-210 (51j §12.1): `co_Dead`, loaded but never shown.
            | 53
            // MAP-819: the store window and the web page window.
            | 79 | 109
            // MAP-821: the user item rental windows (`co_rental_*` after `npc_menu_rental`).
            | 113..=117
            // MAP-230 (KOP-099): the video recording windows.
            | 223..=225
    )
}

/// UI resource table columns whose layout files are not converted either: MAP-819's store and web page windows
/// (79, 109), MAP-445's storage password window (107, "not shipped") and, as in MAP-819 (Q-1553), the "not
/// registered" columns of MAP-210 (53), MAP-821 (113 to 117) and MAP-230 (223 to 225). MAP-700's column 22 is
/// `profile::helper::omit_asset`'s. MAP-445's column 34 is only "not registered": its layout stays an asset.
pub(super) fn unconverted(column: usize) -> bool {
    matches!(column, 53 | 79 | 107 | 109 | 113..=117 | 223..=225)
}

/// The layout files of the `unconverted` columns (51g §2.4: every row names `ui_us\<stem>_us.uif`, and these
/// stems are the same in both rows).
pub(crate) fn unconverted_file(key: &str) -> bool {
    matches!(
        key.rsplit('/').next(),
        Some(
            "co_shoppingmall_us.uif"
                | "co_webpage_us.uif"
                | "co_inn_password_us.uif"
                // Q-1553: MAP-210's column 53, MAP-821's 113 to 117 and MAP-230's 223 to 225.
                | "co_dead_us.uif"
                | "co_rental_transaction_us.uif"
                | "co_rental_entry_us.uif"
                | "co_rental_item_us.uif"
                | "co_rental_message_us.uif"
                | "co_rental_count_us.uif"
                | "co_movie_save_us.uif"
                | "co_movie_resolution_us.uif"
                | "co_movie_result_us.uif"
        )
    )
}

fn layout_id(
    row: Option<&UiRow>,
    column: usize,
    context: &ConversionContext<'_>,
) -> FormatResult<Option<String>> {
    let Some(path) = row
        .and_then(|row| row.path(column))
        .filter(|path| !path.is_empty())
    else {
        return Ok(None);
    };
    let Some(source) = context.resolve(path).filter(|key| extension(key) == Some("uif")) else {
        return Ok(None);
    };
    let id = Target::Layout.asset_id(source)?;
    Ok(context
        .package
        .is_some_and(|package| package.asset(&id).is_some())
        .then(|| id.to_string()))
}

/// MAP-402: a status page's root origin less the frame's (column 7), with the frame's height taken off y for the
/// `bottom-left` anchor, from the converted layouts of the first nation row (1, then 2) whose frame and page
/// layouts both converted.
fn page_offset(
    table: &UiTable,
    column: usize,
    context: &ConversionContext<'_>,
) -> FormatResult<Option<[i32; 2]>> {
    for nation in [1, 2] {
        let row = table.rows.iter().find(|row| row.nation == nation);
        if let (Some([frame_x, frame_y, _, frame_bottom]), Some([page_x, page_y, _, _])) =
            (root_rect(row, 7, context)?, root_rect(row, column, context)?)
        {
            return Ok(Some([
                page_x - frame_x,
                page_y - frame_y - (frame_bottom - frame_y),
            ]));
        }
    }
    Ok(None)
}

/// MAP-126 (Q-1777, Q-1907): a window the registry anchors to a left or right edge keeps its layout's own x, as the
/// stock client places such windows by translation. The anchor's horizontal offset gains, from the window's own
/// converted layout (the nation-1 layout when it has one per nation): the root rect's left x for a left edge
/// (`top-left`, `bottom-left`, and `left` against the screen), and its right overhang past the design width (0 when
/// none) for a right edge (`top-right`, `bottom-right`, and `right` against the screen). Edges at the top, bottom or
/// centre, and `left` or `right` beside another window (`after`), are not against a screen edge and stay as they are,
/// as does an anchor whose window has no converted layout.
fn keep_layout_x(window: &mut Window, context: &ConversionContext<'_>) -> FormatResult<()> {
    let Some(anchor) = window
        .place
        .as_ref()
        .and_then(|place| place.get("anchor"))
        .and_then(Value::as_table)
    else {
        return Ok(());
    };
    if right_edge(anchor).is_none() {
        return Ok(());
    }
    let Some(layout) = window_root_layout(window, context)? else {
        return Ok(());
    };
    if let Some(x) = edge_x(anchor, &layout) {
        add_to_anchor_offset(window, [x, 0]);
    }
    Ok(())
}

/// MAP-126: whether an anchor is against the right screen edge (true) or the left one (false); none for an anchor at
/// the top, bottom or centre, or beside another window.
fn right_edge(anchor: &toml::Table) -> Option<bool> {
    let beside = anchor.contains_key("after");
    match anchor.get("edge").and_then(Value::as_str) {
        Some("top-left" | "bottom-left") => Some(false),
        Some("left") if !beside => Some(false),
        Some("top-right" | "bottom-right") => Some(true),
        Some("right") if !beside => Some(true),
        _ => None,
    }
}

/// MAP-126: the part of an anchor's horizontal offset that keeps `layout`'s own x, by [`keep_layout_x`]'s rule; none
/// for an anchor that is not against a left or right screen edge. Q-2613: with a later client's window it is taken
/// from the layout in use.
pub(crate) fn edge_x(anchor: &toml::Table, layout: &layout::Layout) -> Option<i32> {
    let right_edge = right_edge(anchor)?;
    let [left, _, right, _] = layout.root.rect;
    Some(if right_edge {
        let design_width = i32::try_from(layout.design_size[0]).unwrap_or(i32::MAX);
        right.saturating_sub(design_width).max(0)
    } else {
        left
    })
}

/// MAP-126 (Q-1956): adds to each version screen anchor's offset the spans `version::window_anchor` gives it, each
/// measured on another window's converted root rect (the nation-1 layout when it has one per nation, as in
/// `keep_layout_x`): above or below a window by its height, or beside it at its right x.
fn version_anchor_spans(
    windows: &mut BTreeMap<String, Window>,
    context: &ConversionContext<'_>,
) -> FormatResult<()> {
    use crate::version::AnchorSpan;
    let version = context.index.version();
    let names: Vec<String> = windows.keys().cloned().collect();
    for name in names {
        let Some((_, spans)) = crate::version::window_anchor(version, &name) else {
            continue;
        };
        let mut offset = [0; 2];
        for (axis, span) in spans.into_iter().enumerate() {
            let (other, measure): (_, fn(Rect) -> i32) = match span {
                AnchorSpan::None => continue,
                AnchorSpan::Above(other) => (other, |[_, top, _, bottom]| top - bottom),
                AnchorSpan::Below(other) => (other, |[_, top, _, bottom]| bottom - top),
                AnchorSpan::RightOf(other) => (other, |[_, _, right, _]| right),
            };
            let Some(window) = windows.get(other) else {
                continue;
            };
            if let Some(layout) = window_root_layout(window, context)? {
                offset[axis] += measure(layout.root.rect);
            }
        }
        if let Some(window) = windows.get_mut(&name) {
            add_to_anchor_offset(window, offset);
        }
    }
    Ok(())
}

/// The converted layout of a registry window: its own, or the nation-1 layout when it has one per nation.
fn window_root_layout(
    window: &Window,
    context: &ConversionContext<'_>,
) -> FormatResult<Option<layout::Layout>> {
    let id = match &window.layout {
        Some(Value::String(id)) => Some(id.as_str()),
        // `column_layout` writes nation 1 before nation 2.
        Some(Value::Table(nations)) => nations.values().find_map(Value::as_str),
        _ => None,
    };
    let (Some(id), Some(package)) = (id, context.package) else {
        return Ok(None);
    };
    let Some(asset) = package.asset(&id.parse()?) else {
        return Ok(None);
    };
    Ok(Some(layout::read(&asset.bytes)?))
}

/// MAP-198B: whether an older login window is drawn in the classic form: the pinned engine declares the whole form
/// (Q-2265) and the window's layout has the world list and account groups (`version::OLDER_FORMS`).
fn classic_login(window: &Window, context: &ConversionContext<'_>) -> FormatResult<bool> {
    let form = crate::version::OLDER_FORMS
        .iter()
        .find(|form| form.window == "login")
        .ok_or("MAP-198B: no login form")?;
    if !crate::profile::front::form_complete(form)? {
        return Ok(false);
    }
    let Some(layout) = window_root_layout(window, context)? else {
        return Ok(false);
    };
    Ok(form
        .controls
        .iter()
        .all(|control| layout.root.find_path(control.split('/')).is_some()))
}

/// Adds `[dx, dy]` to a window's LAY-041 anchor offset; a window placed otherwise is left as it is.
fn add_to_anchor_offset(window: &mut Window, delta: [i32; 2]) {
    if let Some(Value::Array(offset)) = window
        .place
        .as_mut()
        .and_then(|place| place.get_mut("anchor"))
        .and_then(|anchor| anchor.get_mut("offset"))
    {
        for (value, delta) in offset.iter_mut().zip(delta) {
            if let Value::Integer(value) = value {
                *value += i64::from(delta);
            }
        }
    }
}

/// The root rect of the converted layout a row's column names (its file coordinates, MAP-120).
fn root_rect(
    row: Option<&UiRow>,
    column: usize,
    context: &ConversionContext<'_>,
) -> FormatResult<Option<Rect>> {
    Ok(root_layout(row, column, context)?.map(|layout| layout.root.rect))
}

/// The converted layout a row's column names.
fn root_layout(
    row: Option<&UiRow>,
    column: usize,
    context: &ConversionContext<'_>,
) -> FormatResult<Option<layout::Layout>> {
    let (Some(id), Some(package)) = (layout_id(row, column, context)?, context.package) else {
        return Ok(None);
    };
    let Some(asset) = package.asset(&id.parse()?) else {
        return Ok(None);
    };
    Ok(Some(layout::read(&asset.bytes)?))
}

fn column_layout(
    table: &UiTable,
    column: usize,
    context: &ConversionContext<'_>,
) -> FormatResult<Option<Value>> {
    let fixed_nation = match column {
        40 | 100 | 104 | 111 | 131 => Some(1),
        26 | 27 | 28 | 54 | 55 | 120 | 122 | 130 | 179 | 195 | 216 => Some(2),
        _ => None,
    };
    // MAP-198 (Q-2185): a client whose program loads every window from the player's nation's row registers a window
    // whose two nation rows name different files per nation, whatever row 1534 fixes it to.
    let fixed_nation = fixed_nation.filter(|_| {
        !(crate::version::loads_windows_by_nation(context.index.version())
            && nation_rows_differ(table, column))
    });
    if let Some(nation) = fixed_nation {
        return Ok(layout_id(
            table.rows.iter().find(|row| row.nation == nation),
            column,
            context,
        )?
        .map(Value::String));
    }
    let mut layouts = Table::new();
    for nation in [1, 2] {
        if let Some(layout) = layout_id(
            table.rows.iter().find(|row| row.nation == nation),
            column,
            context,
        )? {
            layouts.insert(nation.to_string(), Value::String(layout));
        }
    }
    Ok((!layouts.is_empty()).then_some(Value::Table(layouts)))
}

/// Whether the UI table's nation rows 1 and 2 both name a file in `column`, and different ones (case ignored).
fn nation_rows_differ(table: &UiTable, column: usize) -> bool {
    let path = |nation| {
        table
            .rows
            .iter()
            .find(|row| row.nation == nation)
            .and_then(|row| row.path(column))
            .filter(|path| !path.is_empty())
            .map(str::to_ascii_lowercase)
    };
    matches!((path(1), path(2)), (Some(one), Some(two)) if one != two)
}

/// The column (51g's one-based numbers) the registry window `name` is named from, when the converter names it from a
/// fixed column rather than its file's stem.
pub(crate) fn window_column(name: &str) -> Option<usize> {
    (2..=COLUMN_COUNT)
        .filter(|&column| !unregistered(column))
        .find(|&column| window_name(column) == Some(name))
}

pub(super) fn window_name(column: usize) -> Option<&'static str> {
    Some(match column {
        // MAP-198 uses zero-based columns. This function uses the 51g one-based numbers.
        // UIS-040 (Q-2027): the shared tooltip, under the fixed name the engine looks up.
        26 => "tooltip",
        27 => "message_box",
        28 => "loading",
        54 => "loading_elmorad",
        55 => "loading_karus",
        100 => "nation_confirm",
        119 => "login",
        120 => "world_entry",
        121 => "character_select",
        122 => "character_create",
        130 => "nation_select",
        131 => "splash",
        155 => "rename",
        179 => "loading_event",
        216 => "loading_moon",
        // Names used by the HUD and item windows.
        4 => "chat",
        5 => "info_box",
        7 => "status",
        8 => "status_page",
        12 => "inventory",
        13 => "shop",
        14 => "loot",
        15 => "target_bar",
        17 => "skills",
        18 => "hotkeys",
        20 => "party",
        21 => "party_board",
        33 => "warp_list",
        43 => "reset_bill",
        52 => "npc_prompt",
        110 => "board_party_dialog",
        162 => "quest_popup",
        163 => "npc_dialogue",
        164 => "npc_dialogue_menu",
        165 => "quest_viewer",
        166 => "quest_map",
        167 => "quest_reward",
        168 => "quest_complete",
        169 => "story_top",
        170 => "story_middle",
        171 => "story_bottom",
        192 => "board_seeker_dialog",
        193 => "party_ask_bar",
        194 => "party_ask",
        212 => "quest_tracker",
        // MAP-541 (Q-1807): a template, never shown as a window; NQP-048 copies it into each quest row.
        213 => "check_button",
        // MAP-741's familiar windows and the war catapult (MAP-210 gives them client-set styles).
        97 => "catapult",
        132 => "companion_commands",
        185 => "familiar_state",
        186 => "familiar_items",
        187 => "familiar_skills",
        188 => "familiar_bar",
        190 => "familiar_vitals",
        208 => "familiar_balloon",
        23 => "notice",
        24 => "character_create_legacy",
        25 => "character_select_legacy",
        29 => "item_info",
        30 => "trade",
        31 => "count_dialog",
        32 => "npc_menu",
        35 => "repair_tip",
        39 => "class_change",
        40 => "end_screen",
        41 => "storage",
        42 => "npc_menu_change",
        44 => "npc_menu_inn",
        46 => "sale_board",
        47 => "sale_board_select",
        48 => "sale_board_edit",
        49 => "sale_board_memo",
        59 => "item_upgrade",
        67 => "stall_setup",
        68 => "stall_buy",
        69 => "stall_board",
        70 => "stall_price",
        71 => "stall_count",
        72 => "stall_confirm",
        144 => "stall_advert",
        181 => "stall_board_wide",
        154 => "showcase",
        191 => "preview",
        195 => "char_seal",
        196 => "char_seal_items",
        197 => "char_seal_info",
        221 => "fortune",
        76 => "command_list",
        77 => "command_prompt",
        105 => "help",
        85 => "exit_menu",
        86 => "resurrection",
        98 => "form_choice",
        112 => "npc_menu_rental",
        142 => "item_compound",
        143 => "npc_menu_anvil",
        145 => "item_exchange",
        147 => "world_map",
        148 => "world_map_1280",
        149 => "world_map_1600",
        156 => "buff_bar",
        157 => "task_bar",
        158 => "task_bar_sub",
        159 => "hp_bar",
        160 => "minimap",
        161 => "helper",
        184 => "familiar",
        189 => "familiar_service",
        177 => "top_notice",
        180 => "durability",
        183 => "item_seal",
        _ => return clans::window_name(column).or_else(|| war::window_name(column)),
    })
}

fn column_stem(table: &UiTable, column: usize) -> Option<String> {
    let path = table
        .rows
        .iter()
        .find_map(|row| row.path(column).filter(|path| !path.is_empty()))?;
    let folded = fold(path);
    let stem = folded.rsplit('/').next()?.strip_suffix(".uif")?;
    let stem = stem.strip_suffix("_us").unwrap_or(stem);
    (!stem.is_empty()).then(|| stem.to_owned())
}

/// MAP-210's client-set styles (51f §1.4; Q-1086) and MAP-122's `passes_escape` (Q-1034, Q-1087), added to the
/// styles the window's placement row gives.
fn client_styles(name: &str) -> Vec<WindowStyle> {
    use WindowStyle::*;
    let mut styles = match name {
        "hp_bar"
        | "minimap"
        | "chat"
        | "info_box"
        | "hotkeys"
        | "buff_bar"
        | "top_notice"
        | "target_bar"
        | "task_bar"
        | "durability"
        | "event_strip_premium"
        | "event_strip_notice"
        | "event_strip_quest"
        | "familiar_bar"
        | "familiar_vitals" => vec![NeverFocus, KeepOnHideAll],
        "party" | "resurrection" | "catapult" | "quest_complete" | "quest_tracker" | "fortune"
        | "war_timer" | "familiar_state" | "familiar_items" | "familiar_skills" => vec![KeepOnHideAll],
        "quest_popup" | "repair_tip" => vec![AlwaysOnTop, NeverFocus],
        "count_dialog" => vec![AlwaysOnTop],
        // MAP-210 (Q-2281): the vote board also closes when the player moves.
        "vote_board" => vec![AlwaysOnTop, HideOnMove],
        // MAP-541 (Q-1493): the stock client sets style 0x20 on the quest viewer.
        "quest_viewer" => vec![HideOnMove],
        // MAP-210 (Q-2281): the NPC menus and the NPC lists close the other windows when they open, and close
        // when the player moves.
        "npc_menu" | "npc_menu_inn" | "npc_menu_anvil" | "npc_menu_change" | "arena_list"
        | "castle_guard" | "castle_admin" | "cloak_list" | "treasury" => vec![HidesOthers, HideOnMove],
        "exit_menu" => vec![HidesOthers],
        // MAP-210 (Q-2584): the tax rate window closes the others when it opens, and closes when the player moves.
        "tax_rate" => vec![HidesOthers, HideOnMove],
        // MAP-210 (Q-2281): these close when the player moves.
        "loot"
        | "class_change"
        | "clan_name"
        | "sale_board"
        | "sale_board_select"
        | "symbol_source"
        | "symbol_preview"
        | "symbol_preview_char"
        | "siege_applicants"
        | "siege_defenders"
        | "siege_schedule"
        | "castle_tariff"
        | "election"
        | "election_nominate"
        | "election_list"
        | "election_board"
        | "election_plan"
        | "introduction"
        | "map_vote"
        | "report_check"
        | "clan_points"
        | "clan_points_menu"
        | "clan_points_method"
        | "clan_donations"
        | "clan_transfer" => vec![HideOnMove],
        _ => vec![],
    };
    // MAP-122: the stock hot-key bar, state bar, chat, message, party and familiar hot-key windows pass Escape on.
    if matches!(
        name,
        "hotkeys" | "hp_bar" | "chat" | "info_box" | "party" | "familiar_bar"
    ) {
        styles.push(PassesEscape);
    }
    // MAP-122 (Q-1087): these stock windows can take focus but do nothing on Escape.
    if matches!(
        name,
        "loot"
            | "item_exchange"
            | "npc_menu_anvil"
            | "quest_reward"
            | "quest_complete"
            | "quest_tracker"
            | "class_change"
            | "mail_address"
            | "resurrection"
            | "catapult"
            | "war_timer"
            // Q-2581: the rooms, trade, the seal, the board's dialogs, the name windows and the arena lobby too.
            | "room"
            | "room_create"
            | "room_enter"
            | "room_menu"
            | "trade"
            | "char_seal"
            | "board_party_dialog"
            | "board_seeker_dialog"
            | "clan_name"
            | "name_change"
            | "name_change_confirm"
            | "name_change_ok"
            | "rename"
            | "arena_lobby"
    ) {
        styles.push(IgnoresEscape);
    }
    styles
}

/// A LAY-041 `anchor` placement.
fn anchor(edge: &str, offset: [i32; 2], after: Option<&str>) -> Value {
    let mut fields = Table::from_iter([
        ("edge".into(), Value::String(edge.into())),
        (
            "offset".into(),
            Value::Array(offset.map(|v| Value::Integer(i64::from(v))).to_vec()),
        ),
    ]);
    if let Some(after) = after {
        fields.insert("after".into(), Value::String(after.into()));
    }
    Value::Table(Table::from_iter([("anchor".into(), Value::Table(fields))]))
}

fn placement(name: &str) -> (Option<Value>, Vec<WindowStyle>, Option<Slide>) {
    use WindowStyle::*;
    let simple = |place: &str| Value::String(place.into());
    let slide = |from, speed, speed_out| {
        Some(Slide {
            from,
            speed,
            min_step: 2,
            speed_out,
        })
    };
    let right = || anchor("top-right", [0, 10], None);
    let centre = || simple("centre_on_show");
    if matches!(name, "quest_tracker" | "quest_complete") {
        return (None, vec![], None);
    }
    let (place, styles, slide) = match name {
        "splash" | "login" | "nation_select" | "loading" | "loading_karus" | "loading_elmorad"
        | "loading_event" | "loading_moon" | "end_screen" | "command_prompt" | "world_map_1280"
        | "world_map_1600" => (simple("centre"), vec![], None),
        "character_select" => (anchor("bottom", [0, -10], None), vec![], None),
        "character_create" => (simple("full_viewport"), vec![], None),
        "message_box"
        | "nation_confirm"
        | "rename"
        | "exit_menu"
        | "resurrection"
        | "count_dialog"
        | "npc_menu"
        | "npc_menu_inn"
        | "npc_menu_anvil"
        | "npc_menu_change"
        | "co_msgboxok"
        | "co_msgboxok_king"
        | "co_msgboxokcancel_king"
        | "co_endmessage" => (centre(), vec![], None),
        "reset_bill" | "board_party_dialog" | "board_seeker_dialog" | "quest_map" => (centre(), vec![], None),
        // MAP-541 row 167 (Q-1565): the stock reward window re-centres on every reward list.
        "quest_reward" => (centre(), vec![], None),
        // MAP-541 (Q-1150): the talk window is centred once after loading, not on every show.
        "npc_dialogue" => (simple("centre"), vec![HidesOthers, HideOnMove], None),
        "npc_dialogue_menu" | "npc_prompt" | "warp_list" => (centre(), vec![HidesOthers, HideOnMove], None),
        // MAP-541 (Q-1095): the party window sits at the right edge, y 80, placed again on resize.
        "party" => (anchor("top-right", [0, 80], None), vec![], None),
        "quest_popup" => (anchor("bottom-left", [0, -41], None), vec![], None),
        "party_ask" => (anchor("bottom-left", [0, -41], None), vec![], None),
        // MAP-210 (LAY-041, Q-1537): the story windows stretch with the viewport; only `story_top` enlarges its text.
        "story_top" | "story_middle" | "story_bottom" => (
            Value::Table(Table::from_iter([(
                "scaled".into(),
                Value::Table(Table::from_iter([("fonts".into(), (name == "story_top").into())])),
            )])),
            vec![AlwaysOnTop],
            None,
        ),
        "world_map" => (simple("centre"), vec![HidesOthers], None),
        "help" => (centre(), vec![HidesOthers, HideOnMove], None),
        "clan_name"
        | "clan_points"
        | "clan_points_menu"
        | "clan_points_method"
        | "clan_donations"
        | "clan_transfer"
        | "symbol_source"
        | "symbol_preview"
        | "symbol_preview_char"
        | "room_create" => (centre(), vec![], None),
        "ranking_ladder" => (centre(), vec![NeverFocus], None),
        "player_menu" => return (None, vec![HideOnMove], None),
        "room_enter" => (centre(), vec![HideOnMove], None),
        "name_change" | "name_change_ok" | "name_change_confirm" => {
            (centre(), vec![AlwaysOnTop, HidesOthers, HideOnMove], None)
        }
        "mail" => (anchor("top-left", [0, 80], None), vec![], None),
        "mail_read" => (anchor("right", [0, 0], Some("mail")), vec![], None),
        "cloak_palette" => (anchor("right", [0, 0], Some("cloak_shop")), vec![], None),
        "cloak_shop" => (
            Value::Table(Table::from_iter([(
                "centre_on_show".into(),
                Value::Table(Table::from_iter([(
                    "offset".into(),
                    Value::Array(vec![Value::Integer(-30), Value::Integer(0)]),
                )])),
            )])),
            vec![],
            None,
        ),
        "form_choice" => (right(), vec![], slide("right", 2000, None)),
        "stall_setup" | "stall_buy" | "stall_advert" | "preview" | "npc_menu_rental" => {
            (simple("centre"), vec![HidesOthers, HideOnMove], None)
        }
        "stall_board" | "stall_board_wide" => return (None, vec![NeverFocus], None),
        "sale_board" | "sale_board_select" | "sale_board_memo" => (centre(), vec![], None),
        "sale_board_edit" | "stall_price" | "stall_count" | "stall_confirm" => {
            (centre(), vec![ExclusiveMouse], None)
        }
        // MAP-636 (Q-2584): the king's and the castle's windows are centred on the screen, in every client version.
        "ruler_box"
        | "ruler_choice"
        | "election"
        | "election_nominate"
        | "election_list"
        | "election_board"
        | "election_plan"
        | "treasury"
        | "tax_rate"
        | "introduction"
        | "castle_guard"
        | "siege_applicants"
        | "siege_defenders"
        | "siege_schedule"
        | "castle_admin"
        | "castle_tariff"
        | "castle_collect"
        | "castle_rate_message"
        | "castle_rate"
        | "cloak_list" => (simple("centre"), vec![], None),
        "char_seal" => (right(), vec![HideOnMove], None),
        "char_seal_items" => (right(), vec![HidesOthers, HideOnMove], None),
        "char_seal_info" => (anchor("top-left", [0, 0], None), vec![], None),
        "fortune" => (simple("centre"), vec![], None),
        "showcase" => (
            Value::Table(Table::from_iter([(
                "centre".into(),
                Value::Table(Table::from_iter([(
                    "offset".into(),
                    Value::Array(vec![0.into(), (-200).into()]),
                )])),
            )])),
            vec![NeverFocus],
            None,
        ),
        // MAP-741 (51u §4.1; 51f §1.5 sliding panels; Q-1571): the frame is anchored top-right at y 10 and slides in
        // from the right edge.
        "familiar" => (right(), vec![], slide("right", 5000, None)),
        // MAP-741 (51u §12; 51f §1.5 sliding panels): slides in from the left edge to x 0 at y 80.
        "companion_commands" => (
            anchor("top-left", [0, 80], None),
            vec![],
            slide("left", 5000, None),
        ),
        "hp_bar" => (anchor("top-left", [0, 0], None), vec![], None),
        "minimap" => (anchor("bottom-left", [0, 0], Some("hp_bar")), vec![], None),
        "task_bar" => (anchor("bottom-left", [0, 0], None), vec![], None),
        "task_bar_sub" => (
            anchor("top-left", [0, 2], Some("task_bar")),
            vec![HideOnMove],
            None,
        ),
        "chat" => (anchor("top-left", [0, 0], Some("task_bar")), vec![], None),
        "info_box" => (anchor("top-right", [0, 0], Some("task_bar")), vec![], None),
        "hotkeys" => (anchor("top", [50, 0], Some("task_bar")), vec![], None),
        "target_bar" | "top_notice" => (anchor("top", [0, 0], None), vec![], None),
        "durability" => (anchor("bottom-right", [0, -220], None), vec![], None),
        "inventory" | "skills" => (right(), vec![DockRight], slide("right", 5000, None)),
        "trade" | "storage" | "shop" => (right(), vec![DockRight, HideOnMove], None),
        // Q-2169: the familiar service is docked right, as the upgrade window and the stock frame.
        "item_upgrade" | "item_compound" | "item_seal" | "familiar_service" => {
            (right(), vec![DockRight, HidesOthers, HideOnMove], None)
        }
        // 51m §7.6 (Q-1952): the piece exchange window is centred on both axes, at start and on a resolution change,
        // and not docked.
        "item_exchange" => (simple("centre"), vec![HidesOthers, HideOnMove], None),
        "status" => (
            anchor("top-left", [0, 90], None),
            vec![DockLeft],
            slide("left", 5000, None),
        ),
        "notice" => (right(), vec![], slide("right", 5000, Some(2000))),
        "command_list" => (right(), vec![DockRight], slide("right", 2500, None)),
        _ => return (None, vec![], None),
    };
    (Some(place), styles, slide)
}

/// MAP-402 (Q-2082): moves the root of each status tab page's nation layout whose frame or page differs from nation
/// 1's, so the shared anchor (`page_offset`, from nation 1's rows) puts the page's children at their stock frame
/// positions. The engine places a page's root at the anchor and draws each child at the placed root plus the child's
/// offset from the root's origin (LAY-041), so a nation n page whose root origin is the nation's frame origin plus
/// (ox₁, oy₁ + H_n − H₁) draws each child at the frame plus its file position, as the frame's own children are drawn.
/// The root keeps its size; its hit rectangle moves by the shift, reported as a deviation.
pub(crate) fn align_status_pages(package: &mut Package, report: &mut Report) -> FormatResult<()> {
    use layout::registry::{AnchorEdge, Placement, WindowLayout};
    let read = |package: &Package, id: &str| -> FormatResult<Option<Layout>> {
        package
            .asset(&id.parse()?)
            .map(|asset| layout::read(&asset.bytes))
            .transpose()
            .map_err(Into::into)
    };
    let Some(asset) = package.asset(&layout::registry::ASSET_ID.parse()?) else {
        return Ok(());
    };
    let registry = layout::registry::read(&asset.bytes)?;
    let Some(WindowLayout::ByNation(frames)) = registry.get("status").and_then(|frame| frame.layout.as_ref())
    else {
        return Ok(());
    };
    let Some(first_frame) = frames.get("1").map(|id| read(package, id)).transpose()?.flatten() else {
        return Ok(());
    };
    let [first_x, first_y, _, first_bottom] = first_frame.root.rect;
    let mut moved = BTreeMap::new();
    for window in registry.values() {
        let Placement::Anchor(anchor) = &window.place else {
            continue;
        };
        let Some(WindowLayout::ByNation(pages)) = &window.layout else {
            continue;
        };
        if anchor.edge != AnchorEdge::BottomLeft || anchor.after.as_deref() != Some("status") {
            continue;
        }
        let Some(first_id) = pages.get("1") else {
            continue;
        };
        let Some(first_page) = read(package, first_id)? else {
            continue;
        };
        let [page_x, page_y, _, _] = first_page.root.rect;
        let [ox, oy] = [page_x - first_x, page_y - first_y];
        for (nation, id) in pages {
            if id == first_id || moved.contains_key(id) {
                continue;
            }
            let Some(frame) = frames
                .get(nation)
                .map(|frame| read(package, frame))
                .transpose()?
                .flatten()
            else {
                continue;
            };
            let Some(asset) = package.asset(&id.parse()?) else {
                continue;
            };
            let (kind, role) = (asset.kind, asset.role);
            let mut page = layout::read(&asset.bytes)?;
            let [frame_x, frame_y, _, frame_bottom] = frame.root.rect;
            let [x, y] = [
                frame_x + ox,
                frame_y + oy + (frame_bottom - frame_y) - (first_bottom - first_y),
            ];
            let [left, top, right, bottom] = page.root.rect;
            if [x, y] == [left, top] {
                continue;
            }
            page.root.rect = [x, y, x + right - left, y + bottom - top];
            package.replace(ValidatedAsset::new(Asset {
                id: id.parse()?,
                kind,
                role,
                bytes: layout::write(&page)?.into_bytes(),
            })?)?;
            moved.insert(id.clone(), [x - left, y - top]);
        }
    }
    for (id, [dx, dy]) in moved {
        report.deviations.push(crate::report::Deviation {
            requirement: "MAP-402".into(),
            reason: format!(
                "the status tab page's root (its hit rectangle) moved by [{dx}, {dy}], so its children draw at their \
                 stock frame positions (Q-2082)"
            ),
            files: BTreeSet::from([id]),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styles(name: &str) -> Vec<WindowStyle> {
        let (_, mut styles, _) = placement(name);
        for style in client_styles(name) {
            if !styles.contains(&style) {
                styles.push(style);
            }
        }
        styles
    }

    // TST-044 (Q-1086, Q-1087): MAP-210's client-set styles and MAP-122's `passes_escape` and `ignores_escape`
    // windows.
    #[test]
    fn map_210_client_set_styles_and_map_122_passes_escape() {
        use WindowStyle::*;
        assert_eq!(styles("hp_bar"), [NeverFocus, KeepOnHideAll, PassesEscape]);
        assert_eq!(styles("durability"), [NeverFocus, KeepOnHideAll]);
        assert_eq!(styles("event_strip_quest"), [NeverFocus, KeepOnHideAll]);
        assert_eq!(styles("familiar_bar"), [NeverFocus, KeepOnHideAll, PassesEscape]);
        assert_eq!(styles("party"), [KeepOnHideAll, PassesEscape]);
        assert_eq!(styles("catapult"), [KeepOnHideAll, IgnoresEscape]);
        assert_eq!(styles("quest_tracker"), [KeepOnHideAll, IgnoresEscape]);
        assert_eq!(styles("war_timer"), [KeepOnHideAll, IgnoresEscape]);
        for name in [
            "loot",
            "item_exchange",
            "npc_menu_anvil",
            "quest_reward",
            "class_change",
            "mail_address",
        ] {
            assert!(styles(name).contains(&IgnoresEscape), "{name}");
        }
        // Q-2581: these do nothing on Escape either, and each is a registered window's name.
        let registered: BTreeSet<_> = (2..=COLUMN_COUNT).filter_map(window_name).collect();
        for name in [
            "room",
            "room_create",
            "room_enter",
            "room_menu",
            "trade",
            "char_seal",
            "board_party_dialog",
            "board_seeker_dialog",
            "clan_name",
            "name_change",
            "name_change_confirm",
            "name_change_ok",
            "rename",
            "arena_lobby",
        ] {
            assert!(registered.contains(name), "{name}");
            assert!(styles(name).contains(&IgnoresEscape), "{name}");
        }
        assert_eq!(styles("familiar_skills"), [KeepOnHideAll]);
        assert_eq!(styles("quest_popup"), [AlwaysOnTop, NeverFocus]);
        assert_eq!(styles("repair_tip"), [AlwaysOnTop, NeverFocus]);
        assert_eq!(styles("count_dialog"), [AlwaysOnTop]);
        assert_eq!(styles("vote_board"), [AlwaysOnTop, HideOnMove]);
        assert_eq!(styles("npc_dialogue"), [HidesOthers, HideOnMove]);
        // TST-044 (Q-1493): MAP-541 row 165.
        assert_eq!(styles("quest_viewer"), [HideOnMove]);
        // MAP-210 rows 169 – 171 (LAY-041, Q-1537): scaled, and only `story_top` scales its fonts.
        for (name, fonts) in [
            ("story_top", true),
            ("story_middle", false),
            ("story_bottom", false),
        ] {
            let (place, styles, _) = placement(name);
            assert_eq!(place.unwrap()["scaled"]["fonts"].as_bool(), Some(fonts), "{name}");
            assert_eq!(styles, [AlwaysOnTop], "{name}");
        }
        assert_eq!(window_name(188), Some("familiar_bar"));
        assert_eq!(window_name(190), Some("familiar_vitals"));
        assert_eq!(window_name(97), Some("catapult"));
        // MAP-541 row 213 (Q-1807): the quest list's track box template.
        assert_eq!(window_name(213), Some("check_button"));
    }

    /// MAP-210 (Q-2281): the NPC menus and lists hide the other windows and close on moving, the exit menu hides the
    /// others, and the listed windows close on moving; each name is a registered window's. The anvil menu and the
    /// class window keep `ignores_escape`, storage stays as it was, and trade also ignores Escape (Q-2581).
    #[test]
    fn map_210_q_2281_menus_close_when_the_player_moves() {
        use WindowStyle::*;
        let registered: BTreeSet<_> = (2..=COLUMN_COUNT).filter_map(window_name).collect();
        let both = [
            "npc_menu",
            "npc_menu_inn",
            "npc_menu_anvil",
            "npc_menu_change",
            "arena_list",
            "castle_guard",
            "castle_admin",
            "cloak_list",
            "treasury",
        ];
        let on_move = [
            "loot",
            "class_change",
            "clan_name",
            "sale_board",
            "sale_board_select",
            "symbol_source",
            "symbol_preview",
            "symbol_preview_char",
            "siege_applicants",
            "siege_defenders",
            "siege_schedule",
            "castle_tariff",
            "tax_rate",
            "election",
            "election_nominate",
            "election_list",
            "election_board",
            "election_plan",
            "introduction",
            "map_vote",
            "report_check",
            "vote_board",
            "clan_points",
            "clan_points_menu",
            "clan_points_method",
            "clan_donations",
            "clan_transfer",
        ];
        for name in both {
            assert!(registered.contains(name), "{name}");
            let styles = styles(name);
            assert!(
                styles.contains(&HidesOthers) && styles.contains(&HideOnMove),
                "{name}"
            );
        }
        for name in on_move {
            assert!(registered.contains(name), "{name}");
            assert!(styles(name).contains(&HideOnMove), "{name}");
        }
        assert!(registered.contains("exit_menu"));
        assert!(styles("exit_menu").contains(&HidesOthers));
        assert!(!styles("exit_menu").contains(&HideOnMove));
        assert!(styles("npc_menu_anvil").contains(&IgnoresEscape));
        assert!(styles("class_change").contains(&IgnoresEscape));
        assert_eq!(styles("storage"), [DockRight, HideOnMove]);
        // Q-2581: trade also ignores Escape.
        assert_eq!(styles("trade"), [DockRight, HideOnMove, IgnoresEscape]);
        // Q-2584: the tax rate window also closes the others.
        assert_eq!(styles("tax_rate"), [HidesOthers, HideOnMove]);
    }

    /// MAP-636 (Q-2584): the king's and the castle's windows are registered and centred; a root within 8 px of the
    /// corner counts as cornered, one further in or out of the screen does not.
    #[test]
    fn map_636_q_2584_the_king_s_and_castle_s_windows_are_centred() {
        let registered: BTreeSet<_> = (2..=COLUMN_COUNT).filter_map(window_name).collect();
        for name in [
            "ruler_box",
            "ruler_choice",
            "election",
            "election_nominate",
            "election_list",
            "election_board",
            "election_plan",
            "treasury",
            "tax_rate",
            "introduction",
            "castle_guard",
            "siege_applicants",
            "siege_defenders",
            "siege_schedule",
            "castle_admin",
            "castle_tariff",
            "castle_collect",
            "castle_rate_message",
            "castle_rate",
            "cloak_list",
        ] {
            assert!(registered.contains(name), "{name}");
            let (place, _, _) = placement(name);
            assert_eq!(place, Some(Value::String("centre".into())), "{name}");
        }
        assert!(cornered_at([0, 0, 300, 200]));
        assert!(cornered_at([8, 8, 300, 200]));
        assert!(!cornered_at([9, 0, 300, 200]));
        assert!(!cornered_at([0, 9, 300, 200]));
        assert!(!cornered_at([-1, 0, 300, 200]));
    }

    /// MAP-636 (Q-2584): each window on the list their behaviour places is one the registry names, so the list holds
    /// no stale name; the quest viewer, placed only with its bottom group, is not on it.
    #[test]
    fn map_636_q_2584_the_windows_placed_by_behaviour_are_registered() {
        let registered: BTreeSet<&str> = (2..=COLUMN_COUNT).filter_map(window_name).collect();
        for name in PLACED_BY_BEHAVIOUR {
            assert!(registered.contains(name), "{name} is not registered");
        }
        assert!(registered.contains(QUEST_VIEWER.0));
        assert!(!PLACED_BY_BEHAVIOUR.contains(&QUEST_VIEWER.0));
    }

    /// MAP-198B (Q-2265): an older login layout is drawn in the classic form, and loses its portal marks and premium
    /// line, only when the UI table gives the login window no layout of its own and the layout has both of the form's
    /// groups. 1.298's table names its own login layout (column 119), so its older one keeps them.
    #[test]
    fn map_198b_q_2265_only_the_classic_login_hides_its_portal_marks() {
        let layout = |groups: &[&str]| {
            let children: Vec<_> = groups
                .iter()
                .map(|id| format!("{{ kind = \"window\", id = \"{id}\", rect = [0, 0, 10, 10] }}"))
                .collect();
            layout::read(
                format!(
                    "format = 1\ndesign_size = [1024, 768]\nroot = {{ kind = \"window\", id = \"root\", rect = [0, \
                     0, 1024, 768], children = [{}] }}\n",
                    children.join(", ")
                )
                .as_bytes(),
            )
            .unwrap()
            .root
        };
        let client = |login: Option<&str>, shipped: bool| {
            let folder = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(folder.path().join("data")).unwrap();
            let paths: Vec<_> = login.map(|path| (119, path)).into_iter().collect();
            std::fs::write(folder.path().join(UI_TABLE), ui_table_bytes(&paths)).unwrap();
            if let Some(path) = login.filter(|_| shipped) {
                let file = folder.path().join(path.replace('\\', "/"));
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, b"layout").unwrap();
            }
            let index = ClientIndex::build(folder.path()).unwrap();
            (folder, index)
        };
        let classic = layout(&["Group_ServerList", "Group_LogIn"]);
        let (_older, older) = client(None, false);
        assert!(super::super::classic_login_layout(&older, &classic).unwrap());
        assert!(!super::super::classic_login_layout(&older, &layout(&["Group_LogIn"])).unwrap());
        let (_own, own) = client(Some("UI_us\\ka_login_intro_us.uif"), true);
        assert!(!super::super::classic_login_layout(&own, &classic).unwrap());
        // A table naming a login layout the client does not ship still gets the classic form (1.264).
        let (_named, named) = client(Some("UI_us\\ka_login_intro_us.uif"), false);
        assert!(super::super::classic_login_layout(&named, &classic).unwrap());
    }

    /// A stock UI resource table (51g §1, §2.4) with both nations' rows naming `paths` (one-based column, path),
    /// read back by the stock reader.
    fn ui_table(paths: &[(usize, &str)]) -> UiTable {
        UiTable::from_slice(&ui_table_bytes(paths)).unwrap()
    }

    /// The stock file bytes of `ui_table`.
    fn ui_table_bytes(paths: &[(usize, &str)]) -> Vec<u8> {
        let paths: Vec<_> = paths.iter().map(|&(column, path)| (column, [path; 2])).collect();
        ui_table_by_nation(&paths)
    }

    /// A stock UI resource table whose nation rows 1 and 2 name `paths` (one-based column, [row 1, row 2]).
    fn ui_table_by_nation(paths: &[(usize, [&str; 2])]) -> Vec<u8> {
        ui_table_of(COLUMN_COUNT, paths)
    }

    /// `ui_table_by_nation` with `count` columns (the 1.298 table has 145, `docs/versions/ko1298.md`).
    fn ui_table_of(count: usize, paths: &[(usize, [&str; 2])]) -> Vec<u8> {
        let mut bytes: Vec<_> = std::iter::once(count as u32)
            .chain(std::iter::once(6))
            .chain(std::iter::repeat_n(7, count - 1))
            .chain(std::iter::once(2))
            .flat_map(u32::to_le_bytes)
            .collect();
        for nation in [1_u32, 2] {
            bytes.extend(nation.to_le_bytes());
            for column in 2..=count {
                let path = paths
                    .iter()
                    .find(|(named, _)| *named == column)
                    .map_or("", |(_, path)| path[nation as usize - 1]);
                bytes.extend((path.len() as u32).to_le_bytes());
                bytes.extend(path.bytes());
            }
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

    /// MAP-156 (Q-2172): a client without `co_buffer` gives the buff bar the generated layout, an empty, transparent
    /// `img_bar` the engine's buff list finds; a client with it keeps its own.
    #[test]
    fn map_156_q_2172_a_client_without_co_buffer_gets_a_generated_buff_bar() {
        use cs_formats::layout::NodeKind;
        let layout = cs_formats::layout::read(GENERATED_BUFF_BAR_LAYOUT.as_bytes()).unwrap();
        let bar = layout.root.find_path(["img_bar"]).unwrap();
        assert!(
            matches!(&bar.kind, NodeKind::Image { texture: None, .. }),
            "{:?}",
            bar.kind
        );
        assert_eq!(bar.rect, [0, 0, 15, 32]);

        // An older client whose table names no co_buffer, or whose co_buffer did not convert, gets the generated
        // layout; a 1534 or 1.453 client without it does not (a client whose co_buffer converted keeps it: the 1534
        // conversion's own check).
        let directory = tempfile::tempdir().unwrap();
        let mut index = ClientIndex::build(directory.path()).unwrap();
        {
            let empty = crate::writer::Package::default();
            let context = ConversionContext {
                index: &index,
                parsed: &BTreeMap::new(),
                texture_uses: &BTreeMap::new(),
                options: &Default::default(),
                package: Some(&empty),
                unresolved: None,
            };
            let (bytes, _, generated) = window_registry(&ui_table(&[]), &context).unwrap();
            let windows: Table = toml::from_slice(&bytes).unwrap();
            assert!(!generated && windows["buff_bar"].get("layout").is_none());
        }
        index.set_version(crate::version::ClientVersion::Ko1298);
        let empty = crate::writer::Package::default();
        let generated_layout = Value::String(GENERATED_BUFF_BAR.into());
        for paths in [&[(156, "UI_us\\co_buffer_us.uif")][..], &[][..]] {
            let context = ConversionContext {
                index: &index,
                parsed: &BTreeMap::new(),
                texture_uses: &BTreeMap::new(),
                options: &Default::default(),
                package: Some(&empty),
                unresolved: None,
            };
            let (bytes, _, generated) = window_registry(&ui_table(paths), &context).unwrap();
            let windows: Table = toml::from_slice(&bytes).unwrap();
            assert!(generated, "{paths:?}");
            assert_eq!(
                windows["buff_bar"].get("layout"),
                Some(&generated_layout),
                "{paths:?}"
            );
        }
    }

    fn registry(paths: &[(usize, &str)]) -> cs_formats::layout::registry::WindowRegistry {
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let (bytes, ..) = window_registry(&ui_table(paths), &context).unwrap();
        cs_formats::layout::registry::read(&bytes).unwrap()
    }

    // MAP-210, MAP-230, MAP-445, MAP-819 and MAP-821: the columns the spec leaves out get no window, under a stem
    // or a column name; their neighbours keep theirs.
    #[test]
    fn map_230_445_819_821_excluded_columns_are_not_registered() {
        let excluded = [
            (22, "co_help"),
            (34, "ka_change"),
            (53, "co_dead"),
            (79, "co_shoppingmall"),
            (107, "co_inn_password"),
            (109, "co_webpage"),
            (113, "co_rental_transaction"),
            (114, "co_rental_entry"),
            (115, "co_rental_item"),
            (116, "co_rental_message"),
            (117, "co_rental_count"),
            (223, "co_movie_save"),
            (224, "co_movie_resolution"),
            (225, "co_movie_result"),
        ];
        let mut paths: Vec<_> = excluded
            .iter()
            .map(|(column, stem)| (*column, format!("UI_us\\{stem}_us.uif")))
            .collect();
        paths.push((108, "UI_us\\co_rookietip_us.uif".into()));
        paths.push((112, "UI_us\\co_rental_npc_us.uif".into()));
        let paths: Vec<_> = paths
            .iter()
            .map(|(column, path)| (*column, path.as_str()))
            .collect();
        let windows = registry(&paths);
        for (column, stem) in excluded {
            assert!(!windows.contains_key(stem), "{stem}");
            assert!(!windows.contains_key(&format!("column_{column}")), "{column}");
        }
        // A column without a registry name keeps its stem; MAP-821 keeps the rental NPC menu (column 112).
        assert!(windows.contains_key("co_rookietip"));
        assert!(windows.contains_key("npc_menu_rental"));
    }

    // UIS-040 (Q-2027): `Co_ToolTip` (column 26) is registered as `tooltip`, as `Co_MessageBox` (27) is as
    // `message_box`; not under its stem.
    #[test]
    fn q_2027_the_tooltip_is_registered_as_tooltip() {
        let windows = registry(&[
            (26, "UI_us\\co_tooltip_us.uif"),
            (27, "UI_us\\co_messagebox_us.uif"),
        ]);
        assert!(windows.contains_key("tooltip"));
        assert!(!windows.contains_key("co_tooltip"));
        assert!(windows.contains_key("message_box"));
    }

    // MAP-819 and MAP-445: the layouts of columns 79, 109 and 107 do not become assets, even with `--all`; nor do
    // those of MAP-210's column 53, MAP-821's 113 to 117 and MAP-230's 223 to 225 (Q-1553). The layout of MAP-445's
    // column 34, only "not registered", does, without a window. MAP-741 row 208: `familiar_balloon` is a LAY-040
    // template.
    #[test]
    fn map_819_445_unconverted_layouts_and_map_741_balloon_template() {
        const LAYOUT: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/uif_read/controls.uif");
        let unconverted = [
            (79, "co_shoppingmall"),
            (107, "co_inn_password"),
            (109, "co_webpage"),
            (53, "co_dead"),
            (113, "co_rental_transaction"),
            (114, "co_rental_entry"),
            (115, "co_rental_item"),
            (116, "co_rental_message"),
            (117, "co_rental_count"),
            (223, "co_movie_save"),
            (224, "co_movie_resolution"),
            (225, "co_movie_result"),
        ];
        let unregistered_only = [(34, "ka_change")];
        let registered = [(108, "co_rookietip"), (208, "co_pet_balloon")];
        let columns = || unconverted.iter().chain(&unregistered_only).chain(&registered);
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir_all(root.join("ui_us")).unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        for (_, stem) in columns() {
            std::fs::write(root.join(format!("ui_us/{stem}_us.uif")), LAYOUT).unwrap();
        }
        let paths: Vec<_> = columns()
            .map(|(column, stem)| (*column, format!("UI_us\\{stem}_us.uif")))
            .collect();
        let paths: Vec<_> = paths
            .iter()
            .map(|(column, path)| (*column, path.as_str()))
            .collect();
        std::fs::write(root.join(UI_TABLE), ui_table_bytes(&paths)).unwrap();
        let index = ClientIndex::build(root).unwrap();
        let mut formats = Registry::default();
        register(&mut formats).unwrap();
        let asset = |package: &Package, stem: &str| {
            let id = Target::Layout.asset_id(&format!("ui_us/{stem}_us.uif")).unwrap();
            package.asset(&id).map(|asset| asset.bytes.clone())
        };
        for all in [false, true] {
            let options = crate::report::RunOptions {
                all,
                only: BTreeSet::from([LayoutFormat::KIND.to_owned(), UiTableFormat::KIND.to_owned()]),
                ..Default::default()
            };
            let (package, report) = crate::pipeline::run(&index, &formats, None, options, None).unwrap();
            assert!(report.errors.is_empty(), "all = {all}");
            for (_, stem) in unconverted {
                assert!(asset(&package, stem).is_none(), "{stem}, all = {all}");
                // CONV-012: listed as unused, and the table's reference is not reported missing.
                assert!(
                    report.unused_files.contains(&format!("ui_us/{stem}_us.uif")),
                    "{stem}"
                );
                assert!(
                    report
                        .missing_references
                        .iter()
                        .all(|missing| !fold(&missing.reference).contains(stem)),
                    "{stem}, all = {all}"
                );
            }
            for (_, stem) in unregistered_only.into_iter().chain(registered) {
                let bytes = asset(&package, stem).unwrap_or_else(|| panic!("{stem}, all = {all}"));
                layout::read(&bytes).unwrap();
            }
            let bytes = &package
                .asset(&layout::registry::ASSET_ID.parse().unwrap())
                .unwrap()
                .bytes;
            let windows = layout::registry::read(bytes).unwrap();
            for (column, stem) in unconverted.into_iter().chain(unregistered_only) {
                assert!(!windows.contains_key(stem), "{stem}");
                assert!(!windows.contains_key(&format!("column_{column}")), "{column}");
            }
            assert!(windows["co_rookietip"].layout.is_some());
            assert!(!windows["co_rookietip"].template);
            assert!(windows["familiar_balloon"].layout.is_some());
            assert!(windows["familiar_balloon"].template);
            assert_eq!(
                windows.values().filter(|window| window.template).count(),
                1,
                "only MAP-741's row 208 is a template"
            );
        }
    }

    /// A stock layout file (51f §1) holding only a root window over `region`.
    fn window_uif(region: [i32; 4]) -> Vec<u8> {
        let string = |bytes: &mut Vec<u8>, text: &str| {
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.bytes());
        };
        let mut bytes = Vec::new();
        string(&mut bytes, "base");
        // No children, node version 0.
        bytes.extend([0; 4]);
        string(&mut bytes, "base");
        // The region, then the drag rectangle, style and role index.
        bytes.extend(region.into_iter().flat_map(i32::to_le_bytes));
        bytes.extend([0; 24]);
        // Tooltip text, open and close sounds.
        for _ in 0..3 {
            string(&mut bytes, "");
        }
        bytes
    }

    /// The origin the pinned engine's LAY-041 rule (`cs-ui` `placement.rs::anchored`, scale 1) gives a root of
    /// `size` anchored after a window whose rect is `reference`. `cs-ui` is not a converter dependency.
    fn anchored_after(
        anchor: &cs_formats::layout::registry::Anchor,
        [width, height]: [i32; 2],
        [left, top, right, bottom]: Rect,
    ) -> [i32; 2] {
        use cs_formats::layout::registry::AnchorEdge::*;
        let [dx, dy] = anchor.offset;
        let x = match anchor.edge {
            TopLeft | BottomLeft => left,
            Top | Bottom => left + (right - left - width).div_euclid(2),
            TopRight | BottomRight => right - width,
            Left => left - width,
            Right => right,
        };
        let y = match anchor.edge {
            TopLeft | Top | TopRight => top - height,
            Left | Right => top + (bottom - top - height).div_euclid(2),
            BottomLeft | Bottom | BottomRight => bottom,
        };
        [x + dx, y + dy]
    }

    /// A converted layout: a window root at `root` with an image child at each of `images` (id, rect).
    fn layout_text(root: Rect, images: &[(&str, Rect)]) -> String {
        let node = |kind: &str, id: &str, rect: Rect| {
            format!(
                "kind = \"{kind}\"\nid = \"{id}\"\nrect = {rect:?}\nrole = 0\nresident = \"on_open\"\nhidden = false\n"
            )
        };
        let mut text = format!(
            "format = 1\ndesign_size = [1024, 768]\n\n[root]\nstyles = []\n{}\n[root.sounds]\n",
            node("window", "base", root)
        );
        for &(id, rect) in images {
            text += &format!(
                "\n[[root.children]]\ntexture = \"ui_us/fixture.ktx2\"\nuv = [0.0, 0.0, 1.0, 1.0]\nanimated = false\n\
                 fps = 30.0\n{}\n[root.children.sounds]\n",
                node("image", id, rect)
            );
        }
        text
    }

    /// The 1.298 character frame's shape (MAP-797, Q-2082), from the converted stock layouts' rects: the nation 1 frame
    /// is 459 tall with its tab row ending at y 81, the nation 2 frame 468 tall with its tab row ending at y 84; the
    /// nation 2 state page's root starts at x −3. Each page's base image starts where its nation's tab row ends
    /// (nation 1) or one pixel above it (nation 2, as stock draws it).
    const FRAMES: [(&str, Rect, Rect); 2] = [
        ("ui_us/ka_frame.cslayout", [0, 0, 289, 459], [1, 40, 287, 81]),
        ("ui_us/el_frame.cslayout", [0, 0, 294, 468], [1, 6, 286, 84]),
    ];
    /// A page's layout per nation: (asset ID, root rect, base image rect).
    type NationPage = (&'static str, Rect, Rect);
    const PAGES: [(&str, [NationPage; 2]); 3] = [
        (
            "status_page",
            [
                ("ui_us/ka_state.cslayout", [0, 0, 294, 463], [2, 81, 287, 459]),
                ("ui_us/el_state.cslayout", [-3, 0, 294, 468], [4, 83, 289, 462]),
            ],
        ),
        (
            "ka_page_quest",
            [
                ("ui_us/ka_quest.cslayout", [0, 0, 292, 461], [2, 81, 288, 460]),
                ("ui_us/el_quest.cslayout", [0, 0, 287, 465], [0, 83, 286, 462]),
            ],
        ),
        (
            "friends",
            [
                ("ui_us/ka_friends.cslayout", [0, 0, 291, 460], [2, 81, 287, 459]),
                ("ui_us/el_friends.cslayout", [0, 0, 287, 462], [1, 83, 286, 462]),
            ],
        ),
    ];

    fn status_package() -> Package {
        let mut package = Package::default();
        let mut registry = String::from(
            "[status]\nplace = { anchor = { edge = \"top-left\", offset = [0, 90] } }\n\
             layout = { 1 = \"ui_us/ka_frame.cslayout\", 2 = \"ui_us/el_frame.cslayout\" }\n",
        );
        let mut assets = Vec::new();
        for (id, rect, tabs) in FRAMES {
            assets.push((id, layout_text(rect, &[("tabs", tabs)])));
        }
        for (name, nations) in PAGES {
            registry += &format!(
                "[{name}]\nplace = {{ anchor = {{ edge = \"bottom-left\", offset = [0, -459], after = \"status\" }} }}\n\
                 layout = {{ 1 = \"{}\", 2 = \"{}\" }}\n",
                nations[0].0, nations[1].0
            );
            for (id, root, base) in nations {
                assets.push((id, layout_text(root, &[("base", base)])));
            }
        }
        // Not a status tab: its nation layouts keep their roots.
        registry +=
            "[other]\nlayout = { 1 = \"ui_us/ka_state.cslayout\", 2 = \"ui_us/el_other.cslayout\" }\n";
        assets.push(("ui_us/el_other.cslayout", layout_text([-3, 0, 294, 468], &[])));
        package
            .add(
                assets
                    .into_iter()
                    .map(|(id, text)| {
                        ValidatedAsset::new(Asset {
                            id: id.parse().unwrap(),
                            kind: AssetKind::Layout,
                            role: Role::Client,
                            bytes: layout::write(&layout::read(text.as_bytes()).unwrap())
                                .unwrap()
                                .into_bytes(),
                        })
                        .unwrap()
                    })
                    .chain([ValidatedAsset::new(Asset {
                        id: layout::registry::ASSET_ID.parse().unwrap(),
                        kind: AssetKind::Profile,
                        role: Role::Client,
                        bytes: registry.into_bytes(),
                    })
                    .unwrap()])
                    .collect(),
            )
            .unwrap();
        package
    }

    fn converted(package: &Package, id: &str) -> Layout {
        layout::read(&package.asset(&id.parse().unwrap()).unwrap().bytes).unwrap()
    }

    // MAP-402 (Q-2082): a nation whose frame or page root differs from nation 1's gets its page layout root moved, so
    // the shared anchor puts every child where its stock client draws it: at the frame plus its file position. Placed
    // by the engine's rule (the root at the anchor, each child at the root plus its offset from the root's origin),
    // the nation 2 pages no longer leave an 8 px strip under the tab row, and the state page is not 3 px to the
    // right. nation 1's layouts, a page whose root already fits and a window that is not a status tab are unchanged;
    // each moved root is a deviation with its shift. MAP-402's check (Q-2083): each child lands at the frame's origin
    // plus its stock file position (nation 2's base images overlap the header's last row by one pixel, as in stock).
    #[test]
    fn map_402_nation_pages_land_at_their_stock_frame_positions_q_2082() {
        use cs_formats::layout::registry::{Anchor, AnchorEdge};
        let mut package = status_package();
        let mut report = Report::new(Default::default(), Default::default(), BTreeMap::new());
        align_status_pages(&mut package, &mut report).unwrap();
        let anchor = Anchor {
            edge: AnchorEdge::BottomLeft,
            offset: [0, -459],
            after: Some("status".into()),
            to: None,
        };
        for (nation, (frame_id, [_, _, frame_right, frame_bottom], _)) in FRAMES.into_iter().enumerate() {
            assert_eq!(converted(&package, frame_id).root.rect, FRAMES[nation].1);
            // The frame at rest and part-way through its slide in from the left.
            for [frame_x, frame_y] in [[0, 90], [-200, 90]] {
                let frame = [frame_x, frame_y, frame_x + frame_right, frame_y + frame_bottom];
                for (name, nations) in PAGES {
                    let (id, _, base) = nations[nation];
                    let page = converted(&package, id);
                    let [left, top, right, bottom] = page.root.rect;
                    let [x, y] = anchored_after(&anchor, [right - left, bottom - top], frame);
                    let child = &page.root.children[0];
                    assert_eq!(child.rect, base, "{name} {nation}");
                    let drawn = [x + base[0] - left, y + base[1] - top];
                    assert_eq!(
                        drawn,
                        [frame_x + base[0], frame_y + base[1]],
                        "{name} nation {}",
                        nation + 1
                    );
                }
            }
        }
        assert_eq!(
            converted(&package, "ui_us/ka_state.cslayout").root.rect,
            [0, 0, 294, 463]
        );
        assert_eq!(
            converted(&package, "ui_us/el_state.cslayout").root.rect,
            [0, 9, 297, 477]
        );
        assert_eq!(
            converted(&package, "ui_us/el_quest.cslayout").root.rect,
            [0, 9, 287, 474]
        );
        assert_eq!(
            converted(&package, "ui_us/el_other.cslayout").root.rect,
            [-3, 0, 294, 468]
        );
        let deviations: Vec<_> = report
            .deviations
            .iter()
            .map(|deviation| {
                (
                    deviation.requirement.as_str(),
                    deviation.files.clone(),
                    deviation.reason.clone(),
                )
            })
            .collect();
        let shifted = |id: &str, shift: &str| {
            (
                "MAP-402",
                BTreeSet::from([id.to_owned()]),
                format!(
                    "the status tab page's root (its hit rectangle) moved by {shift}, so its children draw at their \
                     stock frame positions (Q-2082)"
                ),
            )
        };
        assert_eq!(
            deviations,
            [
                shifted("ui_us/el_friends.cslayout", "[0, 9]"),
                shifted("ui_us/el_quest.cslayout", "[0, 9]"),
                shifted("ui_us/el_state.cslayout", "[3, 9]"),
            ]
        );
        // A second pass changes nothing.
        let before = report.deviations.len();
        align_status_pages(&mut package, &mut report).unwrap();
        assert_eq!(report.deviations.len(), before);
        assert_eq!(
            converted(&package, "ui_us/el_state.cslayout").root.rect,
            [0, 9, 297, 477]
        );
    }

    // MAP-402 (Q-2082), through a run: the 1.298 quest page (column 10, MAP-797's `btn_quest`) is anchored after
    // `status` like the other status tabs, from nation 1's rows, and the nation 2 page layouts written for the run
    // have their roots moved so their children land at their stock frame positions. (In a 1534 table, column 10 is
    // no tab: `map_126_every_edge_anchor_keeps_its_layout_x_q_1907` keeps its placement.)
    #[test]
    fn map_402_the_quest_page_is_a_status_tab_and_nation_pages_are_aligned_in_a_run_q_2082() {
        use cs_formats::layout::registry::{Anchor, AnchorEdge, Placement};
        let mut formats = Registry::default();
        register(&mut formats).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir_all(root.join("ui_us")).unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        let files = [
            (
                7,
                ["ka_various_frame", "el_various_frame"],
                [[0, 0, 289, 459], [0, 0, 294, 468]],
            ),
            (
                8,
                ["ka_page_state", "el_page_state"],
                [[0, 0, 294, 463], [-3, 0, 294, 468]],
            ),
            (
                10,
                ["ka_page_quest", "el_page_quest"],
                [[0, 0, 292, 461], [0, 0, 287, 465]],
            ),
        ];
        for (_, stems, regions) in files {
            for (stem, region) in stems.into_iter().zip(regions) {
                std::fs::write(root.join(format!("ui_us/{stem}_us.uif")), window_uif(region)).unwrap();
            }
        }
        let paths: Vec<_> = files
            .iter()
            .map(|(column, stems, _)| (*column, stems.map(|stem| format!("UI_us\\{stem}_us.uif"))))
            .collect();
        let paths: Vec<_> = paths
            .iter()
            .map(|(column, [ka, el])| (*column, [ka.as_str(), el.as_str()]))
            .collect();
        std::fs::write(root.join(UI_TABLE), ui_table_of(145, &paths)).unwrap();
        let mut index = ClientIndex::build(root).unwrap();
        index.set_version(crate::version::ClientVersion::Ko1298);
        let options = crate::report::RunOptions {
            only: BTreeSet::from([LayoutFormat::KIND.to_owned(), UiTableFormat::KIND.to_owned()]),
            ..Default::default()
        };
        let (package, report) = crate::pipeline::run(&index, &formats, None, options, None).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let windows = layout::registry::read(
            &package
                .asset(&layout::registry::ASSET_ID.parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let anchor = Placement::Anchor(Anchor {
            edge: AnchorEdge::BottomLeft,
            offset: [0, -459],
            after: Some("status".into()),
            to: None,
        });
        assert_eq!(windows["status_page"].place, anchor);
        assert_eq!(windows["ka_page_quest"].place, anchor);
        for (id, rect) in [
            ("ui_us/ka_page_state_us.cslayout", [0, 0, 294, 463]),
            ("ui_us/el_page_state_us.cslayout", [0, 9, 297, 477]),
            ("ui_us/ka_page_quest_us.cslayout", [0, 0, 292, 461]),
            ("ui_us/el_page_quest_us.cslayout", [0, 9, 287, 474]),
            ("ui_us/el_various_frame_us.cslayout", [0, 0, 294, 468]),
        ] {
            assert_eq!(converted(&package, id).root.rect, rect, "{id}");
        }
        assert_eq!(
            report
                .deviations
                .iter()
                .filter(|deviation| deviation.requirement == "MAP-402")
                .count(),
            2
        );
    }

    // MAP-402 (Q-1561, Q-1562) and MAP-580: the pages shown as tabs of `status`, the alliance pages included, are anchored bottom-left after `status`, the
    // offset being their root's origin in the frame's file coordinates less the frame's height in y, taken from the
    // converted layouts; placed by the engine's rule, each page's top-left lands at the frame's origin plus that
    // origin, inside the frame, wherever the frame is in its slide. The frame keeps its own placement, and without a
    // converted frame the pages keep the file rule. The pinned registry reader accepts the anchors.
    #[test]
    fn map_402_status_pages_anchor_to_the_frame_q_1561() {
        use cs_formats::layout::registry::{Anchor, AnchorEdge, Placement};
        // The frame's root is 348 x 495.
        let frame = (7, "co_various_frame", [2, 5, 350, 500]);
        let pages = [
            (8, "co_page_state", [2, 58, 340, 480], "status_page", [0, 53]),
            (11, "co_page_friends", [12, 65, 300, 470], "friends", [10, 60]),
            (9, "co_page_clan", [2, 58, 338, 490], "clan", [0, 53]),
            (73, "co_page_knights", [7, 61, 330, 495], "clan_alt", [5, 56]),
            (
                74,
                "co_page_knights_union_main",
                [4, 60, 336, 488],
                "alliance_leader",
                [2, 55],
            ),
            (
                75,
                "co_page_knights_union_sub",
                [6, 59, 334, 486],
                "alliance_member",
                [4, 54],
            ),
        ];
        let mut formats = Registry::default();
        register(&mut formats).unwrap();
        for with_frame in [true, false] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path();
            std::fs::create_dir_all(root.join("ui_us")).unwrap();
            std::fs::create_dir_all(root.join("data")).unwrap();
            let files: Vec<_> = pages
                .iter()
                .map(|&(column, stem, region, _, _)| (column, stem, region))
                .chain(with_frame.then_some(frame))
                .collect();
            for &(_, stem, region) in &files {
                std::fs::write(root.join(format!("ui_us/{stem}_us.uif")), window_uif(region)).unwrap();
            }
            let paths: Vec<_> = files
                .iter()
                .map(|&(column, stem, _)| (column, format!("UI_us\\{stem}_us.uif")))
                .collect();
            let paths: Vec<_> = paths
                .iter()
                .map(|(column, path)| (*column, path.as_str()))
                .collect();
            std::fs::write(root.join(UI_TABLE), ui_table_bytes(&paths)).unwrap();
            let index = ClientIndex::build(root).unwrap();
            let options = crate::report::RunOptions {
                only: BTreeSet::from([LayoutFormat::KIND.to_owned(), UiTableFormat::KIND.to_owned()]),
                ..Default::default()
            };
            let (package, report) = crate::pipeline::run(&index, &formats, None, options, None).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            let bytes = &package
                .asset(&layout::registry::ASSET_ID.parse().unwrap())
                .unwrap()
                .bytes;
            let windows = layout::registry::read(bytes).unwrap();
            for (_, _, [left, top, right, bottom], name, [ox, oy]) in pages {
                let window = &windows[name];
                assert!(window.layout.is_some(), "{name}");
                assert!(window.slide.is_none(), "{name}");
                if !with_frame {
                    assert_eq!(window.place, Placement::File, "{name}");
                    continue;
                }
                let anchor = Anchor {
                    edge: AnchorEdge::BottomLeft,
                    offset: [ox, oy - 495],
                    after: Some("status".into()),
                    to: None,
                };
                assert_eq!(window.place, Placement::Anchor(anchor.clone()), "{name}");
                // The frame at rest (2, 90, its own layout x) and part-way through its slide in from the left.
                for [frame_x, frame_y] in [[2, 90], [-200, 90]] {
                    let reference = [frame_x, frame_y, frame_x + 348, frame_y + 495];
                    let [x, y] = anchored_after(&anchor, [right - left, bottom - top], reference);
                    assert_eq!([x, y], [frame_x + ox, frame_y + oy], "{name}");
                    assert!(
                        (frame_x..frame_x + 348).contains(&x) && (frame_y..frame_y + 495).contains(&y),
                        "{name}"
                    );
                }
            }
            // MAP-126 (Q-1907): the frame keeps its own layout x (2) when its layout converted.
            assert_eq!(
                windows["status"].place,
                Placement::Anchor(Anchor {
                    edge: AnchorEdge::TopLeft,
                    offset: [if with_frame { 2 } else { 0 }, 90],
                    after: None,
                    to: None,
                })
            );
            assert_eq!(windows["status"].layout.is_some(), with_frame);
        }
    }

    // MAP-126 (Q-1777): the chat window's anchor after the task bar keeps its layout's x (the root's left x, -2 here),
    // and the message window's keeps its right overhang past the design width (6 here, 0 when the root ends inside
    // it). Without a converted layout they keep the plain anchors. Placed by the engine's rule after a task bar at
    // x 0, the chat root lands at its own layout x.
    #[test]
    fn map_126_edge_windows_keep_their_layout_x_q_1777() {
        use cs_formats::layout::registry::{Anchor, AnchorEdge, Placement};
        let mut formats = Registry::default();
        register(&mut formats).unwrap();
        let cases: [(Option<Rect>, Option<Rect>, i32, i32); 3] = [
            (Some([-2, 0, 414, 205]), Some([700, 0, 1030, 205]), -2, 6),
            (Some([0, 0, 416, 205]), Some([600, 0, 1024, 205]), 0, 0),
            (None, None, 0, 0),
        ];
        for (chat, info, chat_x, info_x) in cases {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path();
            std::fs::create_dir_all(root.join("ui_us")).unwrap();
            std::fs::create_dir_all(root.join("data")).unwrap();
            let mut paths = Vec::new();
            for (column, stem, region) in [(4, "co_chatting_box", chat), (5, "co_messagebox", info)] {
                if let Some(region) = region {
                    std::fs::write(root.join(format!("ui_us/{stem}_us.uif")), window_uif(region)).unwrap();
                    paths.push((column, format!("UI_us\\{stem}_us.uif")));
                }
            }
            let paths: Vec<_> = paths
                .iter()
                .map(|(column, path)| (*column, path.as_str()))
                .collect();
            std::fs::write(root.join(UI_TABLE), ui_table_bytes(&paths)).unwrap();
            let index = ClientIndex::build(root).unwrap();
            let options = crate::report::RunOptions {
                only: BTreeSet::from([LayoutFormat::KIND.to_owned(), UiTableFormat::KIND.to_owned()]),
                ..Default::default()
            };
            let (package, report) = crate::pipeline::run(&index, &formats, None, options, None).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            let bytes = &package
                .asset(&layout::registry::ASSET_ID.parse().unwrap())
                .unwrap()
                .bytes;
            let windows = layout::registry::read(bytes).unwrap();
            let chat_anchor = Anchor {
                edge: AnchorEdge::TopLeft,
                offset: [chat_x, 0],
                after: Some("task_bar".into()),
                to: None,
            };
            assert_eq!(
                windows["chat"].place,
                Placement::Anchor(chat_anchor.clone()),
                "{chat:?}"
            );
            assert_eq!(
                windows["info_box"].place,
                Placement::Anchor(Anchor {
                    edge: AnchorEdge::TopRight,
                    offset: [info_x, 0],
                    after: Some("task_bar".into()),
                    to: None,
                }),
                "{info:?}"
            );
            if let Some([left, top, right, bottom]) = chat {
                let task_bar = [0, 700, 1024, 768];
                let [x, _] = anchored_after(&chat_anchor, [right - left, bottom - top], task_bar);
                assert_eq!(x, left);
            }
        }
    }

    /// The window registry converted in process from a synthetic client whose UI table names, in both nation rows,
    /// the layout `ui_us/<stem>_us.uif` for each of `files` (column, stem, root region); a `None` region names a file
    /// the client lacks. Returns the registry and each converted layout's asset id with its region.
    fn converted_registry(
        files: &[(usize, String, Option<Rect>)],
    ) -> (
        cs_formats::layout::registry::WindowRegistry,
        BTreeMap<String, Rect>,
    ) {
        converted_registry_of(crate::version::ClientVersion::Ko1534, files)
    }

    /// `converted_registry` for a client read as `version` (CONV-061).
    fn converted_registry_of(
        version: crate::version::ClientVersion,
        files: &[(usize, String, Option<Rect>)],
    ) -> (
        cs_formats::layout::registry::WindowRegistry,
        BTreeMap<String, Rect>,
    ) {
        let files: Vec<_> = files
            .iter()
            .map(|(column, stem, region)| (*column, [stem.clone(), stem.clone()], *region))
            .collect();
        converted_registry_by_nation(version, &files)
    }

    /// `converted_registry_of` with each column's layout stem for nation rows 1 and 2.
    fn converted_registry_by_nation(
        version: crate::version::ClientVersion,
        files: &[(usize, [String; 2], Option<Rect>)],
    ) -> (
        cs_formats::layout::registry::WindowRegistry,
        BTreeMap<String, Rect>,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir_all(root.join("ui_us")).unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        let mut regions = BTreeMap::new();
        for (_, stems, region) in files {
            if let Some(region) = region {
                for stem in stems {
                    std::fs::write(root.join(format!("ui_us/{stem}_us.uif")), window_uif(*region)).unwrap();
                    let id = Target::Layout.asset_id(&format!("ui_us/{stem}_us.uif")).unwrap();
                    regions.insert(id.to_string(), *region);
                }
            }
        }
        let paths: Vec<_> = files
            .iter()
            .map(|(column, stems, _)| (*column, stems.clone().map(|stem| format!("UI_us\\{stem}_us.uif"))))
            .collect();
        let count = match version {
            crate::version::ClientVersion::Ko1534 => COLUMN_COUNT,
            crate::version::ClientVersion::Ko1298 => 145,
            crate::version::ClientVersion::Ko1264 => 131,
            crate::version::ClientVersion::Ko1268 => 117,
            crate::version::ClientVersion::Ko1453 => 198,
            crate::version::ClientVersion::Ko1097 => 58,
        };
        let paths: Vec<_> = paths
            .iter()
            .map(|(column, [one, two])| (*column, [one.as_str(), two.as_str()]))
            .collect();
        std::fs::write(root.join(UI_TABLE), ui_table_of(count, &paths)).unwrap();
        let mut index = ClientIndex::build(root).unwrap();
        index.set_version(version);
        let mut formats = Registry::default();
        register(&mut formats).unwrap();
        let options = crate::report::RunOptions {
            only: BTreeSet::from([LayoutFormat::KIND.to_owned(), UiTableFormat::KIND.to_owned()]),
            ..Default::default()
        };
        let (package, report) = crate::pipeline::run(&index, &formats, None, options, None).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let bytes = &package
            .asset(&layout::registry::ASSET_ID.parse().unwrap())
            .unwrap()
            .bytes;
        (layout::registry::read(bytes).unwrap(), regions)
    }

    /// The x the pinned engine's LAY-041 rule (`cs-ui` `placement.rs::anchored`, scale 1) gives a root of `width`
    /// anchored to the screen (no `after`) of a 1024-wide viewport.
    fn anchored_on_screen(anchor: &cs_formats::layout::registry::Anchor, width: i32) -> i32 {
        use cs_formats::layout::registry::AnchorEdge::*;
        let x = match anchor.edge {
            TopLeft | BottomLeft | Left => 0,
            Top | Bottom => (1024 - width).div_euclid(2),
            TopRight | BottomRight | Right => 1024 - width,
        };
        x + anchor.offset[0]
    }

    // MAP-126 (Q-1777, Q-1907): every window the registry anchors to a left or right edge keeps its own layout's x,
    // whatever the window: a left edge (`top-left`, `bottom-left`) adds the root's left x, a right edge (`top-right`,
    // `bottom-right`) its overhang past the 1024 design width (0 when none), to the placement's own offset. Anchors at
    // the top or bottom centre, and `right` beside another window, are unchanged; so is an anchor whose layout the
    // client lacks. The status pages' offsets, already the page's x less the frame's, take nothing more. Every
    // registered column of a synthetic UI table names a layout, through the stock layout reader and a run in process.
    #[test]
    fn map_126_every_edge_anchor_keeps_its_layout_x_q_1907() {
        use cs_formats::layout::registry::{Anchor, AnchorEdge, Placement, WindowLayout};
        let chosen: BTreeMap<usize, Option<Rect>> = BTreeMap::from([
            // chat: left x -2 (Q-1777).
            (4, Some([-2, 0, 414, 205])),
            // info_box: right overhang 6.
            (5, Some([700, 0, 1030, 205])),
            // status frame (left x -5) and its character page.
            (7, Some([-5, 0, 343, 495])),
            (8, Some([-3, 53, 335, 480])),
            // inventory: ends on the design width, no overhang.
            (12, Some([600, 0, 1024, 500])),
            // shop (and the mall, its copy): ends inside, no overhang.
            (13, Some([-4, 0, 1000, 500])),
            // target_bar: top only, left x -5.
            (15, Some([-5, 0, 300, 50])),
            // hotkeys: top, after the task bar.
            (18, Some([-7, 0, 500, 40])),
            // party: right edge with a negative left x, overhang 3.
            (20, Some([-3, 0, 1027, 100])),
            // mail_read and cloak_palette: `right` beside another window.
            (152, Some([-4, 0, 1030, 100])),
            (204, Some([-4, 0, 1030, 100])),
            // char_seal: the client lacks its layout.
            (195, None),
            // char_seal_info (Q-1907).
            (197, Some([-108, 0, 349, 537])),
        ]);
        let files: Vec<_> = (2..=COLUMN_COUNT)
            // The helper window's layout (column 161, centred) starts MAP-451's settings, which need its controls.
            .filter(|&column| !unregistered(column) && !unconverted(column) && column != 161)
            .map(|column| {
                let c = column as i32;
                let region = chosen.get(&column).copied().unwrap_or(Some([
                    -(c % 7),
                    0,
                    if c % 3 == 0 { 1024 + c % 5 } else { 400 + c },
                    100,
                ]));
                (column, format!("synthetic_{column}"), region)
            })
            .collect();
        let (windows, regions) = converted_registry(&files);
        let root = |name: &str| match &windows[name].layout {
            Some(WindowLayout::Shared(id)) => regions.get(id).copied(),
            Some(WindowLayout::ByNation(nations)) => nations.get("1").and_then(|id| regions.get(id)).copied(),
            None => None,
        };
        let pages = [
            "status_page",
            "friends",
            "clan",
            "clan_alt",
            "alliance_leader",
            "alliance_member",
        ];
        let mut edges = BTreeMap::<String, usize>::new();
        for (name, window) in &windows {
            let Placement::Anchor(anchor) = &window.place else {
                continue;
            };
            if pages.contains(&name.as_str()) {
                // MAP-402: the page's x less the frame's, not the page's own x again.
                let (page, frame) = (root(name).unwrap(), root("status").unwrap());
                assert_eq!(anchor.offset[0], page[0] - frame[0], "{name}");
                continue;
            }
            let (place, _, _) = placement(if name == "mall" { "shop" } else { name });
            let place = place.unwrap_or_else(|| panic!("{name}"));
            let [base_x, base_y] = [0, 1].map(|i| place["anchor"]["offset"][i].as_integer().unwrap() as i32);
            let left_edge = matches!(anchor.edge, AnchorEdge::TopLeft | AnchorEdge::BottomLeft)
                || (anchor.edge == AnchorEdge::Left && anchor.after.is_none());
            let right_edge = matches!(anchor.edge, AnchorEdge::TopRight | AnchorEdge::BottomRight)
                || (anchor.edge == AnchorEdge::Right && anchor.after.is_none());
            let kept = match root(name) {
                Some([left, ..]) if left_edge => left,
                Some([_, _, right, _]) if right_edge => (right - 1024).max(0),
                _ => 0,
            };
            assert_eq!(anchor.offset, [base_x + kept, base_y], "{name}");
            if left_edge || right_edge {
                *edges.entry(format!("{:?}", anchor.edge)).or_default() += 1;
                // Placed against the screen, a left-edge root, and a right-edge root reaching the design width,
                // land at their own layout x.
                if let (None, Some([left, _, right, _])) = (&anchor.after, root(name))
                    && (left_edge || right >= 1024)
                {
                    assert_eq!(anchored_on_screen(anchor, right - left), left, "{name}");
                }
            }
        }
        // Every left- and right-edge kind the registry uses is covered.
        for (edge, at_least) in [
            ("TopLeft", 6),
            ("BottomLeft", 3),
            ("TopRight", 15),
            ("BottomRight", 1),
        ] {
            assert!(
                edges.get(edge).copied().unwrap_or(0) >= at_least,
                "{edge}: {edges:?}"
            );
        }
        let place = |name: &str| match &windows[name].place {
            Placement::Anchor(anchor) => anchor.clone(),
            other => panic!("{name}: {other:?}"),
        };
        let at = |edge, offset: [i32; 2], after: Option<&str>| Anchor {
            edge,
            offset,
            after: after.map(Into::into),
            to: None,
        };
        assert_eq!(place("chat"), at(AnchorEdge::TopLeft, [-2, 0], Some("task_bar")));
        assert_eq!(
            place("info_box"),
            at(AnchorEdge::TopRight, [6, 0], Some("task_bar"))
        );
        assert_eq!(place("status"), at(AnchorEdge::TopLeft, [-5, 90], None));
        assert_eq!(
            place("status_page"),
            at(AnchorEdge::BottomLeft, [2, 53 - 495], Some("status"))
        );
        assert_eq!(place("inventory"), at(AnchorEdge::TopRight, [0, 10], None));
        assert_eq!(place("shop"), at(AnchorEdge::TopRight, [0, 10], None));
        assert_eq!(place("mall"), place("shop"));
        assert_eq!(place("party"), at(AnchorEdge::TopRight, [3, 80], None));
        assert_eq!(place("target_bar"), at(AnchorEdge::Top, [0, 0], None));
        assert_eq!(place("hotkeys"), at(AnchorEdge::Top, [50, 0], Some("task_bar")));
        assert_eq!(place("mail_read"), at(AnchorEdge::Right, [0, 0], Some("mail")));
        assert_eq!(
            place("cloak_palette"),
            at(AnchorEdge::Right, [0, 0], Some("cloak_shop"))
        );
        assert!(windows["char_seal"].layout.is_none());
        assert_eq!(place("char_seal"), at(AnchorEdge::TopRight, [0, 10], None));
        assert_eq!(place("char_seal_info"), at(AnchorEdge::TopLeft, [-108, 0], None));
        // The page lands at its own layout x when the frame is at rest.
        let [left, top, right, bottom] = root("status_page").unwrap();
        let frame = [-5, 90, -5 + 348, 90 + 495];
        let [x, _] = anchored_after(&place("status_page"), [right - left, bottom - top], frame);
        assert_eq!(x, left);
    }

    // MAP-126 (Q-1907): the character seal's tooltip window, root `[-108, 0, 349, 537]`, is anchored top-left at
    // `[-108, 0]`, so the engine places its root at x -108 as the stock client does.
    #[test]
    fn map_126_char_seal_info_keeps_its_root_x_q_1907() {
        use cs_formats::layout::registry::{Anchor, AnchorEdge, Placement};
        let (windows, _) =
            converted_registry(&[(197, "co_character_seal_tooltip".into(), Some([-108, 0, 349, 537]))]);
        let anchor = Anchor {
            edge: AnchorEdge::TopLeft,
            offset: [-108, 0],
            after: None,
            to: None,
        };
        assert_eq!(windows["char_seal_info"].place, Placement::Anchor(anchor.clone()));
        assert_eq!(anchored_on_screen(&anchor, 349 + 108), -108);
    }

    // MAP-126 (Q-1950): the 1.298 task bar, drawn from the command bar (column 3), is anchored at the bottom, centred,
    // offset 0, so the pinned engine's LAY-041 rule keeps its fixed 1024-wide root centred at the bottom at any width.
    // The 1534 task bar (column 157) stays anchored bottom-left. Converted in process through the stock layout reader
    // and read back by the pinned registry reader.
    /// MAP-198 (Q-2185, Q-2257): the 1.298 program loads every window from the player's nation's row, so a window
    /// whose two nation rows name different files is registered per nation: the message box 1534 fixes to nation 2's
    /// row. Create and select are the exception: a client that ships the shared `co_` layouts draws those in the
    /// current form, although its table names older per-nation ones (columns 24 and 25). Without the shared layouts
    /// the older ones are drawn, each with `form = "older"` (MAP-198A, LAY-040, Q-2196). A 1534 client keeps the
    /// shared windows and the fixed row.
    #[test]
    fn map_198_q_2257_older_clients_draw_the_shared_front_windows_they_ship() {
        use crate::version::ClientVersion;
        // Away from the screen's corner, where a window without a place fails the conversion (MAP-636).
        let region = Some([100, 100, 300, 200]);
        let pair = |one: &str, two: &str| [one.to_owned(), two.to_owned()];
        let files = [
            (24, pair("ka_charactercreate", "el_charactercreate"), region),
            (25, pair("ka_characterselect", "el_characterselect"), region),
            (27, pair("ka_messagebox", "el_messagebox"), region),
            (121, pair("co_characterselect", "co_characterselect"), region),
            (122, pair("co_charactercreate", "co_charactercreate"), region),
        ];
        let layout = |stem: &str| {
            Target::Layout
                .asset_id(&format!("ui_us/{stem}_us.uif"))
                .unwrap()
                .to_string()
        };
        let by_nation = |one: &str, two: &str| {
            Some(cs_formats::layout::registry::WindowLayout::ByNation(
                BTreeMap::from([("1".to_owned(), layout(one)), ("2".to_owned(), layout(two))]),
            ))
        };
        use cs_formats::layout::registry::{WindowForm, WindowLayout};
        let shared = |stem: &str| Some(WindowLayout::Shared(layout(stem)));
        let (windows, _) = converted_registry_by_nation(ClientVersion::Ko1298, &files);
        assert_eq!(windows["character_create"].layout, shared("co_charactercreate"));
        // Column 121 is no fixed-row column, so both nations name the one shared layout, as on 1534.
        assert_eq!(
            windows["character_select"].layout,
            by_nation("co_characterselect", "co_characterselect")
        );
        assert_eq!(windows["character_create"].form, WindowForm::Current);
        assert_eq!(windows["character_select"].form, WindowForm::Current);
        assert_eq!(
            windows["message_box"].layout,
            by_nation("ka_messagebox", "el_messagebox")
        );
        assert_eq!(windows["message_box"].form, WindowForm::Current);
        // A client that ships no shared layout draws its older per-nation windows, and says so (LAY-040).
        let (windows, _) = converted_registry_by_nation(ClientVersion::Ko1298, &files[..3]);
        assert_eq!(
            windows["character_create"].layout,
            by_nation("ka_charactercreate", "el_charactercreate")
        );
        assert_eq!(
            windows["character_select"].layout,
            by_nation("ka_characterselect", "el_characterselect")
        );
        assert_eq!(windows["character_create"].form, WindowForm::Older);
        assert_eq!(windows["character_select"].form, WindowForm::Older);
        let (windows, _) = converted_registry_by_nation(ClientVersion::Ko1534, &files);
        assert_eq!(windows["character_create"].form, WindowForm::Current);
        assert_eq!(windows["character_select"].form, WindowForm::Current);
        assert_eq!(
            windows["message_box"].layout,
            Some(cs_formats::layout::registry::WindowLayout::Shared(layout(
                "el_messagebox"
            )))
        );
        assert_eq!(
            windows["character_create"].layout,
            Some(cs_formats::layout::registry::WindowLayout::Shared(layout(
                "co_charactercreate"
            )))
        );
    }

    /// MAP-198 (Q-2257) with the front end's omissions (MAP-198A): a client that ships the shared create and select
    /// layouts omits the older ones, 1.298 as well as 1534, although 1.298's two nation rows name them per nation.
    #[test]
    fn map_198_q_2257_the_older_front_layouts_are_omitted_beside_the_shared_ones() {
        use crate::version::ClientVersion;
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for folder in ["ui_us", "data", "chrselect"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("chrselect/ka_light_0.n3light"), []).unwrap();
        let stems = [
            (24, ["ka_charactercreate", "el_charactercreate"]),
            (25, ["ka_characterselect", "el_characterselect"]),
            (121, ["co_characterselect", "co_characterselect"]),
            (122, ["co_charactercreate", "co_charactercreate"]),
        ];
        let paths: Vec<_> = stems
            .iter()
            .map(|(column, pair)| (*column, pair.map(|stem| format!("UI_us\\{stem}_us.uif"))))
            .collect();
        for (_, pair) in &stems {
            for stem in pair {
                std::fs::write(
                    root.join(format!("ui_us/{stem}_us.uif")),
                    window_uif([0, 0, 200, 100]),
                )
                .unwrap();
            }
        }
        let paths: Vec<_> = paths
            .iter()
            .map(|(column, [one, two])| (*column, [one.as_str(), two.as_str()]))
            .collect();
        let older = [
            "ka_charactercreate",
            "el_charactercreate",
            "ka_characterselect",
            "el_characterselect",
        ]
        .map(|stem| format!("ui_us/{stem}_us.uif"));
        for (version, count, kept) in [
            (ClientVersion::Ko1298, 145, false),
            (ClientVersion::Ko1534, COLUMN_COUNT, false),
        ] {
            std::fs::write(root.join(UI_TABLE), ui_table_of(count, &paths)).unwrap();
            let mut index = ClientIndex::build(root).unwrap();
            index.set_version(version);
            let front = crate::profile::front::Sources::load(&index, true);
            assert!(front.enabled);
            for path in &older {
                assert_eq!(!front.omitted.contains(path), kept, "{version:?} {path}");
            }
        }
    }

    #[test]
    fn map_126_the_1298_task_bar_is_centred_at_the_bottom_q_1950() {
        use crate::version::ClientVersion;
        use cs_formats::layout::registry::{Anchor, AnchorEdge, Placement};
        use cs_ui::placement::{UiScale, place_root};
        let bar = [0, 0, 1024, 65];
        let files = [
            (3, "ka_cmd".to_owned(), Some(bar)),
            (157, "co_taskbar".to_owned(), Some(bar)),
        ];
        let (windows, _) = converted_registry_of(ClientVersion::Ko1298, &files);
        let place = &windows["task_bar"].place;
        assert_eq!(
            *place,
            Placement::Anchor(Anchor {
                edge: AnchorEdge::Bottom,
                offset: [0, 0],
                after: None,
                to: None,
            })
        );
        for (viewport, origin) in [([1024, 768], [0, 703]), ([1600, 900], [288, 835])] {
            let [x, y, ..] = place_root(place, bar, viewport, UiScale::default(), None, false);
            assert_eq!([x, y], origin, "{viewport:?}");
        }
        let (windows, _) = converted_registry_of(ClientVersion::Ko1534, &files);
        assert_eq!(
            windows["task_bar"].place,
            Placement::Anchor(Anchor {
                edge: AnchorEdge::BottomLeft,
                offset: [0, 0],
                after: None,
                to: None,
            })
        );
    }

    // MAP-126 (Q-1956): on 1.298, `chat`, `info_box` and `hotkeys` are anchored to the screen, not after the centred
    // task bar, with offsets measured on the converted layouts: chat and the info box bottom-left, their bottoms on the
    // bar's height, the info box at the chat root's right x; the hot-key bar top-left under the status block (`hp_bar`).
    // Placed by the pinned engine's `place_root` at 1024 x 768 and 1600 x 900: the bar is centred, and the three keep
    // their offsets from the left, bottom and top edges. At 1024 x 768 the bar and chat are where the 1534 rules (the
    // rules `main` applied to 1.298) put them; the info box and hot-key bar move to the positions Q-1956 records. A 1534
    // client keeps the 1534 anchors. Synthetic layouts through the stock layout reader, read back by the pinned registry
    // reader.
    #[test]
    fn map_126_the_1298_chat_info_box_and_hotkeys_anchor_to_the_screen_q_1956() {
        use crate::version::ClientVersion;
        use cs_formats::layout::registry::{Anchor, AnchorEdge, Placement, WindowRegistry};
        use cs_ui::placement::{UiScale, place_root};
        let roots: [(&str, Rect); 5] = [
            ("task_bar", [0, 0, 1024, 60]),
            ("chat", [0, 0, 540, 140]),
            ("info_box", [0, 0, 320, 140]),
            ("hotkeys", [0, 0, 80, 340]),
            ("hp_bar", [0, 0, 340, 64]),
        ];
        let root = |name: &str| roots.iter().find(|(named, _)| *named == name).unwrap().1;
        // The 1.298 table draws the task bar from column 3 and the HP bar from column 6; 1534 has them at 157 and 159.
        let files: Vec<_> = [
            (3, "bar", "task_bar"),
            (157, "bar", "task_bar"),
            (4, "talk", "chat"),
            (5, "note", "info_box"),
            (18, "keys", "hotkeys"),
            (6, "state", "hp_bar"),
            (159, "state", "hp_bar"),
        ]
        .into_iter()
        .map(|(column, stem, name)| (column, stem.to_owned(), Some(root(name))))
        .collect();
        let at = |edge, offset, after: Option<&str>| {
            Placement::Anchor(Anchor {
                edge,
                offset,
                after: after.map(Into::into),
                to: None,
            })
        };
        // Each window's rect at `viewport`, a window anchored after another placed against that one's rect.
        let placed = |windows: &WindowRegistry, viewport: [u32; 2]| {
            let mut rects = BTreeMap::new();
            for name in ["task_bar", "hp_bar", "chat", "info_box", "hotkeys"] {
                let place = &windows[name].place;
                let after = match place {
                    Placement::Anchor(anchor) => anchor.after.as_ref().map(|after| rects[after.as_str()]),
                    _ => None,
                };
                let rect = place_root(
                    place,
                    root(name),
                    viewport,
                    UiScale::default(),
                    after,
                    windows[name].centre_halves,
                );
                rects.insert(name, rect);
            }
            rects
        };

        let (windows, _) = converted_registry_of(ClientVersion::Ko1298, &files);
        assert_eq!(windows["task_bar"].place, at(AnchorEdge::Bottom, [0, 0], None));
        assert_eq!(windows["chat"].place, at(AnchorEdge::BottomLeft, [0, -60], None));
        assert_eq!(
            windows["info_box"].place,
            at(AnchorEdge::BottomLeft, [540, -60], None)
        );
        assert_eq!(windows["hotkeys"].place, at(AnchorEdge::TopLeft, [0, 64], None));
        let small = placed(&windows, [1024, 768]);
        let large = placed(&windows, [1600, 900]);
        assert_eq!(small["task_bar"], [0, 708, 1024, 768]);
        assert_eq!(large["task_bar"], [288, 840, 1312, 900]);
        assert_eq!(small["chat"], [0, 568, 540, 708]);
        assert_eq!(large["chat"], [0, 700, 540, 840]);
        assert_eq!(small["info_box"], [540, 568, 860, 708]);
        assert_eq!(large["info_box"], [540, 700, 860, 840]);
        assert_eq!(small["hotkeys"], [0, 64, 80, 404]);
        assert_eq!(large["hotkeys"], [0, 64, 80, 404]);
        for (rects, [width, height]) in [(&small, [1024, 768]), (&large, [1600, 900])] {
            let [left, top, right, bottom] = rects["task_bar"];
            assert_eq!(left, width - right, "the bar is centred at {width}");
            assert_eq!(bottom, height);
            for name in ["chat", "info_box"] {
                // Just above the bar's height, wherever the bar sits.
                assert_eq!(rects[name][3], top, "{name} at {width}");
            }
            assert_eq!(rects["info_box"][0], rects["chat"][2]);
            assert_eq!(rects["hotkeys"][1], rects["hp_bar"][3]);
        }
        // The offsets from the left, bottom and top edges are those of 1024 x 768.
        for name in ["chat", "info_box"] {
            assert_eq!(small[name][0], large[name][0], "{name}");
            assert_eq!(768 - small[name][3], 900 - large[name][3], "{name}");
        }
        assert_eq!(small["hotkeys"][..2], large["hotkeys"][..2]);

        // A 1534 client keeps the 1534 anchors, which `main` also gave 1.298: everything after the bar at the left.
        let (windows, _) = converted_registry_of(ClientVersion::Ko1534, &files);
        assert_eq!(
            windows["task_bar"].place,
            at(AnchorEdge::BottomLeft, [0, 0], None)
        );
        assert_eq!(
            windows["chat"].place,
            at(AnchorEdge::TopLeft, [0, 0], Some("task_bar"))
        );
        assert_eq!(
            windows["info_box"].place,
            at(AnchorEdge::TopRight, [0, 0], Some("task_bar"))
        );
        assert_eq!(
            windows["hotkeys"].place,
            at(AnchorEdge::Top, [50, 0], Some("task_bar"))
        );
        assert_eq!(windows["hp_bar"].place, at(AnchorEdge::TopLeft, [0, 0], None));
        let before = placed(&windows, [1024, 768]);
        // At 1024 x 768 the bar and chat stay where they were, and the info box keeps its bottom; Q-1956 moves the info
        // box beside the chat window and the hot-key bar under the status block.
        for name in ["task_bar", "chat", "hp_bar"] {
            assert_eq!(small[name], before[name], "{name}");
        }
        assert_eq!(before["info_box"], [704, 568, 1024, 708]);
        assert_eq!(
            [small["info_box"][1], small["info_box"][3]],
            [before["info_box"][1], before["info_box"][3]]
        );
        assert_eq!(before["hotkeys"], [522, 368, 602, 708]);
    }

    // 51m §7.6 (Q-1952): the piece exchange window (column 145) is centred and not docked, so the pinned engine's
    // LAY-041 rule puts its 365 x 576 root at (329, 96) on 1024 x 768, at start and on a resolution change. The upgrade
    // windows (columns 59 and 142) stay docked top-right at y 10. Converted in process through the stock layout reader
    // and read back by the pinned registry reader.
    #[test]
    fn map_126_piece_exchange_is_centred_q_1952() {
        use cs_formats::layout::{
            WindowStyle,
            registry::{Anchor, AnchorEdge, Placement},
        };
        use cs_ui::placement::{UiScale, place_root};
        let (windows, _) = converted_registry(&[
            (145, "co_piecechange".into(), Some([0, 0, 365, 576])),
            (59, "co_itemupgrade".into(), Some([600, 0, 1024, 500])),
            (142, "co_ringupgrade".into(), Some([600, 0, 1024, 500])),
        ]);
        let exchange = &windows["item_exchange"];
        assert_eq!(exchange.place, Placement::Centre { offset: [0, 0] });
        assert_eq!(
            exchange.styles,
            [
                WindowStyle::HidesOthers,
                WindowStyle::HideOnMove,
                WindowStyle::IgnoresEscape
            ]
        );
        for (viewport, origin) in [([1024, 768], [329, 96]), ([1600, 900], [617, 162])] {
            let [x, y, ..] = place_root(
                &exchange.place,
                [0, 0, 365, 576],
                viewport,
                UiScale::default(),
                None,
                exchange.centre_halves,
            );
            assert_eq!([x, y], origin, "{viewport:?}");
        }
        for name in ["item_upgrade", "item_compound", "familiar_service"] {
            assert_eq!(
                windows[name].place,
                Placement::Anchor(Anchor {
                    edge: AnchorEdge::TopRight,
                    offset: [0, 10],
                    after: None,
                    to: None,
                }),
                "{name}"
            );
            assert_eq!(
                windows[name].styles,
                [
                    WindowStyle::DockRight,
                    WindowStyle::HidesOthers,
                    WindowStyle::HideOnMove
                ],
                "{name}"
            );
        }
    }

    // MAP-741 (Q-1571): the familiar frame is anchored top-right at y 10 and slides in from the right edge (51u §4.1);
    // the command window slides in from the left edge to x 0 at y 80 (51u §12), both at 51f §1.5's sliding-panel speed.
    #[test]
    fn map_741_familiar_and_command_window_slides() {
        use cs_formats::layout::registry::{Anchor, AnchorEdge, Placement, SlideEdge};
        let windows = registry(&[]);
        for (name, edge, offset, from) in [
            ("familiar", AnchorEdge::TopRight, [0, 10], SlideEdge::Right),
            (
                "companion_commands",
                AnchorEdge::TopLeft,
                [0, 80],
                SlideEdge::Left,
            ),
        ] {
            let window = &windows[name];
            assert_eq!(
                window.place,
                Placement::Anchor(Anchor {
                    edge,
                    offset,
                    after: None,
                    to: None,
                }),
                "{name}"
            );
            let slide = window.slide.unwrap();
            assert_eq!(slide.from, from, "{name}");
            assert_eq!(
                (slide.speed, slide.out_speed(), slide.min_step),
                (5000.0, 5000.0, 2.0),
                "{name}"
            );
        }
    }

    // TST-044 (Q-1565): MAP-541 row 167. The registry writer places `quest_reward` `centre_on_show`, read back by the
    // pinned registry reader; the viewer it used to sit beside keeps its file position.
    #[test]
    fn map_541_quest_reward_centres_on_show_q_1565() {
        use cs_formats::layout::registry::Placement;
        let windows = registry(&[]);
        let reward = &windows["quest_reward"];
        assert_eq!(reward.place, Placement::CentreOnShow { offset: [0, 0] });
        assert_eq!(windows["quest_viewer"].place, Placement::File);
        assert!(reward.styles.contains(&WindowStyle::IgnoresEscape));
    }

    // LAY-041 (Q-2205): the reset bill and the trade's count box centre by halves, read back by the pinned registry
    // reader (which refuses the key on a window that is not centred); the change and exit menus centre as before.
    #[test]
    fn lay_041_q_2205_the_reset_bill_and_count_box_centre_by_halves() {
        let windows = registry(&[]);
        assert!(windows["reset_bill"].centre_halves);
        assert!(windows["count_dialog"].centre_halves);
        assert!(!windows["npc_menu_change"].centre_halves);
        assert!(!windows["exit_menu"].centre_halves);
    }

    // TST-044 (Q-1095, Q-1150): MAP-541's party anchor and the talk window's one-time centring.
    #[test]
    fn map_541_party_anchor_and_talk_window_centre() {
        let (party, _, _) = placement("party");
        let party = party.unwrap();
        assert_eq!(party["anchor"]["edge"].as_str(), Some("top-right"));
        assert_eq!(party["anchor"]["offset"], Value::Array(vec![0.into(), 80.into()]));
        let (talk, _, _) = placement("npc_dialogue");
        assert_eq!(talk, Some(Value::String("centre".into())));
        let (menu, _, _) = placement("npc_dialogue_menu");
        assert_eq!(menu, Some(Value::String("centre_on_show".into())));
    }

    /// MAP-126 and MAP-198: one window per column with the layouts of both nation rows, or of the one row a fixed
    /// column takes (51g column 131 `splash` from the nation-1 row, 120 `world_entry` and 28 `loading` from the
    /// nation-2 row); a column naming a missing file gives a window without a layout and a reported reference;
    /// MAP-198's placements. A synthetic UI table and seed layouts through the stock readers and a run in process.
    #[test]
    fn map_126_198_window_layouts_by_nation_and_placement() {
        use cs_formats::layout::registry::{Placement, WindowLayout};

        const LAYOUT: &[u8] = include_bytes!("../../../../ko-formats/fuzz/seed_corpus/uif_read/controls.uif");
        let stems = [
            "ka_login",
            "el_login",
            "ka_logo",
            "el_logo",
            "ka_entry",
            "el_entry",
            "char_create",
        ];
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir_all(root.join("ui_us")).unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        for stem in stems {
            std::fs::write(root.join(format!("ui_us/{stem}.uif")), LAYOUT).unwrap();
        }
        std::fs::write(
            root.join(UI_TABLE),
            ui_table_by_nation(&[
                (119, ["UI_us\\ka_login.uif", "UI_us\\el_login.uif"]),
                (131, ["UI_us\\ka_logo.uif", "UI_us\\el_logo.uif"]),
                (120, ["UI_us\\ka_entry.uif", "UI_us\\el_entry.uif"]),
                (122, ["UI_us\\char_create.uif", "UI_us\\char_create.uif"]),
                (28, ["", "UI_us\\missing_loading.uif"]),
            ]),
        )
        .unwrap();
        let index = ClientIndex::build(root).unwrap();
        let mut formats = Registry::default();
        register(&mut formats).unwrap();
        let options = crate::report::RunOptions {
            all: true,
            only: BTreeSet::from([LayoutFormat::KIND.to_owned(), UiTableFormat::KIND.to_owned()]),
            ..Default::default()
        };
        let (package, report) = crate::pipeline::run(&index, &formats, None, options, None).unwrap();
        let windows = layout::registry::read(
            &package
                .asset(&layout::registry::ASSET_ID.parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let id = |stem: &str| {
            Target::Layout
                .asset_id(&format!("ui_us/{stem}.uif"))
                .unwrap()
                .to_string()
        };
        assert_eq!(
            windows["login"].layout,
            Some(WindowLayout::ByNation(BTreeMap::from([
                ("1".to_owned(), id("ka_login")),
                ("2".to_owned(), id("el_login")),
            ])))
        );
        assert_eq!(
            windows["splash"].layout,
            Some(WindowLayout::Shared(id("ka_logo")))
        );
        assert_eq!(
            windows["world_entry"].layout,
            Some(WindowLayout::Shared(id("el_entry")))
        );
        assert_eq!(windows["loading"].layout, None);
        assert!(
            report
                .missing_references
                .iter()
                .any(|missing| missing.reference == "UI_us\\missing_loading.uif")
        );
        assert_eq!(windows["splash"].place, Placement::Centre { offset: [0, 0] });
        assert_eq!(windows["login"].place, Placement::Centre { offset: [0, 0] });
        assert_eq!(windows["world_entry"].place, Placement::File);
        assert_eq!(windows["character_create"].place, Placement::FullViewport);
    }

    // MAP-700, MAP-781, MAP-831 (MAP-860's information window), MAP-871 and MAP-897: the registry rows of the help, command, notice, sub task bar and world map
    // windows, the stall and rental windows and the item extras windows, from a synthetic UI table through the
    // registry writer; the written registry passes the engine's reader.
    #[test]
    fn map_700_781_831_860_871_897_registry_rows() {
        let columns = [
            105, 77, 76, 23, 158, 147, 67, 68, 69, 181, 70, 71, 72, 144, 13, 112, 98, 154, 191, 195, 196,
            197, 221,
        ];
        let paths: Vec<_> = columns
            .iter()
            .map(|column| (*column, format!("UI_us\\synthetic_{column}_us.uif")))
            .collect();
        let paths: Vec<_> = paths
            .iter()
            .map(|(column, path)| (*column, path.as_str()))
            .collect();
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let context = ConversionContext {
            index: &index,
            parsed: &BTreeMap::new(),
            texture_uses: &BTreeMap::new(),
            options: &Default::default(),
            package: None,
            unresolved: None,
        };
        let (bytes, ..) = window_registry(&ui_table(&paths), &context).unwrap();
        cs_formats::layout::registry::read(&bytes).unwrap();
        let windows: Table = toml::from_slice(&bytes).unwrap();
        let value = |source: &str| -> Value {
            toml::from_str::<Table>(&format!("v = {source}")).unwrap()["v"].clone()
        };
        let right = "{ anchor = { edge = 'top-right', offset = [0, 10] } }";
        for (name, place, styles, slide) in [
            // MAP-700.
            (
                "help",
                Some("'centre_on_show'"),
                &["hides_others", "hide_on_move"][..],
                None,
            ),
            ("command_prompt", Some("'centre'"), &[], None),
            (
                "command_list",
                Some(right),
                &["dock_right"],
                Some("{ from = 'right', speed = 2500, min_step = 2 }"),
            ),
            (
                "notice",
                Some(right),
                &[],
                Some("{ from = 'right', speed = 5000, min_step = 2, speed_out = 2000 }"),
            ),
            (
                "task_bar_sub",
                Some("{ anchor = { edge = 'top-left', offset = [0, 2], after = 'task_bar' } }"),
                &["hide_on_move"],
                None,
            ),
            ("world_map", None, &["hides_others"], None),
            // MAP-781.
            (
                "stall_setup",
                Some("'centre'"),
                &["hides_others", "hide_on_move"],
                None,
            ),
            (
                "stall_buy",
                Some("'centre'"),
                &["hides_others", "hide_on_move"],
                None,
            ),
            ("stall_board", None, &["never_focus"], None),
            ("stall_board_wide", None, &["never_focus"], None),
            (
                "stall_price",
                Some("'centre_on_show'"),
                &["exclusive_mouse"],
                None,
            ),
            (
                "stall_count",
                Some("'centre_on_show'"),
                &["exclusive_mouse"],
                None,
            ),
            (
                "stall_confirm",
                Some("'centre_on_show'"),
                &["exclusive_mouse"],
                None,
            ),
            (
                "stall_advert",
                Some("'centre'"),
                &["hides_others", "hide_on_move"],
                None,
            ),
            (
                "npc_menu_rental",
                Some("'centre'"),
                &["hides_others", "hide_on_move"],
                None,
            ),
            // MAP-831.
            (
                "form_choice",
                Some(right),
                &[],
                Some("{ from = 'right', speed = 2000, min_step = 2 }"),
            ),
            (
                "showcase",
                Some("{ centre = { offset = [0, -200] } }"),
                &["never_focus"],
                None,
            ),
            (
                "preview",
                Some("'centre'"),
                &["hides_others", "hide_on_move"],
                None,
            ),
            // Q-2581: the seal also ignores Escape.
            (
                "char_seal",
                Some(right),
                &["hide_on_move", "ignores_escape"],
                None,
            ),
            (
                "char_seal_items",
                Some(right),
                &["hides_others", "hide_on_move"],
                None,
            ),
            (
                "char_seal_info",
                Some("{ anchor = { edge = 'top-left', offset = [0, 0] } }"),
                &[],
                None,
            ),
            ("fortune", Some("'centre'"), &["keep_on_hide_all"], None),
        ] {
            let window = windows[name].as_table().unwrap_or_else(|| panic!("{name}"));
            if let Some(place) = place {
                assert_eq!(window.get("place"), Some(&value(place)), "{name}");
            }
            let written: Vec<_> = window
                .get("styles")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|style| style.as_str().unwrap())
                .collect();
            assert_eq!(written, styles, "{name}");
            assert_eq!(window.get("slide"), slide.map(value).as_ref(), "{name}");
        }
        // MAP-871 (column 40: the nation-1 row only) and MAP-897 (with the cloak shop's columns).
        let paths: Vec<_> = [
            (40, "UI_us\\co_endmessage_ka_us.uif"),
            (46, "UI_us\\synthetic_46_us.uif"),
            (47, "UI_us\\synthetic_47_us.uif"),
            (48, "UI_us\\synthetic_48_us.uif"),
            (49, "UI_us\\synthetic_49_us.uif"),
            (93, "UI_us\\synthetic_93_us.uif"),
            (204, "UI_us\\synthetic_204_us.uif"),
        ]
        .into();
        let (bytes, ..) = window_registry(&ui_table(&paths), &context).unwrap();
        cs_formats::layout::registry::read(&bytes).unwrap();
        let more: Table = toml::from_slice(&bytes).unwrap();
        for (name, place, styles) in [
            // MAP-210 (Q-2281): both close when the player moves.
            ("sale_board", "'centre_on_show'", &["hide_on_move"][..]),
            ("sale_board_select", "'centre_on_show'", &["hide_on_move"]),
            ("sale_board_edit", "'centre_on_show'", &["exclusive_mouse"]),
            ("sale_board_memo", "'centre_on_show'", &[]),
            ("end_screen", "'centre'", &[]),
            ("cloak_shop", "{ centre_on_show = { offset = [-30, 0] } }", &[]),
            (
                "cloak_palette",
                "{ anchor = { edge = 'right', offset = [0, 0], after = 'cloak_shop' } }",
                &[],
            ),
        ] {
            let window = more[name].as_table().unwrap_or_else(|| panic!("{name}"));
            assert_eq!(window.get("place"), Some(&value(place)), "{name}");
            let written: Vec<_> = window
                .get("styles")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|style| style.as_str().unwrap())
                .collect();
            assert_eq!(written, styles, "{name}");
        }
        // The mall is a second registration of the shop (MAP-781).
        assert_eq!(windows["mall"], windows["shop"]);
    }

    // MAP-672: column 182 names a layout the stock tree lacks; when `co_check_us.uif` was converted, `report_check`
    // uses it and the substitution is reported; without it the window has no layout and nothing is substituted.
    #[test]
    fn map_672_report_check_uses_co_check_us() {
        let fallback = Target::Layout.asset_id("ui_us/co_check_us.uif").unwrap();
        let layout = "format = 1\ndesign_size = [1024, 768]\n\n[root]\nkind = \"window\"\nid = \"root\"\nrect = [0, 0, 100, 100]\n";
        let mut package = crate::writer::Package::default();
        package
            .add(vec![
                crate::asset::ValidatedAsset::new(crate::asset::Asset {
                    id: fallback.clone(),
                    kind: AssetKind::Layout,
                    role: Role::Client,
                    bytes: layout.as_bytes().to_vec(),
                })
                .unwrap(),
            ])
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let table = ui_table(&[(182, "ui_us\\co_check.uif")]);
        for (with_fallback, expected) in [(true, Some(fallback.to_string())), (false, None)] {
            let empty = crate::writer::Package::default();
            let context = ConversionContext {
                index: &index,
                parsed: &BTreeMap::new(),
                texture_uses: &BTreeMap::new(),
                options: &Default::default(),
                package: Some(if with_fallback { &package } else { &empty }),
                unresolved: None,
            };
            let (bytes, substituted, _) = window_registry(&table, &context).unwrap();
            let windows: Table = toml::from_slice(&bytes).unwrap();
            assert_eq!(substituted, with_fallback);
            assert_eq!(
                windows["report_check"].get("layout").and_then(Value::as_str),
                expected.as_deref()
            );
        }
    }
}
