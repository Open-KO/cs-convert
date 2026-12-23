//! CONV-055: the choices tab. Each layer takes one source of its kind; S1 builds from one client source, so every
//! client layer names the same one. Below, the number check between the chosen client and server: its errors (server
//! numbers the client lacks) and notes (client rows the server lacks).

use cs_tool_shell::{Button, Rect, Ui};

use super::{Action, Rows, cells, grid::LineList, label, note};
use crate::studio::{Layer, MapsFrom, Mismatch, NumberKind, Studio, counted};

pub(crate) struct ChoicesTab {
    layers: Vec<(Layer, Button)>,
    /// CONV-055 (Q-2219): the source of the maps the chosen server lacks.
    maps_from: Button,
    one_client: Button,
    pub(crate) check: LineList,
}

impl ChoicesTab {
    pub(crate) fn new() -> Self {
        Self {
            layers: Layer::ALL
                .into_iter()
                .map(|layer| (layer, Button::new("none")))
                .collect(),
            maps_from: Button::new("none offered"),
            one_client: Button::new("Use one client for every client layer"),
            check: LineList::new("choices-check", "Number check", 480.0, Vec::new()),
        }
    }

    /// Takes new choices or scans.
    pub(crate) fn refresh(&mut self, studio: &Studio) {
        for (layer, button) in &mut self.layers {
            button.label = studio.choices().get(*layer).unwrap_or("none").to_owned();
        }
        self.maps_from.label = maps_from_label(studio);
        self.maps_from.enabled = !studio.maps_from_offers().is_empty();
        self.check.items = check_lines(studio);
        self.check.grid.selected = None;
    }

    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, rect: Rect, studio: &Studio, actions: &mut Vec<Action>) {
        let mut rows = Rows::new(ui, rect);
        note(
            ui,
            rows.next(),
            "Click a layer to choose its next source. S1 builds from one client source.",
        );
        for (layer, button) in &mut self.layers {
            let [name, choice, kind] = cells(ui, rows.next(), [110.0, 160.0, 0.0]);
            label(ui, name, layer_name(*layer));
            if button.show(ui, choice) {
                actions.push(match next_source(studio, *layer) {
                    Some(source) => Action::Choose(*layer, source),
                    None => Action::ClearChoice(*layer),
                });
            }
            note(ui, kind, &format!("a {} source", layer.source_kind()));
        }
        let [name, choice, about] = cells(ui, rows.next(), [110.0, 160.0, 0.0]);
        label(ui, name, "Maps from");
        if self.maps_from.show(ui, choice) {
            actions.push(Action::MapsFrom(next_maps_from(studio)));
        }
        note(
            ui,
            about,
            "the maps the chosen server source lacks, from another server source of its version",
        );
        let [one, _] = cells(ui, rows.next(), [300.0, 0.0]);
        let client = studio
            .choices()
            .client()
            .ok()
            .flatten()
            .map(str::to_owned)
            .or_else(|| first_of(studio, Layer::Hud));
        self.one_client.enabled = client.is_some();
        if self.one_client.show(ui, one)
            && let Some(client) = client
        {
            actions.push(Action::ChooseClient(client));
        }
        label(ui, rows.next(), "Number check");
        self.check.show(ui, rows.rest());
    }
}

/// The source after the layer's current one among the sources of its kind, or `None` after the last.
fn next_source(studio: &Studio, layer: Layer) -> Option<String> {
    let ids: Vec<&str> = studio
        .sources()
        .iter()
        .filter(|source| source.kind == layer.source_kind())
        .map(|source| source.id.as_str())
        .collect();
    match studio.choices().get(layer) {
        None => ids.first().map(|id| (*id).to_owned()),
        Some(current) => ids
            .iter()
            .position(|id| *id == current)
            .and_then(|at| ids.get(at + 1))
            .map(|id| (*id).to_owned()),
    }
}

/// The "maps from" button's label: the source the maps come from, "off", or "none offered".
pub(crate) fn maps_from_label(studio: &Studio) -> String {
    match studio.maps_from() {
        Some(source) => source,
        None if studio.maps_from_offers().is_empty() => "none offered".into(),
        None => "off".into(),
    }
}

/// The "maps from" choice after the current one: each offer in turn, then off, then the first offer again.
fn next_maps_from(studio: &Studio) -> MapsFrom {
    let offers = studio.maps_from_offers();
    match studio.maps_from() {
        None => offers.first().cloned().map_or(MapsFrom::Off, MapsFrom::Source),
        Some(current) => offers
            .iter()
            .position(|offer| *offer == current)
            .and_then(|at| offers.get(at + 1))
            .cloned()
            .map_or(MapsFrom::Off, MapsFrom::Source),
    }
}

fn first_of(studio: &Studio, layer: Layer) -> Option<String> {
    studio
        .sources()
        .iter()
        .find(|source| source.kind == layer.source_kind())
        .map(|source| source.id.clone())
}

pub(crate) fn layer_name(layer: Layer) -> &'static str {
    match layer {
        Layer::FrontEnd => "Front end",
        Layer::Hud => "HUD",
        Layer::Zones => "Zones",
        Layer::Items => "Items",
        Layer::Effects => "Effects",
        Layer::Strings => "Texts",
        Layer::Server => "Server data",
    }
}

/// The number check as lines: what was compared, the errors, the notes, and what could not be compared.
pub(crate) fn check_lines(studio: &Studio) -> Vec<String> {
    let (client, server) = (studio.choices().client(), studio.choices().server());
    if let Err(error) = client {
        return vec![error.to_string()];
    }
    if client.ok().flatten().is_none() || server.is_none() {
        return vec!["Choose a client source and a server source to compare their numbers.".into()];
    }
    let check = match studio.number_check() {
        Ok(check) => check,
        Err(error) => return vec![format!("Not checked: {error}")],
    };
    let mut lines = vec![format!(
        "Compared {}, {} and {}: {}, {}.",
        counted(check.items, "item", "items"),
        counted(check.monsters, "monster", "monsters"),
        counted(check.npcs, "NPC", "NPCs"),
        counted(check.errors().count(), "error", "errors"),
        counted(check.notes().count(), "note", "notes")
    )];
    let line = |prefix: &str, mismatch: &Mismatch| {
        format!(
            "{prefix} {} {}: {}",
            number_kind(mismatch.kind),
            mismatch.number,
            mismatch.reason
        )
    };
    lines.extend(check.errors().map(|mismatch| line("error:", mismatch)));
    lines.extend(check.notes().map(|mismatch| line("note:", mismatch)));
    lines.extend(check.not_checked.iter().map(|why| format!("not checked: {why}")));
    lines
}

fn number_kind(kind: NumberKind) -> &'static str {
    match kind {
        NumberKind::Item => "item",
        NumberKind::Monster => "monster",
        NumberKind::Npc => "NPC",
    }
}
