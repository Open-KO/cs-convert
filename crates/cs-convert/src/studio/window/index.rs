//! CONV-053: the index tab. A virtual table over the catalogue of every scanned source, filtered by kind, source and
//! status, and searched by name, path or CS ID. Selecting an entry and choosing Preview converts what it needs
//! (CONV-056).

use cs_tool_shell::{Button, Column, Rect, RowSource, SortOrder, TextField, Ui};

use super::{Action, Rows, cells, grid::Grid, label, right_cells, size};
use crate::studio::{EntryKind, Filter, Index, StatusKind, Studio};

const COLUMNS: usize = 6;

/// The filtered entries: their positions in the catalogue and their cells, in the table's order.
#[derive(Default)]
pub(crate) struct IndexRows {
    pub(crate) positions: Vec<usize>,
    cells: Vec<[String; COLUMNS]>,
}

impl IndexRows {
    fn build(index: &Index, filter: &Filter) -> Self {
        let mut rows = Self::default();
        for position in index.positions(filter) {
            let entry = &index.entries()[position];
            let sources: Vec<&str> = entry
                .locations
                .iter()
                .map(|location| location.source.as_str())
                .collect();
            rows.positions.push(position);
            rows.cells.push([
                entry.name.clone(),
                entry.kind.as_str().to_owned(),
                entry.status.to_string(),
                entry.cs_id.clone().unwrap_or_default(),
                size(entry.size),
                sources.join(", "),
            ]);
        }
        rows
    }
}

/// T-CONV-11: a catalogue made ready for the index tab off the window's thread: the kinds it holds, and its rows for
/// the filter and sort the tab had when it was asked for.
pub(crate) struct Prepared {
    pub(crate) index: Index,
    kinds: Vec<EntryKind>,
    filter: Filter,
    sort: Option<(usize, SortOrder)>,
    rows: IndexRows,
}

impl Prepared {
    /// Prepares `index` for `query`, the tab's filter and sort ([`IndexTab::query`]).
    pub(crate) fn new(index: Index, (filter, sort): (Filter, Option<(usize, SortOrder)>)) -> Self {
        let mut kinds: Vec<EntryKind> = index.entries().iter().map(|entry| entry.kind).collect();
        kinds.sort();
        kinds.dedup();
        let mut rows = IndexRows::build(&index, &filter);
        if let Some((column, order)) = sort {
            rows.sort(column, order);
        }
        Self {
            index,
            kinds,
            filter,
            sort,
            rows,
        }
    }
}

impl RowSource for IndexRows {
    fn row_count(&self) -> usize {
        self.cells.len()
    }

    fn cell(&mut self, row: usize, column: usize) -> String {
        self.cells
            .get(row)
            .and_then(|cells| cells.get(column))
            .cloned()
            .unwrap_or_default()
    }

    fn sort(&mut self, column: usize, order: SortOrder) -> bool {
        if column >= COLUMNS {
            return false;
        }
        let mut rows: Vec<(usize, [String; COLUMNS])> =
            self.positions.drain(..).zip(self.cells.drain(..)).collect();
        // Sizes sort by bytes: the cell's text would put 2.0 KB after 10 B.
        rows.sort_by(|(a, cells_a), (b, cells_b)| {
            let ordering = if column == 4 {
                a.cmp(b)
            } else {
                cells_a[column]
                    .to_lowercase()
                    .cmp(&cells_b[column].to_lowercase())
            };
            match order {
                SortOrder::Ascending => ordering,
                SortOrder::Descending => ordering.reverse(),
            }
        });
        (self.positions, self.cells) = rows.into_iter().unzip();
        true
    }
}

/// A filter button: each click moves to the next value, after the last back to "all".
struct Cycle<T> {
    title: &'static str,
    values: Vec<(T, String)>,
    chosen: Option<usize>,
    button: Button,
}

impl<T: Clone> Cycle<T> {
    fn new(title: &'static str) -> Self {
        Self {
            title,
            values: Vec::new(),
            chosen: None,
            button: Button::new(format!("{title}: all")),
        }
    }

    fn set_values(&mut self, values: Vec<(T, String)>) {
        let chosen = self
            .chosen
            .and_then(|chosen| self.values.get(chosen))
            .map(|(_, name)| name.clone());
        self.values = values;
        self.chosen = chosen.and_then(|name| self.values.iter().position(|(_, value)| *value == name));
        self.relabel();
    }

    fn relabel(&mut self) {
        let value = self
            .chosen
            .and_then(|chosen| self.values.get(chosen))
            .map_or("all", |(_, name)| name.as_str());
        self.button.label = format!("{}: {value}", self.title);
    }

    fn value(&self) -> Option<T> {
        self.chosen
            .and_then(|chosen| self.values.get(chosen))
            .map(|(value, _)| value.clone())
    }

    /// Draws the button; true when the value changed.
    fn show(&mut self, ui: &mut Ui<'_>, rect: Rect) -> bool {
        if !self.button.show(ui, rect) {
            return false;
        }
        self.chosen = match self.chosen {
            None if !self.values.is_empty() => Some(0),
            Some(chosen) if chosen + 1 < self.values.len() => Some(chosen + 1),
            _ => None,
        };
        self.relabel();
        true
    }
}

pub(crate) struct IndexTab {
    kind: Cycle<EntryKind>,
    source: Cycle<String>,
    status: Cycle<StatusKind>,
    pub(crate) search: TextField,
    preview: Button,
    pub(crate) table: Grid,
    pub(crate) rows: IndexRows,
    /// Entries shown, of the catalogue's.
    pub(crate) shown: (usize, usize),
}

impl IndexTab {
    pub(crate) fn new() -> Self {
        let mut search = TextField::new("");
        search.placeholder = "Search by name, path or CS ID".into();
        let mut status = Cycle::new("Status");
        status.set_values(
            [
                (StatusKind::Understood, "understood"),
                (StatusKind::Unused, "unused"),
                (StatusKind::Unknown, "unknown"),
                (StatusKind::Damaged, "damaged"),
            ]
            .map(|(kind, name)| (kind, name.to_owned()))
            .into(),
        );
        Self {
            kind: Cycle::new("Kind"),
            source: Cycle::new("Source"),
            status,
            search,
            preview: Button::new("Preview"),
            table: Grid::new(
                "index",
                [
                    ("Name", 260.0),
                    ("Kind", 110.0),
                    ("Status", 160.0),
                    ("CS ID", 220.0),
                    ("Size", 80.0),
                    ("Sources", 120.0),
                ]
                .map(|(title, width)| Column::new(title, width))
                .into(),
            ),
            rows: IndexRows::default(),
            shown: (0, 0),
        }
    }

    /// The filter and sort a catalogue is prepared for off the window's thread.
    pub(crate) fn query(&self) -> (Filter, Option<(usize, SortOrder)>) {
        (self.filter(), self.table.sort)
    }

    /// T-CONV-11: takes a prepared catalogue's kinds and rows, made off the window's thread. The rows are rebuilt here
    /// only when the filter or sort changed while they were made. Returns the catalogue.
    pub(crate) fn take(&mut self, prepared: Prepared, studio: &Studio) -> Index {
        let Prepared {
            index,
            kinds,
            filter,
            sort,
            rows,
        } = prepared;
        self.set_choices(kinds, studio);
        if self.filter() == filter && self.table.sort == sort {
            self.rows = rows;
            self.table.selected = None;
            self.shown = (self.rows.row_count(), index.entries().len());
        } else {
            self.apply(&index);
        }
        index
    }

    fn set_choices(&mut self, kinds: Vec<EntryKind>, studio: &Studio) {
        self.kind.set_values(
            kinds
                .into_iter()
                .map(|kind| (kind, kind.as_str().to_owned()))
                .collect(),
        );
        self.source.set_values(
            studio
                .sources()
                .iter()
                .map(|source| (source.id.clone(), source.id.clone()))
                .collect(),
        );
    }

    /// The filter the controls give.
    pub(crate) fn filter(&self) -> Filter {
        let text = self.search.text().trim();
        Filter {
            kind: self.kind.value(),
            source: self.source.value(),
            status: self.status.value(),
            text: (!text.is_empty()).then(|| text.to_owned()),
        }
    }

    /// Rebuilds the rows from the filter, in the table's sort order.
    pub(crate) fn apply(&mut self, index: &Index) {
        self.rows = IndexRows::build(index, &self.filter());
        if let Some((column, order)) = self.table.sort {
            self.rows.sort(column, order);
        }
        self.table.selected = None;
        self.shown = (self.rows.row_count(), index.entries().len());
    }

    /// The catalogue position of the selected row.
    pub(crate) fn selected(&self) -> Option<usize> {
        self.table
            .selected
            .and_then(|row| self.rows.positions.get(row).copied())
    }

    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, rect: Rect, index: &Index, actions: &mut Vec<Action>) {
        let mut rows = Rows::new(ui, rect);
        let [kind, source, status, _] = cells(ui, rows.next(), [190.0, 150.0, 170.0, 0.0]);
        let mut changed = self.kind.show(ui, kind);
        changed |= self.source.show(ui, source);
        changed |= self.status.show(ui, status);
        let (search, [preview]) = right_cells(ui, rows.next(), [110.0]);
        changed |= self.search.show(ui, search).changed;
        if changed {
            self.apply(index);
        }
        let selected = self.selected();
        self.preview.enabled = selected.is_some();
        let (count, table) = rows.rest().split_top(ui.px(ui.theme().metrics.row_height));
        let (shown, total) = self.shown;
        label(
            ui,
            count,
            &format!("{shown} of {}", crate::studio::counted(total, "entry", "entries")),
        );
        let response = self.table.show(ui, table, &mut self.rows);
        let activated = response
            .activated
            .and_then(|row| self.rows.positions.get(row).copied());
        if let Some(position) = self
            .preview
            .show(ui, preview)
            .then_some(selected)
            .flatten()
            .or(activated)
        {
            actions.push(Action::PreviewEntry(position));
        }
    }
}
