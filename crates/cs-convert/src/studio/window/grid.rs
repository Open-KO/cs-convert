//! CONV-051 (Q-1852): the studio's tables. Every table and list of the window is a [`Grid`]: a header row and
//! scrolling rows from a [`RowSource`], as the tool shell's table, plus what the studio needs on top of it:
//!
//! - each column is resized by dragging the edge of its header, down to the width that keeps its title readable, with
//!   no maximum; a double-click on the edge fits the column to its widest visible cell;
//! - the table scrolls sideways when its columns are wider than the panel: with its own bar, the sideways wheel, or
//!   the wheel with Shift held;
//! - a cell too wide for its column is shortened in the middle with `…`, keeping its start and its file or folder
//!   name, and the cell under the pointer then shows its whole text ([`Tip`], drawn by the window above every pane);
//! - the widths are kept per table in the workspace ([`Widths`]); the window reads and writes them off its thread.
//!
//! Only the rows on screen are read from the source. Each text is measured once and its caret stops kept, so
//! shortening a cell costs no further measuring.

use std::collections::{BTreeMap, HashMap};

use cs_platform::window::CursorShape;
use cs_tool_shell::{
    Column, Rect, RowSource, SortOrder, Ui,
    paint::{Align, Painter},
    widgets::{Scroll, TableResponse},
};
use serde::{Deserialize, Serialize};

/// What a shortened text shows in place of its middle.
pub(crate) const ELLIPSIS: &str = "…";

/// How near a header edge, in logical pixels, a press grabs it.
const GRIP: f32 = 4.0;

/// Texts measured before the measure cache starts again.
const MEASURED_TEXTS: usize = 8192;

/// Logical pixels one wheel step moves the table sideways.
const SIDEWAYS_STEP: f32 = 48.0;

/// The whole text of a shortened cell under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tip {
    /// The pointer, in physical pixels.
    pub(crate) at: [f32; 2],
    pub(crate) text: String,
}

/// A column edge being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    column: usize,
    /// The pointer's x where the drag started, in physical pixels.
    from: f32,
    /// The column's width when the drag started, in logical pixels.
    width: f32,
}

/// One text's shaped width and caret stops (byte offset, x), in physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Measured {
    pub(crate) width: f32,
    stops: Vec<(usize, f32)>,
}

impl Measured {
    /// Caret stops from the shaper; without them, stops at every character in proportion to its place.
    pub(crate) fn new(text: &str, width: f32, carets: impl IntoIterator<Item = (usize, f32)>) -> Self {
        let mut stops: Vec<(usize, f32)> = carets
            .into_iter()
            .filter(|(offset, x)| text.is_char_boundary(*offset) && x.is_finite())
            .collect();
        stops.sort_by_key(|(offset, _)| *offset);
        stops.dedup_by_key(|(offset, _)| *offset);
        if stops.is_empty() {
            let count = text.chars().count().max(1) as f32;
            stops = text
                .char_indices()
                .map(|(offset, _)| offset)
                .chain([text.len()])
                .enumerate()
                .map(|(index, offset)| (offset, width * index as f32 / count))
                .collect();
        }
        Self { width, stops }
    }

    /// The x of the stop at `offset`, or of the nearest stop before it.
    fn x(&self, offset: usize) -> f32 {
        match self.stops.binary_search_by_key(&offset, |(at, _)| *at) {
            Ok(index) => self.stops[index].1,
            Err(0) => 0.0,
            Err(index) => self.stops[index - 1].1,
        }
    }
}

/// The start of a path's last file or folder name, at its separator; `None` without a separator before a name.
fn name_start(text: &str) -> Option<usize> {
    let trimmed = text.trim_end_matches(['/', '\\']);
    trimmed.rfind(['/', '\\']).filter(|&at| at > 0)
}

/// CONV-051 (Q-1852): `text` shortened in the middle to fit `room` physical pixels, keeping its start and its file or
/// folder name; when the name alone is too wide, its start and the end of its name. `None` when it fits as it is.
/// `measured` is the text's measure, `ellipsis` the width of [`ELLIPSIS`].
pub(crate) fn shorten_middle(text: &str, measured: &Measured, ellipsis: f32, room: f32) -> Option<String> {
    if measured.width <= room {
        return None;
    }
    let budget = room - ellipsis;
    if budget <= 0.0 {
        return Some(ELLIPSIS.to_owned());
    }
    let start_x = measured.x(0);
    let prefix = |offset: usize| measured.x(offset) - start_x;
    let suffix = |offset: usize| measured.width - prefix(offset);
    let stops = &measured.stops;
    // Keep the name whole, with as much of the start as fits.
    if let Some(name) = name_start(text)
        && suffix(name) <= budget
    {
        let kept = stops
            .iter()
            .map(|(offset, _)| *offset)
            .filter(|&offset| offset <= name && prefix(offset) + suffix(name) <= budget)
            .max()
            .unwrap_or(0);
        return Some(format!("{}{ELLIPSIS}{}", &text[..kept], &text[name..]));
    }
    // Otherwise as much of the start as half the room holds, and of the end as the rest holds.
    let front = stops
        .iter()
        .map(|(offset, _)| *offset)
        .filter(|&offset| prefix(offset) <= budget / 2.0)
        .max()
        .unwrap_or(0);
    let back = stops
        .iter()
        .map(|(offset, _)| *offset)
        .filter(|&offset| offset >= front && prefix(front) + suffix(offset) <= budget)
        .min()
        .unwrap_or(text.len());
    Some(format!("{}{ELLIPSIS}{}", &text[..front], &text[back..]))
}

/// A studio table: the tool shell's table with resizable columns, sideways scrolling and shortened cells.
pub(crate) struct Grid {
    /// The table's name among the workspace's kept widths.
    pub(crate) name: &'static str,
    /// The columns; widths in logical pixels.
    pub(crate) columns: Vec<Column>,
    /// The selected row, in the current sort order. Sorting clears it.
    pub(crate) selected: Option<usize>,
    /// The column and direction the rows are sorted by.
    pub(crate) sort: Option<(usize, SortOrder)>,
    pub(crate) scroll: Scroll,
    /// Physical pixels scrolled sideways from the left.
    pub(crate) sideways: f32,
    drag: Option<Drag>,
    /// Where the sideways bar was grabbed, in pixels from the thumb's left.
    bar_grab: Option<f32>,
    /// The operator changed a width since the window last took the widths.
    resized: bool,
    /// The operator changed a width since the window opened: widths read from the workspace later no longer apply.
    touched: bool,
    /// The whole text of the shortened cell under the pointer this frame.
    pub(crate) tip: Option<Tip>,
    /// Where the header was drawn last, in physical pixels.
    pub(crate) header: Rect,
    measures: HashMap<String, Measured>,
    /// The scale the measures and minimum widths were taken at.
    measured_at: f32,
    /// Each column's smallest width, in logical pixels: its title, readable.
    minimums: Vec<f32>,
}

impl Grid {
    pub(crate) fn new(name: &'static str, columns: Vec<Column>) -> Self {
        Self {
            name,
            columns,
            selected: None,
            sort: None,
            scroll: Scroll::default(),
            sideways: 0.0,
            drag: None,
            bar_grab: None,
            resized: false,
            touched: false,
            tip: None,
            header: Rect::default(),
            measures: HashMap::new(),
            measured_at: 0.0,
            minimums: Vec::new(),
        }
    }

    /// The widths by column title, in whole logical pixels.
    pub(crate) fn widths(&self) -> BTreeMap<String, f32> {
        self.columns
            .iter()
            .map(|column| (column.title.clone(), column.width.round()))
            .collect()
    }

    /// Takes widths kept in the workspace, by column title, unless the operator already resized a column since the
    /// window opened. Widths that are not positive numbers are left out.
    pub(crate) fn restore(&mut self, widths: &BTreeMap<String, f32>) {
        if self.touched {
            return;
        }
        for column in &mut self.columns {
            if let Some(&width) = widths.get(&column.title)
                && width.is_finite()
                && width > 0.0
            {
                column.width = width;
            }
        }
    }

    /// Whether the operator changed a width since the last call.
    pub(crate) fn take_resized(&mut self) -> bool {
        std::mem::take(&mut self.resized)
    }

    fn measure(&mut self, painter: &mut Painter<'_>, text: &str) -> &Measured {
        if !self.measures.contains_key(text) {
            if self.measures.len() >= MEASURED_TEXTS {
                self.measures.clear();
            }
            let measurement = painter.measure(text);
            let measured = Measured::new(
                text,
                measurement.width,
                measurement
                    .carets
                    .iter()
                    .map(|caret| (caret.byte_offset, caret.x)),
            );
            self.measures.insert(text.to_owned(), measured);
        }
        &self.measures[text]
    }

    /// The column whose right edge is within the grip of `x`, the nearest.
    fn edge_at(&self, widths: &[f32], left: f32, x: f32, grip: f32) -> Option<usize> {
        let mut right = left;
        let mut nearest: Option<(usize, f32)> = None;
        for (column, width) in widths.iter().enumerate() {
            right += width;
            let distance = (x - right).abs();
            if distance <= grip && nearest.is_none_or(|(_, best)| distance < best) {
                nearest = Some((column, distance));
            }
        }
        nearest.map(|(column, _)| column)
    }

    /// Fits a column to its widest cell among the rows on screen, and its title.
    fn fit(
        &mut self,
        ui: &mut Ui<'_>,
        column: usize,
        rows: std::ops::Range<usize>,
        source: &mut dyn RowSource,
    ) {
        let padding = ui.px(ui.theme().metrics.padding);
        let scale = ui.scale();
        let mut widest: f32 = 0.0;
        for row in rows {
            let text = source.cell(row, column);
            widest = widest.max(self.measure(ui.painter(), &text).width);
        }
        let width = ((widest + 2.0 * padding) / scale)
            .ceil()
            .max(self.minimums[column]);
        if self.columns[column].width != width {
            self.columns[column].width = width;
            self.resized = true;
            self.touched = true;
        }
    }

    /// Widens `column` to its widest cell among all the rows, never narrowing it, until the operator resizes a column
    /// (then their widths stand). The table scrolls sideways when its columns outgrow the panel, as for any width.
    pub(crate) fn grow_to_fit(&mut self, ui: &mut Ui<'_>, column: usize, source: &mut dyn RowSource) {
        if self.touched || column >= self.columns.len() {
            return;
        }
        let padding = ui.px(ui.theme().metrics.padding);
        let scale = ui.scale();
        let mut widest: f32 = 0.0;
        for row in 0..source.row_count() {
            let text = source.cell(row, column);
            widest = widest.max(self.measure(ui.painter(), &text).width);
        }
        let width = ((widest + 2.0 * padding) / scale).ceil();
        if width > self.columns[column].width {
            self.columns[column].width = width;
        }
    }

    /// Draws the table. A header click sorts (again reverses); a press on a header edge drags it, a double-click on
    /// it fits the column; a row click selects, a double click activates; the wheel and the bars scroll.
    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, rect: Rect, source: &mut dyn RowSource) -> TableResponse {
        let theme = ui.theme().clone();
        let colours = theme.colours;
        let scale = ui.scale();
        let row = ui.px(theme.metrics.row_height);
        let padding = ui.px(theme.metrics.padding);
        let bar = ui.px(theme.metrics.scrollbar);
        self.tip = None;

        // The smallest widths: each title readable, with room for the sort arrow where the column sorts.
        if self.measured_at != scale || self.minimums.len() != self.columns.len() {
            self.measures.clear();
            self.measured_at = scale;
            let titles: Vec<(String, bool)> = self
                .columns
                .iter()
                .map(|column| (column.title.clone(), column.sortable))
                .collect();
            self.minimums = titles
                .iter()
                .map(|(title, sortable)| {
                    let arrow = if *sortable { (row / 4.0).round() * 2.0 } else { 0.0 };
                    let title = self.measure(ui.painter(), title).width;
                    ((title + arrow + 2.0 * padding) / scale).ceil()
                })
                .collect();
        }
        for (column, minimum) in self.columns.iter_mut().zip(&self.minimums) {
            if !column.width.is_finite() || column.width < *minimum {
                column.width = *minimum;
            }
        }

        let (header, body) = rect.split_top(row);
        let (body, track) = body.split_right(bar);
        let mut widths: Vec<f32> = self.columns.iter().map(|column| ui.px(column.width)).collect();
        let content: f32 = widths.iter().sum();
        let (area, sideways_track) = if content > body.w {
            let (area, track) = body.split_bottom(bar);
            (area, Some(track))
        } else {
            (body, None)
        };
        let header = Rect::new(header.x, header.y, area.w, header.h);
        self.header = header;
        let rows = source.row_count();
        let input = ui.input().clone();
        let pointer = ui.pointer();

        // Sideways: the sideways wheel, or the wheel with Shift, over the table.
        if (input.wheel[0] != 0.0 || input.modifiers.shift && input.wheel[1] != 0.0) && ui.hovered(rect) {
            let [x, y] = ui.take_wheel(rect);
            let steps = if x != 0.0 { x } else { y };
            self.sideways -= steps * ui.px(SIDEWAYS_STEP);
        }
        let max_sideways = (content - area.w).max(0.0);
        if let Some(track) = sideways_track {
            let thumb_w = (track.w * area.w / content).max(ui.px(16.0)).min(track.w);
            let travel = track.w - thumb_w;
            let thumb_x = track.x + travel * self.sideways.clamp(0.0, max_sideways) / max_sideways;
            if input.left.press && ui.hovered(track) {
                let x = pointer.map_or(0.0, |[x, _]| x);
                self.bar_grab = Some(if (thumb_x..thumb_x + thumb_w).contains(&x) {
                    x - thumb_x
                } else {
                    thumb_w / 2.0
                });
            }
            if !input.left.held {
                self.bar_grab = None;
            }
            if let (Some(grab), Some([x, _])) = (self.bar_grab, pointer)
                && travel > 0.0
            {
                self.sideways = (x - grab - track.x) / travel * max_sideways;
            }
        } else {
            self.bar_grab = None;
        }
        self.sideways = if self.sideways.is_finite() {
            self.sideways.clamp(0.0, max_sideways)
        } else {
            0.0
        };
        self.scroll.show(ui, area, track, rows as f32 * row, row);
        let first = (self.scroll.offset / row).floor().max(0.0) as usize;
        let end = (((self.scroll.offset + area.h) / row).ceil().max(0.0) as usize).min(rows);
        let left = area.x - self.sideways;
        let mut response = TableResponse::default();

        // Header edges: drag to resize, double-click to fit.
        let grip = ui.px(GRIP);
        if let Some(drag) = self.drag {
            if input.left.held {
                if let Some([x, _]) = pointer {
                    let width = (drag.width + (x - drag.from) / scale).max(self.minimums[drag.column]);
                    self.columns[drag.column].width = width;
                    widths[drag.column] = ui.px(width);
                }
                ui.set_cursor(CursorShape::ResizeHorizontal);
            } else {
                self.drag = None;
                if self.columns[drag.column].width != drag.width {
                    self.resized = true;
                    self.touched = true;
                }
            }
        } else if ui.hovered(header)
            && let Some([x, _]) = pointer
        {
            match self.edge_at(&widths, left, x, grip) {
                Some(column) => {
                    ui.set_cursor(CursorShape::ResizeHorizontal);
                    if input.left.double {
                        self.fit(ui, column, first..end, source);
                        widths[column] = ui.px(self.columns[column].width);
                    } else if input.left.press {
                        self.drag = Some(Drag {
                            column,
                            from: x,
                            width: self.columns[column].width,
                        });
                    }
                }
                None if input.left.press => {
                    if let Some(column) = column_at(&widths, x - left)
                        && self.columns[column].sortable
                    {
                        let order = match self.sort {
                            Some((sorted, SortOrder::Ascending)) if sorted == column => SortOrder::Descending,
                            _ => SortOrder::Ascending,
                        };
                        if source.sort(column, order) {
                            self.sort = Some((column, order));
                            self.selected = None;
                            response.sorted = Some((column, order));
                        }
                    }
                }
                None => {}
            }
        }

        // Rows: select on press.
        if input.left.press
            && self.drag.is_none()
            && ui.hovered(area)
            && let Some([_, y]) = pointer
        {
            let index = ((y - area.y + self.scroll.offset) / row).floor();
            if index >= 0.0 && (index as usize) < rows {
                let index = index as usize;
                if self.selected != Some(index) {
                    self.selected = Some(index);
                    response.selected = Some(index);
                }
                if input.left.double {
                    response.activated = Some(index);
                }
            }
        }

        // The header.
        let painter = ui.painter();
        painter.fill(Rect::new(rect.x, header.y, rect.w, header.h), colours.header);
        painter.push_clip(header);
        let mut x = left;
        for (index, (column, width)) in self.columns.iter().zip(&widths).enumerate() {
            let cell = Rect::new(x, header.y, *width, header.h);
            x += width;
            if cell.right() < header.x || cell.x > header.right() {
                continue;
            }
            let mut text = Rect::new(cell.x + padding, cell.y, cell.w - 2.0 * padding, cell.h);
            if let Some((sorted, order)) = self.sort
                && sorted == index
            {
                let size = (row / 4.0).round();
                let (rest, arrow) = text.split_right(size * 2.0);
                text = rest;
                let mid_x = arrow.x + size;
                let mid_y = arrow.y + arrow.h / 2.0;
                let points = match order {
                    SortOrder::Ascending => [
                        [mid_x - size, mid_y + size / 2.0],
                        [mid_x + size, mid_y + size / 2.0],
                        [mid_x, mid_y - size / 2.0],
                    ],
                    SortOrder::Descending => [
                        [mid_x - size, mid_y - size / 2.0],
                        [mid_x + size, mid_y - size / 2.0],
                        [mid_x, mid_y + size / 2.0],
                    ],
                };
                painter.triangle(points, colours.text);
            }
            painter.text(text, &column.title, colours.text, Align::Left);
            let edge = if self.drag.is_some_and(|drag| drag.column == index) {
                colours.accent
            } else {
                colours.border
            };
            painter.fill(Rect::new(cell.right() - 1.0, cell.y, 1.0, cell.h), edge);
        }
        painter.pop_clip();

        // The rows on screen, and of them only the cells in view.
        painter.fill(area, colours.panel);
        painter.push_clip(area);
        let ellipsis = self.measure(ui.painter(), ELLIPSIS).width;
        let hovered = pointer.filter(|_| self.drag.is_none() && ui.hovered(area));
        for index in first..end {
            let y = area.y + index as f32 * row - self.scroll.offset;
            let line = Rect::new(area.x, y, area.w, row);
            let painter = ui.painter();
            if self.selected == Some(index) {
                painter.fill(line, colours.selection);
            } else if index % 2 == 1 {
                painter.fill(line, colours.panel_alt);
            }
            let mut x = left;
            for (column, width) in widths.iter().enumerate() {
                let cell = Rect::new(x, y, *width, row);
                x += width;
                if cell.right() <= area.x {
                    continue;
                }
                if cell.x >= area.right() {
                    break;
                }
                let inner = Rect::new(cell.x + padding, y, width - 2.0 * padding, row);
                let text = source.cell(index, column);
                let measured = self.measure(ui.painter(), &text);
                let shortened = shorten_middle(&text, measured, ellipsis, inner.w);
                ui.painter().text(
                    inner,
                    shortened.as_deref().unwrap_or(&text),
                    colours.text,
                    Align::Left,
                );
                if shortened.is_some()
                    && let Some(at) = hovered
                    && cell.contains(at)
                {
                    self.tip = Some(Tip { at, text });
                }
            }
        }
        let painter = ui.painter();
        painter.pop_clip();

        // The sideways bar.
        if let Some(track) = sideways_track {
            let thumb_w = (track.w * area.w / content).max(ui.px(16.0)).min(track.w);
            let travel = track.w - thumb_w;
            let thumb_x = track.x + travel * self.sideways / max_sideways.max(1.0);
            let thumb = if self.bar_grab.is_some() {
                colours.accent
            } else {
                colours.control_hover
            };
            let painter = ui.painter();
            painter.fill(track, colours.track);
            painter.fill(Rect::new(thumb_x, track.y, thumb_w, track.h), thumb);
        }
        response
    }
}

fn column_at(widths: &[f32], x: f32) -> Option<usize> {
    let mut left = 0.0;
    for (index, width) in widths.iter().enumerate() {
        if x >= left && x < left + width {
            return Some(index);
        }
        left += width;
    }
    None
}

/// Draws a cell's whole text in a box beside the pointer, inside the window.
pub(crate) fn draw_tip(ui: &mut Ui<'_>, tip: &Tip) {
    let colours = ui.theme().colours;
    let padding = ui.px(ui.theme().metrics.padding);
    let row = ui.px(ui.theme().metrics.row_height);
    let bounds = ui.bounds();
    let width = ui.painter().measure(&tip.text).width + 2.0 * padding;
    let [x, y] = tip.at;
    let x = (x + ui.px(12.0)).min(bounds.right() - width).max(bounds.x);
    let y = if y + ui.px(18.0) + row <= bounds.bottom() {
        y + ui.px(18.0)
    } else {
        (y - ui.px(4.0) - row).max(bounds.y)
    };
    let rect = Rect::new(x, y, width.min(bounds.w), row);
    let painter = ui.painter();
    painter.fill(rect, colours.header);
    painter.outline(rect, 1.0, colours.border);
    painter.text(
        Rect::new(rect.x + padding, rect.y, rect.w - 2.0 * padding, rect.h),
        &tip.text,
        colours.text,
        Align::Left,
    );
}

/// Lines of text as one-column rows.
pub(crate) struct Lines<'a>(pub(crate) &'a [String]);

impl RowSource for Lines<'_> {
    fn row_count(&self) -> usize {
        self.0.len()
    }

    fn cell(&mut self, row: usize, _column: usize) -> String {
        self.0.get(row).cloned().unwrap_or_default()
    }
}

/// A list of text lines shown as a one-column [`Grid`].
pub(crate) struct LineList {
    pub(crate) items: Vec<String>,
    pub(crate) grid: Grid,
    /// The column widens to its longest line ([`Grid::grow_to_fit`]).
    fit: bool,
}

impl LineList {
    pub(crate) fn new(name: &'static str, title: &str, width: f32, items: Vec<String>) -> Self {
        Self {
            items,
            grid: Grid::new(name, super::columns(&[(title, width)])),
            fit: false,
        }
    }

    /// The list with its column widened to its longest line until the operator resizes it, for a short list whose
    /// lines should show whole.
    pub(crate) fn fitting(mut self) -> Self {
        self.fit = true;
        self
    }

    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, rect: Rect) -> TableResponse {
        if self.fit {
            self.grid.grow_to_fit(ui, 0, &mut Lines(&self.items));
        }
        self.grid.show(ui, rect, &mut Lines(&self.items))
    }
}

/// CONV-051 (Q-1852): the column widths of every table, by table name and column title, in logical pixels, kept in
/// the workspace's `columns.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Widths {
    format: u32,
    #[serde(default)]
    tables: BTreeMap<String, BTreeMap<String, f32>>,
}

impl Widths {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let widths: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        if widths.format != 1 {
            return Err(format!("unsupported format {}", widths.format));
        }
        Ok(widths)
    }

    pub(crate) fn to_toml(&self) -> String {
        let file = Self {
            format: 1,
            tables: self.tables.clone(),
        };
        toml::to_string(&file).unwrap_or_default()
    }

    pub(crate) fn table(&self, name: &str) -> Option<&BTreeMap<String, f32>> {
        self.tables.get(name)
    }

    pub(crate) fn set(&mut self, name: &str, widths: BTreeMap<String, f32>) {
        self.tables.insert(name.to_owned(), widths);
    }

    /// Takes the tables of `other` that this one does not have.
    pub(crate) fn fill_from(&mut self, other: Self) {
        for (name, widths) in other.tables {
            self.tables.entry(name).or_insert(widths);
        }
    }

    /// Reads the widths kept at `path`; a missing file is no widths. Runs off the window's thread.
    pub(crate) fn read(path: &std::path::Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Writes `text` to `path` through a temporary file beside it. Runs off the window's thread.
    pub(crate) fn write(path: &std::path::Path, text: &str) -> Result<(), String> {
        let temporary = path.with_extension("toml.new");
        std::fs::write(&temporary, text)
            .and_then(|()| std::fs::rename(&temporary, path))
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use cs_tool_shell::{Context, HeadlessPlatform, Theme, Ui, VecRows};
    use cs_ui::{
        draw::UiDrawList,
        input::{CursorPosition, MouseButtonState, UiInput},
    };

    use super::*;
    use crate::studio::window::columns;

    struct Harness {
        context: Context,
        platform: HeadlessPlatform,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                context: Context::new(Theme::neutral()).unwrap(),
                platform: HeadlessPlatform::default(),
            }
        }

        fn frame<R>(&mut self, input: UiInput, run: impl FnOnce(&mut Ui<'_>) -> R) -> R {
            let mut list = UiDrawList::default();
            self.context
                .frame(&mut list, &input, [800.0, 600.0], 1.0, &mut self.platform, run)
                .value
        }
    }

    fn at(x: f32, y: f32) -> UiInput {
        UiInput {
            cursor: Some(CursorPosition {
                x: f64::from(x),
                y: f64::from(y),
            }),
            ..UiInput::default()
        }
    }

    fn button(x: f32, y: f32, left: MouseButtonState) -> UiInput {
        UiInput { left, ..at(x, y) }
    }

    fn press(x: f32, y: f32) -> UiInput {
        button(
            x,
            y,
            MouseButtonState {
                press: true,
                held: true,
                ..MouseButtonState::default()
            },
        )
    }

    fn held(x: f32, y: f32) -> UiInput {
        button(
            x,
            y,
            MouseButtonState {
                held: true,
                ..MouseButtonState::default()
            },
        )
    }

    fn release(x: f32, y: f32) -> UiInput {
        button(
            x,
            y,
            MouseButtonState {
                release: true,
                ..MouseButtonState::default()
            },
        )
    }

    fn double(x: f32, y: f32) -> UiInput {
        button(
            x,
            y,
            MouseButtonState {
                press: true,
                held: true,
                double: true,
                ..MouseButtonState::default()
            },
        )
    }

    /// A measure of ten pixels per character.
    fn even(text: &str) -> Measured {
        Measured::new(text, 10.0 * text.chars().count() as f32, std::iter::empty())
    }

    /// CONV-051 (Q-1852): a path too wide for its column keeps its start and its file name, with `…` in the middle; a
    /// name too wide on its own keeps its start and its end; a text that fits is left as it is.
    #[test]
    fn conv_051_middle_shortening_keeps_the_file_name() {
        let path = "/games/operator/clients/1534/data/texts_us.tbl";
        let shortened = shorten_middle(path, &even(path), 10.0, 300.0).unwrap();
        assert!(shortened.ends_with("/texts_us.tbl"), "{shortened}");
        assert!(shortened.starts_with("/games/op"), "{shortened}");
        assert_eq!(shortened.matches(ELLIPSIS).count(), 1);
        assert!(even(&shortened).width <= 300.0, "{shortened}");
        // As much of the start as fits: 30 characters of room, 1 for the ellipsis and 13 for the name.
        assert_eq!(shortened, "/games/operator/…/texts_us.tbl");
        // Windows paths and folder names, with a trailing separator, keep their last name.
        let folder = r"C:\Games\Knight\Client 1534\";
        let shortened = shorten_middle(folder, &even(folder), 10.0, 160.0).unwrap();
        assert!(shortened.ends_with(r"\Client 1534\"), "{shortened}");
        // A text that fits is not shortened.
        assert_eq!(shorten_middle(path, &even(path), 10.0, 1000.0), None);
        // A name wider than the column on its own: its start and its end.
        let name = "a_very_long_file_name_without_any_folder.tbl";
        let shortened = shorten_middle(name, &even(name), 10.0, 110.0).unwrap();
        assert_eq!(shortened, "a_ver…r.tbl");
        // No room at all: the ellipsis alone.
        assert_eq!(
            shorten_middle(name, &even(name), 10.0, 5.0).as_deref(),
            Some(ELLIPSIS)
        );

        // With the built-in font's own measures, the shortened text fits and keeps the name.
        let mut harness = Harness::new();
        harness.frame(UiInput::default(), |ui| {
            let painter = ui.painter();
            let full = painter.measure(path);
            let measured = Measured::new(
                path,
                full.width,
                full.carets.iter().map(|caret| (caret.byte_offset, caret.x)),
            );
            let ellipsis = painter.measure(ELLIPSIS).width;
            let room = (full.width / 2.0).round();
            let shortened = shorten_middle(path, &measured, ellipsis, room).unwrap();
            assert!(shortened.ends_with("/texts_us.tbl"), "{shortened}");
            assert!(shortened.starts_with("/games"), "{shortened}");
            assert!(painter.measure(&shortened).width <= room + 1.0, "{shortened}");
        });
    }

    /// CONV-051 (Q-1852): a header edge drags to resize, down to the title's width and with no maximum; a
    /// double-click on it fits the column to its widest visible cell; a shortened cell shows its whole text under
    /// the pointer; wider columns than the table scroll sideways, and a click on a title still sorts.
    #[test]
    fn conv_051_columns_resize_fit_and_scroll_sideways() {
        let mut harness = Harness::new();
        let long = "/clients/1534/a/rather/long/folder/name/inside/the/client/data/texts_us.tbl".to_owned();
        let mut rows = VecRows::new(vec![
            vec!["b".into(), long.clone()],
            vec!["a".into(), "short.tbl".into()],
        ]);
        let mut grid = Grid::new("test", columns(&[("Name", 100.0), ("Path", 150.0)]));
        grid.columns[0].sortable = true;
        let rect = Rect::new(10.0, 10.0, 400.0, 200.0);
        harness.frame(at(0.0, 0.0), |ui| grid.show(ui, rect, &mut rows));
        let header = grid.header;
        assert_eq!(header.y, 10.0);
        let edge = header.x + 100.0;
        let y = header.y + header.h / 2.0;

        // Drag the first edge 60 pixels right: wider, with no maximum.
        harness.frame(press(edge, y), |ui| grid.show(ui, rect, &mut rows));
        harness.frame(held(edge + 60.0, y), |ui| grid.show(ui, rect, &mut rows));
        assert_eq!(grid.columns[0].width, 160.0);
        assert!(!grid.take_resized(), "resized only once the drag ends");
        harness.frame(release(edge + 60.0, y), |ui| grid.show(ui, rect, &mut rows));
        assert!(grid.take_resized());
        assert_eq!(grid.widths()["Name"], 160.0);
        // Dragging left stops at the title's width, which stays readable.
        harness.frame(press(header.x + 160.0, y), |ui| grid.show(ui, rect, &mut rows));
        harness.frame(held(header.x - 200.0, y), |ui| grid.show(ui, rect, &mut rows));
        harness.frame(release(header.x - 200.0, y), |ui| grid.show(ui, rect, &mut rows));
        let minimum = grid.columns[0].width;
        let title = harness.frame(at(0.0, 0.0), |ui| ui.painter().measure("Name").width);
        assert!(minimum > title && minimum < 100.0, "{minimum} {title}");
        assert!(grid.take_resized());

        // The long path is shortened; hovering it shows its whole text.
        let path_cell = [header.x + minimum + 20.0, header.bottom() + 5.0];
        harness.frame(at(path_cell[0], path_cell[1]), |ui| {
            grid.show(ui, rect, &mut rows)
        });
        assert_eq!(
            grid.tip.as_ref().map(|tip| tip.text.as_str()),
            Some(long.as_str())
        );
        // The short one is not.
        harness.frame(at(path_cell[0], path_cell[1] + header.h), |ui| {
            grid.show(ui, rect, &mut rows)
        });
        assert_eq!(grid.tip, None);

        // A double-click on the path column's edge fits it to its widest visible cell: wider than the table, so the
        // table scrolls sideways.
        let edge = header.x + minimum + 150.0;
        harness.frame(double(edge, y), |ui| grid.show(ui, rect, &mut rows));
        let fitted = grid.columns[1].width;
        let widest = harness.frame(at(0.0, 0.0), |ui| ui.painter().measure(&long).width);
        assert!(fitted >= widest && fitted < widest + 20.0, "{fitted} {widest}");
        assert!(grid.take_resized());
        harness.frame(release(edge, y), |ui| grid.show(ui, rect, &mut rows));
        harness.frame(at(path_cell[0], path_cell[1]), |ui| {
            grid.show(ui, rect, &mut rows)
        });
        assert_eq!(grid.tip, None, "the fitted cell is whole");
        let mut wheel = at(200.0, 100.0);
        wheel.wheel = [0.0, -2.0];
        wheel.modifiers.shift = true;
        harness.frame(wheel, |ui| grid.show(ui, rect, &mut rows));
        assert!(grid.sideways > 0.0);
        assert_eq!(
            grid.scroll.offset, 0.0,
            "the wheel with Shift moves sideways only"
        );
        let mut wheel = at(200.0, 100.0);
        wheel.wheel = [-1000.0, 0.0];
        harness.frame(wheel, |ui| grid.show(ui, rect, &mut rows));
        let visible = rect.w - 10.0;
        let content = minimum + fitted;
        assert!(
            (grid.sideways - (content - visible)).abs() < 2.0,
            "{} {content}",
            grid.sideways
        );
        // Scrolled, the header moves with the rows: the first title is out of view, so a press there sorts nothing.
        harness.frame(press(header.x + 5.0, y), |ui| grid.show(ui, rect, &mut rows));
        assert_eq!(grid.sort, None);
        grid.sideways = 0.0;
        harness.frame(press(header.x + 5.0, y), |ui| grid.show(ui, rect, &mut rows));
        assert_eq!(grid.sort, Some((0, SortOrder::Ascending)));
        assert_eq!(rows.cell(0, 0), "a");
    }

    /// CONV-051: the kept widths round-trip through their file by table and title; a table the operator already
    /// resized keeps its own widths.
    #[test]
    fn conv_051_widths_round_trip_by_table_and_title() {
        let mut widths = Widths::default();
        widths.set(
            "index",
            [("CS ID".to_owned(), 300.0), ("Name".to_owned(), 90.0)].into(),
        );
        let text = widths.to_toml();
        let read = Widths::parse(&text).unwrap();
        assert_eq!(read.table("index"), widths.table("index"));
        assert!(Widths::parse("format = 2").is_err());

        let mut grid = Grid::new(
            "index",
            columns(&[("Name", 260.0), ("Kind", 110.0), ("CS ID", 220.0)]),
        );
        grid.restore(read.table("index").unwrap());
        assert_eq!(
            grid.columns.iter().map(|column| column.width).collect::<Vec<_>>(),
            [90.0, 110.0, 300.0]
        );
        grid.restore(&[("Kind".to_owned(), f32::NAN), ("Name".to_owned(), -1.0)].into());
        assert_eq!(grid.columns[0].width, 90.0);
        grid.touched = true;
        grid.restore(&[("Name".to_owned(), 50.0)].into());
        assert_eq!(grid.columns[0].width, 90.0);
    }
}
