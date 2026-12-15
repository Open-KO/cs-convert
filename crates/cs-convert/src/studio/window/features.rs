//! CONV-054: the features tab. Each game feature is complete, partial or absent, for one source or for the current
//! choices; a partial or absent feature lists what it misses and which other sources supply it.

use cs_tool_shell::{Button, Rect, Ui, VecRows};

use super::{
    Action, Rows, cells, columns,
    grid::{Grid, LineList},
    label, note,
};
use crate::studio::{Completeness, FeatureState, Studio};

/// Features with a preview (CONV-056): the HUD and zones (S1) and the front end's screens (S2). Character creation
/// has none, and its Preview button says why (GST-001: it is an overlay, not a screen).
const PREVIEWED: &[&str] = &["hud", "zones", "front_end", "character_creation"];

pub(crate) struct FeaturesTab {
    /// `None` is the current choices; otherwise a source id.
    pub(crate) view: Option<String>,
    view_button: Button,
    preview: Button,
    pub(crate) table: Grid,
    pub(crate) missing: LineList,
    pub(crate) states: Result<Vec<FeatureState>, String>,
}

impl FeaturesTab {
    pub(crate) fn new() -> Self {
        Self {
            view: None,
            view_button: Button::new("For: the choices"),
            preview: Button::new("Preview"),
            table: Grid::new(
                "features",
                columns(&[("Feature", 200.0), ("State", 90.0), ("Missing", 80.0)]),
            ),
            missing: LineList::new("features-missing", "Missing needs", 480.0, Vec::new()),
            states: Ok(Vec::new()),
        }
    }

    /// Evaluates the features again for the view.
    pub(crate) fn refresh(&mut self, studio: &Studio) {
        if self.view.as_deref().is_some_and(|id| studio.source(id).is_none()) {
            self.view = None;
        }
        self.states = match &self.view {
            None => studio.features_for_choices().map_err(|error| error.to_string()),
            Some(id) if studio.scan_of(id).is_none() => Err(format!("Scan {id} to see its features.")),
            Some(id) => Ok(studio.features_for_source(id)),
        };
        self.view_button.label = match &self.view {
            None => "For: the choices".into(),
            Some(id) => format!("For: source {id}"),
        };
        self.update_missing(studio);
    }

    /// The rows: name, state and how many needs are missing.
    pub(crate) fn rows(&self, studio: &Studio) -> Vec<Vec<String>> {
        let states = self.states.as_deref().unwrap_or_default();
        states
            .iter()
            .map(|state| {
                vec![
                    name(studio, &state.feature),
                    completeness(state.state).into(),
                    state.missing.len().to_string(),
                ]
            })
            .collect()
    }

    /// The selected feature's missing needs, each with its suppliers.
    pub(crate) fn missing_lines(&self, studio: &Studio) -> Vec<String> {
        let Some(state) = self.selected() else {
            return Vec::new();
        };
        if state.missing.is_empty() {
            return vec![format!("{} is complete.", name(studio, &state.feature))];
        }
        state
            .missing
            .iter()
            .map(|missing| match missing.suppliers.as_slice() {
                [] => format!("missing {}: no source supplies it", missing.need),
                suppliers => format!("missing {}: supplied by {}", missing.need, suppliers.join(", ")),
            })
            .collect()
    }

    pub(crate) fn selected(&self) -> Option<&FeatureState> {
        let states = self.states.as_ref().ok()?;
        states.get(self.table.selected?)
    }

    fn update_missing(&mut self, studio: &Studio) {
        self.missing.items = self.missing_lines(studio);
        self.missing.grid.selected = None;
    }

    /// The next view: the choices, then each source.
    fn next_view(&mut self, studio: &Studio) {
        let ids: Vec<&str> = studio.sources().iter().map(|source| source.id.as_str()).collect();
        self.view = match &self.view {
            None => ids.first().map(|id| (*id).to_owned()),
            Some(current) => ids
                .iter()
                .position(|id| id == current)
                .and_then(|at| ids.get(at + 1))
                .map(|id| (*id).to_owned()),
        };
        self.table.selected = None;
        self.refresh(studio);
    }

    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, rect: Rect, studio: &Studio, actions: &mut Vec<Action>) {
        let mut rows = Rows::new(ui, rect);
        let [view, preview, hint] = cells(ui, rows.next(), [200.0, 110.0, 0.0]);
        if self.view_button.show(ui, view) {
            self.next_view(studio);
        }
        let selected = self.selected().map(|state| state.feature.clone());
        self.preview.enabled = selected
            .as_deref()
            .is_some_and(|feature| PREVIEWED.contains(&feature));
        if self.preview.show(ui, preview)
            && let Some(feature) = selected
        {
            actions.push(Action::PreviewFeature(feature));
        }
        note(ui, hint, "The HUD, zones and front-end screens have previews.");
        if let Err(why) = &self.states {
            let why = why.clone();
            label(ui, rows.next(), &why);
            return;
        }
        let rest = rows.rest();
        let (table, details) = rest.split_top((rest.h * 0.6).round());
        let before = self.table.selected;
        let mut source = VecRows::new(self.rows(studio));
        self.table.show(ui, table, &mut source);
        if self.table.selected != before {
            self.update_missing(studio);
        }
        self.missing.show(ui, details);
    }
}

fn name(studio: &Studio, id: &str) -> String {
    studio
        .features()
        .features
        .iter()
        .find(|feature| feature.id == id)
        .map_or_else(|| id.to_owned(), |feature| feature.name.clone())
}

pub(crate) fn completeness(state: Completeness) -> &'static str {
    match state {
        Completeness::Complete => "complete",
        Completeness::Partial => "partial",
        Completeness::Absent => "absent",
    }
}
