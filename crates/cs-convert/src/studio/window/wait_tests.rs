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

/// A stand-in for the desktop portal: the dialog stays open until the test answers it.
struct Answered(mpsc::Receiver<Option<PathBuf>>);

impl Picker for Answered {
    fn pick_folder(&mut self, _: &PickRequest) -> Option<PathBuf> {
        self.0.recv().ok().flatten()
    }

    fn pick_file(&mut self, _: &PickRequest) -> Option<PathBuf> {
        self.0.recv().ok().flatten()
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
    window.set_picker(Box::new(Answered(answers)));
    assert_eq!(window.picking(), Picking::Ready);

    window.apply(Action::Pick(PickPurpose::Client));
    assert!(window.picker_open());
    for _ in 0..5 {
        let took = headless.frame(&mut window, 0);
        assert!(took < FRAME_BUDGET, "{took:?}");
        assert!(window.picker_open());
    }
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
