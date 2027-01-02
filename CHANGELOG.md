# Changelog

## Unreleased

- **Premium accounts and ranking pay** (KOP-360, KOP-361, MAP-907, Q-2688, Q-2689):
  - `premium_kinds` 1 to 8, named by their client texts, with the strip item's label, text and last-day text
    (`{arg0}` the name, `{arg1}` the days; Q-2717), and `premium.strip_style` 0.
  - `ko.premium` gains `accounts`. Then only an account with premium sells at the premium divisor, repairs at half
    price and has 20 mailbox places, and it also:
    - loses half the base experience at death;
    - gains int(× 1.2) experience on ordinary gains;
    - picks up money through the new `money_gain` rule;
    - draws drops at 1 + 0.3 × its premium members / members where the engine gives those counts (Q-2719), else 1.3
      as a lone owner and 1 as a party.
  - With `accounts`, the three premium items give their kind for 30 days. `all`, the default, is unchanged.
  - `ranking_pay`: places 1 to 50 of rankings 3 and 2 (a community server's amounts, low confidence).
  - The event files' `REQUEST_REWARD` and `REQUEST_PERSONAL_RANK_REWARD` become `ranking_pay`, with the client's
    replies, or the older servers' answers where the client lacks them.
  - The two stipend clerks without a dialogue get the clerk's menu.
  - The Lua scripts' `GetPremium` (a script rule on `premium`) and `GivePremium` (`premium_give`) convert.
  - The Lua scripts' `RequestReward` (ranking 3) and `RequestPersonalRankReward` (ranking 2) become `ranking_pay`:
    the branches for result 0, 2 and anything else become its `none`, `already` and `paid` events.
  - `MonthPersonalRankRequestReward` is an unknown function (Q-2718).
- **Event room rewards** keep the fraction of their experience percent (Q-2703).
- **Lua quest scripts** (Q-2720, MAP-910):
  - A talk or menu with neither a text nor a choice label the client has makes its event not converted, with that
    reason; it no longer ends the import.
  - `CountMonsterQuestSub(q, i)` and `ExistMonsterQuestSub(q)` name quest q.
  - `CheckGiveSlot()` without a number is the number of free places.
  - A 1-or-0 value compared with any number is decided for 1 and 0.
  - A variable a test has split on stays split across later actions.
  - `RunSelectExchange(n)` becomes `quest_complete` together with the `SaveEvent` of the quest whose exchange is n
    (helper rows' exchange, `nExchangeIndex` on the server).
  - `CheckGiveWeight(i, c)` is room for c of item i, by the weight the item counts.
  - `ShowEffect(e)` plays skill e's target effect on the player at the skill's first self joint, through an
    `effects.events` entry of its own; 1 and 2 are two fixed effects at the player's place, and an item is shown with
    its icon. `ShowNpcEffect(e)` plays effect e on the NPC. One the client lacks gives nothing, counted.

- **Engine pin `c0c2ccc7c`:** the quest scripts' additions (`quest_scripts.choose_event`, `quest_counter`, `run` with
  `repeat`) and spawns' `places` with `npc_move`.

- **NPCs with several places** (MAP-912, Q-2708, low confidence): a zone's `K_NPCPOS` rows of one NPC with
  `SpecialType` 7 and two or more `TrapNumber`s become one spawn with `places` in `TrapNumber` order, `count` 1 and
  the first row's `respawn`; more than 16 stay apart, warned. The scripts' `ChangePosition` and `CycleSpawn` send the
  NPC on (`npc_move`, continuing on failure). Both come with the engine release that has `places`; before it, the rows
  stay apart and the calls write nothing.

- **Lua quest scripts, reading** (MAP-909, Q-2695), a first part: `ko_formats::lua_quest` parses the subset the scripts
  use (locals, assignment, `if`, `return`, calls and expressions), within 1 MiB and a nesting of 64, reading bytes that
  aren't UTF-8 as CP949 and skipping a byte order mark; a construct outside it makes only its block unreadable, or the file at the top level. Each
  event a script tests is then evaluated into a tree of actions and tests (MAP-909): known values computed, a test of a
  server query against a known value splitting it, a test an earlier one on the same path decided folded rather than
  split again (tests of one value beside each other), `RollDice` splitting into its outcomes, at most 2,048 leaves; an
  unknown function, an unknown value used otherwise, or an action that may change a value between its reading and its
  test (Q-2705) leaves the event unconverted. `convert --quest-scripts <DIR>` reads a folder's `.lua` files in name
  order and writes each event as MAP-910 says: talk and choices, items, money, exchanges, the map, dice, quest states
  by the helper rows, the zone changes, counted exchanges (`run` with `repeat`), and the promotions and point resets by
  their verbs; tests of items, money, level, nation, class,
  quest state, free places, room for an item (`fits`), weight, party size, an exchange's own conditions and the kill
  counters (`quest_counter`). Skill page points, loyalty, clan grade, clan chief and knight test as their
  verbs do. A tested exchange result runs the exchange where its conditions hold, and a tested reset gets `on_fail`
  for its refused branch; a yes-or-no function against `true` or `false`, or bare, is its yes or no; a bare number is
  true; a menu choice to an event the file doesn't test closes the dialogue and is counted (Q-2716). Moving an NPC on to its next place is
  counted and not written (Q-2706) until the engine has `npc_move`. The report's `server.lua_scripts` counts files, events written and not (by why),
  the functions outside MAP-910, the events over the bound by name, `RunExchange` with no exchange row, and `SaveEvent`
  calls with no helper row; when more than a tenth have none, the
  summary says so (`quest_scripts_other_database`). The helper rows come from the server's `QUEST_HELPER` when the
  source has it (now in the export format), else from the client's. MAP-911 then chooses the quests: one whose helper rows with a
  trigger all lead, over every choice, only to converted events gets a chain of events, one per row in key order,
  each running its row's event when the quest state, class group, nation and NPC fit; any other quest stays built-in,
  listed with why (`quests_kept`): the event it stops at and that event's own reason, counted by reason in
  `quests_kept_by_reason`. An exchange's event counts as converted, being written from its row (MAP-552). `SearchQuest` is 0, as the engine lists an NPC's quests itself; a file's lowest
  converted event that asks it becomes the greeting (`talk = quests` with that `talk_arg`) of the NPCs its helper rows
  name, or of the number its name starts with. Events no scripted quest or greeting leads to are counted as unused. The chains go into
  `quest_scripts.choose_event`, the greetings into the NPC templates' talk (over any an event file bound, counted), and
  the events into `events/global.csevt`, their zone changes placed as the verbs' are. A chosen quest the package has
  no quest for is kept out. With an engine that doesn't declare `choose_event`, all of it is counted only.

## 0.2.1

- **Engine 0.2.1.** `cs-convert` is built against the Crescent Siege engine 0.2.1; pack and serve its packages with
  engine 0.2.1 or later. The package version is 0.2.1: pack it as `ko1534.base@0.2.1`. The pin is the engine's 0.2.1
  release candidate, `e4c3cc14b`: `b0e4bf2bb` (the code of `380da8891`) with a straight shot keeping the reach of
  its fire when the weapon changes during the cast (Q-2715).

- **Engine pin `fd2d9de21`:** the event rooms are written whole: each event with its stages (`opens`), the reward rule
  `room_event_reward` (every field returned, the percent whole), the captains' dialogues as events with each captain's
  talk, and the walkable surfaces (`[[surface]]`, `[[spawn]].surface`) with the looks' `open_lean` and `lean_speed`.
  Archery skills get `projectile_aim`.
- **The castle siege** (KOP-236, KOP-236A, MAP-906, Q-2687): the castle map's kind-9 object is war 4's monument
  objective, named by the castle's `objective`; tile events 37 and 33 become the base field's areas (code 9037). The
  five modes, the bases' keys, the arrival rectangles, the side templates, the Sunday schedule and the planting command
  wait under `profile.keys_waiting`.
- **The archery aim** (FXR-105, Q-2698): a skill whose first or second type is 2 gets `projectile_aim`, `middle` for a
  straight shot and `joint` for a homing one, once the engine declares the column; until then `skills.projectile_aim` is
  listed as waiting.
- **Engine pin `894f0ff63`:** the event rooms (`profile/room_events.toml`: the events, without their stages, and an
  empty schedule) and the damage check's skipped zones (`check.damage_skip_zones`) are written now that the engine
  declares them; the stages wait, by event, for `opens`. `skills.straight_shots = true`: the stock client's point shots
  fly straight (Q-2650).
- **The island war's monuments** (KOP-229, MAP-905, Q-2682): each type-211 spawn in zone 640 becomes the monument of the
  flag area holding it (objective row `monument`, its link and nation), or a source without them gets the seven
  supplied, with their templates and the arrival points. War 3 gets `max_minutes = 60`, and its `hold_all` victory,
  captured score, bonus, gates and result line wait under `profile.keys_waiting` (`war.3`), as do the monuments'
  `owner_templates`. War 2 takes server zone 69's zone when 640 comes from server zone 64.
- **The contest for a zone, waiting for the engine** (KOP-355, KOP-356, MAP-904, Q-2680): with zones 71 and 31
  converted, one `[[contest]]` with its arrivals, timers and notices, its schedule (`war.contest.1`, six starts a day),
  the monument's spawn (`spawn.contest`) and the gate's and keeper's dialogues (`contest_dialogue`) are listed under
  `profile.keys_waiting`; the notices are written as strings. A source without the monument gets it and the gate at
  their stock places, and one without their rows gets the templates, each reported, and the monument's template belongs
  to no nation.
- **`scan` names what it misses:** each proposal's `expect.maps_missing` lists the zones without a server map with their
  map files, and any same-named map of another date as a hint; event scripts in a maps folder are reported as
  `quests_outside_server`. The guide tells an assistant to name the file that tried to give it instructions.
- **Codes and `explain`** (CONV-086, Q-2686): each warning, error, missing reference and server finding in
  `report.json`, and each `why` in `inventory.json`, carries a stable `code` from a fixed list, with `rule` beside it
  when its sentence rests on one; `summary.json`'s problems group by code and rule. `cs-convert explain <code>` says
  what a code means, whether it matters in the game and what to do; `explain --json` lists them all.
- **`summary.json`** (CONV-087): `import` writes it last, whatever the outcome: the exit code and its meaning, both
  versions, counts of zones, spawns, items, quests and scripts, at most 20 problems by importance with a code, count and
  example each, and the commands that host the release and open the report.
- **Progress without a terminal** (CONV-088): a run longer than 30 seconds writes a progress line to standard error
  every 30 seconds, naming `import`'s stage; no command asks a question when its input is not a terminal.
- **`guide` and `AGENTS.md`** (CONV-089, CONV-089A): a guide for AI assistants using the converter, from scanning a
  folder to hosting the release, printed by `cs-convert guide` and shipped in each release archive; `CLAUDE.md` and
  `GEMINI.md` import it. Tests parse every command it gives and check each code it names.
- **`scan`** (CONV-085): says what a folder of mixed files holds (clients, database backups and exports, maps, quest
  scripts, server programs, archives and earlier outputs) with their versions, how well a database's zones find their
  maps and how many of its zones and items a client has, complete `import` commands for a client and server data of one
  version, and what stops the rest, as text or `--json`. It only reads.
- **Event rooms, waiting for the engine** (KOP-346 to KOP-353, Q-2658, Q-2659): the events whose zones have spawns
  (events 1 and 2, the second with its six bridge stages, and the three squad events), an empty schedule and the damage
  check's skipped zones are listed with their values under `profile.keys_waiting`, and their reward rule
  `room_event_reward` under `profile.rules_waiting`, since the pinned engine declares none of them. So do the event
  captains' dialogues (`room_event_dialogue`): chains of menu events that lead to joining the event room, and for the
  squad captains to handing in the proof for its exchange, one per base class for the second squad event, with a choice
  of reward where the row offers two. An event whose zone has no spawns is left out with a warning. Zone 84's monument
  stands again 60 s after its fall, and in zone 87 a spawn row's `TrapNumber` is also its `marks.stage`, the stage that
  lowers its bridge: each bridge stands raised until its side's kill count, or at the latest its time (Q-2672).
- **The event panel's texts, waiting for the engine** (MAP-901, Q-2679): `wkc.room_event` gives the squad and the
  two-nation events their titles, sign-up, score and result rows, put together from the client's texts, with the
  completion and victory lines read from the client program over a neutral fallback.
- **Event results on the loading screen, waiting for the engine** (MAP-902): after event 1 the event loading window
  shows the winning nation's pictures, and after a squad event the won or lost pictures, as loading variants listed
  under `profile.keys_waiting` as `loading.variants`. A dialogue's join names its event as `room_event` (Q-2675).
- **Walkable NPCs, waiting for the engine** (MAP-903, Q-2655): a spawn whose template's look is walkable names the
  look's surface, and its zone lists each such surface once, the look's collision triangles; both are listed under
  `profile.keys_waiting` as `surface` and `spawn.surface`. The look columns of its lean, `open_lean` 110 and
  `lean_speed` 45, wait too (Q-2672).
- **Event zones without a server map get their arrivals** (KOP-349, KOP-351): zones 84 and 87 without a map take one
  bind per nation from their `START_POSITION` row, mirrored, with radius 5 m, where the event rooms' teams arrive.
- **Exchanges pay gold, experience and national points, and keep their large counts** (MAP-552, SVD-103, Q-2674):
  `ITEM_EXCHANGE`'s counts are read as 32-bit numbers, so a row giving 1,500,000 experience or taking 10,000,000 gold is
  no longer refused. An exchange takes gold as money and gives gold, experience and national points (items 900000000,
  900001000 and 900002000) as those, not as items; they need no room in the bag. An output numbered 900003000 to
  900009000 is left out, with a warning.
- **A map taken from the other source must fit** (SVD-145, Q-2656, Q-2660, Q-2662): each of a zone's spawn rows is
  on the map's grid, on a built floor (a near-level collision face where the grid is blocked) or off both. With more
  than 10 % of the rows (at least 5) off both, or no walkable tile at all, the map is given back with its event script
  and the zone converts without a server map (SVD-147), keeping its spawns; with more than 10 % on a built floor, only
  its walk grid is left out. Where the grid stays, a row off both moves to the nearest walkable tile or floor within
  12 m, or is dropped. The report lists `map_fits` and `moved_spawns`.
- **`--server-maps` takes a folder of maps alone** (Q-2663), by name only.
- **A zone with no server map keeps its spawns** (SVD-147, Q-2648): a `ZONE_INFO` row whose map is found nowhere is
  kept, with a warning, and its zone converts where its client zone does: spawns, respawn points and the warps into it
  on the converted terrain and collision, with no walk grid, zone event tiles, warp list or map objects. The report
  lists such zones under `no_server_map`, with a warning each, and one warning per spawn point whose area's centre
  stands in a wall (ZON-050). A zone with neither map nor client zone stays unconverted.
- **Spawn rooms, and spawn rows no longer dropped** (MAP-900, SVD-112, Q-2652): `K_NPCPOS.Room` (optional, 0 when
  absent) becomes the spawn's `room`, unchanged, and a row above 250 is skipped and reported; `DungeonFamily` gives
  `confine` only. From any source, `ActType` 4 and 104 stand, and a move type of 2 or 3 without a valid path stands, each
  with a warning. A template's 0 in `sSize`, `sBulk`, `sAttackDelay` or `sStandtime`, as a structure that never acts
  has, is a warning and takes 100, 1, 1,000 or 1,000.
- **An old-layout terrain is listed for MAP-118** in the import inventory and the studio, instead of as a stock defect.
- **The engine pin moves to `8fd7565c`**, an engine main after 0.2.0 whose string catalogues declare the kind of value
  each argument takes (STR-005A, Q-2628). The declared-text check over converted packages now also fails a text whose
  format a declared kind can't fill, such as a number format given a written text.
- **No printed string keeps a printf directive, wherever it is named** (MAP-583, Q-2636): the whole-package check now
  also covers the strings a compiled table's cell, an event script or a rule script names, and any printf directive,
  not only `%s`, `%d` and `%u`. One found fails the conversion, naming the string and the place that names it.
- **Older clients leave out talk they have no text for** (MAP-552, Q-2637): for the 1.264 and 1.298 clients, whose talk
  and menu tables are older than the quest scripts, a talk page or menu choice whose row the client lacks is left out.
  A talk left with no page runs its OK event, or is dropped when there is none, and a run that would close a circle of
  such runs is dropped. A menu left with no choice becomes the plain talk, or is dropped when its text is missing too.
  A row that holds no text counts as missing, like an absent one (Q-2638).
  A menu choice whose event this left with nothing to do goes too, and the menu is looked at again (Q-2639).
  The report has one line per kind with its count. A whole-package check fails any conversion in which an event opens
  a talk or menu with an empty text and no labelled choice.
- **One KOP-020 line per client** (Q-2636): the stock texts that keep a printf directive are counted once, on the
  finished strings, in place of a line per text.
- **Upgrade rows whose material no item has make no recipe** (MAP-421, Q-2629): nobody can hold the material, so play
  is the same. The report has one line per missing number with its count of rows, in place of one line per row; 1534's
  3,998 upgrade rows make 2,604 recipes.
- **1.264's guards' and king's rows are written in the converter's own words** (MAP-583, Q-2630): the 118 rows that
  were still Korean in that client's table, in 1.264 only. Its other 47 Korean rows only say that no translation is
  needed; they stay, and a profile, table or layout that names one fails the conversion.
- **A window that would open in the screen's corner fails the conversion** (MAP-636, Q-2584, Q-2631): a registered
  window whose layout starts within 8 px of the top-left corner, with no `place` and no dock style, must be one the
  client places by its own behaviour (a written list). The older character selection window, which nothing opens,
  leaves the registry.
- **Effects, plugs and parts that a client's files get slightly wrong convert** (Q-2633), so a newer client ends with no
  conversion error of this kind:
  - a bundle's mesh part whose shape the client lacks is left out with a warning, and the other parts play (MAP-150);
  - a hand plug whose orientation is within 0.01 of a rotation is made orthonormal (MAP-066);
  - a vertex with more than 64 influences keeps the 64 strongest, scaled to the stored sum, and the report names the
    part (MAP-064);
  - an effect plug entry with a zero direction is left out, and a plug with no entry left makes no asset, with a
    warning in place of an error (MAP-160);
  - two files that give one asset ID are a warning when nothing uses either, and an error only when something does
    (CONV-020).
- **Item models whose number has nine digits convert** (MAP-326, Q-2634): the first group of the file name is the number
  divided by 10,000,000 with no limit, as the stock client prints it, for hand plugs and body parts alike; the numbers
  made for body models skip those hand models use. In 2613, 88 items that showed nothing in the hand now show their
  model.
- **1.264's quest talk is shown** (MAP-552, Q-2635): its client has the same older talk and menu windows as 1.298,
  so its events' talk pages and menus convert as 1.298's do, where every talk page was dropped before.
- **One report line per kind of hidden skill** (MAP-483): pet skills, a later game's classes, item skills under class
  codes 300 to 364 and a later system's class codes each give one line with their count, in place of a line per skill.
  Page-9 skills without a commander form give one line for those with a server row and one for those of the client
  table alone. A hidden skill of any other kind keeps a line of its own.
- **Clearer report lines** (Q-2633): the zones whose terrain is in the old layout are one line per run, naming them,
  with the reason that the stock client can't load that layout either (MAP-118), in place of lines per zone, per
  terrain file and per zone row. A looks row whose effect column names a file that isn't an effect plug says so, and
  attaches nothing, as the stock client does (MAP-327). 1.097's list of damaged files no longer names a bundle that
  now converts.
- **Checks:** every text the engine's string catalogues and the tooltip rows name takes the client's arguments, with no
  placeholder left over (Q-2601, over converted packages); and the clan symbol's cells lie on the upper half of every
  cloak by the mesh's own heights (MAP-067, Q-2625).

## 0.2.0

- **Engine 0.2.0.** `cs-convert` is built against the Crescent Siege engine 0.2.0; pack and serve its packages with
  engine 0.2.0 or later. The package version is 0.2.0: pack it as `ko1534.base@0.2.0`. The pin is the engine's 0.2.0
  release, Open-KO main `7cd9a8e7a`, with the quest giver's fields and the quest's own guide order (NQP-048, Q-2620).
  The engine API series moves to 0.2 (ENG-163, ENG-164): its tool library APIs are unchanged from 0.1.19's.
- **The clan symbol sits on the upper back of a cloak** (MAP-067, Q-2625): the symbol's rows are written in the
  converted grid's bottom-first order. They were counted from the wrong end, which put it two rows too low.
- **A warp name a client's texts lack comes from the converted maps** (52 `[[warp]]`, Q-2615): a stock warp name that
  matches the warp text table takes its English name from the client's own texts, else from a warp name of the maps
  being converted that is English already. A name found in neither is kept and reported once as a warning; it no
  longer stops the conversion, so a 1.264 client converts again.
- **Quest items a later client lacks** (CONV-076, Q-2621): an item a converted quest's exchange needs or gives that a
  later base's item table lacks and the quest source's holds is taken from the quest source, row, texts and icon, and is
  then an item like any other, so its drops and exchanges stay; the report lists each once with its quests. In the 26xx
  look this keeps the class quests whose steps needed such items.
- **Each giver's portrait and the quest's own guide order** (MAP-545, Q-2620): a giver entry carries the portrait of its
  row's talk where it differs from the quest's, and a quest carries the place in the file of its first offer row, for a
  player no giver entry fits; both are written only when the engine declares them.
- **1.264's and 1.298's remaining texts** (MAP-583, Q-2622): on 1.264 the whole run 3007 to 3033 and a few other rows
  are read one place over, also where only a named key uses them; on 1.264 and 1.298, a line the client leaves empty,
  lacks or left in Korean is written in the converter's own words, a nation's name taken from the client's own nation
  text and a zone's from the name of a warp that leads there (Q-2623), else a plain word. The chat and status messages
  (experience, healing, misses and the like) now read those rows too, as the other named keys did. On 1.264 the
  question when the account is already logged in, the character limit and the guards' limit are in English too. A test compares
  every key of both conversions with the 1534 conversion's, against a kept list of the differences and their reasons:
  the keys one by one, the tables of the client's own rows (its quests' talk, NPCs, items, skills) as a whole.
- **1.264's text numbers** (MAP-583, Q-2619): the 1.264 client holds some of the lines the profile names under other
  numbers and lacks others. For that client alone, 30 numbers are written from the row where 1.264 holds the line and
  18 with the converter's own words, so the clan duties, the equip checks, the login errors and the nation texts show
  the right lines; the raw-mark check reports instead of stopping, so a 1.264 client converts.
- **Find.M lists only the quests the stock guide lists** (MAP-545, Q-2616): a quest whose state-4 rows all name no
  exchange row (column 14 is 0) is out of the guide: `shown` becomes `no_guide` and `no_journal` becomes `hidden`.
- **Each quest giver has its own guide order, place and texts** (MAP-545, Q-2617, Q-2618): each `giver` entry carries
  its row's place in the helper file as `guide_order`, and its own `location`, `title`, `summary` and `description`
  where they differ from the quest's, so the guide lists the quests in the stock order and sends each nation and class
  to its own NPC. The fields are written once the engine declares them.
- **Two 26xx windows keep the x of the layout they draw** (MAP-126, Q-2613, Q-2614): the sealed character's
  information window and the chat window, which the client places by their file's x, take the later root's edge x in
  their anchor's offset in place of the 1534 one's, so the first opens at the left edge and the chat at x 1. The other
  edge windows, which the client places itself, and the 1534 look are unchanged.
- **A worn costume piece is drawn on the character** (MAP-326, Q-2611): the costume body pieces, wear positions 105 to
  109, count as 5 to 9, so each gets the model number and `item_looks` rows of its body piece's rule, with the same
  part files per body and the same `hides`; the costume hand pieces, 100 to 104, keep `model` null. A costume body
  piece on a variant set with a model override points at the set's copy without models, as a body item does
  (MAP-343).
- **Engine pin** moved to `a0b9caceb` of the engine's main, which takes `item_services.inputs[].material` and
  `equipment_slots.companions`, and requires `items.bag_confirm` while `iwn.inventory.bag_confirm` is true.
- **A worn costume is drawn** (MAP-344, MAP-401, KOP-100, Q-2609): the head costume's slot dresses the hair part slot
  and the upper costume's the upper body, with `companions` for the lower body, hands and feet at the base + 1,000,
  + 3,000 and + 4,000 (ITM-090); a costume variant's `model` is null, so the item has its base's model, and its set
  is no longer copied for the body items that share it (MAP-343, Q-2610).
- **An accessory compound can succeed** (MAP-422, ISV-080, ISV-082, Q-2608): `ko_compound`'s role 2, the two further
  accessories, has `material = false`, so only the scroll is compared with the recipe's materials. The conversion
  reports a service with recipes no staged list can meet, by count: the materials' count against the material roles'
  `required`, their items against those roles' slots.
- **A bag dropped on its slot asks first** (MAP-407, IWN-022, Q-2606): `items.bag_confirm` is `string_Bag`'s layout
  text, the English layout's where a later client's window is beside it, as `items.destroy_confirm` is
  `string_Destroy`'s; without it the client did nothing on the drop.
- **A 26xx inventory's bag slots reach the bags** (MAP-198E item 3, Q-2605): in its costume panel the bag group's areas
  `1` and `2` become `5` and `6`, MAP-403's bag cells; its area `3` and the panel's own kind-17 area `5` (the emblem
  slot) are left out, the pictures kept.
- **Engine pin** moved to `17495c7ec` of the engine's main, which draws the sectioned tooltip and the trade window's
  list of the partner's items (IWN-058, IWN-083A) and the familiar fixes.
- **A stall's price reads as the shop's** (MAP-410, Q-2600): `ko.stall.price` has thousands separators, and its row
  the shop's price colours over `stall_price`, red above the player's money and then by size, in both looks.
- **The familiar's tooltip shows its progress and satiety** (MAP-751, KOP-268, Q-2601, Q-2602): its rows name
  `ko.fam.tooltip.4588` and `ko.fam.tooltip.4589`, copies of texts 4588 and 4589 with plain arguments, as the
  tooltip gives them already written; `fam.skills.locked_icon` is the unknown skill's picture, so a skill above the
  familiar's level shows it.
- **A 26xx item tooltip draws the 26xx sectioned look** where the engine takes `tooltip.sections` (MAP-410A, IWN-058;
  Q-2596, Q-2598): `item_info` draws the 26xx file, its sample texts cleared. Each tooltip row goes to its header
  control (name, grade, kind) or its section, with the section's alignment and colours; the race and class rows go,
  and an unfit kind is red with text 3036 after it. The heading (worn, bag, magic bag, shop) and the durability
  line with its percent come from the tooltip rule, whose 26xx part also gives its own lines the 26xx colours and
  alignments; the 1534 rule is as it was. The lines CS has no value for are named in the report. A row with no
  place is an error.
- **Engine pin** moved to `5ed0b71df` of the engine's main. With it the sectioned tooltip's `tooltip.sections` and
  the trade window's `iwn.trade.log` are declared, so the 26xx packages carry them (IWN-058, IWN-083A; Q-2596 to
  Q-2598).
- **A 26xx trade window lists what the partner put in** where the engine takes `iwn.trade.log` (IWN-083A, MAP-416,
  Q-2597): `list_iteminfo` gets "{item} registered" for each item, in white.
- **A 26xx stall's buying window draws the 26xx look** (MAP-198F, Q-2595): `stall_buy` takes a second copy of
  `stall_setup`'s file in the buyer's form, without the total's row and the lower part moved up into its place, with
  the middle button as its one `btn_ok` and the message box drawn empty as a text that takes no input. The old file of
  its own column, which the 26xx client no longer opens, is left. `stall_setup` leaves out the middle button.
- **Engine pin** moved to `7478d1ba4` of the engine's main. With it the later revive window's `below`, every client
  version's `aim.follow` and the later basket's `counts` are declared, so the packages carry them (UIS-035A, INP-066,
  IWN-063A; Q-2578, Q-2580, Q-2583).
- **The README says how to convert a 26xx client:** what it needs (a 1534 client and 1534 server data beside it), the
  command, what it is detected and read as, and what it leaves out; `--front-end-client` and `--hud-client` name the
  1534 client under a later one.
- **The README's 26xx front end is corrected:** the login, nation, character selection and creation, and
  introduction windows and their scenes are the 26xx client's own; only the loading screens are read from the 1534
  client, and the front end has no music or splash sound.
- **Two checks become errors** (MAP-198F, MAP-636; Q-2583, Q-2584): a later bound control that shares its name with
  a control of another kind beside it fails the conversion, except the numbered cells of the eight windows the
  engine asks for by kind. A registered window that would open in the screen's corner, with no place or dock, is
  named in the report.
- **The 2613 look's text is Verdana-metric** (KOP-030, 51f §2.3, Q-2585): a 2613 conversion gives every font role but
  `hangul` "CS Sans Wide", made from DejaVu Sans 2.37 by `profile/fonts/wide.rs` (Verdana's advances for characters 32
  to 126, accented letters their base's, glyphs moved by half the change, usWinAscent 2059 and usWinDescent 430) and
  checked in with its licence under its own `[licences]` row; other versions are as before.
- **Effects' picture sheets** (MAP-154, MAP-155; Q-2582, Q-2591): a particle or billboard whose `later_grid` isn't
  1, 1, 1 names one frame per cell of its sheet, `<sheet>_cell_<columns>x<rows>_<nn>`, cut once per sheet and grid by copying its blocks level
  by level while the cell is whole 4-texel blocks (an RGBA cell where it isn't); the sheet's own texture is left out
  where nothing uses it whole, and a cell whose levels end above 8 texels is reported. A particle's own thinning range
  goes into the effect (format version 2), far made near + 0.01 where it isn't above near. The second texture and
  shape need no report line; `later_8` has one only where its fixed tilt is set.
- **Raw marks in printed texts** (MAP-583, Q-2588): the board's asking lines and the clan's online lines name
  `{name}`, the familiar's mode `{stance}`, the four war lines `{clan}`, `{wins}` and `{losses}`; the board's results
  are empty; for 2613 the board's refusal is 15411, its asking line has the name and the class, and the stall's busy
  line is the profile's own. A conversion fails if a printed string still holds a `%s`, `%d` or `%u`.
- **The king's and the castle's windows are centred** (MAP-636, Q-2584): 20 windows get `place = "centre"` in every
  client version, and the tax rate window also `hides_others`; a window whose layout starts in the corner with no
  place or dock is named in the report.
- **Clan symbol file names** (MAP-601, Q-2586): each source's `file` is the name the symbol preview window gives, where
  it is a plain file name with that ending.
- **The later shop basket's counts** (MAP-198F, IWN-063A, Q-2583): the 14 count texts are `basket_count_0` to
  `basket_count_13`, apart from their cells, so a drop anywhere on a cell is taken and its icon fills it; where the
  engine takes `iwn.shop.basket.counts`, the basket binds them. A bound later control that shares its name with a
  control of another kind beside it is reported.
- **The later preview window's tab strip** (MAP-831): `ixc.preview.tab_layout` names `ui/co_cos_p.cslayout` where the
  package holds it, as the later clients do, else 1534's `ui_us/co_cos_p_us.cslayout`; the 26xx preview window has
  its tabs and close button again.
- **The later friends page's count** (CSC-110A, Q-2424): `friends.count_text` names `ko.social.friend_count`,
  `{count} / {max}`, added as a line of the strings file, for the later look only; the key comes out where the page
  keeps the look's layout.
- **More windows ignore Escape** (MAP-122, Q-2581): the rooms, trade, the seal, the party board's dialogs, the name
  windows and the arena lobby get `ignores_escape` in every client version that has them, so Escape no longer leaves
  a player stuck in a chat room.
- **A placed skill's point follows the cursor** (INP-066, Q-2580): `aim.follow = "cursor"` for every client version, as
  the stock client picks the ground point again only when the cursor moves; it waits until the engine declares the
  key.
- **The later revive window's lower part** (UIS-035A, Q-2578): `hud.windows.resurrection.rows.List_item.below` is
  `group_bottom`, so with fewer rows it moves up under the last shown one; it waits until the engine takes `below`.
- **Engine pin** moved to `d07e201e3` of the engine's main. With it `skills.whole_point` is declared, so every client
  version's skills file has it (SKS-050, Q-2570).
- **A placed skill's point in whole metres** (SKS-050, Q-2570): `skills.whole_point = true` for every client version, as
  the stock client sends the point without its fraction; it waits until the engine declares the key.
- **Engine pin** moved to `6b453b032` of the engine's main. With it `fam.preview` is declared, so the later familiar
  pages' model has its own view and light (FAM-032A, Q-2567).
- **Engine pin** moved to `7576fde15` of the engine's main. With it `skills.sight_ground` and `aim.cast_clears_target`
  are declared, so every client version's skills file has them (SKC-043, INP-066; Q-2563, Q-2564).
- **A placed skill's sight test** (SKC-043, Q-2563): `skills.sight_ground = false` for every client version, as the
  stock client tests a skill placed on the ground for its range only; it waits until the engine declares the key.
- **The click that places a skill** (INP-066, Q-2564): `aim.cast_clears_target = true` for every client version, as the
  stock client clears the target with it; it waits until the engine declares the key.
- **The later familiar pages' model view** (FAM-032A, Q-2567): `fam.preview` with a white light at the viewer's left
  and the world's support light kept on, for the later look only; one key for both pages, taken out only where both
  keep the look's layout. It waits until the engine declares the key.
- **The later familiar pages' model** (MAP-198F, FAM-032A, Q-2416): where the engine draws the familiar's model in an
  area, `fam.model_area` names `area_pet` for `familiar_state` and `familiar_items` and their `img_familiar` is "", with
  no picture made in the area; where a page keeps the look's layout, the look's values come back.
- **The later options page's frame-rate slider** (MAP-198F, SET-053, Q-2459): where the engine's settings take
  `max_none`, `group_option_grapic/scroll_frame` and the caption over it stay, bound as a `slider` of `video.frame_cap`
  with `positions` [30, 120] and `max_none`; without it they go as before.
- **Engine pin** moved to `4bfc0468e` of the engine's main. With it the report list's page texts are declared, so
  the list reads "1 / 1" (KOP-238, Q-2555).
- **The report list's pages** (KOP-238, Q-2555), once the engine declares them: `wkc.report.page_text` and
  `pages_text` name the strings `report.page` (`{page} /`) and `report.pages` (` {pages}`), so the list reads "1 / 1" in
  every client version.
- **The later report window** (MAP-198F): the votes line's two counts are `{yes}` and `{no}` (Q-2519), and the
  reporter's line, which lies over the subject's, is hidden (Q-2555).
- **The siege applicants window's chosen challengers** (WKC-101): `wkc.siege.chosen_text` names `{count}` like the
  applicants' line, so no printf directive is left in it.
- **Engine pin** moved to `4f8143c05` of the engine's main. With it the upgrade run's fade and the tracker's pages are
  declared, so the upgrade window's run fades its cover over 5 frames (IWN-089A, Q-2544) and the later quest tracker
  binds its fold buttons, pages and background with its `nqp.tracker` values (NQP-049A, Q-2545).
- **The later quest tracker** (MAP-198F, NQP-049A, Q-2545), once the engine declares its pages: its fold buttons, title
  button, page bar and background bind under the engine's names (`btn_line_open` `btn_list_title_open`,
  `btn_line_close` `btn_list_title_close`, `btn_line_quest` `btn_seedopen`, `bar_page` `MiniBar_Page`, `btn_page_prev`
  `btn_prevpage`, `btn_page_next` `btn_nextpage`, `text_page` `str_pagenum`, `btn_back` `btn_change`, `img_back`
  `img_bakground`), with `nqp.tracker` pages of 4, `max` 100, unfolded rows, `row_gap` 2 and 2613's colours; where the
  tracker keeps the look's layout, the look's values come back.
- **Quests without a guide row** (MAP-545, Q-2546): a quest whose helper row names no guide row (-1, or one the guide
  table lacks) is never in the guide: `shown` becomes `no_guide` and `no_journal` becomes `hidden`, so the guide lists
  no untitled quest.
- **The later inventory's search tooltip** (MAP-198F, Q-2545): `Btn_search`'s tooltip is string 43200, the title of
  the box it opens, in place of the tooltip from 2613's file.
- **The later upgrade animation's cover fade** (MAP-198F, IWN-089A, Q-2544): a service run with a cover gets
  `fade = 5` once the engine takes it; a run without a cover gets none.
- **Engine pin** moved to `1c10e7ac3` of the engine's main. With it the inventory's search is declared, so the later
  inventory keeps `Btn_search` with its box's strings and the found mark (IWN-021A, Q-2538).
- **The later friends page's rows** (MAP-198F, UIS-035A, Q-2482): `List_Friends` is the page's eleven rows as drawn,
  `base_friend0` to `base_friend10` with `strname` and the marks `icon_on`, `icon_party` and `icon_off` by the friend's
  state, and `img_choice` as the selection, instead of a list made in their place; `friends.colours` takes 2613's two
  name colours.
- **Engine pin** moved to `c733e298e` of the engine's main. With it `wkc.report.reported` is declared, so the reported
  player's box names who reported and when (MAP-649, Q-2533).
- **The later inventory's search** (MAP-198F, IWN-021A, Q-2538): once the engine declares it, `inventory` keeps
  `Btn_search` as `btn_search`, with `iwn.inventory.search_title` and `.search_text` the strings 43200 and 43201, and
  `iwn.found.*` as for `storage`; until then the button is left out as before.
- **The reported player's box** (MAP-649, Q-2533): text 11517's two `%s` are `{reporter}` and `{date}`, and
  `wkc.report.reported` names it once the engine declares the key; until then the box shows the bare charge.
- **Engine pin** moved to `e6ba60195` of the engine's main. With it the later quest guide's hint is bound (Q-2525),
  and the later stall window binds `text_total` (its `text_sell_money`) and `text_money`, both without samples, and
  keeps its `close` as the registry's `close_button` (MCH-001, LAY-040, Q-2472).
- **The later quest guide's hint** (NQP-048, Q-2525), with an engine pin that binds it: the guide's `str_text` becomes
  `text_hint`, and `quests.guide.hint.level`, `.place` and `.name` are the client's strings 44582 to 44584.
- **Built-in texts as the spec gives them**: the quest guide's page line `{page:int} / {pages:int}` (MAP-558); the
  four fixed messages `ko.extra.frozen`, `.petrified`, `.unique` and `.no_pet` with `familiars.none_worn` (MAP-500,
  MAP-751); `ko.war.commander_entry` `[{clan}][{name}]` (WAR-030).
- **Built-in fallbacks of the quest lines** (Q-2530, MAP-558): `quests.progress.kill` and `.item`
  `{name}: {done}/{count}`, `quests.guide.level` `Lv. {level:int}  Exp. {percent:int}%`, for a program that gives
  none of the stock forms.
- **The report list's command** (KOP-238, Q-2526, Q-2527): one unlisted `hud.cmd.list` row with action
  `wkc.report_list`, its word `ko.cmd.report_list` the stock program's own (`program_text`); left out, with a warning,
  where the program gives none. No key by default.
- **From the 26xx hand checks** (MAP-198F): the letter page leaves out the paper over its item slot, since a letter
  takes an item here (Q-2523); the cloak palette's file names `wkc.cloak.black_refused`, string 44692 (Q-2497).
- **The later storage search's found mark** (Q-2522): `iwn.found.frames` are the ten pictures MAP-198F now names, by
  the ids the index gives them, in place of the earlier choice.
- **Engine pin** moved to `7e4115641` of the engine's main. With it, **the later target
  bar's trail and nation emblems, and the report window's votes line** (MAP-198F): each bar keeps its trail (role 2)
  with `hud.target.trail_rate` 40 (HUD-056, Q-2514); the frame's mark square shows the nation emblem through
  `nation_marks`, the package's own two nation pictures (Q-2518); `wkc.report.votes = "text"` with string 30840, every
  row's counts hidden (WKC-081A, Q-2519).
- **The later warp list's levels line** (Q-2488, Q-2521): `warp.levels` is written with the 26xx look, in the program's
  own wording where a byte scan finds it, else as MAP-198F gives it (the 2613 program is packed).
- **Engine pin** moved to `366ad79cc` of the engine's main. With a 26xx client, for windows drawn from its files
  (MAP-198F):
  - the letter alarm keeps its group as `group_arrived`, only the sender's name on the root (CSC-131, Q-2486);
  - the letter window keeps its search, its line of help (string 12436) and the box round the entry (CSC-132, Q-2495);
  - the storage search binds `Edt_search` and `Btn_search`, the entry without its sample, and the picture over found
    icons has its ten frames and part (IWN-070A, Q-2499);
  - the cloak shop's pattern pages bind `btn_patterndown`, `btn_patternup` and `text_patternpage` (WKC-110, Q-2499);
  - `menu.close_gaps` true (CSC-102, Q-2500) and `nqp.board.class_icon_trim` 10 (NQP-071, Q-2496);
  - the quest guide's search binds 2613's controls under the engine's names (NQP-048, Q-2501);
  - the warp list shows each destination's picture and levels: `warp_looks` from the look's warp table, matched by
    name, and `nqp.warp.row_colours` (NQP-032A, Q-2488). A warp the table does not know is listed in the report.
  - `iwn.services.ko_seal.text_needed` is written (Q-2506).
  Each value is taken out again where its window keeps the look's.
- **The seal's line for an empty secret** (IWN-088, MAP-422, Q-2506): `iwn.services.ko_seal.text_needed` is string
  15112, with an engine pin that takes the key; until then it is in the report's waiting keys.
- **Later service, NPC and report windows' values** (MAP-198F), with a 26xx client, for windows drawn from its files:
  - the upgrade, seal and familiar service windows play one run of frames for both outcomes (IWN-089A, Q-2414):
    `iwn.services.<key>.run` is the file's `group_fx` with its frames in order and its cover where it has one;
  - the treasury, election, nomination and map vote windows show the NPC's name (NQP-020A, Q-2420): `nqp.npc_names`
    names their `str_npcname`, no longer left out;
  - the report window shows the selected report's votes (WKC-081A, Q-2421): `wkc.report.votes = "selected"`, the other
    rows' counts hidden and the agreement line left out; its votes line `text_yesno` is blank until the engine writes
    it (Q-2519), and its labels are reviewed captions.
  Each value is taken out again where its window keeps the look's.
- **The later target bar draws 2613's frames** (MAP-198F, HUD-052A, Q-2433): with a 26xx client the target bar takes
  column 283 of the later window table. `hud.target.frame` chooses one of its twelve frames and three bars by what is
  selected, and the table `target_frames` gives monster templates their frame from the client's monster table. The
  name text is `text_target`; each bar keeps its back and fill. Both are taken out again where the bar keeps the
  look's.
- **Engine pin** moved to `038ebc74e`, the engine's main, which has the own-answer keys (WKC-071, KOP-215, Q-2505)
  and the trade window's second coin button (IWN-083, Q-2495).
- **A player who refuses or withdraws a challenge reads nothing** (Q-2505), in every version:
  `wkc.duel.own_answer_text` and `clans.war.own_answer_text` are false; the other player still reads the answer.
- **Engine pin** moved to `95fdeb6df`, the engine's main, which has the clan battle's places (WAR-082, Q-2508).
- **A successful arena create, join or watch and a successful report vote show nothing** (Q-2509), in every version:
  `ArenaResult` and `ReportVoteResult` have `ok` rows with `show = "none"`, so the client no longer shows the `other`
  row's refusal.
- **Clan challenges only move** (KOP-237, Q-2490, Q-2508), in every version with zone 480: accepting moves the two to
  the duel's points and the other members to the stock point, where they walk to a ring (`clan_battle.mode = move`,
  `places`, `members_place`, `zones` = [480]); the battle's start shows no notice.
- **Sample texts in later windows are reported** (Q-2509, Q-2511): for each window drawn from a later client, the
  report names the visible texts that show their file text though nothing writes or names them (a binding, an entry,
  a name in `ui/settings.toml` or `wkc.toml`, or a bound button's label), unless they are the window's reviewed
  captions. The later `char_seal_info` leaves out its fifth class's three skill captions.
- **An accepted duel shows nothing** (Q-2509), in every version: `wkc.codes.DuelState` has an `ok` row with
  `show = "none"`, so the client no longer falls back to the `other` row's refusal.
- **Engine pin** moved to `531e50727`, the engine's main, which has the duel's modes (WAR-081).
- **Duels only move** (KOP-237, Q-2490), in every version with zone 480: accepting moves the two to 480's middle, where
  nobody can be struck, and they walk to a ring (`duel.mode = move`); the duel has no time limit.
- **The later inn menu's seal row** (MAP-198F, Q-2504): with the 26xx look the inn menu keeps its seal button, bound to
  the seal window with its caption as label, and the seal is turned on. In every later window, a left-out button's
  caption at the root is left out with it.
- **The later cloak shop's button labels** (MAP-198F, Q-2507): the purchase and cancel buttons take their strings. The
  report names any later window's kept button whose labels are all empty.
- **A coins line for war payments** (MAP-423, Q-2507), in every version: `iwn.money_lines.reasons` adds `war`, for a
  cloak bought, the king's payments and refunds, siege fees and event prizes.
- **The later cloak palette** (MAP-198F, Q-2497): its colour entries, button and notes now draw from the later
  layout, with their strings; the palette group stays the picture's parent, without the area over it.
- **The required level line** (MAP-198F, Q-2498): with the 26xx look, a skill outside the base tree adds the later
  skill window's level line (60 more for the master tree, 0 in the ladder forms). Other looks are unchanged.
- **Engine pin** moved to `f27e080c8`, the engine's main, which has the flying spells' keys (SKS-036, SKS-038).
- **Flying spells** (KOP-163, Q-2464, Q-2465): `skills.ground_flight_hits = "first"`, so a flying area spell that
  touches an enemy goes off there and hurts only that one, and `skill_cost` gives `at_landing` for a skill with a
  flying effect that isn't an arrow, which pays when its flight lands.
- **Party invitations in the clan battle zone** (KOP-181, Q-2492): in zone 480 both players must stand in one clan
  ring and neither in its middle, else the region refuses; in a ring they must be of one clan. The zone tests now
  come before the clan-only one.
- **The chat room's title background is hidden** (Q-2478), in every version: the stock clients hide it whenever the
  window shows.
- **A warp name in another spelling** (Q-2488): a client that spells a warp's English name otherwise takes its own
  spelling, and a warp still left with a name or notice outside ASCII fails the conversion.
- **A later client's message and nation boxes** (Q-2468): the message box draws the later file for both nations, with
  the parts for features CS has not left out and its entry authored hidden, which a prompt still shows; the nation
  confirmation box draws the same later file as the confirmation box.
- **More of a later client's samples left out** (MAP-198E item 5): the quest viewer's premium labels and page number
  (Q-2467), the party window's count (Q-2475) and the skill book's two sample texts and second reaper label (Q-2434).
  The stall's total and money are empty until the engine writes them (Q-2472).
- **A named group of pictures and unnamed texts stays** (Q-2470), as a window's background with its title: the party
  board keeps its background.
- **The later task bar's party button opens the party board** (Q-2469), as the sub task bar's does.
- **A later client's options page** (Q-2459): the helper's settings window takes a fifth page, looting, after the
  familiar's, which holds the familiar's loot count and money under their own names. The volume sliders and the UI
  scale slider with its value are bound; shadows and duplicate sound, which the page has not, stay in the settings
  window. The buttons with no setting go with the captions in their box, and the frame-rate slider with its caption
  until the engine can show "none".
- **The later shop's page texts stay as the file has them** (Q-2461), the "/" and the page count with them; the
  mall's go, its page text taking their place.
- **World maps hide the area glows no link names** (MAP-701), in every look: 2613's map has one, which lay over the
  top right of every page. The report names any glow still drawn though no link names it.
- **A later client's mall** (Q-2458): `mall` draws a second copy of the later shop's file, of its own, as a points
  shop: the purchase tab with the points beside their picture and the weight, the money picture hidden, and the
  mall's title. The sell tab, the basket's cells and counts, and the basket's controls are left out. The mall's
  bindings search the root and the tab (`mch.windows.mall`), and its balance is the number alone. Without the later
  mall, the profile and the strings stay as they were.
- **A later client's world map hides its unused cultivation page** (MAP-701, Q-1797), as the look's maps do: it lay
  over the pages before it, so every page showed the same land. The report names any world map page group that is
  drawn though no `world_map_pages` row names it, in the look's maps as in the later one.
- **The later clan window's own tab is drawn pressed** in all four states (Q-2412), as the status window draws its
  current tab.
- **A later client's shop basket** (IWN-063A, Q-2413): with an engine that declares `iwn.shop.basket`, the later
  shop keeps both its buy and its sell tab. Each tab has the carried money and the money button, the basket's 14 cells
  and their count texts take names of their own (`basket_0` to `basket_13`, each count its cell's), and `iwn.shop.basket` names the cells and each mode's group,
  tab, commit, clear, total, label and information in its own tab; the shop's bindings search the root and then
  each tab (`iwn.windows.shop.search`). The basket's nine strings are written from their
  program texts. Without the later shop, the profile and the strings stay as they were.
- **A check for statuses idle on monsters** (MAP-499, Q-2450): the report names each status without `npc_effect`
  that a damaging skill (a hostile effect over time) or the stun gives, with those skills. With MAP-499's statuses
  there are none.
- **Engine pin** moved to `1ff91199e`, the engine's main, which has the shop basket (IWN-063A) and its bindings,
  each tab's copies included.
- **A later client's war board** (WKC-001, Q-2427): `vote_board` draws the later layout by an entry of its own. Its
  nations' texts take the IDs `wkc.windows.vote_board.ids` gives the nation pictures, and texts 11901 and 11902; the
  later layout has three rows of war heroes and battle kings, and rows 3 to 8 of both are left out with "".
- **A later client's ranking board** (CSC-090A, Q-2432): the later-window step adds `ranking_board`, which the look
  has none of, centred with the later window table's column 337, and writes `rankings.board`: rankings 2 and 1
  with their titles and information, the top three, eight rows, the own place (text 43593, `{place}`)
  or the own-place control's own text without one, the change and its arrows, the scroll bar and the title chooser.
  Its labels take their program texts. With the board drawn the later task bar's rank button opens it; without it
  the button is still left out.
- **A later client's clan window** (CSC-025, Q-2425): the later-window step adds `clan_window`, which the look has
  none of, at `status`'s place with the later window table's column 273, and writes `clans.window` (five member rows,
  KOP-189's class rows with 2613's picture numbers, the online and last-login texts, the notice and the note),
  `clans.notice_max` 200 and `clans.note_max` 20 (Q-2452). Its labels take their program texts, the editors' hints
  over the empty entries are left out, and the page's fields take their names. Like the alliance window it is drawn only with `status`, and `clan` and `clan_alt` then keep the look's.
  Texts 30024, 30011 and 30010 name their printf code `{count}`.
- **Burns, poisons and stuns act on monsters** (MAP-499, Q-2450): the statuses' harm over time rows and `ko_stun`
  have `npc_effect = true`, so a burn or poison hurts a monster at each tick and a lightning spell makes it faint. The
  heals over time and the other buff types stay as they were.
- **Casts and lost targets** (SKS-036, SKS-039, Q-2436): the KO profile has `skills.weapon_at_fire = false` (a weapon
  changed during a cast doesn't end it) and `skills.auto_attack_target_lost = "fires"`.
- **Engine pin** moved to `6f99152a3`, which declares both, then to `3c976455c`, which has `alliances.window`: a 2613
  package now draws the alliance window.
- **A later client's alliance window** (CSC-052, Q-2447): with an engine that declares `alliances.window`, the
  later-window step adds `alliance_window`, which the look has none of, at `status`'s place with the later window
  table's column 274, and writes `alliances.window` (four clans of four officers, the count, the notice and its editor,
  the removal question), the officers' duties 1 and 2, four officers per clan, a notice of at most 200 bytes and the
  notice's result row. It is drawn only with `status`; otherwise both go again. With it drawn, `alliance_leader` and
  `alliance_member`, which it is shown in the stead of, keep the look's and don't hold back the rest of `status`. Texts
  30033 and 8710 name their printf codes `{count}` and `{clan}`. With today's engine the step does nothing.
- **A later client's resurrection and warp lists** are made of their own row controls (UIS-035A, Q-2408), as the
  engine now draws such lists: each row keeps its place and look in the layout, where the converter built one list
  in their stead.
- **The 2613 windows document** counts 157 of 200 windows drawing 2613's layout, with the three on newer columns.
- **The character seal's fourth slot comes back to 1534 packages' content check**: its `ids` value, 2613's fourth
  button (Q-2427), made the slot required in 1534's layout, which has three, and the check refused the package. It is
  written only while the seal draws 2613's layout.
- **A later client's quest viewer** draws its own layout, with the requirements and the rewards in sections of
  their own (NQP-044A, Q-2409); its third section and the premium tags have no counterpart and are left out.
- **The engine pin moves to 0e92b7c8**, with lists made of row controls (UIS-035A), the viewer's sections and note
  kinds chosen in the map's note editor (HLP-073A).
- **A later client's confirmation box and skill window** draw the redesigns it put in new columns of its window table
  (Q-2433, Q-2434). The skill window has eight skills to a page and one set of tabs and labels for both nations
  (Q-2444): nation 1's trees take nation 2's tab buttons, and each class shows its family's labels.
- **A later client's world map draws its own layout at every width** (Q-2445), centred, with the ten note kinds
  chosen in its note editor (HLP-073A); its message box's unbound second line is left out (Q-2448).
- **The later windows' check expands a class-dependent window for every class**, by nation, as the content check
  does; it took the creation classes only, so a master class's controls went unchecked.
- **The later task bar's "Daily Rank" button** is left out until the engine has its own ranking board (Q-2432): it
  opened the arena's ladder, which shows in one zone only.
- **2613's class pictures** (Q-2426): a client with ten class pictures numbers each nation's five, so the party
  window's and the party board's rows take the other nation's from the sixth on, and a warrior no longer shows as a
  Kurian. The seal window's fourth slot is mapped (Q-2427). With the later task bar the experience texts' own string,
  `hud.exp.value`, is CS's label "EXP:" before the percent (Q-2429); it is no longer written as a profile value, which
  the engine refuses.
- **A later client's chat, information box and task bar** (MAP-198F, Q-2400 to Q-2402):
  - The chat draws the later layout. Its controls come out of their one group, the chat room's member list and the
    rows and buttons without a channel of ours are left out, the chat moves onto the list's place, and the filter's
    rows close up; the shop row's toggle is the `stall` channel's. The chat's search path, follow rules, views and
    mouse rectangles take the later controls.
  - The information box's four tabs (All, State, Item, System) and the task bar made of parts are mapped, and turn on
    with an engine that declares HUD-109's and HUD-031A's keys; until then the tabs stay out and the bar keeps the
    look's.
  - A scroll bar's arrows and slider stay with it when the later layout names them otherwise than the look.
  - The chat's room button opens a new room and its colour button is drawn and does nothing (`hud.chat.buttons`); the
    output's text keeps its distance from the right edge (`right_offset`). The task bar's ticker runs in the shown
    state's notice text (`hud.taskbar.notices`).
- **A later client's party, shop, storage, trade, exit menu, resurrection, warp list, quest completion and helper
  windows** draw their later layouts (MAP-198F, Q-2403):
  - The party's rows come out of their groups with their numbers. Each row's art is in its area, so that an empty
    row shows nothing, and the column moves to the window's left edge without voice chat and the meter.
  - The shop buys and sells in one page: the sell tab and the basket are left out, the money picture is the money
    button and the page number is one text.
  - The other player's trade button is made of its two pictures. The exit menu is its small panel. The resurrection
    and warp choices are lists made of their rows. The helper's quest guide titles are their buttons' labels.
- **A later client's status window and its pages, and its friends list** draw their later layouts (MAP-198F, Q-2403).
  Each status tab gets a copy for the current tab, drawn with the tab's pressed picture. The friends list is made of
  its rows.
- **What a check by hand found in 2613's status pages, friends list and mail** (Q-2424): the pages drawn from the
  later layouts are placed against the later frame, from its own height, so they no longer sit below the header; the
  friends list's legend takes the client's strings and its count is empty until the engine writes it; the status
  page's level samples are left out; and the mail's received tab loses its search's line of help and the box drawn
  round the search.
- **A later client's event strips, help, stall setup, chat room, treasury, clan donations and character seal** draw
  their later layouts where only names and parts differ (MAP-198F, Q-2403): an event strip's one label goes into each
  of its button's states, the help menu's texts come out of their buttons, the stall's groups and the donations'
  scroll bar move to the root, and the seal window's slot buttons take the captions the game writes.
  The election, its nomination, the map vote and the treasury leave out the NPC's name heading until the engine writes
  it, the election also its unwritten sub-lines and impeachment list; the cloak palette leaves out its colour entries
  until the engine takes them; the castle guard's unnamed texts take the look's words on their places; and the ladder's
  title and column headings take the client's strings (Q-2420, Q-2422, Q-2423).
- **What 2613's windows show, after a check by hand** (Q-2413, Q-2415, Q-2416): the exit menu's buttons name the
  client's words; the shop's heading is empty and its points title picture is hidden in every shop; the seal window
  asks for its answer in a password entry on the name's place; the familiar windows show the familiar's picture, the
  look's size, centred in the model's area. The mail's titles and notices name the client's strings, and the clan
  page's appoint button takes the look's words. The mail's report line says that money can't be sent from it. The report
  names every Korean sample a window has, and each window of a group that keeps the look's keeps its own reason.
- **A later client's mail, party board, item services and familiar windows** draw their later layouts where nothing
  but names and parts differ (MAP-198F, Q-2403): the mail's money, the services' animation and the controls these
  layouts lack are left out; the party board's drop-down lists are made of their rows; the familiar windows' numbered
  cells take the look's names.

- **Engine pin moves to 95ac9461.** This turns on the later task bar, the information box's tabs, the chat's buttons
  and the ticker's regions, and takes in the ground aiming keys.
- **Ground aiming** (MAP-504, Q-2395 to Q-2397): `aim.marker_effects` gives each nation's ring (effects 10039 and
  10036, drawn at their own size; a row whose effect the client lacks is left out and reported), `aim.retrigger` is
  `restart` and `aim.ordinary_press` is true.
- **Engine pin moves to 45e4fdfe.** This takes in a cast's fire delay (`fire_delay`), a skill cost paid when its
  effect takes hold (`on_effect`) and the `hud.combat.missed_skills` key.
- **Status skills pay when they take hold** (KOP-163, Q-2375): `skill_cost` gives `on_effect` for a skill whose only
  type is 4 and that is aimed at one target; a cast on the caster's party, around the caster or on the ground pays at
  its fire as before.
- **A cast fires after its clip's blend** (MAP-489, KOP-098, Q-2390): `ko/cast_strike` gains `blend`, the clip's blend
  time in seconds; `skill_timing` gives it as `fire_delay` for a cast with a cast time, and an instant skill's
  `action_time` is `blend` plus the clip's span.
- **Skill values** (Q-2377, Q-2387, Q-2388): `skills.cooldown_tolerance` is 0.1 s, `skills.miss_resets_cooldown` is
  false, and `hud.combat.missed_skills` is false.

- **Ground effects rest on raised floors** (MAP-158, Q-2347): every ground board gets the CS `on_objects` flag,
  whatever the file's own, so click marks and skill circles lie on a walkable object as a character would stand.
  `ko-eval` follows: a board's height is the standing height of FXR-061A (Q-2348), the walkable surface nearest the
  terrain within 0.5 m of the effect's origin, never a roof; the file's flag keeps choosing its UVs only.

- **A later client's own in-game windows** (MAP-198E, Q-2344, Q-2345): a 2613 package draws 2613's own layout for
  each in-game window it can serve, checked against the engine's bindings with the package's profile, and keeps the
  1534 look's for the rest.
  - A window with at most six missing controls, and at least half its bindings resolving, leaves those out with
    empty `ids` values, which a second profile load confirms; one warning each.
  - `status` and its tab pages change only together, as do the world map and its width variants.
  - The inventory's destroy panel moves into the drop area, its three lines joined into one text.
  - Chat, the task bar, party, shop and storage stay the look's until their own entries.
  - The report's `look.later_windows` lists each in-game window, the layout it draws, and why one keeps the look's.
  - Only pictures and handles a window can do without are left out; a window missing a list, a row, a text the
    game writes, a filter, a money field or a button with a use keeps the look's (Q-2350).
  - Named groups, buttons, entries and progress bars that nothing binds and the look's layout lacks are left out;
    such named images, and groups of nothing but images, stay and are listed, and those the spec names go
    (Q-2351, Q-2353).
  - An unbound sample text with Hangul gets the English string its entry names, as a package string; a window with
    one that no entry names keeps the look's (Q-2351). A text inside a bound entry is the engine's, as is one under a
    bound button in the dialogue, prompt and story windows (Q-2353).
- **Quests for a later client over 1534 server data** (CONV-076, Q-2357): the quest tables are read as one set from a
  1534 client, the `--hud-client` folder by default or `--quest-client <folder>` (`none` for none), so a 2613 package
  has the 1534 server's quests again.
  - The later client's own twelve quest tables are `tables/ko/` tables only, as `later_<name>` beside the quest
    source's; without a quest source none of them is read, places included.
  - The pictures the set names come from the quest source first, then the base; the report's
    `versions.later.quests` counts both and lists those neither holds.
  - A quest item the base doesn't hold is listed once with its quests (MAP-547); the five templates given a quest
    guide by number get it only when one of their quests was converted.
  - A conversion whose server and client both hold quests, with none in the package, warns "this package has no
    quests" and says why.
- **The later HP bar and hot-key bar by entries of their own** (MAP-198F, Q-2354): a 2613 package draws both with
  2613's layouts, each only if its layout has every control the entry names; items 5 and 6 of MAP-198E follow.
  - The HP bar's level and name text becomes `text_id` and `text_level` (the level in the last 28 pixels, aligned
    right), its area an empty group, and the third row and the controls CS has no value for are left out, the bar
    shorter by the row; the minimap, zone and position bindings it lacks are left out with empty `ids` values.
  - The hot-key bar has ten slots in each of its two groups, in the profile's `slots` and `window.layouts`, and a cell
    row that gives the horizontal group's slots its counts; its lock, open and close buttons are left out.
  - The number keys 9 and 0 go to slots 9 and 10 (Q-2360). An action that held one keeps its entry without it, with
    `keys = []` when it had no other, so a player can set one; each such key is a warning naming the action. The new
    actions copy `hotkey:8`'s other fields and have the labels "Hotkey 9" and "Hotkey 10". A bar saved with eight
    slots loads into ten, slots 9 and 10 empty.
- **A 2613 package's level curve is the client's again** (MAP-259, Q-2358): the client's experience table is read at
  any integer width, so 2613's 64-bit values are no longer ignored in favour of the export's. Every 2613 package
  before this one needed 1 experience a level for levels 1 to 69.
  - A level the export holds whose client value is unusable is an error, and no level from it on is written.
  - With a later client only the export's levels are written, so the cap stays the server data's; the report's
    `level_curve.not_written` lists the client's others.
- **The later quest pop-up's labels are in its buttons** (MAP-198F, Q-2359): `str_0` and `str_1` move into
  `btn_0` and `btn_1`, a copy under each state image, so the pop-up no longer shows their sample beside the buttons.
- **Five unbound sample texts of 2613's windows are left out** (MAP-198E item 5, Q-2361): the cloak shop's pattern
  page, the election plan's text size, the quest map's title and two counts of the character seal window, which no
  binding names and which would always show their sample.
- **Low texts are single-line** (MAP-198E item 7, Q-2359): a wrapped text of a later layout lower than its font's
  size in pixels plus one becomes single-line, so the hot-key bar's page numbers and the stall boards' item lines
  show; the report's `look.later_windows` lists them by window as `single_line`.
- **A later client's nine-digit item icon numbers** (MAP-322, Q-2350): the first group takes two digits, so 2613's
  icons of such items convert; a number without a file is reported as missing.
- **The window-fit report counts bindings by path and kind** (`docs/versions/ko2613-windows.md`), which puts storage
  among the windows that fit and leaves shop three controls short.

- **A later client's own select and create windows** (MAP-198C, Q-2331): with the later select scene, a client whose
  window table names its own select and create windows (2613 does) draws those in place of the 1534 look's.
  - The select window is in groups (GST-100B): the bottom picture's two halves, the logo, the other-character arrows
    and the select panel are each placed on the viewport. It has no delete button.
  - The create window's race and class panels slide in centred on the other axis (GST-116A). A class the race
    cannot take keeps its button, disabled (GST-117A). The preview turns with the window's two turn buttons
    (GST-120A). Each stat's one label stays unbound, so it shows for a favoured stat too (Q-2341).
  - The fifth race of each nation, its two classes and the hair colour are hidden, with one warning each.
  - With an engine that does not declare these, the look's windows stay, with one warning.
- **The later select scene's slots carry their sizes** (GST-090A): each slot's scale, create place and create scale.
- **Engine pin moves to f447682e.** This takes in a profile key binding without a default key (INP-031), which the
  ten-slot hot-key bar needs, and the ground boards' standing height on raised floors (FXR-061A).
- **A later client's layout strings keep the look's text** (MAP-198E, Q-2362): a `ko.ui.` string a 2613 package would
  write empty because 2613 lacks the layout it comes from takes the 1534 look's text, so the quest choices are labelled
  again; the report's `look.strings_from_look` lists them.
- **Engine pin moves to a4b5e897.** This takes in the later select and create screen settings (GST-090A, GST-100B,
  GST-116A, GST-117A, GST-120A).

- **A later client's own login and nation windows** (MAP-198D, Q-2332): a client with the later select scene whose
  window table names its own login and nation windows (2613 does) draws those in place of the 1534 look's, each
  centred.
  - The ten login backgrounds become one animated image drawn first: 47 frames at 20 a second, each of the first
    nine three times and the last twenty.
  - The selected-row picture becomes one copy per row of the world list, bound as each row's mark. The row buttons,
    which only add a hover picture, are not converted, with one warning; the row bands stay shown (Q-2338).
  - Both introductions move into one group, shown and hidden with the world list.
  - The panels are centred, and the world list's colours are white and, for the selected row, 0xFFFFE400.
  - The client's window table is read in its own layout for this alone; a later base still registers no windows
    of its own.

- **A later client's own select scene** (MAP-191B, Q-2331, Q-2333): a client detected as a later version that ships
  `ChrSelect\Data\camera1` to `camera13` (2613 does) now gets its own select scene in place of the 1534 one, whatever
  the look source (CONV-072).
  - Four slots in a row, the same for both nations (`characters.slots` 4), in the zones of rows 10001 and 10000.
  - The 13 paths are converted once, `camera1` as the opening and the others as the 12 moves, each with `up` =
    [0, 1, 0]: the client sets the camera's up itself.
  - Each nation keeps its own spots. Slot 3's spot is moved from the preview's place to the slot's.
  - The scene lights are KOP-076's two defaults alone. The client's light files and its `<n>_*` cameras are reported
    as unused.
  - A slot's size and create place (GST-090A) wait for an engine that declares them, with one warning; the scene
    loads without them.

- **Ogg Vorbis sounds** (Q-2326, 51g §7.1): a later client's Vorbis `.ogg` files, all of 2613's sounds, are now
  decoded to PCM and staged as WAV, as an MP3 is. Before, the converter refused them as an unsupported format, and
  none of 2613's 778 sound rows had a sound (290 of them name a file the client lacks).
  - The Ogg pages and their CRCs (RFC 3533) and each stream's Vorbis identification header are checked first.
  - A chained file is decoded stream by stream and joined when every stream has one rate and channel count.
  - Two departures 2613's files show are kept, each with a warning: zero padding after the last page (177 files), and
    pages that carry on a stream after its last-page flag (2 files).
  - A file that declares more than it holds gives what it holds, with a warning when it is more than 256 frames
    short.
  - Any other Ogg stream, such as Ogg Opus, is refused with its reason.
  - Of an `.ogg` and an `.mp3` or `.wav` of one stem, the one the sound table names wins; when it names neither or
    both, the `.ogg` does (CONV-063).
- **Printf size prefixes** (Q-2321, 51g §2.3): a size prefix in a text's printf code (`I64`, `ll`, `l`, `h`) is ignored,
  so a later client's `%I64d` (a 64-bit integer, in 7 of 2613's texts, among them the experience messages) becomes
  its placeholder as `%d` does. A printf code the reader does not know stays as text, with a warning naming the
  string.
- **Engine pin moves to 7f34c0f7.** This takes in the effect format's negative `camera_pull` (Q-2314).
- **2613's skill, item, quest and NPC tables** (CONV-070, 51g §2.35A, Q-2315): a client detected as 2613 or Steam
  now reads thirteen more tables in their later layouts, and an added column is never converted.
  - The three skill tables are mapped as 1534's.
  - A skill with a value of unknown meaning (`target_kind` 8 and 35–39, `first_detail_type` 10, `weapon_family` 254,
    49 `buff_type` and 94 `class_page` values) keeps its row, name, icon and place in the skill window. It can't be
    used unless the server's row gives that value. `ko/later_unusable` lists these skills (skill, column, value), and
    `skill_check` and `skill_client_check` refuse them `not_allowed`, with no text, before any other check (Q-2317).
    The report counts them by column and value. A 1534 or earlier package gets no such table.
  - A skill aimed at the ground or around the caster whose status effect has radius 0, with no server radius for
    it, reaches no target. It loses that effect, with a warning, and is listed in `ko/later_unusable` with column
    `radius`, value 0 (Q-2318). In 1534 the server's radius (48) replaces the client's 0.
  - The items, `Mob` and `DisguiseRing` are read as 1534's.
  - The quest tables (`Quest_Helper`, `Quest_Guide`, `Quest_Monster_Exchange`, `Item_Exchange`, `NpcMopMap_Info`
    and `NPC_Shout`) are written as `tables/ko/` tables only, and nothing else is written from them. One report line
    says so.
  - The quest helper reads in either of its widths (20 or 21 columns), and either one tells the client.
- **The later plugs' tail** (51b §5.7, Q-2315): the tail after a plug's trail and effect mesh is read and checked:
  version 1 to 3, eight placements from version 2, a second set of at most 64 in version 3, finite values, nothing
  after it. Only the plug's own placement is used. The report counts the plugs with a tail and those with other
  placements (135 and 66 in 2613). These plugs were counted as unknown files before; they now convert.
- **The other power-up items of the ID change's NPC** (MAP-899A, Q-2301): quests 427 (redistribution), 451
  (mid-grade redistribution) and 450 (clan name) get an `offer_event`, as MAP-899 writes 426's, from the client's own
  talk and menu rows. Each condition is tested in order, with its own refusal in the talk window (a close choice
  only); then 427 and 451 ask which to redistribute, stats or skills, and the choice resets and takes one item, a
  refused reset taking none; 450 renames the clan. A quest or talk row the input lacks is reported and gets nothing.
- **A colour in a sun part's size** (MAP-182, Q-2310): a sun disc, glow or flare change whose size field holds more
  than 1000 (a colour some later files hold there by mistake) gets size 0, as the stock client stops drawing such a
  part, with a warning naming the change. Such a sky was refused before.
- **A zone row whose sky is missing** (MAP-180, Q-2310): in a whole client's conversion, a zones row whose sky is
  absent or refused takes the spec's fallback environment, or else the first converted environment by asset ID, with
  an error naming the row and its sky; no row names an environment the package lacks, so its zone opens.
- **26xx cell type 4 and shapes that draw nothing** (51d §3.5, Q-2303): a later client's main cell of type 4
  converts as an ordinary cell, counted in one warning per file. A placed object whose shape has no drawable part and
  no collision or climb mesh is left out, with a warning naming its index, and the rest of the placement converts; a
  standalone shape file like that is left out with a warning when nothing refers to it, and fails when something
  does. 2613's last 10 placements now convert.
- **An object effect follows its object** (MAP-135): a zone's object effects name their object by its index among
  the objects the zone keeps, so an object left out before them (one in no cell, or one that draws nothing) no longer
  shifts them onto the wrong object or past the end. An effect whose own object is left out is left out with it,
  with a warning naming both, and the zone still converts (Q-2311).
- **A standalone shape with only a collision mesh** (51d §3.5, Q-2311): a shape file with no drawable part is left
  out as Q-2303's empty shapes are, whether or not it names a collision or climb mesh: a warning when nothing refers
  to it, an error when something does.
- **A later base takes the look's windows first** (CONV-072, Q-2300): with a ko1534 look over a base detected as a
  later version, the look is converted before the base, and its windows are merged into the base right after the
  base's own files, so the controls, settings, helper, item values, clan and front-end steps see them as they do for
  the 1534 client. The look's cursors stay. Every other look still merges at the end, as before.
- **Steps skipped without a window registry are reported** (CONV-072, Q-2300): a whole client's package with no window
  registry lists, under `skipped_without_registry` in `report.json`, each step that skipped itself for want of one;
  the fonts profile is written for a later base that takes a look's windows.
- **A later base's front end** (CONV-072, Q-2300): a base detected as a later version registers no windows of its
  own, so its front-end profile was not written. It is now written, and its controls are checked against the look's
  windows once they are merged. A 2613 package with the 1534 look for both layers has its front end.
- **A 1534 look over a later base** (CONV-072, Q-2300): until later clients have layouts of their own, `--hud-client`
  and `--front-end-client` take a ko1534 client over a base detected as a later version, so that its zones can be
  walked in. The base registers no windows of its own, so the look's become its windows; the report's `versions.look`
  says both layers are ko1534's and marks `stopgap`. A 2613 package with the 1534 look and the 1534 server export
  passes `cs-server check-content`.
- **Exact class lists** (52, Q-2299): the stock server compares class codes exactly, but a converted `class`
  condition also took a class whose line it lists. Every class list written is now exact: a list is followed by the
  exclusion of the promotions it doesn't name, and a negated one becomes an `any` that takes them back. A promoted
  character who talks to the grand merchant now gets the reset menu, never an empty class window. 9 events change in
  1534's conversion and 8 in 1.264's and 1.298's. The class window's `skills.class.too_low` and `.none` (texts 1302
  and 1301) are written beside `.offer`.
- **2613 version 1 terrains and their objects** (51c §2.8, 51d §3.3, Q-2297): a later client's version 1 terrain
  stores its samples per side and tile source count XOR one constant, and its version 2 water sections their counts;
  its version 1 placement stores the object count and the last check name's length so, and its version 2 extra
  collision that name's length. Each is read plain first, so every file that read before reads the same; a masked
  count out of range is refused. All 9 such terrains and the 12 zones' objects now read.
- **Later clients' untailed tables** (CONV-060, Q-2298): a later client's table missing under its tail is read from
  the untailed file (`Connect_image.tbl` from 1861 on, the Steam client's `Quest_image.tbl`), so its portraits
  convert; the report names each stand-in once, under `versions.later.stand_ins`.
- **2145, 2613 and Steam NPC looks** (51g §2.10, Q-2298): 1534's 38 columns and a flag of unknown meaning, which is
  left out and listed in the report.
- **Later clients' tables in `convert`** (CONV-070, Q-2295): for a client detected as a later version, with no
  `--client-version`, `convert`, `build` and `import` read every table with a settled later layout in that layout, as
  the studio does; the rest of the conversion still follows `ko1534`. 1534 and earlier convert as before.
- **2145 and 2613 zone tables** (51g §2.5): the high-dynamic-range sky, the navigation mesh and 2613's unknown
  integer are left out and listed in the report.
- **2613-era terrains** (CONV-065): a version 0 terrain may hold one byte per 4 × 4 tiles after its grass mask, and
  a version 1 river or pond section a second texture name and 20 parameters per body. The reader takes the 1534
  layout first and the cell layout only when it alone reads the whole file. All 41 of the 2613 client's version 0
  terrains now read, up from 6; 1.264, 1.298 and 1534 convert as before.

## 0.1.19

- **Engine 0.1.19.** `cs-convert` is built against the Crescent Siege engine 0.1.19; pack and serve its packages with
  engine 0.1.19 or later. The package version is 0.1.19: pack it as `ko1534.base@0.1.19`. The engine ends a player's
  own skill action on movement or an auto-attack switch, ends the strike pause on a new movement mode or an attack
  command, and plays upper-body clips over the lower body.
- **Player body ranges** (KOP-110, ANI-042, Q-2291, Q-2293): `profile/anim.toml` sets `lower_range = [16, 23]`,
  `upper_range = [1, 15]` and `upper_closing = "hold"` for every client version, so players swing, flinch and guard
  on the upper body while moving, and an upper-body clip holds its end frame as it closes.
- **Warp gate names and notices in English** (52 `[[warp]]`, Q-2288, Q-2290): a warp name whose stored bytes match the
  warp text table (whole, or with a stray half character) takes its English name from the client's own texts, compared
  and written without their outer spaces, and a notice outside ASCII becomes "You will be transported to {name}.",
  with the fee for a price above 0. The table holds only hashes. A name outside ASCII that matches nothing, or whose
  English name the client's texts lack, is kept and reported with its zone and warp. On the 1534 client every warp
  name and notice is now English: 81 names and 81 notices changed, in zones 10, 20, 300, 610 to 640, 710 and 720.
- **1.264 and 1.298 text sized by the em** (KOP-030, Q-2287): those clients read a text's point size as the em and
  feed a line by the font's own cell, so their font roles take `size_basis = "em"` and `line_feed = "cell"`, with
  plain shaping and the cell clip as before. Their text was about 12% too small. A 1534 package is unchanged.

## 0.1.18

- **Engine 0.1.18.** `cs-convert` is built against the Crescent Siege engine 0.1.18; pack and serve its packages with
  engine 0.1.18 or later. The package version is 0.1.18: pack it as `ko1534.base@0.1.18`. The engine draws the older
  clients' front end in their own forms, widens the 1534 chat with its window, closes NPC menus when the player walks
  away and shows one shop title.
- **One shop title in 1.264 and 1.298** (MAP-411, IWN-062, Q-2284): when a layout the shop window shows has the
  blacksmith's, the inn's and the store's title pictures, `iwn.shop.titles` shows the blacksmith's for shop IDs
  122000–122999 and 222000–222999 and the store's for every other shop; the inn's is never shown. 1534's shop layout
  has none of them, so it gets no key.
- **Korean punctuation in client texts** (MAP-325, Q-2285): in every client table text read as Windows-1252, a byte
  pair 0xA1 or 0xA2 then 0xA1–0xBE is the cp949 sign it is (’, …, the double quotes, ▶), read left to right and each
  once, so "didn¡¯t" is written "didn’t". Texts holding cp949 letters keep their Windows-1252 reading. An item name
  whose only cp949 is such a pair is no longer taken as untranslated (MAP-673): it is written with its sign.
- **Older clients' chat keeps its size rules** (KOP-086, Q-2282): the chat that widens with its window is 1534's alone;
  an older client's chat keeps its stretch list, and its follow rules keep their left edges.
- **1.264 gets the classic login form** (MAP-198B): a client whose UI table names a login layout it does not ship is
  served by the older login layout, so its spare portal marks stay hidden there too.
- **1534's chat widens with its window** (KOP-086, Q-2282): `hud.chat.stretch` is empty, and the background, the size
  line, the chat and mouse areas, the output, the entry and its frame take the size handle's right edge
  (`right = true`; the entry and its frame with `edge = "none"`), as the stock client places them.
- **Every client version draws the select bar twice** (GST-100, Q-2275): `front.select.draws = 2`, as the stock
  1.298 and 1534 clients do. The engine's create preview defaults now match the recorded size, so nothing is written
  for it.
- **NPC menus close when the player walks away** (MAP-210, Q-2281): the four NPC menus and the NPC lists (arena,
  castle guard and admin, cloaks, treasury) close the other windows when they open and close when the player moves;
  the exit menu closes the others; the loot, class, clan, sale board, symbol, siege, tax, election, introduction,
  map vote, report check, vote board and clan point windows close when the player moves. Storage and trade are
  unchanged.
- **1.264's select scenes have the stock fog** (MAP-191A, Q-2277): scenes `ka` and `el` take
  `fog = { colour = 0xFFFFFFFF, start = 10, end = 100 }`, which the stock select view draws.
- **The select screen's information text names its fields** (MAP-197, MAP-198B): text 1201, bound as
  `front.select.info`, has `{level}`, `{class}` and `{name}` in place of its printf fields. Before, 1.264's select
  screen showed the printf fields as text. Every package rewrites it; 1.298 and 1534 do not bind it.
- **The older login's portal marks and premium line are hidden only with the classic login** (MAP-198B, Q-2265):
  a client whose login window has a layout of its own (1.298) keeps its unused older login layout as it is.
- A stock test converts the 1534, 1.298 and 1.264 clients and checks that no front-end text the profile binds keeps a
  printf field.
- **1.264's select rigs carry their weapons** (MAP-194A, Q-2261): each rig plug now converts with the mesh and
  texture it names. Before, the front end left those files out with the rest of the select folder, so no plug was
  written and a pack refused `select_rigs` for naming a plug the package lacked.
- **The older front end is written whole.** The engine declares the older front-end forms, the list and notice
  orders, the chair scenes' keys and `select_rigs`, so nothing in the front end waits any more:
  - a 1.264 package gets the classic login (`front.login.form = "classic"`, with `world_panel`, `rights` and the
    notice texts), the nation pages (`front.nation.pages`), the select corners (`front.select.form = "corners"`,
    with `info` and `empty_hint`), the world list's population order, the chair scenes `ka` and `el` with their
    camera paths and turn sound, and `tables/select_rigs.toml`;
  - a 1.298 package gets the population order and `front.notice.first_last = true`;
  - a 1534 package is unchanged: its select scenes are its zones', which take no `move_sound`.
- **The helper's guide page arrows turn its pages** (MAP-542, Q-2271): `nqp.windows.helper.ids` names `btn_up` and
  `btn_down` as `group_questguide/btn_up` and `group_questguide/btn_down`. By name the help menu's pair of the same
  names was found, so the guide's own arrows did nothing.

## 0.1.17

- **Engine 0.1.17.** `cs-convert` is built against the Crescent Siege engine 0.1.17; pack and serve its packages with
  engine 0.1.17 or later. The package version is 0.1.17: pack it as `ko1534.base@0.1.17`. The engine shows a GM
  command's answer in the chat window, every row of it, completes the first job change, and draws create as its own
  screen.
- **What a 1.264 package gets on this engine.** The create screen has its own layout (`front.create.form = "screen"`,
  `preview_area`), with its favoured stat labels and the nations' create texts. Its preview shows no character yet. The other older forms (the classic login,
  the nation pages, the select corners), the world list's and the notices' order, the chair scenes and their rigs
  wait for an engine that declares them; the report lists them as waiting, and none of them is written in part.
- **The GM answer colours** (`hud.chat.gm_reply_colour`, `hud.chat.gm_refused_colour`) are left at the engine's
  defaults: no stock source sets them.
- **The grand merchant and the Familiar Tamer offer their quests** (MAP-551, MAP-755, Q-2268): as quest givers they
  now list an unstarted quest first, and "Next" opens the reset menu or the familiar service; with no quest listed
  talking opens it at once, as before. Before, their quests were marked over their heads and never offered. A base
  class whose first job change is done gets the class window again from the grand merchant, at no cost, in place of
  the menu (Q-2269). Any other quest giver whose talk opens a menu, shop or service is reported.
- **1.264's front-end forms are written whole or not at all** (Q-2265): a form's values, and the roles that serve
  only that form, are written once the engine declares every one of them; otherwise all of them wait. The login
  anchor follows the whole form too. Roles that hold whatever the form (the stat labels, the notice windows) are
  written as before.
- **The chair scenes' turn sound** (MAP-191A, Q-2267): `move_sound` = 2501 when the client's sound table has that
  row and its file, else left out. It waits with the scenes' other new keys.
- **1.264's select rigs beside its chair scenes** (MAP-194A, Q-2261): `select_rigs` takes one row per class line from
  the stock table of joints, animation and fixed weapons (26 rows from 14 lines), with a character descriptor for each
  pair of joints and animation. A line whose files the client lacks is reported and left out. The rows wait with the
  scenes until the engine declares the table.
- **The classic login's notice texts bind the existing patterns** (MAP-198B, Q-2265): `notice_title.{k}.{n}` and
  `notice_body.{k}.{n}` take each notice window's own title and body, and are written only with `front.login.form`. An
  engine without the classic form would put several notices into one text.
- **1.264's select scenes are built from its chair shapes** (MAP-191A, Q-2260): scenes `ka` and `el` with no zone, the
  chair shape as their one object, the stock view, seats and spots, lights 0 and 1, the hover light and 1.264's clip
  order. The turns to and from the side seats are written as camera paths of 60 keys a second. The scenes use keys the
  pinned engine does not declare yet (`objects`, `light_on` and a seat's `spot_at`). Until an engine takes them they wait:
  they are not written, the report lists them, and the chair shapes are not converted.
- **1.264's front-end screens get their older forms** (MAP-198B, Q-2258 to Q-2262): an older
  window whose layout has the named controls turns on the classic login, the nation pages, the select window's corners
  with one information text, and create as its own screen, with their roles. A layout without them keeps the default
  form, and is reported. Values and roles the pinned engine does not declare wait in the report until it does.
  - The favoured stat labels are the create layout's own `img_{key}`, so a stat no longer shows coloured unless it is
    favoured.
  - The nations' `create_text` start the create screen's help text.
  - The older login's portal marks and premium line are written hidden.
- **Worlds sorted lightest first and the first notice in the last box, for 1.298** (GST-050A, Q-2263; GST-054A, Q-2264):
  `front.world_list.order = "population"`, also for an older login's list control, and `front.notice.first_last`. Both
  wait in the report until the engine declares them.
- **1.298's creation panels come in from the sides opposite to 1534's** (Q-2263): `front.create.slide.groups` has
  class and stats from the left and race from the right, with the default margins and pacing; race is still the lead.
- **The 1.298 world list's row arrows are written hidden** (GST-059, Q-2263): each `Group_ServerList_01/img_arrow{n}`,
  which the stock 1.298 client never shows.
- **1.298 draws the shared create and select windows** (MAP-198, Q-2257): a client that ships their layouts (1.298
  does) registers them in the current form, as 1534 does, although its UI table still names separate per-nation ones.
  Only a client that ships no shared layout (1.264, 1.268, 1.097) keeps the older windows. This reverses Q-2185's
  per-nation create and select windows.
- **The familiar bar starts horizontal, docked above the hotkey bar, and turns with it** (FAM-051, Q-2246):
  `fam.bar.start_layout = 1`, `start_dock = "above"`, `layout_sides` and `turn_with_hotkeys = true`.
- **The piece exchange shows a stackable item's count of 1 as it opens** (IWN-006, Q-2247): a `count_rules` row with
  `opening = true` for `item_exchange`, before the four service windows' rows.
- **Every item service that takes a fee prints the coins line** (IWN-097, Q-2249): `service` joins
  `iwn.money_lines.reasons`.
- **The engine pin moves to engine main `c06e24c3`**, which has the familiar bar's start keys, the count rows'
  `opening`, and the creation tables' reference checks (Q-2250).
- **A profile table's text that the client's text table lacks is written empty and reported**, as a profile file's already is (MAP-499A), so the engine's check of the creation tables' text columns finds every one defined.

## 0.1.16

- **Engine 0.1.16.** `cs-convert` is built against the Crescent Siege engine 0.1.16; pack and serve its packages with
  engine 0.1.16 or later. The package version is 0.1.16: pack it as `ko1534.base@0.1.16`. The engine uses up potions
  and scrolls when they are used.
- **A familiar's name plate shows its kind's name, and its items page the familiar's icon** (FMS-030, MAP-742,
  Q-2243, Q-2244). The world values set `familiars.entity_name = "template"`, and the items page maps `img_familiar`
  to the layout's `img_pet`, as the state page does.
- **The engine pin moves to engine main `cc84bb30`**, which has the familiar's name key and the items page's icon
  binding, and uses up potions and scrolls when they are used.
- **The engine pin moves to engine main `833e6b14`**, which draws the login scene's figure (MAP-172A).
- **The login scene plays its roar** (MAP-172A, MAP-202, Q-2237). `Snd\bgm_login.MP3`, which was left out as never
  played, is converted whenever the login scene is written, so the scene's sound row has its asset; it is still left
  out when there is no login scene. A roar row without its asset is reported as an error.
- **The older login scene** (MAP-172A). A client with an `Intro\` folder gets the login scene descriptor
  `profile/front/scenes/login_intro.toml`: a black backdrop, a fixed camera and view, the folder's lights, the moon
  as a screen image, the orc converted as a character with its parts and axe plug playing its first clip, and the
  sound table's roar restarting every 21.66 s. Clients detected as ko1097 to ko1268 also get `front.login.scene`; a
  missing light, moon, figure or roar is reported and left out. The engine pin moves to engine main `ffbd4eeb`, which
  draws the login scene (GST-040A).
- **The HUD preview draws the hot-key bar's start group, and the world map behind the rest** (CONV-056, Q-2226,
  Q-2227). The engine pin moves to engine main `30d27409`.
- **The HUD preview's switch note fits the studio's default window** (CONV-056, Q-2220): "as on entering the world"
  or "every HUD window".
- **The HUD preview shows the HUD as on entering the world** (CONV-056, Q-2220). Its "All windows" switch, off by
  default, shows every window of the HUD set, from the same package without converting again. The engine pin moves to
  engine main `1390edbe`.
- **The Recipe tab names the options the recipe carries** (CONV-057, Q-2219). With "Maps from" turned off, the tab no
  longer lists the loaded recipe's `server-maps`, as the saved recipe does not carry it.
- **The studio keeps its frame budget after a scan or a recipe load** (T-CONV-11). The index tab's rows for a new
  catalogue are made off the window's thread with the catalogue, and the catalogue, scans and studio state they
  replace are dropped off it too.
- **The studio takes the maps from another server source** (CONV-055, CONV-057). When the chosen server source lacks
  maps that another scanned server source of its version has, the choices tab shows "Maps from" that source. It is on
  by default, and can be changed or turned off. The recipe keeps that source and names it by `server-maps`, so a
  recipe from a `.bak` plus an export builds a hostable release with no hand edit. Loading a recipe keeps every source
  it lists, and the choice.
- **`cs-convert triage`** (CONV-084). It reads support ZIPs as data only, within bounds: an absolute or `..` path, a
  link or an entry over 64 MB is refused by name, and a ZIP over 100,000 entries or 2 GB is refused whole. Nested
  archives are listed and never opened. Each unknown, damaged or failed file becomes a key (kind, format signature and
  the reader's reason). Keys the fingerprints know, or that `seen.json` lists, are counted; each new key gets an issue
  draft with at most 64 bytes of any file. `--open` alone posts the drafts to the tracker that `CS_TRIAGE_URL` names
  (plain HTTP), skipping titles already there. `triage fixture` writes a synthetic file that keeps an entry's
  signature and layout, with every row, string and payload byte generated.
- **A checksum list beside a server source is unused** (SVD-105). `SHA256SUMS`, `MD5SUMS` and `*.sha256`, `*.md5` or
  `*.sfv` files are listed as "a checksum list, not part of the export" and never opened, so a backup's folder as
  shipped imports with nothing unknown.
- **A later client's refused tables are named as they are** (CONV-065). A table read under the client's own tail (the
  Steam client's `_st`) is reported by that file, so the inventory marks it `unknown`.
- **Every later client keeps the profile's classes** (CONV-065). The classes are written for any client detected as a
  later version, not only those whose later layouts read, so 1.705's forms keep the classes they name.
- **A later client keeps the profile's classes** (CONV-070, MAP-232). When its skill table does not read, the
  catalog's classes are still written, as its forms name them.
- **A later client's import reports what it cannot pack** (CONV-065). A table in another layout than its reader's is
  `unknown`, not damaged, and a pack refusal is named "later client, not yet packable (Steam-era milestone)" in the
  report, after which the support ZIP is offered and `import` exits 3.
- **The report shows a client's claimed build** (CONV-052). Beside the detected version stands the build the client
  says it is, when that is another, with a note that its data reads as the detected version's.
- **The `.blend`'s joint shapes draw at their size** (CONV-068, Q-2204). Each pose bone's custom shape takes scale 1
  and no offset or turn, instead of the transform Blender's glTF importer leaves (a scale near bone length ÷ 10).
- **A 1.298 look exports** (CONV-066, CONV-068, MAP-129). The Character tab's scoped run, which writes the front end
  and so the cursor map, takes the stand-in texture cursors as entries, since a preview's scope replaces the roots.
- **A bare client's import packs its stand-in cursors** (MAP-129, CONV-012). When the texture cursors stand in for an
  unreadable cursor program, they are texture roots, so a conversion without `--all` converts the textures the
  cursor map names. `import` on a client alone (1.097 to 1.506) packed nothing before.
- **Engine pinned at main `5ff37dbf`.** The event rule view's clan carries `ranking`, and events take the
  `clan_tier` action (CSS-078, NQS-022, Q-2213, Q-2215).
- **The clan verbs** (MAP-552, KOP-202, Q-2213). `CHECK_KNIGHT` is the rule `ko_clan_knight` (a clan of tier 2),
  `CHECK_CLAN_RANKING lo hi` the rule `ko_clan_ranking`, and `PROMOTE_KNIGHT` the `clan_tier` action (tier 2,
  leaving the alliance and clearing the cloak). The `clan_tier` script keeps a clan already of tier 2 or above at
  training, so a promotion isn't undone at the next recompute.
- **Engine pinned at main `d9f86820`.** Window registry entries take `centre_halves` (LAY-041, Q-2205).
- **The reset bill and the trade's count box centre by halves** (LAY-041, MAP rows 43 and 31, Q-2205), as the stock
  client places them: `centre_halves = true` on `reset_bill` and `count_dialog`.
- **Engine pinned at main `4563c92e`.** The character export keeps an `alpha`-blended part BLEND when its diffuse
  alpha is below 1 (ENG-166, Q-2203).
- **The studio's `.blend` keeps the export's alpha mode** (CONV-068, ENG-165, Q-2203). An `alpha`-noted material is
  drawn blended only when the `.glb` says BLEND; one the export wrote as OPAQUE or MASK by its texture's alpha stays
  as Blender imported it, so its back faces no longer draw over its front ones.
- **Engine pinned at main `b31e20a5`.** The studio's character export picks each alpha-blended part's glTF alpha mode
  by its texture's alpha (ENG-166, Q-2203).
- **The studio's `.blend` draws each bone as its joint** (CONV-068, Q-2204). Each armature's pose bones get a custom
  shape, a sphere at the joint and a cone to each child in the bone's own axes, since Blender draws a bone along its
  local +Y. Display only: no bone or key changes.
- **Engine pinned at main `d830e98b`.** Quest giver entries declare `list_order` and `text` (Q-2200, Q-2201), and cs-pack
  resolves event item numbers with their variants (ITM-002A, Q-2198).
- **Event item numbers keep their variants** (ITM-002A, MAP-552, Q-2198). An event's item operations and conditions
  keep an item number that resolves by ITM-001, variant included; only an unknown one is rewritten as lacking.
- **Quest giver entries carry their helper rows' talk** (MAP-545, Q-2201). Once the engine's `giver` record declares
  `text`, each entry has its row's talk as `ko.quest_talk.<n>` (none for 0), the NPC quest list's greeting as the
  stock server picks it; MAP-544's fixed talks stay the fallback.
- **Quest giver entries keep their helper rows' keys** (MAP-545, Q-2200). Once the engine's `giver` record declares
  `list_order`, each state-4 row is its own giver entry with its key as `list_order`, so an NPC's quest list follows
  the character's own row as stock does; a quest past eight entries merges same-template entries until it fits.
  Until then, a template's rows merge as before.
- **Engine pinned at main `dc70c539`.** `check-content` fails a front end any nation cannot enter, older windows by
  their own route (TST-041, Q-2194, Q-2195, Q-2196).
- **Quest item numbers keep their variants** (ITM-002A, MAP-547, Q-2198). A quest step's needs and rewards keep an
  item number that resolves by ITM-001, variant included; only an unknown one is left out and reported. On the 1534
  client this restores 524 rewards and 7 quests.
- **Engine pinned at main `fb96fb5d`.** Window registry entries take `form` (LAY-040, Q-2196).
- **Older front-end windows say so in the registry** (LAY-040, MAP-198A, Q-2196). Each window MAP-198A registers from
  an older client's own layouts has `form = "older"`, which TST-041's way in checks by the older route; every other
  entry keeps the default.
- **`EVENT_TRIGGER` starts talk only for the NPC types it names** (MAP-560, Q-2197). Every other NPC type keeps its
  type's entry event, so a ~1298-era source whose table names one type no longer silences the rest.
- **Engine pinned at main `006a1fd7`.** Event actions for parties, clans and national points (NQS-022, Q-2193).
- **The ~1298-era party, clan and loyalty verbs** (MAP-552, Q-2189, Q-2193). `ZONE_CHANGE_PARTY` and
  `ZONE_CHANGE_CLAN` teleport as `ZONE_CHANGE` does, for the party, or for the clan in the converted zones below stock
  zone 30. `ROB_ALLITEM_PARTY` empties the first carried place holding the item, for every party member.
  `CHANGE_LOYALTY` is the rule `ko_change_loyalty`: national points, or nothing in stock zone 48's converted zone.
- **The older select window sets `select_or_create`, whatever the version** (MAP-198A, TST-041, Q-2195). 1.298's
  per-nation create and select windows are back, and a front end with an older select window starts from Enter or
  its start region. The way-in check takes the older windows' route: the select window's `select_or_create`, with a
  `start_region` where the client has select scenes; the create window's name with a class and a race button.
- **The ~1298-era promotion verbs** (MAP-552, Q-2193, Q-2194). `PROMOTE_USER` runs the rule `ko_promotion_gate` on
  the promotion chain, nine generated events in the global set (one per novice class: the line's items, and money
  for the priest, taken for the next class, its talk and its quest done). `CHECK_PROMOTION_ELIGIBLE` leaves the
  condition list: the event runs the gate on a generated continuation holding its own actions. `GIVE_PROMOTION_QUEST`
  is the rule `ko_give_promotion_quest`. A promotion quest the package lacks is its variable, as other quests are.
- **Engine pinned at main `87f0ce415`.** A zone's spawn row may carry its own `talk_arg` (NQS-002, Q-2192).
- **NPC talk starts from `EVENT_TRIGGER`** (MAP-560, Q-2192). With that table read, an NPC placement's entry event
  is the row for its template's NPC type and its `TrapNumber`, when its zone's events hold it. The template talks
  `event` with the first such event, and each placement whose event differs gets its own `talk_arg` (0 for none).
  A row whose event the zone lacks is reported.
- **A front end with no way in fails the conversion** (TST-041, CONV-062, Q-2194). When the select window's
  `start`, `create`, `class` or `level`, or the create window's class, race or name group, would be unresolved, the
  conversion stops with exit 3 and names them, rather than turning them off. Older windows keep their own required
  roles (MAP-198A).
- **`EVENT_TRIGGER` is read for clients without `Quest_Helper`** (SVD-103, Q-2192). Its four columns (`nIndex`,
  `bNpcType`, `sNpcID`, `nTriggerNum`) are read from a server source when the client has no quest helper table (the
  ~1298-era clients); otherwise the table is still accepted and left unread.
- **More of the ~1298-era script verbs** (MAP-552, Q-2189), with the stock server's meanings: `CHECK_NOCLASS`
  (no class: always), `CHECK_NOEXIST_ITEM` (an item the package lacks: always), `CHECK_LOYALTY` and
  `CHECK_CLAN_GRADE` as the rules `ko_loyalty` and `ko_clan_grade`, and `GIVE_ITEM`/`ROB_ITEM` with no count (a
  non-stackable item as with count 1; a stackable one is dropped and reported). A `RUN_EVENT` of an event the zone's
  set lacks is dropped and reported. The promotion, party, clan-move and loyalty-change verbs stay dropped for now.
- **Older clients' own weight and grade texts** (MAP-499A, Q-2188). A client without texts 2603 and 4585 (1.298)
  takes its own text for each: the inventory weight line is text 6605 followed by the weight and capacity, and the
  tooltip's unique grade line is 4561. Each is reported. Other absent texts are still written empty.
- **Per-nation windows on older clients** (MAP-198, Q-2185). A v1068-era client (1.298, 1.264, 1.268, 1.097)
  loads every window from the player's nation's UI-table row, so a window whose two nation rows name different files
  is registered per nation: the older create and select windows replace the shared ones, and the message box no longer
  takes one fixed row. The front end keeps those older layouts for such a client, and an older window replaces a
  shared one only when its layouts were converted.
- **Older cloaks draw** (MAP-067, Q-2186). A cloak mesh of the older shape (1.298's 7 × 7 grid, stored top row
  first) converts with its rows reversed into the engine's bottom-first order, two fixed rows and its whole mesh at
  every character LOD. Any other shape is still skipped with its warning.
- **A client without effect 10048 takes one blood effect** (MAP-163, Q-2185): `effects.events.hit` is [10002], the
  older clients' single blood effect, and the run warns. Every client converted so far has 10048, so their output
  is unchanged.
- **Engine pinned at main `d6ba30bfb`** (engine 0.1.15 and later work). It registers `clans.symbol.cost_line`
  (CSC-084), so a conversion with server data now writes the symbol's cost line, the money-lost text (Q-2176).
- **A file `--all` carries is `converted`** (CONV-081, Q-2185). In `inventory.json`, a file nothing refers to that a
  run with `--all` writes into the release is `converted`, with why "carried by --all", no longer `unused`.
- **Backup tables follow the same rule** (CONV-081, Q-2183). A table the conversion never reads is `unused` in
  `inventory.json`, with its reason; only a table the conversion knows but refused is `unknown`, with the refusal's
  reason. So a stock server backup imports with exit 0 too.
- **An untouched stock client imports with exit 0** (CONV-081, Q-2180). A file the conversion lists as unused or never
  opens is `unused` in `inventory.json`, with what the scan found as its reason: of no kind the converter reads, or
  refused by its reader. Only a file the conversion needed and couldn't read or convert is `unknown`, `damaged` or
  `failed`, so exit 1 and the support ZIP mean something is really missing from the release.
- **Older clients' buff icons blink their own way** (HUD-044, Q-2172). Built against an engine that takes
  `hud.buffs.blink_shape`, the generated buff bar's icons blink square, as the older clients draw them: hidden for the
  first half of each period, shown for the second.
- **The support ZIP finds files in their own case.** The scan keeps paths in lower case, so on a case-sensitive
  file system the ZIP missed every unknown or damaged file whose folder or name had capitals, and listed it as gone.
  It now matches each path to the source folder in any case.
- **`import` writes `report.html`** (CONV-082, Q-2166): one static page, with no script, nothing loaded from
  elsewhere and no table rows. It has what was found, what will work (the features the release carries), what won't
  and why (grouped by reason), one thing to do per reason, coverage by area, and support.
- **`import` picks up where it left off** (CONV-080): `import-state.json` records each finished stage with its
  inputs' sizes, times and hashes. A rerun into the same folder keeps each unchanged stage and redoes everything from
  the first stage whose inputs changed.
- **The support ZIP** (CONV-083): `import --support-zip yes|no|ask` and `cs-convert support-zip <out> [--yes]`
  make `crescentsiege-support-<date>.zip`. It holds the reports, the backup's schema with row counts, and the
  unknown, damaged and failed files up to `--support-cap` (50 MB). It never holds a database file, a settings, log,
  credentials or data-export file, a server file outside its data folders, or any table row: those are listed with
  their size and hash. Source folders are written as their ids, and the same folder gives the same ZIP.
- **The clan symbol's cost line** (CSC-084, Q-2176): when an engine takes `clans.symbol.cost_line`, the KO profile
  sets it to the money-lost text, as for clan creation, so changing the symbol prints what it cost. An engine without
  the line prints none, as before.

## 0.1.15

- **Engine 0.1.15.** `cs-convert` is built against the Crescent Siege engine 0.1.15; pack and serve its packages with
  engine 0.1.15 or later. The package version is 0.1.15: pack it as `ko1534.base@0.1.15`.
- **A buff bar for clients without `co_buffer`** (MAP-156, HUD-044, Q-2172): 1.298 and the older clients draw buffs
  straight onto the screen, so their packages had no `buff_bar` window and showed no buff icons. The bar now takes a
  generated layout, `ui/ko_buff_bar.cslayout`, holding only an empty, transparent `img_bar`. Without texts 4556 and
  4590 a buff's tooltip is its skill's name. The icons blink in square halves (`hud.buffs.blink_shape = "square"`)
  once the pinned engine takes that value. Each fallback is reported once.
- **Engine pinned at main `f78a1acb5`**: the list-form login (GST-052A), start-less entry by Enter (GST-104A),
  create by nation (GST-010, Q-2158) and the other nation's race and class roles left unbound (GST-115, Q-2165).
- **Older clients' level-up effect** (MAP-163, MAP-504, Q-2170): a client whose converted effect table lacks 1534's
  level-up effects 30401 and 30402, or their effect files (1.298, 1.264, 1.097 and 1.268), binds the level-up event
  and the class change effects to the v1068 client's pair, 10012 and 10018, each reported once.
- **The "Using <skill>" line is back** (SKC-052): the own skill-use line is the optional string
  `skills.messages.using` in the skills strings, bound to text 4402 with its `{name}`. It was written as a profile
  message row, which the engine doesn't take, so the client printed nothing.
- **`import` writes `inventory.json`** (CONV-081, Q-2166): every source, file and backup table with one status
  (`converted`, `unused`, `unknown`, `damaged`, `failed` or `personal`), from the studio's scan and the conversion's
  report; backup tables carry names, typed columns and catalog row counts only. Sources after the first of each role
  are inventoried, not converted. Anything unknown, damaged or failed makes the exit code 1.
- **The familiar service window is docked right** (MAP-741, Q-2169): its row takes `dock_right`, `hides_others` and
  `hide_on_move`, placed as the upgrade window is.
- **An older client's options page binds only the controls it has** (CONV-062, Q-2155): in a client older than 1534,
  each options page, setting and command row naming a control its options layout lacks is left out and reported.
  1.453's page has no familiar page, buff-line controls, movie toggle or font-cache button; the other versions' pages
  have every control.
- **The upgrade window's confirm box is centred on the window** (IWN-088, Q-2167): `ko_upgrade` gets
  `confirm_at = "window"` where the pinned engine takes it, as the seal service does.
- **`cs-convert import`, first step** (CONV-080, Q-2166): one run converts the first client with the first server
  source into `convert/`, exactly as `convert` does, and packs it into a release in `store/`, as `cs-pack build` and
  `cs-pack release --number 1` do, with `--realm`, `--channel` and `--created`. Without `--created` the release time
  is the newest modification time among the converted sources' files, so unchanged input gives a byte-identical
  release. Every `convert` option is taken unchanged, anywhere on the command line. Exit codes: 0, 1 (unknown or
  failed parts), 2 (refused), 3 (packing failed). The inventory, `report.html`, the support ZIP and resuming follow.
- **Zones need the server's maps in the studio** (CONV-054, Q-2163): the zones feature is complete only when the
  server source holds the map of every `ZONE_INFO` zone, as the realm hosts no zone without one; until then the
  map need is listed as missing. Before, a source without maps showed zones complete.
- **A later client's refused files are unknown, not failed** (CONV-065, Q-2163): in a client detected as a later
  version without rules of its own (2145, the Steam client), a file a 1534 reader refuses is listed under the
  report's `unknown_files` and counted as `unknown` under its kind; it is no error and stops nothing. What reads is
  still converted. Conversion failures of files that did read are errors as before.
- **Unknown server files no longer stop the run** (SVD-105, Q-2163): a file in the server source that is none of the
  export's tables, maps, scripts, backups or `export.toml`, symbolic links included, is never opened; it is listed in
  the report's `server.unknown_files` and the conversion goes on. The column checks are unchanged.
- **`--server` may name a database backup file** (SVD-140, Q-2163), in the command line and in a studio build: its
  folder's maps, `quests/` and `export.toml` are read with it, and the folder's other files are neither read nor
  listed. Another file in place of the folder is refused, naming its path.
- **Untranslated monster and NPC names** (MAP-673, Q-2164): a client name in cp949 double-byte text, which the
  stock US client shows as Latin-1 garbage (1.453's monster table holds only such names), is written empty and
  reported, or as the server row's `strName` when that is plain text, as untranslated item names already are.
- **A server source that is not a folder is refused by name** (SVD-140): given a file that is not a database
  backup, or a missing folder, the message names the path and says what is wanted, where it named nothing before.
- **The 1.453 client converts as `ko1453`** (CONV-060, CONV-061, Q-2155): its own fingerprint, and eight tables
  rewritten into the 1534 layouts (cloak and item_org as 1.298's; npc, quest_npc_desc, seed_msg, set_item,
  skill_magic_main and its 198-column window table settled against 1534's on shared rows). Its windows are 1534's in
  place, with the older-HUD rules (CONV-062) for its own differences only: absent windows left out, and the controls
  its layouts lack or name otherwise mapped or turned off, each reported.
- **The 1.268 client converts as `ko1268`** (CONV-060, CONV-061, Q-2155): its own fingerprint, 1.264's table
  layouts with its 117-column window table, and 1.264's interface and front-end rules. The studio's scan reads a
  fingerprint's tables under the client's own language tail, as the converter does, so a client with `_en` tables is
  recognised there too. A rule naming a `_us` layout file applies to 1.268's `_en` layout of that name.
- **Older front-end windows are found by stem** (MAP-198A, Q-2156): a front-end window with no layout of its own
  takes the older window the client's own UI table names by stem (`co_login`, `ka_`/`el_charactercreate`,
  `ka_`/`el_characterselect`, `co_nationselect`), wherever its table holds it, not at 1534's column.
- **The texture-cursor fallback applies to a client of any version** (MAP-129, Q-2151): a client fingerprinted as
  1534 whose program's cursors can't be read takes its texture cursors with a warning, as the older clients do; without
  them it stays an error.
- **ⓒ in layout text is written as ©** (MAP-124, Q-2152): cp949 has no ©, so Korean-made text uses ⓒ (U+24D2) for it.
- **Program resource directories larger than their file data are read** (MAP-129): PE/COFF zero-fills a section past
  its file data at load, so the cursor reader reads the part of the resource directory in the file instead of
  rejecting the program, and each bound it still checks is named in its error.
- **1.097's HUD** (CONV-062, CONV-071A; Q-2142, Q-2143, Q-2144): 1.097 takes the older-HUD rules 1.298 and 1.264
  take, with its own differences (`docs/versions/ko1097.md`). Its task bar, HP bar and NPC dialogue are drawn from its
  own command bar, state bar and quest windows. Its NPC menu chooses by its text row, and its class change takes the
  first of its two specialisations. With it the 1.097 package passes `cs-server check-content`. A chat channel, status
  line or skill window control naming a control its window lacks is now turned off and reported for any older client,
  and an empty splash no longer names a left-out splash window.
- **Engine pinned at main `4e363d22f`** (HLP-064, Q-2137): the helper profile gives the world map's page list its
  row spacing at each of the map's sizes, `hlp.world_map.list_spacing = [3, 4, 8]`.
- **A first look at 1.268, 1.453 and 1.506** (`docs/versions/14xx-15xx.md`): what a plain `convert --all` of each
  does today, the tables with fewer columns than 1534's, and what reading each in full would take.
- **Every stock text a profile names is written** (MAP-499A): once all profile files are written, a `ko.text.<id>`
  any of them names that the client's text table lacks is written as the empty string and reported once. Each writer
  did this for its own texts; keys outside those lists (101 for the 1.097 client) failed the release check.
- **A rename of an item the package lacks stops** (MAP-552, Q-2067): a `name_change` naming an item the package does
  not hold converts to `stop`, as `take_item` and `give_item` do. The 1.097 client lacks the name-change item that
  the id-change offer event (MAP-899) names; its condition already never holds.
- **Spawns outside the converted terrain are left out** (MAP-255, Q-2139): a spawn whose area is not wholly inside its
  zone's converted terrain (TER-033), or whose walk path leaves it, as when one era's server data meets an older
  client's zone, is reported among the skipped spawns with its zone and its area or point, and the rest of the zone
  converts.
- **1.264 and 1.097 convert with no errors** (MAP-198A, GST-104A, GST-052A, GST-030): with the engine pinned at main
  `a4bcd1360`, their older select window selects or creates, the older login's world list is its list control, and a
  client without a splash window gets no splash.
- **The later window tables, aligned** (Q-2135): `docs/versions/later-uis-columns.tsv` gives, column by column, the
  layout stems of the 1705, 1861, 2145, 2613 and US Steam `UIs` tables beside 1534's. `steam-era.md` summarises which
  columns keep 1534's window. This is catalogue data; nothing reads it.
- **Later clients are named** (CONV-065, Q-2135): a 1705, 1861, 2145, 2613 or US Steam client matches its own
  fingerprint and its report names it (`ko1705`, `ko1861`, `ko2145`, `ko2613`, `usko-steam`), with a warning that it
  converts as ko1534 until its layouts are settled. A table in the later container is read whole to check its header.
- **A table whose column types differ no longer stops a run** (KOP-010): an item or creation table with 1534's
  column count but other column types is that table's read error, as a wrong count is, and the run goes on. A 1861
  client converts with its errors listed instead of stopping before any report.
- **Older clients' character creation** (MAP-195, Q-2133): a 1.097 or 1.264 creation row keyed by its race alone stands
  for each class 1534's rows give that race, so both clients get 1534's 15 creation rows, with a report line for
  each.
  Before, every row was dropped as an unknown race and no character could be created.
- **1.264's HUD** (CONV-062, Q-2131): a 1.264 client's HUD takes 1.298's older-HUD rules, with its own differences
  listed: no weight text in its shop and storage, no anvil menu, no sale button at the inn. An NPC menu drawn in a
  window left out is now left out with the NPC rows and choices that open it, and a menu choice whose control the
  client's menu window lacks is left out; each is reported.
- **Older front ends** (MAP-198A, Q-2129, Q-2131): a front-end window with no layout the client ships takes its
  older window (1.097 and 1.264: login, character creation and selection, nation selection), its controls bound by
  meaning and the rest turned off and reported. The older select window has no start button, so 1.097 and 1.264 each
  have one error, naming it, until the engine reads a selection region (GST-104A).
- **Doubled separators in a path resolve** (CONV-010, Q-2128): a table's reference with a repeated separator inside
  it, such as 1.097's `ui\\<name>.uif`, names the same file, as Windows file functions read it. A path that starts
  with a separator is still never the client's.
- **A placed object in no cell of its grid is left out** (CONV-060, Q-2127), with one warning per placement file;
  the stock client never draws it. A 1.097 client goes from 2 errors to 1, its front end, and 12 of its 13 zones convert.
- **Server text ends at its first NUL** (SVD-102, Q-2130): a fixed-width field holding a NUL-terminated string loses the
  terminator and whatever follows it, as it loses its trailing spaces. A 1.264 client with the 1.298 server data
  converts with no errors.
- **A 1.298 look over a 1534 client** (CONV-072 to CONV-075): `--front-end-client` and `--hud-client`, or a
  recipe's `front_end` and `hud` layers, take a 1.298 client whose windows the package draws. Its layouts and
  images replace the 1534 client's, under `ko1298/` where they differ. Its version decides what those windows show,
  and the cursors follow the HUD. The report's `versions.look` and `look` section say which windows came from where.
- **1.097: its terrain, ponds and colour maps convert, and it has no texts** (Q-2117 to Q-2120). Its headerless
  terrain's ponds take that form's fixed raises; a pond with no wave texture is left out with a report line; a
  DXT1 colour map converts as stored; and with no stock text table, every bound text is empty, with one report
  line. A 1.097 client goes from 4 errors to 2: one placement and its front end.
- **A client without the front end's intro or splash sound converts** (Q-2121): the sound is left out with a
  warning, and the front end is silent there. A 1.264 client now converts with no errors.
- **1.097: its zones are read.** Its zone table is keyed by the zone number, which becomes the zone's ID ten times
  over (Q-2114). Its placements are read as the legacy layout without their header, and a zone without a check
  name takes its terrain file's name. 6 of its 13 zones convert.
- **Another region's layout files are not converted** (Q-2115): a layout whose name carries another of the
  client's tails is listed in the report's `client_tail.layouts_unread` with its tail. A 1.097 client goes from 9
  errors to 4.
- **A client without select scenes gets no select characters either** (Q-2113): the report warns once and lists the
  rigs left out. A 1.264 client's remaining error is its missing intro sound.
- **1.097: its two damaged effect files are known defects** (CONV-063), and a known defect is now a warning when
  its file fails at conversion as well as when it fails to read. A 1.097 client goes from 11 errors to 9.
- **1.097: its terrain is read.** Its `.gtd` files are the old layout without their header, and six of the seven
  now convert; a 1.097 client goes from 16 errors to 11.
- **A client without the select scenes' zone rows gets no select scenes** (Q-2111): the front end clears to its
  backdrop, and the report warns once and lists the scenes left out. A 1.264 client's remaining error is now its
  select characters.
- **1.097: its tables are read.** Its items, item extensions, skills, character values, looks, UI table, effects
  and quest talk are rewritten into the 1534 layouts, which takes a 1.097 client from 55 errors to 16. Its zone
  table, terrain, two effect files, region layout files and front-end texts are still to come.
- **1.264: its tables and zones are read.** Its nine tables with other layouts are rewritten into the 1534 layouts,
  four of them as 1.298's, and its zones are read in the old terrain and placement layouts, as 1.298's are. A
  1.264 client now converts with one error, its character-selection scene, which needs zone rows it lacks.
- **The 1.264 and 1.097 clients are recognised** as `ko1264` and `ko1097`, from their own file sets and table
  layouts, instead of being read as an assumed 1534. Their tables are still read in the 1534 layouts, so those with
  other layouts are reported as errors until they are adapted.
- **1.298: the profile names the battle zones the server hosts.** The siege-machine and sight zone lists, the helper's
  zone lists, the party board, the world map pages and the quest headings named the battle zones by the 1534 numbers
  610 to 640. Where a battle zone became the client's ten-times zone instead (1010, 1020, 1030 or 1110), they now
  name that zone. A 1534 package is unchanged.
- **1.298: the battle zones are hosted.** A 1.298 client numbers its battle zones as the server does, so the server's
  zones 101, 102, 103 and 111 now become the client's zones 1010, 1020, 1030 and 1110, with their spawns. Before,
  they looked for the 1534 numbers 610 to 640, found none, and were left out.
- **Town guards leave the other nation's townsfolk alone.** In the neutral town and in zones 50–59, guards now only
  attack nation-less NPCs such as monsters, and the town's guards don't attack players, as on the stock server.
  Before, a guard attacked any NPC of the other nation nearby, so 1.298's town guards fought the town's NPCs.
- **1.298: monsters drop from their item groups.** When the server data has `MAKE_ITEM_GROUP`, a monster's group
  drop codes now give one item of the named group, each group a drop table of its own. Before, those codes gave
  nothing, with a warning.
- **1.298: shops have their wares.** Each shop now lists its selling group's items in the item table's own order,
  24 to a page. Before, every 1.298 shop but the eight category shops converted empty, because the 1.298 item table
  has no fixed shop slots.
- **1.298: the character frame's pages sit where the stock client draws them.** In the second nation's frame, the
  pages no longer leave a see-through strip under the tabs, and the status page is no longer 3 px to the right. The
  Quest page now sits in the frame below the tabs, as the other pages do, instead of at the screen's top-left
  corner.
- **Skills keep their weapon requirement.** A skill that needs a weapon family, such as daggers or bows, now lists
  that family's item kinds, as the 1.534 client's skill table gives them. Before, every such skill converted with an
  empty weapon list.
- **The continuance item is converted as used up on use.** The item that doubles the duration of help skills now
  carries a use count of one, as the 1.534 server uses it up, unless `--ko-continuance stock` is set. Before, it was
  converted without one.
- **More of the 1.534 client's own wording is found.** The converter now finds a text in the client's program even
  when other data runs straight into it. So the effects step of the loading screen and one character stat label now
  read as in the 1.534 client, instead of the converter's stand-in wording.

- **The client gets the combat and level settings.** The converted combat settings (the attack approach distance)
  and level settings (how the experience bar counts, the level cap) now reach the client as well as the server.
  Before, only the server had them, so the client used the engine's defaults.

- **1.298: the command bar, the character frame's tabs and more of the status page.** Every command-bar button now
  has its stock action: "Command" opens the command list, "Map" the minimap, "Trade" trades, attack toggles auto
  attack and camera changes the view. Walk and run show by the current gait, invite only when an invitation is
  possible, and disband as the party button, as in the 1.298 client. The character frame's Character, Quest and
  Friend tabs are bound, and the status page shows HP, MP, weight and race, with the main-statistic labels by class.
- **1.298: the client's own cursors.** The 1.298 program's cursors can't be read from the file, so the client's
  texture cursors are used in their place, with the stock hot spots.
- **Worn slots draw no item count.** The inventory's worn slots are written to show no count, as stock draws counts
  on bag cells only; in the 1.298 layout a worn slot and a bag cell share a count text.
- **Event scripts kept apart from the maps.** A server folder may now hold a `quests/` folder of zone event scripts
  (`quests/21.evt` for zone 21), as servers of the 1.298 era keep them. When it does, those are the zone scripts, and
  the `.evt` files under `maps/` are listed as unused instead of being read as scripts. For every script, the report
  now counts the condition and action verbs the converter has no rule for, by verb.
- **`quests/` scripts may be UTF-8.** A `quests/` script that is valid UTF-8 is read as UTF-8, as the OpenKO server
  keeps its scripts; others are read as CP949. A line with unreadable text outside a comment no longer fails the
  whole script: that line alone is left out (a condition on it never holds) and reported.
- **A `;` always starts a comment in event scripts.** Text after a `;` is no longer read as further values, even with
  no space before it, so `EVENT 7742;note` is event 7742.
- **Scripts naming missing items or quests still pack.** When a server's scripts name items or quests its tables
  don't have, as the 1.298 OpenKO scripts do, the converter now writes those conditions as never holding and those
  item gifts and takes as ending the run, each reported. Before, such a package was refused when packed.
- **1.298 NPC dialogue.** On a 1.298 client, the NPC dialogue windows are the client's own quest menu and talk
  windows, with their rows built from the menu's templates and the talk's text in pages, and scripts' `SAY` texts
  show in the talk window with OK and Back. Under an engine without those row and page settings, the windows are left
  out and listed as waiting, and a `SAY` of several pages is left out too.
- **More script verbs convert.** Event scripts' level, money and item-count checks, quest-state saves and checks,
  money takes, experience gifts, zone changes, renaming, free bag places, free skill and stat resets, the dice and
  exchange-pick checks and the stat and skill reset menu now convert; before, those checks never held and those
  actions were left out. A quest-state check of 0 now also matches a quest never started, as on the stock server.
  Quests the package lacks keep their states in character variables. After a condition that makes the stock server
  accept an event at once, the later conditions are dropped, with a warning.
- **Stat and skill totals, clan chiefs, dice and novice promotion convert.** Scripts' checks of a character's stat
  and skill totals and of clan leadership, dice rolls and promotion to the first class now call server rules in
  `profile/rules/ko_script.luau`. Before, those checks never held and those actions were left out.
- **Scripted item exchanges convert.** A script's item exchange (`RUN_EXCHANGE`) now takes its inputs and gives its
  outputs from the server's `ITEM_EXCHANGE` table, drawing as the stock server draws. Before, it was left out.
- **Coupon prompts have their rule.** A script that asks for a coupon code now gets the server rule that checks the
  answer against the realm's coupon list (`profile/rules/ko_coupon.luau`). Before, the rule was missing, so the
  server warned and the check never passed.

## 0.1.14

- **Engine 0.1.14.** `cs-convert` is built against the Crescent Siege engine 0.1.14; pack and serve its packages with
  engine 0.1.14 or later. The package version is 0.1.14: pack it as `ko1534.base@0.1.14`.
- **Tooltips use the 1.534 tooltip box.** The 1.534 tooltip layout is registered under the name the engine looks up,
  so every tooltip draws with its image and bold text, as in the 1.534 client, instead of the engine's plain box.
- **The seal window's answer field starts empty.** Its name pieces and placeholder text are converted hidden, as the
  1.534 client never shows them.
- **The seal window confirms in its own box.** With the 1.534 setup, the seal window's confirmation opens in a box of
  its own over the window, as the 1.534 client's does.
- **Hot-key slots show their tooltip.** Every filled hot-key slot shows "[name] description" on hover, as in the 1.534
  client.
- **New items take the server's durability.** With server data, an item whose server durability differs from the
  client's is made with the server's, as the stock server makes it, and the client's stays the maximum shown.
- **A repair quote can be negative, as in the 1.534 client.** An item made with a server durability above its
  maximum quotes a negative repair price, truncated toward zero as the 1.534 client computes it; it is shown and
  never sent.
- **Tips draw plain, as in the 1.534 client.** The 1.534 tips are written with no text effect on their title and lines,
  as the 1.534 client draws them.
- **Profile API 3.0.** The converted profile states profile API 3.0, the engine's version that adds the items' server
  durability, the seal window's confirmation box, the hot-key slot tooltip and the signed repair quote. Engines on
  earlier profile APIs refuse the package, so pack and serve it with an engine that implements 3.0.

## 0.1.13

- **Engine 0.1.13.** `cs-convert` is built against the Crescent Siege engine 0.1.13; pack and serve its packages with
  engine 0.1.13 or later. The package version is 0.1.13: pack it as `ko1534.base@0.1.13`.
- **Seal and familiar lines sit where the 1.534 client puts them.** A sealed character's lines and a familiar's lines
  go into an item's tooltip after its class lines, as the 1.534 client places them, and their progress and satiety
  numbers are two characters wide, as the 1.534 client prints them.
- **Information box text starts where the 1.534 client starts it.** The 1.534 setup moves the information box's
  background, message area and text control to the size handle's left edge on every layout, as the 1.534 client
  does, so its messages start one pixel further left than the layout places them.
- **Profile API 2.2.** The converted profile states profile API 2.2: 2.0 adds the items' `carry_weight` column, 2.1
  the follow rules' `left` and 2.2 the tooltip's place for seal and familiar lines and padded number formats. Engines
  on earlier profile APIs refuse the package, so pack and serve it with an engine that implements 2.2 and the spawns'
  `id_index`. Such an engine takes the carried weights, the regeneration timing, the seal information window's single
  item cell, the information box's text position, the seal and familiar tooltip lines and the spawn numbers described
  below.
- **NPC and monster ids numbered as the stock server numbers them.** With server data, each spawn from the server's
  spawn table gets the number the stock server gives its first copy (`id_index`): the stock server first counts the
  gates and levers on the map of every zone in its zone list, converted or not, in the list's stored order, then each
  spawn row's copies in the table's order, rows the conversion leaves out included. The gate and lever NPCs placed on
  the converted zones' map objects get their stock numbers too; the other NPCs placed on map objects get none, as the
  stock server makes no NPC for them. The report gives the first number, how many spawns of each kind got one, how
  many zone rows were counted and how many were not because their map was missing or did not read.
- **The seal information window shows one item, as the 1.534 client does.** With server data, the 1.534 setup draws
  every item of a sealed character into the window's ninth item cell, so only the last one shows.
- **Maps from another server source.** A server source that came without its map files, such as a database backup
  alone, can take them from another server's export or backup folder of the same client version with
  `--server-maps <folder>`: each zone takes the map of its own name from that folder, else the map that folder gives
  for the same zone number. A zone that takes a map also takes that folder's event script for the zone, when there is
  one. Only that folder's maps, event scripts and zone list are read. The report lists every zone's map and
  where it came from, warns about each map taken, and drops and reports the spawns that fall off a taken map's
  walkable ground. Without the option nothing changes.
- **More SQL Server backups read.** A backup whose catalog holds a procedure parameter with no name (such as a return
  value) now reads, and so does a table whose storage shares an extent with the file's free-space page, which falls
  every 8,088 pages in larger databases.
- **Columns the converter does not read stay unread in a backup.** A backup's table is read even when a column the
  converter does not use (one a server added, for example) holds a value stored in a way the converter cannot read:
  such columns are skipped without being decoded, and the report lists them per table under `skipped_columns`.
  The skills tables' `Description` columns are among them, so the package's server copies of those tables no
  longer carry a `description` column.
- **Regeneration timed as the stock server times it.** The server profile asks for player HP and MP recovery to tick
  only when the player's client sends something, at most every 5 seconds, with an idle client counted as sending
  every 10 seconds (`regen.check` and `regen.alive_interval`), as the stock server does.
- **Carried weight from the server's item weights.** Where the server data gives an item a different weight from the
  client's item table, the item gets that weight as `carry_weight`, the weight the server counts toward what a
  character carries; the weight shown in tooltips stays the client's. The report counts those items.

## 0.1.12

- **Engine 0.1.12.** `cs-convert` is built against the Crescent Siege engine 0.1.12; pack and serve its packages with
  engine 0.1.12 or later. The package version is 0.1.12: pack it as `ko1534.base@0.1.12`.
- **1.298 monster and NPC names.** The 1.298 client has no name tables for monsters and NPCs, so a 1.298 conversion
  with server data now names each template from its server row's `strName`; monsters and NPCs show their names in
  game. A template without a server name stays unnamed and is listed in the report. 1534 conversions are unchanged.
- **Chat and information box scroll controls.** The scroll up-button and scroll bar, which sit inside each window's
  scroll control, are named by their path in the windows' follow rules, so they move with the window's size handle
  and line up with the client's.
- **The party recruit dialog on joining.** A conversion sets the party's `join_recruit`, so a joining member's
  client opens the recruit dialog when its party first reaches two members, as the client's does.
- **A joining member's party window order.** A conversion sets the party's `join_self_first`, so a joining member's
  party window lists the leader, the member, then the rest, as the client's does.
- **Object effects start when first seen.** A conversion sets `objects.effect_clock` to `drawn`, so an object's effect
  advances only while its object is drawn, as the client's does.
- **The 1.298 experience bar.** The 1.298 status bar's experience gauge, its tenths gauge and its percentage text are
  mapped onto the HP bar's experience roles, so they show the character's experience as in the 1.298 client.

## 0.1.11

- **Engine 0.1.11.** `cs-convert` is built against the Crescent Siege engine 0.1.11; pack and serve its packages with
  engine 0.1.11 or later. Engine 0.1.11 adds a column to the story scenes table, so a release packed with 0.1.10 tools
  does not load on it; a package from cs-convert 0.1.10 packs with the 0.1.11 tools unchanged. The package version is
  0.1.11: pack it as `ko1534.base@0.1.11`.
- **The 1.298 server list.** Each row shows its group's name in the row's own text and its first world's load in the
  row's twelve-step gauge, and the login panels are centred in the 1024 × 768 front scene, as in the 1.298 client.
- **The 1.298 game screen.** The task bar is centred at the bottom at any window size. The chat window, the
  information box and the vertical hotkey bar are anchored to the screen, keeping their 1024 × 768 positions.
- **1.298 settings.** A client without the helper window still gets the game settings' defaults; it has no in-game
  setup window, and the report says so.
- **The piece exchange window** opens centred instead of docked at the top right.
- **Quest offers.** An NPC's quest offer labels its accept and decline choices with quest menu texts 22 and 23.
- **The ID change.** Without the item, the data's own answer opens in the talk window.

## 0.1.10

- **Engine 0.1.10, and versions that match it.** From this release `cs-convert`'s version is the engine version it is
  built against, so this release follows 0.1.7 as 0.1.10; there is no 0.1.8 or 0.1.9. Pack and serve its packages
  with engine 0.1.10 or later. Engine 0.1.10 refuses an `npc_combat` table without its new `quest_portrait` column,
  which this release writes, so packages from cs-convert 0.1.7 need converting again. The package version is 0.1.10
  as well: pack it as `ko1534.base@0.1.10`.
- **Quest lists show the NPC's portrait.** The five NPC templates whose talk opens a quest list get that talk's
  portrait in `npc_combat.quest_portrait`. The profile sets `nqp.viewer.dialogue_close`, so a quest viewer dialogue
  with one choice also offers Close.
- **The ID change.** The ID-change choice in the quest data now runs the engine's `name_change` action for a character
  holding item 800032000. Without the item it shows the data's own talk 4454 with a single Close choice.
- **Money lines.** Texts 6088 and 6089 become the item window's `items.money.gained` and `items.money.lost` lines, with
  `{amount}` for the stock `%d`, and the profile sets which inventory updates show them and in which colours.
- **The war map.** The world map's and the minimap's war rows name their controls under the layouts' own groups, show
  every hidden ancestor of those controls, place the flag pictures in texels of the flag atlas, and start every area
  with owner 2.
- **Edge anchors.** A control anchored to the left or right edge keeps its layout's own x, measured from that edge,
  instead of a fixed offset.
- **Chat window and information box.** Their controls follow the window's size handle, at start and after each
  resize, as in the stock client. A client of another version drops a rule whose control it lacks.
- **Party and board class icons** for every class, base and master, with nation 2's rows first. If any of the eight
  class pictures is missing, no class icon rows are written and one warning names the missing pictures.
- **Weapon glows.** The 1534 profile's `weapon_visuals` rule reads the converted effect columns, which 0.1.6 listed as
  known. A staff with no fire, ice or lightning damage has no glow.
- **Effect bundles.** Bytes after the last field of a bundle of version 4 or above are a warning instead of a failure.
  Particle type 11 and billboard type 9 are read as type 10 and type 8 with a trailing grid, which is kept and reported
  when it isn't 1, 1, 1. A second texture or shape that isn't settled is drawn as absent and still named.
- **Studio previews.** The front-end screens have previews, and an effect preview that draws nothing shows the
  engine's reason.
- **Server folders.** When a server folder's backup or map folder is a symbolic link, the refusal now says which
  entries are links and that they should be copied in. Links are still not followed.

## 0.1.7

- **Tests on Windows.** Two tests failed on Windows in the 0.1.6 release run, both in the tests rather than the
  converter: one expected `/` in paths that Windows joins with `\`, and one wrote a file whose name has a `:`, which
  NTFS reads as a stream name. Both now build their expectations as the platform does. The headless viewport
  captures run on Windows only with `CS_CONVERT_TEST_GPU` set. The converter itself is unchanged from 0.1.6.

## 0.1.6

- **Engine 0.1.9.** `cs-convert` is built against the Crescent Siege engine 0.1.9; pack and serve its packages with
  0.1.9 or later. Engine 0.1.9 refuses a profile without the `effect_plug_left` column, which this release writes, so
  packages from cs-convert 0.1.5 need converting again.
- **Known:** the profile's `weapon_visuals` rule still falls back to the converted effect columns for every item; the
  columns it reads come in a later release.
- **The engine's `effect_plug_left` column.** The converted `items` and `item_variants` tables and their schemas
  have the engine's new `effect_plug_left` column, the effect plug an item uses in the left hand. It stays empty
  unless a mapping fills it. Pack and serve these packages with an engine that has the column.
- **Costume effect plugs.** A costume item (wear position 100 and above) now names its effect plugs on its `items`
  row: the plug ending in `_1` (the costume panel's right hand) as `effect_plug` and the one ending in `_2` (its left
  hand) as `effect_plug_left`, with `effect_plug_gated` set, so they show only while the weapon's effects are on. Its
  variants name none. A plug file the client lacks leaves its column empty without a warning, and the report's `items`
  section counts the plugs named (`costume_effect_plugs`) and the files missing (`costume_effect_plugs_missing`). In
  the 1534 client, 8 costume items name 16 plugs.
- **Studio tables and the client's own build.** Every table in the studio (sources, index, features, choices and
  the report) has columns you can resize by dragging the edge of their header, down to the width of their title. A
  double-click on the edge fits the column to its widest visible cell. The widths are kept per table in the
  workspace's `columns.toml` and restored at the next start. A table wider than its panel scrolls sideways. A path or
  name too wide for its column is shortened in the middle with `…`, keeping its start and its file or folder name,
  and hovering it shows the whole text. The client's own build, the `Files` value under `[Version]` in its
  `Server.ini`, is shown beside the detected version in the sources tab and the report view, for example
  `unknown (client says 1861), converts as ko1534`. The report's `versions` section gains `client_says`. The build
  is never used to tell the version.
- **Clients' own language tails.** Tables that hold displayed text are read with the client's own language tail,
  taken from its `UIs` table (`_us` in 1534; `_en`, `_st` or none in some other clients), so such a client's UI
  table and texts convert. `--client-tail <tail>` reads another tail. The report gains `client_tail` (the tail used,
  the tails found and whether the option gave it), and the studio's sources show the tail.
- **Layout previews without a window registry.** When a layout preview's conversion writes no window registry
  (no UI table, or one in another version's layout), the layout is shown alone in a preview-only one-window registry,
  and the status line says why; the HUD preview fails naming the same reason. A run asked for the UI table that
  writes no registry gets an error line naming the UI table looked for and what the client has instead.
- **Later clients are read and reported.** Clients from 2145 on keep whole folders in packs (`<folder>\<folder>.hdr`
  beside `<folder>\<folder>.src`). Both index forms are read, and each entry joins the client's file index and is
  read in place, never unpacked. A pack whose index fails is reported and its entries are missing; a duplicate entry,
  or one that is also a loose file, is reported and the loose file wins. Layouts of node version 3 are read: frame
  bars and Flash movies convert as plain windows of their regions, and the report names each Flash control. The
  studio's scan and, for a client of no known version, the report's `versions` section list the formats found:
  packs by form, textures by version, layouts by node version and tables by container. Version 7 textures and tables
  in the later table container (told by its magic) are recognised and reported as found and not decoded; a table in
  no container the converter reads fails on its own, reported as "table container not decoded". Such a client converts as
  1534, with the assumption reported. The report gains `packs`, and `input` gains `packed` and `unnameable_skipped`
  when they apply.
- **The 1.298 clan pages and disband button.** A 1.298 package converted with server data keeps the status
  window's clan pages. Their tabs are written in `clans.tab` with empty pressed-tab images, which the 1.298 status
  frame lacks, so the content check asks for none; `btn_clan_active` and `btn_knights_active` are listed as turned
  off in the status window. Inside the pages, the clan grade text, the member list's scroll bar and the leadership
  transfer button, which the 1.298 pages lack, are turned off and listed. The 1.298 command bar's disband button is
  now shown to a party's leader and is listed as bound, not inert. Needs an engine whose profile accepts empty
  clan-tab images and the `party_leader` button condition. See "The HUD" in `docs/versions/ko1298.md`.
- **The studio preview prepares off the window's thread.** The engine's viewport now prepares a preview package
  (zones table, caches, renderer) on a thread of its own, so making the preview's viewport no longer holds the
  window's frame; the preview shown before stays drawn meanwhile. The tool shell's frame timer logs a frame longer
  than the studio's 100 ms budget, viewport and drawing included.
- **Start positions.** The start positions in the server profile (`characters.start`) are now written as decimal
  metres. Where a 1534 character first appears doesn't change. A package converted from another client version (1.298)
  leaves the 1534 start position out, because that version's maps differ, so its new characters start at the zone's
  own start point.
- **The 1.298 front end and runtime settings.** On a 1.298 package, a front-end screen role whose control the
  1.298 layouts lack is turned off: the login screen's introduction and king texts, and the server list's marks.
  The two splash groups the 1.298 splash window lacks are left out, and the splash sound fades at the next group.
  Chat and information-box settings that name controls the 1.298 windows lack are turned off, and so are the war
  map on the minimap and its key. The report's `versions` section gains `screen_roles_off`, `splash_groups_off` and
  `settings_off`. See `docs/versions/ko1298.md`.
- **The 1.298 minimap and command bar.** The 1.298 state bar's minimap group becomes the minimap window, at the
  same place on the screen, so the minimap and its key work on a 1.298 package; the state bar no longer draws the
  group. The 1.298 command bar's walk, run and exit buttons do what their names say. Its map, options, attack,
  camera and control buttons stay inert and are listed. Mappings that rest on position alone, or on one
  image for several, are listed as weak with their evidence. The report's `versions` section gains
  `windows_from_groups`, `controls_weak`, `controls_bound` and `controls_inert`. See "The HUD" in
  `docs/versions/ko1298.md`.
- **The 1.298 HUD.** A converted 1.298 package now passes the engine's content check. The HP bar and task bar are
  drawn from the 1.298 state bar and command bar. A window the 1.298 client lacks (the minimap, world map, mail,
  buff bar, quest windows, familiar windows and others) is left out of the package, with the key bindings,
  task-bar buttons, commands and item services that open or need it. Inside a window the 1.298 client has, each
  control the bindings need is mapped onto the 1.298 control of the same meaning, or its binding is turned off
  where the 1.298 window has none. The party board is turned off, as its
  required controls have no 1.298 counterpart. A skill effect that reaches no target in the 1.298 data is left out
  of its skill with a warning. The report's `versions` section lists each change (`windows_mapped`,
  `windows_absent`, `controls_mapped`, `controls_off`, `features_off`, `effects_dropped`). A 1534 client converts exactly as before.
  See "The HUD" in `docs/versions/ko1298.md`.
- **Long text values in backups.** A text, ntext or image value stored as a tree of text records is now read when
  its root has the published layout (the root SQL Server 2005 and later write), through its intermediate records to
  its data. A root of structure type 4, as the 1.298 backup holds, is read by its layout as observed in that backup,
  only when the value has the length its root declares and every link leads into the backup; otherwise its row is
  left out with a warning. See `crates/mssql-bak/README.md`.
- **Trailing spaces.** The trailing spaces of every text value are removed before any check, whatever the column's
  type, in CSV exports and backups alike, so the two agree. A value of spaces alone is the empty string. `EVENT` rows
  whose `Exec1`–`Exec3` failed only for their padding now convert. See "CSV files" in `docs/server-export.md`.
- **The 1.298 server: spawns of move type 4.** In 1.298 server data, `K_NPCPOS` rows with `ActType` 4 or 104 are
  placed as stationary spawns, each with a warning; the 1.298 server has no movement for them. 1534 data is read as
  before.
- **The 1.298 server backup.** The stock server's `Map` folder, copied as is, holds the map files as `maps/` does
  (folder and file names match ignoring case). In a database upgraded from SQL Server 2000, pages that still name
  their table by object and index id are read as the table's, and the report counts them (`upgraded_pages`). A row
  whose large text value is stored as a tree of text records, a layout no published source the reader uses gives, is
  left out with a warning naming it; the report counts such rows per table (`rows_failed`) and reads the rest of the
  table. See `docs/versions/ko1298.md`.
- **The 1.298 client.** `cs-convert` converts the 1.298 US client as well as 1534: its models, textures, sounds,
  interface, texts and front end, into the same `ko1534.base` package under the same rules. It tells the version
  from the client's own files; `--client-version ko1298|ko1534` reads a client as another version, with a warning
  when the files disagree, and `--server-version` does the same for the server data. The report's new `versions`
  section names the versions used and the 1534 table columns a 1.298 table lacks; a 1534 client converted as before
  has no such section and converts exactly as before. The 1.298 zones' older terrain and placement layouts are read.
  The 1.298 client's damaged `fx/ice_target1_1.fxb` is a warning. Where a music file exists as both `.mp3` and
  `.wav`, the one the sound table names converts and the other is listed as unused. See "Which client versions convert" in the README and `docs/versions/ko1298.md`.
- **Format plug-ins read a `DataFile`.** `Format::read` and `read_named` take a `cs_convert::index::DataFile` (a
  client file, or a table rewritten into the 1534 layout) in place of a `std::fs::File`; it reads and seeks as a file
  does, and `len` gives its size.
- **Database backups: blocks that are not pages.** A block of a backup's database data that is not a page (a wrong
  header version, a page type no published description names, or a page out of its place in its extent) is skipped
  and never read, instead of refusing the backup. The report's `server_backup` section and `bak info` give how many
  were skipped and their offsets.
- **Unknown clients.** A client that matches neither the 1534 nor the 1.298 fingerprint converts as 1534, as before,
  and the report now warns that the version was assumed.
- **Import studio: the 1.298 client.** A scan detects a 1.298 client as `ko1298` and reads its tables in their 1.298
  layouts. The feature view judges a 1.298 client by its own windows and tables.

- **Build from a recipe.** `cs-convert build <recipe>` runs a conversion described in a small TOML file: the client
  folder, the server data, the output folder and the `convert` options. It writes exactly what `convert` writes with
  the same folders and options. Its `[options]` take any `convert` option except `client`, `server`, `out` and
  `only`, by name without the leading `--`; relative paths are relative to the recipe's folder. An unknown key, an
  unknown source id or a value `convert` refuses stops it with exit code 2 and a message naming it. See "Build from a
  recipe" in the README.
- **Pack a release from a recipe.** `cs-convert build <recipe> --pack` also packs the converted package into a release
  of the recipe's `[output]` realm and channel, in the `store` folder of the output folder: the same store as
  `cs-pack build` and `cs-pack release` with the same release number (`--number`, 1 by default) and time
  (`--created`, or `SOURCE_DATE_EPOCH`). No separate `cs-pack` program is needed for this step. It packs only a
  conversion in which no file failed: otherwise the package folder and report are written as `convert` writes them,
  nothing is packed, and `build` says so and exits with code 1.
- **Import studio window.** `cs-convert studio` opens a window to add client folders, server data folders and
  database backups, scan them with progress and cancel, browse one index of every file and table with filters and
  search, see which game features each source and the current choices supply, choose a source for each part of the
  game with the item, monster and NPC number check, and save, load and build recipes (with packing as an option). It
  never writes into a source. Previews convert only the selected file and what it refers to into the studio's
  workspace and show a layout window, the whole HUD at a chosen resolution, a model, a character with a clip, or a
  zone, in the engine's viewport. A build takes one client folder for now, and effects and front-end screens have no
  preview yet. See "Import studio" in the README.
- **The studio window never waits.** The folder and file dialog, scans (with reading and saving the scan cache and
  building the index), previews (with opening the converted package) and recipe files all run off the window's
  thread, so the window keeps drawing and answering, also while the dialog is open. A new source, chosen in the
  dialog or typed and confirmed, is scanned at once once it is found to exist; a typed path that does not exist is
  refused with a message. A scan reads and hashes several files at a time on every core, with the same results as
  before. Previews have a worker of their own: a preview starts at once, even during a scan, and the newest one asked
  for replaces one still converting (or **Cancel** stops it); while it converts, the scan uses at most two cores
  fewer than the machine has, and at least one. A frame that takes longer than 100 ms is logged.

### Fixes

- **Weapon glows that cannot load.** In the character studio, a weapon glow that the dressing cannot load (its
  effect mesh, glow descriptor or one of its bundles is missing, unreadable or empty) is listed under "What was used"
  with the asset and the reason. The weapon is still drawn, without the glow, and keeps its trail colour.
- **Untranslated item names.** An item or item extension name in the client's tables whose bytes are Korean (cp949)
  double-byte text, which the stock US client shows as Latin-1 garbage, is now written empty and listed in the
  report, one warning per item or extension. An extension that replaces its item's name then shows the base item's
  name. A base item whose name is emptied takes the server source's `strName` for that item when the server has it in
  plain text, and otherwise stays empty. Names that are valid Latin text are unchanged. In the 1534 client this affects
  279 extension names and 42 base names; 31 of those base names come from the server export.

## 0.1.5

- **Engine 0.1.5.** `cs-convert` is built against the Crescent Siege engine 0.1.5; pack and serve its packages with
  engine 0.1.5 or later.
- **Server database backups.** The `--server` folder may hold your server database's full backup (a `.bak` file of
  SQL Server 2000, or of SQL Server 2008 to 2022) in place of the CSV export, with the map files under `maps/` as
  before. `cs-convert` reads the game tables straight from it, with no database server, and converts them exactly as
  their CSV export. It decodes no other table: account, character, clan and log tables are listed in the report by
  name and row count only. Compressed, encrypted, differential, log and striped backups, backups of releases after
  2022, and tables using page or row compression are refused with a message that says what to do instead; a SQL
  Server 2005 backup is refused with the advice to restore it on a newer server and back it up again. Page checksums
  are not verified; the report counts the pages that carry one, and the guide recommends backing up `WITH CHECKSUM`.
  The report's new `server_backup` section describes the backup: its SQL Server version and date from the backup's
  header, and the database's tables.
- **HUD controls that start hidden.** The HP bar's mail icons, the chat window's filter base and knights button, the
  minimap's war map groups and war score bar, and the target bar's trailing health bars now start hidden, as in the
  stock client; the game shows them when they apply. The war score bar no longer shows under the minimap outside the
  war zone.
- **Alliance pages.** The alliance leader and member pages sit inside the character window's frame, under its tabs,
  like the clan pages, instead of at the top of the screen.
- **Quest list track box.** The quest list's check box template is converted under the name the engine looks for, so
  quest rows show their track boxes.
- **World map.** The world map's unused cultivation page is converted hidden, so it no longer draws over the map pages.
- **Monster attack range.** The converted monster table no longer sets a default attack range; every converted
  monster carries its own.

## 0.1.4

- **Carry weight.** A character's weight limit is (strength + strength from equipment) × 50, as in the stock game. It
  no longer grows with the character's level.
- **Task bar posture button.** The sit and stand buttons were swapped: a standing character now sees the sit-down
  button, and a sitting character the stand-up button.

Still built against the Crescent Siege engine 0.1.3.

## 0.1.3

- **Engine 0.1.3.** `cs-convert` is built against the Crescent Siege engine 0.1.3, and the packages it writes need
  engine 0.1.3 or later to pack and serve.
- **Beginner-helper quest.** Every conversion with server data now holds quest 50, the beginner helper. A character
  below level 30 that has never had it gets it when logging in, and it is completed at level 30. When your server
  data has no quest 50, the package holds a hidden one that stays out of the quest lists.
- **Graduation effect.** Completing the beginner-helper quest at level 30 now also plays your client's graduation
  effect on the character.
- **Logout countdown.** The logout countdown shows your client's own countdown text, with the seconds left.
- **Argument declarations.** Strings that the game server fills with values, such as the item named in an item's
  expiry and wear notices and the amount in the party level-up award, now declare their arguments, so a text can
  place them in any order. When the text in your client uses a placeholder that its declaration lacks, the string is
  written without a declaration and the report lists it.
- **README.** A realm needs your server data export, so the README converts with `--server` throughout. The quick
  start plays the result with the engine's `cs-playtest` download and no longer needs the engine source or Rust.
