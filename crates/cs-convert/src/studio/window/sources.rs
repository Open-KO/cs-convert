//! CONV-051: the sources tab. Add client folders and server sources (a folder, or a `.bak` file) with the system's
//! dialog or by path, remove them, and scan them with progress and a cancel button.

use std::{collections::BTreeMap, path::PathBuf};

use cs_tool_shell::{
    Button, FileFilter, PickButton, PickKind, PickRequest, ProgressBar, Rect, Table, TextField, Ui, VecRows,
};

use super::{Action, Rows, ScanState, cells, columns, note, right_cells, size};
use crate::studio::{SourceKind, Studio};

pub(crate) struct SourcesTab {
    add_client: PickButton,
    add_server_folder: PickButton,
    add_backup: PickButton,
    path: TextField,
    add_client_path: Button,
    add_server_path: Button,
    remove: Button,
    scan: Button,
    cancel: Button,
    progress: ProgressBar,
    pub(crate) table: Table,
}

impl SourcesTab {
    pub(crate) fn new() -> Self {
        let mut path = TextField::new("");
        path.placeholder = "Or type a folder or backup file path".into();
        let request = |title: &str| PickRequest {
            title: title.into(),
            ..PickRequest::default()
        };
        Self {
            add_client: PickButton::new(
                "Add client folder...",
                PickKind::Folder,
                request("Choose a client folder (the folder holding KnightOnLine.exe)"),
            ),
            add_server_folder: PickButton::new(
                "Add server folder...",
                PickKind::Folder,
                request("Choose a server data folder (the CSV export, or the folder holding the backup)"),
            ),
            add_backup: PickButton::new(
                "Add server backup...",
                PickKind::File,
                PickRequest {
                    filters: vec![FileFilter {
                        name: "Database backups".into(),
                        extensions: vec!["bak".into()],
                    }],
                    ..request("Choose a full database backup (.bak)")
                },
            ),
            path,
            add_client_path: Button::new("Add as client"),
            add_server_path: Button::new("Add as server"),
            remove: Button::new("Remove"),
            scan: Button::new("Scan"),
            cancel: Button::new("Cancel scan"),
            progress: ProgressBar::new(),
            table: Table::new(columns(&[
                ("Id", 90.0),
                ("Kind", 60.0),
                ("Path", 260.0),
                ("Version", 80.0),
                ("Size", 80.0),
                ("Files", 60.0),
                ("Scan", 160.0),
            ])),
        }
    }

    /// The table's rows: each source with its kind, path, version, size, file count and scan state.
    pub(crate) fn rows(studio: &Studio, states: &BTreeMap<String, ScanState>) -> Vec<Vec<String>> {
        studio
            .sources()
            .iter()
            .map(|source| {
                let scan = studio.scan_of(&source.id);
                vec![
                    source.id.clone(),
                    source.kind.to_string(),
                    source.path.display().to_string(),
                    scan.map_or_else(|| "-".into(), |scan| scan.version.to_string()),
                    scan.map_or_else(|| "-".into(), |scan| size(scan.size())),
                    scan.map_or_else(|| "-".into(), |scan| scan.files.len().to_string()),
                    states
                        .get(&source.id)
                        .map_or_else(|| ScanState::NotScanned.label(), ScanState::label),
                ]
            })
            .collect()
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        rect: Rect,
        studio: &Studio,
        states: &BTreeMap<String, ScanState>,
        scanning: bool,
        actions: &mut Vec<Action>,
    ) {
        let mut rows = Rows::new(ui, rect);
        let [client, server, backup, _] = cells(ui, rows.next(), [160.0, 160.0, 160.0, 0.0]);
        if let Some(path) = self.add_client.show(ui, client) {
            actions.push(Action::AddSource(SourceKind::Client, path));
        }
        if let Some(path) = self.add_server_folder.show(ui, server) {
            actions.push(Action::AddSource(SourceKind::Server, path));
        }
        if let Some(path) = self.add_backup.show(ui, backup) {
            actions.push(Action::AddSource(SourceKind::Server, path));
        }
        let (field, [as_client, as_server]) = right_cells(ui, rows.next(), [110.0, 110.0]);
        let response = self.path.show(ui, field);
        let typed = PathBuf::from(self.path.text().trim());
        let has_path = !self.path.text().trim().is_empty();
        self.add_client_path.enabled = has_path;
        self.add_server_path.enabled = has_path;
        if self.add_client_path.show(ui, as_client) || response.submitted && has_path {
            actions.push(Action::AddSource(SourceKind::Client, typed.clone()));
            self.path.set_text("");
        }
        if self.add_server_path.show(ui, as_server) {
            actions.push(Action::AddSource(SourceKind::Server, typed));
            self.path.set_text("");
        }
        let [scan, cancel, remove, progress] = cells(ui, rows.next(), [90.0, 110.0, 90.0, 0.0]);
        self.scan.enabled = !scanning && !studio.sources().is_empty();
        if self.scan.show(ui, scan) {
            actions.push(Action::Scan);
        }
        self.cancel.enabled = scanning;
        if self.cancel.show(ui, cancel) {
            actions.push(Action::CancelScan);
        }
        let selected = self
            .table
            .selected
            .and_then(|row| studio.sources().get(row))
            .map(|source| source.id.clone());
        self.remove.enabled = selected.is_some() && !scanning;
        if self.remove.show(ui, remove)
            && let Some(id) = selected
        {
            actions.push(Action::RemoveSource(id));
            self.table.selected = None;
        }
        let (done, total) = states
            .values()
            .find_map(|state| match state {
                ScanState::Scanning { done, total } if *total > 0 => Some((*done, *total)),
                _ => None,
            })
            .unwrap_or((0, 0));
        if scanning {
            self.progress.set(if total == 0 {
                0.0
            } else {
                done as f32 / total as f32
            });
            self.progress.label = Some(format!("{done} / {total}"));
            self.progress.show(ui, progress);
        } else {
            note(
                ui,
                progress,
                "Scans read the sources only; nothing is written into them.",
            );
        }
        let mut table = VecRows::new(Self::rows(studio, states));
        self.table.show(ui, rows.rest(), &mut table);
    }
}
