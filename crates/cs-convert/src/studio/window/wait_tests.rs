//! CONV-050 (Q-1829): the window never waits. The dialog, previews and scans run off the window's thread; previews
//! have their own worker, the newest request wins and a request can be cancelled; while a preview converts, the scan
//! pool keeps two cores free. T-CONV-11 checks the window's frames and a preview's time on the stock client.
//!
//! There is no display or GPU here: a frame is the window's own work on its thread (taking the workers' results,
//! laying out and drawing every widget into a draw list, carrying out the actions), timed around `ToolApp::frame` as
//! the window's own frame timer times it. Presenting the frame on a GPU is not part of it.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use cs_tool_shell::{Context, HeadlessPlatform, PickRequest, Picker, Theme, ToolApp};
use cs_ui::{draw::UiDrawList, input::UiInput};

use super::*;
use crate::{
    sharing::{Gate, limit_beside_preview},
    studio::{
        preview::{self as previews, PreviewWorker},
        tests::fingerprinted_client,
    },
};

/// Frames drawn without a display.
struct Headless {
    context: Context,
    platform: HeadlessPlatform,
}

impl Headless {
    fn new() -> Self {
        Self {
            context: Context::new(Theme::neutral()).unwrap(),
            platform: HeadlessPlatform::default(),
        }
    }

    /// Draws one frame of `tab` and returns the frame's own time on this thread.
    fn frame(&mut self, window: &mut StudioWindow, tab: usize) -> Duration {
        window.tabs.selected = tab;
        let mut list = UiDrawList::default();
        let before = window.frame_times().frames;
        self.context.frame(
            &mut list,
            &UiInput::default(),
            [1280.0, 800.0],
            1.0,
            &mut self.platform,
            |ui| window.frame(ui),
        );
        assert_eq!(window.frame_times().frames, before + 1);
        window.frame_times().last
    }
}

/// A stand-in for the desktop portal: the dialog stays open until the test answers it, and records the thread it
/// ran on. It gives up after [`ANSWER_LIMIT`], so a dialog run on the window's thread fails the test, not hangs it.
struct Answered {
    answers: mpsc::Receiver<Option<PathBuf>>,
    ran_on: Arc<Mutex<Vec<std::thread::ThreadId>>>,
}

const ANSWER_LIMIT: Duration = Duration::from_secs(30);

impl Answered {
    fn answer(&mut self) -> Option<PathBuf> {
        self.ran_on.lock().unwrap().push(std::thread::current().id());
        self.answers.recv_timeout(ANSWER_LIMIT).ok().flatten()
    }
}

impl Picker for Answered {
    fn pick_folder(&mut self, _: &PickRequest) -> Option<PathBuf> {
        self.answer()
    }

    fn pick_file(&mut self, _: &PickRequest) -> Option<PathBuf> {
        self.answer()
    }
}

/// A stand-in for the desktop portal: the dialog stays open for a while, as an operator browsing would keep it, then
/// gives its answer.
struct Held {
    open_for: Duration,
    answer: Option<PathBuf>,
}

impl Picker for Held {
    fn pick_folder(&mut self, _: &PickRequest) -> Option<PathBuf> {
        std::thread::sleep(self.open_for);
        self.answer.clone()
    }

    fn pick_file(&mut self, _: &PickRequest) -> Option<PathBuf> {
        std::thread::sleep(self.open_for);
        self.answer.clone()
    }
}

fn workspace(root: &Path) -> Workspace {
    Workspace::open(&root.join("workspace")).unwrap()
}

fn registry() -> Arc<Registry> {
    Arc::new(crate::stock_registry().unwrap())
}

/// Frames until `done` holds, at most `limit` long; returns the frames' longest time.
fn frames_until(
    headless: &mut Headless,
    window: &mut StudioWindow,
    limit: Duration,
    mut done: impl FnMut(&StudioWindow) -> bool,
) -> Duration {
    let started = Instant::now();
    let mut worst = Duration::ZERO;
    while !done(window) {
        assert!(started.elapsed() < limit, "{}", window.status.text());
        worst = worst.max(headless.frame(window, 0));
        std::thread::sleep(Duration::from_millis(5));
    }
    worst
}

/// CONV-050, CONV-051: the dialog runs on a thread of its own. While it is open the window keeps drawing, its pick
/// buttons are disabled, and a chosen client folder is added and scanned at once.
#[test]
fn conv_050_the_dialog_runs_off_the_window_thread() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());
    let mut headless = Headless::new();
    let (answer, answers) = mpsc::channel();
    let ran_on = Arc::new(Mutex::new(Vec::new()));
    window.set_picker(Box::new(Answered {
        answers,
        ran_on: Arc::clone(&ran_on),
    }));
    assert_eq!(window.picking(), Picking::Ready);

    // While the dialog waits for an answer the test has not sent, the window keeps drawing: a frame that waited on it
    // would not return before `ANSWER_LIMIT`, and the dialog would then be closed. The frames' times are not asserted:
    // on a loaded host a frame can pass the budget without waiting on anything.
    window.apply(Action::Pick(PickPurpose::Client));
    assert!(window.picker_open());
    for _ in 0..5 {
        headless.frame(&mut window, 0);
        assert!(window.picker_open());
    }
    let started = Instant::now();
    while ran_on.lock().unwrap().is_empty() {
        assert!(started.elapsed() < ANSWER_LIMIT, "the dialog never ran");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !ran_on.lock().unwrap().contains(&std::thread::current().id()),
        "the dialog ran on the window's thread"
    );
    window.apply(Action::Pick(PickPurpose::ServerFolder));
    assert!(
        window.status.text().contains("already open"),
        "{}",
        window.status.text()
    );

    answer.send(Some(client)).unwrap();
    frames_until(&mut headless, &mut window, Duration::from_secs(30), |window| {
        !window.picker_open() && !window.studio.sources().is_empty()
    });
    assert_eq!(window.picking(), Picking::Ready);
    assert!(window.scanning(), "{}", window.status.text());
    window.wait_for_scan();
    let id = &window.studio.sources()[0].id;
    assert_eq!(window.scan_states[id], ScanState::Scanned);
    assert!(!window.catalogue.entries().is_empty());

    // A cancelled dialog changes nothing.
    window.apply(Action::Pick(PickPurpose::Output));
    answer.send(None).unwrap();
    frames_until(&mut headless, &mut window, Duration::from_secs(30), |window| {
        !window.picker_open()
    });
    assert_eq!(window.recipe.out.text(), "");
    assert_eq!(window.studio.sources().len(), 1);
}

/// CONV-050, CONV-051 (Q-1831): a typed path is checked off the window's thread. One that exists is added and scanned
/// at once; a missing one is refused with a message and adds nothing.
#[test]
fn conv_050_a_typed_path_is_checked_then_scanned() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());

    let missing = temp.path().join("no such folder");
    window.apply(Action::AddSource(SourceKind::Client, missing));
    assert!(window.studio.sources().is_empty());
    window.wait_for_work();
    assert!(window.studio.sources().is_empty());
    assert!(!window.scanning());
    assert_eq!(window.status.level(), cs_tool_shell::StatusLevel::Error);
    assert!(
        window.status.text().starts_with("Not added:") && window.status.text().contains("does not exist"),
        "{}",
        window.status.text()
    );

    window.apply(Action::AddSource(SourceKind::Client, client));
    // Checking the path happens off the window's thread: nothing is added in the frame that asked.
    assert!(window.studio.sources().is_empty());
    window.wait_for_work();
    assert_eq!(window.studio.sources().len(), 1);
    assert!(window.scanning(), "{}", window.status.text());
    window.wait_for_scan();
    let id = &window.studio.sources()[0].id;
    assert_eq!(window.scan_states[id], ScanState::Scanned);
}

/// A studio with the synthetic client chosen, and its HUD preview request.
fn hud_request(root: &Path) -> (Workspace, PreviewRequest) {
    let client = root.join("client");
    fingerprinted_client(&client);
    let mut studio = Studio::open(workspace(root));
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    studio.choose_client(&id).unwrap();
    let request = PreviewRequest::for_feature(&studio, "hud").unwrap();
    (studio.workspace().clone(), request)
}

/// A hook that reports each request the worker takes, and holds request 1 until released.
fn holding_hook() -> (previews::JobHook, mpsc::Receiver<u64>, mpsc::Sender<()>) {
    let (taken, taken_rx) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (taken, released) = (Mutex::new(taken), Mutex::new(released));
    let hook: previews::JobHook = Arc::new(move |id| {
        taken.lock().unwrap().send(id).unwrap();
        if id == 1 {
            released.lock().unwrap().recv().unwrap();
        }
    });
    (hook, taken_rx, release)
}

/// The preview folders of a workspace.
fn folders(workspace: &Workspace) -> Vec<PathBuf> {
    fs::read_dir(previews::previews_dir(workspace))
        .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
        .unwrap_or_default()
}

/// CONV-050: the newest preview request wins. A request still converting when a newer one comes is cancelled; only
/// the newest is answered, and only its folder stays. While a request converts the scan pool's gate keeps two cores
/// free, and it is given back after.
#[test]
fn conv_050_the_newest_preview_wins_and_the_scan_pool_makes_room() {
    let temp = tempfile::tempdir().unwrap();
    let (workspace, request) = hud_request(temp.path());
    let gate = Arc::new(Gate::new(6));
    let (hook, taken, release) = holding_hook();
    let mut worker =
        PreviewWorker::start_with_hook(registry(), workspace.clone(), Arc::clone(&gate), 6, Some(hook));

    let first = worker.request(request.clone());
    assert_eq!(taken.recv().unwrap(), first);
    // The worker holds the first request: the scan pool keeps two cores free meanwhile.
    assert_eq!(gate.limit(), limit_beside_preview(6));
    assert_eq!(gate.limit(), 4);
    assert!(worker.busy());
    assert!(worker.poll().is_none());

    let second = worker.request(request);
    assert_ne!(first, second);
    release.send(()).unwrap();
    let answer = worker.wait().unwrap();
    assert_eq!(answer.id, second);
    assert_eq!(taken.recv().unwrap(), second);
    let Outcome::Converted { preview, .. } = answer.outcome else {
        panic!("the newest request was not converted");
    };
    assert!(!worker.busy());
    assert_eq!(gate.limit(), 6);
    let package = preview.package.unwrap();
    assert_eq!(folders(&workspace), vec![package.parent().unwrap().to_owned()]);
}

/// CONV-050: a cancelled preview is answered as cancelled and leaves no folder; a conversion cancelled while it runs
/// stops at its next batch.
#[test]
fn conv_050_a_preview_can_be_cancelled() {
    let temp = tempfile::tempdir().unwrap();
    let (workspace, request) = hud_request(temp.path());
    let gate = Arc::new(Gate::new(3));
    let (hook, taken, release) = holding_hook();
    let mut worker =
        PreviewWorker::start_with_hook(registry(), workspace.clone(), Arc::clone(&gate), 3, Some(hook));
    let id = worker.request(request.clone());
    assert_eq!(taken.recv().unwrap(), id);
    assert_eq!(gate.limit(), 1);
    worker.cancel();
    release.send(()).unwrap();
    let answer = worker.wait().unwrap();
    assert_eq!(answer.id, id);
    assert!(matches!(answer.outcome, Outcome::Cancelled));
    assert_eq!(gate.limit(), 3);
    assert!(folders(&workspace).is_empty());

    // The conversion itself stops at its next batch: cancelled from the start, it converts nothing.
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let sharing = crate::sharing::Sharing {
        gate: None,
        cancel: Some(cancel),
    };
    // Each report is read before the next conversion runs: a stopped run writes no package, so its folder is found as
    // the workspace's only one, which holds only while it is the only one (directory order is not defined).
    let report = |preview: &previews::Preview| {
        let folder = preview
            .package
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .or_else(|| {
                let all = folders(&workspace);
                assert_eq!(all.len(), 1, "{all:?}");
                all.into_iter().next()
            })
            .unwrap();
        previews::read_report(&folder.join("report.json")).unwrap()
    };
    let stopped = previews::convert_shared(&crate::stock_registry().unwrap(), &workspace, &request, sharing);
    assert!(report(&stopped).stopped_early);
    let full = previews::convert(&crate::stock_registry().unwrap(), &workspace, &request);
    assert!(!report(&full).stopped_early);
}

/// CONV-050: the window's preview is answered without waiting, and a newer request replaces one converting.
#[test]
fn conv_050_the_window_takes_the_newest_preview() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    let mut window = StudioWindow::with_cores(Studio::open(workspace(temp.path())), registry(), 4);
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    window.apply(Action::PreviewFeature("hud".into()));
    window.apply(Action::PreviewFeature("zones".into()));
    assert!(window.previewing());
    frames_until(&mut headless, &mut window, Duration::from_secs(60), |window| {
        !window.previewing()
    });
    let shown = window.preview.current.as_ref().unwrap();
    assert!(
        shown.title.contains("Zones") || shown.title.contains("zones"),
        "{}",
        shown.title
    );
    assert_eq!(window.scan_gate().limit(), 4);

    window.apply(Action::PreviewFeature("hud".into()));
    window.apply(Action::CancelPreview);
    frames_until(&mut headless, &mut window, Duration::from_secs(60), |window| {
        !window.previewing()
    });
    assert_eq!(window.preview.converting, None);
}

/// CONV-050: every step of a scan's pool passes the scan's gate, so a gate of one keeps one thread at work.
#[test]
fn conv_050_a_scan_keeps_to_its_gate() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    let mut studio = Studio::open(workspace(temp.path()));
    studio.add_source(SourceKind::Client, &client).unwrap();
    let gate = Arc::new(Gate::new(1));
    let job = studio.start_scan_gated(registry(), Arc::clone(&gate), |_| {});
    let catalogue = studio.finish_scan(job).unwrap();
    assert_eq!(gate.peak(), 1);
    assert_eq!(gate.busy(), 0);
    // The scan's thread saved the hash cache and built the catalogue.
    assert!(studio.workspace().cache_path().is_file());
    assert_eq!(catalogue.unwrap(), studio.index());
}

/// CONV-050 (Q-1831): files are read and hashed on the scan's pool. Whatever the pool's width, the scan and the hash
/// cache it saves are the same, and the pool keeps to its gate.
#[test]
fn conv_050_a_parallel_scan_is_the_same_scan() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    // More files than one batch of the pool, so steps run side by side.
    fs::create_dir_all(client.join("extras")).unwrap();
    for n in 0..150 {
        let path = client.join(format!("extras/extra{n:03}.txt"));
        fs::write(path, format!("synthetic file {n}\n").repeat(n + 1)).unwrap();
    }
    let scan = |name: &str, width: usize| {
        let mut studio = Studio::open(Workspace::open(&temp.path().join(name)).unwrap());
        studio.add_source(SourceKind::Client, &client).unwrap();
        let gate = Arc::new(Gate::new(width));
        let job = studio.start_scan_gated(registry(), Arc::clone(&gate), |_| {});
        studio.finish_scan(job).unwrap();
        assert!(gate.peak() <= width, "{} > {width}", gate.peak());
        assert_eq!(gate.busy(), 0);
        let cache = fs::read(studio.workspace().cache_path()).unwrap();
        (studio.scans()[0].as_ref().clone(), cache)
    };
    let (one, one_cache) = scan("one", 1);
    let (two, two_cache) = scan("two", 2);
    let (wide, wide_cache) = scan("wide", 16);
    assert!(one.files.len() > 150);
    assert!(one.files.windows(2).all(|pair| pair[0].path < pair[1].path));
    assert_eq!(one, two);
    assert_eq!(one, wide);
    assert_eq!(one.files_read, wide.files_read);
    assert_eq!(one_cache, two_cache);
    assert_eq!(one_cache, wide_cache);
}

/// T-CONV-11 (CONV-050, Q-1829), on the stock client at `CS_KO_CLIENT_DIR`: the operator opens the client folder in a
/// dialog that stays open for two seconds; it is scanned at once into a new workspace (nothing cached). Meanwhile a
/// HUD preview converts twice, once while the scan pool hashes and once from its last batch into the reference walk,
/// and the dialog opens and closes again. No frame's own work takes longer than 100 ms, and each preview converts in
/// at most 1.5 times its time with no scan running (measured after the scan, with the files as warm as they get).
/// The bounds hold for a release build (Q-1831); a debug build reports its times without failing on them.
#[test]
fn t_conv_11_the_window_never_waits_on_the_stock_client() {
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        eprintln!("T-CONV-11 SKIPPED: CS_KO_CLIENT_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());
    let cores = crate::sharing::cores();
    window.set_picker(Box::new(Held {
        open_for: Duration::from_secs(2),
        answer: Some(client),
    }));
    let mut headless = Headless::new();
    let mut frame = 0_usize;
    let mut slow = Vec::new();
    let mut draw = |window: &mut StudioWindow, phase: &str| {
        // Every tab is drawn in turn, ten frames each.
        let tab = frame / 10 % 6;
        let took = headless.frame(window, tab);
        if took > FRAME_BUDGET {
            slow.push(format!("{phase}, tab {tab}: {} ms", took.as_millis()));
        }
        frame += 1;
        std::thread::sleep(Duration::from_millis(16));
    };

    window.apply(Action::Pick(PickPurpose::Client));
    while window.studio.sources().is_empty() {
        draw(&mut window, "dialog open");
    }
    assert!(window.scanning(), "{}", window.status.text());
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id.clone()));

    let mut during = Vec::new();
    let mut partly = Vec::new();
    let mut walk_requested = false;
    let mut dialog_again = false;
    window.apply(Action::PreviewFeature("hud".into()));
    while window.scanning() || window.previewing() || window.picker_open() || window.busy() {
        let was_previewing = window.previewing();
        let scanning = window.scanning();
        draw(&mut window, if scanning { "scanning" } else { "after the scan" });
        if was_previewing && !window.previewing() {
            // A preview that ended after the scan overlapped it only in part: it is reported, not bounded.
            if window.scanning() {
                during.push(window.last_preview_time.unwrap());
            } else {
                partly.push(window.last_preview_time.unwrap());
            }
            if !dialog_again {
                // The dialog opens and closes again (an output folder) while the scan goes on.
                window.apply(Action::Pick(PickPurpose::Output));
                dialog_again = true;
            }
        }
        // The second preview starts with the scan's last batch of files: its reference walk follows on the scan pool.
        let walking = matches!(
            window.scan_states.get(&id),
            Some(ScanState::Scanning { done, total })
                if *total > 0 && done + crate::studio::scan::SCAN_BATCH >= *total
        );
        if walking && !walk_requested && !window.previewing() {
            window.apply(Action::PreviewFeature("hud".into()));
            walk_requested = true;
        }
    }
    assert_eq!(
        window.scan_states[&id],
        ScanState::Scanned,
        "{}",
        window.status.text()
    );
    assert!(dialog_again);

    // The same preview with no scan running, twice; the faster time is the reference.
    let mut alone = Duration::MAX;
    for _ in 0..2 {
        window.apply(Action::PreviewFeature("hud".into()));
        while window.previewing() {
            draw(&mut window, "preview alone");
        }
        alone = alone.min(window.last_preview_time.unwrap());
    }
    let times = window.frame_times().clone();
    let ratios: Vec<f64> = during
        .iter()
        .map(|time| time.as_secs_f64() / alone.as_secs_f64())
        .collect();
    eprintln!(
        "T-CONV-11: {} frames, the longest {:.1} ms, {} over {} ms; {} cores, scan pool {} beside a preview; \
         preview alone {} ms, during the scan {:?} ms (ratios {:?}), ending after the scan {:?} ms",
        times.frames,
        times.worst.as_secs_f64() * 1000.0,
        times.over_budget,
        FRAME_BUDGET.as_millis(),
        cores,
        limit_beside_preview(cores),
        alone.as_millis(),
        during.iter().map(Duration::as_millis).collect::<Vec<_>>(),
        ratios
            .iter()
            .map(|ratio| (ratio * 100.0).round() / 100.0)
            .collect::<Vec<_>>(),
        partly.iter().map(Duration::as_millis).collect::<Vec<_>>(),
    );
    assert!(!during.is_empty());
    if cfg!(debug_assertions) {
        eprintln!(
            "T-CONV-11: a debug build; the bounds are checked in a release build (frames over: {slow:?})"
        );
        return;
    }
    assert!(slow.is_empty(), "frames over the budget: {slow:?}");
    assert_eq!(times.over_budget, 0);
    for ratio in ratios {
        assert!(
            ratio <= 1.5,
            "a preview during the scan took {ratio:.2} times its time alone"
        );
    }
}

/// One current-layout joint (51b §2): a two-key position track, then empty rotation, scale and orientation tracks.
fn rig() -> Vec<u8> {
    let mut bytes = Vec::new();
    let string = |bytes: &mut Vec<u8>, text: &str| {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text.bytes());
    };
    let floats =
        |bytes: &mut Vec<u8>, values: &[f32]| bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    let integers =
        |bytes: &mut Vec<u8>, values: &[i32]| bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    string(&mut bytes, "root");
    floats(&mut bytes, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    integers(&mut bytes, &[2, 0]);
    floats(&mut bytes, &[30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    integers(&mut bytes, &[0, 0, 0, 0]);
    bytes
}

/// A character (51b §1) naming the rig, no parts or plugs, and `animation` (empty: none).
fn rigid_character(animation: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let string = |bytes: &mut Vec<u8>, text: &str| {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text.bytes());
    };
    string(&mut bytes, "rigid");
    for value in [0.0_f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0] {
        bytes.extend(value.to_le_bytes());
    }
    for value in [0_i32; 5] {
        bytes.extend(value.to_le_bytes());
    }
    string(&mut bytes, "Demo\\Rig.N3Joint");
    bytes.extend([0_u8; 8]);
    string(&mut bytes, animation);
    for value in [-1_i32; 4] {
        bytes.extend(value.to_le_bytes());
    }
    string(&mut bytes, "");
    string(&mut bytes, "");
    bytes
}

/// Previews the index entry `name` through the window and waits for its conversion.
fn preview_entry(window: &mut StudioWindow, name: &str) {
    let position = window
        .catalogue
        .entries()
        .iter()
        .position(|entry| entry.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no index entry {name}"));
    window.apply(Action::PreviewEntry(position));
    assert!(
        window.status.text().starts_with("Converting the preview"),
        "{}",
        window.status.text()
    );
    window.wait_for_preview();
}

/// CONV-056 (Q-1854): never a silent wait, and a rigid character previews in its rest pose with a note. A character
/// whose file names no animation table converts with an empty clip table; the status line names the next step
/// (loading), the pane says it has no clips; a load not done after 30 s says what it waits on, and Cancel drops the
/// viewport. A character naming an animation table that does not resolve warns, naming it, in the report and the
/// note. (No GPU here: the viewport is never made, so the load never ends, as a hung one would not.)
#[test]
fn q_1854_a_rigid_character_previews_at_rest_and_a_long_load_says_what_it_waits_on() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    fs::create_dir_all(client.join("Demo")).unwrap();
    fs::write(client.join("Demo/Rig.N3Joint"), rig()).unwrap();
    fs::write(client.join("Demo/Rigid.N3Chr"), rigid_character("")).unwrap();
    fs::write(
        client.join("Demo/Named.N3Chr"),
        rigid_character("Demo\\Missing.N3Anim"),
    )
    .unwrap();
    let mut window = StudioWindow::with_cores(Studio::open(workspace(temp.path())), registry(), 4);
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));

    preview_entry(&mut window, "demo/rigid.n3chr");
    let preview = window.preview.current.as_ref().unwrap();
    assert!(preview.shown(), "{:?} {:?}", preview.subject, preview.report);
    let clips = preview.clips.as_ref().unwrap();
    assert_eq!(clips.count, 0);
    let note = clips.note.as_deref().unwrap();
    assert!(
        note.contains("rest pose") && note.contains("names no animation table"),
        "{note}"
    );
    // The conversion is done: the status line names the next step.
    assert!(
        window.status.text().starts_with("Converted; loading the preview"),
        "{}",
        window.status.text()
    );
    headless.frame(&mut window, 0);
    assert!(window.preview.loading());
    assert!(
        window.status.text().starts_with("Converted; loading"),
        "{}",
        window.status.text()
    );

    // Past 30 s the status line says what the load waits on, once, and Cancel stops it.
    window
        .preview
        .loading_for(super::preview::LOAD_NOTE_AFTER + Duration::from_secs(1));
    headless.frame(&mut window, 0);
    let text = window.status.text().to_owned();
    assert!(
        text.starts_with("Still loading the preview after 30 s") && text.contains("waiting on"),
        "{text}"
    );
    assert_eq!(window.status.level(), cs_tool_shell::StatusLevel::Warning);
    headless.frame(&mut window, 0);
    assert_eq!(window.status.text(), text);
    window.apply(Action::CancelPreview);
    assert!(
        window.status.text().contains("load was cancelled"),
        "{}",
        window.status.text()
    );
    assert!(!window.preview.loading());
    // The pane cancels the load at its next frame: with no subject ready before, it shows nothing.
    headless.frame(&mut window, 0);
    assert!(window.preview.current.is_none());
    assert!(
        window.status.text().contains("load was cancelled"),
        "{}",
        window.status.text()
    );

    // An animation table that does not resolve is never skipped silently: the report and the note name it.
    preview_entry(&mut window, "demo/named.n3chr");
    let preview = window.preview.current.as_ref().unwrap();
    assert!(preview.shown(), "{:?} {:?}", preview.subject, preview.report);
    let note = preview.clips.as_ref().unwrap().note.as_deref().unwrap();
    assert!(
        note.contains("Demo\\Missing.N3Anim") && note.contains("unavailable"),
        "{note}"
    );
    let report =
        previews::read_report(&preview.package.as_ref().unwrap().with_file_name("report.json")).unwrap();
    assert!(
        report
            .warnings
            .iter()
            .any(|line| line.contains("Demo\\Missing.N3Anim")),
        "{:?}",
        report.warnings
    );
}

/// CONV-056: a character whose skeleton is in no source is not written, and its preview names why. The report's
/// warning on the character and its missing skeleton reference are listed in the pane, below the reason, and the
/// reason and the status line name the first; never the bare "see its report lines" alone.
#[test]
fn conv_056_a_character_not_written_lists_the_cause_from_its_report() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    fs::create_dir_all(client.join("Demo")).unwrap();
    // The character names `Demo\Rig.N3Joint`, which the client does not have.
    fs::write(client.join("Demo/Boneless.N3Chr"), rigid_character("")).unwrap();
    let mut window = StudioWindow::with_cores(Studio::open(workspace(temp.path())), registry(), 4);
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));

    preview_entry(&mut window, "demo/boneless.n3chr");
    let preview = window.preview.current.as_ref().unwrap();
    assert!(!preview.shown());
    let why = preview.subject.as_ref().unwrap_err();
    assert!(
        why.starts_with("The conversion did not write demo/boneless.cschr (demo/boneless.n3chr: ")
            && why.contains("skeleton"),
        "{why}"
    );
    assert!(
        window.status.text().contains(why.as_str()),
        "{}",
        window.status.text()
    );
    let lines = window.preview.report_lines();
    assert_eq!(lines[0], *why);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("demo/boneless.n3chr: known defect: ") && line.contains("skeleton")),
        "{lines:#?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line == "demo/boneless.n3chr: Demo\\Rig.N3Joint: not indexed"),
        "{lines:#?}"
    );
}

/// Every file of a preview package, by its path in it.
fn package_files(package: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = vec![package.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(package).unwrap().to_string_lossy();
                files.push(name.replace('\\', "/"));
            }
        }
    }
    files.sort();
    files
}

/// CONV-056, CONV-059 (S2): an effect bundle previews through the window's own frames. Selecting it converts the
/// bundle and the frame it draws, not the client's other effects and textures, and the pane opens the package with
/// the bundle as its effect subject, with no error. A bundle without parts is shown too; why it draws nothing is the
/// viewport's to say once it has loaded it (ENG-160), and the pane's note then gives that reason. A bundle that does
/// not read is not shown: the reason names its own report line, and the pane lists the report. An
/// effect plug names the bundles to preview instead. (No GPU here: the viewport is never made.)
#[test]
fn conv_056_an_effect_previews_through_the_window_and_a_broken_one_lists_its_report() {
    use crate::zone::zone_fixture;

    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    let write = |path: &str, bytes: &[u8]| {
        let path = client.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    };
    let spark = zone_fixture::billboard_bundle("FX\\Spark");
    write("FX/Spark.fxb", &spark);
    write("FX/Spark0000.dxt", &zone_fixture::dxt());
    write("FX/Other.fxb", &zone_fixture::billboard_bundle("FX\\Other"));
    write("FX/Other0000.dxt", &zone_fixture::dxt());
    write("FX/Empty.fxb", &zone_fixture::empty_bundle());
    // Cut inside its part's common block.
    write("FX/Broken.fxb", &spark[..40]);
    // An effect plug (51e §3.2) of one entry hanging the bundle on joint 0.
    let sized = |text: &str| [&(text.len() as i32).to_le_bytes()[..], text.as_bytes()].concat();
    let mut plug = sized("plug");
    plug.extend(1_i32.to_le_bytes());
    plug.extend(sized("entry"));
    plug.extend(sized("FX\\Spark.fxb"));
    plug.extend(0_i32.to_le_bytes());
    plug.extend(
        [0.0_f32, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]
            .iter()
            .flat_map(|v| v.to_le_bytes()),
    );
    plug.extend((-1_i32).to_le_bytes());
    write("Chr/Glow.n3fxplug", &plug);
    let mut window = StudioWindow::with_cores(Studio::open(workspace(temp.path())), registry(), 4);
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));

    preview_entry(&mut window, "fx/spark.fxb");
    let preview = window.preview.current.as_ref().unwrap();
    assert!(preview.shown(), "{:?} {:?}", preview.subject, preview.report);
    assert_eq!(preview.code, 0, "{:?}", preview.report);
    let Ok(cs_viewer::Subject::Effect(effect)) = preview.subject.clone() else {
        panic!("{:?}", preview.subject);
    };
    assert_eq!(effect.as_str(), "fx/spark.cseffect");
    let converted = package_files(preview.package.as_deref().unwrap());
    for stem in ["fx/spark.", "fx/spark0000."] {
        assert!(
            converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }
    for stem in ["fx/other", "fx/empty.", "fx/broken.", "chr/"] {
        assert!(
            !converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }
    assert_eq!(
        window.status.text(),
        "Converted; loading the preview: Effect fx/spark.fxb..."
    );
    // The window's frames hand the opened package and the effect subject to the pane, which loads it.
    headless.frame(&mut window, 0);
    assert!(window.preview.loading());
    assert_eq!(window.preview.subject(), Some(cs_viewer::Subject::Effect(effect)));
    assert_ne!(window.status.level(), cs_tool_shell::StatusLevel::Error);
    assert!(
        window.preview.preview_note().is_none(),
        "{:?}",
        window.preview.preview_note()
    );

    // A bundle without parts is shown. No viewport is made here, so nothing says yet that it draws nothing; once the
    // viewport has loaded it and gives its reason, the note is that reason.
    preview_entry(&mut window, "fx/empty.fxb");
    let preview = window.preview.current.as_ref().unwrap();
    assert!(preview.shown(), "{:?} {:?}", preview.subject, preview.report);
    headless.frame(&mut window, 0);
    assert_eq!(window.preview.nothing_drawn, None);
    assert_eq!(window.preview.preview_note(), None);
    window.preview.nothing_drawn = Some(cs_viewer::NothingDrawn::NoParts);
    assert_eq!(
        window.preview.preview_note(),
        Some(preview::nothing_drawn_note(cs_viewer::NothingDrawn::NoParts))
    );

    // A bundle that does not read: the reason names its read error, and the pane lists it below the reason.
    preview_entry(&mut window, "fx/broken.fxb");
    let preview = window.preview.current.as_ref().unwrap();
    assert!(!preview.shown());
    let why = preview.subject.as_ref().unwrap_err().clone();
    assert!(
        why.starts_with("The conversion did not write fx/broken.cseffect (fx/broken.fxb: "),
        "{why}"
    );
    assert_eq!(window.status.level(), cs_tool_shell::StatusLevel::Error);
    assert!(
        window.status.text().contains(why.as_str()),
        "{}",
        window.status.text()
    );
    headless.frame(&mut window, 0);
    assert!(!window.preview.loading());
    let lines = window.preview.report_lines();
    assert_eq!(lines[0], why);
    assert!(
        lines.iter().any(|line| line.starts_with("fx/broken.fxb: read: ")),
        "{lines:#?}"
    );

    // An effect plug has no preview of its own: the status line says to preview a bundle it names.
    let plug = window
        .catalogue
        .entries()
        .iter()
        .position(|entry| entry.name.eq_ignore_ascii_case("chr/glow.n3fxplug"))
        .unwrap();
    window.apply(Action::PreviewEntry(plug));
    assert!(!window.previewing());
    assert!(
        window
            .status
            .text()
            .contains("preview an effect bundle (.fxb) it names"),
        "{}",
        window.status.text()
    );
}

/// Previews the catalogue entry `name` the way a click does, then draws frames until the window has taken the
/// preview worker's answer, at most `limit` long; returns the status line then.
fn preview_by_frames(
    headless: &mut Headless,
    window: &mut StudioWindow,
    name: &str,
    limit: Duration,
) -> String {
    let position = window
        .catalogue
        .entries()
        .iter()
        .position(|entry| entry.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no index entry {name}"));
    window.apply(Action::PreviewEntry(position));
    assert!(window.previewing(), "{}", window.status.text());
    let started = Instant::now();
    while window.previewing() || window.preview.converting.is_some() {
        assert!(
            started.elapsed() < limit,
            "{name}: still \"{}\" after {limit:?}",
            window.status.text()
        );
        headless.frame(window, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    let status = window.status.text().to_owned();
    eprintln!("{name}: {status} ({:?})", started.elapsed());
    status
}

/// CONV-056 (Q-1854): on the 1534 client, a character and a layout preview through the window's own frames, as a
/// click asks for them, and the window takes the worker's answer: the status line leaves "Converting".
#[test]
fn conv_056_stock_previews_leave_converting_through_the_window() {
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        eprintln!("SKIPPED: CS_KO_CLIENT_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    let layout = window
        .catalogue
        .entries()
        .iter()
        .find(|entry| entry.format == "uif" && entry.name.contains("login"))
        .map(|entry| entry.name.clone())
        .unwrap();
    for name in [
        "chr/npc_patric_upc.n3chr",
        layout.as_str(),
        "chr/npc_patric_upc.n3chr",
    ] {
        let status = preview_by_frames(&mut headless, &mut window, name, Duration::from_secs(60));
        assert!(
            status.starts_with("Converted") || status.starts_with("Preview"),
            "{name}: {status}"
        );
    }
}

/// CONV-056, on the 1534 client: `chr/ch_m_quag.n3chr` previews through the window, or its preview names why not:
/// the reason names a report entry of the character's own file, and the pane lists that entry. Only paths, counts
/// and the converter's own words are printed.
#[test]
fn conv_056_stock_ch_m_quag_shows_or_names_its_cause() {
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        eprintln!("SKIPPED: CS_KO_CLIENT_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    let name = "chr/ch_m_quag.n3chr";
    preview_by_frames(&mut headless, &mut window, name, Duration::from_secs(120));
    let preview = window.preview.current.as_ref().unwrap();
    if preview.shown() {
        return;
    }
    let why = preview.subject.as_ref().unwrap_err();
    let own = |line: &str| line.starts_with(&format!("{name}: "));
    assert!(
        why.contains(&format!("({name}: ")),
        "the reason names no entry of {name}"
    );
    let lines = window.preview.report_lines();
    let causes = lines.iter().filter(|line| own(line)).count();
    assert!(causes > 0, "no report line of {name}");
    eprintln!(
        "{name}: not shown; {} report lines, {causes} of its own file",
        lines.len() - 1
    );
}

/// The assets a converted effect's parts read when the viewport loads it (its frames, mesh shapes and emitter
/// shapes) that its preview package lacks.
fn effect_assets_missing(package: &Path, effect: &str) -> Result<Vec<String>, String> {
    use cs_formats::effect::{self, PartKind};

    let bytes = fs::read(package.join(effect)).map_err(|error| format!("{effect}: {error}"))?;
    let effect = effect::read(&bytes).map_err(|error| format!("{effect}: {error}"))?;
    let mut missing: Vec<String> = effect
        .parts
        .iter()
        .flat_map(|part| {
            let shape = match &part.kind {
                PartKind::Mesh(mesh) => Some(mesh.shape.clone()),
                PartKind::Particle(particle) => particle.emitter_shape.clone(),
                _ => None,
            };
            part.common.frames.iter().flatten().cloned().chain(shape)
        })
        .filter(|id| !package.join(id).is_file())
        .collect();
    missing.sort();
    missing.dedup();
    Ok(missing)
}

/// CONV-056, CONV-059 (S2), on the 1534 client: a sample of 20 effect bundles, spread evenly over the index's bundles
/// in name order, preview through the window's own frames. Each one either converts, is shown with every asset its
/// parts read in its package and is handed to the pane as an effect subject, or names why not from its report. Only
/// paths, counts and the converter's own words are printed.
#[test]
fn conv_056_stock_effect_previews_through_the_window() {
    const SAMPLE: usize = 20;
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        eprintln!("SKIPPED: CS_KO_CLIENT_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    let entries = window.catalogue.entries();
    let effects: Vec<&crate::studio::Entry> = entries
        .iter()
        .filter(|entry| entry.kind == crate::studio::EntryKind::Effect)
        .collect();
    let mut bundles: Vec<String> = effects
        .iter()
        .filter(|entry| entry.format == "fxb")
        .map(|entry| entry.name.clone())
        .collect();
    bundles.sort();
    let count = |format: &str| effects.iter().filter(|entry| entry.format == format).count();
    eprintln!(
        "effect entries: {} ({} bundles, {} plugs, {} effect tables)",
        effects.len(),
        bundles.len(),
        count("n3fxplug"),
        count("effects")
    );
    assert!(!bundles.is_empty());
    let sample: Vec<String> = (0..SAMPLE.min(bundles.len()))
        .map(|i| bundles[i * bundles.len() / SAMPLE.min(bundles.len())].clone())
        .collect();
    let mut previewed = 0;
    let mut failures = Vec::new();
    for name in &sample {
        let status = preview_by_frames(&mut headless, &mut window, name, Duration::from_secs(120));
        // The pane takes the package and the subject at the next frame.
        headless.frame(&mut window, 0);
        let preview = window.preview.current.as_ref().unwrap();
        let failure = match &preview.subject {
            Ok(cs_viewer::Subject::Effect(effect)) if preview.shown() => {
                let missing = effect_assets_missing(preview.package.as_deref().unwrap(), effect.as_str());
                match missing {
                    Ok(missing) if missing.is_empty() && status.starts_with("Converted; loading") => None,
                    Ok(missing) if missing.is_empty() => Some(status),
                    Ok(missing) => Some(format!("not in the package: {}", missing.join(", "))),
                    Err(why) => Some(why),
                }
            }
            Ok(subject) => Some(format!("shown as {subject:?}")),
            Err(why) => {
                // Never a silent failure: the reason or the listed report names the cause.
                assert!(
                    !window.preview.report_lines().is_empty(),
                    "{name}: not shown with no report line"
                );
                Some(why.clone())
            }
        };
        match failure {
            None => previewed += 1,
            Some(why) => failures.push(format!("{name}: {why}")),
        }
    }
    eprintln!(
        "effect previews: {previewed} of {} converted and handed to the viewport without error",
        sample.len()
    );
    for failure in &failures {
        eprintln!("  failed: {failure}");
    }
}

/// A synthetic client with a minimal front end (see the front fixture).
fn front_client(root: &Path) {
    crate::test_support::front_fixture::write(root);
    crate::test_support::write_program(root);
}

/// The front end of `client`, added, scanned and chosen through the window.
fn front_window(root: &Path, client: PathBuf) -> StudioWindow {
    let mut window = StudioWindow::with_cores(Studio::open(workspace(root)), registry(), 4);
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    window
}

/// CONV-056, CONV-059 (S2): the front end previews through the window's own frames. The feature's preview converts
/// the front end as its profile is written (its windows' layouts and their texture, the texts, the select scenes'
/// inputs), offers the screens the converted profile names in the client's order (GST-001), and hands the first to
/// the pane as a front-end screen with the default set and scale; Next screen hands each other one in turn from the
/// same package, without converting again. A front end whose login layout does not read writes no front-end profile:
/// the preview is not shown, its reason names the profile's own report line, and the pane lists the layout's read
/// error. Character creation has no preview, and says why. (No GPU here: the viewport is never made.)
#[test]
fn conv_056_a_front_end_previews_its_screens_and_a_broken_one_lists_its_report() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    front_client(&client);
    let mut window = front_window(temp.path(), client.clone());
    let mut headless = Headless::new();

    window.apply(Action::PreviewFeature("front_end".into()));
    assert!(
        window.status.text().starts_with("Converting the preview"),
        "{}",
        window.status.text()
    );
    window.wait_for_preview();
    let preview = window.preview.current.as_ref().unwrap();
    assert!(preview.shown(), "{:?} {:#?}", preview.subject, preview.report);
    assert_eq!(
        preview.screens,
        ["splash", "login", "nation_select", "character_select", "loading"]
    );
    let package = preview.package.clone().unwrap();
    let converted = package_files(&package);
    for file in [
        cs_profile::engine::front::FRONT_FILE,
        cs_profile::engine::front::SCREENS_FILE,
        cs_formats::layout::registry::ASSET_ID,
    ] {
        assert!(
            converted.iter().any(|known| known == file),
            "{file}: {converted:?}"
        );
    }
    for stem in ["ui_us/fe_login_us.", "ui_us/fe_loading_karus_us.", "ui_us/front."] {
        assert!(
            converted.iter().any(|file| file.starts_with(stem)),
            "{stem}: {converted:?}"
        );
    }
    let first = cs_viewer::Subject::FrontScreen {
        screen: "splash".into(),
        set: None,
        ui_scale: None,
    };
    assert_eq!(preview.subject.as_ref(), Ok(&first));
    assert_ne!(window.status.level(), cs_tool_shell::StatusLevel::Error);
    // The window's frame hands the opened package and the first screen to the pane, which loads it.
    headless.frame(&mut window, 0);
    assert!(window.preview.loading(), "{}", window.status.text());
    assert_eq!(window.preview.handed.as_ref(), Some(&first));
    // Next screen shows each other screen from the same package, then the first again.
    for screen in ["login", "nation_select", "character_select", "loading", "splash"] {
        window.preview.next_screen();
        headless.frame(&mut window, 0);
        let expected = cs_viewer::Subject::FrontScreen {
            screen: screen.into(),
            set: None,
            ui_scale: None,
        };
        assert_eq!(window.preview.handed.as_ref(), Some(&expected));
        assert_eq!(
            window.preview.current.as_ref().unwrap().package.as_deref(),
            Some(package.as_path())
        );
    }
    assert!(!window.previewing());

    // Character creation is an overlay, not a screen: it says so, citing GST-001.
    window.apply(Action::PreviewFeature("character_creation".into()));
    assert!(!window.previewing());
    assert!(
        window.status.text().contains("GST-001") && window.status.text().contains("character_select"),
        "{}",
        window.status.text()
    );

    // A front end whose login layout does not read: no front-end profile, and the reason is its report line.
    let layout = fs::read(client.join("UI_us/fe_login_us.uif")).unwrap();
    fs::write(client.join("UI_us/fe_login_us.uif"), &layout[..12]).unwrap();
    let mut window = front_window(&temp.path().join("broken"), client);
    window.apply(Action::PreviewFeature("front_end".into()));
    window.wait_for_preview();
    let preview = window.preview.current.as_ref().unwrap();
    assert!(!preview.shown());
    assert!(preview.screens.is_empty());
    let why = preview.subject.as_ref().unwrap_err().clone();
    assert!(
        why.starts_with(&format!(
            "The conversion wrote no front-end profile ({}: ",
            cs_profile::engine::front::FRONT_FILE
        )),
        "{why}"
    );
    assert_eq!(window.status.level(), cs_tool_shell::StatusLevel::Error);
    assert!(
        window.status.text().contains(why.as_str()),
        "{}",
        window.status.text()
    );
    headless.frame(&mut window, 0);
    assert!(!window.preview.loading());
    let lines = window.preview.report_lines();
    assert_eq!(lines[0], why);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("ui_us/fe_login_us.uif: ")),
        "{lines:#?}"
    );
}

/// ENG-160: the pane's note on an effect that draws nothing is the engine's reason, one note per reason, and a new
/// preview starts without one.
#[test]
fn eng_160_an_effect_drawing_nothing_is_noted_by_the_engines_reason() {
    use cs_viewer::NothingDrawn;

    let reasons = [
        NothingDrawn::NoParts,
        NothingDrawn::NoPartStarts,
        NothingDrawn::EmptyFrames,
        NothingDrawn::NothingVisible,
    ];
    let notes: Vec<String> = reasons
        .iter()
        .map(|why| preview::nothing_drawn_note(*why))
        .collect();
    for (why, note) in reasons.iter().zip(&notes) {
        assert_eq!(*note, format!("Nothing is drawn: {why}"));
    }
    let mut distinct = notes.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), reasons.len());
    // A preview shown takes the reason of the viewport that loads it, not the one before.
    let mut tab = preview::PreviewTab::new();
    tab.nothing_drawn = Some(NothingDrawn::EmptyFrames);
    tab.show(
        previews::Preview {
            title: "t".into(),
            package: None,
            subject: Err("none".into()),
            code: 1,
            report: Vec::new(),
            load_warnings: Vec::new(),
            clips: None,
            shown_alone: false,
            worn_by: None,
            screens: Vec::new(),
        },
        None,
    );
    assert_eq!(tab.nothing_drawn, None);
}

/// Asks for the front end's preview as the feature's Preview button does, then draws frames until the window has
/// taken the preview worker's answer, at most `limit` long; returns the conversion's time.
fn preview_front_by_frames(headless: &mut Headless, window: &mut StudioWindow, limit: Duration) -> Duration {
    window.apply(Action::PreviewFeature("front_end".into()));
    assert!(window.previewing(), "{}", window.status.text());
    let started = Instant::now();
    while window.previewing() || window.preview.converting.is_some() {
        assert!(
            started.elapsed() < limit,
            "front end: still \"{}\" after {limit:?}",
            window.status.text()
        );
        headless.frame(window, 0);
        std::thread::sleep(Duration::from_millis(5));
    }
    window.last_preview_time.unwrap()
}

/// The layouts a converted front-end screen's windows name in the package's window registry, and those of them the
/// package lacks.
fn screen_layouts(package: &Path, screen: &str) -> (usize, Vec<String>) {
    use cs_formats::layout::registry::{self as windows, WindowLayout};

    let registry = windows::read(&fs::read(package.join(windows::ASSET_ID)).unwrap()).unwrap();
    let (_, window) = previews::FRONT_SCREENS
        .iter()
        .find(|(id, _)| *id == screen)
        .unwrap();
    let ids: Vec<String> = match registry.get(*window).and_then(|entry| entry.layout.as_ref()) {
        Some(WindowLayout::Shared(id)) => vec![id.clone()],
        Some(WindowLayout::ByNation(ids)) => ids.values().cloned().collect(),
        None => Vec::new(),
    };
    let missing = ids
        .iter()
        .filter(|id| !package.join(id.as_str()).is_file())
        .cloned()
        .collect();
    (ids.len(), missing)
}

/// CONV-056, CONV-059 (S2), on the client at `CS_KO_CLIENT_DIR`: the front end previews through the window's own
/// frames, as the feature's Preview button asks for it. It either converts, offers the screens its front-end profile
/// names (each with its window's layouts in the package) and hands each in turn to the pane as a front-end screen, or
/// names why not from its report. Only screen IDs, counts, times and paths are printed.
#[test]
fn conv_056_stock_front_screens_through_the_window() {
    let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from) else {
        eprintln!("SKIPPED: CS_KO_CLIENT_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client.clone()));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    let version = window
        .studio
        .scan_of(&id)
        .map(|scan| scan.version.as_str().to_owned())
        .unwrap_or_default();
    window.apply(Action::ChooseClient(id));
    let converted_in = preview_front_by_frames(&mut headless, &mut window, Duration::from_secs(600));
    let preview = window.preview.current.as_ref().unwrap();
    eprintln!(
        "front end of {} ({version}): converted in {} ms, exit code {}, {} report lines",
        client.display(),
        converted_in.as_millis(),
        preview.code,
        preview.report.len()
    );
    if !preview.shown() {
        let why = preview.subject.as_ref().unwrap_err();
        let front = cs_profile::engine::front::FRONT_FILE;
        let own: Vec<&String> = preview
            .report
            .iter()
            .filter(|line| line.starts_with(front))
            .collect();
        // The cause's spec ID only: the rest of the line may quote the client's files.
        let cause = own
            .first()
            .and_then(|line| line.split(": ").nth(2))
            .and_then(|reason| reason.split(':').next())
            .unwrap_or("none");
        eprintln!(
            "front end: not shown; {} report lines of the front-end profile, the first under {cause}",
            own.len()
        );
        // The reason names the profile's own line when there is one.
        assert!(
            own.is_empty() || why.contains(&format!("({front}: ")),
            "the reason names no cause"
        );
        return;
    }
    let package = preview.package.clone().unwrap();
    let screens = preview.screens.clone();
    let missing_strings = preview
        .load_warnings
        .iter()
        .filter(|warning| warning.contains(": missing string "))
        .count();
    eprintln!(
        "front end: {} screens ({}); the package's load gave {} warnings, {missing_strings} of them missing strings",
        screens.len(),
        screens.join(", "),
        preview.load_warnings.len()
    );
    assert!(!screens.is_empty());
    headless.frame(&mut window, 0);
    for (at, screen) in screens.iter().enumerate() {
        if at > 0 {
            window.preview.next_screen();
            headless.frame(&mut window, 0);
        }
        let expected = cs_viewer::Subject::FrontScreen {
            screen: screen.clone(),
            set: None,
            ui_scale: None,
        };
        assert_eq!(window.preview.handed.as_ref(), Some(&expected), "{screen}");
        let (layouts, missing) = screen_layouts(&package, screen);
        eprintln!(
            "  {screen}: handed to the pane as a front-end screen; its window names {layouts} layouts, {} missing \
             from the package",
            missing.len()
        );
        assert!(missing.is_empty(), "{screen}: {missing:?}");
    }
    assert_ne!(
        window.status.level(),
        cs_tool_shell::StatusLevel::Error,
        "{}",
        window.status.text()
    );
}

/// Names the test a child process of the test binary runs.
const CHILD: &str = "CS_CONVERT_TEST_CHILD";

/// In the child process that runs `test` (given as `concat!(module_path!(), "::<test name>")`), `None`. In any other
/// process, runs that test alone in a child process of the test binary, asserts that it ran and passed, and returns
/// its output, so that its standard error can be read.
fn in_child(test: &str) -> Option<std::process::Output> {
    let name = test.split_once("::").map_or(test, |(_, path)| path);
    if std::env::var(CHILD).is_ok_and(|child| child == name) {
        return None;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(CHILD, name)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed"),
        "{name} in its own process: {output:?}"
    );
    Some(output)
}

/// ENG-164: a preview opens its package with a sink of its own. A character's preview package holds no strings, so
/// its load warns of missing required strings: the warnings are in the preview's report lines and its note, and none
/// goes to standard error, which the user of the window does not see. The Character tab's packages too: character
/// data with a server source holds the converter's own hidden quest 50, which has no step 1 by design (Q-1720), so
/// its runtime profile's load warns of it; the warning is in the dressing's report ("What was used"), once. The window
/// runs in a child process, whose standard error is read.
#[test]
fn eng_164_a_preview_package_s_load_warnings_are_in_its_report_not_on_stderr() {
    let Some(output) = in_child(concat!(
        module_path!(),
        "::eng_164_a_preview_package_s_load_warnings_are_in_its_report_not_on_stderr"
    )) else {
        let temp = tempfile::tempdir().unwrap();
        let client = temp.path().join("client");
        fingerprinted_client(&client);
        fs::create_dir_all(client.join("Demo")).unwrap();
        fs::write(client.join("Demo/Rig.N3Joint"), rig()).unwrap();
        fs::write(client.join("Demo/Rigid.N3Chr"), rigid_character("")).unwrap();
        let mut window = StudioWindow::with_cores(Studio::open(workspace(temp.path())), registry(), 4);
        window.apply(Action::AddSource(SourceKind::Client, client));
        window.wait_for_work();
        window.wait_for_scan();
        let id = window.studio.sources()[0].id.clone();
        window.apply(Action::ChooseClient(id));
        preview_entry(&mut window, "demo/rigid.n3chr");
        let preview = window.preview.current.as_ref().unwrap();
        assert!(preview.shown(), "{:?} {:?}", preview.subject, preview.report);
        let warnings = &preview.load_warnings;
        assert!(
            warnings
                .iter()
                .any(|warning| warning.starts_with("warning: ") && warning.contains(": missing string ")),
            "{warnings:#?}"
        );
        let lines = window.preview.report_lines();
        assert!(
            warnings.iter().all(|warning| lines.contains(warning)),
            "{lines:#?}"
        );
        // A character draws no text, so its package's missing strings are listed but not noted.
        let note = window.preview.preview_note().unwrap_or_default();
        assert!(!note.contains("missing string"), "{note}");

        // The Character tab, with a server source: its data run, the data's opening for dressing and the dressing.
        let root = temp.path().join("character");
        let client = root.join("client");
        crate::studio::character::tests::character_client(&client);
        let server = root.join("server");
        crate::studio::tests::export(&server, &[], &[], &[]);
        // KOP-062: a class coefficient row for every class the client's tables emit.
        let coefficient = ko_formats::server_export::known_tables()
            .find(|table| table.name == "COEFFICIENT")
            .unwrap();
        let path = server.join("COEFFICIENT.csv");
        let mut csv = fs::read_to_string(&path).unwrap();
        let columns: Vec<String> = csv
            .lines()
            .next()
            .unwrap()
            .split(',')
            .map(str::to_owned)
            .collect();
        for class in (101..=112).chain(201..=212) {
            let cells: Vec<String> = columns
                .iter()
                .map(|column| {
                    if *column == coefficient.key[0] {
                        class.to_string()
                    } else {
                        "1".into()
                    }
                })
                .collect();
            csv += &(cells.join(",") + "\n");
        }
        fs::write(&path, csv).unwrap();
        let mut window = StudioWindow::with_cores(Studio::open(workspace(&root)), registry(), 4);
        window.apply(Action::AddSource(SourceKind::Client, client));
        window.apply(Action::AddSource(SourceKind::Server, server));
        window.wait_for_work();
        window.wait_for_scan();
        let sources = window.studio.sources().to_vec();
        let id = |kind| {
            sources
                .iter()
                .find(|source| source.kind == kind)
                .unwrap()
                .id
                .clone()
        };
        window.apply(Action::Choose(
            crate::studio::Layer::Server,
            id(SourceKind::Server),
        ));
        window.apply(Action::ChooseClient(id(SourceKind::Client)));
        let mut headless = Headless::new();
        for _ in 0..4 {
            headless.frame(&mut window, CHARACTER_TAB);
            window.wait_for_character();
        }
        let Some(data) = window.character.ready() else {
            panic!("no character data: {}", window.status.text());
        };
        assert!(data.server.is_some() && data.dressing.is_some());
        assert!(
            matches!(window.character.dress, super::character::DressState::Ready),
            "{:?}",
            window.character.dress
        );
        // A load warning the package gives (NQS-040, Q-2150: its hidden quest without a step 1 no longer is one).
        let event =
            "Report: warning: events/global.csevt: event 4000000018: unreachable from a declared trigger";
        let used = &window.character.used.items;
        assert_eq!(
            used.iter().filter(|line| line.as_str() == event).count(),
            1,
            "{used:#?}"
        );
        return;
    };
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("missing string")
            && !stderr.contains("unreachable from a declared trigger")
            && !stderr.lines().any(|line| line.starts_with("warning")),
        "the studio wrote to standard error:\n{stderr}"
    );
}

/// CONV-056 (Q-1854): a character preview asked for as a click asks for it is taken by the window within its frames:
/// the status line leaves "Converting" for "Converted; loading" (no GPU here, so the viewport is never made).
#[test]
fn conv_056_a_character_preview_leaves_converting_through_the_window() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    fs::create_dir_all(client.join("Demo")).unwrap();
    fs::write(client.join("Demo/Rig.N3Joint"), rig()).unwrap();
    fs::write(client.join("Demo/Rigid.N3Chr"), rigid_character("")).unwrap();
    let mut window = StudioWindow::with_cores(Studio::open(workspace(temp.path())), registry(), 4);
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    for _ in 0..2 {
        let status = preview_by_frames(
            &mut headless,
            &mut window,
            "demo/rigid.n3chr",
            Duration::from_secs(60),
        );
        assert!(status.starts_with("Converted; loading the preview"), "{status}");
        assert!(
            window
                .preview
                .current
                .as_ref()
                .is_some_and(|preview| preview.shown())
        );
    }
}

/// CONV-056 (Q-1854): a conversion is never a silent wait. Past 30 s the status line says what the preview worker is
/// at, once; the answer then ends it.
#[test]
fn conv_056_a_long_conversion_says_what_the_worker_is_at() {
    let temp = tempfile::tempdir().unwrap();
    let (workspace, request) = hud_request(temp.path());
    let mut window = StudioWindow::with_cores(Studio::open(workspace.clone()), registry(), 4);
    let (hook, taken, release) = holding_hook();
    window.preview_worker = PreviewWorker::start_with_hook(
        registry(),
        workspace,
        Arc::clone(&window.scan_gate),
        4,
        Some(hook),
    );
    let mut headless = Headless::new();
    window.start_preview(Ok(request));
    assert_eq!(taken.recv().unwrap(), 1);
    headless.frame(&mut window, 0);
    assert!(
        window.status.text().starts_with("Converting the preview"),
        "{}",
        window.status.text()
    );
    let (since, _) = window.converting_since.unwrap();
    window.converting_since = Some((since - previews_note_after(), false));
    headless.frame(&mut window, 0);
    let text = window.status.text().to_owned();
    assert!(
        text.starts_with("Still converting the preview after 30 s") && text.contains("the preview worker is"),
        "{text}"
    );
    headless.frame(&mut window, 0);
    assert_eq!(window.status.text(), text);
    release.send(()).unwrap();
    frames_until(&mut headless, &mut window, Duration::from_secs(60), |window| {
        !window.previewing()
    });
    assert!(window.converting_since.is_none());
    assert!(
        !window.status.text().starts_with("Still converting"),
        "{}",
        window.status.text()
    );
}

fn previews_note_after() -> Duration {
    super::preview::LOAD_NOTE_AFTER + Duration::from_secs(1)
}

/// CONV-056: a request that panics on the preview worker is answered as failed, naming why, and the worker goes on
/// to answer the next one: the window never waits for an answer that cannot come.
#[test]
fn conv_056_a_preview_that_panics_is_answered_and_the_worker_goes_on() {
    let temp = tempfile::tempdir().unwrap();
    let (workspace, request) = hud_request(temp.path());
    let hook: previews::JobHook = Arc::new(|id| {
        if id == 1 {
            panic!("a synthetic failure");
        }
    });
    let mut worker =
        PreviewWorker::start_with_hook(registry(), workspace, Arc::new(Gate::new(4)), 4, Some(hook));
    worker.request(request.clone());
    let answer = worker.wait().unwrap();
    let Outcome::Converted { preview, config } = answer.outcome else {
        panic!("the request was not answered");
    };
    assert!(config.is_none());
    let why = preview.subject.unwrap_err();
    assert!(
        why.contains("stopped") && why.contains("a synthetic failure"),
        "{why}"
    );
    assert_eq!(worker.step(), "waiting for a request");
    worker.request(request);
    let Outcome::Converted { preview, .. } = worker.wait().unwrap().outcome else {
        panic!("the next request was not answered");
    };
    assert!(preview.package.is_some(), "{:?}", preview.report);
}

/// CONV-056 (Q-1854), with `CS_KO_CLIENT_DIR` and `CS_KO_CLIENTS_DIR`: a 1534 character preview asked for while other
/// clients' scans run, and again during a rescan, is taken by the window within its frames.
#[test]
fn conv_056_stock_character_preview_during_other_scans() {
    let (Some(client), Some(clients)) = (
        std::env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from),
        std::env::var_os("CS_KO_CLIENTS_DIR").map(PathBuf::from),
    ) else {
        eprintln!("SKIPPED: CS_KO_CLIENT_DIR or CS_KO_CLIENTS_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());
    let mut headless = Headless::new();
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_work();
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    let name = "chr/npc_patric_upc.n3chr";
    // Other clients are added: each is scanned at once, one after the other.
    for version in ["2613", "usko-steam", "1097"] {
        window.apply(Action::AddSource(
            SourceKind::Client,
            clients.join(version).join("client"),
        ));
    }
    let started = Instant::now();
    while window.studio.sources().len() < 4 {
        assert!(started.elapsed() < Duration::from_secs(60));
        headless.frame(&mut window, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(window.scanning(), "{}", window.status.text());
    for round in 0..3 {
        let status = preview_by_frames(&mut headless, &mut window, name, Duration::from_secs(120));
        eprintln!("round {round}: scanning {}: {status}", window.scanning());
        assert!(
            status.starts_with("Converted") || status.starts_with("Preview"),
            "{status}"
        );
    }
    // A rescan of every source, and the preview again while it runs.
    window.apply(Action::Scan);
    assert!(window.scanning(), "{}", window.status.text());
    let status = preview_by_frames(&mut headless, &mut window, name, Duration::from_secs(120));
    eprintln!("during the rescan: scanning {}: {status}", window.scanning());
    assert!(
        status.starts_with("Converted") || status.starts_with("Preview"),
        "{status}"
    );
}

/// CONV-056 (Q-1854), with `CS_KO_CLIENTS_DIR`: every client added at once; a 1534 character previewed as soon as the
/// index shows it, while the other scans and reference walks run, is taken by the window within its frames.
#[test]
fn conv_056_stock_character_preview_while_every_client_scans() {
    let Some(clients) = std::env::var_os("CS_KO_CLIENTS_DIR").map(PathBuf::from) else {
        eprintln!("SKIPPED: CS_KO_CLIENTS_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut window = StudioWindow::new(Studio::open(workspace(temp.path())), registry());
    let mut headless = Headless::new();
    let mut versions: Vec<_> = fs::read_dir(&clients)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.ok()?.path().join("client");
            path.is_dir().then_some(path)
        })
        .collect();
    versions.sort();
    // The 1534 client first, so its entries come first.
    versions.sort_by_key(|path| !path.to_string_lossy().contains("/1534/"));
    for client in &versions {
        window.apply(Action::AddSource(SourceKind::Client, client.clone()));
    }
    let name = "chr/npc_patric_upc.n3chr";
    let started = Instant::now();
    while !window
        .catalogue
        .entries()
        .iter()
        .any(|entry| entry.name.eq_ignore_ascii_case(name))
    {
        assert!(
            started.elapsed() < Duration::from_secs(600),
            "{}",
            window.status.text()
        );
        headless.frame(&mut window, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));
    eprintln!(
        "index after {:?}; {} sources; scanning {}",
        started.elapsed(),
        window.studio.sources().len(),
        window.scanning()
    );
    for round in 0..4 {
        let status = preview_by_frames(&mut headless, &mut window, name, Duration::from_secs(120));
        eprintln!("round {round}: scanning {}: {status}", window.scanning());
        assert!(
            status.starts_with("Converted") || status.starts_with("Preview"),
            "{status}"
        );
    }
}
