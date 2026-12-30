# 2613's in-game windows against 1534's bindings

A report, made from the layouts alone: for each in-game window the 1534 profile binds, how far 2613's own window
of the same `UIs` column (51g §2.4.1) already fits what the engine looks up. It was made before 0.2.0, when 2613's
in-game windows were all the 1534 look's (CONV-072, Q-2300); what a package draws now is in the next section.

## What a 2613 package draws (0.2.0)

Since 0.2.0 a 2613 package draws 2613's own layout for each window MAP-198E and MAP-198F let it (Q-2400 to Q-2448); the
others keep the 1534 look's. Each converted package's report says, window by window, which layout it draws and why
(`later_windows`). In the 2613 trial at engine 1ff91199, 158 of the registry's 203 windows draw 2613's layout. Three of
them the 1534 look has no window for: the clan window (`clan_window`, CSC-025, Q-2425) and the alliance window
(`alliance_window`, CSC-052, Q-2447), which the step adds at `status`'s place with columns 273 and 274 and draws only
with `status`, and the ranking board (`ranking_board`, CSC-090A, Q-2432), added centred with column 337, which the task
bar's rank button opens. The clan window's optional grade pictures (`image_grade00` to `04`) are not in 2613's layout;
check-content names each once. Four take a newer column of 2613's window table than their own: `confirm_box` (100,
Q-2433), `skills` (267, with one set of tabs and labels for both nations, Q-2434, Q-2444) and the world map's 1280 and
1600 widths, which take the 1024 file (147) as one centred window (Q-2445), and `item_info`, which takes the
sectioned tooltip (335) where the engine draws one, its rows in header controls and sections (MAP-410A, Q-2596,
Q-2598); 2613 no longer opens the file of its own column, though it still fits below. `mall` takes a second copy of the shop's
file (13) as a points shop, its purchase tab without the basket (Q-2458); 2613's own store is a web page. `stall_buy`
takes a second copy of `stall_setup`'s file (column 66 in the table below) in the buyer's form, without the total's
row and with one button (Q-2595): 2613 opens that one window for setting up a stall and for buying from one, and no
longer opens the file of the buyer's own column, though it still fits below. The front
windows are not among the 203: of them, besides login and the nation and select screens, the message box and the nation
confirmation box draw 2613's files (Q-2468). The 45 others keep the look's, listed here once:

- **No 2613 column (35):** `settings`, which nothing in 2613 fits (its options are the helper's page, with a fifth
  page for looting, Q-2459), and 34 windows the registry names after their 1534 files, which
  2613's window table has no column for.
- **Nothing bound (5):** `character_create_legacy`, `character_select_legacy`, `check_button`, `loading_moon` and
  `tooltip`: the engine binds no controls in them, so neither layout serves better.
- **Shown by an added window instead (4):** `clan` and `clan_alt` (the clan window) and `alliance_leader` and
  `alliance_member` (the alliance window), which keep the look's and are not opened while it is drawn (MAP-198F,
  Q-2425, Q-2447).
- **Waiting for an engine rule (1):** `report_check`, the selected report's votes (WKC-081A, Q-2421).

Some windows that draw 2613's layout leave controls out until the engine has their rule: the NPC's name heading
(NQP-020A), the cloak palette's colour entries (WKC-108A), the friends count (CSC-110A), the item services'
animation (IWN-089A). The shop draws its buy and its sell tab, each with the basket and its counts (IWN-063A,
Q-2413). 2613's clan window is a window of its own (CSC-025, Q-2425), drawn in the
stead of `clan` and `clan_alt`. The war board (`vote_board`, Q-2427) draws its three rows of war heroes and battle
kings, rows 3 to 8 left out with "".

## How it was made

- **The bindings** are the engine's own binding list, the one TST-041's HUD check and the client use (`ui_bindings`
  of the pinned engine), with the 1534 profile and tables of a 2613 trial package. A window that depends on the
  playing class is expanded for every class, and a path found in any class counts as found. Bindings are counted
  by path and kind: a slot's ID names both its item cell (an area) and its count (a text). Every required binding
  of every window resolves in the 1534 layouts, as check-content finds.
- **The 2613 layout** of a window is the one 2613's window table names in that window's column, with the table read
  in 2613's layout (MAP-198D's reading: 1534's columns in place). Column numbers below are MAP-198's (51g's less one).
  Where the two nations' rows name different files, each nation has its own row.
- **Bound** counts the 1534 bindings that resolve in the 1534 layout. One resolves in 2613's when the same path
  finds a control of the same kind there. A path is `missing` when the engine's lookup does not find it, which
  includes a control that is in the file but outside the groups the lookup searches (the inventory's destroy panel).
  A miss is `missing` unless noted: `other type` (found, of another kind
  that the binding still takes) or `wrong kind` (found, of a kind the binding refuses). Misses are of required
  bindings unless the count says how many are optional.
- **New** counts the controls in 2613's layout whose path 1534's layout does not have, by kind.
- **Size** is each root's width × height. Neither client's layouts carry an anchor or a dock, so where a window goes
  comes from the registry's MAP-198 place in both. 116 of the 167 1534 roots and 128 of the 167 2613 roots stand at
  (0, 0); the others are offset in their files, by up to 640 px. A window's own place in the 2613 client is not in
  its layout and is not reported here.
- **Verdict:** `fits` when every bound path resolves with the same kind; `nearly` when at most six miss and at least
  half resolve; `redesigned` otherwise; `none` when 2613's column names no layout.

## Summary

- **fits (119 rows):** `alliance_leader`, `alliance_member`, `arena_count`, `arena_create`, `arena_list`, `arena_lobby`, `arena_message`, `arena_password`, `board_party_dialog`, `board_seeker_dialog`, `buff_bar`, `castle_admin`, `castle_collect`, `castle_guard`, `castle_rate`, `castle_rate_message`, `castle_tariff`, `catapult`, `char_seal`, `char_seal_info`, `char_seal_items`, `clan`, `clan_alt`, `clan_name`, `clan_points`, `clan_points_menu`, `clan_points_method`, `clan_transfer`, `class_change`, `cloak_list`, `cloak_shop`, `command_list`, `command_prompt`, `companion_commands`, `count_dialog`, `durability`, `election_board`, `election_list`, `election_nominate`, `election_plan`, `end_screen`, `event_content`, `familiar`, `familiar_balloon`, `familiar_bar`, `form_choice`, `fortune`, `helper`, `introduction`, `item_info`, `loot`, `mail_address`, `mail_read`, `map_vote`, `message_box`, `name_change`, `name_change_confirm`, `name_change_ok`, `notice`, `npc_dialogue`, `npc_dialogue_menu`, `npc_menu`, `npc_menu_anvil`, `npc_menu_change`, `npc_menu_inn`, `npc_menu_rental`, `npc_prompt`, `party_ask`, `party_ask_bar`, `player_menu`, `preview`, `quest_map`, `quest_popup`, `quest_reward`, `ranking_ladder`, `repair_tip`, `reset_bill`, `room_create`, `room_enter`, `room_menu`, `room_title`, `ruler_box`, `ruler_choice`, `sale_board`, `sale_board_edit`, `sale_board_memo`, `sale_board_select`, `showcase`, `siege_applicants`, `siege_defenders`, `siege_schedule`, `skills`, `stall_advert`, `stall_board`, `stall_board_wide`, `stall_buy`, `stall_confirm`, `stall_count`, `stall_price`, `status_page`, `storage`, `story_bottom`, `story_middle`, `story_top`, `symbol_preview`, `symbol_preview_char`, `symbol_source`, `target_bar`, `tax_rate`, `top_notice`, `war_timer`.
- **nearly (25 rows):** `clan_donations`, `election`, `familiar_state`, `familiar_vitals`, `friends`, `help`, `info_box`, `inventory`, `item_exchange`, `mail`, `mail_alarm`, `minimap`, `party_board`, `quest_tracker`, `room`, `shop`, `task_bar_sub`, `trade`, `treasury`, `warp_list`, `whisper_folded`, `whisper_open`, `world_map`.
- **redesigned (23 rows):** `chat`, `cloak_palette`, `event_strip_notice`, `event_strip_premium`, `event_strip_quest`, `exit_menu`, `familiar_items`, `familiar_service`, `familiar_skills`, `hotkeys`, `hp_bar`, `item_compound`, `item_seal`, `item_upgrade`, `party`, `quest_complete`, `quest_viewer`, `report_check`, `resurrection`, `stall_setup`, `status`, `task_bar`, `vote_board`.
- **none (2 rows):** `confirm_box`, `mall`.

## Textures and icons

- **Window textures:** every texture the 2613 layouts above name is in a 2613 package already, since the package
  converts every one of 2613's layouts whether or not the registry names it.
- **Skill icons:** 422 skills of 2613's skill table have no icon, because the converted file MAP-219 names for them
  is not in the package (its warning): 297 icon files in all. The 3,297 skill rows that do have an icon all resolve.
- **Item icons:** 148 item rows (139 of the base item table, 9 of the extension tables), with 140 icon resources
  between them, have no icon. Each resource has nine digits, one more than MAP-322's digit groups hold (its
  warning).

## Windows

| Window | Nations | 2613 column | Resolved of bound | Misses (path, 1534 kind) | New in 2613 | Size, 1534 to 2613 | Verdict |
|---|---|---|---|---|---|---|---|
| `alliance_leader` | 1, 2 | 73 | 13 of 13 | – | none | 291 × 468 to 291 × 468 | fits |
| `alliance_member` | 1, 2 | 74 | 13 of 13 | – | none | 291 × 468 to 291 × 468 | fits |
| `arena_count` | 1, 2 | 65 | 4 of 4 | – | none | 220 × 131 to 220 × 131 | fits |
| `arena_create` | 1, 2 | 59 | 6 of 6 | – | none | 321 × 257 to 321 × 257 | fits |
| `arena_list` | 1, 2 | 60 | 33 of 33 | – | none | 364 × 572 to 364 × 572 | fits |
| `arena_lobby` | 1, 2 | 63 | 91 of 91 | – | none | 1025 × 768 to 1025 × 768 | fits |
| `arena_message` | 1, 2 | 61 | 2 of 2 | – | none | 321 × 193 to 321 × 193 | fits |
| `arena_password` | 1, 2 | 62 | 3 of 3 | – | none | 321 × 193 to 321 × 193 | fits |
| `board_party_dialog` | 1, 2 | 109 | 7 of 7 | – | 18: 8 images, 8 texts, 2 buttons | 322 × 246 to 348 × 240 | fits |
| `board_seeker_dialog` | 1, 2 | 191 | 3 of 3 | – | none | 322 × 246 to 328 × 206 | fits |
| `buff_bar` | 1, 2 | 155 | 1 of 1 | – | none | 15 × 32 to 15 × 32 | fits |
| `castle_admin` | 1, 2 | 89 | 4 of 4 | – | none | 280 × 306 to 280 × 306 | fits |
| `castle_collect` | 1, 2 | 93 | 3 of 3 | – | none | 271 × 105 to 271 × 105 | fits |
| `castle_guard` | 1, 2 | 80 | 4 of 4 | – | none | 279 × 306 to 279 × 306 | fits |
| `castle_rate` | 1, 2 | 94 | 6 of 6 | – | none | 271 × 105 to 271 × 105 | fits |
| `castle_rate_message` | 1, 2 | 95 | 3 of 3 | – | none | 271 × 106 to 271 × 106 | fits |
| `castle_tariff` | 1, 2 | 90 | 3 of 3 | – | none | 279 × 306 to 279 × 306 | fits |
| `catapult` | 1 | 96 | 1 of 1 | – | 1: 1 text | 496 × 37 to 496 × 37 | fits |
| `catapult` | 2 | 96 | 1 of 1 | – | 1: 1 text | 490 × 38 to 500 × 79 | fits |
| `char_seal` | 1, 2 | 194 | 22 of 22 | – | 18: 8 images, 8 texts, 2 buttons | 400 × 329 to 452 × 432 | fits |
| `char_seal_info` | 1, 2 | 196 | 98 of 98 | – | 11: 6 texts, 4 images, 1 button | 457 × 537 to 400 × 613 | fits |
| `char_seal_items` | 1, 2 | 195 | 61 of 61 | – | 1: 1 text | 368 × 576 to 423 × 675 | fits |
| `chat` | 1, 2 | 3 | 0 of 25 (4 optional) | `base_area` (Window); `base_chat` (Window); `base_filter` (Window); `base_option` (Window); `btn_chat_lock` (Button); `btn_check_clan` (Button); `btn_check_normal` (Button); `btn_check_party_force` (Button); `btn_check_private` (Button); `btn_check_shout` (Button); `btn_check_union` (Button); `btn_clan` (Button); `btn_filter` (Button); `btn_knights` (Button); `btn_normal` (Button); `btn_option` (Button); `btn_party_force` (Button); `btn_private` (Button); `btn_shout` (Button); `btn_union` (Button); `edit0` (Entry); `img_sizechange` (Image); `scroll` (Scrollbar); `str_Ch` (Text); `text0` (Text) | 902: 629 images, 100 texts, 81 buttons, 49 groups, 40 areas, 1 entry, 1 scroll bar, 1 slider | 422 × 151 to 571 × 195 | redesigned |
| `clan` | 1, 2 | 8 | 21 of 21 | – | 17: 11 images, 3 texts, 2 buttons, 1 group | 291 × 415 to 292 × 412 | fits |
| `clan_alt` | 1, 2 | 72 | 20 of 20 | – | 17: 11 images, 3 texts, 2 buttons, 1 group | 291 × 415 to 291 × 415 | fits |
| `clan_donations` | 1, 2 | 208 | 4 of 5 | `scrollbar_list` (Scrollbar) | 14: 10 images, 2 buttons, 1 scroll bar, 1 slider | 381 × 304 to 422 × 324 | nearly |
| `clan_name` | 1, 2 | 44 | 4 of 4 | – | none | 327 × 156 to 357 × 184 | fits |
| `clan_points` | 1, 2 | 204 | 5 of 5 | – | none | 385 × 262 to 385 × 262 | fits |
| `clan_points_menu` | 1, 2 | 209 | 3 of 3 | – | none | 315 × 145 to 313 × 142 | fits |
| `clan_points_method` | 1, 2 | 205 | 4 of 4 | – | none | 381 × 304 to 408 × 363 | fits |
| `clan_transfer` | 1, 2 | 206 | 9 of 9 | – | none | 384 × 257 to 384 × 257 | fits |
| `class_change` | 1, 2 | 38 | 6 of 6 | – | none | 326 × 188 to 326 × 188 | fits |
| `cloak_list` | 1 | 91 | 3 of 3 | – | 23: 16 images, 3 buttons, 2 texts, 1 scroll bar, 1 slider | 279 × 306 to 405 × 310 | fits |
| `cloak_list` | 2 | 91 | 3 of 3 | – | 23: 16 images, 3 buttons, 2 texts, 1 scroll bar, 1 slider | 279 × 306 to 405 × 310 | fits |
| `cloak_palette` | 1, 2 | 203 | 0 of 1 | `img_palette` (Image) | 51: 35 images, 9 texts, 3 entries, 2 groups, 1 button, 1 area | 278 × 309 to 281 × 452 | redesigned |
| `cloak_shop` | 1, 2 | 92 | 43 of 43 | – | 26: 16 images, 6 texts, 4 buttons | 490 × 470 to 503 × 480 | fits |
| `command_list` | 1 | 75 | 3 of 3 | – | none | 165 × 576 to 198 × 573 | fits |
| `command_list` | 2 | 75 | 3 of 3 | – | none | 165 × 573 to 198 × 573 | fits |
| `command_prompt` | 1, 2 | 76 | 4 of 4 | – | 8: 6 images, 1 group, 1 text | 379 × 75 to 380 × 160 | fits |
| `companion_commands` | 1, 2 | 131 | 10 of 10 | – | none | 286 × 457 to 286 × 457 | fits |
| `confirm_box` | 1, 2 | none | 3 bound in 1534 | – | – | 271 × 105 to – | none |
| `count_dialog` | 1 | 30 | 5 of 5 | – | 2: 1 image, 1 text | 310 × 129 to 357 × 184 | fits |
| `count_dialog` | 2 | 30 | 5 of 5 | – | 2: 1 image, 1 text | 313 × 130 to 357 × 184 | fits |
| `durability` | 1, 2 | 179 | 9 of 9 | – | 8: 8 images | 97 × 79 to 97 × 79 | fits |
| `election` | 1, 2 | 138 | 18 of 20 | `textsub_half{1..2}` (Text) | 29: 21 images, 3 buttons, 2 texts, 1 group, 1 scroll bar, 1 slider | 440 × 312 to 389 × 377 | nearly |
| `election_board` | 1, 2 | 136 | 4 of 4 | – | none | 417 × 296 to 419 × 268 | fits |
| `election_list` | 1, 2 | 137 | 32 of 32 | – | none | 324 × 332 to 585 × 501 | fits |
| `election_nominate` | 1, 2 | 139 | 6 of 6 | – | 6: 4 images, 1 text, 1 button | 440 × 312 to 389 × 377 | fits |
| `election_plan` | 1, 2 | 140 | 3 of 3 | – | 1: 1 text | 410 × 297 to 419 × 288 | fits |
| `end_screen` | 1, 2 | 39 | 2 of 2 | – | none | 1024 × 512 to 1024 × 512 | fits |
| `event_content` | 1, 2 | 175 | 2 of 2 | – | none | 160 × 148 to 160 × 148 | fits |
| `event_strip_notice` | 1, 2 | 173 | 3 of 7 | `btn_item/text_disable` (Text); `btn_item/text_down` (Text); `btn_item/text_normal` (Text); `btn_item/text_on` (Text) | 1: 1 text | 160 × 24 to 140 × 23 | redesigned |
| `event_strip_premium` | 1, 2 | 172 | 1 of 5 | `btn_item/text_disable` (Text); `btn_item/text_down` (Text); `btn_item/text_normal` (Text); `btn_item/text_on` (Text) | 1: 1 text | 160 × 24 to 140 × 23 | redesigned |
| `event_strip_quest` | 1, 2 | 174 | 3 of 7 | `btn_item/text_disable` (Text); `btn_item/text_down` (Text); `btn_item/text_normal` (Text); `btn_item/text_on` (Text) | 1: 1 text | 160 × 24 to 140 × 23 | redesigned |
| `exit_menu` | 1, 2 | 84 | 0 of 4 (1 optional) | `btn_cancel` (Button); `btn_chr` (Button); `btn_exit` (Button); `btn_option` (Button) | 144: 101 images, 16 texts, 14 groups, 8 buttons, 3 areas, 1 scroll bar, 1 slider | 209 × 227 to 556 × 544 | redesigned |
| `familiar` | 1, 2 | 183 | 7 of 7 | – | none | 346 × 57 to 360 × 56 | fits |
| `familiar_balloon` | 1, 2 | 207 | 5 of 5 | – | none | 202 × 83 to 202 × 83 | fits |
| `familiar_bar` | 1, 2 | 187 | 44 of 44 | – | none | 324 × 333 to 367 × 334 | fits |
| `familiar_items` | 1, 2 | 185 | 4 of 69 | `area_bag_{0..27}` (Area); `area_place_{0..6}` (Area); `group_feed_confirm/text_msg` (Text); `img_familiar` (Image); `txt_count_{0..27}` (Text) | 61: 33 areas, 28 texts | 349 × 396 to 360 × 398 | redesigned |
| `familiar_service` | 1, 2 | 188 | 68 of 110 (40 optional) | `img_cover_{1..2}` (Image); `img_f_load_{0..18}` (Image); `img_final_{0..1}` (Image); `img_s_load_{0..18}` (Image) | 113: 81 images, 32 groups | 368 × 576 to 423 × 675 | redesigned |
| `familiar_skills` | 1, 2 | 186 | 8 of 18 | `area_skill_{0..9}` (Area) | 10: 10 areas | 348 × 376 to 360 × 367 | redesigned |
| `familiar_state` | 1, 2 | 184 | 18 of 19 | `img_familiar` (Image) | 1: 1 area | 350 × 366 to 360 × 366 | nearly |
| `familiar_vitals` | 1, 2 | 189 | 9 of 10 | `area_statuses` (Area) | none | 146 × 86 to 152 × 90 | nearly |
| `form_choice` | 1, 2 | 97 | 4 of 4 | – | none | 176 × 562 to 176 × 562 | fits |
| `fortune` | 1, 2 | 220 | 44 of 44 | – | none | 899 × 583 to 899 × 583 | fits |
| `friends` | 1, 2 | 10 | 6 of 7 | `List_Friends` (List) | 65: 38 images, 15 texts, 11 groups, 1 button | 291 × 415 to 344 × 517 | nearly |
| `help` | 1, 2 | 104 | 18 of 24 | `grp_list/txt_row_{0..5}` (Text) | 78: 72 images, 6 texts | 364 × 459 to 364 × 459 | nearly |
| `helper` | 1 | 160 | 53 of 53 | – | 577: 365 images, 103 texts, 81 buttons, 10 groups, 7 scroll bars, 7 sliders, 2 entries, 1 list, 1 area | 475 × 443 to 644 × 485 | fits |
| `helper` | 2 | 160 | 53 of 53 | – | 577: 365 images, 103 texts, 81 buttons, 10 groups, 7 scroll bars, 7 sliders, 2 entries, 1 list, 1 area | 475 × 443 to 644 × 485 | fits |
| `hotkeys` | 1, 2 | 17 | 60 of 100 | `{10..17}` (Text); `HotKey_Horizontal/{30..37}` (Text); `HotKey_Horizontal/img{10..17}` (Image); `Hotkey_Vertical/{10..17}` (Text); `Hotkey_Vertical/img{0..7}` (Image) | 84: 68 images, 6 buttons, 4 areas, 4 texts, 2 groups | 380 × 340 to 479 × 467 | redesigned |
| `hp_bar` | 1, 2 | 158 | 9 of 16 | `area_HPBar` (Window, other type: Area); `btn_maximize` (Button); `group_minimap` (Window); `text_id` (Text); `text_level` (Text); `text_position` (Text); `text_zoneid` (Text) | 12: 8 images, 2 bars, 2 texts | 287 × 94 to 277 × 100 | redesigned |
| `info_box` | 1, 2 | 4 | 7 of 8 (1 optional) | `base_option` (Window) | 43: 21 images, 17 texts, 5 buttons | 268 × 150 to 296 × 190 | nearly |
| `introduction` | 1, 2 | 197 | 4 of 4 | – | 8: 8 texts | 286 × 318 to 322 × 407 | fits |
| `inventory` | 1, 2 | 11 | 84 of 90 | `btn_Destroy_cancel` (Button); `btn_Destroy_ok` (Button); `img_Destroy_bottom` (Image); `img_Destroy_middle` (Image); `img_Destroy_top` (Image); `string_Destroy` (Text) | 139: 99 images, 18 buttons, 10 texts, 8 areas, 4 groups | 527 × 563 to 601 × 617 | nearly |
| `item_compound` | 1, 2 | 141 | 68 of 109 (41 optional) | `img_cover_{1..2}` (Image); `img_f_load_{0..18}` (Image); `img_result` (Image); `img_s_load_{0..18}` (Image) | 19: 18 images, 1 bar | 366 × 576 to 428 × 679 | redesigned |
| `item_exchange` | 1, 2 | 144 | 66 of 67 | `text_prompt_sub` (Text) | 1: 1 image | 365 × 576 to 421 × 602 | nearly |
| `item_info` | 1, 2 | 28 | 41 of 41 | – | none | 256 × 816 to 256 × 816 | fits, in a file 2613 no longer opens (MAP-410A) |
| `item_seal` | 1, 2 | 182 | 63 of 104 (40 optional) | `edit_name` (Entry); `img_cover_{1..2}` (Image); `img_f_load_{0..18}` (Image); `img_s_load_{0..18}` (Image) | 44: 28 images, 15 groups, 1 text | 368 × 576 to 423 × 675 | redesigned |
| `item_upgrade` | 1, 2 | 58 | 73 of 115 (42 optional) | `img_cover_{1..2}` (Image); `img_f_load_{0..18}` (Image); `img_result` (Image); `img_s_load_{0..18}` (Image); `img_upgrade` (Image) | 114: 82 images, 32 groups | 368 × 576 to 423 × 675 | redesigned |
| `loot` | 1, 2 | 13 | 12 of 12 | – | 24: 12 images, 6 areas, 6 texts | 104 × 152 to 158 × 210 | fits |
| `mail` | 1, 2 | 150 | 110 of 113 | `group_mailsend/area_sendmoney` (Area); `group_mailsend/str_mymoney` (Text); `group_mailsend/str_sendmoney` (Text) | 47: 26 images, 15 texts, 4 buttons, 1 entry, 1 slider | 368 × 505 to 413 × 502 | nearly |
| `mail_address` | 1, 2 | 152 | 1 of 1 | – | 14: 10 images, 2 buttons, 1 scroll bar, 1 slider | 208 × 281 to 188 × 217 | fits |
| `mail_alarm` | 1, 2 | 149 | 2 of 3 | `str_username` (Text) | 6: 4 texts, 1 group, 1 image | 369 × 209 to 306 × 205 | nearly |
| `mail_read` | 1, 2 | 151 | 11 of 11 | – | none | 370 × 505 to 381 × 501 | fits |
| `mall` | 1, 2 | none | 87 bound in 1534 | – | – | 353 × 561 to – | none |
| `map_vote` | 1, 2 | 214 | 33 of 33 | – | 20: 14 images, 3 buttons, 1 scroll bar, 1 slider, 1 text | 440 × 312 to 395 × 417 | fits |
| `message_box` | 1, 2 | 26 | 7 of 7 | – | 13: 7 images, 3 texts, 1 bar, 1 button, 1 group | 327 × 156 to 360 × 296 | fits |
| `minimap` | 1, 2 | 159 | 12 of 14 | `Img_MiniMapBackground` (Image); `btn_minimize` (Button) | 73: 50 images, 13 texts, 8 buttons, 2 groups | 254 × 277 to 350 × 267 | nearly |
| `name_change` | 1, 2 | 86 | 4 of 4 | – | none | 370 × 175 to 364 × 262 | fits |
| `name_change_confirm` | 1, 2 | 88 | 3 of 3 | – | 1: 1 text | 370 × 175 to 358 × 184 | fits |
| `name_change_ok` | 1, 2 | 87 | 2 of 2 | – | none | 370 × 175 to 358 × 184 | fits |
| `notice` | 1 | 22 | 6 of 6 | – | none | 364 × 572 to 386 × 509 | fits |
| `notice` | 2 | 22 | 6 of 6 | – | none | 364 × 572 to 386 × 509 | fits |
| `npc_dialogue` | 1, 2 | 162 | 10 of 10 | – | none | 416 × 292 to 416 × 292 | fits |
| `npc_dialogue_menu` | 1, 2 | 163 | 34 of 34 | – | 22: 15 texts, 5 images, 1 group, 1 button | 422 × 773 to 389 × 712 | fits |
| `npc_menu` | 1, 2 | 31 | 8 of 8 | – | none | 327 × 240 to 327 × 240 | fits |
| `npc_menu_anvil` | 1, 2 | 142 | 3 of 3 | – | 12: 8 images, 2 buttons, 2 texts | 279 × 236 to 320 × 287 | fits |
| `npc_menu_change` | 1, 2 | 41 | 4 of 4 | – | none | 327 × 240 to 426 × 286 | fits |
| `npc_menu_inn` | 1, 2 | 43 | 9 of 9 | – | 6: 4 images, 1 text, 1 button | 327 × 240 to 327 × 240 | fits |
| `npc_menu_rental` | 1, 2 | 111 | 10 of 10 | – | none | 279 × 306 to 279 × 306 | fits |
| `npc_prompt` | 1, 2 | 51 | 5 of 5 | – | none | 327 × 157 to 327 × 157 | fits |
| `party` | 1, 2 | 19 | 1 of 81 | `area_{0..7}` (Area); `btn_down_{0..7}` (Button); `btn_up_{0..7}` (Button); `class_{0..7}` (Area); `progress_hp_{0..7}` (Progress); `progress_hp_{0..7}_drop` (Progress); `progress_hp_{0..7}_lasting` (Progress); `progress_hp_{0..7}_slow` (Progress); `progress_mp_{0..7}` (Progress); `static_name_{0..7}` (Static) | 766: 536 images, 73 buttons, 55 groups, 52 texts, 24 bars, 9 scroll bars, 9 sliders, 8 areas | 132 × 385 to 422 × 630 | redesigned |
| `party_ask` | 1, 2 | 193 | 3 of 3 | – | none | 271 × 105 to 290 × 185 | fits |
| `party_ask_bar` | 1, 2 | 192 | 3 of 3 | – | none | 144 × 21 to 144 × 21 | fits |
| `party_board` | 1, 2 | 20 | 126 of 130 | `btn_exit` (Button); `list_kind` (List); `list_level` (List); `list_zone` (List) | 85: 50 images, 29 texts, 4 groups, 2 buttons | 923 × 533 to 780 × 568 | nearly |
| `player_menu` | 1, 2 | 177 | 19 of 19 | – | none | 106 × 214 to 123 × 221 | fits |
| `preview` | 1, 2 | 190 | 42 of 42 | – | none | 745 × 427 to 745 × 427 | fits |
| `quest_complete` | 1, 2 | 167 | 23 of 33 | 10 × `group_#/img_msg_#` (Image) | none | 268 × 38 to 291 × 266 | redesigned |
| `quest_map` | 1, 2 | 165 | 8 of 8 | – | 1: 1 text | 417 × 424 to 388 × 480 | fits |
| `quest_popup` | 1, 2 | 161 | 5 of 5 | – | 2: 2 texts | 563 × 257 to 416 × 177 | fits |
| `quest_reward` | 1, 2 | 166 | 18 of 18 | – | 40: 20 images, 8 texts, 4 groups, 4 buttons, 4 areas | 256 × 344 to 287 × 490 | fits |
| `quest_tracker` | 1, 2 | 211 | 7 of 10 | `btn_line_title` (Button); `img_bottom` (Image); `img_middle` (Image) | 34: 26 images, 6 buttons, 1 group, 1 text | 219 × 49 to 206 × 76 | nearly |
| `quest_viewer` | 1, 2 | 164 | 24 of 61 | 4 × `group_#/area_return_#` (Area); 4 × `group_#/btn_return_#` (Button); 4 × `group_#/txt_return_first_#` (Text); 4 × `group_#/txt_return_second_#` (Text); 3 × `group_#/area_needs_#` (Area); 3 × `group_#/btn_needs_#` (Button); 3 × `group_#/txt_needs_count_#` (Text); 3 × `group_#/txt_needs_first_#` (Text); 3 × `group_#/txt_needs_second_#` (Text); `group_3` (Window); `group_middle` (Window); `img_shade_{1..4}` (Window) | 180: 90 images, 45 texts, 19 buttons, 17 areas, 9 groups | 417 × 481 to 383 × 787 | redesigned |
| `ranking_ladder` | 1, 2 | 210 | 112 of 112 | – | 24: 11 texts, 10 images, 2 buttons, 1 group | 965 × 416 to 1027 × 584 | fits |
| `repair_tip` | 1, 2 | 34 | 4 of 4 | – | none | 223 × 98 to 223 × 98 | fits |
| `report_check` | 1, 2 | 181 | 30 of 41 | `text_agree{3..7}` (Text); `text_agreement` (Text); `text_opposite{3..7}` (Text) | 8: 4 images, 3 texts, 1 button | 419 × 435 to 420 × 435 | redesigned |
| `reset_bill` | 1, 2 | 42 | 4 of 4 | – | none | 313 × 130 to 422 × 280 | fits |
| `resurrection` | 1, 2 | 85 | 0 of 2 | `List_item` (List); `btn_ok` (Button) | 43: 27 images, 6 texts, 5 groups, 5 buttons | 370 × 330 to 356 × 299 | redesigned |
| `room` | 1, 2 | 217 | 15 of 18 | `btn_secret_change/text_btn_secret` (Text); `img_move` (Image); `text_name` (Text) | 8: 7 images, 1 button | 497 × 201 to 497 × 215 | nearly |
| `room_create` | 1, 2 | 216 | 5 of 5 | – | none | 263 × 146 to 290 × 164 | fits |
| `room_enter` | 1, 2 | 218 | 6 of 6 | – | 2: 2 images | 255 × 146 to 290 × 126 | fits |
| `room_menu` | 1, 2 | 221 | 3 of 3 | – | none | 108 × 77 to 109 × 107 | fits |
| `room_title` | 1, 2 | 219 | 2 of 2 | – | none | 245 × 22 to 234 × 31 | fits |
| `ruler_box` | 1, 2 | 134 | 2 of 2 | – | none | 212 × 111 to 360 × 198 | fits |
| `ruler_choice` | 1, 2 | 135 | 6 of 6 | – | 1: 1 text | 293 × 104 to 360 × 200 | fits |
| `sale_board` | 1 | 45 | 82 of 82 | – | none | 390 × 483 to 390 × 483 | fits |
| `sale_board` | 2 | 45 | 82 of 82 | – | none | 390 × 484 to 390 × 484 | fits |
| `sale_board_edit` | 1, 2 | 47 | 5 of 5 | – | none | 327 × 261 to 327 × 261 | fits |
| `sale_board_memo` | 1, 2 | 48 | 4 of 4 | – | none | 327 × 240 to 327 × 240 | fits |
| `sale_board_select` | 1, 2 | 46 | 3 of 3 | – | none | 327 × 240 to 327 × 240 | fits |
| `shop` | 1, 2 | 12 | 84 of 87 | `btn_gold` (Button); `string_item_name` (Text); `text_weight` (Text) | 72: 34 images, 30 texts, 6 buttons, 2 groups | 353 × 561 to 422 × 746 | nearly |
| `showcase` | 1, 2 | 153 | 3 of 3 | – | none | 251 × 193 to 251 × 193 | fits |
| `siege_applicants` | 1, 2 | 81 | 12 of 12 | – | none | 286 × 367 to 286 × 367 | fits |
| `siege_defenders` | 1, 2 | 82 | 7 of 7 | – | none | 286 × 367 to 286 × 367 | fits |
| `siege_schedule` | 1, 2 | 83 | 7 of 7 | – | none | 288 × 367 to 288 × 367 | fits |
| `skills` | 1 | 16 | 76 of 76 | – | none | 373 × 575 to 373 × 575 | fits |
| `skills` | 2 | 16 | 76 of 76 | – | none | 365 × 574 to 365 × 574 | fits |
| `stall_advert` | 1, 2 | 143 | 3 of 3 | – | none | 364 × 148 to 384 × 155 | fits |
| `stall_board` | 1, 2 | 68 | 4 of 4 | – | 6: 4 texts, 2 images | 180 × 49 to 207 × 55 | fits |
| `stall_board_wide` | 1, 2 | 180 | 8 of 8 | – | 8: 8 texts | 198 × 126 to 195 × 128 | fits |
| `stall_buy` | 1, 2 | 67 | 82 of 82 | – | none | 365 × 436 to 365 × 436 | fits, in a file 2613 no longer opens (Q-2595) |
| `stall_confirm` | 1, 2 | 71 | 3 of 3 | – | none | 255 × 106 to 268 × 130 | fits |
| `stall_count` | 1, 2 | 70 | 3 of 3 | – | none | 255 × 106 to 276 × 130 | fits |
| `stall_price` | 1, 2 | 69 | 3 of 3 | – | none | 257 × 106 to 276 × 130 | fits |
| `stall_setup` | 1, 2 | 66 | 0 of 83 | `{200..227}` (Text); `a{0..27}` (Area); `at{0..11}` (Area); `btn_cancel` (Button); `btn_ok` (Button); `edit_title` (Entry); `st{0..11}` (Text) | 138: 66 texts, 40 areas, 24 images, 4 buttons, 3 groups, 1 entry | 372 × 472 to 401 × 578 | redesigned |
| `status` | 1, 2 | 6 | 1 of 9 | `Btn_Friends` (Button); `Btn_Friends_active` (Button); `Btn_State` (Button); `Btn_State_active` (Button); `btn_clan` (Button); `btn_clan_active` (Button); `btn_knights` (Button); `btn_knights_active` (Button) | 34: 26 images, 6 buttons, 1 group, 1 text | 291 × 467 to 342 × 517 | redesigned |
| `status_page` | 1, 2 | 7 | 32 of 32 | – | 31: 21 texts, 8 images, 2 buttons | 291 × 415 to 342 × 611 | fits |
| `storage` | 1, 2 | 40 | 89 of 89 | – | 8: 5 images, 1 entry, 1 text, 1 button | 353 × 561 to 432 × 626 | fits |
| `story_bottom` | 1, 2 | 170 | 6 of 6 | – | none | 1024 × 128 to 1024 × 128 | fits |
| `story_middle` | 1, 2 | 169 | 3 of 3 | – | none | 1024 × 512 to 1024 × 512 | fits |
| `story_top` | 1, 2 | 168 | 2 of 2 | – | none | 1024 × 128 to 1024 × 128 | fits |
| `symbol_preview` | 1, 2 | 77 | 7 of 7 | – | none | 279 × 306 to 281 × 306 | fits |
| `symbol_preview_char` | 1, 2 | 102 | 3 of 3 | – | none | 279 × 307 to 281 × 306 | fits |
| `symbol_source` | 1, 2 | 225 | 4 of 4 | – | 16: 10 images, 2 buttons, 2 texts, 1 scroll bar, 1 slider | 279 × 306 to 389 × 278 | fits |
| `target_bar` | 1, 2 | 14 | 5 of 5 | – | 6: 4 images, 1 button, 1 text | 324 × 64 to 297 × 57 | fits |
| `task_bar` | 1, 2 | 156 | 6 of 23 | `base_right` (Window); `base_task{0..1}` (Window); `btn_{0..7}` (Button); `btn_change` (Button); `btn_question_elmo` (Button); `btn_question_karu` (Button); `img_bg` (Image); `progress_exp` (Progress); `str_usernotice` (Text) | 154: 117 images, 20 buttons, 6 bars, 5 groups, 4 texts, 1 scroll bar, 1 slider | 1024 × 41 to 1926 × 108 | redesigned |
| `task_bar_sub` | 1, 2 | 157 | 20 of 23 (1 optional) | `btn_minihome` (Button); `img_head_strip` (Image); `img_powerup_back` (Image) | 21: 10 images, 8 texts, 2 buttons, 1 group | 138 × 430 to 125 × 397 | nearly |
| `tax_rate` | 1, 2 | 133 | 5 of 5 | – | none | 271 × 105 to 360 × 185 | fits |
| `top_notice` | 1, 2 | 176 | 3 of 3 | – | none | 585 × 38 to 515 × 28 | fits |
| `trade` | 1 | 29 | 82 of 83 | `btn_trade_other` (Button) | 30: 16 images, 6 texts, 3 buttons, 2 areas, 1 list, 1 scroll bar, 1 slider | 369 × 578 to 427 × 675 | nearly |
| `trade` | 2 | 29 | 82 of 83 | `btn_trade_other` (Button) | 30: 16 images, 6 texts, 3 buttons, 2 areas, 1 list, 1 scroll bar, 1 slider | 410 × 580 to 427 × 675 | nearly |
| `treasury` | 1, 2 | 132 | 15 of 16 | `str_close` (Text) | 6: 4 images, 1 group, 1 text | 279 × 306 to 389 × 382 | nearly |
| `vote_board` | 1, 2 | 213 | 93 of 143 (7 optional) | `BattleKing_base/BattleKing_clan_{3..8}` (Text); `BattleKing_base/BattleKing_id_{3..8}` (Text); `BattleKing_base/BattleKing_mark_{3..8}` (Image); `BattleKing_base/BattleKing_work_{3..8}` (Text); `WarHero_base/WarHero_clan_{3..8}` (Text); `WarHero_base/WarHero_id_{3..8}` (Text); `WarHero_base/WarHero_mark_{3..8}` (Image); `WarHero_base/WarHero_work_{3..8}` (Text); `nation_image_{1..2}` (Image) | 8: 6 texts, 2 images | 1015 × 783 to 996 × 679 | redesigned |
| `war_timer` | 1, 2 | 145 | 2 of 2 | – | none | 140 × 19 to 140 × 19 | fits |
| `warp_list` | 1 | 32 | 3 of 4 | `list_warps` (List) | 17: 10 texts, 6 images, 1 button | 325 × 481 to 382 × 574 | nearly |
| `warp_list` | 2 | 32 | 3 of 4 | `list_warps` (List) | 17: 10 texts, 6 images, 1 button | 328 × 482 to 382 × 574 | nearly |
| `whisper_folded` | 1, 2 | 101 | 2 of 3 | `btn_bar` (Button) | 26: 22 images, 2 groups, 2 buttons | 144 × 21 to 217 × 32 | nearly |
| `whisper_open` | 1, 2 | 100 | 6 of 8 | `btn_bar` (Button); `btn_chat` (Button) | 98: 76 images, 9 buttons, 6 texts, 5 groups, 1 scroll bar, 1 slider | 300 × 196 to 410 × 386 | nearly |
| `world_map` | 1, 2 | 146 | 90 of 96 | `grp_kind` (Window); `grp_kind/btn_kind_{0..3}` (Button); `grp_note_edit/btn_kind` (Button) | 120: 94 images, 14 buttons, 6 groups, 6 areas | 1024 × 770 to 1029 × 771 | nearly |
