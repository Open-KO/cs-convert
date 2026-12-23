//! The studio window's logic without a display: its actions on the model, its tabs' state, the recipe round trip,
//! the window's build against `cs-convert build`, and frames drawn headless.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use cs_tool_shell::{Context, HeadlessPlatform, Theme, ToolApp};
use cs_ui::{draw::UiDrawList, input::UiInput};

use super::*;
use crate::studio::tests::{export, fingerprinted_client};

fn window(root: &Path) -> StudioWindow {
    let workspace = Workspace::open(&root.join("workspace")).unwrap();
    StudioWindow::new(
        Studio::open(workspace),
        Arc::new(crate::stock_registry().unwrap()),
    )
}

/// Every file under `root` with its bytes.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                files.insert(path.strip_prefix(root).unwrap().to_owned(), bytes);
            }
        }
    }
    files
}

/// A synthetic client and server export.
fn sources(root: &Path) -> (PathBuf, PathBuf) {
    let (client, server) = (root.join("client"), root.join("server"));
    fingerprinted_client(&client);
    export(&server, &[1000], &[(7, 100)], &[(20, 100)]);
    (client, server)
}

/// The synthetic sources, added and scanned through the window.
fn scanned(root: &Path) -> (StudioWindow, String, String) {
    let (client, server) = sources(root);
    add_and_scan(root, client, server)
}

fn add_and_scan(root: &Path, client: PathBuf, server: PathBuf) -> (StudioWindow, String, String) {
    let mut window = window(root);
    window.apply(Action::AddSource(SourceKind::Client, client.clone()));
    window.apply(Action::AddSource(SourceKind::Server, server.clone()));
    // The paths are checked off the window's thread (CONV-050).
    window.wait_for_work();
    let ids: Vec<String> = window
        .studio
        .sources()
        .iter()
        .map(|source| source.id.clone())
        .collect();
    assert_eq!(ids.len(), 2, "{}", window.status.text());
    // A source found to exist is scanned at once (Q-1831); the second waits for the first one's scan.
    assert!(window.scanning());
    window.wait_for_scan();
    assert!(!window.scanning());
    (window, ids[0].clone(), ids[1].clone())
}

/// CONV-050 to CONV-055 and CONV-058: adding and scanning sources, the index's filters and search, the features,
/// the choices and the number check, the report, and removing a source; nothing is written into a source.
#[test]
fn conv_050_the_window_drives_the_studio_model() {
    let temp = tempfile::tempdir().unwrap();
    let (client_dir, server_dir) = sources(temp.path());
    let before = files(temp.path());
    let (mut window, client, server) = add_and_scan(temp.path(), client_dir, server_dir);
    for id in [&client, &server] {
        assert_eq!(
            window.scan_states[id],
            ScanState::Scanned,
            "{}",
            window.status.text()
        );
    }
    let rows = sources::SourcesTab::rows(&window.studio, &window.scan_states);
    assert_eq!(rows[0][1], "client");
    assert_eq!(rows[0][3], "ko1534");
    assert_eq!(rows[0][4], "_us");
    assert_eq!(
        rows[0][6],
        window.studio.scan_of(&client).unwrap().files.len().to_string()
    );
    assert_eq!(rows[1][4], "-");
    assert_eq!(rows[1][7], "scanned");

    // CONV-053: the index lists the catalogue; a search and the source filter narrow it.
    let total = window.catalogue.entries().len();
    assert!(total > 0);
    assert_eq!(window.index.rows.positions.len(), total);
    window.index.search.set_text("item_org");
    window.index.apply(&window.catalogue);
    let found = &window.index.rows.positions;
    assert!(!found.is_empty() && found.len() < total);
    assert!(
        found
            .iter()
            .all(|&at| window.catalogue.entries()[at].name.contains("item_org"))
    );
    window.index.table.selected = Some(0);
    assert_eq!(window.index.selected(), Some(found[0]));
    window.index.search.set_text("");
    window.index.apply(&window.catalogue);

    // CONV-055: one client for every client layer and a server; the number check lists its errors and notes.
    window.apply(Action::ChooseClient(client.clone()));
    window.apply(Action::Choose(Layer::Server, server.clone()));
    assert_eq!(window.studio.choices().complete_client(), Ok(client.as_str()));
    let check = choices::check_lines(&window.studio);
    assert!(
        check[0].starts_with("Compared 1 item, 1 monster and 1 NPC: "),
        "{check:?}"
    );
    assert!(check.iter().any(|line| line.starts_with("error:")), "{check:?}");
    window.apply(Action::Choose(Layer::Server, client.clone()));
    assert!(
        window.status.text().contains("server"),
        "{}",
        window.status.text()
    );
    assert_eq!(window.studio.choices().server(), Some(server.as_str()));

    // CONV-054: the features of the choices, then of the client alone; a missing need names its suppliers.
    let states = window.features.states.clone().unwrap();
    assert_eq!(states.len(), window.studio.features().features.len());
    window.features.view = Some(client.clone());
    window.features.refresh(&window.studio);
    let partial = window
        .features
        .states
        .as_ref()
        .unwrap()
        .iter()
        .position(|state| !state.missing.is_empty())
        .unwrap();
    window.features.table.selected = Some(partial);
    let missing = window.features.missing_lines(&window.studio);
    assert!(
        missing.iter().all(|line| line.starts_with("missing ")),
        "{missing:?}"
    );

    // CONV-058: the report has each source's scan.
    window.refresh();
    window.wait_for_work();
    let report = report::lines(&window.studio, &window.catalogue, None);
    assert!(
        report
            .iter()
            .any(|line| line.starts_with(&format!("Source {client} (client)")))
    );
    assert!(report.iter().any(|line| line.contains("version ko1534")));

    // Removing a source drops its choices and its rows.
    window.apply(Action::RemoveSource(server.clone()));
    assert!(window.studio.source(&server).is_none());
    assert_eq!(window.studio.choices().server(), None);
    assert!(!window.scan_states.contains_key(&server));

    // Only the workspace was written.
    let after = files(temp.path());
    for (path, bytes) in &before {
        assert_eq!(after.get(path), Some(bytes));
    }
    assert!(
        after
            .keys()
            .filter(|path| !before.contains_key(*path))
            .all(|path| path.starts_with("workspace")),
        "{:?}",
        after.keys().collect::<Vec<_>>()
    );
}

/// CONV-057: a recipe saved from the window loads back into a new window with the same sources, choices and
/// output, and saves again to the same file.
#[test]
fn conv_057_the_recipe_round_trips_through_the_window() {
    let temp = tempfile::tempdir().unwrap();
    let (mut window, client, server) = scanned(temp.path());
    window.apply(Action::ChooseClient(client.clone()));
    window.apply(Action::Choose(Layer::Server, server.clone()));
    let out = temp.path().join("out");
    window.recipe.out.set_text(out.display().to_string());
    window.recipe.realm.set_text("my-realm");
    window.recipe.channel.set_text("live");
    let path = temp.path().join("recipes/first.toml");
    window.apply(Action::SaveRecipe(path.clone()));
    window.wait_for_work();
    assert!(path.is_file(), "{}", window.status.text());
    let saved = Recipe::load(&path).unwrap();
    assert_eq!(saved.output.dir, out);
    assert_eq!(saved.output.realm.as_deref(), Some("my-realm"));

    // A window on another workspace, with an unrelated source that the recipe replaces.
    let mut loaded = window_at(temp.path(), "second");
    let other = temp.path().join("other");
    fingerprinted_client(&other);
    loaded.apply(Action::AddSource(SourceKind::Client, other));
    loaded.wait_for_scan();
    loaded.apply(Action::LoadRecipe(path.clone()));
    loaded.wait_for_work();
    assert_eq!(
        loaded.studio.sources(),
        window.studio.sources(),
        "{}",
        loaded.status.text()
    );
    assert_eq!(loaded.studio.choices(), window.studio.choices());
    assert_eq!(loaded.recipe.out.text(), out.display().to_string());
    assert_eq!(loaded.recipe.channel.text(), "live");
    assert!(
        loaded
            .studio
            .sources()
            .iter()
            .all(|source| loaded.scan_states[&source.id] == ScanState::NotScanned)
    );
    let again = temp.path().join("recipes/second.toml");
    loaded.apply(Action::SaveRecipe(again.clone()));
    loaded.wait_for_work();
    assert_eq!(fs::read(&again).unwrap(), fs::read(&path).unwrap());

    // A missing recipe is refused and changes nothing.
    loaded.apply(Action::LoadRecipe(temp.path().join("missing.toml")));
    loaded.wait_for_work();
    assert!(loaded.status.text().starts_with("Not loaded"));
    assert_eq!(loaded.studio.choices(), window.studio.choices());
}

fn window_at(root: &Path, name: &str) -> StudioWindow {
    let workspace = Workspace::open(&root.join(name)).unwrap();
    StudioWindow::new(
        Studio::open(workspace),
        Arc::new(crate::stock_registry().unwrap()),
    )
}

/// CONV-057: the window's build is `cs-convert build`: the same package and report from the same recipe; packing
/// takes the same release number and time, and refuses the same settings before converting.
#[test]
fn conv_057_the_window_builds_what_cs_convert_build_builds() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    let mut window = window(temp.path());
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.wait_for_scan();
    let id = window.studio.sources()[0].id.clone();
    window.apply(Action::ChooseClient(id));

    // The window's build of the current choices, and `cs-convert build` of the recipe the window saves.
    let (window_out, cli_out) = (temp.path().join("window"), temp.path().join("cli"));
    window.recipe.out.set_text(window_out.display().to_string());
    window.recipe.realm.set_text("my-realm");
    window.recipe.channel.set_text("live");
    window.recipe.number.set_text("2");
    window.recipe.created.set_text("2026-01-02T03:04:05Z");
    window.apply(Action::Build);
    assert!(window.building(), "{}", window.status.text());
    window.wait_for_build();
    let built = window.last_build.clone().unwrap();
    assert_eq!(built.output, window_out);
    let recipe = temp.path().join("cli.toml");
    let mut output = window.recipe.output().unwrap();
    output.dir = cli_out.clone();
    window.studio.save_recipe(&recipe, output, Vec::new()).unwrap();
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let code = crate::cli::run(
        &crate::stock_registry().unwrap(),
        ["cs-convert".into(), "build".into(), recipe.into_os_string()],
        &mut stdout,
        &mut stderr,
    );
    let package = |out: &Path| files(&out.join(crate::writer::PACKAGE_NAME));
    assert_eq!(built.result, Ok(code), "{}", String::from_utf8_lossy(&stderr));
    assert_eq!(package(&window_out), package(&cli_out));
    assert_eq!(
        crate::studio::preview::report_lines(&window_out.join("report.json")),
        crate::studio::preview::report_lines(&cli_out.join("report.json"))
    );
    let report = report::lines(&window.studio, &window.catalogue, window.last_build.as_ref());
    assert!(report.iter().any(|line| line.starts_with("Last build: ")));

    // Packing settings: the window takes the release number and time `build --pack` takes, and refuses what it
    // refuses before converting. (T-CONV-09 packs through the same function.)
    let recipe = window
        .studio
        .recipe(window.recipe.output().unwrap(), Vec::new())
        .unwrap();
    window.recipe.pack.checked = true;
    assert!(window.recipe.pack_release(&recipe).unwrap().is_some());
    window.recipe.number.set_text("0");
    assert!(
        window
            .recipe
            .pack_release(&recipe)
            .unwrap_err()
            .contains("release number")
    );
    let unpacked = temp.path().join("unpacked");
    window.recipe.out.set_text(unpacked.display().to_string());
    window.apply(Action::Build);
    assert!(!window.building());
    assert!(
        window.status.text().starts_with("Not built"),
        "{}",
        window.status.text()
    );
    window.recipe.number.set_text("2");
    window.recipe.realm.set_text("");
    window.apply(Action::Build);
    assert!(!window.building());
    assert!(window.status.text().contains("realm"), "{}", window.status.text());
    assert!(!unpacked.exists());
}

/// CONV-056: what has a preview, and a failed preview conversion shows its report lines.
#[test]
fn conv_056_previews_without_a_display() {
    let temp = tempfile::tempdir().unwrap();
    let (mut window, client, _) = scanned(temp.path());
    window.apply(Action::PreviewFeature("hud".into()));
    assert!(!window.previewing());
    assert!(window.status.text().contains("Choose a client source first"));
    window.apply(Action::ChooseClient(client));

    let table = window
        .catalogue
        .entries()
        .iter()
        .position(|entry| entry.format == "tbl")
        .unwrap();
    window.apply(Action::PreviewEntry(table));
    assert!(!window.previewing());
    assert!(
        window.status.text().contains("has no preview"),
        "{}",
        window.status.text()
    );

    // The synthetic client's UI table names no layout, so the HUD preview's package has no HUD window.
    window.apply(Action::PreviewFeature("hud".into()));
    assert!(window.previewing(), "{}", window.status.text());
    window.wait_for_preview();
    let preview = window.preview.current.as_ref().unwrap();
    assert!(!preview.shown());
    assert!(!window.preview.report_lines().is_empty());
    assert_eq!(window.status.level(), cs_tool_shell::StatusLevel::Error);
    let first = preview.package.clone();

    // A pane opening a package is loading until its viewport has loaded the subject in the background, and shows no
    // problem meanwhile; cleared, it shows nothing.
    let mut pane = preview::PreviewPane::new();
    assert!(!pane.loading());
    let hud = cs_viewer::Subject::HudSet {
        set: None,
        ui_scale: None,
        all_windows: false,
    };
    pane.open(
        crate::studio::preview::open_package(first.as_deref().unwrap(), &mut Vec::new()).map(Box::new),
        hud,
    );
    assert!(pane.loading());
    assert_eq!(pane.problem(), None);
    pane.clear();
    assert!(!pane.loading());

    // A second preview replaces the first one's folder.
    window.apply(Action::PreviewFeature("zones".into()));
    window.wait_for_preview();
    let folders = fs::read_dir(crate::studio::preview::previews_dir(window.studio.workspace()))
        .unwrap()
        .count();
    assert!(folders <= 1, "{folders}");
    if let Some(first) = first {
        assert!(!first.exists());
    }
}

/// CONV-050: every tab and the preview side draw headless, before and after a scan.
#[test]
fn conv_050_every_tab_draws_without_a_display() {
    let temp = tempfile::tempdir().unwrap();
    let mut context = Context::new(Theme::neutral()).unwrap();
    let mut platform = HeadlessPlatform::default();
    let mut frame = |window: &mut StudioWindow| {
        for tab in 0..7 {
            window.tabs.selected = tab;
            let mut list = UiDrawList::default();
            context.frame(
                &mut list,
                &UiInput::default(),
                [1280.0, 800.0],
                1.0,
                &mut platform,
                |ui| window.frame(ui),
            );
        }
    };
    let mut empty = window(temp.path());
    frame(&mut empty);
    let (mut scanned, client, _) = scanned(&temp.path().join("scanned"));
    scanned.apply(Action::ChooseClient(client));
    scanned.recipe.pack.checked = true;
    frame(&mut scanned);
    assert!(
        scanned.status.text().starts_with("Scan finished"),
        "{}",
        scanned.status.text()
    );
}

/// A frame of the sources tab with `input`, drawn headless.
fn sources_frame(
    context: &mut Context,
    platform: &mut HeadlessPlatform,
    window: &mut StudioWindow,
    input: UiInput,
) {
    window.tabs.selected = 0;
    let mut list = UiDrawList::default();
    context.frame(&mut list, &input, [1280.0, 800.0], 1.0, platform, |ui| {
        window.frame(ui);
    });
}

fn pointer(x: f32, y: f32, left: cs_ui::input::MouseButtonState) -> UiInput {
    UiInput {
        cursor: Some(cs_ui::input::CursorPosition {
            x: f64::from(x),
            y: f64::from(y),
        }),
        left,
        ..UiInput::default()
    }
}

/// CONV-051 (Q-1852): a column dragged wider is kept in the workspace, off the window's thread, and the window opened
/// again on the workspace shows it at that width.
#[test]
fn conv_051_a_column_drag_persists_across_a_restart() {
    use cs_ui::input::MouseButtonState;

    let temp = tempfile::tempdir().unwrap();
    let mut context = Context::new(Theme::neutral()).unwrap();
    let mut platform = HeadlessPlatform::default();
    let mut first = window(temp.path());
    // Nothing is kept yet: the widths read are none.
    first.wait_for_work();
    sources_frame(&mut context, &mut platform, &mut first, UiInput::default());
    let header = first.sources.table.header;
    let path = first.sources.table.columns[2].width;
    let edge = header.x
        + first.sources.table.columns[..3]
            .iter()
            .map(|column| column.width)
            .sum::<f32>();
    let y = header.y + header.h / 2.0;
    let press = MouseButtonState {
        press: true,
        held: true,
        ..MouseButtonState::default()
    };
    let held = MouseButtonState {
        held: true,
        ..MouseButtonState::default()
    };
    let release = MouseButtonState {
        release: true,
        ..MouseButtonState::default()
    };
    for (x, left) in [(edge, press), (edge + 120.0, held), (edge + 120.0, release)] {
        sources_frame(&mut context, &mut platform, &mut first, pointer(x, y, left));
    }
    assert_eq!(first.sources.table.columns[2].width, path + 120.0);
    first.wait_for_work();
    let kept = fs::read_to_string(first.studio.workspace().columns_path()).unwrap();
    assert!(kept.contains("[tables.sources]"), "{kept}");
    assert!(kept.contains(&format!("Path = {:.1}", path + 120.0)), "{kept}");
    drop(first);

    // The window opened again starts at the default widths and takes the kept ones once read.
    let mut second = window(temp.path());
    second.wait_for_work();
    assert_eq!(second.sources.table.columns[2].width, path + 120.0);
    sources_frame(&mut context, &mut platform, &mut second, UiInput::default());
    assert_eq!(second.sources.table.columns[2].width, path + 120.0);
    assert_eq!(second.sources.table.columns[1].width, 60.0);
}

/// CONV-060 (Q-1852): the sources pane and the report show a client's own build from its `Server.ini` beside the
/// version; a client without the file shows the version alone.
#[test]
fn conv_060_the_sources_pane_and_report_show_the_clients_own_build() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    fs::write(client.join("Server.ini"), "[Version]\r\nFiles=1534\r\n").unwrap();
    let bare = temp.path().join("bare");
    fingerprinted_client(&bare);
    let mut window = window(temp.path());
    window.apply(Action::AddSource(SourceKind::Client, client));
    window.apply(Action::AddSource(SourceKind::Client, bare));
    window.wait_for_work();
    window.wait_for_scan();
    let rows = sources::SourcesTab::rows(&window.studio, &window.scan_states);
    assert_eq!(rows[0][3], "ko1534 (client says 1534)");
    assert_eq!(rows[1][3], "ko1534");
    let lines = report::lines(&window.studio, &window.catalogue, None);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("  version ko1534 (client says 1534): ")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.starts_with("  version ko1534: ")),
        "{lines:?}"
    );
}

/// T-CONV-11 (CONV-050): a scan's catalogue reaches the index tab with its rows made off the window's thread, for the
/// filter the tab had; when the search changed while they were made, the rows follow the new search.
#[test]
fn t_conv_11_the_index_rows_are_made_off_the_frame() {
    let temp = tempfile::tempdir().unwrap();
    let (mut window, _, _) = scanned(temp.path());
    let total = window.catalogue.entries().len();
    assert!(total > 0);
    assert_eq!(window.index.rows.positions.len(), total);

    // A catalogue prepared for the current search is taken as it is.
    window.index.search.set_text("item_org");
    let prepared = index::Prepared::new(window.catalogue.clone(), window.index.query());
    let catalogue = window.index.take(prepared, &window.studio);
    let found = window.index.rows.positions.clone();
    assert!(!found.is_empty() && found.len() < total);
    assert!(
        found
            .iter()
            .all(|&at| catalogue.entries()[at].name.contains("item_org"))
    );
    assert_eq!(window.index.shown, (found.len(), total));

    // One prepared before the search changed is filtered again for the new search.
    let stale = index::Prepared::new(catalogue.clone(), window.index.query());
    window.index.search.set_text("");
    window.index.take(stale, &window.studio);
    assert_eq!(window.index.rows.positions.len(), total);

    // A rescan's catalogue arrives through the worker, and the frame shows it.
    window.apply(Action::Scan);
    window.wait_for_scan();
    assert!(window.indexing.is_none());
    assert_eq!(window.catalogue.entries().len(), total);
    assert_eq!(window.index.rows.positions.len(), total);
}

/// CONV-056 (Q-2220): the HUD preview draws the windows shown on entering the world by default; "All windows" draws
/// every window of the set, from the same subject and without converting again, and turned off goes back.
#[test]
fn conv_056_q_2220_the_hud_preview_s_all_windows_switch() {
    let hud = |all_windows| cs_viewer::Subject::HudSet {
        set: None,
        ui_scale: None,
        all_windows,
    };
    let mut tab = preview::PreviewTab::new();
    tab.show(
        crate::studio::preview::Preview {
            title: "HUD".into(),
            package: None,
            subject: Ok(hud(false)),
            code: 0,
            report: Vec::new(),
            load_warnings: Vec::new(),
            clips: None,
            shown_alone: false,
            worn_by: None,
            screens: Vec::new(),
        },
        None,
    );
    assert_eq!(tab.subject(), Some(hud(false)));
    tab.toggle_all_windows();
    assert!(tab.all_windows);
    assert_eq!(tab.subject(), Some(hud(true)));
    tab.toggle_all_windows();
    assert_eq!(tab.subject(), Some(hud(false)));
    // A subject other than the HUD is not changed by it.
    tab.toggle_all_windows();
    tab.show(
        crate::studio::preview::Preview {
            title: "a model".into(),
            package: None,
            subject: Ok(cs_viewer::Subject::Model("models/a.glb".parse().unwrap())),
            code: 0,
            report: Vec::new(),
            load_warnings: Vec::new(),
            clips: None,
            shown_alone: false,
            worn_by: None,
            screens: Vec::new(),
        },
        None,
    );
    assert!(matches!(tab.subject(), Some(cs_viewer::Subject::Model(_))));
}
