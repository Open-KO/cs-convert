//! Stock layout and text acceptance using the production converter.

#[path = "common/profile_loader.rs"]
mod profile_loader;

use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use cs_convert::{
    index::ClientIndex,
    plugin::Format,
    texture::{TextureFormat, TextureInput},
};
use cs_formats::{
    font::roles,
    layout::{self, LayoutNode, NodeKind},
    strings, texture,
};
use ko_formats::tables::texts::TextTable;
use serde_json::Value;

#[test]
fn t_conv_01_02_and_t_kop_02_stock_layouts_and_strings() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED T-CONV-01, T-CONV-02, T-KOP-02 UI conversion (CS_KO_CLIENT_DIR unset)");
        return;
    };
    let target = env::var_os("CS_CONVERT_TEST_OUTPUT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        std::path::PathBuf::from,
    );
    fs::create_dir_all(&target).unwrap();
    let temporary = tempfile::tempdir_in(target).unwrap();
    let [one, eight] = ["1", "8"].map(|jobs| {
        let out = temporary.path().join(jobs);
        let status = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
            .arg("convert")
            .arg("--client")
            .arg(&client)
            .arg("--out")
            .arg(&out)
            .args(["--only", "uif,ui_table,strings", "--jobs", jobs])
            .output()
            .unwrap()
            .status;
        assert!(status.success(), "stock UI conversion failed ({status})");
        out
    });

    let files = files_under(&one);
    assert!(files == files_under(&eight), "T-CONV-01 output paths differ");
    assert_eq!(
        files
            .iter()
            .filter(|file| fs::read(one.join(file)).unwrap() != fs::read(eight.join(file)).unwrap())
            .count(),
        0,
        "T-CONV-01 output bytes differ",
    );
    println!(
        "T-CONV-01 compared {} UI conversion files byte for byte",
        files.len()
    );

    let package = one.join("ko1534.base");
    let layouts = files
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "cslayout"));
    let mut nodes = 0;
    let mut layout_count = 0;
    let mut point_textures = BTreeSet::new();
    for path in layouts {
        if path.starts_with("ko1534.base/ui") {
            continue;
        }
        let layout = layout::read(&fs::read(one.join(path)).unwrap())
            .unwrap_or_else(|_| panic!("LAY-003 stock layout limits"));
        assert_eq!(layout.design_size, [1024, 768]);
        inspect_tree(&layout.root, &mut nodes, &mut point_textures);
        layout_count += 1;
    }
    // MAP-742 adds a status area and MAP-833 removes duplicate seal areas. MAP-819 and MAP-445 (two
    // layouts) and Q-1553's MAP-210, MAP-821 and MAP-230 columns (nine) are not converted
    // (`windows::unconverted_file`). CONV-012 (Q-1567): layouts are rooted at the UI table's columns, so MAP-725's 47
    // layouts in no column (its by-name exceptions aside) are unused: 46 fewer, as MAP-127's obsolete `char_select` was
    // never converted. MAP-700's three helper layouts, in no column either, were already omitted.
    // `--all` still converts the 262 layouts and 20,600 nodes.
    assert_eq!((layout_count, nodes), (216, 16_694));
    assert!(point_textures.iter().all(|id| package.join(id).is_file()));
    let report: Value = serde_json::from_slice(&fs::read(one.join("report.json")).unwrap()).unwrap();
    assert!(
        report["deviations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["requirement"] != "MAP-417")
    );
    let missing = |owner: &str, extension: &str| {
        report["missing_references"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| {
                entry["reason"] == "not_indexed"
                    && entry["file"].as_str().is_some_and(|file| file.ends_with(owner))
            })
            .filter_map(|entry| entry["reference"].as_str())
            .map(|path| path.to_ascii_lowercase().replace('\\', "/"))
            .filter(|path| path.ends_with(extension))
            .collect::<BTreeSet<_>>()
            .len()
    };
    let invalid = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["reason"].as_str())
        .filter(|reason| reason.starts_with("MAP-123: invalid texture reference "))
        .collect::<BTreeSet<_>>()
        .len();
    // CONV-012 (Q-1567): 18 with `--all`; two of the missing textures are named only by MAP-725's unused layouts.
    assert_eq!(missing(".uif", ".dxt") + invalid, 16);
    // MAP-445: the table no longer refers to column 107's layout, which is not shipped.
    assert_eq!(missing("uis_us.tbl", ".uif"), 16);
    let recorded = report["ui_point_textures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert!(recorded == point_textures.iter().map(String::as_str).collect::<BTreeSet<_>>());

    let windows = layout::registry::read(&fs::read(package.join(layout::registry::ASSET_ID)).unwrap())
        .unwrap_or_else(|_| panic!("LAY-040 stock registry failed to parse"));
    // The MAP-445 (34, 107), MAP-819 (79, 109), MAP-821 (113 to 117), MAP-230 (223 to 225) and MAP-210
    // (53) columns are not registered.
    assert_eq!(windows.len(), 213);
    assert_eq!(windows["mall"].layout, windows["shop"].layout);
    // MAP-636: the siege dialog and the castle windows under their own names.
    assert_eq!(windows["confirm_box"].layout, windows["nation_confirm"].layout);
    for name in [
        "castle_admin",
        "castle_tariff",
        "castle_collect",
        "castle_rate",
        "castle_rate_message",
    ] {
        assert!(windows[name].layout.is_some(), "MAP-636: {name}");
    }
    assert!(!windows.contains_key("co_warfaretaxrate"));
    assert!(
        !windows.contains_key("co_help"),
        "MAP-700 omits the orphan help layout"
    );
    for name in ["help", "command_prompt", "end_screen"] {
        assert!(windows[name].layout.is_some(), "MAP-700/MAP-875: {name}");
    }
    assert!(matches!(
        windows["splash"].layout,
        Some(layout::registry::WindowLayout::Shared(_))
    ));
    assert!(matches!(
        windows["login"].layout,
        Some(layout::registry::WindowLayout::ByNation(_))
    ));
    for nation in [1, 2] {
        let id = windows["login"]
            .layout
            .as_ref()
            .unwrap()
            .for_nation(nation)
            .unwrap();
        let login = layout::read(&fs::read(package.join(id)).unwrap()).unwrap();
        let mut pending = vec![&login.root];
        let mut loops = 0;
        while let Some(node) = pending.pop() {
            pending.extend(&node.children);
            if let NodeKind::Image {
                animated: true, fps, ..
            } = node.kind
                && node.children.len() == 50
            {
                assert_eq!(fps, 6.0, "MAP-121 and Q-308: 50-frame login loop");
                loops += 1;
            }
        }
        assert!(loops > 0, "MAP-121 and Q-308: expected a login loop");
    }
    assert!(windows["chat"].save_position);
    for (name, edge, after) in [
        ("chat", layout::registry::AnchorEdge::TopLeft, "task_bar"),
        ("minimap", layout::registry::AnchorEdge::BottomLeft, "hp_bar"),
    ] {
        assert!(matches!(
            &windows[name].place,
            layout::registry::Placement::Anchor(anchor)
                if anchor.edge == edge && anchor.after.as_deref() == Some(after)
        ));
    }
    assert!(
        matches!(windows["world_map"].place, layout::registry::Placement::ByWidth(ref widths) if widths.len() == 3)
    );
    println!(
        "T-CONV-02 {layout_count} layouts, {nodes} nodes (0 over LAY-003 limits), {} point-filtered textures, 16 missing textures, 16 missing table paths",
        recorded.len()
    );

    let index = ClientIndex::build(Path::new(&client)).unwrap();
    check_texture_sizes(&index, &package, &point_textures);
    let stock = TextTable::read(index.open("data/texts_us.tbl").unwrap()).unwrap();
    let source = fs::read(package.join("strings/en/ko.toml")).unwrap();
    let strings = strings::parse_source("en", "ko", &source)
        .unwrap_or_else(|_| panic!("STR-003 stock strings failed to parse"));
    let rows = strings
        .entries
        .keys()
        .filter(|id| id.as_str().starts_with("ko.text."))
        .count();
    // KOP-020 converts every text except MAP-819's store and web page texts and (Q-1553) MAP-821's rental
    // texts that no other mapping binds.
    let skipped = |id: u32| {
        matches!(id, 10500 | 10501 | 10504..=10506)
            || ((10701..=10760).contains(&id) && !matches!(id, 10711 | 10714 | 10737 | 10747 | 10748 | 10760))
    };
    let skipped_rows = stock.rows.iter().filter(|row| skipped(row.id)).count();
    assert_eq!(skipped_rows, 53, "MAP-819 (5) and MAP-821 (48) texts left out");
    assert_eq!(rows, stock.rows_read() - skipped_rows);
    assert!(stock.rows.iter().all(|row| {
        let text = strings.entries.get(format!("ko.text.{}", row.id).as_str());
        if skipped(row.id) {
            text.is_none()
        } else {
            text.is_some_and(|text| text.is_empty() == row.text.is_empty())
        }
    }));
    let literals = strings
        .entries
        .keys()
        .filter(|id| id.as_str().starts_with("ko.ui."))
        .count();
    assert_eq!(report["string_rows"]["literal_rows"], literals);
    // MAP-700 excludes the orphan layout's literals; the layouts left out above (MAP-819, MAP-445, Q-1553)
    // take theirs. CONV-012 (Q-1567): so do MAP-725's unused layouts (4,493 with `--all`).
    assert_eq!(literals, 3_779, "MAP-700 orphan layout literals are excluded");
    println!("T-KOP-02 {rows} text rows and {literals} layout literals in one namespace source");

    let fonts = roles::read(&fs::read(package.join(roles::ASSET_ID)).unwrap()).unwrap();
    assert_eq!(fonts.role("banner").unwrap().size, 33.0);
    assert_eq!(fonts.role("ui").unwrap().fallback, ["hangul"]);
    let metadata: toml::Table = toml::from_slice(&fs::read(package.join("package.toml")).unwrap())
        .unwrap_or_else(|_| panic!("PKG-084 package metadata failed to parse"));
    assert!(metadata["licences"]["OFL-1.1"].is_array());
    t_kop_25_t_kop_11_assembled_profile(&package, &strings);

    let result = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("verify")
        .arg("--client")
        .arg(&client)
        .arg("--out")
        .arg(&one)
        .output()
        .unwrap();
    let summary: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(result.status.success(), "MAP-463: {}", summary["failures"]);
    assert_eq!(summary["counts"]["MAP-463 settings layouts"], 5);
    assert_eq!(summary["counts"]["MAP-463 settings texts"], 7);
}

fn files_under(root: &Path) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                pending.push(path);
            } else {
                files.insert(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files
}

fn inspect_tree(node: &LayoutNode, nodes: &mut usize, textures: &mut BTreeSet<String>) {
    *nodes += 1;
    if let NodeKind::Image {
        texture: Some(id), ..
    } = &node.kind
    {
        textures.insert(id.clone());
    }
    for child in &node.children {
        inspect_tree(child, nodes, textures);
    }
}

fn check_texture_sizes(index: &ClientIndex, package: &Path, assets: &BTreeSet<String>) {
    for id in assets {
        let bytes = fs::read(package.join(id)).unwrap();
        let info = texture::read(&bytes)
            .unwrap_or_else(|_| panic!("MAP-123 invalid converted layout texture"))
            .info();
        let source = info
            .metadata
            .source
            .and_then(|source| source.strip_prefix("cs-convert: "))
            .expect("MAP-123 layout texture provenance");
        let parsed = TextureFormat
            .read_named(source, index.open(source).unwrap())
            .unwrap_or_else(|_| panic!("MAP-123 invalid original layout texture"));
        let dimensions = match parsed.data {
            TextureInput::Dxt(record) => (record.levels[0].layout.width, record.levels[0].layout.height),
            TextureInput::Direct(image) => (image.width, image.height),
            _ => panic!("MAP-123 unexpected layout texture container"),
        };
        assert_eq!(
            (info.width, info.height),
            dimensions,
            "MAP-123 layout texture extent"
        );
    }
}

fn t_kop_25_t_kop_11_assembled_profile(package: &Path, ko: &strings::StringTable) {
    use cs_formats::layout::registry::{self, Placement};
    use cs_profile::{FolderSource, MemorySource, ProfileSource, engine};
    use toml::Value as Toml;

    let translated = strings::parse_source(
        "en",
        "settings",
        &fs::read(package.join("strings/en/settings.toml")).unwrap(),
    )
    .unwrap();
    assert!(package.join("profile/ui/quests_party.toml").is_file());
    assert!(!package.join("profile/nqp.toml").exists());
    let folder = FolderSource::new(package);
    let mut source = MemorySource::new();
    for id in folder.list("profile/").unwrap() {
        source.insert(&id, fs::read(package.join(&id)).unwrap());
    }
    let windows = registry::read(&fs::read(package.join(registry::ASSET_ID)).unwrap()).unwrap();
    let variants = windows["helper"].layout.as_ref().unwrap();
    for nation in [1, 2] {
        let id = variants.for_nation(nation).unwrap();
        source.insert(id, fs::read(package.join(id)).unwrap());
    }
    source.insert("strings/en/ko.csstr", strings::write(ko).unwrap());
    source.insert("strings/en/settings.csstr", strings::write(&translated).unwrap());
    let skill_strings = strings::parse_source(
        "en",
        "skills",
        &fs::read(package.join("strings/en/skills.toml")).unwrap(),
    )
    .unwrap();
    source.insert("strings/en/skills.csstr", strings::write(&skill_strings).unwrap());
    let profile = profile_loader::load(&source, package);
    let settings = profile.front_data().settings.as_ref().unwrap();
    assert_eq!(settings.schema["audio.music"].default, Some(Toml::Boolean(true)));
    assert_eq!(
        settings.schema["audio.effects"].default,
        Some(Toml::Boolean(true))
    );
    assert_eq!(
        settings.schema["interface.buffs_per_row"].scope,
        cs_profile::settings_schema::Scope::Session
    );
    assert_eq!(settings.schema["interface.buffs_per_row"].default, Some(0.into()));
    assert_eq!(settings.locked["interface.damage_numbers"], Toml::Boolean(false));

    let entries = settings.document["window"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    for entry in entries {
        for page in entry["pages"].as_array().unwrap() {
            assert!(ko.entries.contains_key(page["title"].as_str().unwrap()));
        }
        assert!(
            ko.entries
                .contains_key(entry["stats_line"]["text"].as_str().unwrap())
        );
    }
    for text in settings.document["messages"].as_table().unwrap().values() {
        assert!(ko.entries.contains_key(text.as_str().unwrap()));
    }
    let helper = &entries[0];
    assert_eq!(helper["name"].as_str(), Some("helper"));
    assert_eq!(helper["reopen"].as_str(), Some("first"));
    assert_eq!(
        translated
            .entries
            .keys()
            .filter(|id| {
                id.as_str()
                    .strip_prefix("settings.action.")
                    .and_then(|action| action.split_once('.'))
                    .is_some_and(|(action, _)| {
                        matches!(action, "hotkey" | "hotkey_page" | "window" | "familiar_bar")
                    })
            })
            .count(),
        33,
        "MAP-457: labels for parameterised actions"
    );

    assert_eq!(windows["helper"].place, Placement::Centre { offset: [0, 0] });
    assert_eq!(windows["helper"].centre_on.as_deref(), Some("area_default"));
    let [karus, mut el_morad] = [1, 2].map(|nation| {
        let asset = variants.for_nation(nation).unwrap();
        layout::read(&fs::read(package.join(asset)).unwrap()).unwrap()
    });
    let pages = helper["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 4);
    let menu = karus.root.find_child("group_help_menu").unwrap();
    assert!(
        karus
            .root
            .find_path(["group_option", "group_help_menu"])
            .is_none()
    );
    let tree = menu.find_child("tree_help_menu").unwrap();
    let template = menu.find_child("btn_help_menu_default").unwrap();
    let origin = [tree.rect[0] + 3, tree.rect[1]];
    let step = [0, template.rect[3] - template.rect[1] + 15];
    let journal = &profile.front_data().helper;
    let help_menu = journal.help_menu.as_ref().unwrap();
    assert_eq!(
        help_menu.template, "group_help_menu/btn_help_menu_default",
        "HLP-015"
    );
    assert_eq!(help_menu.origin.map(i32::from), origin, "HLP-015");
    assert_eq!(help_menu.step.map(i32::from), step, "HLP-015");
    let options = journal.tabs.iter().find(|tab| tab.name == "options").unwrap();
    assert_eq!(options.groups, ["group_help_menu", "group_option"], "MAP-702");
    let help_tree = engine::front::screen_path(&profile, "helper", "tree_help").unwrap();
    assert_eq!(help_tree, "group_help_sub_menu/tree_help_menu", "MAP-542");
    assert!(matches!(
        karus.root.find_path(help_tree.split('/')).unwrap().kind,
        NodeKind::Tree
    ));
    for (entry, page) in pages.iter().enumerate() {
        let selector = &page["selector"];
        assert_eq!(
            selector["template"].as_str(),
            Some("group_help_menu/btn_help_menu_default")
        );
        assert_eq!(selector["origin"], Toml::try_from(origin).unwrap());
        assert_eq!(selector["step"], Toml::try_from(step).unwrap());
        assert_eq!(selector["entry"].as_integer(), Some(entry as i64));
        assert_eq!(selector["mark"].as_str(), Some("chosen"));
    }
    let buff_slider = helper["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|control| {
            control["kind"].as_str() == Some("slider")
                && control["setting"].as_str() == Some("interface.buffs_per_row")
        })
        .unwrap();
    assert_eq!(buff_slider["positions"], Toml::try_from([0, 20]).unwrap());

    for (id, hidden) in [("img_seed", false), ("img_misel", true)] {
        assert_eq!(karus.root.find_child(id).unwrap().hidden, hidden);
        let portrait = el_morad
            .root
            .children
            .iter_mut()
            .rev()
            .find(|node| node.id == id)
            .unwrap();
        assert_eq!(portrait.hidden, !hidden);
        portrait.hidden = hidden;
    }
    let seed_path = ["group_option", "group_option_game"];
    let karus_game = karus.root.find_path(seed_path).unwrap();
    let game = el_morad
        .root
        .children
        .iter_mut()
        .find(|node| node.id == seed_path[0])
        .unwrap()
        .children
        .iter_mut()
        .find(|node| node.id == seed_path[1])
        .unwrap();
    for id in ["str_seed", "str_seed_back"] {
        let NodeKind::Text(karus) = &karus_game.find_child(id).unwrap().kind else {
            panic!("seed label")
        };
        let NodeKind::Text(el_morad) = &mut game.children.iter_mut().find(|node| node.id == id).unwrap().kind
        else {
            panic!("seed label");
        };
        assert!(matches!(&karus.text, Some(layout::TextValue::Id(id)) if id.as_str() == "ko.text.7437"));
        assert!(matches!(&el_morad.text, Some(layout::TextValue::Id(id)) if id.as_str() == "ko.text.7438"));
        el_morad.text.clone_from(&karus.text);
    }
    assert_eq!(karus, el_morad);

    let setup = windows["settings"]
        .layout
        .as_ref()
        .unwrap()
        .for_nation(1)
        .unwrap();
    assert_eq!(setup, "ui/ko_setup.cslayout");
    assert_eq!(
        windows["settings"].place,
        Placement::CentreOnShow { offset: [0, 0] }
    );
    let setup = layout::read(&fs::read(package.join(setup)).unwrap()).unwrap();
    assert_eq!(setup.design_size, [1024, 768]);
    assert!(
        setup
            .root
            .find_path(["page_setup", "sld_view"])
            .unwrap()
            .children
            .len()
            >= 2
    );
    let bindings = profile.front_data().bindings.as_ref().unwrap();
    assert!(bindings.iter().all(|binding| {
        !matches!(binding.action.as_str(), "stats_overlay" | "stats_page")
            && !binding.keys.iter().any(|chord| chord.key == "F12")
            && binding
                .action
                .strip_prefix("window:")
                .is_none_or(|window| windows.contains_key(window))
            && translated
                .entries
                .contains_key(format!("settings.action.{}", binding.action.replace(':', ".")).as_str())
    }));
    let helper = bindings
        .iter()
        .find(|binding| binding.action == "window:helper")
        .unwrap();
    assert_eq!(helper.keys[0].key, "F10");
    let screenshot = bindings
        .iter()
        .find(|binding| binding.action == "screenshot")
        .unwrap();
    assert_eq!(screenshot.keys[0].key, "NumpadSubtract");
    for (role, _) in engine::controls::MESSAGE_ROLES {
        let message = engine::controls::message(&profile, role).unwrap();
        assert!(ko.entries.contains_key(message.text.as_str()));
    }
    for id in [
        "ko.cmd.moviemode",
        "ko.cmd.m",
        "ko.cmd.r",
        "ko.cmd.z",
        "ko.cmd.goto",
    ] {
        assert!(ko.entries.contains_key(id));
    }
    assert!(ko.entries["ko.text.3002"].contains("{name}"));
    assert!(ko.entries["ko.text.7632"].contains("{seconds}"));
    println!(
        "T-KOP-25 and T-KOP-11 checked two helper variants, six setup pages, {} binding rows and eight control messages",
        bindings.len()
    );
}
