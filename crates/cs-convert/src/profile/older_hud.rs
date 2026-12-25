//! CONV-062 (Q-1836): the HUD of a client of another version under the 1534 profile's bindings.
//!
//! - A window the client lacks (its registry entry has no layout) is left out of the registry, never drawn from
//!   another version's layout, and every profile entry that opens it or needs it is turned off, as for a missing
//!   file: key bindings, task-bar buttons and commands that open it, the lists that name it, and the item services
//!   it shows (with their recipes and the NPC menu choices and NPC rows that offer them).
//! - Inside a window the client has, each control a binding needs is mapped onto the version's control of the same
//!   meaning through the window's `ids` (HUD-008), or turned off with an empty `ids` value (HUD-007 rule 1) when the
//!   version has no counterpart.
//! - A window whose feature cannot run on the version's layout (most of its required controls have no counterpart)
//!   has that feature turned off by leaving the window out.
//! - A group of another window that serves as a whole window (the 1.298 state bar's minimap) becomes that window, at
//!   the same screen place, and its parent no longer draws it (Q-1839).
//! - A version's button whose meaning has an action in the profile is bound to it; one whose target is left out, or
//!   that has no such action, stays inert and is listed (Q-1839).
//!
//! Each window left out, control mapped or turned off and feature turned off is listed once in the report's
//! `versions` section; the evidence for each mapping is in `docs/versions/<version>.md`. A ko1534 client is never
//! changed here.

use std::collections::{BTreeMap, BTreeSet};

use cs_pack_core::AssetKind;
use toml::{Table, Value};

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
    report::{Report, Warning, WarningClass},
    version::ClientVersion,
    writer::Package,
};

/// Where a window's control `ids` live (HUD-008): one table per binding source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ids {
    /// `hud.windows.<window>.ids` (HUD-002).
    Hud,
    /// `iwn.windows.<window>.ids` (IWN-002).
    Items,
    /// `social.windows.<window>.ids`.
    Social,
    /// `wkc.windows.<window>.ids`.
    World,
    /// `nqp.windows.<window>.ids`.
    Party,
    /// The class change window's `class_window.ids` in the skills profile.
    ClassWindow,
    /// `fam.windows.<window>.ids` in the companions profile.
    Familiar,
}

impl Ids {
    /// The profile file and the table path in it.
    fn location(self, window: &str) -> (&'static str, [&str; 4]) {
        match self {
            Self::Hud => ("profile/hud.toml", ["", "windows", window, "ids"]),
            Self::Items => ("profile/iwn.toml", ["", "windows", window, "ids"]),
            Self::Social => ("profile/social.toml", ["social", "windows", window, "ids"]),
            Self::World => ("profile/wkc.toml", ["wkc", "windows", window, "ids"]),
            Self::Party => ("profile/ui/quests_party.toml", ["nqp", "windows", window, "ids"]),
            Self::ClassWindow => ("profile/skills.toml", ["", "", "class_window", "ids"]),
            Self::Familiar => ("profile/ui/companions.toml", ["fam", "windows", window, "ids"]),
        }
    }
}

/// One control a 1534 binding needs in a window the 1.298 client has: mapped onto the 1.298 control named, or
/// turned off (an empty name). The evidence for each is in `docs/versions/ko1298.md`.
type Control = (&'static str, Ids, &'static str, &'static str);

const KO1298_CONTROLS: &[Control] = &[
    // CONV-071 (Q-2070): the menu's name plate is its title, its `Text_Title` its body.
    ("npc_dialogue_menu", Ids::Party, "txt_title", "Text_Npcname"),
    ("npc_dialogue_menu", Ids::Party, "txt_talk", "Text_Title"),
    ("npc_dialogue_menu", Ids::Party, "img_bottom", "img_Bottom"),
    // CONV-071 (Q-2072): the menu has no portrait.
    ("npc_dialogue_menu", Ids::Party, "img_npc", ""),
    // CONV-071 (Q-2070, Q-2072): the talk's body is `Text_Talk`; it has no title, portrait, bottom or choice groups.
    ("npc_dialogue", Ids::Party, "txt_talk", "Text_Talk"),
    ("npc_dialogue", Ids::Party, "scroll_bar", "scroll"),
    ("npc_dialogue", Ids::Party, "txt_title", ""),
    ("npc_dialogue", Ids::Party, "img_npc", ""),
    ("npc_dialogue", Ids::Party, "img_bottom", ""),
    ("npc_dialogue", Ids::Party, "group_0", ""),
    ("npc_dialogue", Ids::Party, "group_1", ""),
    // The HP bar is the 1.298 state bar (`version::window_column`): its bars and texts keep their IDs.
    ("hp_bar", Ids::Hud, "text_level", ""),
    ("hp_bar", Ids::Hud, "text_id", ""),
    ("hp_bar", Ids::Hud, "text_zoneid", ""),
    ("hp_bar", Ids::Hud, "btn_maximize", ""),
    ("hp_bar", Ids::Hud, "area_HPBar", ""),
    // The state bar's minimap group is the minimap window (`KO1298_GROUPS`), so the HP bar no longer holds it.
    ("hp_bar", Ids::Hud, "group_minimap", ""),
    // The task bar is the 1.298 command bar: one bar of named buttons.
    ("task_bar", Ids::Hud, "btn_00", "btn_stand"),
    ("task_bar", Ids::Hud, "btn_01", "btn_sit"),
    // MAP-797: the invite button gets its own row (`KO1298_BUTTONS`), and the 1534 trade button is `btn_control`.
    ("task_bar", Ids::Hud, "btn_02", ""),
    ("task_bar", Ids::Hud, "btn_03", "btn_control"),
    ("task_bar", Ids::Hud, "btn_04", "btn_skill"),
    ("task_bar", Ids::Hud, "btn_05", "btn_character"),
    ("task_bar", Ids::Hud, "btn_06", "btn_inventory"),
    ("task_bar", Ids::Hud, "btn_07", ""),
    ("task_bar", Ids::Hud, "btn_powerup", ""),
    ("task_bar", Ids::Hud, "btn_question_karu", ""),
    ("task_bar", Ids::Hud, "btn_question_elmo", ""),
    ("task_bar", Ids::Hud, "base_task00", ""),
    ("task_bar", Ids::Hud, "base_task01", ""),
    ("task_bar", Ids::Hud, "base_right", ""),
    ("task_bar", Ids::Hud, "btn_change", ""),
    ("task_bar", Ids::Hud, "img_bg", ""),
    ("task_bar", Ids::Hud, "progress_exp", ""),
    ("task_bar", Ids::Hud, "str_exp", ""),
    ("task_bar", Ids::Hud, "str_usernotice", ""),
    // The minimap is the state bar's minimap group (`KO1298_GROUPS`): its map, background and zoom buttons keep
    // their IDs; the position text stays in the HP bar.
    ("minimap", Ids::Hud, "Group_Toggle", ""),
    ("minimap", Ids::Hud, "Text_Position", ""),
    ("minimap", Ids::Hud, "str_zoneid", ""),
    ("minimap", Ids::Hud, "btn_minimize", ""),
    ("minimap", Ids::Hud, "btn_globalmap", ""),
    ("minimap", Ids::Hud, "scroll_alpha", ""),
    ("minimap", Ids::Hud, "area_notes", ""),
    ("minimap", Ids::Hud, "grp_note_tip", ""),
    ("minimap", Ids::Hud, "grp_note_tip/txt_note", ""),
    ("chat", Ids::Hud, "base_filter", ""),
    ("chat", Ids::Hud, "btn_chat_lock", ""),
    ("chat", Ids::Hud, "btn_filter", ""),
    ("chat", Ids::Hud, "btn_option", ""),
    ("chat", Ids::Hud, "img_sizechange", ""),
    ("chat", Ids::Hud, "str_Ch", ""),
    ("info_box", Ids::Hud, "btn_msgwnd_lock", ""),
    ("info_box", Ids::Hud, "btn_option", ""),
    ("info_box", Ids::Hud, "img_sizechange", ""),
    ("notice", Ids::Hud, "scroll", ""),
    ("help", Ids::Hud, "grp_page/btn_return", ""),
    ("hotkeys", Ids::Items, "strpage0", ""),
    ("inventory", Ids::Items, "img_Destroy_middle", "img_Destroy"),
    ("inventory", Ids::Items, "img_Destroy_top", ""),
    ("inventory", Ids::Items, "img_Destroy_bottom", ""),
    ("inventory", Ids::Items, "btn_gold", ""),
    ("inventory", Ids::Items, "img_hide", ""),
    ("inventory", Ids::Items, "base_cos", ""),
    ("inventory", Ids::Items, "btn_open_cos", ""),
    ("inventory", Ids::Items, "btn_close_cos", ""),
    ("inventory", Ids::Items, "base_bag", ""),
    ("inventory", Ids::Items, "string_Bag", ""),
    ("inventory", Ids::Items, "btn_bag_ok", ""),
    ("inventory", Ids::Items, "btn_bag_cancel", ""),
    ("inventory", Ids::Items, "btn_bag1", ""),
    ("inventory", Ids::Items, "btn_bag2", ""),
    ("status_page", Ids::Items, "Title_Strength", "img_str"),
    ("status_page", Ids::Items, "Title_Stamina", "img_sta"),
    ("status_page", Ids::Items, "Title_Dexterity", "img_dex"),
    ("status_page", Ids::Items, "Title_Intelligence", "img_int"),
    ("status_page", Ids::Items, "Title_MagicAttack", "img_map"),
    ("status_page", Ids::Items, "Title_RealmPoint", "text_07"),
    ("item_upgrade", Ids::Items, "btn_review", ""),
    ("item_compound", Ids::Items, "btn_review", ""),
    ("party", Ids::Party, "btn_party", ""),
    ("party", Ids::Party, "btn_up_0", ""),
    ("party", Ids::Party, "btn_up_1", ""),
    ("party", Ids::Party, "btn_up_2", ""),
    ("party", Ids::Party, "btn_up_3", ""),
    ("party", Ids::Party, "btn_up_4", ""),
    ("party", Ids::Party, "btn_up_5", ""),
    ("party", Ids::Party, "btn_up_6", ""),
    ("party", Ids::Party, "btn_up_7", ""),
    ("party", Ids::Party, "btn_down_0", ""),
    ("party", Ids::Party, "btn_down_1", ""),
    ("party", Ids::Party, "btn_down_2", ""),
    ("party", Ids::Party, "btn_down_3", ""),
    ("party", Ids::Party, "btn_down_4", ""),
    ("party", Ids::Party, "btn_down_5", ""),
    ("party", Ids::Party, "btn_down_6", ""),
    ("party", Ids::Party, "btn_down_7", ""),
    ("party", Ids::Party, "class_0", ""),
    ("party", Ids::Party, "class_1", ""),
    ("party", Ids::Party, "class_2", ""),
    ("party", Ids::Party, "class_3", ""),
    ("party", Ids::Party, "class_4", ""),
    ("party", Ids::Party, "class_5", ""),
    ("party", Ids::Party, "class_6", ""),
    ("party", Ids::Party, "class_7", ""),
    ("alliance_leader", Ids::Social, "text_knightsgrade", ""),
    ("alliance_member", Ids::Social, "text_knightsgrade", ""),
    ("friends", Ids::Social, "scrollbar_list", ""),
    ("clan", Ids::Social, "Text_ClansGrade", ""),
    ("clan", Ids::Social, "scrollbar_list", ""),
    ("clan", Ids::Social, "Btn_clan_transfer", ""),
    ("clan_alt", Ids::Social, "Text_ClansGrade", ""),
    ("clan_alt", Ids::Social, "scrollbar_list", ""),
    ("clan_alt", Ids::Social, "Btn_clan_transfer", ""),
    ("symbol_preview", Ids::Social, "str_bmp1", ""),
    ("symbol_preview", Ids::Social, "str_bmp2", ""),
    ("symbol_preview", Ids::Social, "str_tga1", ""),
    ("symbol_preview", Ids::Social, "str_tga2", ""),
    ("cloak_shop", Ids::World, "area_current", ""),
    ("cloak_shop", Ids::World, "img_current", ""),
    ("cloak_shop", Ids::World, "img_current_back", ""),
    ("election_board", Ids::World, "str_board", ""),
    ("election_plan", Ids::World, "edit_board", "edit_str"),
    ("treasury", Ids::World, "btn_introduce", ""),
    ("treasury", Ids::World, "str_in", ""),
];

/// CONV-062 (HUD-032, Q-1961): controls the 1.298 status bar holds for roles the 1534 bindings give only the task
/// bar: the experience bar, its percent text and the bar of the progress inside the current tenth of the level, each
/// mapped onto the HP bar's control of that role. Each is written only when the engine the converter is built
/// against binds the role in that window (`hud_role_declared`); until then it is listed as waiting with its control.
const KO1298_HELD: &[Control] = &[
    ("hp_bar", Ids::Hud, "progress_exp", "Progress_ExpP"),
    ("hp_bar", Ids::Hud, "str_exp", "Text_ExpP"),
    ("hp_bar", Ids::Hud, "progress_exp_tenth", "Progress_ExpC"),
];

/// Windows the 1.298 client has whose 1534 feature cannot run on its layout, each turned off by leaving the window
/// out: the party board (the 1.298 board has neither the row buttons nor the filter lists).
const KO1298_FEATURES_OFF: &[&str] = &["party_board"];

/// CONV-071 (Q-2070): the 1.298 NPC dialogue windows' values in `profile/ui/quests_party.toml`, each a key and its
/// TOML value. One whose window is left out is not written; one the pinned engine does not accept waits.
const KO1298_VALUES: &[(&str, &str)] = &[
    ("nqp.dialogue.line_gap", "3"),
    (
        "nqp.windows.npc_dialogue_menu.rows",
        "{ templates = ['img_button_menu', 'btn_menu', 'Text_Menu'], button = 'btn_menu', label = 'Text_Menu', \
         pitch_from = 'img_menu', grow = ['img_menu'], follow = ['img_Bottom'], max = 10 }",
    ),
    ("nqp.windows.npc_dialogue_menu.wrap_margin", "14"),
    ("nqp.windows.npc_dialogue_menu.text_colour", "0xffffffff"),
    ("nqp.windows.npc_dialogue.text_colour", "0xffffffff"),
    (
        "nqp.windows.npc_dialogue.pager",
        "{ previous = 'btn_Pre', next = 'btn_Next', single = ['btn_Ok_center'], first = ['', 'btn_UpperEvent'], \
         middle = ['', 'btn_UpperEvent'], last = ['btn_Ok_right', 'btn_UpperEvent'], enter = ['btn_Ok_right', \
         'btn_Ok_center'] }",
    ),
];
/// CONV-071A (Q-2143): 1.097's values. Its NPC menu copies `Text_Menu` once per choice and picks a choice by a click
/// on its text, stretching the three side pieces over the rows and moving the three bottom pieces below the last; its
/// other values are 1.298's, its talk window having 1.298's controls.
const KO1097_VALUES: &[(&str, &str)] = &[
    ("nqp.dialogue.line_gap", "3"),
    (
        "nqp.windows.npc_dialogue_menu.rows",
        "{ templates = ['Text_Menu'], button = 'Text_Menu', label = 'Text_Menu', pitch_from = 'Text_Menu', \
         grow = ['img_lmenu', 'img_cmenu', 'img_rmenu'], follow = ['img_lBottom', 'img_cBottom', 'img_rBottom'], \
         max = 10 }",
    ),
    ("nqp.windows.npc_dialogue_menu.wrap_margin", "14"),
    ("nqp.windows.npc_dialogue_menu.text_colour", "0xffffffff"),
    ("nqp.windows.npc_dialogue.text_colour", "0xffffffff"),
    (
        "nqp.windows.npc_dialogue.pager",
        "{ previous = 'btn_Pre', next = 'btn_Next', single = ['btn_Ok_center'], first = ['', 'btn_UpperEvent'], \
         middle = ['', 'btn_UpperEvent'], last = ['btn_Ok_right', 'btn_UpperEvent'], enter = ['btn_Ok_right', \
         'btn_Ok_center'] }",
    ),
];
/// The profile file of [`KO1298_VALUES`].
const VALUES_FILE: &str = "profile/ui/quests_party.toml";
/// CONV-071 (Q-2070): the windows that work on the 1.298 layouts only through a value of [`KO1298_VALUES`]: the menu
/// through its template rows (NQP-028), the talk through its pager (NQP-029). Under an engine that does not accept
/// the value, the window stays left out, as before, and waits.
const KO1298_WINDOW_NEEDS: &[(&str, &str)] = &[
    ("npc_dialogue_menu", "nqp.windows.npc_dialogue_menu.rows"),
    ("npc_dialogue", "nqp.windows.npc_dialogue.pager"),
];

/// The status window's clan tabs (CSC-020, `clans.tab`): the tab controls and their pressed-tab images. The 1.298
/// status frame has one button per clan tab and no pressed-tab image, so both active names are empty, which binds no
/// active image (Q-1839). Written whole, as the profile requires every field once the key is written.
const KO1298_CLAN_TAB: ClanTab = ClanTab {
    control: "btn_clan",
    alt_control: "btn_knights",
    active: "",
    alt_active: "",
};

/// The 1534 pressed-tab images of the status window's clan tabs, which `clans.tab` names by default.
const CLAN_TAB_ACTIVE: [&str; 2] = ["btn_clan_active", "btn_knights_active"];

/// A version's `clans.tab` (CSC-020).
struct ClanTab {
    control: &'static str,
    alt_control: &'static str,
    active: &'static str,
    alt_active: &'static str,
}

/// Mappings that rest on weaker evidence than a shared ID, kind and role (Q-1839): window, 1534 control, evidence.
const KO1298_WEAK: &[(&str, &str, &str)] = &[
    (
        "status_page",
        "Title_RealmPoint",
        "position only: the text at the left of Text_RealmPoint, in the same row",
    ),
    (
        "inventory",
        "img_Destroy_middle",
        "one image for three: the 1.298 destroy confirmation has one image where 1534 has a top, middle and bottom",
    ),
];

/// A group of another window that serves as a whole window (Q-1839): the window it becomes, the window that drew it
/// and the group's control ID. The 1.298 minimap is the state bar's (the HP bar's) `Group_MiniMap`.
const KO1298_GROUPS: &[(&str, &str, &str)] = &[("minimap", "hp_bar", "Group_MiniMap")];

/// A task-bar row of the version (HUD-033, MAP-797): the control, the action, its argument and the `show_when` terms.
type Row = (&'static str, Option<&'static str>, &'static [&'static str]);

/// A task-bar button of the version bound by its stock meaning (MAP-797): the control, the row, and the row bound
/// while the pinned engine does not accept it yet (`None`: the button stays inert until then).
type Button = (&'static str, Row, Option<Row>);

/// The 1.298 command bar's rows (MAP-797, Q-2057) that the 1534 task-bar rows do not already bind through
/// `KO1298_CONTROLS` (stand, sit, trade, skills, character and inventory). `btn_walk` and `btn_run` share one place,
/// as do `btn_invite` and `btn_disband`.
const KO1298_BUTTONS: &[Button] = &[
    (
        "btn_invite",
        ("server", Some("party_invite_quiet"), &["party_invite_shown"]),
        Some(("server", Some("party_invite_quiet"), &[])),
    ),
    (
        "btn_disband",
        ("server", Some("party_button"), &["party_button_shown"]),
        Some(("server", Some("party_disband"), &["party_leader"])),
    ),
    ("btn_option", ("window", Some("command_list"), &[]), None),
    ("btn_map", ("window", Some("minimap"), &[]), None),
    ("btn_exit", ("exit", None, &[]), None),
    (
        "btn_walk",
        ("gait", None, &["running"]),
        Some(("gait", None, &[])),
    ),
    ("btn_run", ("gait", None, &["walking"]), Some(("gait", None, &[]))),
    ("btn_attack", ("input", Some("auto_attack"), &[]), None),
    ("btn_camera", ("input", Some("next_view"), &[]), None),
];

/// The 1.298 character frame's tabs (MAP-797): the tab control and its page window, with no pressed-tab control (the
/// stock frame draws the selected tab button pressed). A tab whose page window is not in the package gets no row and
/// is listed. The clan tabs are CSC-020's `clans.tab` (`KO1298_CLAN_TAB`).
const KO1298_TABS: &[(&str, &str)] = &[
    ("btn_state", "status_page"),
    ("btn_quest", "ka_page_quest"),
    ("btn_friends", "friends"),
];

/// The 1.298 status page's lines that the 1534 page lacks (MAP-408, Q-2057): control and text rows `(when, text)`.
/// The race names are texts 3605, 3607, 3608, 3606 for races 1 to 4 and 3602, 3603, 3604 for races 11 to 13; any
/// other race matches no row, so the line clears (IWN-032).
const KO1298_STATUS_LINES: &[(&str, &[(&str, &str)])] = &[
    ("Text_HP", &[("", "ko.status.hp")]),
    ("Text_MP", &[("", "ko.status.mp")]),
    ("Text_Weight", &[("", "ko.status.weight")]),
    (
        "Text_Race",
        &[
            ("race = 1", "ko.text.3605"),
            ("race = 2", "ko.text.3607"),
            ("race = 3", "ko.text.3608"),
            ("race = 4", "ko.text.3606"),
            ("race = 11", "ko.text.3602"),
            ("race = 12", "ko.text.3603"),
            ("race = 13", "ko.text.3604"),
        ],
    ),
];

/// The 1.298 status page's main-statistic labels (MAP-408, Q-2056): the label and its statistic. The stock 1.298
/// client hides all five and shows the class's pair, never recolouring them, so each gets a `show = true` row with the
/// main-statistics test of the 1534 title it stands for.
const KO1298_STAT_LABELS: &[(&str, &str)] = &[
    ("img_str", "Title_Strength"),
    ("img_sta", "Title_Stamina"),
    ("img_dex", "Title_Dexterity"),
    ("img_int", "Title_Intelligence"),
    ("img_map", "Title_MagicAttack"),
];

/// 1.264's controls besides 1.298's (Q-2131): its shop and storage windows have no weight text.
const KO1264_CONTROLS: &[Control] = &[
    ("shop", Ids::Items, "text_weight", ""),
    ("storage", Ids::Items, "text_weight", ""),
];

/// 1.097's controls besides 1.298's (Q-2142), applied after them. The evidence is in `docs/versions/ko1097.md`.
const KO1097_CONTROLS: &[Control] = &[
    // As 1.264's, its shop and storage windows have no weight text.
    ("shop", Ids::Items, "text_weight", ""),
    ("storage", Ids::Items, "text_weight", ""),
    // Its status page's statistic labels are images, not texts, and it has no realm-point line.
    ("status_page", Ids::Items, "Title_Strength", ""),
    ("status_page", Ids::Items, "Title_Stamina", ""),
    ("status_page", Ids::Items, "Title_Dexterity", ""),
    ("status_page", Ids::Items, "Title_Intelligence", ""),
    ("status_page", Ids::Items, "Title_MagicAttack", ""),
    ("status_page", Ids::Items, "Title_RealmPoint", ""),
    // Its clan page has one member list across the width of 1.298's four column lists, and no party button.
    ("clan", Ids::Social, "List_clan_ChrID", "List_clan_Member"),
    ("clan", Ids::Social, "List_clan_Grade", ""),
    ("clan", Ids::Social, "List_clan_Job", ""),
    ("clan", Ids::Social, "List_clan_Level", ""),
    ("clan", Ids::Social, "btn_Clan_party", ""),
    // CONV-071A (Q-2143): the NPC menu has no name plate.
    ("npc_dialogue_menu", Ids::Party, "txt_title", ""),
    ("npc_dialogue_menu", Ids::Party, "img_bottom", ""),
    // CONV-071A (Q-2144): the class change offers two specialisations; 1534's one class change takes the first pair,
    // and the second is hidden (`version::start_hidden`, reported as inert).
    ("class_change", Ids::ClassWindow, "accept", "Btn_Class0"),
    ("class_change", Ids::ClassWindow, "info", "Text_info0"),
    // Its party rows have curse and poison bars in place of the slow, lasting and drop HP bars.
    ("party", Ids::Party, "progress_hp_0_slow", ""),
    ("party", Ids::Party, "progress_hp_0_lasting", ""),
    ("party", Ids::Party, "progress_hp_0_drop", ""),
    ("party", Ids::Party, "progress_hp_1_slow", ""),
    ("party", Ids::Party, "progress_hp_1_lasting", ""),
    ("party", Ids::Party, "progress_hp_1_drop", ""),
    ("party", Ids::Party, "progress_hp_2_slow", ""),
    ("party", Ids::Party, "progress_hp_2_lasting", ""),
    ("party", Ids::Party, "progress_hp_2_drop", ""),
    ("party", Ids::Party, "progress_hp_3_slow", ""),
    ("party", Ids::Party, "progress_hp_3_lasting", ""),
    ("party", Ids::Party, "progress_hp_3_drop", ""),
    ("party", Ids::Party, "progress_hp_4_slow", ""),
    ("party", Ids::Party, "progress_hp_4_lasting", ""),
    ("party", Ids::Party, "progress_hp_4_drop", ""),
    ("party", Ids::Party, "progress_hp_5_slow", ""),
    ("party", Ids::Party, "progress_hp_5_lasting", ""),
    ("party", Ids::Party, "progress_hp_5_drop", ""),
    ("party", Ids::Party, "progress_hp_6_slow", ""),
    ("party", Ids::Party, "progress_hp_6_lasting", ""),
    ("party", Ids::Party, "progress_hp_6_drop", ""),
    ("party", Ids::Party, "progress_hp_7_slow", ""),
    ("party", Ids::Party, "progress_hp_7_lasting", ""),
    ("party", Ids::Party, "progress_hp_7_drop", ""),
];

/// 1.453's controls (Q-2155): its windows are 1534's in place, so only the controls its layouts lack, or name
/// otherwise, differ. Each was found by comparing its layouts' control ids with 1534's (`docs/versions/ko1453.md`).
const KO1453_CONTROLS: &[Control] = &[
    ("chat", Ids::Hud, "str_Ch", ""),
    ("minimap", Ids::Hud, "scroll_alpha", ""),
    ("notice", Ids::Hud, "scroll", ""),
    ("task_bar", Ids::Hud, "btn_07", ""),
    ("task_bar_sub", Ids::Hud, "btn_chat_creat", ""),
    ("task_bar_sub", Ids::Hud, "btn_movie_record", ""),
    // The cultivation group is named without 1534's second `_new`, with the same area in it.
    (
        "world_map",
        Ids::Hud,
        "Group_cultivation_new_new",
        "Group_cultivation_new",
    ),
    (
        "world_map",
        Ids::Hud,
        "Group_cultivation_new_new/area_cultivation_new",
        "Group_cultivation_new/area_cultivation_new",
    ),
    // No finder.
    ("world_map", Ids::Hud, "btn_finder", ""),
    ("world_map", Ids::Hud, "txt_finder", ""),
    ("world_map", Ids::Hud, "grp_finder", ""),
    ("world_map", Ids::Hud, "grp_finder/scroll", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_0", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_1", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_2", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_3", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_4", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_5", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_6", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_7", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_8", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_9", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_10", ""),
    ("world_map", Ids::Hud, "grp_finder/txt_find_11", ""),
    // No bag page.
    ("inventory", Ids::Items, "img_hide", ""),
    ("inventory", Ids::Items, "base_bag", ""),
    ("inventory", Ids::Items, "string_Bag", ""),
    ("inventory", Ids::Items, "btn_bag_ok", ""),
    ("inventory", Ids::Items, "btn_bag_cancel", ""),
    ("inventory", Ids::Items, "btn_bag1", ""),
    ("inventory", Ids::Items, "btn_bag2", ""),
    ("status_page", Ids::Items, "Title_RealmPoint", ""),
    // As 1534's, the piece exchange window has start and stop only. The engine wants its OK button when an exchange
    // service has no roulette, as with the 1.298 round's server data that stands in for 1.453's.
    ("item_exchange", Ids::Items, "btn_ok", ""),
    ("alliance_leader", Ids::Social, "text_knightsgrade", ""),
    ("alliance_member", Ids::Social, "text_knightsgrade", ""),
    ("clan", Ids::Social, "Text_ClansGrade", ""),
    ("clan", Ids::Social, "Btn_clan_transfer", ""),
    ("clan_alt", Ids::Social, "Text_ClansGrade", ""),
    ("clan_alt", Ids::Social, "Btn_clan_transfer", ""),
    ("symbol_preview", Ids::Social, "str_bmp1", ""),
    ("symbol_preview", Ids::Social, "str_bmp2", ""),
    ("symbol_preview", Ids::Social, "str_tga1", ""),
    ("symbol_preview", Ids::Social, "str_tga2", ""),
    // The cloak shop pages through patterns and shows no current cloak.
    ("cloak_shop", Ids::World, "area_current", ""),
    ("cloak_shop", Ids::World, "img_current", ""),
    ("cloak_shop", Ids::World, "img_current_back", ""),
    ("quest_viewer", Ids::Party, "img_tag_1", ""),
    ("quest_viewer", Ids::Party, "img_tag_2", ""),
    ("quest_viewer", Ids::Party, "img_tag_3", ""),
    ("quest_viewer", Ids::Party, "img_tag_4", ""),
    // The familiar bar has seven slots and no attack button; the familiar's page no equipment places.
    ("familiar_bar", Ids::Familiar, "group_layout_0/area_slot_7", ""),
    ("familiar_bar", Ids::Familiar, "group_layout_0/btn_attack", ""),
    ("familiar_bar", Ids::Familiar, "group_layout_1/area_slot_7", ""),
    ("familiar_bar", Ids::Familiar, "group_layout_1/btn_attack", ""),
    ("familiar_items", Ids::Familiar, "area_place_0", ""),
    ("familiar_items", Ids::Familiar, "area_place_1", ""),
    ("familiar_items", Ids::Familiar, "area_place_2", ""),
    ("familiar_items", Ids::Familiar, "area_place_3", ""),
    ("familiar_items", Ids::Familiar, "area_place_4", ""),
    ("familiar_items", Ids::Familiar, "area_place_5", ""),
    ("familiar_items", Ids::Familiar, "area_place_6", ""),
];

/// The HUD changes of one version.
pub(crate) struct VersionHud {
    controls: &'static [Control],
    /// The version's own controls besides those it shares with another version's `controls`.
    own_controls: &'static [Control],
    held: &'static [Control],
    features_off: &'static [&'static str],
    clan_tab: Option<ClanTab>,
    weak: &'static [(&'static str, &'static str, &'static str)],
    groups: &'static [(&'static str, &'static str, &'static str)],
    buttons: &'static [Button],
    tabs: &'static [(&'static str, &'static str)],
    status_lines: &'static [(&'static str, &'static [(&'static str, &'static str)])],
    stat_labels: &'static [(&'static str, &'static str)],
    values: &'static [(&'static str, &'static str)],
    window_needs: &'static [(&'static str, &'static str)],
}

impl VersionHud {
    pub(crate) fn of(version: ClientVersion) -> Option<Self> {
        match version {
            ClientVersion::Ko1534 => None,
            // Q-2155: 1.453 has 1534's windows in place; its absent windows are left out, and its own controls differ.
            ClientVersion::Ko1453 => Some(Self {
                controls: &[],
                own_controls: KO1453_CONTROLS,
                held: &[],
                features_off: &[],
                clan_tab: None,
                weak: &[],
                groups: &[],
                buttons: &[],
                tabs: &[],
                status_lines: &[],
                stat_labels: &[],
                values: &[],
                window_needs: &[],
            }),
            // CONV-062: 1.264 (Q-2131) and 1.097 (Q-2142) take 1.298's rules with their own differences.
            ClientVersion::Ko1298 | ClientVersion::Ko1264 | ClientVersion::Ko1268 | ClientVersion::Ko1097 => {
                Some(Self {
                    controls: KO1298_CONTROLS,
                    own_controls: match version {
                        ClientVersion::Ko1264 | ClientVersion::Ko1268 => KO1264_CONTROLS,
                        ClientVersion::Ko1097 => KO1097_CONTROLS,
                        _ => &[],
                    },
                    held: KO1298_HELD,
                    features_off: KO1298_FEATURES_OFF,
                    clan_tab: Some(KO1298_CLAN_TAB),
                    weak: KO1298_WEAK,
                    groups: KO1298_GROUPS,
                    buttons: KO1298_BUTTONS,
                    tabs: KO1298_TABS,
                    status_lines: KO1298_STATUS_LINES,
                    // Q-2142: 1.097's labels are images, which the stock page shows as they are.
                    stat_labels: if version == ClientVersion::Ko1097 {
                        &[]
                    } else {
                        KO1298_STAT_LABELS
                    },
                    values: if version == ClientVersion::Ko1097 {
                        KO1097_VALUES
                    } else {
                        KO1298_VALUES
                    },
                    window_needs: KO1298_WINDOW_NEEDS,
                })
            }
        }
    }
}

/// What the report's `versions` section lists of the HUD changes (CONV-062).
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct HudReport {
    /// Windows left out of the registry: those the client lacks and those whose feature is turned off.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) windows_absent: BTreeSet<String>,
    /// Windows drawn from the version's window of the same role: the UI-table column each is drawn from.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) windows_mapped: BTreeMap<String, usize>,
    /// Windows made from a group of another window: `<parent window>/<group>` per window.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) windows_from_groups: BTreeMap<String, String>,
    /// Per window, each 1534 control mapped onto the version's control.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) controls_mapped: BTreeMap<String, BTreeMap<String, String>>,
    /// Per window, each control the version maps onto a role the pinned engine does not bind in that window, with the
    /// version's control it waits to be mapped onto (Q-1961).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) controls_waiting: BTreeMap<String, BTreeMap<String, String>>,
    /// Per window, the mappings of `controls_mapped` that are weak, each with its evidence.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) controls_weak: BTreeMap<String, BTreeMap<String, String>>,
    /// Per window, each of the version's controls bound to a profile action by meaning: the action and argument.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) controls_bound: BTreeMap<String, BTreeMap<String, String>>,
    /// Per window, each of the version's controls whose row the pinned engine does not accept yet, with that row;
    /// the control is bound by its interim row in `controls_bound`, or else has no row until then (MAP-797,
    /// Q-2057).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) rows_waiting: BTreeMap<String, BTreeMap<String, String>>,
    /// Each window the version draws only through a profile value the pinned engine does not accept yet, with that
    /// value's key; the window is left out until then (CONV-071, Q-2070).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) windows_waiting: BTreeMap<String, String>,
    /// Each profile value the version writes (CONV-071), with its value.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) values_written: BTreeMap<String, String>,
    /// Each profile value the version would write that the pinned engine does not accept yet, with its value
    /// (CONV-071, Q-2070).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) values_waiting: BTreeMap<String, String>,
    /// Per window, each of the version's controls left inert, with why.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) controls_inert: BTreeMap<String, BTreeMap<String, String>>,
    /// Per window, each 1534 control turned off.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) controls_off: BTreeMap<String, BTreeSet<String>>,
    /// Each profile setting that names a control its window lacks, turned off even where `check-content` does not
    /// ask for the control (Q-1840): `<file> <key>: <window>/<control>`.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) settings_off: BTreeSet<String>,
    /// Each profile entry turned off because it opens or needs a window left out: `<file> <key>: <window>`.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) features_off: BTreeSet<String>,
}

/// Applies the version's HUD changes to the written package, once every profile file is written.
pub(crate) fn apply(package: &mut Package, report: &mut Report) -> FormatResult<()> {
    apply_with(package, report, hud_role_declared, engine_accepts)
}

/// `apply`, with `declared` telling whether the engine binds a role in a window (`hud_role_declared`), and `accepts`
/// whether it accepts a profile key's value (`engine_accepts`).
fn apply_with(
    package: &mut Package,
    report: &mut Report,
    declared: impl Fn(&str, &str) -> FormatResult<bool>,
    accepts: impl Fn(&str, Value) -> FormatResult<bool>,
) -> FormatResult<()> {
    let Some(version) = report.versions.as_ref().map(|versions| versions.client) else {
        return Ok(());
    };
    let changes = apply_version(package, report, version, None, declared, accepts)?;
    if let (Some(changes), Some(versions)) = (changes, report.versions.as_mut()) {
        versions.hud = Some(changes);
    }
    Ok(())
}

/// CONV-073 (Q-2104, Q-2106): a look's HUD changes over a base package whose registry already holds the look's
/// windows: `version`'s changes, made to the windows in `ours` only. A window of the base's keeps its entry, and
/// counts as present wherever a look window needs it (a task-bar button's target, a status tab's page).
pub(crate) fn apply_look(
    package: &mut Package,
    report: &mut Report,
    version: ClientVersion,
    ours: &BTreeSet<String>,
) -> FormatResult<HudReport> {
    Ok(apply_version(
        package,
        report,
        version,
        Some(ours),
        hud_role_declared,
        engine_accepts,
    )?
    .unwrap_or_default())
}

/// The window a version value of [`VersionHud::values`] belongs to: `nqp.windows.<window>.…`; for a look, also the
/// NPC dialogue's shared `nqp.dialogue.…` (CONV-071), which a version's own HUD writes whatever its windows.
fn value_window(key: &str, look: bool) -> Option<&str> {
    key.strip_prefix("nqp.windows.")
        .and_then(|rest| rest.split('.').next())
        .or_else(|| (look && key.starts_with("nqp.dialogue.")).then_some("npc_dialogue"))
}

/// `version`'s HUD changes; with `ours`, to those windows only. `None` when the version has none.
fn apply_version(
    package: &mut Package,
    report: &mut Report,
    version: ClientVersion,
    ours: Option<&BTreeSet<String>>,
    declared: impl Fn(&str, &str) -> FormatResult<bool>,
    accepts: impl Fn(&str, Value) -> FormatResult<bool>,
) -> FormatResult<Option<HudReport>> {
    let Some(hud) = VersionHud::of(version) else {
        return Ok(None);
    };
    let look = ours.is_some();
    let mine = |window: &str| ours.is_none_or(|ours| ours.contains(window));
    let mut inert: Vec<(&str, &str, &str)> = Vec::new();
    if version == ClientVersion::Ko1097 {
        // CONV-071A (Q-2144): the second specialisation's pair, written hidden.
        let why = "hidden: the second specialisation of two, which 1534's one class change lacks (CONV-071A)";
        inert.extend([
            ("class_change", "Btn_Class1", why),
            ("class_change", "Text_info1", why),
        ]);
    }
    let mut files = Files::default();
    let Some(registry) = files.get(package, cs_formats::layout::registry::ASSET_ID)? else {
        return Ok(None);
    };
    let mut changes = HudReport::default();
    for &(window, parent, group) in hud.groups {
        if mine(parent) && split_group(package, registry, window, parent, group)? {
            changes
                .windows_from_groups
                .insert(window.to_owned(), format!("{parent}/{group}"));
        }
    }
    let mut waiting = BTreeMap::new();
    for &(window, key) in hud.window_needs {
        let literal = hud
            .values
            .iter()
            .find(|(value_key, _)| *value_key == key)
            .map(|(_, literal)| *literal)
            .ok_or("a window need without its value")?;
        if registry.contains_key(window) && mine(window) && !accepts(key, parse_value(literal)?)? {
            waiting.insert(window.to_owned(), key.to_owned());
        }
    }
    let mut absent = BTreeSet::new();
    registry.retain(|name, window| {
        if !mine(name) {
            return true;
        }
        if waiting.contains_key(name) {
            absent.insert(name.to_owned());
            return false;
        }
        let drawn = window.get("layout").is_some()
            || window
                .get("place")
                .and_then(|place| place.get("by_width"))
                .is_some();
        let off = hud.features_off.contains(&name);
        if !drawn || off {
            absent.insert(name.to_owned());
        }
        drawn && !off
    });
    // Every window the package keeps; `ours` those of them this call changes.
    let present: BTreeSet<String> = registry.keys().cloned().collect();
    let ours: BTreeSet<String> = present.iter().filter(|window| mine(window)).cloned().collect();
    changes.windows_mapped = crate::version::window_columns(version)
        .iter()
        .filter(|(window, _)| ours.contains(*window))
        .map(|(window, column)| ((*window).to_owned(), *column))
        .collect();
    changes.windows_absent.clone_from(&absent);
    for (window, control, why) in inert {
        if ours.contains(window) {
            changes
                .controls_inert
                .entry(window.to_owned())
                .or_default()
                .insert(control.to_owned(), why.to_owned());
        }
    }
    changes.windows_waiting = waiting;
    turn_off(package, &mut files, &absent, &mut changes.features_off)?;
    for &(window, ids, control, to) in hud.controls.iter().chain(hud.own_controls) {
        if !ours.contains(window) {
            continue;
        }
        let (file, path) = ids.location(window);
        let Some(doc) = files.get(package, file)? else {
            continue;
        };
        table_at(doc, &path).insert(control.to_owned(), Value::String(to.to_owned()));
        // A version's own entry replaces the shared one for the same control, in the report as in the profile.
        if let Some(mapped) = changes.controls_mapped.get_mut(window) {
            mapped.remove(control);
        }
        if let Some(off) = changes.controls_off.get_mut(window) {
            off.remove(control);
        }
        if to.is_empty() {
            changes
                .controls_off
                .entry(window.to_owned())
                .or_default()
                .insert(control.to_owned());
        } else {
            changes
                .controls_mapped
                .entry(window.to_owned())
                .or_default()
                .insert(control.to_owned(), to.to_owned());
        }
    }
    // CONV-062: an NPC menu choice whose control the version's menu window lacks is left out.
    let registry = files
        .get(package, cs_formats::layout::registry::ASSET_ID)?
        .cloned()
        .unwrap_or_default();
    let mut roots = BTreeMap::new();
    for window in &ours {
        roots.insert(window.clone(), window_roots(package, &registry, window)?);
    }
    if let Some(doc) = files.get(package, "tables/npc_menus.toml")? {
        for row in rows_mut(doc, &["row"]) {
            let window = row
                .get("window")
                .and_then(Value::as_str)
                .unwrap_or("npc_menu")
                .to_owned();
            let Some(roots) = roots.get(&window).filter(|roots| !roots.is_empty()) else {
                continue;
            };
            retain_rows(row, &["choices"], |choice| {
                let Some(control) = choice.get("control").and_then(Value::as_str) else {
                    return true;
                };
                let present = roots.iter().any(|root| has_control(root, control));
                if !present {
                    changes
                        .features_off
                        .insert(format!("tables/npc_menus.toml row.choices: {window}/{control}"));
                }
                present
            });
        }
    }
    // HUD-032 (Q-1961): a role the pinned engine does not bind in the window is not written; it waits.
    for &(window, ids, control, to) in hud.held {
        if !ours.contains(window) {
            continue;
        }
        if !declared(window, control)? {
            changes
                .controls_waiting
                .entry(window.to_owned())
                .or_default()
                .insert(control.to_owned(), to.to_owned());
            continue;
        }
        let (file, path) = ids.location(window);
        let Some(doc) = files.get(package, file)? else {
            continue;
        };
        table_at(doc, &path).insert(control.to_owned(), Value::String(to.to_owned()));
        changes
            .controls_mapped
            .entry(window.to_owned())
            .or_default()
            .insert(control.to_owned(), to.to_owned());
    }
    for &(window, control, evidence) in hud.weak {
        if changes
            .controls_mapped
            .get(window)
            .is_some_and(|controls| controls.contains_key(control))
        {
            changes
                .controls_weak
                .entry(window.to_owned())
                .or_default()
                .insert(control.to_owned(), evidence.to_owned());
        }
    }
    // CSC-020: the status window's clan tabs, while a clan page is kept. `clans.tab` is in the server's social values.
    if let Some(tab) = &hud.clan_tab
        && ours.contains("status")
        && (present.contains("clan") || present.contains("clan_alt"))
        && let Some(doc) = files.get(package, "profile/social.toml")?
    {
        table_at(doc, &["clans"]).insert(
            "tab".to_owned(),
            Value::Table(Table::from_iter([
                ("control".to_owned(), Value::from(tab.control)),
                ("alt_control".to_owned(), Value::from(tab.alt_control)),
                ("active".to_owned(), Value::from(tab.active)),
                ("alt_active".to_owned(), Value::from(tab.alt_active)),
            ])),
        );
        for (active, default) in [tab.active, tab.alt_active].into_iter().zip(CLAN_TAB_ACTIVE) {
            if active.is_empty() {
                changes
                    .controls_off
                    .entry("status".to_owned())
                    .or_default()
                    .insert(default.to_owned());
            }
        }
    }
    if ours.contains("chat") {
        older_chat_sizing(package, &mut files)?;
    }
    settings_off(package, &mut files, &ours, &mut changes.settings_off)?;
    // The version's own buttons bound by their stock meaning (HUD-033, MAP-797). A row the pinned engine does not
    // accept yet waits: its interim row is bound, or the button stays inert, until an engine that accepts it.
    if ours.contains("task_bar")
        && let Some(doc) = files.get(package, "profile/hud.toml")?
    {
        let mut written = Vec::new();
        for &(control, wanted, interim) in hud.buttons {
            let (action, arg, _) = wanted;
            if action == "window"
                && let Some(target) = arg
                && !present.contains(target)
            {
                changes
                    .controls_inert
                    .entry("task_bar".to_owned())
                    .or_default()
                    .insert(
                        control.to_owned(),
                        format!("its target, the {target} window, is left out"),
                    );
                continue;
            }
            let row = if accepts(
                "hud.taskbar.buttons",
                Value::Array(vec![button_row(control, wanted)]),
            )? {
                wanted
            } else {
                changes
                    .rows_waiting
                    .entry("task_bar".to_owned())
                    .or_default()
                    .insert(control.to_owned(), row_text(wanted));
                // With no interim row the button gets no row, and is listed only as waiting.
                let Some(row) = interim else { continue };
                row
            };
            written.push(button_row(control, row));
            changes
                .controls_bound
                .entry("task_bar".to_owned())
                .or_default()
                .insert(control.to_owned(), row_text(row));
        }
        let rows = table_at(doc, &["taskbar"])
            .entry("buttons")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(rows) = rows.as_array_mut() {
            rows.extend(written);
        }
    }
    // MAP-797: the character frame's tabs, and MAP-408 (Q-2056, Q-2057): the status page's own lines and labels.
    if ours.contains("status")
        && let Some(doc) = files.get(package, "profile/iwn.toml")?
    {
        if !hud.tabs.is_empty() {
            let mut tabs = Vec::new();
            for &(control, window) in hud.tabs {
                if present.contains(window) {
                    tabs.push(Value::Table(Table::from_iter([
                        ("control".to_owned(), Value::from(control)),
                        ("window".to_owned(), Value::from(window)),
                    ])));
                } else {
                    changes
                        .controls_inert
                        .entry("status".to_owned())
                        .or_default()
                        .insert(
                            control.to_owned(),
                            format!("its page, the {window} window, is left out"),
                        );
                }
            }
            table_at(doc, &["status"]).insert("tabs".to_owned(), Value::Array(tabs));
        }
        if ours.contains("status_page") {
            let lines = table_at(doc, &["status"])
                .entry("lines")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(lines) = lines.as_array_mut() {
                for &(control, texts) in hud.status_lines {
                    let text = match texts {
                        [("", text)] => Value::from(*text),
                        texts => Value::Array(
                            texts
                                .iter()
                                .map(|&(when, text)| {
                                    Value::Table(Table::from_iter([
                                        ("text".to_owned(), Value::from(text)),
                                        ("when".to_owned(), Value::from(when)),
                                    ]))
                                })
                                .collect(),
                        ),
                    };
                    lines.push(Value::Table(Table::from_iter([
                        ("control".to_owned(), Value::from(control)),
                        ("text".to_owned(), text),
                    ])));
                }
            }
            stat_labels(doc, hud.stat_labels, &accepts, &mut changes)?;
        }
    }
    for &(key, literal) in hud.values {
        let window = value_window(key, look);
        let window_waits = window.is_some_and(|window| changes.windows_waiting.contains_key(window));
        if window.is_some_and(|window| !ours.contains(window)) && !window_waits {
            continue;
        }
        let value = parse_value(literal)?;
        if window_waits || !accepts(key, value.clone())? {
            changes.values_waiting.insert(key.to_owned(), literal.to_owned());
            continue;
        }
        let Some(doc) = files.get(package, VALUES_FILE)? else {
            continue;
        };
        let path: Vec<&str> = key.split('.').collect();
        let (last, parents) = path.split_last().ok_or("version value key")?;
        table_at(doc, parents).insert((*last).to_owned(), value);
        changes.values_written.insert(key.to_owned(), literal.to_owned());
    }
    files.write(package)?;
    for (key, value) in &changes.values_waiting {
        warn(
            report,
            VALUES_FILE,
            format!("the {version} value {key} waits for an engine that accepts it ({value})"),
        );
    }
    for (window, from) in &changes.windows_from_groups {
        warn(
            report,
            cs_formats::layout::registry::ASSET_ID,
            format!(
                "the {version} {window} window is made from the group {from}, which its parent no longer draws"
            ),
        );
    }
    for (window, controls) in &changes.controls_inert {
        for (control, reason) in controls {
            warn(
                report,
                cs_formats::layout::registry::ASSET_ID,
                format!("the {version} {window} window's {control} stays inert: {reason}"),
            );
        }
    }
    for (window, controls) in &changes.rows_waiting {
        for (control, row) in controls {
            warn(
                report,
                cs_formats::layout::registry::ASSET_ID,
                format!(
                    "the {version} {window} window's {control} waits for an engine that accepts its row ({row})"
                ),
            );
        }
    }
    for window in &changes.windows_absent {
        let reason = if let Some(key) = changes.windows_waiting.get(window) {
            format!(
                "the {version} {window} window waits for an engine that accepts {key}; it is left out with its \
                 features until then"
            )
        } else if hud.features_off.contains(&window.as_str()) {
            format!(
                "the {version} {window} window lacks the controls its feature requires; it is left out with its features"
            )
        } else {
            format!("the {version} client has no {window} window; it is left out with its features")
        };
        warn(report, cs_formats::layout::registry::ASSET_ID, reason);
    }
    for (window, column) in &changes.windows_mapped {
        warn(
            report,
            cs_formats::layout::registry::ASSET_ID,
            format!("the {version} {window} window is drawn from UI table column {column}"),
        );
    }
    for (window, controls) in &changes.controls_off {
        for control in controls {
            warn(
                report,
                cs_formats::layout::registry::ASSET_ID,
                format!("the {version} {window} window has no control {control}; its binding is turned off"),
            );
        }
    }
    for (window, controls) in &changes.controls_waiting {
        for (control, to) in controls {
            warn(
                report,
                cs_formats::layout::registry::ASSET_ID,
                format!(
                    "the {version} {window} window's {to} waits for an engine that binds the role {control}; it is not mapped yet"
                ),
            );
        }
    }
    for entry in &changes.settings_off {
        warn(
            report,
            entry.split(' ').next().unwrap_or_default(),
            format!("{entry} is turned off: the {version} window lacks the control"),
        );
    }
    for entry in &changes.features_off {
        warn(
            report,
            entry.split(' ').next().unwrap_or_default(),
            format!("{entry} is turned off"),
        );
    }
    Ok(Some(changes))
}

/// A task-bar row (HUD-033) for `control`.
fn button_row(control: &str, (action, arg, show_when): Row) -> Value {
    let mut row = Table::from_iter([
        ("control".to_owned(), Value::from(control)),
        ("action".to_owned(), Value::from(action)),
    ]);
    if let Some(arg) = arg {
        row.insert("arg".to_owned(), Value::from(arg));
    }
    if !show_when.is_empty() {
        row.insert("show_when".to_owned(), Value::from(show_when.to_vec()));
    }
    Value::Table(row)
}

/// A row as the report lists it: the action, its argument, and `when <terms>`.
fn row_text((action, arg, show_when): Row) -> String {
    let mut text = arg.map_or_else(|| action.to_owned(), |arg| format!("{action} {arg}"));
    if !show_when.is_empty() {
        text.push_str(&format!(" when {}", show_when.join(", ")));
    }
    text
}

/// MAP-408 (Q-2056): the status page's main-statistic labels replace its recoloured titles once the pinned engine
/// accepts IWN-032's `show` rows. Each label's row keeps the `when` of the 1534 title it stands for; the titles'
/// rows go, the realm-point title's with them (the 1.298 page has no such title). Until then the recoloured titles
/// stay, and the labels are listed as waiting.
fn stat_labels(
    doc: &mut Table,
    labels: &[(&str, &str)],
    accepts: &impl Fn(&str, Value) -> FormatResult<bool>,
    changes: &mut HudReport,
) -> FormatResult<()> {
    let titles = table_at(doc, &["status"])
        .get("titles")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if labels.is_empty() || titles.is_empty() {
        return Ok(());
    }
    let when = |title: &str| {
        titles
            .iter()
            .find(|row| row.get("control").and_then(Value::as_str) == Some(title))
            .and_then(|row| row.get("when"))
            .cloned()
    };
    let rows: Vec<Value> = labels
        .iter()
        .filter_map(|&(label, title)| {
            Some(Value::Table(Table::from_iter([
                ("control".to_owned(), Value::from(label)),
                ("when".to_owned(), when(title)?),
                ("show".to_owned(), Value::Boolean(true)),
            ])))
        })
        .collect();
    if rows.len() != labels.len() {
        return Err(format!("MAP-408: the 1534 status titles lack a row for one of {labels:?}").into());
    }
    if accepts("iwn.status.titles", Value::Array(rows.clone()))? {
        table_at(doc, &["status"]).insert("titles".to_owned(), Value::Array(rows));
    } else {
        for &(label, _) in labels {
            changes
                .rows_waiting
                .entry("status_page".to_owned())
                .or_default()
                .insert(label.to_owned(), "show".to_owned());
        }
    }
    Ok(())
}

/// Whether the engine the converter is built against accepts `value` for the profile key `key`: a profile holding
/// just that key loads under its schema and checks (MAP-797, Q-2057).
///
/// The key is written as the package writes it. A key under its group's name (`hud.…`, `iwn.…`) goes in the group's
/// own file (`profile/<group>.toml`), under its path in the group: the schema files the item window's keys under
/// `profile/ui/items.toml` by their whole names, so a placement by schema file alone loads a profile that misses the
/// group's file and never accepts them. A key whose group has another name (`nqp.…` in `quests_party_ui`) goes in
/// the schema's file under its whole name, as the package writes `profile/ui/quests_party.toml` (Q-2070).
///
/// A key under a schema entry of its own is checked by that entry; one inside an entry's table (`nqp.windows.<w>.rows`
/// under `nqp.windows`, Q-2070) by the closest entry above it, whose load refuses a sub-key it does not know.
fn engine_accepts(key: &str, value: Value) -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    let parts: Vec<&str> = key.split('.').collect();
    let Some(entry) = (1..=parts.len())
        .rev()
        .find_map(|n| schema.entry(&parts[..n].join(".")))
    else {
        return Ok(false);
    };
    let group = entry.group();
    let in_group = key
        .strip_prefix(group)
        .and_then(|suffix| suffix.strip_prefix('.'));
    let path = match in_group {
        Some(_) => format!("profile/{group}.toml"),
        None => entry.file().to_owned(),
    };
    let mut file = Table::new();
    let mut table = &mut file;
    let mut parts = in_group.unwrap_or(key).split('.').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_some() {
            table = table
                .entry(part.to_owned())
                .or_insert_with(|| Value::Table(Table::new()))
                .as_table_mut()
                .ok_or("profile key path")?;
        } else {
            table.insert(part.to_owned(), value.clone());
        }
    }
    let files = BTreeMap::from([(path, file)]);
    let manifest = format!(
        "name = 'row_check'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['{group}']",
        cs_profile::PROFILE_API
    );
    let mut source = cs_profile::MemorySource::new()
        .with_deferred_references()
        .with(cs_profile::MANIFEST_ID, manifest.into_bytes());
    for (file, table) in files {
        source.insert(
            &file,
            toml::to_string(&table)
                .map_err(|error| error.to_string())?
                .into_bytes(),
        );
    }
    Ok(cs_profile::Profile::load(&source, &schema, &cs_profile::engine::engine_tables()?).is_ok())
}

/// Whether the engine the converter is built against binds the role `control` in the HUD window `window` (HUD-001,
/// HUD-007): the window's binding list, expanded under the default profile, names it.
fn hud_role_declared(window: &str, control: &str) -> FormatResult<bool> {
    let manifest = format!(
        "name = 'hud_roles'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = []",
        cs_profile::PROFILE_API
    );
    let source = cs_profile::MemorySource::new().with(cs_profile::MANIFEST_ID, manifest.into_bytes());
    let profile = cs_profile::Profile::load(
        &source,
        &cs_profile::engine::profile_schema()?,
        &cs_profile::engine::engine_tables()?,
    )
    .map_err(|error| format!("CONV-062: the default profile does not load: {error:?}"))?;
    let root = cs_formats::layout::read(
        "format = 1\ndesign_size = [1, 1]\n[root]\nkind = \"window\"\nrect = [0, 0, 1, 1]\n".as_bytes(),
    )?
    .root;
    Ok(
        cs_profile::engine::ui_bindings::expand(&profile, window, 1, &root, &BTreeMap::new())
            .bindings
            .iter()
            .any(|binding| binding.path.eq_ignore_ascii_case(control)),
    )
}

/// The roots of every layout the registry gives `window`.
fn window_roots(
    package: &Package,
    registry: &Table,
    window: &str,
) -> FormatResult<Vec<cs_formats::layout::LayoutNode>> {
    let ids: Vec<String> = match registry.get(window).and_then(|entry| entry.get("layout")) {
        Some(Value::String(id)) => vec![id.clone()],
        Some(Value::Table(nations)) => nations
            .values()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    let mut roots = Vec::new();
    for id in ids {
        if let Some(asset) = package.asset(&id.parse()?) {
            roots.push(cs_formats::layout::read(&asset.bytes)?.root);
        }
    }
    Ok(roots)
}

/// Whether a control name resolves in a layout: a path from the root, or an ID anywhere in the tree (HUD-002's
/// search reaches the window's groups).
fn has_control(root: &cs_formats::layout::LayoutNode, name: &str) -> bool {
    fn descendant(node: &cs_formats::layout::LayoutNode, id: &str) -> bool {
        node.children
            .iter()
            .any(|child| child.id.eq_ignore_ascii_case(id) || descendant(child, id))
    }
    if name.contains('/') {
        root.find_path(name.split('/')).is_some()
    } else {
        descendant(root, name)
    }
}

/// KOP-086 (Q-2282): the chat widening with its window is 1534's alone. An older client's chat keeps the stretch list
/// it had before, and its follow rules keep their left edges: no `right`, and no rule that moves only an edge.
const OLDER_CHAT_STRETCH: [&str; 5] = [
    "text0",
    "img_background",
    "scroll",
    "img_scrollback",
    "img_sizeline",
];

fn older_chat_sizing(package: &Package, files: &mut Files) -> FormatResult<()> {
    let Some(chat) = files
        .get(package, "profile/hud.toml")?
        .and_then(|doc| doc.get_mut("chat"))
        .and_then(Value::as_table_mut)
    else {
        return Ok(());
    };
    chat.insert(
        "stretch".into(),
        Value::Array(OLDER_CHAT_STRETCH.map(|name| Value::String(name.into())).into()),
    );
    if let Some(Value::Array(rows)) = chat.get_mut("follow") {
        rows.retain(|row| row.get("edge").and_then(Value::as_str) != Some("none"));
        for row in rows.iter_mut().filter_map(Value::as_table_mut) {
            row.remove("right");
        }
    }
    Ok(())
}

/// CONV-062 (Q-1840): settings that name controls of a window, which the client looks up at run time without
/// `check-content` asking for them. A control none of the window's layouts has is turned off: dropped from a list,
/// emptied in a list whose places count (the chat and information box hit controls, one per view), and a row that
/// needs it (a drag handle, a war map) is dropped. A war map key whose war maps are all gone is turned off too.
fn settings_off(
    package: &Package,
    files: &mut Files,
    present: &BTreeSet<String>,
    off: &mut BTreeSet<String>,
) -> FormatResult<()> {
    let Some(registry) = files.get(package, cs_formats::layout::registry::ASSET_ID)? else {
        return Ok(());
    };
    let registry = registry.clone();
    let mut roots = BTreeMap::new();
    for window in ["chat", "info_box", "minimap", "status_page", "skills"] {
        if present.contains(window) {
            roots.insert(window, window_roots(package, &registry, window)?);
        }
    }
    let lacks = |window: &str, name: &str| {
        !name.is_empty()
            && roots
                .get(window)
                .is_some_and(|roots| !roots.is_empty() && !roots.iter().any(|root| has_control(root, name)))
    };
    if let Some(doc) = files.get(package, "profile/hud.toml")? {
        for (group, window) in [("chat", "chat"), ("info", "info_box")] {
            let Some(settings) = doc.get_mut(group).and_then(Value::as_table_mut) else {
                continue;
            };
            let mut note = |key: &str, name: &str| {
                off.insert(format!("profile/hud.toml {group}.{key}: {window}/{name}"));
            };
            if let Some(Value::Array(hit)) = settings.get_mut("hit") {
                for name in hit.iter_mut() {
                    if let Some(control) = name.as_str().filter(|control| lacks(window, control)) {
                        note("hit", control);
                        *name = Value::String(String::new());
                    }
                }
            }
            for key in ["pass_through", "stretch", "entry_controls"] {
                if let Some(Value::Array(list)) = settings.get_mut(key) {
                    list.retain(|name| {
                        let gone = name.as_str().is_some_and(|control| lacks(window, control));
                        if gone {
                            note(key, name.as_str().unwrap_or_default());
                        }
                        !gone
                    });
                }
            }
            if let Some(Value::Array(views)) = settings.get_mut("views") {
                for view in views.iter_mut().filter_map(Value::as_table_mut) {
                    if let Some(Value::Array(list)) = view.get_mut("hide") {
                        list.retain(|name| {
                            let gone = name.as_str().is_some_and(|control| lacks(window, control));
                            if gone {
                                note("views.hide", name.as_str().unwrap_or_default());
                            }
                            !gone
                        });
                    }
                }
            }
            if let Some(Value::Array(rows)) = settings.get_mut("drag_handles") {
                rows.retain(|row| {
                    let control = row.get("control").and_then(Value::as_str).unwrap_or_default();
                    let gone = lacks(window, control);
                    if gone {
                        note("drag_handles", control);
                    }
                    !gone
                });
            }
            // KOP-086 (HUD-108, Q-1886): a follow rule goes with the control it moves or the one it follows.
            if let Some(Value::Array(rows)) = settings.get_mut("follow") {
                rows.retain(|row| {
                    let missing: Vec<&str> = ["control", "to"]
                        .into_iter()
                        .filter_map(|field| row.get(field).and_then(Value::as_str))
                        .filter(|control| lacks(window, control))
                        .collect();
                    for control in &missing {
                        note("follow", control);
                    }
                    missing.is_empty()
                });
            }
        }
    }
    // A chat channel whose button or filter toggle the chat window lacks (1.097 has no alliance channel controls).
    if let Some(doc) = files.get(package, "profile/hud.toml")?
        && let Some(Value::Array(rows)) = value_at(doc, &["chat", "channels"])
    {
        rows.retain(|row| {
            let missing = ["button", "filter_toggle"]
                .into_iter()
                .filter_map(|key| row.get(key).and_then(Value::as_str))
                .find(|control| lacks("chat", control));
            if let Some(control) = missing {
                let name = row.get("name").and_then(Value::as_str).unwrap_or_default();
                off.insert(format!("profile/hud.toml chat.channels {name}: chat/{control}"));
            }
            missing.is_none()
        });
    }
    // A status page line whose control the page lacks (IWN-032).
    if let Some(doc) = files.get(package, "profile/iwn.toml")?
        && let Some(Value::Array(rows)) = value_at(doc, &["status", "lines"])
    {
        rows.retain(|row| {
            let control = row.get("control").and_then(Value::as_str).unwrap_or_default();
            let gone = lacks("status_page", control);
            if gone {
                off.insert(format!("profile/iwn.toml status.lines: status_page/{control}"));
            }
            !gone
        });
    }
    // The skill window's controls (a page or tab the window lacks, such as 1.097's master page): an ID is emptied,
    // and a control is dropped from the lists the window shows per class.
    if let Some(doc) = files.get(package, "profile/skills.toml")? {
        if let Some(Value::Table(ids)) = value_at(doc, &["window", "ids"]) {
            for (key, name) in ids.iter_mut() {
                if let Some(control) = name.as_str().filter(|control| lacks("skills", control)) {
                    off.insert(format!("profile/skills.toml window.ids.{key}: skills/{control}"));
                    *name = Value::String(String::new());
                }
            }
        }
        if let Some(Value::Array(rows)) = value_at(doc, &["window", "show"]) {
            for row in rows.iter_mut().filter_map(Value::as_table_mut) {
                if let Some(Value::Array(list)) = row.get_mut("controls") {
                    list.retain(|name| {
                        let gone = name.as_str().is_some_and(|control| lacks("skills", control));
                        if gone {
                            off.insert(format!(
                                "profile/skills.toml window.show: skills/{}",
                                name.as_str().unwrap_or_default()
                            ));
                        }
                        !gone
                    });
                }
            }
        }
    }
    // WKC-021: a war map drawn in a window that lacks its controls.
    let mut war_maps_left = true;
    if let Some(doc) = files.get(package, "profile/wkc.toml")?
        && let Some(Value::Array(rows)) = value_at(doc, &["wkc", "war_map"])
    {
        rows.retain(|row| {
            let window = row.get("window").and_then(Value::as_str).unwrap_or_default();
            let missing = ["toggle", "full_view", "group"]
                .into_iter()
                .filter_map(|key| row.get(key).and_then(Value::as_str))
                .find(|control| lacks(window, control));
            if let Some(control) = missing {
                off.insert(format!("profile/wkc.toml wkc.war_map: {window}/{control}"));
            }
            missing.is_none()
        });
        war_maps_left = !rows.is_empty();
    }
    if !war_maps_left && let Some(doc) = files.get(package, "profile/controls/bindings.toml")? {
        retain_rows(doc, &["bind"], |row| {
            let war_map = row.get("action").and_then(Value::as_str) == Some("wkc.war_map");
            if war_map {
                off.insert("profile/controls/bindings.toml bind wkc.war_map: minimap/war map".to_owned());
            }
            !war_map
        });
    }
    Ok(())
}

/// Makes `window` from the group `group` of the window `parent` (Q-1839): for each of the parent's layouts, the group
/// leaves the parent's layout and becomes the root's one child of a new layout, which the registry gives `window`,
/// anchored after the parent so that it keeps its screen place. Returns whether it did; nothing changes when any of
/// the parent's layouts lacks the group as a direct child of its root.
fn split_group(
    package: &mut Package,
    registry: &mut Table,
    window: &str,
    parent: &str,
    group: &str,
) -> FormatResult<bool> {
    use cs_formats::layout::{self, LayoutNode};

    let Some(layouts) = registry
        .get(parent)
        .and_then(|entry| entry.get("layout"))
        .cloned()
    else {
        return Ok(false);
    };
    let sources: Vec<(Option<String>, String)> = match &layouts {
        Value::String(id) => vec![(None, id.clone())],
        Value::Table(nations) => nations
            .iter()
            .filter_map(|(nation, id)| Some((Some(nation.clone()), id.as_str()?.to_owned())))
            .collect(),
        _ => return Ok(false),
    };
    let position = |node: &LayoutNode| {
        node.children
            .iter()
            .rposition(|child| child.id.eq_ignore_ascii_case(group))
    };
    let mut split = BTreeMap::new();
    for (_, id) in &sources {
        if split.contains_key(id) {
            continue;
        }
        let Some(asset) = package.asset(&id.parse()?) else {
            return Ok(false);
        };
        let mut parent_layout = layout::read(&asset.bytes)?;
        let Some(index) = position(&parent_layout.root) else {
            return Ok(false);
        };
        let mut node = parent_layout.root.children.remove(index);
        // The new root holds the group with every descendant inside it, so nothing it drew is cut off.
        let [left, top, right, bottom] = node.rect;
        let [mut min_x, mut min_y, mut max_x, mut max_y] = [0, 0, right - left, bottom - top];
        for child in &node.children {
            let [l, t, r, b] = child.rect;
            min_x = min_x.min(l);
            min_y = min_y.min(t);
            max_x = max_x.max(r);
            max_y = max_y.max(b);
        }
        node.rect = [-min_x, -min_y, -min_x + right - left, -min_y + bottom - top];
        // Anchored below the parent (LAY-041 `bottom-left`), so the parent's height comes off y. The x is the group's
        // place in the parent and the new root starts at x 0, so with the parent keeping its own x (MAP-126) the
        // window keeps the group's x and takes nothing more.
        let [_, root_top, _, root_bottom] = parent_layout.root.rect;
        let offset = [left + min_x, top + min_y - (root_bottom - root_top)];
        let mut root = parent_layout.root.clone();
        root.rect = [0, 0, max_x - min_x, max_y - min_y];
        root.children = vec![node];
        let new_layout = layout::Layout {
            format: parent_layout.format,
            design_size: parent_layout.design_size,
            root,
        };
        let new_id = format!("{}_{window}.cslayout", id.strip_suffix(".cslayout").unwrap_or(id));
        let (kind, role) = (asset.kind, asset.role);
        package.replace(ValidatedAsset::new(Asset {
            id: id.parse()?,
            kind,
            role,
            bytes: layout::write(&parent_layout)?.into_bytes(),
        })?)?;
        package.add(vec![ValidatedAsset::new(Asset {
            id: new_id.parse()?,
            kind,
            role,
            bytes: layout::write(&new_layout)?.into_bytes(),
        })?])?;
        split.insert(id.clone(), (new_id, offset));
    }
    // The registry's place is one for every nation: the first nation's offset (1, then 2, as MAP-402's pages).
    let Some((_, first)) = sources.first() else {
        return Ok(false);
    };
    let offset = split[first].1;
    let layout_value = match &layouts {
        Value::String(id) => Value::String(split[id].0.clone()),
        _ => Value::Table(
            sources
                .iter()
                .map(|(nation, id)| {
                    (
                        nation.clone().unwrap_or_default(),
                        Value::String(split[id].0.clone()),
                    )
                })
                .collect(),
        ),
    };
    let entry = table_at(registry, &[window]);
    entry.insert("layout".to_owned(), layout_value);
    entry.insert(
        "place".to_owned(),
        Value::Table(Table::from_iter([(
            "anchor".to_owned(),
            Value::Table(Table::from_iter([
                ("edge".to_owned(), Value::from("bottom-left")),
                ("offset".to_owned(), Value::from(offset.map(i64::from).to_vec())),
                ("after".to_owned(), Value::from(parent)),
            ])),
        )])),
    );
    Ok(true)
}

fn warn(report: &mut Report, file: &str, reason: String) {
    report.warnings.insert(Warning {
        file: file.to_owned(),
        class: WarningClass::Absent,
        reason: format!("{reason} (CONV-062)"),
    });
}

/// Turns off every profile entry that opens or needs a window of `absent`, recording each as `<file> <key>: <name>`.
fn turn_off(
    package: &Package,
    files: &mut Files,
    absent: &BTreeSet<String>,
    off: &mut BTreeSet<String>,
) -> FormatResult<()> {
    let gone = |value: &Value| value.as_str().is_some_and(|name| absent.contains(name));
    // Key bindings that open a window, or the minimap and world map (HUD-006).
    if let Some(doc) = files.get(package, "profile/controls/bindings.toml")? {
        retain_rows(doc, &["bind"], |row| {
            let action = row.get("action").and_then(Value::as_str).unwrap_or_default();
            let window = action.strip_prefix("window:").or(match action {
                "hud.minimap" | "wkc.war_map" => Some("minimap"),
                "hud.world_map" => Some("world_map"),
                _ => None,
            });
            match window {
                Some(window) if absent.contains(window) => {
                    off.insert(format!("profile/controls/bindings.toml bind {action}: {window}"));
                    false
                }
                _ => true,
            }
        });
    }
    if let Some(doc) = files.get(package, "profile/controls/controls.toml")? {
        for path in [
            &["controls", "hide_all_blocked_by"][..],
            &["controls", "blocking_windows"],
            &["hotkeys", "blocking_windows"],
            &["screenshot", "blocked_windows"],
        ] {
            retain_list(
                doc,
                path,
                "profile/controls/controls.toml",
                &path.join("."),
                &gone,
                off,
            );
        }
    }
    // GST-030 (Q-2129): with no groups there is no splash; the engine checks the window only when the key names one,
    // so a left-out splash window is not named.
    if let Some(doc) = files.get(package, "profile/front/splash.toml")? {
        let empty = doc
            .get("groups")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty);
        if empty && doc.get("window").is_some_and(gone) {
            let window = doc
                .remove("window")
                .and_then(|value| value.as_str().map(str::to_owned));
            off.insert(format!(
                "profile/front/splash.toml window: {}",
                window.unwrap_or_default()
            ));
        }
    }
    if let Some(doc) = files.get(package, "profile/ui.toml")? {
        retain_rows_by(
            doc,
            &["hide_all", "restore"],
            "window",
            "profile/ui.toml",
            &gone,
            off,
        );
    }
    // The HUD windows the HUD file configures, and the task-bar buttons and commands that open a window (HUD-001,
    // HUD-030, HUD-090); the helper's sub task bar's buttons (HLP-020).
    if let Some(doc) = files.get(package, "profile/hud.toml")?
        && let Some(windows) = doc.get_mut("windows").and_then(Value::as_table_mut)
    {
        windows.retain(|name, _| {
            let kept = !absent.contains(name);
            if !kept {
                off.insert(format!("profile/hud.toml windows.{name}: {name}"));
            }
            kept
        });
    }
    for (file, paths) in [
        (
            "profile/hud.toml",
            &[&["taskbar", "buttons"][..], &["cmd", "list"]][..],
        ),
        ("profile/ui/helper.toml", &[&["hlp", "subbar", "buttons"][..]]),
    ] {
        let Some(doc) = files.get(package, file)? else {
            continue;
        };
        for &path in paths {
            let key = path.join(".");
            retain_rows(doc, path, |row| {
                let opens = matches!(
                    row.get("action").and_then(Value::as_str),
                    Some("window" | "window_open" | "window_keep" | "social")
                );
                match row.get("arg").and_then(Value::as_str) {
                    Some(window) if opens && absent.contains(window) => {
                        off.insert(format!("{file} {key}: {window}"));
                        false
                    }
                    _ => true,
                }
            });
        }
    }
    // NPC menus drawn in a window left out (CONV-062), with the choices and NPC rows that open them.
    let mut menus = BTreeMap::new();
    if let Some(doc) = files.get(package, "tables/npc_menus.toml")? {
        retain_rows(doc, &["row"], |row| {
            let window = row.get("window").and_then(Value::as_str).unwrap_or_default();
            if absent.contains(window) {
                if let Some(id) = row.get("id").and_then(Value::as_integer) {
                    menus.insert(id, window.to_owned());
                }
                off.insert(format!("tables/npc_menus.toml row: {window}"));
                return false;
            }
            true
        });
        if !menus.is_empty() {
            for row in rows_mut(doc, &["row"]) {
                retain_rows(row, &["choices"], |choice| {
                    let opens = choice.get("action").and_then(Value::as_str) == Some("menu");
                    match choice
                        .get("arg")
                        .and_then(Value::as_integer)
                        .and_then(|id| menus.get(&id))
                    {
                        Some(window) if opens => {
                            off.insert(format!("tables/npc_menus.toml row.choices: {window}"));
                            false
                        }
                        _ => true,
                    }
                });
            }
        }
    }
    if !menus.is_empty()
        && let Some(doc) = files.get(package, "tables/npc_combat.toml")?
    {
        for row in rows_mut(doc, &["row"]) {
            if let Some(window) = row
                .get("menu")
                .and_then(Value::as_integer)
                .and_then(|id| menus.get(&id))
            {
                off.insert(format!("tables/npc_combat.toml row.menu: {window}"));
                row.remove("menu");
            }
        }
    }
    // Item services shown in a window left out, with what offers them (IWN-090), each by its window.
    let mut services = BTreeMap::new();
    if let Some(doc) = files.get(package, "tables/item_services.toml")? {
        retain_rows(doc, &["row"], |row| {
            let window = row.get("window").and_then(Value::as_str).unwrap_or_default();
            if absent.contains(window) {
                if let Some(id) = row.get("id").and_then(Value::as_integer) {
                    services.insert(id, window.to_owned());
                }
                off.insert(format!("tables/item_services.toml row: {window}"));
                return false;
            }
            true
        });
    }
    if !services.is_empty() {
        let service =
            |value: Option<&Value>| value.and_then(Value::as_integer).and_then(|id| services.get(&id));
        for (file, path, field) in [
            ("tables/service_recipes.toml", &["row"][..], "service"),
            ("tables/npc_menus.toml", &["row", "choices"], "arg"),
        ] {
            let Some(doc) = files.get(package, file)? else {
                continue;
            };
            let key = path.join(".");
            let mut drop = |row: &Table| {
                let window = service(row.get(field)).filter(|_| {
                    file != "tables/npc_menus.toml"
                        || row.get("action").and_then(Value::as_str) == Some("service")
                });
                if let Some(window) = window {
                    off.insert(format!("{file} {key}: {window}"));
                }
                window.is_none()
            };
            match path {
                [rows] => retain_rows(doc, &[*rows], &mut drop),
                [rows, nested] => {
                    for row in rows_mut(doc, &[*rows]) {
                        retain_rows(row, &[*nested], &mut drop);
                    }
                }
                _ => {}
            }
        }
        if let Some(doc) = files.get(package, "tables/npc_combat.toml")? {
            for row in rows_mut(doc, &["row"]) {
                if let Some(window) = service(row.get("service")) {
                    off.insert(format!("tables/npc_combat.toml row.service: {window}"));
                    row.remove("service");
                }
            }
        }
        if let Some(doc) = files.get(package, "profile/world/item_extras.toml")?
            && let Some(seal) = value_at(doc, &["char_seal"]).and_then(Value::as_table_mut)
            && let Some(window) = service(seal.get("code_service"))
        {
            off.insert(format!(
                "profile/world/item_extras.toml char_seal.code_service: {window}"
            ));
            seal.remove("code_service");
        }
    }
    // The war maps drawn in a window left out (WKC-021).
    if let Some(doc) = files.get(package, "profile/wkc.toml")? {
        retain_rows_by(doc, &["wkc", "war_map"], "window", "profile/wkc.toml", &gone, off);
    }
    if let Some(doc) = files.get(package, "profile/iwn.toml")? {
        for list in ["count_rules", "tints"] {
            for row in rows_mut(doc, &[list]) {
                retain_list(
                    row,
                    &["windows"],
                    "profile/iwn.toml",
                    &format!("{list}.windows"),
                    &gone,
                    off,
                );
            }
        }
    }
    Ok(())
}

/// The profile and table documents read so far, by asset ID, written back by [Files::write].
#[derive(Default)]
struct Files {
    docs: BTreeMap<String, Table>,
}

impl Files {
    fn get(&mut self, package: &Package, id: &str) -> FormatResult<Option<&mut Table>> {
        if !self.docs.contains_key(id) {
            let Some(asset) = package.asset(&id.parse()?) else {
                return Ok(None);
            };
            self.docs.insert(id.to_owned(), toml::from_slice(&asset.bytes)?);
        }
        Ok(self.docs.get_mut(id))
    }

    fn write(self, package: &mut Package) -> FormatResult<()> {
        for (id, doc) in self.docs {
            let asset = package
                .asset(&id.parse()?)
                .ok_or("profile file to rewrite is missing")?;
            let (kind, role) = (asset.kind, asset.role);
            debug_assert!(matches!(kind, AssetKind::Profile | AssetKind::Table));
            package.replace(ValidatedAsset::toml(&id, kind, role, &doc)?)?;
        }
        Ok(())
    }
}

/// A TOML value written as `literal`.
fn parse_value(literal: &str) -> FormatResult<Value> {
    Ok(toml::from_str::<Table>(&format!("value = {literal}"))?
        .remove("value")
        .ok_or("version value")?)
}

/// The table at `path` (empty segments skipped), created where missing.
fn table_at<'a>(doc: &'a mut Table, path: &[&str]) -> &'a mut Table {
    path.iter()
        .filter(|segment| !segment.is_empty())
        .fold(doc, |table, segment| {
            let entry = table
                .entry((*segment).to_owned())
                .or_insert_with(|| Value::Table(Table::new()));
            if !entry.is_table() {
                *entry = Value::Table(Table::new());
            }
            entry.as_table_mut().expect("a table was just put here")
        })
}

/// The value at `path`, if every step is there.
fn value_at<'a>(doc: &'a mut Table, path: &[&str]) -> Option<&'a mut Value> {
    let (last, parents) = path.split_last()?;
    let mut table = doc;
    for segment in parents {
        table = table.get_mut(*segment)?.as_table_mut()?;
    }
    table.get_mut(*last)
}

fn rows_mut<'a>(doc: &'a mut Table, path: &[&str]) -> impl Iterator<Item = &'a mut Table> {
    value_at(doc, path)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table_mut)
}

fn retain_rows(doc: &mut Table, path: &[&str], mut keep: impl FnMut(&Table) -> bool) {
    if let Some(rows) = value_at(doc, path).and_then(Value::as_array_mut) {
        rows.retain(|row| row.as_table().is_none_or(&mut keep));
    }
}

/// Drops the rows at `path` whose `field` names a window left out.
fn retain_rows_by(
    doc: &mut Table,
    path: &[&str],
    field: &str,
    file: &str,
    gone: &impl Fn(&Value) -> bool,
    off: &mut BTreeSet<String>,
) {
    let key = path.join(".");
    retain_rows(doc, path, |row| match row.get(field) {
        Some(value) if gone(value) => {
            off.insert(format!("{file} {key}: {}", value.as_str().unwrap_or_default()));
            false
        }
        _ => true,
    });
}

/// Drops the names of windows left out from the list at `path`.
fn retain_list(
    doc: &mut Table,
    path: &[&str],
    file: &str,
    key: &str,
    gone: &impl Fn(&Value) -> bool,
    off: &mut BTreeSet<String>,
) {
    if let Some(list) = value_at(doc, path).and_then(Value::as_array_mut) {
        list.retain(|value| {
            if gone(value) {
                off.insert(format!("{file} {key}: {}", value.as_str().unwrap_or_default()));
                return false;
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use cs_pack_core::Role;

    use super::*;
    use crate::version::VersionReport;

    const REGISTRY: &str = r#"
[chat.layout]
1 = "ui_us/fixture_chat.cslayout"
[task_bar.layout]
1 = "ui_us/fixture_bar.cslayout"
[inventory]
layout = "ui_us/fixture_bag.cslayout"
[mail]
styles = ["keep_on_hide_all"]
[party_board]
layout = "ui_us/fixture_board.cslayout"
"#;
    const BINDINGS: &str = r#"
[[bind]]
action = "window:inventory"
keys = ["KeyI"]
[[bind]]
action = "window:mail"
keys = ["KeyL"]
"#;
    const HUD: &str = r#"
[[taskbar.buttons]]
control = "btn_04"
action = "window"
arg = "inventory"
[[taskbar.buttons]]
control = "btn_menu"
action = "window"
arg = "mail"
[windows.mail.ids]
fixture_control = "fixture_other"
"#;
    const SERVICES: &str = r#"
[[row]]
id = 1
key = "fixture_kept"
window = "inventory"
[[row]]
id = 2
key = "fixture_dropped"
window = "mail"
"#;
    const MENUS: &str = r#"
[[row]]
id = 1
[[row.choices]]
action = "service"
arg = 1
control = "fixture_one"
[[row.choices]]
action = "service"
arg = 2
control = "fixture_two"
"#;

    fn package() -> Package {
        let mut package = Package::default();
        let asset = |id: &str, kind, text: &str| {
            ValidatedAsset::toml(id, kind, Role::Both, &toml::from_str::<Table>(text).unwrap()).unwrap()
        };
        package
            .add(vec![
                asset(
                    cs_formats::layout::registry::ASSET_ID,
                    AssetKind::Profile,
                    REGISTRY,
                ),
                asset("profile/controls/bindings.toml", AssetKind::Profile, BINDINGS),
                asset("profile/hud.toml", AssetKind::Profile, HUD),
                asset("tables/item_services.toml", AssetKind::Table, SERVICES),
                asset("tables/npc_menus.toml", AssetKind::Table, MENUS),
            ])
            .unwrap();
        package
    }

    fn report_for(client: Option<ClientVersion>) -> Report {
        report(client)
    }

    fn report(client: Option<ClientVersion>) -> Report {
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        report.versions = client.map(|client| VersionReport {
            client,
            client_detected: client.as_str().to_owned(),
            client_detail: None,
            client_says: None,
            server: None,
            server_detected: None,
            columns_absent: BTreeMap::new(),
            columns_derived: BTreeMap::new(),
            hud: None,
            screen_roles_mapped: BTreeMap::new(),
            screen_roles_waiting: BTreeMap::new(),
            screen_roles_off: BTreeMap::new(),
            splash_groups_off: BTreeSet::new(),
            select_scenes_absent: BTreeSet::new(),
            look: None,
            select_rigs_absent: BTreeSet::new(),
            effects_dropped: BTreeSet::new(),
            formats: BTreeMap::new(),
            later: None,
            warnings: Vec::new(),
        });
        report
    }

    fn doc(package: &Package, id: &str) -> Table {
        toml::from_slice(&package.asset(&id.parse().unwrap()).unwrap().bytes).unwrap()
    }

    fn bytes(package: &Package) -> Vec<Vec<u8>> {
        package
            .ids()
            .map(|id| package.asset(id).unwrap().bytes.clone())
            .collect()
    }

    /// CONV-062 (Q-1836): a window the ko1298 client lacks (no layout) is left out of the registry, with the key
    /// binding, task-bar button, item service and NPC menu choice that open or need it, and a window whose feature
    /// is turned off (the party board) is left out too; each is listed in the report and warned.
    #[test]
    fn conv_062_a_window_the_client_lacks_is_left_out_with_its_features() {
        let mut package = package();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        let names: Vec<_> = registry.keys().map(String::as_str).collect();
        assert_eq!(names, ["chat", "inventory", "task_bar"]);
        let bindings = doc(&package, "profile/controls/bindings.toml");
        let actions: Vec<_> = bindings["bind"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["action"].as_str().unwrap())
            .collect();
        assert_eq!(actions, ["window:inventory"]);
        let hud = doc(&package, "profile/hud.toml");
        let buttons = hud["taskbar"]["buttons"].as_array().unwrap();
        let opened: Vec<_> = buttons
            .iter()
            .filter(|row| row["action"].as_str() == Some("window"))
            .map(|row| row["arg"].as_str().unwrap())
            .collect();
        assert_eq!(opened, ["inventory"]);
        assert!(hud["windows"].get("mail").is_none());
        let services = doc(&package, "tables/item_services.toml");
        assert_eq!(services["row"].as_array().unwrap().len(), 1);
        let menus = doc(&package, "tables/npc_menus.toml");
        let choices = menus["row"][0]["choices"].as_array().unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0]["arg"].as_integer(), Some(1));

        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert_eq!(
            hud_report.windows_absent,
            BTreeSet::from(["mail".to_owned(), "party_board".to_owned()])
        );
        assert!(
            hud_report
                .features_off
                .contains("profile/controls/bindings.toml bind window:mail: mail")
        );
        assert!(
            hud_report
                .features_off
                .contains("tables/item_services.toml row: mail")
        );
        assert!(report.warnings.iter().any(|warning| {
            warning.file == cs_formats::layout::registry::ASSET_ID
                && warning.reason.contains("no mail window")
                && warning.reason.ends_with("(CONV-062)")
        }));
    }

    /// CONV-062 (Q-2131): an NPC menu drawn in a window the ko1264 client lacks is left out, with the choice and the NPC
    /// row that open it; in a menu window it has, a choice whose control its layout lacks is left out. Each is listed.
    #[test]
    fn conv_062_npc_menus_follow_the_version_menu_windows() {
        let mut package = package();
        let table = |id: &str, kind, text: &str| {
            ValidatedAsset::toml(id, kind, Role::Both, &toml::from_str::<Table>(text).unwrap()).unwrap()
        };
        let menu = cs_formats::layout::read(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 200, 100]\n\
             [[root.children]]\nid = \"btn_kept\"\nkind = \"button\"\nrect = [0, 0, 50, 20]\n"
                .as_bytes(),
        )
        .unwrap();
        for asset in [
            table(
                cs_formats::layout::registry::ASSET_ID,
                AssetKind::Profile,
                &format!("{REGISTRY}[npc_menu]\nlayout = \"ui_us/fixture_menu.cslayout\"\n"),
            ),
            table(
                "tables/npc_menus.toml",
                AssetKind::Table,
                "[[row]]\nid = 1\nwindow = \"npc_menu\"\n\
                 [[row.choices]]\ncontrol = \"btn_kept\"\naction = \"menu\"\narg = 2\n\
                 [[row.choices]]\ncontrol = \"btn_gone\"\naction = \"mall\"\n\
                 [[row]]\nid = 2\nwindow = \"mail\"\n",
            ),
        ] {
            package.replace(asset).unwrap();
        }
        package
            .add(vec![
                table(
                    "tables/npc_combat.toml",
                    AssetKind::Table,
                    "[[row]]\nid = 10\nmenu = 1\n[[row]]\nid = 11\nmenu = 2\n",
                ),
                ValidatedAsset::new(Asset {
                    id: "ui_us/fixture_menu.cslayout".parse().unwrap(),
                    kind: AssetKind::Layout,
                    role: Role::Client,
                    bytes: cs_formats::layout::write(&menu).unwrap().into_bytes(),
                })
                .unwrap(),
            ])
            .unwrap();
        let mut report = report(Some(ClientVersion::Ko1264));
        apply(&mut package, &mut report).unwrap();

        let menus = doc(&package, "tables/npc_menus.toml");
        let rows = menus["row"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0]["choices"].as_array().unwrap().is_empty());
        let combat = doc(&package, "tables/npc_combat.toml");
        assert_eq!(combat["row"][0]["menu"].as_integer(), Some(1));
        assert!(combat["row"][1].get("menu").is_none());
        let off = &report
            .versions
            .as_ref()
            .unwrap()
            .hud
            .as_ref()
            .unwrap()
            .features_off;
        for line in [
            "tables/npc_menus.toml row: mail",
            "tables/npc_menus.toml row.choices: mail",
            "tables/npc_combat.toml row.menu: mail",
            "tables/npc_menus.toml row.choices: npc_menu/btn_gone",
        ] {
            assert!(off.contains(line), "{line}: {off:?}");
        }
        // The ko1264 shop and storage windows have no weight text (HUD-007 rule 1).
        let own = VersionHud::of(ClientVersion::Ko1264).unwrap().own_controls;
        assert!(own.contains(&("shop", Ids::Items, "text_weight", "")));
        assert!(own.contains(&("storage", Ids::Items, "text_weight", "")));
        assert!(
            VersionHud::of(ClientVersion::Ko1298)
                .unwrap()
                .own_controls
                .is_empty()
        );
    }

    /// CONV-062 (Q-1836): in a window the ko1298 client has, a control with a counterpart is mapped onto it and one
    /// without is turned off, both through the window's `ids` (HUD-008, HUD-007 rule 1), and listed in the report.
    #[test]
    fn conv_062_controls_are_mapped_or_turned_off() {
        let mut package = package();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let hud = doc(&package, "profile/hud.toml");
        let ids = |window: &str| hud["windows"][window]["ids"].as_table().unwrap().clone();
        assert_eq!(ids("chat")["btn_option"].as_str(), Some(""));
        assert_eq!(ids("task_bar")["btn_04"].as_str(), Some("btn_skill"));
        // MAP-797: the 1534 trade button is the 1.298 `btn_control`; the invite button has its own row.
        assert_eq!(ids("task_bar")["btn_03"].as_str(), Some("btn_control"));
        assert_eq!(ids("task_bar")["btn_02"].as_str(), Some(""));
        // A window not in the registry gets no `ids` (this fixture's registry has no help window).
        assert!(hud["windows"].get("help").is_none());

        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(hud_report.controls_off["chat"].contains("btn_option"));
        assert_eq!(hud_report.controls_mapped["task_bar"]["btn_04"], "btn_skill");
        assert_eq!(
            hud_report.windows_mapped,
            BTreeMap::from([("task_bar".to_owned(), 3)])
        );
        assert!(report.warnings.iter().any(|warning| {
            warning.reason.contains("chat window has no control btn_option")
                && warning.reason.ends_with("(CONV-062)")
        }));
    }

    /// CONV-073 (Q-2104, Q-2106): over a base package, the look's version changes only the look's windows. A look
    /// window's controls are mapped or turned off as CONV-062 does; a base window keeps its entry and its bindings
    /// even where the look's client lacks it, and a task-bar button opening a base window stays bound.
    #[test]
    fn conv_073_the_look_changes_only_its_own_windows() {
        let mut package = package();
        let mut report = report(None);
        let ours = BTreeSet::from(["task_bar".to_owned()]);
        let changes = apply_look(&mut package, &mut report, ClientVersion::Ko1298, &ours).unwrap();

        let registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        let names: Vec<_> = registry.keys().map(String::as_str).collect();
        assert_eq!(names, ["chat", "inventory", "mail", "party_board", "task_bar"]);
        let hud = doc(&package, "profile/hud.toml");
        assert_eq!(
            hud["windows"]["task_bar"]["ids"]["btn_04"].as_str(),
            Some("btn_skill")
        );
        assert!(hud["windows"].get("chat").is_none());
        let opened: Vec<_> = hud["taskbar"]["buttons"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["action"].as_str() == Some("window"))
            .filter_map(|row| row["arg"].as_str())
            .collect();
        assert!(opened.contains(&"mail"), "{opened:?}");
        let bindings = doc(&package, "profile/controls/bindings.toml");
        assert_eq!(bindings["bind"].as_array().unwrap().len(), 2);

        assert!(changes.windows_absent.is_empty());
        assert!(changes.features_off.is_empty());
        assert_eq!(changes.controls_mapped["task_bar"]["btn_04"], "btn_skill");
        assert!(!changes.controls_off.contains_key("chat"));
        // Buttons whose target no registry holds (this fixture has no minimap) stay inert; none for the base's mail.
        assert!(
            changes
                .controls_inert
                .values()
                .flat_map(BTreeMap::values)
                .all(|reason| !reason.contains("mail"))
        );
        // The base's version is not changed: the report records the look apart (CONV-075).
        assert!(report.versions.is_none());
    }

    /// CONV-062 (Q-1830): a ko1534 client, or a package converted with no version recorded, is left as it is.
    #[test]
    fn conv_062_a_1534_package_is_unchanged() {
        for client in [None, Some(ClientVersion::Ko1534)] {
            let mut package = package();
            let before = bytes(&package);
            let mut report = report(client);
            apply(&mut package, &mut report).unwrap();
            assert_eq!(bytes(&package), before);
            assert!(report.warnings.is_empty());
        }
    }

    const STATE_BAR: &str = r#"
format = 1
design_size = [1024, 768]
[root]
kind = "window"
rect = [0, 0, 340, 65]
[[root.children]]
id = "fixture_bar"
kind = "static"
rect = [150, 5, 270, 18]
[[root.children]]
id = "Group_MiniMap"
kind = "window"
rect = [22, 45, 258, 287]
[[root.children.children]]
id = "fixture_background"
kind = "static"
rect = [-20, -2, 256, 250]
"#;

    /// The fixture package with a state bar as the HP bar's layout, a minimap with no layout of its own, and the
    /// item file the status page's controls are mapped in.
    fn package_with_state_bar() -> Package {
        let mut package = package();
        let state_bar = cs_formats::layout::read(STATE_BAR.as_bytes()).unwrap();
        let mut registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        registry.extend(
            toml::from_str::<Table>(
                "[hp_bar.layout]\n1 = \"ui_us/fixture_state.cslayout\"\n[minimap]\nsave_position = true\n\
             [status_page.layout]\n1 = \"ui_us/fixture_page.cslayout\"\n",
            )
            .unwrap(),
        );
        package
            .replace(
                ValidatedAsset::toml(
                    cs_formats::layout::registry::ASSET_ID,
                    AssetKind::Profile,
                    Role::Both,
                    &registry,
                )
                .unwrap(),
            )
            .unwrap();
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: "ui_us/fixture_state.cslayout".parse().unwrap(),
                    kind: AssetKind::Layout,
                    role: Role::Client,
                    bytes: cs_formats::layout::write(&state_bar).unwrap().into_bytes(),
                })
                .unwrap(),
                ValidatedAsset::toml("profile/iwn.toml", AssetKind::Profile, Role::Both, &Table::new())
                    .unwrap(),
            ])
            .unwrap();
        package
    }

    fn layout(package: &Package, id: &str) -> cs_formats::layout::Layout {
        cs_formats::layout::read(&package.asset(&id.parse().unwrap()).unwrap().bytes).unwrap()
    }

    /// CONV-062 (Q-1839): a group of another window that serves as a whole window (the 1.298 state bar's minimap)
    /// becomes that window at the same screen place, its parent no longer draws it, and the window is not left out.
    #[test]
    fn conv_062_a_group_serving_as_a_window_becomes_that_window() {
        let mut package = package_with_state_bar();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        let minimap = &registry["minimap"];
        assert_eq!(
            minimap["layout"]["1"].as_str(),
            Some("ui_us/fixture_state_minimap.cslayout")
        );
        assert_eq!(minimap["save_position"].as_bool(), Some(true));
        let anchor = &minimap["place"]["anchor"];
        assert_eq!(anchor["edge"].as_str(), Some("bottom-left"));
        assert_eq!(anchor["after"].as_str(), Some("hp_bar"));
        // The new root's top-left is the group's place less its child's overhang (−20, −2), below the 65-high bar.
        let offset: Vec<_> = anchor["offset"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_integer().unwrap())
            .collect();
        assert_eq!(offset, [2, -22]);

        let state_bar = layout(&package, "ui_us/fixture_state.cslayout");
        let ids: Vec<_> = state_bar
            .root
            .children
            .iter()
            .map(|node| node.id.as_str())
            .collect();
        assert_eq!(ids, ["fixture_bar"]);
        let window = layout(&package, "ui_us/fixture_state_minimap.cslayout");
        assert_eq!(window.root.rect, [0, 0, 276, 252]);
        assert_eq!(window.root.children.len(), 1);
        let group = &window.root.children[0];
        assert_eq!(group.id, "Group_MiniMap");
        assert_eq!(group.rect, [20, 2, 256, 244]);
        assert_eq!(group.children[0].rect, [-20, -2, 256, 250]);

        let hud = doc(&package, "profile/hud.toml");
        assert_eq!(
            hud["windows"]["hp_bar"]["ids"]["group_minimap"].as_str(),
            Some("")
        );
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(!hud_report.windows_absent.contains("minimap"));
        assert_eq!(hud_report.windows_from_groups["minimap"], "hp_bar/Group_MiniMap");
        // A weak mapping is listed with its evidence.
        assert!(hud_report.controls_weak["status_page"]["Title_RealmPoint"].starts_with("position only"));
    }

    /// The state-bar fixture with a command list, so `btn_option` has its target.
    fn package_with_command_list() -> Package {
        let mut package = package_with_state_bar();
        let mut registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        registry.extend(
            toml::from_str::<Table>("[command_list.layout]\n1 = \"ui_us/fixture_list.cslayout\"\n").unwrap(),
        );
        package
            .replace(
                ValidatedAsset::toml(
                    cs_formats::layout::registry::ASSET_ID,
                    AssetKind::Profile,
                    Role::Both,
                    &registry,
                )
                .unwrap(),
            )
            .unwrap();
        package
    }

    fn taskbar_row(package: &Package, control: &str) -> Option<Value> {
        doc(package, "profile/hud.toml")["taskbar"]["buttons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["control"].as_str() == Some(control))
            .cloned()
    }

    /// MAP-797 (Q-2057, HUD-033): the 1.298 command bar under an engine without HUD-118's `input`, NQP-067's
    /// `party_button` and HLP-020's gait and party terms. Rows it accepts are bound as MAP gives them: "Command"
    /// (`btn_option`) toggles the command list, `btn_map` the minimap. A row it does not accept waits: the invite,
    /// disband, walk and run buttons keep their interim rows, and attack and camera stay inert; each is listed and
    /// warned once.
    #[test]
    fn map_797_command_bar_rows_wait_for_an_engine_without_them_q_2057() {
        let mut package = package_with_command_list();
        let mut report = report(Some(ClientVersion::Ko1298));
        let older = |key: &str, value: Value| {
            let text = value.to_string();
            let new = [
                "input",
                "party_button",
                "party_invite_shown",
                "running",
                "walking",
            ];
            if new.iter().any(|term| text.contains(term)) {
                Ok(false)
            } else {
                engine_accepts(key, value)
            }
        };
        apply_with(&mut package, &mut report, hud_role_declared, older).unwrap();

        let row = |control: &str| taskbar_row(&package, control);
        let option = row("btn_option").unwrap();
        assert_eq!(
            (option["action"].as_str(), option["arg"].as_str()),
            (Some("window"), Some("command_list"))
        );
        assert_eq!(row("btn_map").unwrap()["arg"].as_str(), Some("minimap"));
        assert_eq!(row("btn_exit").unwrap()["action"].as_str(), Some("exit"));
        let walk = row("btn_walk").unwrap();
        assert_eq!(walk["action"].as_str(), Some("gait"));
        assert!(walk.get("show_when").is_none());
        let disband = row("btn_disband").unwrap();
        assert_eq!(disband["arg"].as_str(), Some("party_disband"));
        assert_eq!(
            disband["show_when"].as_array().unwrap(),
            &vec![Value::from("party_leader")]
        );
        let invite = row("btn_invite").unwrap();
        assert_eq!(invite["arg"].as_str(), Some("party_invite_quiet"));
        assert!(invite.get("show_when").is_none());
        assert!(row("btn_attack").is_none());
        assert!(row("btn_camera").is_none());

        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert_eq!(
            hud_report.controls_bound["task_bar"]["btn_option"],
            "window command_list"
        );
        assert_eq!(
            hud_report.controls_bound["task_bar"]["btn_disband"],
            "server party_disband when party_leader"
        );
        let waiting = &hud_report.rows_waiting["task_bar"];
        assert_eq!(waiting["btn_walk"], "gait when running");
        assert_eq!(waiting["btn_run"], "gait when walking");
        assert_eq!(
            waiting["btn_disband"],
            "server party_button when party_button_shown"
        );
        assert_eq!(
            waiting["btn_invite"],
            "server party_invite_quiet when party_invite_shown"
        );
        assert_eq!(waiting["btn_attack"], "input auto_attack");
        assert!(!waiting.contains_key("btn_option"));
        assert_eq!(waiting["btn_camera"], "input next_view");
        assert!(!hud_report.controls_bound["task_bar"].contains_key("btn_camera"));
        assert!(
            hud_report
                .controls_inert
                .get("task_bar")
                .is_none_or(BTreeMap::is_empty)
        );
        let warned = |text: &str| {
            report
                .warnings
                .iter()
                .filter(|warning| warning.reason.contains(text))
                .count()
        };
        assert_eq!(
            warned("btn_attack waits for an engine that accepts its row (input auto_attack)"),
            1
        );
        assert_eq!(warned("btn_attack"), 1);

        // Without a command list, "Command" has no target and stays inert.
        let mut package = package_with_state_bar();
        let mut bare = report_for(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut bare).unwrap();
        assert!(taskbar_row(&package, "btn_option").is_none());
        let hud_report = bare.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(hud_report.controls_inert["task_bar"]["btn_option"].contains("command_list window"));
    }

    /// MAP-797 (Q-2057): the pinned engine accepts every 1.298 command-bar row, so none waits.
    #[test]
    fn map_797_the_pinned_engine_accepts_the_command_bar_rows_q_2057() {
        let mut package = package_with_command_list();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(
            hud_report
                .rows_waiting
                .get("task_bar")
                .is_none_or(BTreeMap::is_empty),
            "{:?}",
            hud_report.rows_waiting
        );
        let row = |control: &str| taskbar_row(&package, control).unwrap();
        assert_eq!(row("btn_attack")["action"].as_str(), Some("input"));
        assert_eq!(row("btn_disband")["arg"].as_str(), Some("party_button"));
    }

    /// MAP-797 (Q-2057): under an engine that accepts every row, each 1.298 command-bar button gets MAP's row, and
    /// none waits.
    #[test]
    fn map_797_command_bar_rows_under_an_engine_that_accepts_them_q_2057() {
        let mut package = package_with_command_list();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply_with(&mut package, &mut report, hud_role_declared, |_, _| Ok(true)).unwrap();

        let row = |control: &str| taskbar_row(&package, control).unwrap();
        let terms = |control: &str| row(control)["show_when"].as_array().unwrap().clone();
        assert_eq!(row("btn_disband")["arg"].as_str(), Some("party_button"));
        assert_eq!(terms("btn_disband"), vec![Value::from("party_button_shown")]);
        assert_eq!(terms("btn_invite"), vec![Value::from("party_invite_shown")]);
        assert_eq!(terms("btn_walk"), vec![Value::from("running")]);
        assert_eq!(terms("btn_run"), vec![Value::from("walking")]);
        assert_eq!(row("btn_attack")["action"].as_str(), Some("input"));
        assert_eq!(row("btn_attack")["arg"].as_str(), Some("auto_attack"));
        assert_eq!(row("btn_camera")["arg"].as_str(), Some("next_view"));
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(hud_report.rows_waiting.is_empty());
        assert!(
            !hud_report
                .controls_inert
                .get("task_bar")
                .is_some_and(|inert| inert.contains_key("btn_attack"))
        );
    }

    const STATUS_FIXTURE: &str = r#"
[status]
tabs = [
    { control = "Btn_State", window = "status_page", active = "Btn_State_active" },
    { control = "Btn_Friends", window = "friends", active = "Btn_Friends_active" },
]
lines = [{ control = "Text_ID", text = "ko.status.name" }]
titles = [
    { control = "Title_Strength", tooltip = "ko.text.15800", colour = 0xFF0033FF, when = "class = 101" },
    { control = "Title_Stamina", tooltip = "ko.text.15801", colour = 0xFF0033FF, when = "class = 102" },
    { control = "Title_Dexterity", tooltip = "ko.text.15802", colour = 0xFF0033FF, when = "class = 107" },
    { control = "Title_Intelligence", tooltip = "ko.text.15803", colour = 0xFF0033FF, when = "class = 103" },
    { control = "Title_MagicAttack", tooltip = "ko.text.15804", colour = 0xFF0033FF, when = "class = 109" },
    { control = "Title_RealmPoint", tooltip = "ko.text.15805", colour = 0xFF0033FF, when = "class = 0" },
]
"#;

    /// The state-bar fixture with the character frame, its friends page and the 1534 status rows.
    fn package_with_status() -> Package {
        let mut package = package_with_state_bar();
        let mut registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        registry.extend(
            toml::from_str::<Table>(
                "[status.layout]\n1 = \"ui_us/fixture_frame.cslayout\"\n\
                 [friends.layout]\n1 = \"ui_us/fixture_friends.cslayout\"\n",
            )
            .unwrap(),
        );
        for asset in [
            ValidatedAsset::toml(
                cs_formats::layout::registry::ASSET_ID,
                AssetKind::Profile,
                Role::Both,
                &registry,
            ),
            ValidatedAsset::toml(
                "profile/iwn.toml",
                AssetKind::Profile,
                Role::Both,
                &toml::from_str::<Table>(STATUS_FIXTURE).unwrap(),
            ),
        ] {
            package.replace(asset.unwrap()).unwrap();
        }
        package
    }

    /// MAP-797 and MAP-408 (Q-2056, Q-2057): the 1.298 character frame's tabs are `btn_state` and `btn_friends` with
    /// no pressed-tab control, and `btn_quest` is listed while the package has no quest page. The status page gains
    /// the HP, MP, weight and race lines. The pinned engine accepts `show` rows, so the five labels replace the titles
    /// with the titles' tests; the written lines, tabs and titles load under it. Under an engine that does not accept
    /// them, the recoloured titles stay and the five labels wait.
    #[test]
    fn map_797_408_frame_tabs_status_lines_and_labels_q_2056_q_2057() {
        let mut package = package_with_status();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let iwn = doc(&package, "profile/iwn.toml");
        let tabs: Vec<_> = iwn["status"]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tab| {
                (
                    tab["control"].as_str().unwrap(),
                    tab["window"].as_str().unwrap(),
                    tab.get("active"),
                )
            })
            .collect();
        assert_eq!(
            tabs,
            [
                ("btn_state", "status_page", None),
                ("btn_friends", "friends", None)
            ]
        );
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(hud_report.controls_inert["status"]["btn_quest"].contains("ka_page_quest window"));

        let lines = iwn["status"]["lines"].as_array().unwrap();
        let line = |control: &str| {
            lines
                .iter()
                .find(|line| line["control"].as_str() == Some(control))
                .unwrap()
        };
        assert_eq!(line("Text_ID")["text"].as_str(), Some("ko.status.name"));
        assert_eq!(line("Text_HP")["text"].as_str(), Some("ko.status.hp"));
        assert_eq!(line("Text_Weight")["text"].as_str(), Some("ko.status.weight"));
        let race: Vec<_> = line("Text_Race")["text"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["when"].as_str().unwrap(), row["text"].as_str().unwrap()))
            .collect();
        assert_eq!(race[0], ("race = 1", "ko.text.3605"));
        assert_eq!(race[6], ("race = 13", "ko.text.3604"));
        assert_eq!(race.len(), 7);

        let titles: Vec<_> = iwn["status"]["titles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                assert_eq!(row["show"].as_bool(), Some(true));
                assert!(row.get("colour").is_none() && row.get("tooltip").is_none());
                (row["control"].as_str().unwrap(), row["when"].as_str().unwrap())
            })
            .collect();
        assert_eq!(
            titles,
            [
                ("img_str", "class = 101"),
                ("img_sta", "class = 102"),
                ("img_dex", "class = 107"),
                ("img_int", "class = 103"),
                ("img_map", "class = 109"),
            ]
        );
        assert!(!hud_report.rows_waiting.contains_key("status_page"));
        let profile = crate::profile::load_written(
            &["iwn"],
            &[(
                "profile/iwn.toml".to_owned(),
                package
                    .asset(&"profile/iwn.toml".parse().unwrap())
                    .unwrap()
                    .bytes
                    .clone(),
            )],
        );
        assert!(crate::profile::is_written(&profile, "iwn.status.tabs"));
        assert!(crate::profile::is_written(&profile, "iwn.status.titles"));

        let mut package = package_with_status();
        let mut report = report_for(Some(ClientVersion::Ko1298));
        let older = |key: &str, value: Value| {
            if key == "iwn.status.titles" {
                Ok(false)
            } else {
                engine_accepts(key, value)
            }
        };
        apply_with(&mut package, &mut report, hud_role_declared, older).unwrap();
        let iwn = doc(&package, "profile/iwn.toml");
        assert_eq!(iwn["status"]["titles"].as_array().unwrap().len(), 6);
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert_eq!(hud_report.rows_waiting["status_page"]["img_str"], "show");
    }

    /// CSC-020 (Q-1839): the status window's clan pages stay in a ko1298 package. `clans.tab` is written whole, with
    /// empty active names, so no pressed-tab image is bound; the pinned loader reads it back, and the two 1534
    /// pressed-tab images are listed as turned off. The page controls the 1.298 pages lack are turned off too.
    #[test]
    fn csc_020_the_clan_pages_stay_with_empty_active_images() {
        let mut package = package();
        let mut registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        registry.extend(
            toml::from_str::<Table>(
                "[status.layout]\n1 = \"ui_us/fixture_status.cslayout\"\n\
                 [clan]\nlayout = \"ui_us/fixture_clan.cslayout\"\n\
                 [clan_alt]\nlayout = \"ui_us/fixture_clan_alt.cslayout\"\n",
            )
            .unwrap(),
        );
        package
            .replace(
                ValidatedAsset::toml(
                    cs_formats::layout::registry::ASSET_ID,
                    AssetKind::Profile,
                    Role::Both,
                    &registry,
                )
                .unwrap(),
            )
            .unwrap();
        let social: Table = toml::from_str("[clans]\ntransfer_rows = 3\n").unwrap();
        package
            .add(vec![
                ValidatedAsset::toml("profile/social.toml", AssetKind::Profile, Role::Both, &social).unwrap(),
            ])
            .unwrap();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        assert!(registry.contains_key("clan") && registry.contains_key("clan_alt"));
        let social = doc(&package, "profile/social.toml");
        let tab = social["clans"]["tab"].as_table().unwrap();
        assert_eq!(tab.len(), 4);
        assert_eq!(tab["control"].as_str(), Some("btn_clan"));
        assert_eq!(tab["alt_control"].as_str(), Some("btn_knights"));
        assert_eq!(tab["active"].as_str(), Some(""));
        assert_eq!(tab["alt_active"].as_str(), Some(""));
        assert_eq!(social["clans"]["transfer_rows"].as_integer(), Some(3));
        // The page controls the 1.298 pages lack are turned off through the pages' `ids`.
        for page in ["clan", "clan_alt"] {
            let ids = social["social"]["windows"][page]["ids"].as_table().unwrap();
            for control in ["Text_ClansGrade", "scrollbar_list", "Btn_clan_transfer"] {
                assert_eq!(ids[control].as_str(), Some(""), "{page} {control}");
            }
        }
        let bytes = package
            .asset(&"profile/social.toml".parse().unwrap())
            .unwrap()
            .bytes
            .clone();
        let profile = crate::profile::load_written(&["social"], &[("profile/social.toml".into(), bytes)]);
        assert_eq!(
            cs_profile::engine::ui_bindings::social::tab_ids(&profile),
            [["btn_clan", ""], ["btn_knights", ""]]
        );

        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(!hud_report.windows_absent.contains("clan"));
        assert!(!hud_report.windows_absent.contains("clan_alt"));
        assert_eq!(
            hud_report.controls_off["status"],
            BTreeSet::from(["btn_clan_active".to_owned(), "btn_knights_active".to_owned()])
        );
        assert_eq!(hud_report.controls_off["clan"].len(), 3);
        assert!(hud_report.controls_off["clan_alt"].contains("scrollbar_list"));
        assert!(report.warnings.iter().any(|warning| {
            warning
                .reason
                .contains("status window has no control btn_knights_active")
        }));
    }

    /// CSC-020: without the clan pages there is no `clans.tab` to write, and a package without the social values
    /// gains none.
    #[test]
    fn csc_020_no_clan_pages_no_clan_tab() {
        let mut package = package();
        let social: Table = toml::from_str("[clans]\ntransfer_rows = 3\n").unwrap();
        package
            .add(vec![
                ValidatedAsset::toml("profile/social.toml", AssetKind::Profile, Role::Both, &social).unwrap(),
            ])
            .unwrap();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();
        assert!(doc(&package, "profile/social.toml")["clans"].get("tab").is_none());

        let mut package = package_with_state_bar();
        let mut registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        registry
            .extend(toml::from_str::<Table>("[clan]\nlayout = \"ui_us/fixture_clan.cslayout\"\n").unwrap());
        package
            .replace(
                ValidatedAsset::toml(
                    cs_formats::layout::registry::ASSET_ID,
                    AssetKind::Profile,
                    Role::Both,
                    &registry,
                )
                .unwrap(),
            )
            .unwrap();
        apply(&mut package, &mut report).unwrap();
        assert!(package.asset(&"profile/social.toml".parse().unwrap()).is_none());
    }

    /// CONV-062 (Q-1840): a setting that names a control its window lacks is turned off and listed even though
    /// `check-content` does not ask for it: a hit control is emptied in its place, a list loses the name, a drag
    /// handle, a follow rule (KOP-086, Q-1886) and a war map that need the control are dropped, and the war map key
    /// goes with the last war map.
    /// Q-2142, CONV-071A (Q-2143, Q-2144): 1.097 takes 1.298's rules and window columns with its own differences,
    /// its NPC menu choosing by its text row and its class change taking the first specialisation's pair.
    #[test]
    fn conv_071a_1097_takes_the_older_hud_rules_with_its_own_q_2142_q_2143_q_2144() {
        let hud = VersionHud::of(ClientVersion::Ko1097).unwrap();
        for entry in [
            ("class_change", Ids::ClassWindow, "accept", "Btn_Class0"),
            ("class_change", Ids::ClassWindow, "info", "Text_info0"),
            ("npc_dialogue_menu", Ids::Party, "txt_title", ""),
            ("npc_dialogue_menu", Ids::Party, "img_bottom", ""),
            ("clan", Ids::Social, "List_clan_ChrID", "List_clan_Member"),
            ("party", Ids::Party, "progress_hp_7_drop", ""),
        ] {
            assert!(hud.own_controls.contains(&entry), "{entry:?}");
        }
        assert!(hud.stat_labels.is_empty());
        let rows = hud
            .values
            .iter()
            .find(|(key, _)| *key == "nqp.windows.npc_dialogue_menu.rows")
            .unwrap()
            .1;
        let rows = parse_value(rows).unwrap();
        assert_eq!(rows["button"].as_str(), Some("Text_Menu"));
        assert_eq!(rows["pitch_from"].as_str(), Some("Text_Menu"));
        assert_eq!(rows["grow"].as_array().unwrap().len(), 3);
        assert_eq!(rows["follow"][2].as_str(), Some("img_rBottom"));
        assert_eq!(
            crate::version::window_column(ClientVersion::Ko1097, "task_bar"),
            Some(3)
        );
        assert!(
            crate::version::start_hidden(ClientVersion::Ko1097)
                .iter()
                .any(|(file, ids)| *file == "co_changeclass.uif" && ids.contains(&"Btn_Class1"))
        );
        // Each of 1.264's and 1.298's tables is unchanged by 1.097's.
        assert!(
            VersionHud::of(ClientVersion::Ko1298)
                .unwrap()
                .own_controls
                .is_empty()
        );
        assert_eq!(
            VersionHud::of(ClientVersion::Ko1264).unwrap().stat_labels,
            KO1298_STAT_LABELS
        );
    }

    /// KOP-086 (Q-2282): an older client's chat keeps its stretch list and its follow rules' left edges; the 1534
    /// rules that widen the chat with its window are not carried over.
    #[test]
    fn kop_086_q_2282_an_older_chat_does_not_widen() {
        let mut package = package_with_state_bar();
        let chat = cs_formats::layout::read(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 500, 140]\n\
             [[root.children]]\nid = \"text0\"\nkind = \"static\"\nrect = [0, 0, 500, 100]\n\
             [[root.children]]\nid = \"img_background\"\nkind = \"image\"\nrect = [0, 0, 500, 120]\n\
             [[root.children]]\nid = \"img_sizechange\"\nkind = \"image\"\nrect = [490, 0, 500, 10]\n\
             [[root.children]]\nid = \"edit0\"\nkind = \"image\"\nrect = [0, 120, 500, 140]\n"
                .as_bytes(),
        )
        .unwrap();
        let hud = toml::from_str::<Table>(
            "[chat]\nstretch = []\n\
             [[chat.follow]]\ncontrol = \"text0\"\nto = \"img_sizechange\"\nedge = \"bottom\"\nright = true\n\
             [[chat.follow]]\ncontrol = \"edit0\"\nto = \"img_sizechange\"\nedge = \"none\"\nright = true\n",
        )
        .unwrap();
        package
            .replace(ValidatedAsset::toml("profile/hud.toml", AssetKind::Profile, Role::Both, &hud).unwrap())
            .unwrap();
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: "ui_us/fixture_chat.cslayout".parse().unwrap(),
                    kind: AssetKind::Layout,
                    role: Role::Client,
                    bytes: cs_formats::layout::write(&chat).unwrap().into_bytes(),
                })
                .unwrap(),
            ])
            .unwrap();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let hud = doc(&package, "profile/hud.toml");
        let stretch: Vec<_> = hud["chat"]["stretch"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(stretch, ["text0", "img_background"]);
        let follow = hud["chat"]["follow"].as_array().unwrap();
        assert_eq!(follow.len(), 1);
        assert_eq!(follow[0]["control"].as_str(), Some("text0"));
        assert!(follow[0].get("right").is_none());
    }

    #[test]
    fn conv_062_settings_naming_missing_controls_are_off() {
        let mut package = package_with_state_bar();
        let chat = cs_formats::layout::read(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 500, 140]\n\
             [[root.children]]\nid = \"btn_normal\"\nkind = \"button\"\nrect = [0, 120, 50, 140]\n\
             [[root.children]]\nid = \"text0\"\nkind = \"static\"\nrect = [0, 0, 500, 100]\n"
                .as_bytes(),
        )
        .unwrap();
        let hud = toml::from_str::<Table>(
            "[chat]\nhit = [\"base_chat\", \"text0\"]\nstretch = [\"text0\", \"img_background\"]\n\
             [[chat.views]]\nhide = [\"img_scroll1\"]\n\
             [[chat.drag_handles]]\ncontrol = \"btn_normal\"\n[[chat.drag_handles]]\ncontrol = \"btn_option\"\n\
             [[chat.follow]]\ncontrol = \"text0\"\nto = \"btn_normal\"\nedge = \"bottom\"\n\
             [[chat.follow]]\ncontrol = \"img_scroll2\"\nto = \"btn_normal\"\nedge = \"top\"\n\
             [[chat.follow]]\ncontrol = \"text0\"\nto = \"img_sizechange\"\nedge = \"top\"\n\
             [[chat.channels]]\nname = \"normal\"\nbutton = \"btn_normal\"\n\
             [[chat.channels]]\nname = \"alliance\"\nbutton = \"btn_union\"\nfilter_toggle = \"btn_check_union\"\n",
        )
        .unwrap();
        let wkc = toml::from_str::<Table>(
            "[[wkc.war_map]]\nwindow = \"minimap\"\ntoggle = \"Btn_WarMap\"\nzones = [640]\n",
        )
        .unwrap();
        let bindings = toml::from_str::<Table>(
            "[[bind]]\naction = \"wkc.war_map\"\nkeys = [\"Comma\"]\n[[bind]]\naction = \"hud.minimap\"\nkeys = [\"KeyN\"]\n",
        )
        .unwrap();
        package
            .replace(ValidatedAsset::toml("profile/hud.toml", AssetKind::Profile, Role::Both, &hud).unwrap())
            .unwrap();
        package
            .replace(
                ValidatedAsset::toml(
                    "profile/controls/bindings.toml",
                    AssetKind::Profile,
                    Role::Both,
                    &bindings,
                )
                .unwrap(),
            )
            .unwrap();
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: "ui_us/fixture_chat.cslayout".parse().unwrap(),
                    kind: AssetKind::Layout,
                    role: Role::Client,
                    bytes: cs_formats::layout::write(&chat).unwrap().into_bytes(),
                })
                .unwrap(),
                ValidatedAsset::toml("profile/wkc.toml", AssetKind::Profile, Role::Both, &wkc).unwrap(),
            ])
            .unwrap();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let hud = doc(&package, "profile/hud.toml");
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(strings(&hud["chat"]["hit"]), ["", "text0"]);
        assert_eq!(strings(&hud["chat"]["stretch"]), ["text0"]);
        assert!(strings(&hud["chat"]["views"][0]["hide"]).is_empty());
        let handles = hud["chat"]["drag_handles"].as_array().unwrap();
        assert_eq!(handles.len(), 1);
        assert_eq!(handles[0]["control"].as_str(), Some("btn_normal"));
        let follow = hud["chat"]["follow"].as_array().unwrap();
        assert_eq!(follow.len(), 1);
        assert_eq!(
            (follow[0]["control"].as_str(), follow[0]["to"].as_str()),
            (Some("text0"), Some("btn_normal"))
        );
        // A channel whose button the chat window lacks goes (1.097's alliance channel).
        let channels = hud["chat"]["channels"].as_array().unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0]["name"].as_str(), Some("normal"));
        let wkc = doc(&package, "profile/wkc.toml");
        assert!(wkc["wkc"]["war_map"].as_array().unwrap().is_empty());
        let bindings = doc(&package, "profile/controls/bindings.toml");
        let actions: Vec<_> = bindings["bind"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["action"].as_str().unwrap())
            .collect();
        assert_eq!(actions, ["hud.minimap"]);

        let off = &report
            .versions
            .as_ref()
            .unwrap()
            .hud
            .as_ref()
            .unwrap()
            .settings_off;
        for entry in [
            "profile/hud.toml chat.hit: chat/base_chat",
            "profile/hud.toml chat.stretch: chat/img_background",
            "profile/hud.toml chat.views.hide: chat/img_scroll1",
            "profile/hud.toml chat.drag_handles: chat/btn_option",
            "profile/hud.toml chat.follow: chat/img_scroll2",
            "profile/hud.toml chat.follow: chat/img_sizechange",
            "profile/hud.toml chat.channels alliance: chat/btn_union",
            "profile/wkc.toml wkc.war_map: minimap/Btn_WarMap",
            "profile/controls/bindings.toml bind wkc.war_map: minimap/war map",
        ] {
            assert!(off.contains(entry), "{entry}");
        }
    }

    /// The fixture package whose HP bar is a 1.298-shaped status bar holding the experience controls of HUD-032
    /// (Q-1961): the bar, its percent text and the tenth bar.
    fn package_with_exp_bar() -> Package {
        let mut package = package_with_state_bar();
        let mut bar = layout(&package, "ui_us/fixture_state.cslayout");
        let extra = cs_formats::layout::read(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 340, 65]\n\
             [[root.children]]\nid = \"Progress_ExpP\"\nkind = \"progress\"\nrect = [10, 30, 200, 36]\n\
             [[root.children]]\nid = \"Text_ExpP\"\nkind = \"text\"\nrect = [10, 37, 200, 50]\n\
             font = { role = \"ui\", size = 8.0 }\n\
             [[root.children]]\nid = \"Progress_ExpC\"\nkind = \"progress\"\nrect = [10, 52, 200, 56]\n"
                .as_bytes(),
        )
        .unwrap();
        bar.root.children.extend(extra.root.children);
        package
            .replace(
                ValidatedAsset::new(Asset {
                    id: "ui_us/fixture_state.cslayout".parse().unwrap(),
                    kind: AssetKind::Layout,
                    role: Role::Client,
                    bytes: cs_formats::layout::write(&bar).unwrap().into_bytes(),
                })
                .unwrap(),
            )
            .unwrap();
        package
    }

    /// The HUD-032 roles of the 1.298 status bar and the controls they are mapped onto (Q-1961).
    const EXP_ROLES: [(&str, &str); 3] = [
        ("progress_exp", "Progress_ExpP"),
        ("str_exp", "Text_ExpP"),
        ("progress_exp_tenth", "Progress_ExpC"),
    ];

    /// CONV-062 (HUD-032, Q-1961): the 1.298 status bar's experience controls are mapped onto the HP bar's roles
    /// `progress_exp`, `str_exp` and `progress_exp_tenth` when the engine binds those roles in `hp_bar`, and listed in
    /// `controls_mapped`; when it does not, nothing is written and each is listed as waiting with its control. A 1534
    /// client gets neither. The pinned engine's answer comes from its own binding list: it binds `Progress_HP` in
    /// `hp_bar` and `progress_exp` in `task_bar`, and no made-up role.
    #[test]
    fn hud_032_the_1298_exp_roles_wait_for_an_engine_that_binds_them_q_1961() {
        assert!(hud_role_declared("hp_bar", "Progress_HP").unwrap());
        assert!(hud_role_declared("task_bar", "progress_exp").unwrap());
        assert!(!hud_role_declared("hp_bar", "fixture_role").unwrap());

        for declared in [true, false] {
            let mut package = package_with_exp_bar();
            let mut report = report(Some(ClientVersion::Ko1298));
            apply_with(
                &mut package,
                &mut report,
                |window, control| {
                    assert_eq!(window, "hp_bar");
                    assert!(EXP_ROLES.iter().any(|(role, _)| *role == control), "{control}");
                    Ok(declared)
                },
                engine_accepts,
            )
            .unwrap();
            let hud = doc(&package, "profile/hud.toml");
            let ids = hud["windows"]["hp_bar"]["ids"].as_table().unwrap();
            let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
            for (role, control) in EXP_ROLES {
                if declared {
                    assert_eq!(ids[role].as_str(), Some(control), "{role}");
                    assert_eq!(hud_report.controls_mapped["hp_bar"][role], control);
                } else {
                    assert!(ids.get(role).is_none(), "{role}");
                    assert!(
                        hud_report
                            .controls_mapped
                            .get("hp_bar")
                            .is_none_or(|mapped| !mapped.contains_key(role))
                    );
                    assert_eq!(hud_report.controls_waiting["hp_bar"][role], control);
                }
            }
            if declared {
                assert!(hud_report.controls_waiting.is_empty());
            }
            // The task bar's own experience roles stay turned off: the 1.298 command bar has none.
            assert_eq!(
                hud["windows"]["task_bar"]["ids"]["progress_exp"].as_str(),
                Some("")
            );
        }

        let mut package = package_with_exp_bar();
        let before = bytes(&package);
        let mut report = report(Some(ClientVersion::Ko1534));
        apply_with(&mut package, &mut report, |_, _| Ok(true), |_, _| Ok(true)).unwrap();
        assert_eq!(bytes(&package), before);
    }

    /// CONV-062 (Q-1963): the 1.298 inventory's `ids` leave `string_Destroy` unmapped, and the pinned item-window
    /// bindings, read through the written file, resolve it in both nations' converted inventories: nation 1's once the
    /// converter has named its unnamed question text, nation 2's as its layout names it. The 1534 package is unchanged.
    #[test]
    fn conv_062_string_destroy_resolves_in_both_1298_inventories_q_1963() {
        use crate::layout::tests::destroy_panel;

        let mut package = package_with_state_bar();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();
        let iwn = doc(&package, "profile/iwn.toml");
        let ids = iwn["windows"]["inventory"]["ids"].as_table().unwrap();
        assert!(!ids.contains_key("string_Destroy"));
        assert_eq!(ids["img_Destroy_middle"].as_str(), Some("img_Destroy"));
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(!hud_report.controls_off["inventory"].contains("string_Destroy"));

        let written = package
            .asset(&"profile/iwn.toml".parse().unwrap())
            .unwrap()
            .bytes
            .clone();
        let profile = crate::profile::load_written(&["iwn"], &[("profile/iwn.toml".into(), written)]);
        let buttons = ["btn_Destroy_ok", "btn_Destroy_cancel"];
        let mut nation_1 = destroy_panel(&[""], &buttons);
        let notes = crate::layout::name_unnamed_texts(
            "ui_us/ka_inventory_us.uif",
            ClientVersion::Ko1298,
            &mut nation_1,
        );
        assert_eq!(notes.len(), 1);
        let nation_2 = destroy_panel(&["string_Destroy"], &buttons);
        for (nation, root) in [(1, &nation_1), (2, &nation_2)] {
            let expanded = cs_profile::engine::ui_bindings::expand(
                &profile,
                "inventory",
                nation,
                root,
                &BTreeMap::new(),
            );
            let binding = expanded
                .bindings
                .iter()
                .find(|binding| binding.path.rsplit('/').next() == Some("string_Destroy"))
                .unwrap_or_else(|| panic!("nation {nation}: string_Destroy is not bound"));
            let path = binding
                .node
                .as_ref()
                .unwrap_or_else(|| panic!("nation {nation}: string_Destroy does not resolve"));
            let node = path.iter().fold(root, |node, &index| &node.children[index]);
            assert_eq!(node.id, "string_Destroy", "nation {nation}");
            assert!(matches!(node.kind, cs_formats::layout::NodeKind::Text(_)));
        }

        let mut package = package_with_state_bar();
        let before = bytes(&package);
        let mut report = super::tests::report(Some(ClientVersion::Ko1534));
        apply(&mut package, &mut report).unwrap();
        assert_eq!(bytes(&package), before);
    }

    /// CONV-062 (HUD-032, Q-1961): the 1.298 status bar's experience controls are written into the HP bar's `ids`, and
    /// the pinned engine's binding list for `hp_bar`, read through the written file and the converted layout, binds
    /// `progress_exp`, `str_exp` and `progress_exp_tenth` to `Progress_ExpP`, `Text_ExpP` and `Progress_ExpC`, as engine
    /// 0.1.12 binds them in `hp_bar`.
    #[test]
    fn hud_032_the_1298_exp_roles_read_back_q_1961() {
        let mut package = package_with_exp_bar();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(
            hud_report.controls_waiting.is_empty(),
            "{:?}",
            hud_report.controls_waiting
        );
        let bytes = package
            .asset(&"profile/hud.toml".parse().unwrap())
            .unwrap()
            .bytes
            .clone();
        let profile = crate::profile::load_written(&["hud"], &[("profile/hud.toml".into(), bytes)]);
        let root = layout(&package, "ui_us/fixture_state.cslayout").root;
        let expanded =
            cs_profile::engine::ui_bindings::expand(&profile, "hp_bar", 1, &root, &BTreeMap::new());
        for (role, control) in EXP_ROLES {
            let binding = expanded
                .bindings
                .iter()
                .find(|binding| binding.path.eq_ignore_ascii_case(role))
                .unwrap_or_else(|| panic!("{role} is not bound"));
            let path = binding
                .node
                .as_ref()
                .unwrap_or_else(|| panic!("{role} does not resolve"));
            let node = path.iter().fold(&root, |node, &index| &node.children[index]);
            assert_eq!(node.id, control, "{role}");
        }
    }

    /// A ko1298 package with the two NPC dialogue windows registered and the NPC profile file written.
    fn package_with_dialogue() -> Package {
        let mut package = package_with_state_bar();
        let mut registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        registry.extend(
            toml::from_str::<Table>(
                "[npc_dialogue_menu.layout]\n1 = \"ui_us/fixture_state.cslayout\"\n\
                 [npc_dialogue.layout]\n1 = \"ui_us/fixture_state.cslayout\"\n",
            )
            .unwrap(),
        );
        let quests_party: Table = toml::from_str("[nqp.dialogue]\nline_gap = 5\nfit = true\n").unwrap();
        package
            .replace(
                ValidatedAsset::toml(
                    cs_formats::layout::registry::ASSET_ID,
                    AssetKind::Profile,
                    Role::Both,
                    &registry,
                )
                .unwrap(),
            )
            .unwrap();
        package
            .add(vec![
                ValidatedAsset::toml(VALUES_FILE, AssetKind::Profile, Role::Client, &quests_party).unwrap(),
            ])
            .unwrap();
        package
    }

    /// CONV-071 (Q-2070): under an engine without NQP-023, NQP-028 and NQP-029 (before Q-2070), only `line_gap` (3)
    /// is written; the template rows, pager, wrap margin and text colours wait, and so do the two windows, left out
    /// with no ID maps, each listed and warned.
    #[test]
    fn conv_071_the_1298_dialogue_windows_wait_for_an_engine_without_them_q_2070() {
        let mut package = package_with_dialogue();
        let mut report = report(Some(ClientVersion::Ko1298));
        let older = |key: &str, value: Value| {
            let new = [".rows", ".pager", ".wrap_margin", ".text_colour"];
            if new.iter().any(|suffix| key.ends_with(suffix)) {
                Ok(false)
            } else {
                engine_accepts(key, value)
            }
        };
        apply_with(&mut package, &mut report, hud_role_declared, older).unwrap();

        let nqp = doc(&package, VALUES_FILE)["nqp"].clone();
        assert_eq!(nqp["dialogue"]["line_gap"].as_integer(), Some(3));
        assert_eq!(nqp["dialogue"]["fit"].as_bool(), Some(true));
        // The windows need NQP-028's rows and NQP-029's pager, so they stay left out, with no ID maps or values.
        assert!(nqp.get("windows").is_none(), "{nqp:?}");
        let registry = doc(&package, cs_formats::layout::registry::ASSET_ID);
        assert!(!registry.contains_key("npc_dialogue_menu") && !registry.contains_key("npc_dialogue"));
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert_eq!(
            hud_report.windows_waiting,
            BTreeMap::from([
                (
                    "npc_dialogue".to_owned(),
                    "nqp.windows.npc_dialogue.pager".to_owned()
                ),
                (
                    "npc_dialogue_menu".to_owned(),
                    "nqp.windows.npc_dialogue_menu.rows".to_owned()
                ),
            ])
        );
        assert!(hud_report.windows_absent.contains("npc_dialogue"));
        assert!(
            hud_report.windows_mapped.is_empty() || !hud_report.windows_mapped.contains_key("npc_dialogue")
        );
        assert_eq!(
            hud_report.values_written.keys().collect::<Vec<_>>(),
            ["nqp.dialogue.line_gap"]
        );
        assert_eq!(hud_report.values_waiting.len(), KO1298_VALUES.len() - 1);
        assert!(report.warnings.iter().any(|warning| warning.reason.contains(
            "the ko1298 npc_dialogue_menu window waits for an engine that accepts nqp.windows.npc_dialogue_menu.rows"
        )));
    }

    /// CONV-071 (Q-2070, Q-2072): the pinned engine takes the rows and pager, so the 1.298 NPC dialogue windows are
    /// drawn from columns 50 and 51 with their ID maps, and every value is written.
    #[test]
    fn conv_071_the_1298_dialogue_windows_and_id_maps_q_2070() {
        let mut package = package_with_dialogue();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply(&mut package, &mut report).unwrap();

        let nqp = doc(&package, VALUES_FILE)["nqp"].clone();
        let ids = |window: &str| nqp["windows"][window]["ids"].as_table().unwrap().clone();
        assert_eq!(
            ids("npc_dialogue_menu")["txt_title"].as_str(),
            Some("Text_Npcname")
        );
        assert_eq!(ids("npc_dialogue_menu")["txt_talk"].as_str(), Some("Text_Title"));
        assert_eq!(
            ids("npc_dialogue_menu")["img_bottom"].as_str(),
            Some("img_Bottom")
        );
        assert_eq!(ids("npc_dialogue_menu")["img_npc"].as_str(), Some(""));
        assert_eq!(ids("npc_dialogue")["txt_talk"].as_str(), Some("Text_Talk"));
        assert_eq!(ids("npc_dialogue")["scroll_bar"].as_str(), Some("scroll"));
        for off in ["txt_title", "img_npc", "img_bottom", "group_0", "group_1"] {
            assert_eq!(ids("npc_dialogue")[off].as_str(), Some(""), "{off}");
        }
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(hud_report.windows_waiting.is_empty());
        assert!(
            hud_report.values_waiting.is_empty(),
            "{:?}",
            hud_report.values_waiting
        );
        assert_eq!(hud_report.values_written.len(), KO1298_VALUES.len());
        assert_eq!(hud_report.windows_mapped["npc_dialogue_menu"], 50);
        assert_eq!(hud_report.windows_mapped["npc_dialogue"], 51);
        assert!(!hud_report.windows_absent.contains("npc_dialogue"));
    }

    /// CONV-071 (Q-2070): under an engine that takes NQP-023, NQP-028 and NQP-029, every value is written as the
    /// spec gives it and none waits.
    #[test]
    fn conv_071_the_1298_dialogue_values_under_an_engine_that_takes_them_q_2070() {
        let mut package = package_with_dialogue();
        let mut report = report(Some(ClientVersion::Ko1298));
        apply_with(&mut package, &mut report, hud_role_declared, |_, _| Ok(true)).unwrap();

        let nqp = doc(&package, VALUES_FILE)["nqp"].clone();
        let expected: Table = toml::from_str(
            "[menu]\nwrap_margin = 14\ntext_colour = 0xffffffff\n\
             [menu.rows]\ntemplates = ['img_button_menu', 'btn_menu', 'Text_Menu']\nbutton = 'btn_menu'\n\
             label = 'Text_Menu'\npitch_from = 'img_menu'\ngrow = ['img_menu']\nfollow = ['img_Bottom']\nmax = 10\n\
             [talk]\ntext_colour = 0xffffffff\n\
             [talk.pager]\nprevious = 'btn_Pre'\nnext = 'btn_Next'\nsingle = ['btn_Ok_center']\n\
             first = ['', 'btn_UpperEvent']\nmiddle = ['', 'btn_UpperEvent']\n\
             last = ['btn_Ok_right', 'btn_UpperEvent']\nenter = ['btn_Ok_right', 'btn_Ok_center']\n",
        )
        .unwrap();
        let without_ids = |window: &str| {
            let mut table = nqp["windows"][window].as_table().unwrap().clone();
            table.remove("ids");
            Value::Table(table)
        };
        assert_eq!(without_ids("npc_dialogue_menu"), expected["menu"]);
        assert_eq!(without_ids("npc_dialogue"), expected["talk"]);
        assert_eq!(nqp["dialogue"]["line_gap"].as_integer(), Some(3));
        let hud_report = report.versions.as_ref().unwrap().hud.as_ref().unwrap();
        assert!(hud_report.values_waiting.is_empty());
        assert_eq!(hud_report.values_written.len(), KO1298_VALUES.len());
    }

    /// Q-2070: `engine_accepts` places an `nqp` key (group `quests_party_ui`) as the package writes it and checks a
    /// key inside `nqp.windows` by that entry, so the pinned engine's keys are accepted, a wrong type is not, and a
    /// key it lacks is not; every 1.298 dialogue value is accepted.
    #[test]
    fn engine_accepts_nqp_keys_where_the_package_writes_them_q_2070() {
        assert!(engine_accepts("nqp.dialogue.line_gap", 3.into()).unwrap());
        assert!(!engine_accepts("nqp.dialogue.line_gap", "wide".into()).unwrap());
        assert!(engine_accepts("iwn.status.titles", Value::Array(Vec::new())).unwrap());
        // Keys inside `nqp.windows` (Q-2070): known ones of the right type are accepted, others are not.
        assert!(engine_accepts("nqp.windows.npc_dialogue.wrap_margin", 14.into()).unwrap());
        assert!(!engine_accepts("nqp.windows.npc_dialogue.wrap_margin", "wide".into()).unwrap());
        assert!(!engine_accepts("nqp.windows.npc_dialogue.no_such_key", 14.into()).unwrap());
        for (key, literal) in KO1298_VALUES {
            assert!(
                engine_accepts(key, parse_value(literal).unwrap()).unwrap(),
                "{key}"
            );
        }
    }

    /// CONV-071: a ko1534 package keeps its dialogue values.
    #[test]
    fn conv_071_a_1534_package_keeps_its_dialogue_values() {
        let mut package = package_with_dialogue();
        let before = bytes(&package);
        let mut report = report(Some(ClientVersion::Ko1534));
        apply_with(&mut package, &mut report, hud_role_declared, |_, _| Ok(true)).unwrap();
        assert_eq!(bytes(&package), before);
    }
}
