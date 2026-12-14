//! CONV-051: the host's native folder and file dialog for the studio window: the desktop portal on Linux, the
//! system dialog on Windows.

use std::path::PathBuf;

use cs_tool_shell::{PickRequest, Picker};

/// The system's folder and file dialog.
#[derive(Debug, Default)]
pub struct NativePicker;

impl NativePicker {
    fn dialog(request: &PickRequest) -> rfd::FileDialog {
        let mut dialog = rfd::FileDialog::new();
        if !request.title.is_empty() {
            dialog = dialog.set_title(&request.title);
        }
        if let Some(start) = &request.start {
            dialog = dialog.set_directory(start);
        }
        for filter in &request.filters {
            dialog = dialog.add_filter(&filter.name, &filter.extensions);
        }
        dialog
    }
}

impl Picker for NativePicker {
    fn pick_folder(&mut self, request: &PickRequest) -> Option<PathBuf> {
        Self::dialog(request).pick_folder()
    }

    fn pick_file(&mut self, request: &PickRequest) -> Option<PathBuf> {
        Self::dialog(request).pick_file()
    }
}
