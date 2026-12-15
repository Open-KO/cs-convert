//! CONV-066 to CONV-068: the Character tab, C1. It dresses a player character from the chosen client source: the body
//! (nation, race, class, face and hair numbers), one picker per equipment slot with a search, a may-wear switch and an
//! upgrade picker, the clip controls, what the dressing used, and saving, loading and exporting the look.
//!
//! The source's character data converts on the tab's data worker and each dressing on its dressing worker
//! (CONV-050): the tab only lays out what the model and the dressing hold. While the tab is selected the window's
//! preview side shows ENG-165's dressed subject of the tab's choices, the clip controls drive that viewport, and "what
//! was used" lists the dressing's result. Export... writes ENG-166's `.glb` of the dressed look with the clips the
//! operator ticks, and the `.blend` beside it with a Blender program (CONV-068), on a thread of its own.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, thread::JoinHandle};

use cs_viewer::{
    ClipStatus, Dressing, ExportPackage, Subject, Viewport, ViewportConfig, ViewportError, ViewportState,
    dressing::{DressingResult, EmptyReason, Origin, SlotName},
};

use cs_tool_shell::{
    Button, CheckBox, Column, FileFilter, PickKind, PickRequest, Rect, RowSource, StatusLevel, TextField, Ui,
    ViewportId,
};

use super::{
    Action, PickPurpose, Picking, Rows, cells, grid::Grid, grid::LineList, label, note, preview::PreviewPane,
    right_cells,
};
use crate::studio::{
    Studio,
    character::{
        CharacterData, CharacterModel, DataError, DressRequest, Dressed, Equip, ExportFailure, ExportJobSpec,
        ExportTask, Exported, Glow, Item, ItemFilter, Look, LookError, SkeletalSlot, VariantChoice,
        WeaponEffect, blend, dress::cancelled, dressing_of, export, export_clips,
    },
    counted,
};

/// What the operator asked of the Character tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CharacterAction {
    Nation(u8),
    Race(u16),
    Class(u16),
    Face(u8),
    Hair(u8),
    /// Wears an item number (variant included) in the slot of this key, or takes the slot's item off.
    Equip {
        slot: String,
        item: Option<u32>,
    },
    SaveLook(PathBuf),
    LoadLook(PathBuf),
    /// CONV-068's export of the dressed look to the `.glb` file of the export field, with the clips ticked.
    Export,
    /// Stops the export running.
    CancelExport,
    /// Ticks a clip slot for the export, or unticks it (the look's `clips`, CONV-067).
    TickClip(String),
}

/// The source's character data, as far as the tab has it.
#[derive(Debug, Default)]
pub(crate) enum DataState {
    /// No client source is chosen, or it has no scan yet.
    #[default]
    None,
    /// The worker converts or reads the data of this source.
    Converting(String),
    Ready(Arc<CharacterData>),
    Failed(String, String),
}

/// A look saved or loaded off the window's thread.
pub(crate) enum LookIo {
    Saved(PathBuf, Result<(), LookError>),
    /// The look, with its source folder made canonical (or `None` when it does not resolve).
    Loaded(PathBuf, Result<(Look, Option<PathBuf>), LookError>),
}

/// The dressing of the tab's choices, as far as the tab has it.
#[derive(Debug, Default)]
pub(crate) enum DressState {
    /// No data, or no body chosen.
    #[default]
    None,
    /// The dressing worker dresses the choices (converting what they need first).
    Dressing,
    Ready,
    Failed(String),
}

/// The dressing worker's last answer, as the tab shows it (CONV-066).
#[derive(Debug)]
pub(crate) struct DressView {
    /// The subject handed to the viewport, its clip included.
    pub(crate) dressing: Dressing,
    pub(crate) result: DressingResult,
    /// The reversed-item glows of the worn parts and hand plugs (51b §8.1).
    pub(crate) glows: Vec<Glow>,
    /// The weapon effects the hand items name (51e §4): what each draws, or why nothing.
    pub(crate) effects: Vec<WeaponEffect>,
    /// CONV-070 (51b §5.6): the items left out because they load a skeletal plug the client has no file for.
    pub(crate) skeletal: Vec<SkeletalSlot>,
    /// The body's clip slots by name.
    pub(crate) clip_slots: Vec<String>,
    /// The weapon's stance idle A, when the body has it.
    pub(crate) stance: Option<String>,
    /// The client file of each asset of the result, by asset ID.
    pub(crate) sources: BTreeMap<String, String>,
    /// How many client files were converted for this dressing.
    pub(crate) converted: usize,
    /// The dressing's report lines: its conversion's, then the warnings of the loads it and the viewport made
    /// (ENG-164), none of them printed.
    pub(crate) report: Vec<String>,
    /// The package it was dressed with, for ENG-166's export.
    pub(crate) export: ExportPackage,
}

/// What the viewport is handed at the next frame of the preview side.
enum PanePending {
    Open(Box<ViewportConfig>, Subject),
    /// The package shown, with assets added (CONV-066).
    Replace(Box<ViewportConfig>, Subject),
    Subject(Subject),
}

/// A clip control the operator used (ENG-165), for the viewport's dressed character.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ClipCommand {
    /// Shows a clip slot from its start, or the rest pose.
    Select(Option<String>),
    Play(bool),
    /// Moves the clip to this many seconds into it.
    Seek(f32),
    Speed(f32),
    Loop(bool),
}

/// What the clip controls drive: the viewport's dressed character (ENG-165).
pub(crate) trait ClipTarget {
    fn clip_slots(&self) -> Vec<String>;
    fn select_clip(&mut self, slot: Option<&str>) -> Result<(), ViewportError>;
    fn set_playing(&mut self, playing: bool) -> Result<(), ViewportError>;
    fn seek(&mut self, seconds: f32) -> Result<(), ViewportError>;
    /// Returns the speed set.
    fn set_speed(&mut self, speed: f32) -> Result<f32, ViewportError>;
    fn set_looping(&mut self, looping: bool) -> Result<(), ViewportError>;
    fn clip_status(&self) -> Option<ClipStatus>;
    fn dressing(&self) -> Option<DressingResult>;
}

impl ClipTarget for Viewport {
    fn clip_slots(&self) -> Vec<String> {
        Viewport::clip_slots(self)
            .iter()
            .map(|slot| slot.name.clone())
            .collect()
    }

    fn select_clip(&mut self, slot: Option<&str>) -> Result<(), ViewportError> {
        Viewport::select_clip(self, slot)
    }

    fn set_playing(&mut self, playing: bool) -> Result<(), ViewportError> {
        Viewport::set_playing(self, playing)
    }

    fn seek(&mut self, seconds: f32) -> Result<(), ViewportError> {
        Viewport::seek(self, seconds)
    }

    fn set_speed(&mut self, speed: f32) -> Result<f32, ViewportError> {
        Viewport::set_speed(self, speed)
    }

    fn set_looping(&mut self, looping: bool) -> Result<(), ViewportError> {
        Viewport::set_looping(self, looping)
    }

    fn clip_status(&self) -> Option<ClipStatus> {
        Viewport::clip_status(self)
    }

    fn dressing(&self) -> Option<DressingResult> {
        Viewport::dressing(self).cloned()
    }
}

/// The slowest and fastest speeds the controls offer (ENG-165's limits).
const SPEEDS: [f32; 2] = [0.1, 4.0];

/// The items of the selected slot, as the picker lists them.
#[derive(Default)]
pub(crate) struct ItemRows {
    pub(crate) numbers: Vec<u32>,
    cells: Vec<[String; 3]>,
}

impl RowSource for ItemRows {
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
}

/// The variants of the selected slot's item, as the upgrade picker lists them.
#[derive(Default)]
pub(crate) struct VariantRows {
    pub(crate) choices: Vec<VariantChoice>,
}

impl RowSource for VariantRows {
    fn row_count(&self) -> usize {
        self.choices.len()
    }

    fn cell(&mut self, row: usize, column: usize) -> String {
        let Some(choice) = self.choices.get(row) else {
            return String::new();
        };
        match column {
            // ITM-020: upgrade 0 is none, not a level. A variant whose own name carries a level the table does not
            // (MAP-323's replacing names, which the client shows without a suffix) shows no number here either.
            // 51g §1.5.1: a reverse row at its grade, from its grade column.
            0 => match (choice.reverse, choice.upgrade) {
                (Some(grade), _) => format!("+{grade} reverse"),
                (None, 0) => String::new(),
                (None, upgrade) => format!("+{upgrade}"),
            },
            1 => choice.number.to_string(),
            2 => choice.name.clone(),
            _ => (if choice.has_model {
                ""
            } else {
                "no model in this client"
            })
            .to_owned(),
        }
    }
}

/// The slots with what each wears.
#[derive(Default)]
pub(crate) struct SlotRows {
    pub(crate) keys: Vec<String>,
    /// Each slot's label (the back slot named so, Q-1859) and the item worn there.
    pub(crate) cells: Vec<[String; 2]>,
}

impl RowSource for SlotRows {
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
}

/// The note beside a listed item: a server item the client has no row for (Q-1859), or one without a model.
fn item_note(item: &Item, has_model: bool) -> &'static str {
    match (item.server_only, has_model) {
        (true, _) => "server item: no client row or model",
        (false, false) => "no model in this client",
        (false, true) => "",
    }
}

pub(crate) struct CharacterTab {
    pub(crate) data: DataState,
    /// The tab was shown: from then on it keeps the chosen client's data.
    pub(crate) opened: bool,
    pub(crate) nation: Option<u8>,
    pub(crate) race: Option<u16>,
    pub(crate) class: Option<u16>,
    pub(crate) face: u8,
    pub(crate) hair: u8,
    /// The worn items by slot key.
    pub(crate) equipment: BTreeMap<String, u32>,
    /// The clips a loaded look names, saved back with it.
    pub(crate) clips: Vec<String>,
    nation_button: Button,
    race_button: Button,
    /// Where the race button was drawn last.
    pub(crate) race_rect: Rect,
    class_button: Button,
    face_less: Button,
    face_more: Button,
    hair_less: Button,
    hair_more: Button,
    /// The selected slot's key.
    pub(crate) slot: Option<String>,
    pub(crate) slots: Grid,
    pub(crate) slot_rows: SlotRows,
    pub(crate) search: TextField,
    pub(crate) show_all: CheckBox,
    take_off: Button,
    pub(crate) items: Grid,
    pub(crate) item_rows: ItemRows,
    pub(crate) variants: Grid,
    pub(crate) variant_rows: VariantRows,
    /// The dressing of the choices and the worker's last answer.
    pub(crate) dress: DressState,
    pub(crate) view: Option<DressView>,
    /// The choices asked of the dressing worker last (the dressing without its clip).
    asked: Option<Dressing>,
    /// The subject handed to the viewport last.
    pub(crate) subject: Option<Subject>,
    pane_pending: Option<PanePending>,
    viewport: Option<ViewportId>,
    /// The clip slot shown (`None`: the rest pose), and whether the operator chose it; until then it follows the
    /// weapon's stance (CONV-066).
    pub(crate) clip: Option<String>,
    pub(crate) clip_chosen: bool,
    /// The clip controls used since the viewport last took them.
    pub(crate) clip_commands: Vec<ClipCommand>,
    /// The viewport's clip slots, clip and dressing, read at its last frame.
    pub(crate) status: Option<ClipStatus>,
    viewport_slots: Option<Vec<String>>,
    viewport_result: Option<DressingResult>,
    /// The playing, speed and looping the controls asked for last.
    pub(crate) playing: bool,
    pub(crate) speed: f32,
    play: Button,
    pause: Button,
    rest: Button,
    slower: Button,
    faster: Button,
    pub(crate) looping: CheckBox,
    /// Where the clip-time bar was drawn last.
    pub(crate) time_rect: Rect,
    /// Where play, pause, the rest pose, loop, slower and faster were drawn last.
    pub(crate) clip_rects: [Rect; 6],
    pub(crate) clip_list: LineList,
    pub(crate) used: LineList,
    pub(crate) path: TextField,
    save: Button,
    load: Button,
    pick_save: Button,
    pick_load: Button,
    /// The export (CONV-068): the `.glb` to write, its clips ("all clips", else the ticked, else the clip shown),
    /// whether to save the `.blend` too and with which Blender program, and the export running.
    pub(crate) export_path: TextField,
    pub(crate) all_clips: CheckBox,
    pub(crate) with_blend: CheckBox,
    pub(crate) blender: TextField,
    /// The Blender setting as the workspace had it (CONV-068's setting of the same name).
    blender_setting: Option<PathBuf>,
    pub(crate) export_list: LineList,
    pick_export: Button,
    export: Button,
    cancel_export: Button,
    pub(crate) export_task: Option<ExportTask>,
    /// Where the export button and the export's cancel button were drawn last.
    pub(crate) export_rects: [Rect; 2],
    workspace: crate::studio::Workspace,
    requests: [(PickPurpose, PickKind, PickRequest); 3],
    pub(crate) io: Option<JoinHandle<LookIo>>,
}

impl CharacterTab {
    pub(crate) fn new(studio: &Studio) -> Self {
        let looks = studio.workspace().looks_dir();
        let toml = || FileFilter {
            name: "Looks".into(),
            extensions: vec!["toml".into()],
        };
        let mut search = TextField::new("");
        search.placeholder = "Search the slot's items by name or number".into();
        let mut path = TextField::new(looks.join("look.toml").display().to_string());
        path.placeholder = "Look file".into();
        let mut export_path = TextField::new("");
        export_path.placeholder = "The .glb to write (never inside the client folder)".into();
        // Read once, as the studio reads its workspace when it opens.
        let blender_setting = studio.workspace().settings().blender;
        let mut blender = TextField::new(
            blender_setting
                .as_ref()
                .map_or_else(String::new, |path| path.display().to_string()),
        );
        blender.placeholder = "Blender program (else blender on the search path)".into();
        let disabled = |text: &str| {
            let mut button = Button::new(text);
            button.enabled = false;
            button
        };
        Self {
            data: DataState::None,
            opened: false,
            nation: None,
            race: None,
            class: None,
            face: 0,
            hair: 0,
            equipment: BTreeMap::new(),
            clips: Vec::new(),
            nation_button: Button::new("Nation"),
            race_button: Button::new("Race"),
            race_rect: Rect::default(),
            class_button: Button::new("Class"),
            face_less: Button::new("-"),
            face_more: Button::new("+"),
            hair_less: Button::new("-"),
            hair_more: Button::new("+"),
            slot: None,
            slots: Grid::new(
                "character-slots",
                super::columns(&[("Slot", 110.0), ("Worn", 260.0)]),
            ),
            slot_rows: SlotRows::default(),
            search,
            show_all: CheckBox::new("Show all", false),
            take_off: Button::new("Take off"),
            items: Grid::new(
                "character-items",
                [("Number", 90.0), ("Name", 220.0), ("Model", 150.0)]
                    .map(|(title, width)| Column {
                        sortable: false,
                        ..Column::new(title, width)
                    })
                    .into(),
            ),
            item_rows: ItemRows::default(),
            variants: Grid::new(
                "character-variants",
                super::columns(&[
                    ("Upgrade", 70.0),
                    ("Number", 90.0),
                    ("Name", 220.0),
                    ("Model", 150.0),
                ]),
            ),
            variant_rows: VariantRows::default(),
            dress: DressState::None,
            view: None,
            asked: None,
            subject: None,
            pane_pending: None,
            viewport: None,
            clip: None,
            clip_chosen: false,
            clip_commands: Vec::new(),
            status: None,
            viewport_slots: None,
            viewport_result: None,
            playing: true,
            speed: 1.0,
            play: Button::new("Play"),
            pause: Button::new("Pause"),
            rest: Button::new("Rest pose"),
            slower: Button::new("Slower"),
            faster: Button::new("Faster"),
            looping: CheckBox::new("Loop", true),
            time_rect: Rect::default(),
            clip_rects: [Rect::default(); 6],
            clip_list: LineList::new("character-clips", "Clip slots", 360.0, Vec::new()),
            // The lines name assets and client files: the column widens to show them whole.
            used: LineList::new("character-used", "What was used", 360.0, Vec::new()).fitting(),
            path,
            save: Button::new("Save"),
            load: Button::new("Load"),
            pick_save: Button::new("Save as..."),
            pick_load: Button::new("Open..."),
            export_path,
            all_clips: CheckBox::new("All clips", false),
            with_blend: CheckBox::new(".blend too", false),
            blender,
            blender_setting,
            export_list: LineList::new("character-export-clips", "Clips to export", 360.0, Vec::new()),
            pick_export: Button::new("Export as..."),
            export: disabled("Export"),
            cancel_export: disabled("Cancel export"),
            export_task: None,
            export_rects: [Rect::default(); 2],
            workspace: studio.workspace().clone(),
            requests: [
                (
                    PickPurpose::ExportGlb,
                    PickKind::File,
                    PickRequest {
                        title: "Export the character as (an existing file is replaced)".into(),
                        start: None,
                        filters: vec![FileFilter {
                            name: "glTF binary".into(),
                            extensions: vec!["glb".into()],
                        }],
                    },
                ),
                (
                    PickPurpose::SaveLook,
                    PickKind::File,
                    PickRequest {
                        title: "Save the look as (an existing file is replaced)".into(),
                        start: Some(looks.clone()),
                        filters: vec![toml()],
                    },
                ),
                (
                    PickPurpose::LoadLook,
                    PickKind::File,
                    PickRequest {
                        title: "Open a look".into(),
                        start: Some(looks),
                        filters: vec![toml()],
                    },
                ),
            ],
            io: None,
        }
    }

    /// The tab's tables, for their kept column widths (CONV-051).
    pub(crate) fn grids(&mut self) -> [&mut Grid; 5] {
        [
            &mut self.slots,
            &mut self.items,
            &mut self.variants,
            &mut self.clip_list.grid,
            &mut self.used.grid,
        ]
    }

    /// The ready data.
    pub(crate) fn ready(&self) -> Option<&Arc<CharacterData>> {
        match &self.data {
            DataState::Ready(data) => Some(data),
            _ => None,
        }
    }

    /// What the dialog of a look button shows.
    pub(crate) fn request(&self, purpose: PickPurpose) -> Option<(PickKind, PickRequest)> {
        self.requests
            .iter()
            .find(|(asked, ..)| *asked == purpose)
            .map(|(_, kind, request)| (*kind, request.clone()))
    }

    /// Takes a path chosen in the dialog of a look button: the field, then the save or load.
    pub(crate) fn picked(&mut self, purpose: PickPurpose, path: PathBuf, actions: &mut Vec<Action>) {
        if purpose != PickPurpose::ExportGlb {
            self.path.set_text(path.display().to_string());
        }
        match purpose {
            PickPurpose::SaveLook => actions.push(Action::Character(CharacterAction::SaveLook(path))),
            PickPurpose::LoadLook => actions.push(Action::Character(CharacterAction::LoadLook(path))),
            PickPurpose::ExportGlb => {
                self.export_path.set_text(path.display().to_string());
                actions.push(Action::Character(CharacterAction::Export));
            }
            _ => {}
        }
    }

    /// The body chosen, once the data is there: the race and class.
    pub(crate) fn body(&self) -> Option<(u16, u16)> {
        self.race.zip(self.class)
    }

    /// The look of the tab's choices (CONV-067), the items in slot order.
    pub(crate) fn look(&self) -> Option<Look> {
        let data = self.ready()?;
        let (race, class) = self.body()?;
        let mut look = Look::new(data.source.path.clone(), race, class);
        look.face = self.face;
        look.hair = self.hair;
        look.clips.clone_from(&self.clips);
        look.equip = data
            .model
            .slots
            .iter()
            .filter_map(|slot| {
                self.equipment.get(&slot.key).map(|item| Equip {
                    slot: slot.key.clone(),
                    item: *item,
                })
            })
            .collect();
        Some(look)
    }

    /// Takes the worker's data: a body is chosen when none is, and the lists are rebuilt.
    pub(crate) fn take_data(&mut self, data: Arc<CharacterData>) {
        self.data = DataState::Ready(Arc::clone(&data));
        // New data dresses again, from its own package.
        self.asked = None;
        let model = &data.model;
        let known = self
            .body()
            .is_some_and(|(race, class)| model.allowed(race, class));
        if !known {
            let first = model
                .nations
                .first()
                .map(|nation| nation.id)
                .or_else(|| model.races.first().map(|race| race.nation));
            if let Some(nation) = first {
                self.choose_nation(nation);
            }
        }
        self.equipment.retain(|_, item| model.known(*item));
        if self.slot.is_none() {
            self.slot = model.slots.first().map(|slot| slot.key.clone());
        }
        self.refresh();
    }

    /// Chooses a nation: its first race, with that race's default class.
    fn choose_nation(&mut self, nation: u8) {
        self.nation = Some(nation);
        let race = self
            .ready()
            .and_then(|data| data.model.races_of(nation).next().map(|race| race.id));
        self.race = None;
        self.class = None;
        if let Some(race) = race {
            self.choose_race(race);
        }
    }

    /// Chooses a race: its default class (else its first), hair 0 (GST-117), the face kept within its range.
    fn choose_race(&mut self, race: u16) {
        let Some(data) = self.ready().cloned() else {
            return;
        };
        let model = &data.model;
        let Some(found) = model.race(race) else {
            return;
        };
        self.nation = Some(found.nation);
        self.race = Some(race);
        let classes = model.classes_of(race);
        self.class = classes
            .iter()
            .find(|class| class.id == found.default_class)
            .or(classes.first())
            .map(|class| class.id);
        self.hair = 0;
        self.face = self.face.min(found.face_count.max(1) - 1);
    }

    /// Carries out one of the tab's actions on its own state; saving and loading go to `io`.
    pub(crate) fn apply(&mut self, action: CharacterAction) -> Option<(StatusLevel, String)> {
        let data = self.ready().cloned();
        match action {
            CharacterAction::Nation(nation) => self.choose_nation(nation),
            CharacterAction::Race(race) => self.choose_race(race),
            CharacterAction::Class(class) => {
                let allowed = data
                    .as_ref()
                    .zip(self.race)
                    .is_some_and(|(data, race)| data.model.allowed(race, class));
                if allowed {
                    self.class = Some(class);
                    // GST-117: a new class resets the hair.
                    self.hair = 0;
                }
            }
            CharacterAction::Face(face) => {
                let count = data
                    .as_ref()
                    .zip(self.race)
                    .and_then(|(data, race)| data.model.race(race).map(|race| race.face_count))
                    .unwrap_or(1);
                self.face = face.min(count.max(1) - 1);
            }
            CharacterAction::Hair(hair) => {
                let count = data
                    .as_ref()
                    .zip(self.race)
                    .and_then(|(data, race)| data.model.race(race).map(|race| race.hair_count))
                    .unwrap_or(0);
                self.hair = hair.min(count.saturating_sub(1));
            }
            CharacterAction::Equip {
                slot,
                item: Some(item),
            } => {
                let data = data?;
                let fits = data.model.slot(&slot).is_some_and(|known| {
                    data.model
                        .base_of(item)
                        .is_some_and(|base| base.slots.contains(&known.id))
                });
                if !fits || !data.model.known(item) {
                    return Some((
                        StatusLevel::Error,
                        format!("Item {item} is not worn in the slot {slot}."),
                    ));
                }
                self.equipment.insert(slot.clone(), item);
                self.slot = Some(slot);
            }
            CharacterAction::Equip { slot, item: None } => {
                self.equipment.remove(&slot);
            }
            CharacterAction::SaveLook(path) => return self.start_saving(path),
            CharacterAction::LoadLook(path) => return self.start_loading(path),
            CharacterAction::Export => return self.start_export(),
            CharacterAction::CancelExport => {
                return self.export_task.as_ref().map(|task| {
                    task.cancel();
                    (StatusLevel::Info, "Cancelling the export...".to_owned())
                });
            }
            CharacterAction::TickClip(slot) => {
                if let Some(at) = self.clips.iter().position(|clip| *clip == slot) {
                    self.clips.remove(at);
                } else {
                    self.clips.push(slot);
                }
            }
        }
        self.refresh();
        None
    }

    /// The clip slots the export writes (CONV-068): every slot with "all clips", else the ticked, else the clip shown.
    pub(crate) fn export_clips(&self) -> Vec<String> {
        let shown = self
            .status
            .as_ref()
            .map_or(self.clip.as_deref(), |status| status.slot.as_deref());
        export_clips(self.all_clips.checked, &self.clips, shown, self.clip_slots())
    }

    /// Starts the export of the dressed look on its own thread (CONV-068, CONV-050): the file field's `.glb`, and the
    /// `.blend` beside it when asked for.
    fn start_export(&mut self) -> Option<(StatusLevel, String)> {
        let refuse = |why: &str| Some((StatusLevel::Error, format!("Not exported: {why}")));
        if self.export_task.is_some() {
            return refuse("an export is still running.");
        }
        let Some(data) = self.ready().cloned() else {
            return refuse("the character data is not there yet.");
        };
        let (Some(view), DressState::Ready) = (self.view.as_ref(), &self.dress) else {
            return refuse("the look is not dressed yet.");
        };
        if let Some(why) = self.unknown_clips() {
            return refuse(&why);
        }
        let out = self.export_path.text().trim();
        if out.is_empty() {
            return refuse("choose the .glb to write.");
        }
        let given = self.blender.text().trim();
        let given = (!given.is_empty()).then(|| PathBuf::from(given));
        if given != self.blender_setting {
            // The setting of the same name (CONV-068), saved off the window's thread.
            self.blender_setting.clone_from(&given);
            let workspace = self.workspace.clone();
            let mut settings = crate::studio::Settings::read(workspace.dir());
            settings.blender.clone_from(&given);
            std::thread::spawn(move || {
                let _ = workspace.save_settings(&settings);
            });
        }
        let blend = self.with_blend.checked;
        let spec = ExportJobSpec {
            package: view.export.clone(),
            request: export::request(&view.dressing, self.export_clips()),
            out: PathBuf::from(out),
            source: data.source.path.clone(),
            blender: given.filter(|_| blend),
            search_path: blend,
            blender_timeout: blend::TIMEOUT,
        };
        let line = format!("Exporting the character to {out}...");
        self.export_task = Some(ExportTask::start(spec));
        Some((StatusLevel::Info, line))
    }

    /// Whether an export is running.
    pub(crate) fn exporting(&self) -> bool {
        self.export_task.is_some()
    }

    /// Takes the export's result once it has ended: the path written, or why not.
    pub(crate) fn poll_export(&mut self) -> Option<(StatusLevel, String)> {
        let result = self.export_task.as_mut()?.poll()?;
        self.export_task = None;
        Some(export_status(result, self.with_blend.checked))
    }

    fn start_saving(&mut self, path: PathBuf) -> Option<(StatusLevel, String)> {
        if self.io.is_some() {
            return Some((
                StatusLevel::Error,
                "A look is still being saved or loaded.".into(),
            ));
        }
        let Some(look) = self.look() else {
            return Some((
                StatusLevel::Error,
                "Not saved: choose a body once the character data is there.".into(),
            ));
        };
        self.io = Some(std::thread::spawn(move || {
            let saved = look.save(&path);
            LookIo::Saved(path, saved)
        }));
        None
    }

    fn start_loading(&mut self, path: PathBuf) -> Option<(StatusLevel, String)> {
        if self.io.is_some() {
            return Some((
                StatusLevel::Error,
                "A look is still being saved or loaded.".into(),
            ));
        }
        self.io = Some(std::thread::spawn(move || {
            let loaded = Look::load(&path).map(|look| {
                let source = std::fs::canonicalize(&look.source).ok();
                (look, source)
            });
            LookIo::Loaded(path, loaded)
        }));
        None
    }

    /// Takes a saved or loaded look; a loaded look replaces the tab's choices when the source's data can dress it.
    pub(crate) fn finish_io(&mut self, io: LookIo) -> (StatusLevel, String) {
        match io {
            LookIo::Saved(path, Ok(())) => (StatusLevel::Info, format!("Saved the look {}.", path.display())),
            LookIo::Saved(_, Err(error)) => (StatusLevel::Error, format!("Not saved: {error}")),
            LookIo::Loaded(_, Err(error)) => (StatusLevel::Error, format!("Not loaded: {error}")),
            LookIo::Loaded(path, Ok((look, source))) => {
                let Some(data) = self.ready().cloned() else {
                    return (
                        StatusLevel::Error,
                        "Not loaded: the character data of the chosen client is not there yet.".into(),
                    );
                };
                if let Err(error) = data.model.check(&look) {
                    return (StatusLevel::Error, format!("Not loaded: {error}"));
                }
                self.race = Some(look.race);
                self.class = Some(look.class);
                self.nation = data.model.race(look.race).map(|race| race.nation);
                self.face = look.face;
                self.hair = look.hair;
                self.clips = look.clips.clone();
                self.equipment = look
                    .equip
                    .iter()
                    .map(|equip| (equip.slot.clone(), equip.item))
                    .collect();
                self.refresh();
                if look.source == data.source.path || source.as_ref() == Some(&data.source.path) {
                    (StatusLevel::Info, format!("Loaded the look {}.", path.display()))
                } else {
                    (
                        StatusLevel::Warning,
                        format!(
                            "Loaded the look {}. It was made from {}; the tab shows the chosen client {}.",
                            path.display(),
                            look.source.display(),
                            data.source.path.display()
                        ),
                    )
                }
            }
        }
    }

    /// The filter of the selected slot's item list.
    pub(crate) fn filter(&self) -> ItemFilter {
        ItemFilter {
            search: self.search.text().to_owned(),
            body: self.body(),
            all: self.show_all.checked,
        }
    }

    /// Rebuilds the slot list, the selected slot's items and the worn item's variants from the model. In memory only.
    pub(crate) fn refresh(&mut self) {
        let Some(data) = self.ready().cloned() else {
            self.slot_rows = SlotRows::default();
            self.item_rows = ItemRows::default();
            self.variant_rows = VariantRows::default();
            return;
        };
        let model = &data.model;
        let body = self.body().map_or(0, |(race, class)| model.body_of(race, class));
        let worn = |key: &str| {
            self.equipment.get(key).map_or_else(String::new, |item| {
                format!("{item} {}", model.name_of(*item).unwrap_or_default())
            })
        };
        self.slot_rows = SlotRows {
            keys: model.slots.iter().map(|slot| slot.key.clone()).collect(),
            cells: model
                .slots
                .iter()
                .map(|slot| [slot.label(), worn(&slot.key)])
                .collect(),
        };
        self.slots.selected = self
            .slot
            .as_ref()
            .and_then(|key| self.slot_rows.keys.iter().position(|known| known == key));
        let Some(slot) = self.slot.as_deref().and_then(|key| model.slot(key)) else {
            self.item_rows = ItemRows::default();
            self.variant_rows = VariantRows::default();
            return;
        };
        let filter = self.filter();
        let items = model.items_for(slot.id, &filter);
        self.item_rows = ItemRows {
            numbers: items.iter().map(|item| item.id).collect(),
            cells: items
                .iter()
                .map(|item| {
                    [
                        item.id.to_string(),
                        item.name.clone(),
                        item_note(item, model.has_model(item.id, body)).to_owned(),
                    ]
                })
                .collect(),
        };
        let worn = self.equipment.get(&slot.key).copied();
        self.items.selected = worn.and_then(|item| model.base_of(item)).and_then(|base| {
            self.item_rows
                .numbers
                .iter()
                .position(|number| *number == base.id)
        });
        self.variant_rows = VariantRows {
            choices: worn
                .and_then(|item| model.base_of(item))
                .map(|base| model.variants_of(base, body))
                .unwrap_or_default(),
        };
        self.variants.selected = worn.and_then(|item| {
            self.variant_rows
                .choices
                .iter()
                .position(|choice| choice.number == item)
        });
    }

    /// The dressing of the tab's choices (ENG-165), without a clip: the body's looks row (GST-111), the face and hair
    /// numbers and the worn items by slot ID. `None` before the data and a body are there.
    pub(crate) fn dressing(&self) -> Option<Result<Dressing, LookError>> {
        let data = self.ready()?;
        Some(dressing_of(&data.model, &self.look()?))
    }

    /// Why the look is invalid by its clips (CONV-068, Q-1859): the clip slots it names that the body lacks, checked
    /// against [`Self::clip_slots`]; `None` when every clip is there or nothing is dressed yet.
    pub(crate) fn unknown_clips(&self) -> Option<String> {
        self.view.as_ref()?;
        let slots = self.clip_slots();
        let unknown: Vec<&str> = self
            .clips
            .iter()
            .filter(|clip| !slots.contains(clip))
            .map(String::as_str)
            .collect();
        (!unknown.is_empty()).then(|| {
            format!(
                "The look is invalid: it names clip slots this body lacks: {}.",
                unknown.join(", ")
            )
        })
    }

    /// The dressing worker's next request: the choices, when they changed since the last request. A clip slot the
    /// operator chose stays while the body keeps it; otherwise the clip follows the weapon's stance (CONV-066).
    pub(crate) fn dress_request(&mut self) -> Option<DressRequest> {
        let data = Arc::clone(self.ready()?);
        let dressing = match self.dressing() {
            None => {
                self.asked = None;
                return None;
            }
            Some(Err(error)) => {
                if !matches!(self.dress, DressState::Failed(_)) {
                    self.dress = DressState::Failed(error.to_string());
                }
                self.asked = None;
                return None;
            }
            Some(Ok(dressing)) => dressing,
        };
        if self.asked.as_ref() == Some(&dressing) {
            return None;
        }
        self.asked = Some(dressing.clone());
        self.dress = DressState::Dressing;
        let same_body = self
            .view
            .as_ref()
            .is_some_and(|view| view.dressing.looks == dressing.looks);
        if !same_body {
            self.clip_chosen = false;
        }
        let mut wanted = dressing;
        if self.clip_chosen {
            wanted.clip.clone_from(&self.clip);
        }
        Some(DressRequest {
            data,
            dressing: wanted,
            stance_default: !self.clip_chosen,
        })
    }

    /// Takes the dressing worker's answer: the viewport is handed the dressed subject (and its package, when it is a
    /// new one) at the preview side's next frame, and the clip controls start again from the tab's choices.
    pub(crate) fn take_dressed(
        &mut self,
        outcome: Result<Box<Dressed>, String>,
    ) -> Option<(StatusLevel, String)> {
        if cancelled(&outcome) {
            return None;
        }
        let dressed = match outcome {
            Ok(dressed) => *dressed,
            Err(why) => {
                self.dress = DressState::Failed(why.clone());
                return Some((StatusLevel::Error, format!("The look did not dress: {why}")));
            }
        };
        let subject = Subject::Dressed(dressed.dressing.clone());
        self.clip.clone_from(&dressed.dressing.clip);
        // A package the preview side has not taken yet stays pending, with the newer subject.
        self.pane_pending = Some(match (dressed.config, self.pane_pending.take()) {
            (Some(config), Some(PanePending::Open(..))) => PanePending::Open(config, subject.clone()),
            (Some(config), _) if dressed.replaces => PanePending::Replace(config, subject.clone()),
            (Some(config), _) => PanePending::Open(config, subject.clone()),
            (None, Some(PanePending::Open(config, _))) => PanePending::Open(config, subject.clone()),
            (None, Some(PanePending::Replace(config, _))) => PanePending::Replace(config, subject.clone()),
            (None, _) => PanePending::Subject(subject.clone()),
        });
        self.subject = Some(subject);
        self.status = None;
        self.viewport_slots = None;
        self.viewport_result = None;
        self.clip_commands = vec![
            ClipCommand::Play(self.playing),
            ClipCommand::Speed(self.speed),
            ClipCommand::Loop(self.looping.checked),
        ];
        let converted = dressed.converted.len();
        let warnings = dressed.report.len();
        self.view = Some(DressView {
            dressing: dressed.dressing,
            result: dressed.result,
            glows: dressed.glows,
            effects: dressed.effects,
            skeletal: dressed.skeletal,
            clip_slots: dressed.clip_slots.into_iter().map(|slot| slot.name).collect(),
            export: dressed.export,
            stance: dressed.stance,
            sources: dressed.sources,
            converted,
            report: dressed.report,
        });
        self.dress = DressState::Ready;
        // CONV-068 (Q-1859): a look's clips are checked against the body's clip slots, the list the viewport's
        // `clip_slots()` gives (the viewport's own once it shows the subject, else the shared dresser's, built the same
        // way); a clip the body lacks makes the look invalid.
        if let Some(why) = self.unknown_clips() {
            return Some((StatusLevel::Error, why));
        }
        (converted > 0).then(|| {
            let level = if warnings == 0 {
                StatusLevel::Info
            } else {
                StatusLevel::Warning
            };
            (
                level,
                format!(
                    "Dressed the look: {} converted for it, {}.",
                    counted(converted, "client file", "client files"),
                    counted(warnings, "report line", "report lines")
                ),
            )
        })
    }

    /// Hands the viewport the clip controls used since its last frame and reads back its clip slots, the clip it
    /// shows and what the dressing used. Returns the last control's error, if one failed.
    pub(crate) fn drive(&mut self, target: &mut dyn ClipTarget) -> Option<String> {
        let mut problem = None;
        for command in std::mem::take(&mut self.clip_commands) {
            let done = match &command {
                ClipCommand::Select(slot) => target.select_clip(slot.as_deref()),
                ClipCommand::Play(playing) => target.set_playing(*playing),
                ClipCommand::Seek(seconds) => target.seek(*seconds),
                ClipCommand::Speed(speed) => target.set_speed(*speed).map(|set| self.speed = set),
                ClipCommand::Loop(looping) => target.set_looping(*looping),
            };
            if let Err(error) = done {
                problem = Some(format!("The clip control did not apply: {error}"));
            }
        }
        self.status = target.clip_status();
        self.viewport_slots = Some(target.clip_slots());
        self.viewport_result = target.dressing();
        problem
    }

    /// The body's clip slots: the viewport's, else the dressing worker's.
    pub(crate) fn clip_slots(&self) -> &[String] {
        self.viewport_slots
            .as_deref()
            .or_else(|| self.view.as_ref().map(|view| view.clip_slots.as_slice()))
            .unwrap_or_default()
    }

    /// What the dressing used: the viewport's, else the dressing worker's.
    pub(crate) fn result(&self) -> Option<&DressingResult> {
        self.viewport_result
            .as_ref()
            .or_else(|| self.view.as_ref().map(|view| &view.result))
    }

    /// "What was used" (CONV-066): each part, plug, effect and visual of the dressing with its asset ID, its client
    /// file and where it came from, then each slot that shows nothing and why.
    pub(crate) fn used_lines(&self) -> Vec<String> {
        let Some(result) = self.result() else {
            return vec![match &self.dress {
                DressState::Dressing => "Dressing the look...".to_owned(),
                DressState::Failed(why) => format!("The look did not dress: {why}"),
                _ => "Nothing is dressed yet.".to_owned(),
            }];
        };
        let model = self.ready().map(|data| &data.model);
        let no_sources = BTreeMap::new();
        let sources = self.view.as_ref().map_or(&no_sources, |view| &view.sources);
        let from = |asset: &str| {
            sources
                .get(asset)
                .map_or_else(String::new, |source| format!(" from {source}"))
        };
        let origin = |origin: &Origin| origin_text(model, origin);
        let mut lines = Vec::new();
        if let Some(character) = &result.character {
            lines.push(format!("Character: {character} (looks row {})", result.looks));
        }
        for part in &result.parts {
            lines.push(format!(
                "Part {}: {}{}, {}{}",
                part.slot,
                part.asset,
                from(part.asset.as_str()),
                origin(&part.origin),
                if part.in_package {
                    ""
                } else {
                    "; not in the package, so the slot's default part is drawn"
                }
            ));
        }
        for plug in &result.plugs {
            lines.push(format!(
                "Plug {}: {}{}, {}{}{}{}",
                plug.slot,
                plug.asset,
                from(plug.asset.as_str()),
                origin(&plug.origin),
                plug.joint
                    .map_or_else(String::new, |joint| format!(", on joint {joint}")),
                // CHR-035 (51b §5.6): a skeletal plug's character and how many clip map rows it has.
                plug.skeletal
                    .as_ref()
                    .map_or_else(String::new, |skeletal| format!(
                        ", carrying {} ({} clip map rows)",
                        skeletal.character,
                        skeletal.clip_map.len()
                    )),
                if plug.in_package {
                    ""
                } else {
                    "; not in the package"
                }
            ));
        }
        for effect in &result.effects {
            lines.push(format!(
                "Effect: {}{}, {}{}",
                effect.asset,
                from(effect.asset.as_str()),
                origin(&effect.origin),
                if effect.gated {
                    ", while the weapon's effects are on"
                } else {
                    ""
                }
            ));
        }
        for visual in &result.visuals {
            let mut parts = Vec::new();
            parts.extend(visual.glow_effect.map(|glow| format!("glow effect {glow}")));
            parts.extend(
                visual
                    .trail_colour
                    .map(|[r, g, b, a]| format!("trail colour {r} {g} {b} {a}")),
            );
            parts.extend(visual.hit_effect.map(|hit| format!("hit effect {hit}")));
            lines.push(format!(
                "Visual of the {} hand: {}{}, {}",
                visual.hand.plug_slot(),
                if parts.is_empty() {
                    "none".to_owned()
                } else {
                    parts.join(", ")
                },
                visual
                    .plug
                    .as_ref()
                    .map_or_else(String::new, |plug| format!(" on {plug}")),
                origin(&visual.origin)
            ));
        }
        // FXR-085 (Q-1877): a hand's glow that cannot load, as the dressing found it; the plug draws without it.
        for glow in &result.unloadable_glows {
            lines.push(format!(
                "Glow effect {} of the {} hand not drawn: {} {}",
                glow.glow_effect,
                glow.hand.plug_slot(),
                glow.asset,
                glow.reason
            ));
        }
        // 51e §4: each hand item's weapon effect, its glow and bundles with their files, or why it draws nothing.
        for effect in self.view.iter().flat_map(|view| &view.effects) {
            let bundles: Vec<String> = effect
                .bundles
                .iter()
                .map(|bundle| {
                    format!(
                        "{} {} {}{}{}",
                        bundle.role,
                        bundle.row,
                        bundle.asset.as_deref().unwrap_or("(none)"),
                        bundle
                            .file
                            .as_ref()
                            .map_or_else(String::new, |file| format!(" from {file}")),
                        bundle
                            .missing
                            .as_ref()
                            .map_or_else(String::new, |why| format!(" ({why})"))
                    )
                })
                .collect();
            lines.push(format!(
                "Weapon effect {} of the {} hand (item {}, its {} row): {}{}{}",
                effect.effect,
                effect.hand.plug_slot(),
                effect.item.1,
                effect.named_by,
                effect
                    .glow
                    .as_ref()
                    .map_or_else(|| "no glow".to_owned(), |glow| format!("glow {glow}")),
                if bundles.is_empty() {
                    String::new()
                } else {
                    format!(", {}", bundles.join(", "))
                },
                effect
                    .nothing
                    .as_ref()
                    .map_or_else(String::new, |why| format!("; {why}"))
            ));
        }
        for glow in self.view.iter().flat_map(|view| &view.glows) {
            lines.push(format!(
                "Glow of the {} {}: {} (51b §8.1){}",
                glow.slot,
                if glow.plug { "plug" } else { "part" },
                glow.band.label(),
                glow.item
                    .map_or_else(String::new, |(_, item)| format!(", item {item}"))
            ));
        }
        for left in self.view.iter().flat_map(|view| &view.skeletal) {
            lines.push(format!("Empty {}: {}", slot_key(model, left.slot), left.reason()));
        }
        for empty in &result.empty {
            let slot = match &empty.slot {
                SlotName::Equipment(id) => slot_key(model, *id),
                SlotName::Part(name) => format!("part {name}"),
            };
            let reason = match (&empty.slot, &empty.reason) {
                // Q-1862: the client draws nothing for an item worn in the back slot; its back plug is only ever a
                // clan cloak.
                (SlotName::Equipment(id), EmptyReason::NotDrawn { item }) if is_back_slot(model, *id) => {
                    format!("the client draws no worn cloak; only clan cloaks show (item {item})")
                }
                (_, reason) => reason_text(model, reason),
            };
            lines.push(format!("Empty {slot}: {reason}"));
        }
        // The dressing's report: its conversion's lines and its loads' warnings (ENG-164).
        if let Some(view) = &self.view {
            lines.extend(view.report.iter().map(|line| format!("Report: {line}")));
        }
        lines
    }

    /// The clip controls (ENG-165): play, pause, the rest pose and loop; slower and faster; the time bar, which moves
    /// the clip; and the clip slots, of which a click shows one.
    fn show_clips(&mut self, ui: &mut Ui<'_>, rows: &mut Rows) {
        let shown = self.subject.is_some();
        let clip = self
            .status
            .as_ref()
            .map_or(self.clip.clone(), |status| status.slot.clone());
        label(
            ui,
            rows.next(),
            &match &clip {
                Some(slot) => format!("Animation: {slot}"),
                None => "Animation: the rest pose".to_owned(),
            },
        );
        let [play, pause, rest, looping, _] = cells(ui, rows.next(), [70.0, 70.0, 100.0, 80.0, 0.0]);
        self.play.enabled = shown && !self.playing;
        if self.play.show(ui, play) {
            self.playing = true;
            self.clip_commands.push(ClipCommand::Play(true));
        }
        self.pause.enabled = shown && self.playing;
        if self.pause.show(ui, pause) {
            self.playing = false;
            self.clip_commands.push(ClipCommand::Play(false));
        }
        self.rest.enabled = shown && clip.is_some();
        if self.rest.show(ui, rest) {
            self.choose_clip(None);
        }
        self.looping.enabled = shown;
        if let Some(looping) = self.looping.show(ui, looping) {
            self.clip_commands.push(ClipCommand::Loop(looping));
        }
        let [slower, faster, speed] = cells(ui, rows.next(), [80.0, 80.0, 0.0]);
        self.clip_rects = [play, pause, rest, looping, slower, faster];
        self.slower.enabled = shown && self.speed > SPEEDS[0];
        if self.slower.show(ui, slower) {
            self.speed = (self.speed / 2.0).max(SPEEDS[0]);
            self.clip_commands.push(ClipCommand::Speed(self.speed));
        }
        self.faster.enabled = shown && self.speed < SPEEDS[1];
        if self.faster.show(ui, faster) {
            self.speed = (self.speed * 2.0).min(SPEEDS[1]);
            self.clip_commands.push(ClipCommand::Speed(self.speed));
        }
        let timing = self
            .status
            .as_ref()
            .and_then(|status| status.time.zip(status.length));
        note(
            ui,
            speed,
            &match timing {
                Some((time, length)) => format!("Speed {:.2}, {time:.2} of {length:.2} s", self.speed),
                None => format!("Speed {:.2}", self.speed),
            },
        );
        // The time bar: a press or a drag on it moves the clip there.
        let bar = rows.next();
        self.time_rect = bar;
        let colours = ui.theme().colours;
        let border = ui.px(1.0);
        ui.painter().fill(bar, colours.background);
        if let Some((time, length)) = timing.filter(|(_, length)| *length > 0.0) {
            let done = Rect {
                w: bar.w * (time / length).clamp(0.0, 1.0),
                ..bar
            };
            ui.painter().fill(done, colours.accent);
            let input = ui.input();
            if (input.left.press || input.left.held)
                && ui.hovered(bar)
                && let Some([x, _]) = ui.pointer()
            {
                let at = ((x - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0) * length;
                self.clip_commands.push(ClipCommand::Seek(at));
            }
        }
        ui.painter().outline(bar, border, colours.border);
        // The clip slots: the weapon's stance is marked.
        let stance = self.view.as_ref().and_then(|view| view.stance.clone());
        let slots = self.clip_slots().to_vec();
        self.clip_list.items = if slots.is_empty() {
            vec![if shown {
                "The body has no clip slots: it shows its rest pose.".to_owned()
            } else {
                "The clip slots come with the dressed character.".to_owned()
            }]
        } else {
            slots
                .iter()
                .map(|slot| {
                    if stance.as_ref() == Some(slot) {
                        format!("{slot} (the weapon's stance)")
                    } else {
                        slot.clone()
                    }
                })
                .collect()
        };
        self.clip_list.grid.selected = clip
            .as_ref()
            .and_then(|clip| slots.iter().position(|slot| slot == clip));
        let list = rows.take(4.0 * ui.px(ui.theme().metrics.row_height));
        let response = self.clip_list.show(ui, list);
        if let Some(row) = response.selected
            && let Some(slot) = slots.get(row)
        {
            self.choose_clip(Some(slot.clone()));
        }
        let exported = if self.clips.is_empty() {
            "The look exports the clip shown.".to_owned()
        } else {
            format!("The look exports: {}", self.clips.join(", "))
        };
        note(ui, rows.next(), &exported);
    }

    /// The export (CONV-068): the `.glb` file, the clips to export ticked in a list ("all clips" ticks every slot),
    /// the `.blend` switch and Blender program, Export and Cancel.
    fn show_export(
        &mut self,
        ui: &mut Ui<'_>,
        rows: &mut Rows,
        has_data: bool,
        picking: Picking,
        actions: &mut Vec<Action>,
    ) {
        label(ui, rows.next(), "Export");
        let (path, [pick]) = right_cells(ui, rows.next(), [110.0]);
        self.export_path.show(ui, path);
        let dressed = has_data && matches!(self.dress, DressState::Ready) && self.view.is_some();
        let running = self.export_task.is_some();
        self.pick_export.enabled = picking == Picking::Ready && dressed && !running;
        if self.pick_export.show(ui, pick) {
            actions.push(Action::Pick(PickPurpose::ExportGlb));
        }
        let [all, blend, export, cancel] = cells(ui, rows.next(), [90.0, 100.0, 80.0, 0.0]);
        self.all_clips.show(ui, all);
        self.with_blend.show(ui, blend);
        self.export.enabled = dressed && !running && !self.export_path.text().trim().is_empty();
        self.export_rects = [export, cancel];
        if self.export.show(ui, export) {
            actions.push(Action::Character(CharacterAction::Export));
        }
        self.cancel_export.enabled = running;
        if self.cancel_export.show(ui, cancel) {
            actions.push(Action::Character(CharacterAction::CancelExport));
        }
        if self.with_blend.checked {
            self.blender.show(ui, rows.next());
        }
        let slots = self.clip_slots().to_vec();
        let exported = self.export_clips();
        self.export_list.items = slots
            .iter()
            .map(|slot| {
                let tick = if exported.contains(slot) { "[x]" } else { "[ ]" };
                format!("{tick} {slot}")
            })
            .collect();
        let list = rows.take(3.0 * ui.px(ui.theme().metrics.row_height));
        let response = self.export_list.show(ui, list);
        if let Some(row) = response.selected
            && let Some(slot) = slots.get(row)
            && !self.all_clips.checked
        {
            actions.push(Action::Character(CharacterAction::TickClip(slot.clone())));
        }
        self.export_list.grid.selected = None;
    }

    /// Shows a clip slot, or the rest pose, as the operator chose.
    pub(crate) fn choose_clip(&mut self, slot: Option<String>) {
        self.clip_chosen = true;
        self.clip.clone_from(&slot);
        self.clip_commands.push(ClipCommand::Select(slot));
    }

    /// The preview side while the tab is selected: the viewport with the dressed subject of the tab's choices
    /// (ENG-165). It takes the clip controls used and reads back the clip it shows; nothing here waits.
    pub(crate) fn show_viewport(&mut self, ui: &mut Ui<'_>, rect: Rect, actions: &mut Vec<Action>) {
        let panel = ui.theme().colours.panel;
        ui.painter().fill(rect, panel);
        let rect = rect.shrink(ui.px(ui.theme().metrics.padding));
        let mut rows = Rows::new(ui, rect);
        let title = rows.next();
        let id = *self
            .viewport
            .get_or_insert_with(|| ui.viewports().add(Box::new(PreviewPane::new())));
        let mut problem = None;
        let mut loading = false;
        if let Some(pane) = ui.viewports().get_mut::<PreviewPane>(id) {
            // ENG-164: what the viewport's own loads warned of goes to the dressing's report.
            let late = pane.take_warnings();
            if let Some(view) = &mut self.view {
                view.report.extend(
                    late.into_iter()
                        .filter(|warning| !warning.contains(": missing string ")),
                );
            }
            match self.pane_pending.take() {
                Some(PanePending::Open(config, subject)) => pane.open(Ok(config), subject),
                Some(PanePending::Replace(config, subject)) => pane.replace(config, subject),
                Some(PanePending::Subject(subject)) => pane.set_subject(subject),
                None => {}
            }
            loading = pane.loading();
            problem = pane.problem();
            if let Some(viewport) = pane.viewport_mut()
                && *viewport.state() == ViewportState::Ready
                && !loading
                && viewport.subject() == self.subject.as_ref()
                && let Some(why) = self.drive(viewport)
            {
                actions.push(Action::PreviewStatus(StatusLevel::Error, why));
            }
        }
        let text = match (&self.dress, loading) {
            (DressState::None, _) => "Character: choose a body on the Character tab.".to_owned(),
            (DressState::Dressing, _) => "Character: dressing the look...".to_owned(),
            (DressState::Failed(why), _) => format!("Character: the look did not dress: {why}"),
            (DressState::Ready, true) => "Character: loading the dressed character...".to_owned(),
            (DressState::Ready, false) => match self.view.as_ref() {
                Some(view) => format!("Character: looks row {}", view.dressing.looks),
                None => "Character".to_owned(),
            },
        };
        label(ui, title, &text);
        let rest = rows.rest();
        if self.subject.is_some() {
            let (view, below) = match &problem {
                Some(_) => rest.split_top((rest.h - ui.px(ui.theme().metrics.row_height)).max(0.0)),
                None => (rest, Rect::from_size(0.0, 0.0)),
            };
            ui.viewport(id, view);
            if let Some(problem) = problem {
                label(ui, below, &format!("Not drawn: {problem}"));
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        rect: Rect,
        studio: &Studio,
        picking: Picking,
        actions: &mut Vec<Action>,
    ) {
        self.opened = true;
        let gap = ui.px(ui.theme().metrics.padding);
        let (left, right) = rect.split_left((rect.w * 0.46).max(0.0));
        let right = right.split_left(gap.min(right.w)).1;
        let data = self.ready().cloned();

        // The left column: the data, the viewport area, the body, the clips, what was used and the look.
        let mut rows = Rows::new(ui, left);
        let status = match &self.data {
            DataState::None => client_hint(studio),
            DataState::Converting(source) => {
                format!("Converting the character data of {source}: its tables, whole, once per source...")
            }
            DataState::Ready(data) => format!(
                "Character data of {}{}: {}, {}{}.{}",
                data.source.id,
                data.server
                    .as_ref()
                    .map_or_else(String::new, |server| format!(" with {}'s items", server.id)),
                counted(data.model.races.len(), "race", "races"),
                counted(data.model.items().len(), "item", "items"),
                if data.reused {
                    ", kept in the workspace"
                } else {
                    ""
                },
                data.warnings
                    .iter()
                    .map(|warning| format!(" Warning: {warning}."))
                    .collect::<String>()
            ),
            DataState::Failed(source, why) => {
                format!("The character data of {source} did not convert: {why}")
            }
        };
        note(ui, rows.next(), &status);
        let dressing = match (&self.dress, &self.view) {
            (DressState::None, _) => "Choose a body to dress it.".to_owned(),
            (DressState::Dressing, _) => "Dressing the look...".to_owned(),
            (DressState::Failed(why), _) => format!("The look did not dress: {why}"),
            (DressState::Ready, Some(view)) => format!(
                "Dressed: looks row {}, {}, {}, {} ({} converted for it); shown on the preview side.",
                view.dressing.looks,
                counted(view.result.parts.len(), "part", "parts"),
                counted(view.result.plugs.len(), "plug", "plugs"),
                counted(view.result.effects.len(), "effect", "effects"),
                counted(view.converted, "file", "files")
            ),
            (DressState::Ready, None) => String::new(),
        };
        note(ui, rows.next(), &dressing);

        label(ui, rows.next(), "Body");
        let [nation, race, class] = cells(ui, rows.next(), [150.0, 160.0, 0.0]);
        let model = data.as_ref().map(|data| &data.model);
        let nation_name = model
            .zip(self.nation)
            .and_then(|(model, id)| model.nation(id).map(|nation| nation.name.clone()));
        let race_name = model
            .zip(self.race)
            .and_then(|(model, id)| model.race(id).map(|race| race.name.clone()));
        let class_name = model
            .zip(self.class)
            .and_then(|(model, id)| model.class(id).map(|class| class.name.clone()));
        self.nation_button.label = nation_name.unwrap_or_else(|| "Nation".into());
        self.race_button.label = race_name.unwrap_or_else(|| "Race".into());
        self.class_button.label = class_name.unwrap_or_else(|| "Class".into());
        for button in [
            &mut self.nation_button,
            &mut self.race_button,
            &mut self.class_button,
        ] {
            button.enabled = model.is_some();
        }
        if self.nation_button.show(ui, nation)
            && let Some(model) = model
        {
            let ids: Vec<u8> = model.nations.iter().map(|nation| nation.id).collect();
            if let Some(next) = next_of(&ids, self.nation) {
                push(actions, CharacterAction::Nation(next));
            }
        }
        self.race_rect = race;
        if self.race_button.show(ui, race)
            && let (Some(model), Some(nation)) = (model, self.nation)
        {
            let ids: Vec<u16> = model.races_of(nation).map(|race| race.id).collect();
            if let Some(next) = next_of(&ids, self.race) {
                push(actions, CharacterAction::Race(next));
            }
        }
        if self.class_button.show(ui, class)
            && let (Some(model), Some(race)) = (model, self.race)
        {
            let ids: Vec<u16> = model.classes_of(race).iter().map(|class| class.id).collect();
            if let Some(next) = next_of(&ids, self.class) {
                push(actions, CharacterAction::Class(next));
            }
        }
        let counts = model
            .zip(self.race)
            .and_then(|(model, race)| model.race(race))
            .map_or((1, 0), |race| (race.face_count.max(1), race.hair_count));
        let [face_name, face_less, face_more, hair_name, hair_less, hair_more] =
            cells(ui, rows.next(), [110.0, 30.0, 30.0, 110.0, 30.0, 30.0]);
        label(
            ui,
            face_name,
            &format!("Face {} of 0-{}", self.face, counts.0 - 1),
        );
        self.face_less.enabled = model.is_some() && self.face > 0;
        self.face_more.enabled = model.is_some() && self.face + 1 < counts.0;
        if self.face_less.show(ui, face_less) {
            push(actions, CharacterAction::Face(self.face.saturating_sub(1)));
        }
        if self.face_more.show(ui, face_more) {
            push(actions, CharacterAction::Face(self.face + 1));
        }
        label(
            ui,
            hair_name,
            &if counts.1 == 0 {
                "Hair: none offered".to_owned()
            } else {
                format!("Hair {} of 0-{}", self.hair, counts.1 - 1)
            },
        );
        self.hair_less.enabled = model.is_some() && self.hair > 0;
        self.hair_more.enabled = model.is_some() && self.hair + 1 < counts.1;
        if self.hair_less.show(ui, hair_less) {
            push(actions, CharacterAction::Hair(self.hair.saturating_sub(1)));
        }
        if self.hair_more.show(ui, hair_more) {
            push(actions, CharacterAction::Hair(self.hair + 1));
        }

        // The clips (ENG-165): the body's clip slots, played, paused, moved, sped and looped on the viewport.
        self.show_clips(ui, &mut rows);

        // What was used: the dressing's result (ENG-165).
        self.used.items = self.used_lines();
        let used = rows.take(4.0 * ui.px(ui.theme().metrics.row_height));
        self.used.show(ui, used);

        // The look file, and the export.
        label(ui, rows.next(), "Look");
        let (path, [save_as, open]) = right_cells(ui, rows.next(), [100.0, 90.0]);
        self.path.show(ui, path);
        let ready = picking == Picking::Ready;
        self.pick_save.enabled = ready && data.is_some();
        if self.pick_save.show(ui, save_as) {
            actions.push(Action::Pick(PickPurpose::SaveLook));
        }
        self.pick_load.enabled = ready;
        if self.pick_load.show(ui, open) {
            actions.push(Action::Pick(PickPurpose::LoadLook));
        }
        let look_path = {
            let text = self.path.text().trim();
            (!text.is_empty()).then(|| PathBuf::from(text))
        };
        let [save, load] = cells(ui, rows.next(), [70.0, 70.0]);
        self.save.enabled = look_path.is_some() && data.is_some() && self.io.is_none();
        self.load.enabled = look_path.is_some() && self.io.is_none();
        if self.save.show(ui, save)
            && let Some(path) = &look_path
        {
            actions.push(Action::Character(CharacterAction::SaveLook(path.clone())));
        }
        if self.load.show(ui, load)
            && let Some(path) = look_path
        {
            actions.push(Action::Character(CharacterAction::LoadLook(path)));
        }
        self.show_export(ui, &mut rows, data.is_some(), picking, actions);

        // The right column: the slots and the selected slot's picker.
        let mut rows = Rows::new(ui, right);
        label(ui, rows.next(), "Equipment");
        let slots = rows.take(6.0 * ui.px(ui.theme().metrics.row_height));
        let response = self.slots.show(ui, slots, &mut self.slot_rows);
        let mut changed = false;
        if let Some(row) = response.selected
            && let Some(key) = self.slot_rows.keys.get(row)
        {
            self.slot = Some(key.clone());
            changed = true;
        }
        let slot = self.slot.clone();
        let (worn, [take_off]) = right_cells(ui, rows.next(), [90.0]);
        let worn_item = slot.as_ref().and_then(|key| self.equipment.get(key)).copied();
        note(
            ui,
            worn,
            &match (&slot, worn_item) {
                (Some(key), Some(item)) => format!("{key}: {item}"),
                (Some(key), None) => format!("{key}: nothing worn"),
                (None, _) => "Choose a slot.".to_owned(),
            },
        );
        self.take_off.enabled = worn_item.is_some();
        if self.take_off.show(ui, take_off)
            && let Some(key) = &slot
        {
            push_equip(actions, key, None);
        }
        let (search, [all]) = right_cells(ui, rows.next(), [100.0]);
        changed |= self.search.show(ui, search).changed;
        changed |= self.show_all.show(ui, all).is_some();
        if changed {
            self.refresh();
        }
        let shown = self.item_rows.numbers.len();
        note(
            ui,
            rows.next(),
            &format!(
                "{}{}",
                counted(shown, "item", "items"),
                if self.show_all.checked || self.body().is_none() {
                    ""
                } else {
                    " the body may wear"
                }
            ),
        );
        let height = rows.rest().h;
        let items = rows.take((height * 0.6).max(0.0));
        let response = self.items.show(ui, items, &mut self.item_rows);
        if let (Some(row), Some(key)) = (response.selected, &slot)
            && let Some(number) = self.item_rows.numbers.get(row)
        {
            push_equip(actions, key, Some(*number));
        }
        label(
            ui,
            rows.next(),
            if self.variant_rows.choices.is_empty() {
                "Upgrade: the worn item has no variants"
            } else {
                "Upgrade"
            },
        );
        let response = self.variants.show(ui, rows.rest(), &mut self.variant_rows);
        if let (Some(row), Some(key)) = (response.selected, &slot)
            && let Some(choice) = self.variant_rows.choices.get(row)
        {
            push_equip(actions, key, Some(choice.number));
        }
    }
}

fn push(actions: &mut Vec<Action>, action: CharacterAction) {
    actions.push(Action::Character(action));
}

fn push_equip(actions: &mut Vec<Action>, slot: &str, item: Option<u32>) {
    actions.push(Action::Character(CharacterAction::Equip {
        slot: slot.to_owned(),
        item,
    }));
}

/// The value after `current` in `values`, wrapping to the first.
fn next_of<T: Copy + PartialEq>(values: &[T], current: Option<T>) -> Option<T> {
    let at = current.and_then(|current| values.iter().position(|value| *value == current));
    match at {
        Some(at) => values.get((at + 1) % values.len()).copied(),
        None => values.first().copied(),
    }
}

/// What the tab says before it has data.
fn client_hint(studio: &Studio) -> String {
    match studio.choices().client() {
        Err(error) => error.to_string(),
        Ok(None) => "Choose a client source first (Choices).".to_owned(),
        Ok(Some(id)) if studio.scan_of(id).is_none() => format!("Scan {id} first (Sources)."),
        Ok(Some(id)) => format!("The character data of {id} is next."),
    }
}

/// The data a finished worker request gives the tab.
pub(crate) fn finished_state(
    source: &str,
    outcome: Result<Arc<CharacterData>, DataError>,
) -> Option<DataState> {
    match outcome {
        Ok(data) => Some(DataState::Ready(data)),
        Err(DataError::Cancelled) => None,
        Err(DataError::Failed(why)) => Some(DataState::Failed(source.to_owned(), why)),
    }
}

/// An equipment slot's key, by its ID.
fn slot_key(model: Option<&CharacterModel>, id: u8) -> String {
    model
        .and_then(|model| model.slots.iter().find(|slot| slot.id == id))
        .map_or_else(|| format!("slot {id}"), |slot| slot.key.clone())
}

/// Whether the equipment slot `id` is ITM-076's back slot (the client's cloak slot).
fn is_back_slot(model: Option<&CharacterModel>, id: u8) -> bool {
    model.is_some_and(|model| model.slots.iter().any(|slot| slot.id == id && slot.is_back()))
}

/// Where a chosen asset came from, as "what was used" says it.
fn origin_text(model: Option<&CharacterModel>, origin: &Origin) -> String {
    match origin {
        Origin::Character => "the character's own".to_owned(),
        Origin::Looks => "the looks row's".to_owned(),
        Origin::Face(face) => format!("face {face}"),
        Origin::Hair(hair) => format!("hair {hair}"),
        Origin::Item { slot, item } => format!("item {item} in {}", slot_key(model, *slot)),
    }
}

/// Why a slot shows nothing, as "what was used" says it.
fn reason_text(model: Option<&CharacterModel>, reason: &EmptyReason) -> String {
    match reason {
        EmptyReason::UnknownItem { item } => {
            format!("item {item} is not in the item tables, so it is skipped")
        }
        EmptyReason::UnknownSlot { item } => format!("not an equipment slot, so item {item} is skipped"),
        EmptyReason::Superseded { item } => format!("item {item} is replaced by a later item of the slot"),
        EmptyReason::NotDrawn { item } => format!("the slot's role is not drawn (item {item})"),
        EmptyReason::NoModel { item } => format!("item {item} has no model"),
        EmptyReason::NoLook {
            item,
            model: look,
            body,
        } => {
            format!("item {item}: no item look for model {look} on body {body}")
        }
        EmptyReason::NoAsset { item } => format!("item {item}: its look gives no part or plug for the slot"),
        EmptyReason::Covered { item, by } => {
            format!("item {item} is covered by {}", origin_text(model, by))
        }
        EmptyReason::Hidden { item, by } => match item {
            Some(item) => format!("item {item} is hidden by {}", origin_text(model, by)),
            None => format!("hidden by {}", origin_text(model, by)),
        },
        EmptyReason::Replaced { item, by } => {
            format!("item {item} is replaced by {}", origin_text(model, by))
        }
        EmptyReason::Appearance { number } => format!("the appearance number {number} leaves it empty"),
    }
}

/// The status line of an ended export: the files written, or why not.
fn export_status(result: Result<Exported, ExportFailure>, asked_blend: bool) -> (StatusLevel, String) {
    match result {
        Ok(Exported { glb, bytes, blend }) => match blend {
            Some(Ok(blend)) => (
                StatusLevel::Info,
                format!(
                    "Exported {} ({bytes} bytes) and {}.",
                    glb.display(),
                    blend.display()
                ),
            ),
            Some(Err(failure)) => (
                StatusLevel::Warning,
                format!(
                    "Exported {} ({bytes} bytes); the .blend was not saved: {failure}",
                    glb.display()
                ),
            ),
            None if asked_blend => (
                StatusLevel::Warning,
                format!(
                    "Exported {} ({bytes} bytes); no Blender program was found for the .blend.",
                    glb.display()
                ),
            ),
            None => (
                StatusLevel::Info,
                format!("Exported {} ({bytes} bytes).", glb.display()),
            ),
        },
        Err(ExportFailure::Cancelled) => (StatusLevel::Warning, "The export was cancelled.".into()),
        Err(failure) => (StatusLevel::Error, format!("Not exported: {failure}")),
    }
}
