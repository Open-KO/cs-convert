use super::*;

/// A node of a test layout: kind, ID, rectangle and children.
struct N(&'static str, String, [i32; 4], Vec<N>);

fn n(kind: &'static str, id: &str, rect: [i32; 4], children: Vec<N>) -> N {
    N(kind, id.to_owned(), rect, children)
}

fn write(node: &N, path: &str, out: &mut String) {
    let N(kind, id, rect, children) = node;
    *out += &format!("[[{path}]]\nid = \"{id}\"\nkind = \"{kind}\"\nrect = {rect:?}\n");
    if matches!(*kind, "text" | "entry") {
        *out += "font = { role = \"ui\", size = 9.0 }\ncolour = 4294967040\n";
    }
    if *kind == "area" {
        *out += "area_kind = \"party\"\n";
    }
    if *kind == "list" {
        *out += "font = { role = \"ui\", size = 9.0 }\nrow_colour = 4026531839\n";
    }
    for child in children {
        write(child, &format!("{path}.children"), out);
    }
}

fn layout(rect: [i32; 4], children: Vec<N>) -> LayoutNode {
    let mut text =
        format!("format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = {rect:?}\n");
    for child in &children {
        write(child, "root.children", &mut text);
    }
    layout::read(text.as_bytes()).unwrap().root
}

fn image(rect: [i32; 4]) -> N {
    n("image", "", rect, vec![])
}

fn ids_of(node: &LayoutNode) -> Vec<&str> {
    node.children.iter().map(|child| child.id.as_str()).collect()
}

fn at<'a>(node: &'a LayoutNode, id: &str) -> &'a LayoutNode {
    node.find_child(id)
        .unwrap_or_else(|| panic!("no `{id}` in {:?}", ids_of(node)))
}

#[test]
fn map_198f_the_later_party_window_has_its_rows_on_the_root() {
    let row = |k: i32| {
        n(
            "window",
            &format!("Base_Party{k}"),
            [173, 25 + 60 * k, 313, 85 + 60 * k],
            vec![
                n(
                    "window",
                    "bg_small",
                    [6, 4, 121, 27],
                    vec![image([0, 0, 115, 23])],
                ),
                n(
                    "window",
                    "bg_normal",
                    [6, 4, 136, 33],
                    vec![image([0, 0, 130, 29]), image([0, 29, 130, 30])],
                ),
                n(
                    "window",
                    "base_choice",
                    [1, 0, 140, 60],
                    vec![image([0, 0, 139, 60])],
                ),
                n("button", "btn_up", [121, 4, 135, 18], vec![image([0, 0, 14, 14])]),
                n(
                    "button",
                    "btn_down",
                    [121, 18, 135, 32],
                    vec![image([0, 0, 14, 14])],
                ),
                n("area", "area", [9, 37, 25, 53], vec![]),
                n("text", "str_name", [29, 36, 121, 56], vec![]),
                n("progress", "progress_mp", [10, 17, 117, 22], vec![]),
                n("progress", "progress_hp", [10, 8, 117, 14], vec![]),
                n("button", "BtnCheckTP", [9, 37, 25, 53], vec![]),
                n(
                    "window",
                    "meterbar",
                    [6, 25, 121, 36],
                    vec![n("progress", "progress_meter", [4, 2, 111, 6], vec![])],
                ),
                image([0, 56, 140, 60]),
            ],
        )
    };
    let mut children = vec![
        n("image", "img_voice", [11, 1, 164, 25], vec![]),
        n("image", "img_soundrev0", [133, 35, 168, 68], vec![]),
        n("image", "topbar", [176, 1, 308, 25], vec![]),
        n(
            "window",
            "Base_menu",
            [318, 6, 422, 112],
            vec![n("button", "btn_out", [4, 2, 93, 22], vec![])],
        ),
        n("window", "Base_Rank", [171, 0, 171, 0], vec![]),
        n("button", "btn_voice", [182, 6, 196, 20], vec![]),
        n("window", "base_option", [2, 439, 168, 630], vec![]),
        n("window", "base_Voice0", [4, 31, 169, 77], vec![]),
        n("button", "btn_party", [291, 5, 307, 21], vec![]),
        n("text", "str_Count", [175, 27, 293, 61], vec![]),
        n("button", "auto_rejoin", [288, 508, 312, 532], vec![]),
        image([0, 0, 160, 600]),
    ];
    children.extend((0..8).map(row));
    let mut root = layout([0, 0, 422, 630], children);
    assert!(
        party_names()
            .iter()
            .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
    );
    rewrite_party(&mut root).unwrap();

    assert_eq!(root.rect, [0, 0, 142, 505]);
    for gone in [
        "img_voice",
        "img_soundrev0",
        "Base_menu",
        "Base_Rank",
        "btn_voice",
        "base_option",
        "base_Voice0",
        "auto_rejoin",
        "Base_Party0",
    ] {
        assert!(root.find_child(gone).is_none(), "{gone}");
    }
    // The voice column's own art is wholly left of the rows, so it goes too.
    assert!(root.children.iter().all(|child| child.rect[2] > 0));
    assert_eq!(at(&root, "topbar").rect, [5, 1, 137, 25]);
    assert_eq!(at(&root, "btn_party").rect, [120, 5, 136, 21]);
    // Row 1, from (173, 85): its area covers the row and holds its art, first so that it is drawn under the rest.
    let area = at(&root, "Area_1");
    assert_eq!(area.rect, [2, 85, 142, 145]);
    assert!(matches!(area.kind, layout::NodeKind::Area { .. }));
    assert_eq!(area.children.len(), 3);
    assert_eq!(area.children[0].rect, [6, 4, 136, 33]);
    assert_eq!(area.children[2].rect, [0, 56, 140, 60]);
    let first = root
        .children
        .iter()
        .position(|child| child.id == "Area_1")
        .unwrap();
    let up = root
        .children
        .iter()
        .position(|child| child.id == "btn_up_1")
        .unwrap();
    assert!(first < up);
    assert_eq!(at(&root, "a01").rect, [11, 122, 27, 138]);
    assert_eq!(at(&root, "progress_hp_1").rect, [12, 93, 119, 99]);
    assert_eq!(at(&root, "progress_mp_1_curse").rect, [12, 102, 119, 107]);
    assert_eq!(at(&root, "btn_down_1").rect, [123, 103, 137, 117]);
    let name = at(&root, "static_name_1");
    assert!(matches!(name.kind, layout::NodeKind::Static));
    assert_eq!(name.rect, [31, 121, 123, 141]);
    assert_eq!(name.children.len(), 1);
    assert!(matches!(name.children[0].kind, layout::NodeKind::Text(_)));
    assert_eq!(name.children[0].rect, [0, 0, 92, 20]);
    for gone in [
        "bg_small",
        "base_choice",
        "BtnCheckTP",
        "meterbar",
        "bg_normal",
        "str_name",
        "progress_hp",
    ] {
        assert!(root.find_child(gone).is_none(), "{gone}");
    }
    assert!(at(&root, "btn_up_1").children.len() == 1);
    assert_eq!(PARTY_BLANK.len(), 24);
    assert!(PARTY_BLANK.contains(&"progress_hp_7_lasting"));
}

/// 2613's shop file as the later step sees it: its two tabs, the pages, one shop cell and one bag cell, the basket's
/// cells and, with `counts`, the basket's counts (200 to 213) and a bag count.
fn later_shop(counts: bool) -> LayoutNode {
    let tab = |id: &str, commit: &str, other: &str| {
        n(
            "window",
            id,
            [0, 282, 412, 510],
            vec![
                image([12, 2, 412, 228]),
                n("image", "img_realmpoint", [45, 148, 64, 171], vec![]),
                n("image", "img_noah", [43, 150, 64, 175], vec![]),
                n("text", "text_information", [43, 200, 377, 216], vec![]),
                n("text", "text_totalpoint", [172, 173, 259, 186], vec![]),
                n("text", "text_totalmsg", [187, 156, 247, 169], vec![]),
                n("button", "btn_refresh", [341, 152, 378, 188], vec![]),
                n("button", commit, [271, 150, 329, 188], vec![]),
                n("button", other, [150, 9, 273, 34], vec![]),
                n("text", "text_weight", [93, 173, 168, 186], vec![]),
                n("text", "text_mypoint", [70, 153, 170, 166], vec![]),
            ],
        )
    };
    let mut children = vec![
        n("text", "text_title", [131, 23, 296, 42], vec![]),
        tab("base_tab_itembuy", "btn_buy", "btn_tab_item_sell"),
        tab("base_tab_itemsell", "btn_sell", "btn_tab_item_buy"),
        n("button", "btn_page_up", [281, 279, 305, 303], vec![]),
        n("text", "string_max_page", [329, 285, 350, 298], vec![]),
        n("text", "string_page", [304, 285, 325, 298], vec![]),
        n("text", "", [325, 285, 329, 298], vec![]),
        n("area", "0", [57, 73, 100, 116], vec![]),
        n("area", "0", [40, 522, 83, 565], vec![]),
    ];
    for cell in 0..14 {
        let (x, y) = (42 + 49 * (cell % 7), 329 + 49 * (cell / 7));
        children.push(n("area", &cell.to_string(), [x, y, x + 43, y + 43], vec![]));
    }
    if counts {
        for cell in 0..14 {
            let (x, y) = (42 + 49 * (cell % 7), 354 + 49 * (cell / 7));
            children.push(n(
                "text",
                &(200 + cell).to_string(),
                [x, y, x + 43, y + 13],
                vec![],
            ));
        }
        children.push(n("text", "0", [40, 545, 83, 558], vec![]));
    }
    let mut root = layout([0, 0, 422, 746], children);
    if let layout::NodeKind::Text(text) = &mut root.children[0].kind {
        text.text = Some(layout::TextValue::Literal("title".into()));
    }
    root
}

/// MAP-198F (Q-2413): the later shop keeps both tabs, each with the money in `string_item_name` and the money
/// button; the basket's cells, and not the shop's or the bag's of the same numbers, take unique names.
#[test]
fn map_198f_q2413_the_later_shop_keeps_both_tabs_with_the_basket() {
    // Without the basket's counts the rewrite does not apply.
    assert!(rewrite_shop(&mut later_shop(false)).is_err());
    let mut root = later_shop(true);
    rewrite_shop(&mut root).unwrap();
    assert!(matches!(&at(&root, "text_title").kind, layout::NodeKind::Text(text) if text.text.is_none()));
    let ids = ids_of(&root);
    assert_eq!(ids.iter().filter(|id| **id == "0").count(), 3);
    // Q-2583: each basket cell and its count text have names of their own: the area alone is `basket_<n>`.
    for cell in 0..14 {
        for (id, text) in [
            (format!("basket_{cell}"), false),
            (format!("basket_count_{cell}"), true),
        ] {
            let kinds: Vec<bool> = root
                .children
                .iter()
                .filter(|child| child.id == id)
                .map(|child| matches!(child.kind, layout::NodeKind::Text(_)))
                .collect();
            assert_eq!(kinds, [text], "{id}");
        }
    }
    assert!(ids.contains(&"basket_13") && ids.contains(&"string_max_page"));
    for (tab, commit) in [("base_tab_itembuy", "btn_buy"), ("base_tab_itemsell", "btn_sell")] {
        let group = at(&root, tab);
        assert_eq!(
            ids_of(group),
            [
                "",
                "btn_gold",
                "text_information",
                "text_totalpoint",
                "text_totalmsg",
                "btn_refresh",
                commit,
                if commit == "btn_buy" {
                    "btn_tab_item_sell"
                } else {
                    "btn_tab_item_buy"
                },
                "text_weight",
                "string_item_name",
            ]
        );
        let money = at(group, "btn_gold");
        assert!(matches!(money.kind, layout::NodeKind::Button { .. }));
        assert_eq!((money.rect, money.children.len()), ([43, 150, 64, 175], 1));
    }
    // Q-2461: the page texts stay as the file has them, the "/" with them.
    assert_eq!(at(&root, "string_page").rect, [304, 285, 325, 298]);
    assert!(
        root.children
            .iter()
            .any(|child| child.id.is_empty() && child.rect == [325, 285, 329, 298])
    );
    // IWN-063A: the basket names its cells and each mode's controls in its own tab.
    let basket = shop_basket(false);
    let cells = basket["cells"].as_array().unwrap();
    assert_eq!((cells.len(), cells[13].as_str()), (14, Some("basket_13")));
    assert!(basket.get("counts").is_none());
    // Q-2583: with `counts`, the texts in the cells' order; the binding is written so only where the engine takes it.
    let counted = shop_basket(true);
    let counts = counted["counts"].as_array().unwrap();
    assert_eq!((counts.len(), counts[13].as_str()), (14, Some("basket_count_13")));
    let schema = cs_profile::engine::profile_schema().unwrap();
    let entry = schema.entry("iwn.shop.basket").unwrap();
    assert!(entry.ty.from_toml(&basket).is_ok());
    assert_eq!(entry.ty.from_toml(&counted).is_ok(), basket_counts_declared());
    assert_eq!(
        basket["buy"]["tab"].as_str(),
        Some("base_tab_itemsell/btn_tab_item_buy")
    );
    assert_eq!(
        basket["sell"]["tab"].as_str(),
        Some("base_tab_itembuy/btn_tab_item_sell")
    );
    assert_eq!(
        basket["sell"]["commit"].as_str(),
        Some("base_tab_itemsell/btn_sell")
    );
    assert_eq!(
        basket["buy"]["clear"].as_str(),
        Some("base_tab_itembuy/btn_refresh")
    );
    let search = shop_search();
    let search: Vec<&str> = search
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(search, ["root", "base_tab_itembuy", "base_tab_itemsell"]);
}

#[test]
fn map_198f_the_later_trade_button_of_the_other_player_is_made_of_its_pictures() {
    let label = || vec![n("text", "", [0, 0, 165, 36], vec![])];
    let mut root = layout(
        [0, 0, 427, 675],
        vec![
            n("image", "img_trade_other_down", [223, 336, 388, 372], label()),
            n("image", "img_trade_other_normal", [223, 336, 388, 372], label()),
            n("button", "btn_trade_my", [42, 336, 207, 372], vec![]),
            n("list", "list_iteminfo", [20, 400, 400, 600], vec![]),
        ],
    );
    rewrite_trade(&mut root).unwrap();
    assert_eq!(
        ids_of(&root),
        ["btn_trade_other", "btn_trade_my", "list_iteminfo"]
    );
    // IWN-083A (MAP-416, Q-2597): the list of the partner's items is white where the engine writes it.
    let layout::NodeKind::List { row_colour, .. } = root.children[2].kind else {
        panic!("a list")
    };
    let white = super::super::trade_log_declared();
    assert_eq!(row_colour, if white { TRADE_LOG_COLOUR } else { 0xEFFF_FFFF });
    let button = &root.children[0];
    assert!(matches!(button.kind, layout::NodeKind::Button { .. }));
    assert_eq!(button.rect, [223, 336, 388, 372]);
    let roles: Vec<u32> = button.children.iter().map(|child| child.role).collect();
    assert_eq!(roles, [0, 3]);
    assert!(
        button
            .children
            .iter()
            .all(|child| child.rect == [0, 0, 165, 36] && child.children.len() == 1)
    );
}

#[test]
fn map_198f_the_later_exit_menu_is_its_small_panel() {
    let label = || n("text", "text", [0, 0, 142, 34], vec![]);
    let mut root = layout(
        [0, 0, 556, 544],
        vec![
            n(
                "window",
                "UI_0",
                [0, 0, 556, 544],
                vec![n("button", "btn_exit", [359, 457, 501, 491], vec![])],
            ),
            n(
                "window",
                "UI_1",
                [141, 114, 408, 404],
                vec![
                    n("window", "BG", [0, 0, 267, 290], vec![]),
                    n("button", "btn_exit", [64, 127, 206, 161], vec![label()]),
                    n("button", "btn_chr", [64, 63, 206, 97], vec![label()]),
                    n("button", "btn_cancel", [64, 190, 206, 224], vec![label()]),
                ],
            ),
        ],
    );
    rewrite_exit_menu(&mut root).unwrap();
    assert_eq!(root.rect, [141, 114, 408, 404]);
    assert_eq!(ids_of(&root), ["BG", "btn_exit", "btn_chr", "btn_cancel"]);
    assert_eq!(at(&root, "btn_exit").rect, [64, 127, 206, 161]);
    // Q-2413: the empty labels name the client's words.
    let words: Vec<String> = ["btn_chr", "btn_exit", "btn_cancel"]
        .iter()
        .map(|id| match &at(at(&root, id), "text").kind {
            layout::NodeKind::Text(layout::Text {
                text: Some(layout::TextValue::Id(id)),
                ..
            }) => id.0.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(words, ["ko.text.44641", "ko.text.44642", "ko.text.44430"]);
}

#[test]
fn uis_035a_the_later_lists_keep_their_rows() {
    let row = |k: i32| {
        n(
            "window",
            &format!("group_{k}"),
            [7, 102 + 31 * k, 294, 133 + 31 * k],
            vec![
                n("button", "btn", [4, 5, 284, 29], vec![]),
                n("text", "text_msg", [4, 11, 285, 23], vec![]),
            ],
        )
    };
    let mut children = vec![n("text", "text_explanation_0", [26, 56, 284, 68], vec![])];
    children.extend((0..4).map(row));
    children.push(n(
        "window",
        "group_bottom",
        [8, 226, 294, 291],
        vec![n("button", "btn_ok", [102, 17, 189, 50], vec![])],
    ));
    let mut root = layout([0, -1, 356, 298], children);
    let lifted = {
        let mut root = root.clone();
        lift(&mut root, RESURRECTION_BOTTOM).unwrap();
        root
    };
    rewrite_resurrection(&mut root).unwrap();
    // Q-2578: with the engine's `below` the lower group stays, `btn_ok` in it; without, it's lifted onto the root.
    assert!(crate::profile::front::later_hud::rows_below_declared());
    assert_eq!(
        ids_of(&root),
        [
            "text_explanation_0",
            "group_0",
            "group_1",
            "group_2",
            "group_3",
            "group_bottom"
        ]
    );
    assert_eq!(ids_of(at(&root, "group_bottom")), ["btn_ok"]);
    let root = lifted;
    assert_eq!(
        ids_of(&root),
        [
            "text_explanation_0",
            "group_0",
            "group_1",
            "group_2",
            "group_3",
            "btn_ok"
        ]
    );
    assert_eq!(at(&root, "btn_ok").rect, [110, 243, 197, 276]);
    let rows = resurrection_rows();
    assert_eq!(rows.len(), 4);
    assert!(resurrection_names().contains(&"group_3/btn".to_owned()));

    let mut children = vec![
        n("text", "Text_Agreement", [59, 361, 325, 465], vec![]),
        n("image", "img_zone", [20, 90, 190, 290], vec![]),
        n("text", "str_level", [65, 271, 164, 289], vec![]),
    ];
    children.extend((0..9).map(|k| {
        n(
            "text",
            &format!("str_warp{k}"),
            [204, 93 + 22 * k, 341, 114 + 22 * k],
            vec![],
        )
    }));
    let drawn = layout([0, 0, 382, 574], children);
    let mut root = drawn.clone();
    rewrite_warp_list_with(&mut root, false).unwrap();
    assert_eq!(root.children.len(), 10);
    assert_eq!(ids_of(&root)[..2], ["Text_Agreement", "str_warp0"]);
    assert_eq!(warp_list_rows().len(), 9);
    assert!(warp_list_names().contains(&WARP_SELECT.to_owned()));
    assert_eq!(
        warp_list_names().contains(&"img_zone".to_owned()),
        warp_looks_declared()
    );
    // Q-2488 (NQP-032A): the picture and the level text are the engine's, the text without its sample.
    let mut root = drawn;
    rewrite_warp_list_with(&mut root, true).unwrap();
    assert_eq!(
        ids_of(&root)[..3],
        ["Text_Agreement", "img_picture", "txt_levels"]
    );
    assert!(matches!(&at(&root, "txt_levels").kind, layout::NodeKind::Text(text) if text.text.is_none()));

    let mut root = layout(
        [0, 0, 382, 574],
        vec![n("button", "str_warp0", [0, 0, 1, 1], vec![])],
    );
    assert!(rewrite_warp_list(&mut root).is_err());
}

#[test]
fn map_198f_the_later_helper_titles_are_their_buttons_labels() {
    let mut guide = Vec::new();
    for k in 0..3 {
        guide.push(n(
            "button",
            &format!("btn_title{k}"),
            [1, 35 + 64 * k, 399, 67 + 64 * k],
            vec![image([0, 0, 398, 32])],
        ));
        guide.push(n(
            "text",
            &format!("text_title_{k}"),
            [14, 43 + 64 * k, 211, 59 + 64 * k],
            vec![],
        ));
    }
    let menu = vec![
        n("tree", "tree_help_menu", [9, 6, 363, 217], vec![]),
        n("text", "txt_default", [9, 6, 363, 30], vec![]),
    ];
    let mut root = layout(
        [-11, -1, 633, 484],
        vec![
            n("window", "group_questguide", [181, 222, 582, 455], guide),
            n("window", "group_help_sub_menu", [160, 30, 560, 260], menu),
            n(
                "window",
                "group_questlist",
                [170, 40, 570, 270],
                vec![n("text", "txt_default", [10, 20, 300, 40], vec![])],
            ),
            later_options(),
        ],
    );
    rewrite_helper(&mut root).unwrap();
    assert_eq!(ids_of(&root.children[1]), ["tree_help_menu"]);
    assert!(root.children[2].children.is_empty());
    assert_eq!(root.children[3].id, "txt_default");
    assert_eq!(root.children[3].rect, [180, 60, 470, 80]);
    let guide = &root.children[0];
    assert_eq!(ids_of(guide), ["btn_title0", "btn_title1", "btn_title2"]);
    let button = at(guide, "btn_title2");
    assert_eq!(button.children.len(), 2);
    assert_eq!(button.children[1].rect, [13, 8, 210, 24]);
    assert!(matches!(button.children[1].kind, layout::NodeKind::Text(_)));
    assert_eq!(QUEST_COMPLETE_BLANK[9], "group_9/img_msg_9");
    // Q-2459: the buttons with no setting go with the captions in their box, and the looting page's own button; the
    // captions beside them stay. SET-053: the frame-rate slider and the caption over it stay where the engine takes
    // `max_none`, and go with an engine that doesn't.
    let mut without = layout([0, 0, 600, 500], vec![later_options()]);
    rewrite_options(&mut without.children[0], false).unwrap();
    assert_eq!(
        ids_of(at(&without.children[0], "group_option_grapic")),
        ["btn_font_clean", "", "", "scroll_sight"]
    );
    let mut with = layout([0, 0, 600, 500], vec![later_options()]);
    rewrite_options(&mut with.children[0], true).unwrap();
    let grapic = at(&with.children[0], "group_option_grapic");
    assert_eq!(
        ids_of(grapic),
        ["btn_font_clean", "", "", "scroll_frame", "", "scroll_sight"]
    );
    assert_eq!(grapic.children[2].rect, [207, 23, 355, 35]);
    assert!(frame_slider_declared());
    let options = at(&root, OPTIONS);
    assert_eq!(
        ids_of(at(options, "group_option_game")),
        ["btn_state_seed", "", "scroll_scale_rate", "txt_ScaleRate"]
    );
    assert_eq!(ids_of(at(options, "group_option_grapic")), ids_of(grapic));
    assert_eq!(
        ids_of(at(options, LOOTING)),
        [
            "",
            "btn_pet_count_loot",
            "edit_pet_loot_money",
            "btn_pet_loot_money"
        ]
    );
    let page = layout([0, 0, 600, 500], vec![later_options()]);
    for name in helper_names().iter().filter(|name| name.starts_with(OPTIONS)) {
        let path: Vec<&str> = name.split('/').collect();
        assert!(crate::profile::front::later_hud::has_path(&page, &path), "{name}");
    }
}

/// 2613's options page as the helper's rewrite sees it, with captions in and beside the buttons that go.
fn later_options() -> N {
    let text = |rect: [i32; 4]| n("text", "", rect, vec![]);
    let game = vec![
        n("button", "btn_state_seed", [13, 13, 198, 37], vec![]),
        n("button", "btn_state_cpu", [13, 109, 198, 133], vec![]),
        text([37, 112, 195, 128]),
        text([37, 89, 195, 105]),
        n("scrollbar", "scroll_scale_rate", [199, 162, 392, 193], vec![]),
        n("text", "txt_ScaleRate", [333, 144, 386, 156], vec![]),
    ];
    let grapic = vec![
        n("button", "btn_font_clean", [14, 126, 35, 147], vec![]),
        text([38, 124, 196, 154]),
        n("button", "Btn_Dx", [19, 150, 184, 186], vec![]),
        n("button", "btn_state_equipmenteffect", [15, 102, 200, 126], vec![]),
        n("text", "str_state_equipmenteffect", [38, 105, 196, 121], vec![]),
        text([207, 23, 355, 35]),
        n("scrollbar", "scroll_frame", [200, 45, 367, 76], vec![]),
        text([18, 23, 166, 35]),
        n("scrollbar", "scroll_sight", [11, 45, 178, 76], vec![]),
    ];
    let looting = vec![
        text([187, 264, 266, 276]),
        n("button", "btn_pet_count_loot", [185, 288, 309, 312], vec![]),
        n("entry", "edit_pet_loot_money", [271, 261, 384, 287], vec![]),
        n("button", "btn_newlooting", [445, 286, 554, 313], vec![]),
        n("button", "btn_pet_loot_money", [384, 286, 440, 313], vec![]),
    ];
    let sound = vec![
        n("scrollbar", "btn_state_bgm_vol", [0, 54, 385, 82], vec![]),
        n(
            "scrollbar",
            "btn_state_effectsound_vol",
            [0, 134, 385, 162],
            vec![],
        ),
    ];
    n(
        "window",
        OPTIONS,
        [11, 1, 588, 463],
        vec![
            n("window", "group_option_game", [170, 221, 569, 417], game),
            n("window", "group_option_grapic", [170, 221, 569, 417], grapic),
            n("window", LOOTING, [0, 0, 570, 462], looting),
            n("window", "group_option_sound", [176, 226, 569, 417], sound),
        ],
    )
}

#[test]
fn map_198f_the_later_status_tabs_have_a_copy_for_the_current_tab() {
    let tab = |id: &str, left: i32| {
        let mut pictures: Vec<N> = Vec::new();
        for _ in 0..4 {
            pictures.push(image([0, 0, 63, 30]));
        }
        n("button", id, [left, 62, left + 63, 92], pictures)
    };
    let mut text = String::from(
        "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [-8, 0, 334, 517]\n",
    );
    let group = n(
        "window",
        "group",
        [0, 6, 340, 107],
        vec![
            image([0, 3, 174, 101]),
            tab("btn_state", 33),
            tab("btn_knights", 96),
            tab("btn_clan", 96),
            tab("btn_friends", 159),
            tab("btn_force", 222),
        ],
    );
    write(&group, "root.children", &mut text);
    write(
        &n("button", "btn_close", [302, 18, 336, 51], vec![]),
        "root.children",
        &mut text,
    );
    // Roles 0 to 3 on each tab's pictures.
    let mut root = layout::read(text.as_bytes()).unwrap().root;
    for child in &mut root.children[0].children {
        for (role, picture) in child.children.iter_mut().enumerate() {
            picture.role = role as u32;
            picture.rect[3] = 30 + role as i32;
        }
    }
    rewrite_status(&mut root).unwrap();
    assert_eq!(
        ids_of(&root),
        [
            "",
            "btn_state",
            "btn_state_active",
            "btn_knights",
            "btn_knights_active",
            "btn_clan",
            "btn_clan_active",
            "btn_friends",
            "btn_friends_active",
            "btn_force",
            "btn_close"
        ]
    );
    let active = at(&root, "btn_clan_active");
    assert_eq!(active.rect, [96, 68, 159, 98]);
    assert!(matches!(
        active.kind,
        layout::NodeKind::Button {
            mode: layout::ButtonMode::Push,
            ..
        }
    ));
    let states: Vec<(u32, i32)> = active
        .children
        .iter()
        .map(|child| (child.role, child.rect[3]))
        .collect();
    assert_eq!(states, [(0, 31), (1, 31), (2, 31), (3, 31)]);
}

#[test]
fn map_198f_the_later_friends_rows_stay_as_drawn_q2482() {
    let mut children = vec![
        n("image", "img_choice", [43, 140, 282, 162], vec![]),
        n("button", "btn_add", [64, 411, 171, 447], vec![]),
    ];
    children.extend((0..11).map(|k| {
        n(
            "window",
            &format!("base_friend{k}"),
            [43, 140 + 22 * k, 282, 162 + 22 * k],
            vec![
                n("image", "icon_on", [26, 2, 44, 20], vec![]),
                n("image", "icon_party", [26, 2, 44, 20], vec![]),
                n("image", "icon_off", [26, 2, 44, 20], vec![]),
                n("text", "strname", [47, 0, 221, 22], vec![]),
            ],
        )
    }));
    children.extend(
        ["uitext_0", "uitext_1", "uitext_2", "str_num"].map(|id| n("text", id, [0, 390, 70, 409], vec![])),
    );
    let mut root = layout([-10, 0, 334, 517], children);
    assert!(
        friends_names()
            .iter()
            .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
    );
    rewrite_friends(&mut root).unwrap();
    let text = |id: &str| match &at(&root, id).kind {
        layout::NodeKind::Text(text) => text.text.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(text("uitext_1"), Some(program_text(200021)));
    assert_eq!(text("str_num"), None);
    root.children
        .retain(|child| !matches!(child.kind, layout::NodeKind::Text(_)));
    let mut expected = vec!["img_choice".to_owned(), "btn_add".to_owned()];
    expected.extend((0..11).map(|k| format!("base_friend{k}")));
    assert_eq!(ids_of(&root), expected);
    assert_eq!(at(&root, "base_friend10").children.len(), 4);
    let rows = friends_rows();
    assert_eq!(rows.len(), 11);
    assert_eq!(rows[10].label, "base_friend10/strname");
    assert_eq!(rows[10].group.as_deref(), Some("base_friend10"));
    assert_eq!(
        rows[0].marks,
        [
            ("online", "base_friend0/icon_on".to_owned()),
            ("party", "base_friend0/icon_party".to_owned()),
            ("offline", "base_friend0/icon_off".to_owned()),
        ]
    );
    // A layout without a row's name is refused.
    let at10 = root
        .children
        .iter()
        .position(|child| child.id == "base_friend10")
        .unwrap();
    root.children[at10].children.pop();
    assert!(rewrite_friends(&mut root).is_err());
}

#[test]
fn map_198f_the_later_party_board_lists_are_made_of_their_rows() {
    let group = |id: &str, rows: i32| {
        let mut children = vec![image([0, 0, 104, 189])];
        children.extend((0..rows).map(|k| {
            n(
                "image",
                &format!("img_Choice{k}"),
                [6, 9 + 15 * k, 100, 24 + 15 * k],
                vec![n("text", &format!("str_List_{k}"), [2, -1, 93, 18], vec![])],
            )
        }));
        n("window", id, [433, 75, 537, 248], children)
    };
    let mut root = layout(
        [-1, -1, 779, 567],
        vec![
            group("group_level", 10),
            group("group_state", 3),
            group("group_location", 13),
        ],
    );
    assert!(
        party_board_names()
            .iter()
            .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
    );
    rewrite_party_board(&mut root).unwrap();
    let ids: Vec<Vec<&str>> = root.children.iter().map(ids_of).collect();
    assert_eq!(
        ids,
        [["", "list_level"], ["", "list_state"], ["", "list_location"]]
    );
    assert_eq!(root.children[0].children[1].rect, [6, 9, 100, 159]);
    assert_eq!(root.children[1].children[1].rect, [6, 9, 100, 54]);
}

#[test]
fn map_198f_the_later_familiar_cells_are_named_as_the_look_s() {
    let cell = |id: &str, rect: [i32; 4]| n("area", id, rect, vec![]);
    let mut children = vec![cell("3", [211, 93, 254, 136])];
    for k in 0..28 {
        children.push(cell(
            &k.to_string(),
            [
                15 + 48 * (k % 7),
                186 + 46 * (k / 7),
                57 + 48 * (k % 7),
                228 + 46 * (k / 7),
            ],
        ));
    }
    children.extend([
        cell("", [152, 300, 195, 343]),
        cell("0", [145, 28, 190, 72]),
        cell("1", [209, 28, 254, 72]),
        cell("2", [145, 93, 190, 137]),
        cell("Feeding", [285, 73, 328, 116]),
        cell("area_pet", [25, 26, 129, 167]),
        n("text", "0", [15, 213, 58, 228], vec![]),
        n(
            "window",
            "feeding_message",
            [132, 62, 355, 213],
            vec![
                image([0, 0, 86, 18]),
                n("text", "", [39, 49, 182, 67], vec![]),
                n("button", "btn_ok", [22, 100, 104, 130], vec![]),
            ],
        ),
    ]);
    let mut root = layout([0, 0, 360, 420], children);
    rewrite_familiar_items(&mut root).unwrap();
    // FAM-032A: the engine draws the model in `area_pet`, so the familiar has no picture; with an engine that doesn't,
    // the picture as the look's.
    assert!(model_area_declared());
    assert!(!ids_of(&root).contains(&"img_pet"));
    let area = child_at(&root, "area_pet").unwrap();
    assert_eq!(ids_of(&root)[area + 1], "count_0");
    add_picture(&mut root, FAMILIAR_ITEMS_PICTURE).unwrap();
    let ids = ids_of(&root);
    assert_eq!(ids[0], "place_3");
    assert_eq!(ids[1], "bag_0");
    assert_eq!(ids[3], "bag_2");
    assert_eq!(ids[28], "bag_27");
    assert_eq!(&ids[29..34], ["", "place_0", "place_1", "place_2", "Feeding"]);
    assert_eq!(&ids[34..36], ["area_pet", "img_pet"]);
    assert_eq!(at(&root, "img_pet").rect, [54, 74, 99, 119]);
    assert_eq!(ids[36], "count_0");
    assert_eq!(ids_of(&root.children[37]), ["", "text_msg", "btn_ok"]);

    let mut root = layout(
        [0, 0, 300, 100],
        (0..10)
            .map(|k| cell(&k.to_string(), [20 + 36 * k, 22, 54 + 36 * k, 56]))
            .collect(),
    );
    rewrite_familiar_skills(&mut root).unwrap();
    assert_eq!(ids_of(&root)[9], "skill_9");
    let mut none = layout([0, 0, 300, 100], vec![cell("skill_0", [0, 0, 1, 1])]);
    assert!(rewrite_familiar_skills(&mut none).is_err());
}

#[test]
fn map_198f_the_later_services_hide_their_own_animation() {
    let mut root = layout(
        [0, 0, 423, 675],
        vec![
            n("button", "btn_ok", [63, 304, 215, 335], vec![]),
            n(
                "window",
                "group_fx",
                [3, 0, 381, 281],
                vec![image([49, 80, 373, 281])],
            ),
        ],
    );
    rewrite_service(&mut root).unwrap();
    // Q-2414: the run shows it (IWN-089A).
    assert_eq!(ids_of(&root), ["btn_ok", "group_fx"]);
    assert!(at(&root, "group_fx").hidden && !at(&root, "btn_ok").hidden);
    assert_eq!(SERVICE_BLANK.len(), 42);
    assert!(EXCHANGE_BLANK.contains(&"text_prompt_sub") && FAMILIAR_SERVICE_BLANK.contains(&"img_final_1"));

    // Q-2486: the group stays as `group_arrived`, at its place with the window's size, its texts and picture in it;
    // only the sender's name moves to the root, at the same place on the screen.
    let mut root = layout(
        [-3, 0, 303, 205],
        vec![
            n(
                "window",
                "group_Mail",
                [3, 0, 3, 0],
                vec![
                    n("text", "", [27, 24, 89, 41], vec![]),
                    n("text", "str_username", [92, 24, 238, 41], vec![]),
                    n("text", "", [68, 67, 274, 86], vec![]),
                    n("text", "", [32, 100, 271, 136], vec![]),
                    image([0, 0, 10, 10]),
                ],
            ),
            n("text", "str_text", [34, 59, 271, 139], vec![]),
        ],
    );
    rewrite_mail_alarm(&mut root).unwrap();
    assert_eq!(ids_of(&root), ["group_arrived", "str_username", "str_text"]);
    assert_eq!(at(&root, "str_username").rect, [95, 24, 241, 41]);
    let arrived = at(&root, "group_arrived");
    assert_eq!(arrived.rect, [3, 0, 309, 205]);
    assert_eq!(arrived.children.len(), 4);
    assert_eq!(arrived.children[0].rect, [27, 24, 89, 41]);
}

#[test]
fn map_198f_the_later_seal_takes_an_entry_and_the_familiar_its_picture() {
    let mut root = layout(
        [0, 0, 423, 675],
        vec![
            n("text", "str_finname", [111, 316, 319, 329], vec![]),
            n("text", "str_id", [111, 316, 319, 329], vec![]),
            n(
                "window",
                "group_fx",
                [3, 0, 381, 281],
                vec![image([49, 80, 373, 281])],
            ),
        ],
    );
    assert!(seal_names().iter().all(|name| root.find_child(name).is_some()));
    rewrite_seal(&mut root).unwrap();
    assert_eq!(ids_of(&root), ["str_finname", "edit_name", "group_fx"]);
    assert!(at(&root, "group_fx").hidden);
    assert!(at(&root, "str_finname").hidden);
    assert!(matches!(&at(&root, "str_finname").kind, layout::NodeKind::Text(text) if text.text.is_none()));
    let entry = at(&root, "edit_name");
    assert_eq!(entry.rect, [111, 316, 319, 329]);
    let layout::NodeKind::Entry(entry) = &entry.kind else {
        panic!("not an entry");
    };
    assert!(entry.password && entry.text.text.is_none());
    assert_eq!(entry.max_bytes, u16::MAX);
    assert_eq!(entry.text.colour, 4_294_967_040);

    let mut root = layout(
        [0, 0, 300, 200],
        vec![n("area", "area_pet", [25, 26, 129, 167], vec![])],
    );
    rewrite_familiar_state(&mut root).unwrap();
    assert_eq!(ids_of(&root), ["area_pet"]);
    add_picture(&mut root, FAMILIAR_STATE_PICTURE).unwrap();
    assert_eq!(ids_of(&root), ["area_pet", "img_pet"]);
    assert_eq!(at(&root, "img_pet").rect, [55, 74, 99, 118]);
    assert!(matches!(
        at(&root, "img_pet").kind,
        layout::NodeKind::Image { texture: None, .. }
    ));
}

#[test]
fn map_198f_the_later_mail_texts_name_the_client_s_strings() {
    let group = |id: &str, texts: &[&str]| {
        n(
            "window",
            id,
            [0, 0, 300, 400],
            texts
                .iter()
                .map(|text| n("text", text, [0, 0, 10, 10], vec![]))
                .collect(),
        )
    };
    let mut root = layout(
        [0, 0, 300, 400],
        vec![
            n(
                "window",
                "group_receive_item",
                [0, 0, 300, 400],
                vec![
                    n("text", "str_title", [0, 0, 10, 10], vec![]),
                    n("text", "str_notice", [0, 0, 10, 10], vec![]),
                    n("entry", "edit_search", [35, 412, 234, 430], vec![]),
                    n("button", "btn_search", [241, 409, 265, 433], vec![]),
                    image([31, 408, 41, 436]),
                    image([39, 408, 230, 436]),
                    image([28, 56, 322, 87]),
                ],
            ),
            group("group_remove_item", &["str_title", "str_remove_pagemailcount"]),
            {
                let mut send = group(
                    "group_mailsend",
                    &["str_title", "str_to_title", "str_to", "str_warning"],
                );
                send.3.push(n("image", "img_hide_item", [0, 0, 10, 10], vec![]));
                send
            },
        ],
    );
    assert!(
        mail_names()
            .iter()
            .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
    );
    // Q-2495: the search stays, with the box round its entry and its line of help.
    rewrite_mail(&mut root).unwrap();
    assert_eq!(
        ids_of(at(&root, "group_receive_item")),
        ["str_title", "str_notice", "edit_search", "btn_search", "", "", ""]
    );
    let string = |group: &str, id: &str| match &at(at(&root, group), id).kind {
        layout::NodeKind::Text(layout::Text {
            text: Some(layout::TextValue::Id(id)),
            ..
        }) => id.0.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(string("group_remove_item", "str_title"), "ko.text.12439");
    assert_eq!(string("group_mailsend", "str_warning"), "ko.text.12442");
    assert_eq!(string("group_receive_item", "str_notice"), "ko.text.12436");
    // Q-2523: the paper over the item slot is left out.
    assert_eq!(
        ids_of(at(&root, "group_mailsend")),
        ["str_title", "str_to_title", "str_to", "str_warning"]
    );

    // Q-2499: the storage search's entry loses its sample text.
    let mut root = layout(
        [0, 0, 300, 400],
        vec![
            n("entry", "Edt_search", [146, 300, 236, 322], vec![]),
            n("button", "Btn_search", [237, 299, 261, 323], vec![]),
        ],
    );
    if let layout::NodeKind::Entry(entry) = &mut root.children[0].kind {
        entry.text.text = Some(layout::TextValue::Literal("x".into()));
    }
    assert_eq!(storage_names(), ["Edt_search", "Btn_search"]);
    rewrite_storage(&mut root).unwrap();
    assert!(
        matches!(&at(&root, "Edt_search").kind, layout::NodeKind::Entry(entry) if entry.text.text.is_none())
    );
    assert!(rewrite_storage(&mut layout([0, 0, 1, 1], vec![])).is_err());

    // Q-2501: the quest guide's search controls under the engine's names; a guide without them is left alone.
    let mut guide = layout(
        [0, 0, 300, 300],
        vec![
            n("button", "btn_enable", [0, 0, 1, 1], vec![]),
            n("button", "btn_disable", [0, 0, 1, 1], vec![]),
            n(
                "window",
                "base_searchoption",
                [0, 0, 1, 1],
                vec![
                    n("button", "btn_lv", [0, 0, 1, 1], vec![]),
                    n("button", "btn_local", [0, 0, 1, 1], vec![]),
                    n("button", "btn_name", [0, 0, 1, 1], vec![]),
                ],
            ),
            n(
                "window",
                "base_search",
                [0, 0, 1, 1],
                vec![n("window", "lst_search", [0, 0, 1, 1], vec![])],
            ),
            n("entry", "edit_page", [0, 0, 1, 1], vec![]),
            n("text", "str_text", [0, 0, 1, 1], vec![]),
        ],
    );
    // Q-2525: the entry's hint keeps its name until the pin binds it.
    let mut kept = guide.clone();
    rename_guide_search(&mut kept, false).unwrap();
    assert_eq!(ids_of(&kept).last(), Some(&"str_text"));
    rename_guide_search(&mut guide, true).unwrap();
    assert_eq!(
        ids_of(&guide),
        [
            "btn_modes_open",
            "btn_modes_close",
            "group_modes",
            "group_matches",
            "edit_page",
            "text_hint"
        ]
    );
    assert_eq!(
        ids_of(at(&guide, "group_modes")),
        ["btn_mode_level", "btn_mode_place", "btn_mode_name"]
    );
    assert_eq!(ids_of(at(&guide, "group_matches")), ["list_matches"]);
    let mut bare = layout([0, 0, 1, 1], vec![]);
    rename_guide_search(&mut bare, true).unwrap();
}

#[test]
fn map_198f_the_later_batch_4_windows_take_the_look_s_shape() {
    // An event strip's one label goes into each state picture under the look's names.
    let state = || image([0, 0, 140, 23]);
    let mut root = layout(
        [0, 0, 140, 23],
        vec![n(
            "button",
            "btn_notice",
            [0, 0, 140, 23],
            vec![
                state(),
                state(),
                state(),
                state(),
                n("text", "txt", [3, 0, 131, 23], vec![]),
            ],
        )],
    );
    for (role, picture) in (0..).zip(root.children[0].children.iter_mut().take(4)) {
        picture.role = role;
    }
    assert!(
        notice_strip_names()
            .iter()
            .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
    );
    rewrite_notice_strip(&mut root).unwrap();
    let button = at(&root, "btn_notice");
    assert_eq!(button.children.len(), 4);
    let labels: Vec<&str> = button
        .children
        .iter()
        .map(|state| state.children[0].id.as_str())
        .collect();
    assert_eq!(labels, STATE_LABELS);
    assert_eq!(button.children[2].children[0].rect, [3, 0, 131, 23]);

    // The help menu's texts come out of their buttons.
    let rows = (0..6)
        .map(|k| {
            n(
                "button",
                &format!("btn_menu{k:02}"),
                [69, 78 + 40 * k, 297, 105 + 40 * k],
                vec![n("text", &format!("text_menu{k:02}"), [0, 0, 228, 27], vec![])],
            )
        })
        .collect();
    let mut root = layout(
        [0, 0, 364, 459],
        vec![n("window", "help_list", [0, 0, 364, 412], rows)],
    );
    assert!(
        help_names()
            .iter()
            .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
    );
    rewrite_help(&mut root).unwrap();
    let list = at(&root, "help_list");
    assert_eq!(&ids_of(list)[..2], ["btn_menu00", "text_menu00"]);
    assert_eq!(at(list, "text_menu05").rect, [69, 278, 297, 305]);
    assert!(at(list, "btn_menu05").children.is_empty());

    // The donations' scroll bar comes out of the points list; the stall's groups go.
    let mut root = layout(
        [0, 0, 422, 324],
        vec![n(
            "window",
            "List_clan_Point",
            [219, 88, 338, 259],
            vec![n("scrollbar", "scrollbar_list", [148, -26, 172, 174], vec![])],
        )],
    );
    rewrite_clan_donations(&mut root).unwrap();
    assert_eq!(ids_of(&root), ["List_clan_Point", "scrollbar_list"]);
    assert_eq!(at(&root, "scrollbar_list").rect, [367, 62, 391, 262]);
    let group = |id: &str, child: &str| {
        n(
            "window",
            id,
            [10, 20, 30, 40],
            vec![n("text", child, [1, 2, 3, 4], vec![])],
        )
    };
    let mut root = layout(
        [0, 0, 401, 578],
        vec![
            group("base_top", "st0"),
            group("base_mid", "a0"),
            n(
                "window",
                "base_bot",
                [10, 20, 30, 40],
                vec![
                    n("entry", "edit_message", [1, 2, 3, 4], vec![]),
                    n("button", "btn_ok1", [1, 2, 3, 4], vec![]),
                ],
            ),
            n("text", "text_sell_money", [0, 0, 9, 9], vec![]),
            n("text", "text_money", [0, 0, 9, 9], vec![]),
        ],
    );
    for child in root
        .children
        .iter_mut()
        .filter(|child| child.id.starts_with("text_"))
    {
        if let layout::NodeKind::Text(text) = &mut child.kind {
            text.text = Some(layout::TextValue::Literal("2,100,000,000".into()));
        }
    }
    rewrite_stall_setup(&mut root).unwrap();
    // Q-2595: the seller's form hides the middle button.
    assert_eq!(
        ids_of(&root),
        ["st0", "a0", "edit_message", "text_total", "text_money"]
    );
    assert_eq!(at(&root, "a0").rect, [11, 22, 13, 24]);
    // Q-2472: the total, under the engine's name, and the money are empty.
    for id in ["text_total", "text_money"] {
        assert!(
            matches!(&at(&root, id).kind, layout::NodeKind::Text(text) if text.text.is_none()),
            "{id}"
        );
    }
}

#[test]
fn map_198f_q_2595_the_stall_s_buyer_draws_the_stall_s_file_without_the_total_s_row() {
    let stall = || {
        let mut root = layout(
            [0, 0, 401, 578],
            vec![
                n(
                    "window",
                    "base_top",
                    [8, 10, 393, 148],
                    vec![n("text", "st0", [1, 2, 3, 4], vec![])],
                ),
                n(
                    "window",
                    "base_mid",
                    [8, 148, 393, 183],
                    vec![
                        image([0, 0, 385, 35]),
                        n("text", "text_sell_money", [207, 12, 352, 29], vec![]),
                    ],
                ),
                n(
                    "window",
                    "base_bot",
                    [8, 183, 393, 560],
                    vec![
                        n("text", "text_money", [207, 15, 352, 32], vec![]),
                        n("area", "a0", [10, 40, 50, 80], vec![]),
                        n("entry", "edit_message", [33, 256, 346, 310], vec![]),
                        n("button", "btn_ok", [76, 319, 183, 354], vec![]),
                        n("button", "btn_cancel", [194, 319, 301, 354], vec![]),
                        n("button", "btn_ok1", [135, 319, 242, 354], vec![]),
                    ],
                ),
            ],
        );
        for child in &mut root.children {
            for text in &mut child.children {
                if let layout::NodeKind::Text(text) = &mut text.kind {
                    text.text = Some(layout::TextValue::Literal("2,100,000,000".into()));
                }
            }
        }
        root
    };
    let names = stall_buy_names();
    let root = stall();
    for name in &names {
        let path: Vec<&str> = name.split('/').collect();
        assert!(crate::profile::front::later_hud::has_path(&root, &path), "{name}");
    }
    let mut buyer = stall();
    rewrite_stall_buy(&mut buyer).unwrap();
    // The total's row goes with the total, the lower part moves up by its 35 px and the root is as much shorter.
    assert_eq!(buyer.rect, [0, 0, 401, 543]);
    assert_eq!(
        ids_of(&buyer),
        ["st0", "text_money", "a0", "edit_message", "btn_ok"]
    );
    assert_eq!(at(&buyer, "text_money").rect, [215, 163, 360, 180]);
    // One button, the middle one, as `btn_ok`.
    assert_eq!(at(&buyer, "btn_ok").rect, [143, 467, 250, 502]);
    // The message box is drawn empty and takes no input: a text, no longer an entry.
    let message = at(&buyer, "edit_message");
    assert_eq!(message.rect, [41, 404, 354, 458]);
    assert!(matches!(&message.kind, layout::NodeKind::Text(text) if text.text.is_none()));
    assert!(matches!(&at(&buyer, "text_money").kind, layout::NodeKind::Text(text) if text.text.is_none()));
    // The seller's form keeps the total's row and both its buttons, without the middle one.
    let mut seller = stall();
    rewrite_stall_setup(&mut seller).unwrap();
    assert_eq!(seller.rect, [0, 0, 401, 578]);
    assert_eq!(
        ids_of(&seller),
        [
            "st0",
            "",
            "text_total",
            "text_money",
            "a0",
            "edit_message",
            "btn_ok",
            "btn_cancel"
        ]
    );
    // A file without the buyer's button can't give the buyer's form.
    let mut root = stall();
    remove_ids(&mut root.children[2], &["btn_ok1"]);
    assert!(rewrite_stall_buy(&mut root).is_err());
}

#[test]
fn map_198f_the_later_status_page_leaves_out_its_level_samples() {
    let mut children: Vec<_> = (0..20)
        .map(|k| n("text", &format!("icon_level_{k}"), [0, 0, 9, 9], vec![]))
        .collect();
    children.push(n("text", "icon_level_name", [0, 0, 9, 9], vec![]));
    let mut root = layout([0, 0, 386, 517], children);
    rewrite_status_page(&mut root).unwrap();
    assert_eq!(ids_of(&root), ["icon_level_name"]);
}

#[test]
fn map_198f_the_later_ladder_headings_name_the_client_s_strings() {
    let group = |id: &str, stem: &str| {
        let texts = ["rank", "mark", "name", "clan", "point"]
            .map(|column| n("text", &format!("{stem}{column}"), [0, 0, 10, 10], vec![]));
        n("window", id, [0, 0, 300, 400], texts.into())
    };
    let mut root = layout(
        [0, 0, 600, 400],
        vec![
            n("text", "title", [0, 0, 10, 10], vec![]),
            group("EL_base", "el_title_"),
            group("KA_base", "ka_title_"),
        ],
    );
    assert!(
        ranking_ladder_names()
            .iter()
            .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
    );
    rewrite_ranking_ladder(&mut root).unwrap();
    let text = |node: &LayoutNode| match &node.kind {
        layout::NodeKind::Text(text) => text.text.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(text(at(&root, "title")), Some(program_text(43730)));
    assert_eq!(
        text(at(at(&root, "KA_base"), "ka_title_clan")),
        Some(program_text(43596))
    );
    assert_eq!(
        text(at(at(&root, "EL_base"), "el_title_rank")),
        Some(program_text(44570))
    );
}

/// WKC-001 (Q-2427): the later war board's nation texts take the pictures' IDs and the nations' strings, and its rows 3
/// to 8 of the heroes and battle kings are left out.
#[test]
fn q2427_the_later_war_board_s_nations_and_rows() {
    let mut root = layout(
        [0, 0, 600, 400],
        vec![
            n("text", "str_karu", [0, 0, 10, 10], vec![]),
            n("text", "str_elmo", [0, 0, 10, 10], vec![]),
            n("window", "WarHero_base", [0, 0, 300, 400], vec![]),
        ],
    );
    assert!(
        vote_board_names()
            .iter()
            .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
    );
    rewrite_vote_board(&mut root).unwrap();
    assert_eq!(ids_of(&root), ["img_karu", "img_elmo", "WarHero_base"]);
    let text = |node: &LayoutNode| match &node.kind {
        layout::NodeKind::Text(text) => text.text.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(text(at(&root, "img_karu")), Some(program_text(11901)));
    assert_eq!(text(at(&root, "img_elmo")), Some(program_text(11902)));
    for group in ["WarHero", "BattleKing"] {
        assert!(VOTE_BLANK.contains(&format!("{group}_base/{group}_id_8").as_str()));
        assert!(!VOTE_BLANK.contains(&format!("{group}_base/{group}_id_2").as_str()));
    }
}

/// MAP-198F (Q-2458): the later mall keeps the shop's purchase tab without the basket's controls, its money picture
/// hidden; the basket's cells and counts go, and not the shop's or the bag's; the title is the mall's.
#[test]
fn map_198f_q2458_the_later_mall_is_the_shops_points_shop() {
    let mut root = later_shop(true);
    for name in mall_names() {
        assert!(
            crate::profile::front::later_hud::has_path(&root, &name.split('/').collect::<Vec<_>>()),
            "{name}"
        );
    }
    rewrite_mall(&mut root).unwrap();
    let ids = ids_of(&root);
    assert!(!ids.contains(&"base_tab_itemsell") && !ids.contains(&"string_max_page"));
    assert_eq!(ids.iter().filter(|id| **id == "0").count(), 3);
    assert!(
        !ids.iter()
            .any(|id| id.parse::<u32>().is_ok_and(|n| (1..14).contains(&n) || n >= 200))
    );
    let tab = at(&root, "base_tab_itembuy");
    assert_eq!(
        ids_of(tab),
        ["", "img_realmpoint", "img_noah", "text_weight", "text_mypoint"]
    );
    assert!(at(tab, "img_noah").hidden && !at(tab, "img_realmpoint").hidden);
    assert!(matches!(
        &at(&root, "text_title").kind,
        layout::NodeKind::Text(text) if text.text == Some(program_text(18304))
    ));
    assert_eq!(at(&root, "string_page").rect, [304, 285, 350, 298]);
    assert!(
        !root
            .children
            .iter()
            .any(|child| child.rect == [325, 285, 329, 298])
    );
    // The balance is the tab's points; the carried money and its button are "".
    let window = mall_window();
    assert_eq!(
        window["ids"]["text_balance"].as_str(),
        Some("base_tab_itembuy/text_mypoint")
    );
    assert_eq!(window["ids"]["btn_gold"].as_str(), Some(""));
    assert_eq!(window["search"].as_array().map(Vec::len), Some(2));
}

/// Q-2497: the palette group keeps its picture without the area over it; the button's label and the two notes are
/// their strings; a layout without the picture is refused.
#[test]
fn q2497_the_later_palette_keeps_its_group_and_takes_its_strings() {
    let palette = || {
        layout(
            [0, 0, 281, 452],
            vec![
                n("text", "notice", [11, 307, 268, 341], vec![]),
                n("text", "notice2", [7, 350, 274, 369], vec![]),
                n(
                    "button",
                    "apply",
                    [101, 417, 178, 439],
                    vec![n("text", "text", [0, 0, 77, 22], vec![])],
                ),
                n(
                    "window",
                    "palette",
                    [13, 46, 269, 302],
                    vec![
                        n("image", "img_palette", [0, 0, 255, 255], vec![]),
                        n("area", "", [0, 0, 256, 256], vec![]),
                    ],
                ),
            ],
        )
    };
    let mut root = palette();
    rewrite_cloak_palette(&mut root).unwrap();
    let group = at(&root, "palette");
    let ids: Vec<&str> = group.children.iter().map(|child| child.id.as_str()).collect();
    assert_eq!(ids, ["img_palette"]);
    let text = |node: &LayoutNode| match &node.kind {
        layout::NodeKind::Text(text) => text.text.clone(),
        _ => None,
    };
    assert_eq!(text(at(at(&root, "apply"), "text")), Some(program_text(44431)));
    assert_eq!(text(at(&root, "notice")), Some(program_text(44690)));
    assert_eq!(text(at(&root, "notice2")), Some(program_text(44691)));
    let mut root = palette();
    root.children[3].children.remove(0);
    assert!(rewrite_cloak_palette(&mut root).is_err());
}

/// Q-2507: the cloak shop's two buttons take their strings; a layout without them is refused.
#[test]
fn q2507_the_later_cloak_shop_s_button_labels() {
    let shop = || {
        layout(
            [0, 0, 500, 480],
            vec![
                n(
                    "button",
                    "btn_cancel",
                    [251, 431, 348, 460],
                    vec![n("text", "text", [0, 0, 97, 29], vec![])],
                ),
                n(
                    "button",
                    "btn_purchase",
                    [136, 431, 233, 460],
                    vec![n("text", "text", [0, 0, 97, 29], vec![])],
                ),
            ],
        )
    };
    let mut root = shop();
    rewrite_cloak_shop(&mut root).unwrap();
    let text = |node: &LayoutNode| match &node.kind {
        layout::NodeKind::Text(text) => text.text.clone(),
        _ => None,
    };
    assert_eq!(
        text(at(at(&root, "btn_purchase"), "text")),
        Some(program_text(43864))
    );
    assert_eq!(
        text(at(at(&root, "btn_cancel"), "text")),
        Some(program_text(44430))
    );
    assert_eq!(cloak_shop_names(), ["btn_purchase/text", "btn_cancel/text"]);
    let mut root = shop();
    root.children.remove(0);
    assert!(rewrite_cloak_shop(&mut root).is_err());
}
