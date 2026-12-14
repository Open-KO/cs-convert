//! CONV-051: the host's native folder and file dialog for the studio window: the desktop portal on Linux, the
//! system dialog on Windows. CONV-050 (Q-1829): the dialog runs on a thread of its own, so the window keeps drawing
//! and answering while it is open; the window takes the chosen path from [`PickerWorker::poll`] in a later frame.

use std::{path::PathBuf, thread::JoinHandle};

use cs_tool_shell::{PickKind, PickRequest, Picker};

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

/// A picker that may run on another thread.
pub type HostPicker = Box<dyn Picker + Send>;

/// A dialog open on its thread, which gives the picker back with the path chosen.
type OpenDialog<T> = (T, JoinHandle<(HostPicker, Option<PathBuf>)>);

/// One dialog at a time on a thread of its own. `T` says what the window asked the path for.
pub struct PickerWorker<T> {
    /// The picker, while no dialog is open.
    idle: Option<HostPicker>,
    open: Option<OpenDialog<T>>,
}

impl<T> PickerWorker<T> {
    pub fn new(picker: HostPicker) -> Self {
        Self {
            idle: Some(picker),
            open: None,
        }
    }

    /// Whether a dialog is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens a dialog for `purpose` on the picker's thread and returns at once; false when one is already open.
    pub fn open(&mut self, purpose: T, kind: PickKind, request: PickRequest) -> bool {
        let Some(mut picker) = self.idle.take() else {
            return false;
        };
        let handle = std::thread::Builder::new()
            .name("cs-convert picker".into())
            .spawn(move || {
                let picked = match kind {
                    PickKind::Folder => picker.pick_folder(&request),
                    PickKind::File => picker.pick_file(&request),
                };
                (picker, picked)
            })
            .expect("the picker thread starts");
        self.open = Some((purpose, handle));
        true
    }

    /// The closed dialog's purpose and path (`None` when cancelled), once it has closed. Never waits.
    pub fn poll(&mut self) -> Option<(T, Option<PathBuf>)> {
        if !self.open.as_ref()?.1.is_finished() {
            return None;
        }
        let (purpose, handle) = self.open.take()?;
        match handle.join() {
            Ok((picker, picked)) => {
                self.idle = Some(picker);
                Some((purpose, picked))
            }
            // A dialog that panicked leaves no picker: the buttons stay disabled.
            Err(_) => Some((purpose, None)),
        }
    }

    /// Whether a dialog can be opened now.
    pub fn ready(&self) -> bool {
        self.idle.is_some()
    }
}
