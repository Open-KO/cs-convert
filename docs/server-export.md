# Server data export format

`cs-convert convert --server <folder>` reads a server data export: a folder of plain files that holds your realm's
monsters, NPCs, spawns, zones, items, skills and related tables. This page describes that folder as the converter
reads it.

`--server` is optional and advanced. Without it, `cs-convert` converts the client alone.

**Where the export comes from.** You make the export yourself, from your own server's database, with your own
tools: export each table listed below to a CSV file, copy your server's map files into `maps/`, and write
`export.toml`. This project ships no export tool and no game data, and the examples on this page are invented.

## Contents

- [The folder](#the-folder)
- [`export.toml`](#exporttoml)
- [CSV files](#csv-files)
- [Duplicate rows and `--server-choices`](#duplicate-rows-and---server-choices)
- [The `maps` folder](#the-maps-folder)
  - [Maps from another server source (`--server-maps`)](#maps-from-another-server-source---server-maps)
- [A database backup in place of the CSV files](#a-database-backup-in-place-of-the-csv-files)
- [Event rooms](#event-rooms)
- [The island war](#the-island-war)
- [The contest for a zone](#the-contest-for-a-zone)
- [The castle siege](#the-castle-siege)
- [Refused data](#refused-data)
- [Tables](#tables)
- [The rates file (`--server-rates`)](#the-rates-file---server-rates)
- [Checks, messages and exit codes](#checks-messages-and-exit-codes)

## The folder

```text
my-export/
  export.toml           the manifest
  K_MONSTER.csv         one CSV file per table
  K_NPC.csv
  ...
  maps/
    <map>.smd           the server's map files
    <zone>.evt          the server's zone event scripts
  quests/               optional: the zone event scripts, for a server that keeps them apart from its maps
    <zone>.evt
```

- `export.toml` is required.
- Each table is a file named after its table with the extension `.csv`, directly in the folder: `K_MONSTER.csv`
  for `K_MONSTER`. Letter case doesn't matter in file names, but two names that differ only in letter case are
  refused.
- The folder may hold only `export.toml`, the CSV files of the tables in [Tables](#tables) and of the tables in
  [Tables that are accepted but not read](#tables-that-are-accepted-but-not-read), and `.smd` and `.evt` files
  directly in `maps/`, and `.evt` files directly in `quests/`. Any other file, including a file in a subfolder of
  `maps/`, is refused.
- Every file must be a regular file of at most 1 GiB. Symbolic links are refused.
- `cs-convert` only reads the folder. Keep the output folder, the choices file and the rates file outside it.

## `export.toml`

A [TOML](https://toml.io) file in UTF-8. Unknown keys are refused.

| Key | Type | Required | Meaning |
| --- | --- | --- | --- |
| `format` | integer | yes | The format version. Must be `1`. |
| `encoding` | string | no | The text encoding of every CSV file: `"utf-8"` (the default), `"cp949"` or `"windows-1252"`. |
| `null` | string | no | The cell text that stands for a null value. The default is the empty string, so an empty cell is null. |
| `row_order` | string | no | `"database"` if each CSV lists its rows in the order the database returns them, `"unknown"` (the default) otherwise. See [Duplicate rows](#duplicate-rows-and---server-choices). |
| `exported` | string | no | Free text, for example when the export was made. Copied to the report as `server.exported`. |
| `timer` | table | no | The game clock's starting time, copied from your server's settings. Without it the clock starts at year 1, month 1, day 1, hour 0. |

`timer` needs all five of its keys and no others:

| Key | Type | Range | Meaning |
| --- | --- | --- | --- |
| `year` | integer | 0–4294967295 | Year. |
| `month` | integer | 0–12 | Month. |
| `date` | integer | 0–30 | Day of the month. |
| `hour` | integer | 0–23 | Hour. |
| `weather` | integer | 32-bit signed | Checked, not used. |

An example:

```toml
format = 1
encoding = "cp949"
null = "NULL"
row_order = "database"
exported = "2026-01-01, test realm"

[timer]
year = 1
month = 3
date = 12
hour = 8
weather = 1
```

## CSV files

- **Header.** The first line names the columns. Columns are matched by name, without letter case, in any order.
  Each name may appear once; an empty name is refused. A column the table needs and that has no default (marked
  "required" in [Tables](#tables)) must be present. An optional column that is absent takes its default, with one
  warning per file. A column the table doesn't use is ignored, with a warning.
- **Rows.** Every following line is one row, with as many cells as the header has names. Don't leave blank lines:
  a blank line is a row with the wrong number of cells. A line break after the last row is fine.
- **Separator and line ends.** Cells are separated by commas. Lines end with LF or CR LF.
- **Quoting.** A cell may be quoted with `"`. A quoted cell may hold commas and line breaks; a `"` inside it is
  written `""`. An unquoted cell can't hold `"`, CR or LF. Spaces are part of the cell: they are not trimmed,
  except for padding (below).
- **Encoding.** All CSV files use the manifest's `encoding`. A UTF-8 byte order mark at the start of a file is
  allowed only with `utf-8`. With `windows-1252`, the bytes 0x81, 0x8D, 0x8F, 0x90 and 0x9D are refused.
- **Null.** A cell whose text equals the manifest's `null` is null. A null cell takes the column's default; a null
  text cell without a default is empty; a null number cell without a default is an error.
- **Sizes.** A row may take at most 64 KiB, and a text cell at most 4096 bytes once decoded to UTF-8.
- **Trailing spaces.** The stock database stores some text columns at a fixed width, padded with spaces, and an
  export keeps the padding. The trailing spaces of every `text` cell are removed before any check, whatever the
  column's type in the database, as the stock server ignores the padding. A cell of spaces alone is then empty text,
  not null: only the manifest's `null` text is null.

The column types:

| Type | Format |
| --- | --- |
| `u8` | A whole number from 0 to 255. |
| `i16` | A whole number from -32768 to 32767. |
| `i32` | A whole number from -2147483648 to 2147483647. |
| `f64` | A decimal number with `.` as the decimal point, for example `1.25` or `0.5`. An exponent (`1e3`) is allowed; infinity and NaN are not. |
| `text` | Any text in the file's encoding, at most 4096 bytes in UTF-8. |

Whole numbers are written in decimal with an optional `+` or `-` sign: no spaces, no decimal point and no
thousands separators. A cell that doesn't fit its column's type is an error, and the row is skipped.

An invented example, part of a `LEVEL_UP.csv`:

```text
level,Exp
1,100
2,250
3,600
```

## Duplicate rows and `--server-choices`

Most tables have a key: one or two columns that name a row (see each table's **Key**). When several rows have the
same key, the converter keeps one and drops the others:

- Rows that are identical in every column the converter reads are counted, without a warning.
- Otherwise it keeps the first of them in the file, and warns for each dropped row with the line numbers and the
  columns that differ: `duplicate key [7]: kept line 12, dropped line 40; differing columns: sLevel`.
- With `row_order = "unknown"`, a second warning says the choice may differ from your server's
  (`duplicate key [7]: choice may differ from the stock server`).

Only rows whose values pass the checks take part: a row with an error is skipped before duplicates are compared.

To keep another row, give `--server-choices <file>`: a TOML file, outside the export folder, with a `choices`
array. Each entry names a table, a key and the line on which the row to keep starts (2 or more, as in the
warnings):

```toml
choices = [
  { table = "K_MONSTER", key = 7, line = 40 },
  { table = "EVENT", key = [901, 5], line = 9 },
]
```

- `table` is the table name, in any letter case. `key` is an integer, or a pair of integers for a table with a
  two-column key.
- A table and key may be named once.
- Each entry must name one of the duplicate rows of that key. An entry that names no duplicate stops the run
  (`<file>: K_MONSTER key [7] line 40 names no duplicate`).

## The `maps` folder

`maps/` holds your server's own map files, unchanged. Only files directly in `maps/` with the extension `.smd` or
`.evt` (in any letter case) are accepted.

- **`.smd` files** are the server's zone maps. Each `ZONE_INFO` row names its map in `strZoneName`; the name is
  compared without letter case and without trailing spaces. A map that no zone names is still checked, and listed
  in the report as unused. The converter takes the map's tiles (for warp areas), objects, home respawn areas and
  warp lists from it; for ground height and collision it uses the client's terrain.
- **`.evt` files** are the server's zone event scripts, named after the zone number: `901.evt` for zone 901. They
  become the zone's events. A script whose name is not a zone number in `ZONE_INFO` is listed in the report as
  unused.

The checks, at the level the converter reads these files:

| File | Checks |
| --- | --- |
| `.smd` | At most 64 MiB. The grid size is at least 1 and the grid unit is a positive number; the map's width and length equal (grid size − 1) × grid unit. Counts fit the remaining bytes, numbers are finite, collision faces point at existing vertices, warp names and texts end with a NUL byte, and no bytes follow the warp list. Text is CP949. |
| `.evt` | At most 16 MiB, CP949 text, lines of at most 4096 bytes. Lines starting with `;` or `/` are comments, and a `;` anywhere else starts a comment that runs to the end of the line, with or without a space before it (`EVENT 7742;note` is event 7742). Each `EVENT <number>` starts an event that `END` closes, with `A` (condition) and `E` (action) lines between them. An `EVENT` inside an open event, a repeated event number, or an `A`, `E` or `END` line outside an event fails the file. |

A map file that fails is listed in the report under `server.zones.failed_maps` with its reason, for example
`SMD check failed: 12 trailing bytes at offset 4096` or `EVT check failed: line 7: duplicate EVENT number 3`.
The zones that use a failed `.smd` are not converted, and their spawns and events are skipped. A failed `.evt`
gives its zone no events. The run goes on in both cases.

### Event scripts kept apart from the maps (`quests/`)

Some servers of the 1.298 era keep the game server's zone event scripts in a folder of their own (`QUESTS`), and the
`.evt` files in their map folder are the AI server's room events, in another format. Give such a server's scripts in
a `quests/` folder beside `maps/`, in an export or a backup folder alike: `quests/21.evt` for zone 21. Only files
directly in `quests/` with the extension `.evt` (in any letter case) are accepted.

A `quests/` script that is valid UTF-8 (with or without a byte-order mark) is read as UTF-8, since some sources keep
their scripts so; any other is read as CP949, as `maps/` scripts are. Text that can't be read (an invalid byte, or the
replacement character U+FFFD) is ignored inside a comment. Outside one it makes its line unreadable, which doesn't
fail the file: an `A` line becomes a condition that never holds, an `E` line is left out, and an `EVENT` line leaves
out its whole event up to its `END`. Each such line is a warning with its file and line.

When `quests/` holds a script:

- each `quests/<zone>.evt` is that zone's event script, checked and converted as a `maps/` script would be;
- the `.evt` files in `maps/` are not read; each is listed in the report as unused;
- a script whose name is not a zone number in `ZONE_INFO` is listed as unused and not converted;
- a map taken from another server source (`--server-maps`, below) brings no script: the server's own `quests/`
  scripts stay, since they name its own NPCs and quests.

Without `quests/`, the scripts come from `maps/` as before.

For every converted script, wherever it comes from, the report counts the condition and action verbs the converter has
no rule for, by verb, under `server.zones.unmapped_verbs`, keyed by the script's path:

```json
{ "quests/21.evt": { "never_conditions": { "CHECK_LEVEL": 12 }, "dropped_actions": { "SAY": 3 } } }
```

A condition counted there never holds; an action counted there is left out. Each one is also a warning with its line.

On a 1.298 client, `SAY` shows its texts in the talk window, the first and then the rest as pages, with OK and Back
choices to the events it names; a `SAY` with no text is left out. Under an engine whose event format has no pages,
one with more than one page is also left out. The first field of `SELECT_MSG` is ignored there: the 1.298 server never sends it, and
the scripts hold NPC numbers in it.

A script may name an item or a quest that the converted package doesn't hold, when the server's tables are smaller
than its scripts. Such a condition (holding an item, having room for it, or a quest's state) never holds, and giving or
taking such an item ends the event's run there, as a failed action does on the stock server. Each one is a warning on
its event set, with the event and the missing id; nothing else in the event changes.

Quest states are the exception. A quest the package doesn't hold keeps its state in a character variable,
`ko.quest.<quest>`: a check of its state (`CHECK_EXIST_EVENT`, `CHECK_NOEXIST_EVENT`) reads the variable, and
`SAVE_EVENT` sets it. Each such change is also a warning.

Some verbs convert as follows:

- **Level, money and item counts.** `CHECK_LV`, `CHECK_NOAH` and `HOWMUCH_ITEM` check a range, and one whose upper
  bound is below its lower bound never holds. `HOWMUCH_ITEM` counts the bag. The stock server reads only the first bag
  place that holds the item, so the two differ for a stack split over places. A count of 2 or more of an item that
  doesn't stack never holds on the stock server, and each is a warning.
- **Quest states.** State 0 of `CHECK_EXIST_EVENT` also matches a quest the character has never started, as on the
  stock server. `CHECK_NOEXIST_EVENT` holds when the state differs, and always for a quest number outside 0–100.
  `SAVE_EVENT` sets the state.
- **Money, experience and renaming.** `ROB_NOAH` takes money and goes on when the character is short, taking nothing,
  as the stock server does. `EXP_CHANGE` gives experience, and one of 0 or less is left out. `CHANGE_NAME` renames
  the character with the stock rename scroll.
- **`ZONE_CHANGE`** moves the character to the zone and position it names, landing as the `EVENT` table's tile
  events do: at the converted zone for that number, on the ground there. Outside the zone's terrain the height is 0,
  with a warning. One to a zone that wasn't converted is left out, with a warning, and counted.
- **The reset menu.** `SKILL_POINT_DISTRIBUTE` and `STAT_POINT_DISTRIBUTE` open the skill and stat reset menu, as the
  reset NPC does.
- **`STATE_CHANGE 8`** is left out with a warning: quest 50's state already carries it. Other `STATE_CHANGE` kinds
  are left out and counted.
- **Free bag places.** `CHECK_EMPTY_SLOT n` holds with at most n empty bag places.
- **Resets.** `SKILL_POINT_FREE` and `STAT_POINT_FREE` reset the character's skill or stat points, free of charge.
- **Per-session marks.** The dice result (`CHECK_DICE`), the exchange pick (`CHECK_ITEMCHANGE_NUM`) and the COM mark
  (`EXIST_COM_EVENT`, `NOEXIST_COM_EVENT`, `SAVE_COM_EVENT`) are session variables, `session.ko.dice`,
  `session.ko.itemchange` and `session.ko.com_event`, kept only until the character next enters the world, as the
  stock server keeps them.
- **Script rules.** `CHECK_STAT_TOTAL` and `CHECK_SKILL_TOTAL` (the five creation stats plus free stat points, or
  the points on skill pages 5–8 plus free skill points, within a range), `CHECK_CHIEF` and `CHECK_NO_CHIEF` (whether
  the character leads its clan), `ROLL_DICE` (a number from 1 to n, kept for `CHECK_DICE`) and `PROMOTE_USER_NOVICE`
  (a beginner class to its first class; other classes are left as they are) call server rules. The package gets
  `profile/rules/ko_script.luau` with just the rules its scripts call; without any, the file isn't written.
- **`CHECK_PPCARD_SERIAL`** checks the answer against the coupon list, as `CHECK_EDITBOX` does.
- **Early success.** The stock server accepts an event as soon as one of these conditions holds: `CHECK_CLAN`,
  `CHECK_NO_CLAN`, `CHECK_MANNER`, `CHECK_MONSTER_CHALLENGE_TIME`, `CHECK_MONSTER_CHALLENGE_USERCOUNT`,
  `CHECK_CASTLE`, `CHECK_NO_CASTLE`, `CHECK_SKILL_TOTAL`, `CHECK_STAT_TOTAL`, `CHECK_EMPTY_SLOT`,
  `CHECK_LOYALTY_RANK`, `CHECK_LOYALTY_RANK_MONTHLY`, `CHECK_MIDDLE_STATUE_CAPTURE` or `CHECK_MIDDLE_STATUE_NOCAPTURE`.
  The conversion drops the conditions after the first of them, with a warning.

### Maps from another server source (`--server-maps`)

A server source that came without its map files, such as a database backup alone, can take them from another
server's export or backup folder of the same client version: `--server-maps <folder>`, which needs `--server`. That
folder holds its own `maps/` (or `Map/`) and its `ZONE_INFO`, as a CSV file or in its backup; it passes the same
checks of unknown and personal files as the `--server` folder, and none of its other tables is read. A folder that
holds nothing but its map folder (no `export.toml`, table or backup) is accepted too; each zone then takes a map from
it only by the name its `strZoneName` gives.

Each `ZONE_INFO` row of the server source takes, in this order:

1. the map its `strZoneName` names in its own `maps/` folder;
2. else the map of that name in the other folder;
3. else the map the other folder's `ZONE_INFO` gives for the same zone number, unless the server source's own
   folder holds a different map of that name;
4. else none: the row is kept with the warning `strZoneName names no map file; ...`, and the zone converts without
   a server map where its client zone does (see `strZoneName`).

A map taken from the other folder, by name or by zone number, must fit its zone. Each of the zone's spawn rows is
**on the grid** (its area holds a walkable tile of the map), **on a built floor** (none, but a near-level collision
face of the map, normal within 45 degrees of vertical, lies over or under one of 5 × 5 points of its area; faces wider than
200 m or reaching more than 4,000 m from the origin on an axis are bounding boxes and don't count), or **off both**:

- when more than 10 % of the rows (at least 5) are off both, or the map's grid has no walkable tile, it belongs to
  another layout of the place and is given back, with its event script: the zone converts without a server map,
  keeping its spawns;
- else the map stays, and when more than 10 % of the rows (at least 5) stand on a built floor, which the grid marks
  as blocked, only its walk grid is left out: its objects, respawn areas, warps and event areas are used, and every
  row is kept;
- in a map whose grid stays, a row on a built floor is kept where it is, and a row off both moves by whole metres
  to the nearest walkable tile or built floor within 12 m of its area's centre, or is dropped without one.

The report lists every such zone under `map_fits`, with the three counts and `kept`, `grid_left_out` or `given_back`,
and every row moved under `moved_spawns`; a map given back or a grid left out is a warning.

A map taken from the other folder is checked and converted like an own map: it becomes the zone's walk grid
(`zones/<map>.cswalk`, named after the taken file), and its warps, objects and events apply. A zone that takes a map
also takes the other folder's zone event script for the same zone number (`<zone>.evt`), when it has one, since event
areas go with their map; it replaces a script of that zone in the server source's own folder, which is then listed as
unused. A zone that keeps its own map, or has none, takes no script from the other folder, and when the server
source has a `quests/` folder no zone takes one. Each map taken, with its
script, is a warning on its `ZONE_INFO` row. A spawn in a zone whose map was taken, whose area holds no walkable tile
of that map (for example a spawn placed for another version's map, or outside the map), is dropped and listed under
`server.zones.skipped_spawns`. The other folder's own findings and unused files are not reported.

The report lists every zone's map under `server.zones.zone_maps`:

```json
{ "stock_zone": 21, "map": "zone21.smd", "source": "other_by_zone", "file": "maps/zone21_new.smd", "events": "maps/21.evt" }
```

`source` is `own`, `other_by_name`, `other_by_zone` or `none`; `file` is the map file taken, relative to the folder
it came from, and is absent for `none`; `events` is the event script taken with the map, and is absent when none
was taken. Without `--server-maps` the list is absent and nothing else changes.

## A database backup in place of the CSV files

In place of the CSV files and `export.toml`, the folder may hold your server database's **full backup**: the `.bak`
file the server's own backup tool writes, copied in unchanged. `cs-convert` reads the tables straight from it; it
needs no database server and runs none. This version reads backups of **SQL Server 2000** databases and of **SQL
Server 2008 to 2022** databases (2008 R2, 2012, 2014, 2016, 2017 and 2019 included). It doesn't read SQL Server 2005
backups: restore such a backup on a server running SQL Server 2008 to 2022 and back it up again there.

```text
my-export/
  game.bak              the full backup of your server's game database
  maps/
    <map>.smd           the server's map files, as above
    <zone>.evt
  quests/               optional, as above
    <zone>.evt
  export.toml           optional
```

- The backup goes directly in the folder; its name must end in `.bak` (letter case doesn't matter).
- A folder that holds both CSV tables and a backup is refused.
- `--server` may name the backup file itself in place of its folder. The maps, `quests/` and `export.toml` are then
  taken from the backup's folder, and the folder's other files, other backups and CSV files included, are neither
  read nor listed.
- `export.toml` is optional. Its keys have the same meaning as above, but beside a backup `encoding` defaults to
  `cp949` and `row_order` to `database`. `null` doesn't apply: a backup marks NULL itself.
- The game database is the backup that holds the table `K_MONSTER`. Other backups in the folder, such as an
  account or log database, are listed in the report by file name and are not read further than their list of
  tables. Two backups that both hold `K_MONSTER` are refused.

Each table of [Tables](#tables) is read from the backup and checked exactly as its CSV file would be. Rows come in
the database's own order. Columns are matched by name in any letter case. Text is the stored bytes, decoded with the
manifest's `encoding` (the database's collation is not trusted: stock databases declare code page 1252 and hold
cp949 text). The trailing spaces of every text value are removed before any check, as in a CSV file; only the
backup's own NULL is null. Findings name a table of a backup as
`<backup>:<TABLE>`, and a row's line is its position in the table plus one, as in a CSV file with a header line;
`--server-choices` uses these lines.

**Personal data stays in the backup.** The converter decodes records only of the tables this page lists (in
[Tables](#tables) and [Tables that are accepted but not read](#tables-that-are-accepted-but-not-read)). For every
other table it reads only the table's name, its columns and their types, and its row count; it never decodes, prints
or copies its rows.

**What is refused.** These stop the run with exit code 2, and the message names what was found and what to do:

| Found | What to do |
| --- | --- |
| A backup of SQL Server 2005 | Restore it on a server running SQL Server 2008 to 2022 and make a new full backup there, or make the CSV export. |
| A backup of a release after SQL Server 2022, or of an unknown release (the message names the release) | Make the CSV export instead. |
| A compressed backup | Make an uncompressed full backup with the server's own backup tool. |
| An encrypted backup | Make an unencrypted full backup, or the CSV export. |
| A compressed or encrypted backup in the format SQL Server 2022 writes them (the message can't tell which of the two) | Make a full backup without compression or encryption (`WITH NO_COMPRESSION`, no `ENCRYPTION` option), or the CSV export. |
| A differential or incremental backup | Make a full database backup. |
| A transaction log backup, or another backup without the database's pages | Make a full database backup. |
| One file of a backup striped over several files, or a continuation file | Make the full backup to a single file. |
| A damaged backup or table | Make a new full backup. The message names the damaged page. |

A table that this version can't read is refused as a missing table is: a required table stops the run; an optional
one is left out with a warning, and the report lists it. That covers a table that uses page or row compression or is a
columnstore (rebuild it without compression and make a new full backup, or make the CSV export), a table split into
several partitions, and a table holding a value this version can't read (for example a text or `max` value whose
pointer structure stays in its row).

**Long text values.** A long text value is stored as a tree of text records. This version follows such a tree when
its root has the layout published descriptions give (the root SQL Server 2005 and later write). A root of structure
type 4, which no published description lays out, is read by the layout observed in a real backup, only when the value
has the length its root declares and every link leads into the backup. A value whose root has another layout, or
whose tree can't be followed, leaves its row out: the report names the row (its line, and its key where the table has
one) with a warning, counts such rows per table (`rows_failed`), and reads the rest of the table. To keep every row,
restore the backup on a SQL Server and make the CSV export.

**Page checksums are not verified.** SQL Server 2005 and later can protect each page with a checksum. This version
can't verify those checksums: pages that carry one get the same structural checks as every other page, and the report
counts them for each read table. Make your backup with the server's own `BACKUP ... WITH CHECKSUM` option: the server
then checks every page's checksum as it writes the backup. A page whose structure fails makes its table fail, naming
the page.

**The transaction log is not replayed.** A backup taken while the server was running may lack the last changes
that were still only in its log. The report gives the log's size.

**The report.** `report.json` gains a `server_backup` section: the backup file, the SQL Server release and version and
the backup date (all three from the backup's own header), the log size, every table
of the database with its columns, types and row counts marked `read`, `personal` or `unknown` (the last two are never
read), the rows read, pages skipped and pages with an unverified checksum of each read table, any refused table, and
`read_trace`, the tables whose records were decoded. It never holds a row of any table.

**Columns the converter does not read.** In a read table, only the columns listed under [Tables](#tables) are decoded.
Any other column, such as one your server added or the skills tables' `Description`, is skipped by its stored length
without looking at what it holds, so a value stored in a way the converter cannot read fails neither its row nor its
table. Of an accepted table that is not read (`K_WARPINFO` and the like) no column is decoded; its rows are only
counted. Each read table's entry in the report lists these columns under `skipped_columns`, with the reason.

## Event rooms

The stock server material holds no rules for the event rooms the 1534 client shows, so the converter writes its own
(KOP-346 to KOP-353): two nation-against-nation events (event 1 in zone 84, event 2 in zone 87) and three squad events
(3 to 5, in zones 81 to 83). An event is written only when the server data places spawns in its zone; else it is left
out, with a warning. The event of zone 87 gets six stages: the bridges stand raised from the start, and each nation's
4th, 8th and 12th kill lowers that side's next bridge (the spawn rows whose `TrapNumber` is 1 to 3 for nation 1 and 4 to
6 for nation 2; in zone 87 a row's `TrapNumber` is written as `marks.stage` too, beside `marks.trap`) and moves its
respawn point on. Without kills each pair is lowered anyway after 1,200, 1,800 and 2,400 seconds of play. A boss or
scored template the zone doesn't spawn is a warning. The schedule is empty: the owner sets the times. The damage check
skips the converted zones of 81 to 84 and 87, whose monsters have low level numbers with a group's defence.

The rewards are the rule `room_event_reward`: event 1 pays 10 % of the level's experience requirement for a win and 5 %
for a loss or a draw, less above level 60 (0.5 and 0.25 points per level), without the experience gain rule; event 2
gives each winner 100 national points; a squad whose boss falls gives each member one of its proof item.

Each event's captains get a dialogue: a chain of events in the zone that spawns them, each step a menu of stock dialogue
texts whose choices lead on, join the event room (`room_event_join`, whose `room_event` names the event) or close; a
captain with quests reaches it through its list's "more" entry. A captain whose event is left out gets none; one that no
zone spawns gets none, with a warning. A squad captain's "hand in" offers its exchange to a character holding everything
it takes, and refuses anyone else. The exchange runs the stock exchange row's event; the second squad event runs one row
per base class, and two of those rows let the player pick one reward, each offered as a choice named after its item. A
row the server data lacks is left out with a warning, and a "hand in" with none of its rows only closes the dialogue.
The dialogues are events in the global event set, and each captain's `talk` and `talk_arg` lead to the first; the
exchange rows they run get their events as the scripts' do.

A spawn whose template's look is walkable (a look that is not selectable and whose character has a collision part) names
that look's surface, and its zone lists the surface once: the collision part's triangles as the character conversion
wrote them. A look whose collision part cannot be read, or has more than 4,096 triangles, gives none, with a warning.
The surface is the look's rest pose, as the bridge stands raised; a walkable look leans open by 110 degrees at 45
degrees a second (`open_lean` and `lean_speed` in its looks row).

The event panel's texts (MAP-901, `wkc.room_event`) are set per style of the events written. A squad shows its title, a
sign-up line with the count joined and the seconds left, and after the result a second title over two rows: the
program's completion line and the time the event took. The two-nation events show the squad's sign-up line, the two
scores with the time left, and the winning nation's victory line over the time taken. The lines are put together from
the client's texts; a line one of whose texts is missing is empty, so the panel leaves it out. The completion and
victory lines are the client program's own wording where the program holds it, else a neutral text.

After an event, the event loading screen shows its result pictures (MAP-902): event 1's by the winning nation, and a
squad event's by whether the squad won or lost. Each is a variant of the event loading window that names the event,
ahead of the loading variants that need no event; a pair of pictures the client lacks is left out. Event 2 gets none.

The events with their stages (`[[room_event]]` in `profile/room_events.toml`), their schedule, the damage check's
zones, the reward rule, the captains' dialogues and the walkable surfaces are written. The pinned engine declares the
rest not yet: the panel's texts (`wkc.room_event`) and the result pictures' variants (`loading.variants`) are listed
with their values under `profile.keys_waiting` in the report, and nothing is written for them until an engine release
declares them.

## The island war

War 3 is fought in zone 640 over seven monuments (KOP-229, MAP-905). Each NPC spawn of type 211 there becomes the
monument of the flag whose area (from the client's war map, MAP-634) holds it: the flag's objective row becomes a
`monument`, with the spawn's `objective` as its link and the NPC's group as its nation at the opening (1, 2, else
none). A monument in no area, or a second one in an area, stays a plain NPC and is reported. A source with no
monument, whose client has zone 640, gets the seven at their stock places, with their templates (type 211, level 80,
350,000 hp) when it has none, each reported. A zone 640 with monuments but no arrival points gets nation 1's at
stock (810, 780) and nation 2's at (236, 230); only a source with its own monuments has that reported.

War 3 lasts at most an hour. The snow war (war 2) keeps 640 only when 640 comes from server zone 111; when it comes
from server zone 64, war 2 takes server zone 69's converted zone, and is left out and reported without one.

The pinned engine declares part of this not yet: war 3's `hold_all` victory, its score of captures, the bonus for
holding all seven, the 15 minutes they must be held, the homelands' gates into it and its result line (`war.3`), and
each monument's template by owner (`war_objectives.owner_templates`) are listed with their values under
`profile.keys_waiting`.
## The contest for a zone

With zones 71 and 31 in the server data and zone 31's map in the client, the converter writes one contest (WAR-150,
KOP-355): the monument in the zone converted from 71 is broken during an assault, and the nation that breaks it may
enter the zone converted from 31 for two hours, alone for the first. Each nation arrives at its own place there. The
contest starts every day at 01:00, 05:00, 09:00, 13:00, 17:00 and 21:00, announced ten minutes before; the owner may
change or empty the schedule. Its notices are the converter's own sentences around `{contest}` and `{nation}`. The
monument's template (NPC 601) belongs to no nation.

A source that has both zones but places no monument gets NPC 601 at stock (1013, 993) and the gate, NPC 602, at
(1027, 1019) (MAP-904), each reported. A source with both zones that lacks either NPC's row gets one too: the
monument with look 30020, level 100, 700,000 hp and defence 15,000, the gate with look 30100, each named after the
contest and reported.

The gate's dialogue (NPC 602) lets in a character that may enter now and tells any other why not. The keeper's (NPC
16095, in the zone converted from 31) makes the crystal from four fragments by exchange 478, or, without that row, by
an event that takes them and gives the crystal; and, for a party that brings the crystal and three keys, takes one of
each and moves the party to stock (940, 186) in that zone (KOP-356). Each missing item has its own text. The data
closes no other way into that chamber, and the report says so in one line.

The pinned engine declares none of this yet: `[[contest]]`, its schedule `war.contest.1`, the monument's spawn
(`spawn.contest`) and the dialogues (`contest_dialogue`) are listed with their values under `profile.keys_waiting`.

## The castle siege

For a source whose castle zone (server zone 30) has its server map, the siege takes three things from the map
(MAP-906, KOP-236A). The map's object of kind 9 whose id is an NPC template of type 61 is the castle's monument: its
spawn, or a new one at the object's place, becomes war 4's monument objective, and the castle's `objective` names it;
the report says that the map, not a database row, placed it. The tiles of events 37 and 33 become `[[area]]`s of code
9037, where bases may stand (that tile 37 is meant for this is a reading, and the report says so). The largest merged
rectangle of event 35 is the owner's arrival, and of event 30 the challengers'.

The five siege modes, the mode that runs (5, open to every clan of grade 4 or lower), the base's template, the
tokens, the base field's code, the templates that change side with the monument and the arrival rectangles wait
under `profile.keys_waiting` (`castle.1`), with the schedule, Sunday at 20:00 (`war.siege.1`), and the planting
command's word and replies (`wkc.siege.plant`). The word is the converter's own, `ko.cmd.base`.

## Refused data

The export holds game data only. The converter never reads account, user, character, password or clan data, and
refuses an export that offers it:

- A file whose name is not one of the tables below, nor a map, script, backup or `export.toml`, is never opened.
  It is listed by path in the report's `server.unknown_files` and the run goes on. Tables of accounts, characters,
  clans and the like have no place in the export: they are listed there and never read.
- A column whose name contains `account`, `user`, `char`, `passwd`, `password`, `knights` or `clan`, in any letter
  case, is refused in every table the converter reads (`forbidden column <name>`). The one exception is
  `strName`. No column that the converter reads matches these words.

Either refusal stops the run before anything is converted or written.

## Tables

Each section names the table, the table in your server's database it comes from, whether it is required, its key,
and every column the converter reads. In the column lists:

- **Type** is a column type from [CSV files](#csv-files).
- **Default** is the value used when the column is absent from the header or the cell is null. "required" means
  the column must be in the header; "empty" means an empty text.
- A required table that is missing stops the run (`<TABLE>.csv: missing required table`). A missing optional
  table gives a warning (`optional table absent`), and the converter does without it.

### `K_MONSTER`

**Required.** Source table: `K_MONSTER`. Key: `sSid`.

Monster templates: what each monster is and how it fights. Each row becomes an NPC template of the package, with
its combat values.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `sSid` | i16 | required | Template number, at least 1. Spawns (`K_NPCPOS.NpcID`) and the rates file refer to it. The template's name comes from the client's name table for this number. |
| `strName` | text | empty | The template's name when the client has no monster or NPC name tables (the 1.298 client), trimmed; otherwise not converted, and names come from the client. |
| `sPid` | i16 | required | Look: the row of the client's NPC looks table that draws the template. An unknown look falls back to the client's first look, with a warning. |
| `sSize` | i16 | required | Size in percent (100 is normal size). Scales the model, the body radius and the reach. At least 1; 0, as a structure that never acts has, is a warning and takes the default. |
| `iWeapon1` | i32 | `0` | Right-hand weapon, an item number; 0 for none. A number missing from `ITEM` gives a warning, and the number is kept. |
| `iWeapon2` | i32 | `0` | Left-hand weapon, as `iWeapon1`. |
| `byGroup` | u8 | required | Nation. |
| `byActType` | u8 | required | Behaviour: 1 or 2 passive; 3 or 4 passive, but joins fights of its family; any other value aggressive. A value above 7 gives a warning. |
| `byType` | u8 | required | Template type. Selects bosses (3), guards (11–13), healers (40), objects (50–52, 55, 60, 61, 99), shop and service menus and other NPC functions. |
| `byFamily` | u8 | required | Family: templates of one family fight together. |
| `byRank` | u8 | `0` | Rank, copied as stored. |
| `byTitle` | u8 | `0` | Title, copied as stored. |
| `iSellingGroup` | i32 | `0` | Shop the NPC opens; 0 for none. |
| `sLevel` | i16 | required | Level. |
| `iExp` | i32 | required | Experience for a kill. When rows with the same `sSid` differ, the smallest value is used, with a warning. A `--server-rates` entry replaces it. |
| `iLoyalty` | i32 | `0` | National points for a kill. |
| `iHpPoint` | i32 | required | Hit points. At least 1. |
| `sMpPoint` | i16 | `0` | Mana points. A negative value becomes 0. |
| `sAtk` | i16 | `0` | Read, not converted. |
| `sAc` | i16 | required | Defence. |
| `sHitRate` | i16 | required | Accuracy. |
| `sEvadeRate` | i16 | required | Evasion. |
| `sDamage` | i16 | required | Attack. |
| `sAttackDelay` | i16 | required | Time between attacks, in milliseconds. At least 1; 0, as a structure that never acts has, is a warning and takes the default. |
| `bySpeed1` | u8 | required | Walking speed. 0 with a moving spawn is listed in the report. |
| `bySpeed2` | u8 | required | Running speed, as `bySpeed1`. |
| `sStandtime` | i16 | required | Idle time between moves, in milliseconds. At least 1; 0, as a structure that never acts has, is a warning and takes the default. |
| `sItem` | i16 | `0` | Drop row, a `K_MONSTER_ITEM.sIndex`; 0 for none. A number missing from `K_MONSTER_ITEM` gives a warning. |
| `iMagic1` | i32 | `0` | Skill cast by ranged attackers (`byDirectAttack` 1 or 2), and the special attack when `byMagicAttack` is 2. Where it is needed, 0 or a skill without a usable effect is left out with a warning. |
| `iMagic2` | i32 | `0` | Special attack skill when `byMagicAttack` is 4 or 5. |
| `iMagic3` | i32 | `0` | Healing skill of a healer (`byType` 40). |
| `sFireR` | i16 | required | Fire resistance. |
| `sColdR` | i16 | required | Cold resistance. |
| `sLightningR` | i16 | required | Lightning resistance. |
| `sMagicR` | i16 | `0` | Magic resistance. |
| `sDiseaseR` | i16 | `0` | Curse resistance. |
| `sPoisonR` | i16 | required | Poison resistance. |
| `sLightR` | i16 | `0` | Light resistance. |
| `sBulk` | i16 | required | Body size: the body radius is `sBulk` / 100 × `sSize` / 100 metres. At least 1; 0, as a structure that never acts has, is a warning and takes the default. |
| `byAttackRange` | u8 | required | Attack range, in metres. |
| `bySearchRange` | u8 | required | Range at which it notices players, in metres. A healer needs this or `byAttackRange` above 0. |
| `byTracingRange` | u8 | required | Chase range, in metres. |
| `iMoney` | i32 | `0` | Coins dropped. |
| `byDirectAttack` | u8 | required | Attack style: 0 melee; 1 ranged, casting `iMagic1`; 2 melee up close and `iMagic1` further out. |
| `byMagicAttack` | u8 | `0` | Special attack, except for ranged attackers (`byDirectAttack` 1): 2 casts `iMagic1` on its target; 4 or 5 cast `iMagic2` as an area attack; other values none. |
| `byMoneyType` | u8 | `0` | Read, not converted. |

### `K_NPC`

**Required.** Source table: `K_NPC`. Key: `sSid`.

NPC templates, with the same columns as `K_MONSTER`. Spawns refer to them with `ActType` 100 and up. By default
(`--npc-hostility peaceful`) NPCs can't be attacked and ignore players; `literal` keeps the table's own behaviour.

Guards (types 11–13) look for targets as the stock server's towns allow. In zone 21 and in zones 50–59, a guard
only goes after NPCs of nation 0, and in zone 21 it leaves players alone. Elsewhere it goes after NPCs and players
of the other nation (MAP-311).

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `sSid` | i16 | required | Template number, at least 1. Spawns (`K_NPCPOS.NpcID`) and the rates file refer to it. The template's name comes from the client's name table for this number. |
| `strName` | text | empty | The template's name when the client has no monster or NPC name tables (the 1.298 client), trimmed; otherwise not converted, and names come from the client. |
| `sPid` | i16 | required | Look: the row of the client's NPC looks table that draws the template. An unknown look falls back to the client's first look, with a warning. |
| `sSize` | i16 | required | Size in percent (100 is normal size). Scales the model, the body radius and the reach. At least 1; 0, as a structure that never acts has, is a warning and takes the default. |
| `iWeapon1` | i32 | `0` | Right-hand weapon, an item number; 0 for none. A number missing from `ITEM` gives a warning, and the number is kept. |
| `iWeapon2` | i32 | `0` | Left-hand weapon, as `iWeapon1`. |
| `byGroup` | u8 | required | Nation. |
| `byActType` | u8 | required | Behaviour: 1 or 2 passive; 3 or 4 passive, but joins fights of its family; any other value aggressive. A value above 7 gives a warning. |
| `byType` | u8 | required | Template type. Selects bosses (3), guards (11–13), healers (40), objects (50–52, 55, 60, 61, 99), shop and service menus and other NPC functions. |
| `byFamily` | u8 | required | Family: templates of one family fight together. |
| `byRank` | u8 | `0` | Rank, copied as stored. |
| `byTitle` | u8 | `0` | Title, copied as stored. |
| `iSellingGroup` | i32 | `0` | Shop the NPC opens; 0 for none. |
| `sLevel` | i16 | required | Level. |
| `iExp` | i32 | required | Experience for a kill. When rows with the same `sSid` differ, the smallest value is used, with a warning. A `--server-rates` entry replaces it. |
| `iLoyalty` | i32 | `0` | National points for a kill. |
| `iHpPoint` | i32 | required | Hit points. At least 1. |
| `sMpPoint` | i16 | `0` | Mana points. A negative value becomes 0. |
| `sAtk` | i16 | `0` | Read, not converted. |
| `sAc` | i16 | required | Defence. |
| `sHitRate` | i16 | required | Accuracy. |
| `sEvadeRate` | i16 | required | Evasion. |
| `sDamage` | i16 | required | Attack. |
| `sAttackDelay` | i16 | required | Time between attacks, in milliseconds. At least 1; 0, as a structure that never acts has, is a warning and takes the default. |
| `bySpeed1` | u8 | required | Walking speed. 0 with a moving spawn is listed in the report. |
| `bySpeed2` | u8 | required | Running speed, as `bySpeed1`. |
| `sStandtime` | i16 | required | Idle time between moves, in milliseconds. At least 1; 0, as a structure that never acts has, is a warning and takes the default. |
| `iMagic1` | i32 | `0` | Skill cast by ranged attackers (`byDirectAttack` 1 or 2), and the special attack when `byMagicAttack` is 2. Where it is needed, 0 or a skill without a usable effect is left out with a warning. |
| `iMagic2` | i32 | `0` | Special attack skill when `byMagicAttack` is 4 or 5. |
| `iMagic3` | i32 | `0` | Healing skill of a healer (`byType` 40). |
| `sFireR` | i16 | required | Fire resistance. |
| `sColdR` | i16 | required | Cold resistance. |
| `sLightningR` | i16 | required | Lightning resistance. |
| `sMagicR` | i16 | `0` | Magic resistance. |
| `sDiseaseR` | i16 | `0` | Curse resistance. |
| `sPoisonR` | i16 | required | Poison resistance. |
| `sLightR` | i16 | `0` | Light resistance. |
| `sBulk` | i16 | required | Body size: the body radius is `sBulk` / 100 × `sSize` / 100 metres. At least 1; 0, as a structure that never acts has, is a warning and takes the default. |
| `byAttackRange` | u8 | required | Attack range, in metres. |
| `bySearchRange` | u8 | required | Range at which it notices players, in metres. A healer needs this or `byAttackRange` above 0. |
| `byTracingRange` | u8 | required | Chase range, in metres. |
| `iMoney` | i32 | `0` | Coins dropped. |
| `sItem` | i16 | `0` | Drop row, a `K_MONSTER_ITEM.sIndex`; 0 for none. A number missing from `K_MONSTER_ITEM` gives a warning. |
| `byDirectAttack` | u8 | required | Attack style: 0 melee; 1 ranged, casting `iMagic1`; 2 melee up close and `iMagic1` further out. |
| `byMagicAttack` | u8 | `0` | Special attack, except for ranged attackers (`byDirectAttack` 1): 2 casts `iMagic1` on its target; 4 or 5 cast `iMagic2` as an area attack; other values none. |
| `byMoneyType` | u8 | `0` | Read, not converted. |

### `K_NPCPOS`

**Required.** Source table: `K_NPCPOS`. Key: none.

Spawns: where templates appear in each zone, how many, and how they move and respawn. Rows have no key, so every
valid row is a spawn.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `ZoneID` | u8 | required | Zone, a `ZONE_INFO.ZoneNo`. A zone missing from `ZONE_INFO` is an error and the row is skipped. |
| `NpcID` | i16 | required | Template: a `K_MONSTER.sSid` when `ActType` is below 100, a `K_NPC.sSid` from 100 up. A missing template is an error and the row is skipped. |
| `ActType` | u8 | required | Movement, 0–3 or 100–103 (100 added for NPC templates): 0 stands, 1 wanders, 2 walks its path in a loop, 3 walks its path once. 4 and 104 stand too, each with a warning: the stock server has no movement for them. |
| `RegenType` | u8 | required | Respawn: 0 always, 1 once, 2 never. 0–2. |
| `DungeonFamily` | u8 | required | When not 0, the spawn stays inside the rectangle of the four `Limit` columns. |
| `SpecialType` | u8 | `0` | Special mark, copied to the spawn when not 0. |
| `TrapNumber` | u8 | `0` | Trap mark, copied to the spawn when not 0. |
| `LeftX` | i32 | required | Spawn area: one X edge, in metres. |
| `TopZ` | i32 | required | Spawn area: one Z edge, in metres. |
| `RightX` | i32 | required | Spawn area: the other X edge, in metres. |
| `BottomZ` | i32 | required | Spawn area: the other Z edge, in metres. |
| `LimitMinZ` | i32 | required | Room rectangle (with `DungeonFamily`): one Z edge, in metres. |
| `LimitMinX` | i32 | required | Room rectangle: one X edge, in metres. |
| `LimitMaxX` | i32 | required | Room rectangle: the other X edge, in metres. |
| `LimitMaxZ` | i32 | required | Room rectangle: the other Z edge, in metres. |
| `NumNPC` | u8 | required | How many to spawn. At least 1. |
| `RegTime` | i16 | required | Respawn time, in seconds. Not negative. In zone 84, template 4061 (the monument of event room 1) stands again after 60 s instead. |
| `byDirection` | u8 | `0` | Heading: 2 × `byDirection` degrees. 0 is a random heading. |
| `DotCnt` | u8 | required | Number of path points, 1–64, for movement 2 and 3. |
| `path` | text | required | Path points for movement 2 and 3: `DotCnt` groups of 8 ASCII digits, 4 for X and 4 for Z, in metres. Movement 2 or 3 without a valid path stands, with a warning. For other movement an invalid path is ignored with a warning. |
| `Room` | i16 | `0` | The event room the copies belong to: 0 every room and the ordinary zone, n only room n. Above 250 the row is skipped and reported. |

### `ZONE_INFO`

**Required.** Source table: `ZONE_INFO`. Key: `ZoneNo`.

Zones: each zone's number, map and entry point.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `ServerNo` | i32 | `0` | Not used. |
| `ZoneNo` | i32 | required | Zone number, 1–65535. Only zones that the client conversion also produced are converted; the others are skipped with a warning. A zone becomes the client's zone of ten times its number, except the battle zones 101, 102, 103 and 111, which become 610, 620, 630 and 640 when the client has those, else their own ten-times zone (as in a 1.298 client); the profile rules and tables that name those zones then name the ten-times zone too. |
| `strZoneName` | text | required | The zone's map: the name of a `.smd` file in `maps/`, compared without letter case and without trailing spaces. A name with no such file is a warning and the row is kept: where the client zone is converted, the zone keeps its spawns, respawn points and the warps into it, on the converted terrain and collision, with no walk grid, zone event tiles, warp list or map objects. Zones 84 and 87, whose event rooms need arrival points, then get one bind per nation at that nation's point of their `START_POSITION` row, mirrored, radius 5 m, numbered zone × 100 + nation (KOP-349, KOP-351). The report lists such zones under `no_server_map`, and warns of each spawn point whose area's centre stands in a wall. A zone with neither map nor client zone is not converted. |
| `InitX` | i32 | required | Entry point X, in centimetres. |
| `InitZ` | i32 | required | Entry point Z, in centimetres. |
| `InitY` | i32 | `0` | Not used. |
| `Type` | u8 | `0` | Not used. |
| `RoomEvent` | u8 | `0` | Not used. |
| `bz` | text | empty | Not used. |

### `EVENT_TRIGGER`

**Optional.** Source table: `EVENT_TRIGGER`. Key: `nIndex`.

Read only when the client has no `Quest_Helper` table; otherwise it is accepted and not read (see below). A row
names the event an NPC placement's talk runs: the placement whose template's `byType` is the row's `bNpcType` and
whose `TrapNumber` is its `sNpcID`.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `nIndex` | i32 | required | Row key. |
| `bNpcType` | u8 | required | The placement's NPC type (`byType`). |
| `sNpcID` | i16 | required | The placement's `TrapNumber`. |
| `nTriggerNum` | i32 | required | The event the NPC's talk runs. |

### `START_POSITION`

**Optional.** Source table: `START_POSITION`. Key: `ZoneID`.

Respawn areas per zone and nation. A zone without a row here takes its respawn areas from `HOME`. The columns
`sKarusGateX`, `sKarusGateZ`, `sElmoGateX` and `sElmoGateZ` are accepted without a warning and not read.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `ZoneID` | u8 | required | Zone. |
| `sKarusX` | i16 | required | Respawn area of nation 1: X corner, in metres. |
| `sKarusZ` | i16 | required | Respawn area of nation 1: Z corner, in metres. |
| `sElmoradX` | i16 | required | Respawn area of nation 2: X corner, in metres. |
| `sElmoradZ` | i16 | required | Respawn area of nation 2: Z corner, in metres. |
| `bRangeX` | u8 | required | Respawn area size along X, in metres. |
| `bRangeZ` | u8 | required | Respawn area size along Z, in metres. |

In zones 84 and 87 without a server map, the two points are also the nations' arrivals (see `strZoneName`).

### `HOME`

**Required.** Source table: `HOME`. Key: `Nation`.

Respawn areas per nation, for zones without a `START_POSITION` row, and each nation's home points.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `Nation` | u8 | required | Nation, 1 or 2. Both must be present; a missing one is an error. |
| `ElmoZoneX` | i32 | required | Respawn area in the home zone of nation 2: X corner, in metres. |
| `ElmoZoneZ` | i32 | required | Respawn area in the home zone of nation 2: Z corner, in metres. |
| `ElmoZoneLX` | u8 | required | Its size along X, in metres. |
| `ElmoZoneLZ` | u8 | required | Its size along Z, in metres. |
| `KarusZoneX` | i32 | required | Respawn area in the home zone of nation 1: X corner, in metres. |
| `KarusZoneZ` | i32 | required | Respawn area in the home zone of nation 1: Z corner, in metres. |
| `KarusZoneLX` | u8 | required | Its size along X, in metres. |
| `KarusZoneLZ` | u8 | required | Its size along Z, in metres. |
| `FreeZoneX` | i32 | required | Respawn area in zone 102 and zones 201 and up: X corner, in metres. Also copied to the package's home points. |
| `FreeZoneZ` | i32 | required | Respawn area in zone 102 and zones 201 and up: Z corner, in metres. Also copied to the package's home points. |
| `FreeZoneLX` | u8 | required | Its size along X, in metres. |
| `FreeZoneLZ` | u8 | required | Its size along Z, in metres. |
| `BattleZoneX` | i32 | required | Respawn area in zones 101–199: X corner, in metres. Also copied to the package's home points. |
| `BattleZoneZ` | i32 | required | Respawn area in zones 101–199: Z corner, in metres. Also copied to the package's home points. |
| `BattleZoneLX` | u8 | required | Its size along X, in metres. |
| `BattleZoneLZ` | u8 | required | Its size along Z, in metres. |
| `BattleZone2X` | i32 | `0` | Not used. |
| `BattleZone2Z` | i32 | `0` | Not used. |
| `BattleZone2LX` | u8 | `0` | Not used. |
| `BattleZone2LZ` | u8 | `0` | Not used. |

### `EVENT`

**Required.** Source table: `EVENT`. Key: `ZoneNum`, `EventNum`.

Zone events. Warp events (type 1) become warps from the map's event tiles to a destination.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `ZoneNum` | u8 | required | Zone of the event. A zone missing from `ZONE_INFO` skips the row with a warning. |
| `EventNum` | i16 | required | Event number. The map's tiles that carry this number form the warp area. |
| `Type` | u8 | required | Event type. Only 1 (warp) is converted; 3 (trap) and other types are skipped with a warning. |
| `Cond1` | text | `0` | Not used. |
| `Cond2` | text | `0` | Not used. |
| `Cond3` | text | `0` | Not used. |
| `Cond4` | text | `0` | Not used. |
| `Cond5` | text | `0` | Not used. |
| `Exec1` | text | required | Destination zone, a decimal integer. A zone missing from `ZONE_INFO` skips the row with a warning (201 is accepted when zone 71 is present). |
| `Exec2` | text | required | Destination X, a decimal integer, in metres. |
| `Exec3` | text | required | Destination Z, a decimal integer, in metres. |
| `Exec4` | text | `0` | Not used. |
| `Exec5` | text | `0` | Not used. |

### `LEVEL_UP`

**Required.** Source table: `LEVEL_UP`. Key: `level`.

The experience each level needs.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `level` | u8 | required | Level, at least 1. Levels must run from 1 without a gap; a row after a gap is an error and is skipped. |
| `Exp` | i32 | required | Experience the level needs, at least 1. The client's experience table wins for levels it holds. Values that are 1 or don't rise give one warning. |

### `COEFFICIENT`

**Required.** Source table: `COEFFICIENT`. Key: `sClass`.

Per-class factors for weapon kinds and combat values, copied into the package as stored.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `sClass` | i16 | required | Class. Classes 101–112 and 201–212 without a row give a warning. |
| `ShortSword` | f64 | required | Factor for short swords. Not negative. |
| `Sword` | f64 | required | Factor for swords. Not negative. |
| `Axe` | f64 | required | Factor for axes. Not negative. |
| `Club` | f64 | required | Factor for clubs. Not negative. |
| `Spear` | f64 | required | Factor for spears. Not negative. |
| `Pole` | f64 | `0` | Factor for polearms. Not negative. |
| `Staff` | f64 | required | Factor for staffs. Not negative. |
| `Bow` | f64 | required | Factor for bows. Not negative. |
| `Hp` | f64 | required | Factor for hit points. Not negative. |
| `Mp` | f64 | required | Factor for mana points. Not negative. |
| `Sp` | f64 | required | Factor for stamina. Not negative. |
| `Ac` | f64 | required | Factor for defence. Not negative. |
| `Hitrate` | f64 | required | Factor for accuracy. Not negative. |
| `Evasionrate` | f64 | required | Factor for evasion. Not negative. |

### `ITEM`

**Required.** Source table: `ITEM`. Key: `Num`.

Items. The client's item tables give the items' looks, names and descriptions; this table gives their combat values
and prices. Items the client lacks that are familiar items (kinds 151 and 152) or transformation scrolls are added
from this table, with all the columns below.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `Num` | i32 | required | Item number, at least 1. |
| `strName` | text | empty | Name. Used for the items the converter adds from the export (see above). |
| `Kind` | u8 | required | Item kind. |
| `Slot` | u8 | required | Where it is worn. |
| `Race` | u8 | `0` | Race that can use it. |
| `Class` | u8 | `0` | Class that can use it. |
| `Damage` | i16 | required | Damage. |
| `Delay` | i16 | required | Attack delay. |
| `Range` | i16 | required | Reach. |
| `Weight` | i16 | `0` | Weight. |
| `Duration` | i16 | required | Durability. |
| `BuyPrice` | i32 | `0` | Price. Also written to the shared price table. |
| `SellPrice` | i32 | `0` | Selling rule. Also written to the shared price table. |
| `Ac` | i16 | required | Defence. |
| `Countable` | u8 | `0` | Stacking. Used for the items the converter adds from the export (see above). |
| `Effect1` | i32 | `0` | Skill used by the item. Used for the items the converter adds from the export (see above). |
| `Effect2` | i32 | `0` | Element effect. Used for the items the converter adds from the export (see above). |
| `ReqLevel` | u8 | `0` | Lowest level that can use it. |
| `ReqLevelMax` | u8 | `0` | Highest level that can use it. Used for the items the converter adds from the export (see above). |
| `ReqRank` | u8 | `0` | Required rank. Used for the items the converter adds from the export (see above). |
| `ReqTitle` | u8 | `0` | Required title. Used for the items the converter adds from the export (see above). |
| `ReqStr` | u8 | `0` | Required strength. Used for the items the converter adds from the export (see above). |
| `ReqSta` | u8 | `0` | Required health. Used for the items the converter adds from the export (see above). |
| `ReqDex` | u8 | `0` | Required dexterity. Used for the items the converter adds from the export (see above). |
| `ReqIntel` | u8 | `0` | Required intelligence. Used for the items the converter adds from the export (see above). |
| `ReqCha` | u8 | `0` | Required magic power. Used for the items the converter adds from the export (see above). |
| `SellingGroup` | u8 | `0` | Shop group. Items of group 231 can't be sold to NPCs. Used for the items the converter adds from the export (see above). |
| `ItemType` | u8 | `0` | Grade. Used for the items the converter adds from the export (see above). |
| `Hitrate` | i16 | required | Accuracy bonus. |
| `Evasionrate` | i16 | required | Evasion bonus. |
| `DaggerAc` | i16 | `0` | Defence against daggers. |
| `SwordAc` | i16 | `0` | Defence against swords. |
| `MaceAc` | i16 | `0` | Defence against maces. |
| `AxeAc` | i16 | `0` | Defence against axes. |
| `SpearAc` | i16 | `0` | Defence against spears. |
| `BowAc` | i16 | `0` | Defence against bows. |
| `FireDamage` | u8 | required | Fire damage. |
| `IceDamage` | u8 | required | Ice damage. |
| `LightningDamage` | u8 | required | Lightning damage. |
| `PoisonDamage` | u8 | required | Poison damage. |
| `HPDrain` | u8 | required | Hit point drain. |
| `MPDamage` | u8 | required | Mana damage. |
| `MPDrain` | u8 | required | Mana drain. |
| `MirrorDamage` | u8 | required | Damage reflection. |
| `Droprate` | u8 | `0` | Not used. |
| `StrB` | i16 | required | Strength bonus. |
| `StaB` | i16 | required | Health bonus. |
| `DexB` | i16 | required | Dexterity bonus. |
| `IntelB` | i16 | required | Intelligence bonus. |
| `ChaB` | i16 | `0` | Magic power bonus. |
| `MaxHpB` | i16 | required | Hit point bonus. |
| `MaxMpB` | i16 | required | Mana point bonus. |
| `FireR` | i16 | `0` | Fire resistance. |
| `ColdR` | i16 | `0` | Cold resistance. |
| `LightningR` | i16 | `0` | Lightning resistance. |
| `MagicR` | i16 | `0` | Magic resistance. |
| `PoisonR` | i16 | `0` | Poison resistance. |
| `CurseR` | i16 | `0` | Curse resistance. |

### `K_MONSTER_ITEM`

**Optional.** Source table: `K_MONSTER_ITEM`. Key: `sIndex`.

Drop tables: what a monster drops, and how likely. Templates refer to a row with `sItem`.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `sIndex` | i16 | required | Drop row number, referred to by `sItem` of the templates. A row no template uses gives a warning; a negative number is skipped with a warning. |
| `iItem01` | i32 | required | First drop: an item production code (0–65535) for the production tables; 0 for none. While `MAKE_ITEM_GROUP` is in the folder, 100 or more is a group number there instead; a number with no group gives nothing, with a warning. |
| `sPersent01` | i16 | required | Its chance, in hundredths of a percent (10000 is certain). |
| `iItem02` | i32 | required | Drop: an item number; 0 for none. A number that is not an item is skipped with a warning. While `MAKE_ITEM_GROUP` is in the folder, a group number there instead; a number with no group gives nothing, with a warning. |
| `sPersent02` | i16 | required | Its chance, in hundredths of a percent. |
| `iItem03` | i32 | required | Drop: an item number; 0 for none. A number that is not an item is skipped with a warning. |
| `sPersent03` | i16 | required | Its chance, in hundredths of a percent. |
| `iItem04` | i32 | required | Drop: an item number; 0 for none. A number that is not an item is skipped with a warning. |
| `sPersent04` | i16 | required | Its chance, in hundredths of a percent. |
| `iItem05` | i32 | required | Drop: an item number; 0 for none. A number that is not an item is skipped with a warning. |
| `sPersent05` | i16 | required | Its chance, in hundredths of a percent. |

### `ITEM_UPGRADE`

**Optional.** Source table: `ITEM_UPGRADE`. Key: `nIndex`.

Upgrade recipes: which items a recipe takes, its materials, cost and chance, and what it makes.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `nIndex` | i32 | required | Recipe number. 100000–199999 and 300000–399999 select the item kinds through `nOriginType`; a negative number or one from 400000 up is skipped with a warning. |
| `nOriginType` | i32 | required | Which item kinds the recipe takes: 0–12 for recipes 100000–199999, 18–21 for 300000–399999, -1 for any. Another value skips the row with a warning. |
| `nOriginItem` | i32 | required | Item variant the recipe takes. |
| `nReqItem1` | i32 | required | Material, an item number; 0 for none. A number missing from the items gives a warning; the recipe is kept. |
| `nReqItem2` | i32 | required | Material, an item number; 0 for none. A number missing from the items gives a warning; the recipe is kept. |
| `nReqItem3` | i32 | required | Material, an item number; 0 for none. A number missing from the items gives a warning; the recipe is kept. |
| `nReqItem4` | i32 | required | Material, an item number; 0 for none. A number missing from the items gives a warning; the recipe is kept. |
| `nReqItem5` | i32 | required | Material, an item number; 0 for none. A number missing from the items gives a warning; the recipe is kept. |
| `nReqItem6` | i32 | required | Material, an item number; 0 for none. A number missing from the items gives a warning; the recipe is kept. |
| `nReqItem7` | i32 | required | Material, an item number; 0 for none. A number missing from the items gives a warning; the recipe is kept. |
| `nReqItem8` | i32 | required | Material, an item number; 0 for none. A number missing from the items gives a warning; the recipe is kept. |
| `nReqNoah` | i32 | required | Cost in coins. A negative cost skips the row with a warning. |
| `nGenRate` | i32 | required | Success chance in hundredths of a percent, 0–10000. Another value skips the row with a warning. |
| `nGiveItem` | i32 | required | Change to the item number on success. |

### `MAKE_ITEM_GRADECODE`

**Optional.** Source table: `MAKE_ITEM_GRADECODE`. Key: `byItemIndex`.

Item production table, copied into the package as stored.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `byItemIndex` | u8 | required | Production code. |
| `byGrade_1` | i16 | required | Grade value 1, copied as stored. |
| `byGrade_2` | i16 | required | Grade value 2, copied as stored. |
| `byGrade_3` | i16 | required | Grade value 3, copied as stored. |
| `byGrade_4` | i16 | required | Grade value 4, copied as stored. |
| `byGrade_5` | i16 | required | Grade value 5, copied as stored. |
| `byGrade_6` | i16 | required | Grade value 6, copied as stored. |
| `byGrade_7` | i16 | required | Grade value 7, copied as stored. |
| `byGrade_8` | i16 | required | Grade value 8, copied as stored. |
| `byGrade_9` | i16 | required | Grade value 9, copied as stored. |

### `MAKE_WEAPON`

**Optional.** Source table: `MAKE_WEAPON`. Key: `byLevel`.

Item production table for weapons, copied into the package as stored.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `byLevel` | u8 | required | Level band. |
| `sClass_1` | i16 | required | Value for class column 1, copied as stored. |
| `sClass_2` | i16 | required | Value for class column 2, copied as stored. |
| `sClass_3` | i16 | required | Value for class column 3, copied as stored. |
| `sClass_4` | i16 | required | Value for class column 4, copied as stored. |
| `sClass_5` | i16 | required | Value for class column 5, copied as stored. |
| `sClass_6` | i16 | required | Value for class column 6, copied as stored. |
| `sClass_7` | i16 | required | Value for class column 7, copied as stored. |
| `sClass_8` | i16 | required | Value for class column 8, copied as stored. |
| `sClass_9` | i16 | required | Value for class column 9, copied as stored. |
| `sClass_10` | i16 | required | Value for class column 10, copied as stored. |
| `sClass_11` | i16 | required | Value for class column 11, copied as stored. |
| `sClass_12` | i16 | required | Value for class column 12, copied as stored. |

### `MAKE_DEFENSIVE`

**Optional.** Source table: `MAKE_DEFENSIVE`. Key: `byLevel`.

Item production table for armour, copied into the package as stored.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `byLevel` | u8 | required | Level band. |
| `sClass_1` | i16 | required | Value for class column 1, copied as stored. |
| `sClass_2` | i16 | required | Value for class column 2, copied as stored. |
| `sClass_3` | i16 | required | Value for class column 3, copied as stored. |
| `sClass_4` | i16 | required | Value for class column 4, copied as stored. |
| `sClass_5` | i16 | required | Value for class column 5, copied as stored. |
| `sClass_6` | i16 | required | Value for class column 6, copied as stored. |
| `sClass_7` | i16 | required | Value for class column 7, copied as stored. |

### `MAKE_ITEM_LARECODE`

**Optional.** Source table: `MAKE_ITEM_LARECODE`. Key: `byLevelGrade`.

Item production table, copied into the package as stored. Its `sUpgradeItem` column is ignored with a warning.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `byLevelGrade` | u8 | required | Level band. |
| `sLareItem` | i16 | required | Rare item value, copied as stored. |
| `sMagicItem` | i16 | required | Magic item value, copied as stored. |
| `sGereralItem` | i16 | required | General item value, copied as stored. |

### `MAKE_ITEM_GROUP`

**Optional.** Source table: `MAKE_ITEM_GROUP`. Key: `iItemGroupNum`.

Drop groups: thirty items, one of which a drop of the group gives. While this table is in the folder, the drop codes
of `K_MONSTER_ITEM` (a first drop of 100 or more, and every second drop) name a group here. Each group a kept drop row
names becomes a drop table of its own, numbered 1,000,000 + the group number, that gives one of its thirty slots at
nearly even odds (slots 1–10 a little more likely). An empty slot gives nothing, and so does an item number that is
not an item, with a warning.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `iItemGroupNum` | i32 | required | Group number, referred to by the drop codes of `K_MONSTER_ITEM`. |
| `iItem_1` | i32 | required | Slot 1: an item number; 0 for nothing. |
| `iItem_2` | i32 | required | Slot 2: an item number; 0 for nothing. |
| `iItem_3` | i32 | required | Slot 3: an item number; 0 for nothing. |
| `iItem_4` | i32 | required | Slot 4: an item number; 0 for nothing. |
| `iItem_5` | i32 | required | Slot 5: an item number; 0 for nothing. |
| `iItem_6` | i32 | required | Slot 6: an item number; 0 for nothing. |
| `iItem_7` | i32 | required | Slot 7: an item number; 0 for nothing. |
| `iItem_8` | i32 | required | Slot 8: an item number; 0 for nothing. |
| `iItem_9` | i32 | required | Slot 9: an item number; 0 for nothing. |
| `iItem_10` | i32 | required | Slot 10: an item number; 0 for nothing. |
| `iItem_11` | i32 | required | Slot 11: an item number; 0 for nothing. |
| `iItem_12` | i32 | required | Slot 12: an item number; 0 for nothing. |
| `iItem_13` | i32 | required | Slot 13: an item number; 0 for nothing. |
| `iItem_14` | i32 | required | Slot 14: an item number; 0 for nothing. |
| `iItem_15` | i32 | required | Slot 15: an item number; 0 for nothing. |
| `iItem_16` | i32 | required | Slot 16: an item number; 0 for nothing. |
| `iItem_17` | i32 | required | Slot 17: an item number; 0 for nothing. |
| `iItem_18` | i32 | required | Slot 18: an item number; 0 for nothing. |
| `iItem_19` | i32 | required | Slot 19: an item number; 0 for nothing. |
| `iItem_20` | i32 | required | Slot 20: an item number; 0 for nothing. |
| `iItem_21` | i32 | required | Slot 21: an item number; 0 for nothing. |
| `iItem_22` | i32 | required | Slot 22: an item number; 0 for nothing. |
| `iItem_23` | i32 | required | Slot 23: an item number; 0 for nothing. |
| `iItem_24` | i32 | required | Slot 24: an item number; 0 for nothing. |
| `iItem_25` | i32 | required | Slot 25: an item number; 0 for nothing. |
| `iItem_26` | i32 | required | Slot 26: an item number; 0 for nothing. |
| `iItem_27` | i32 | required | Slot 27: an item number; 0 for nothing. |
| `iItem_28` | i32 | required | Slot 28: an item number; 0 for nothing. |
| `iItem_29` | i32 | required | Slot 29: an item number; 0 for nothing. |
| `iItem_30` | i32 | required | Slot 30: an item number; 0 for nothing. |

### `MAGIC`

**Optional.** Source table: `MAGIC`. Key: `MagicNum`.

Skills. Every row is copied into the package as stored. Where both this table and the client's skill table hold a
skill, the converted skill takes the values below from the export, and each difference is a warning. Without the
table, the client's skill table is used.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `MagicNum` | i32 | required | Skill number. |
| `EnName` | text | empty | Copied as stored. |
| `KrName` | text | empty | Copied as stored. |
| `BeforeAction` | i32 | `0` | Copied as stored. |
| `TargetAction` | i32 | `0` | Copied as stored. |
| `SelfEffect` | i32 | `0` | Copied as stored. |
| `FlyingEffect` | i32 | `0` | Copied as stored. |
| `TargetEffect` | i32 | `0` | Copied as stored. |
| `Moral` | i32 | required | Who the skill targets. |
| `SkillLevel` | i32 | required | Required skill level. |
| `Skill` | i32 | required | Class and skill page. |
| `Msp` | i32 | required | Mana cost. |
| `HP` | i32 | required | Hit point cost. |
| `ItemGroup` | i32 | `0` | Copied as stored. |
| `UseItem` | i32 | required | Item the skill uses up. |
| `CastTime` | i32 | `0` | Copied as stored. |
| `ReCastTime` | i32 | `0` | Copied as stored. |
| `SuccessRate` | i32 | `0` | Copied as stored. |
| `Type1` | i32 | required | First effect type. |
| `Type2` | i32 | required | Second effect type. |
| `Range` | i32 | `0` | Copied as stored. |
| `Etc` | i32 | `0` | Copied as stored. |

### `MAGIC_TYPE1`

**Optional.** Source table: `MAGIC_TYPE1`. Key: `iNum`.

Skill details of type 1. Copied into the package as stored; where the client also holds a skill, the converted
skill prefers the export's values, and differences are warnings. Without the table, the client's detail table is
used.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `iNum` | i32 | required | Skill number. |
| `Name` | text | empty | Copied as stored. |
| `Type` | i32 | required | Kind of attack skill. |
| `HitRate` | i32 | required | Accuracy. |
| `Hit` | i32 | required | Damage. |
| `AddDamage` | i32 | required | Added damage. |
| `Delay` | i32 | `0` | Copied as stored. |
| `ComboType` | i32 | `0` | Copied as stored. |
| `ComboCount` | i32 | `0` | Copied as stored. |
| `ComboDamage` | i32 | `0` | Copied as stored. |
| `Range` | i32 | `0` | Copied as stored. |

### `MAGIC_TYPE2`

**Optional.** Source table: `MAGIC_TYPE2`. Key: `iNum`.

Skill details of type 2 (archery). Used as `MAGIC_TYPE1`.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `iNum` | i32 | required | Skill number. |
| `Name` | text | empty | Copied as stored. |
| `HitType` | i32 | required | Kind of shot. |
| `HitRate` | i32 | required | Accuracy. |
| `AddDamage` | i32 | required | Added damage. |
| `AddRange` | i32 | required | Range bonus. |
| `NeedArrow` | i32 | required | Arrows used. |

### `MAGIC_TYPE3`

**Optional.** Source table: `MAGIC_TYPE3`. Key: `iNum`.

Skill details of type 3. Used as `MAGIC_TYPE1`, with one addition: when no valid row has a `Duration` or
`Attribute` other than 0, the converter reads the columns as shifted by one place (`DirectType` from `Angle`,
`FirstDamage` from `DirectType`, `TimeDamage` from `FirstDamage`, `Duration` from `EndDamage`, `Attribute` from
`TimeDamage`). A warning on line 1 says which reading it used.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `iNum` | i32 | required | Skill number. |
| `Radius` | i32 | required | Area radius. |
| `Angle` | i32 | `0` | Written as 0. Read only for the shifted reading. |
| `DirectType` | i32 | required | Kind of effect. |
| `FirstDamage` | i32 | required | First damage. |
| `EndDamage` | i32 | `0` | Written as 0. Read only for the shifted reading. |
| `TimeDamage` | i32 | required | Damage over time. |
| `Duration` | i32 | required | Duration. |
| `Attribute` | i32 | required | Element. |

### `MAGIC_TYPE4`

**Optional.** Source table: `MAGIC_TYPE4`. Key: `iNum`.

Skill details of type 4. Used as `MAGIC_TYPE1`.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `iNum` | i32 | required | Skill number. |
| `BuffType` | i32 | required | Kind of buff. |
| `Radius` | i32 | required | Area radius. |
| `Duration` | i32 | required | Duration. |
| `AttackSpeed` | i32 | `0` | Change to attack speed. |
| `Speed` | i32 | required | Change to movement speed. |
| `AC` | i32 | required | Change to defence. |
| `Attack` | i32 | required | Change to attack. |
| `MaxHP` | i32 | required | Change to hit points. |
| `HitRate` | i32 | required | Change to accuracy. |
| `AvoidRate` | i32 | required | Change to evasion. |
| `Str` | i32 | required | Change to strength. |
| `Sta` | i32 | required | Change to health. |
| `Dex` | i32 | required | Change to dexterity. |
| `Intel` | i32 | required | Change to intelligence. |
| `Cha` | i32 | required | Change to magic power. |
| `FireR` | i32 | required | Change to fire resistance. |
| `ColdR` | i32 | required | Change to cold resistance. |
| `LightningR` | i32 | required | Change to lightning resistance. |
| `MagicR` | i32 | required | Change to magic resistance. |
| `DiseaseR` | i32 | required | Change to curse resistance. |
| `PoisonR` | i32 | required | Change to poison resistance. |

### `MAGIC_TYPE5`

**Optional.** Source table: `MAGIC_TYPE5`. Key: `iNum`.

Skill details of type 5. Used as `MAGIC_TYPE1`.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `iNum` | i32 | required | Skill number. |
| `Name` | text | empty | Copied as stored. |
| `Type` | i32 | required | Kind of recovery; 4 is resurrection. |
| `ExpRecover` | i32 | required | Experience recovered. |
| `NeedStone` | i32 | required | Stones used. |

### `MAGIC_TYPE8`

**Optional.** Source table: `MAGIC_TYPE8`. Key: `iNum`.

Skill details of type 8. Used as `MAGIC_TYPE1`.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `iNum` | i32 | required | Skill number. |
| `Name` | text | empty | Copied as stored. |
| `Target` | i32 | `0` | Copied as stored. |
| `Radius` | i32 | required | Area radius. |
| `WarpType` | i32 | required | Kind of warp. |
| `ExpRecover` | i32 | required | Experience recovered. |

### `COUPON_SERIAL_LIST`

**Optional.** Source table: `COUPON_SERIAL_LIST`. Key: none.

Coupon codes the realm accepts. Rows have no key.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `strSerialNum` | text | required | A coupon code, 1–20 bytes in CP949. Another length gives a warning and the code is left out. |

When a converted script asks for a coupon code (`CHECK_EDITBOX`), the package also gets the server rule
`profile/rules/ko_coupon.luau`, which holds the distinct codes. An answer is accepted when its first 20 bytes are
exactly one of them. Without this table no code is accepted. When no script asks for a code, the file isn't written.

### `ITEM_EXCHANGE`

**Optional.** Source table: `ITEM_EXCHANGE`. Key: `nIndex`.

The scripted item exchanges a script runs with `RUN_EXCHANGE`. The columns `nNpcNum`, `strNpcName` and `strNote` are
not read.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `nIndex` | i32 | required | Exchange number, the n of a script's `RUN_EXCHANGE n`. |
| `bRandomFlag` | u8 | required | How the outputs are given: 0 all of them; 1–100 one place by the stock draw; 101 one unit of one place, drawn by the counts as weights out of 10,000. Above 101 nothing is given, with a warning. |
| `nOriginItemNum1` | i32 | required | Input item of place 1; 0 or less is no input. |
| `nOriginItemCount1` | i32 | required | How many of input 1 the bag must hold and the exchange takes; at least 1. |
| `nOriginItemNum2` | i32 | required | Input item of place 2; 0 or less is no input. |
| `nOriginItemCount2` | i32 | required | How many of input 2 the bag must hold and the exchange takes; at least 1. |
| `nOriginItemNum3` | i32 | required | Input item of place 3; 0 or less is no input. |
| `nOriginItemCount3` | i32 | required | How many of input 3 the bag must hold and the exchange takes; at least 1. |
| `nOriginItemNum4` | i32 | required | Input item of place 4; 0 or less is no input. |
| `nOriginItemCount4` | i32 | required | How many of input 4 the bag must hold and the exchange takes; at least 1. |
| `nOriginItemNum5` | i32 | required | Input item of place 5; 0 or less is no input. |
| `nOriginItemCount5` | i32 | required | How many of input 5 the bag must hold and the exchange takes; at least 1. |
| `nExchangeItemNum1` | i32 | required | Output item of place 1; 0 or less is no output. |
| `nExchangeItemCount1` | i32 | required | How many of output 1 are given, or with flag 101 its weight. |
| `nExchangeItemNum2` | i32 | required | Output item of place 2; 0 or less is no output. |
| `nExchangeItemCount2` | i32 | required | How many of output 2 are given, or with flag 101 its weight. |
| `nExchangeItemNum3` | i32 | required | Output item of place 3; 0 or less is no output. |
| `nExchangeItemCount3` | i32 | required | How many of output 3 are given, or with flag 101 its weight. |
| `nExchangeItemNum4` | i32 | required | Output item of place 4; 0 or less is no output. |
| `nExchangeItemCount4` | i32 | required | How many of output 4 are given, or with flag 101 its weight. |
| `nExchangeItemNum5` | i32 | required | Output item of place 5; 0 or less is no output. |
| `nExchangeItemCount5` | i32 | required | How many of output 5 are given, or with flag 101 its weight. |

Each exchange a converted script runs becomes an event in `events/global.csevt`. It needs every input in the bag and
room for all the outputs together, counting stacks the bag already holds, plus an empty bag place when the output
counts add up to 9,001 or more. It takes the inputs in order and gives the outputs as the flag says. A drawn exchange
is a chain of events that draw a number each, in the stock server's proportions: draws that select no output give
nothing. With flag 101 the selected place, 1–5, is also kept as the session variable `session.ko.itemchange`, which
`CHECK_ITEMCHANGE_NUM` reads. Weights that don't total 10,000 give a warning: under, the rest of the draws give
nothing; over, the inputs are taken and nothing is given. A script that runs an exchange this table lacks has that
action left out, with a warning.

Item numbers 900000000, 900001000 and 900002000 stand for gold, experience and national points. As an input, gold is
checked and taken as money; as an output, each is given as what it stands for, in a draw too, and none needs room in the
bag. Experience or national points as an input stay an item, with a warning. An output numbered 900003000 to 900009000
stands for another kind of payment and is left out, with a warning.


### `QUEST_HELPER`

**Optional.** Source table: `QUEST_HELPER`. Key: `nIndex`.

The server's quest states, for the Lua quest scripts given with `--quest-scripts` (MAP-909 to MAP-911). When the
source has the table, its rows are used in place of the client's for the scripts: which event of which file a quest
runs, and which quest state `SaveEvent` sets. The columns `bMessageType`, `bQuestType`, `bZone` and
`nEventCompleteIndex` are not read.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `nIndex` | i32 | required | Row number, the n of a script's `SaveEvent(UID, n)`. |
| `bLevel` | u8 | `0` | Not used by the scripts. |
| `nExp` | i32 | `0` | Not used by the scripts. |
| `bClass` | u8 | required | Class group the row is for: 1 to 4, or 5 for any. |
| `bNation` | u8 | required | Nation the row is for: 1, 2, or 3 for both. |
| `sNpcId` | i16 | required | NPC the row is for; 0 is any. |
| `sEventDataIndex` | i16 | required | Quest number. |
| `bEventStatus` | u8 | required | Quest state: 0 to 4, or 255 for an automatic offer, which stays the engine's. |
| `nEventTriggerIndex` | i32 | required | The script event the quest runs when chosen in this state; 0 is none. |
| `nExchangeIndex` | i32 | `0` | Not used by the scripts. |
| `nEventTalkIndex` | i32 | `0` | Not used by the scripts. |
| `strLuaFilename` | text | required | The script file holding the event, matched by name without regard to case. |
### `MONSTER_CHALLENGE`

**Optional.** Source table: `MONSTER_CHALLENGE`. Key: `sIndex`.

The schedule of the monster challenge wars: their level bands. Other columns of the table are ignored with a
warning.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `sIndex` | i16 | required | Schedule row. Rows 1 and 2 give the level bands of the two challenge wars. |
| `bLevelMin` | u8 | required | Lowest level of the band. |
| `bLevelMax` | u8 | required | Highest level of the band. A band whose highest level is below its lowest and not 0 is left out with a warning. |

### `MONSTER_CHALLENGE_SUMMON_LIST`

**Optional.** Source table: `MONSTER_CHALLENGE_SUMMON_LIST`. Key: `sIndex`.

The monster waves of the challenge wars. The column `bStageLevel` is ignored with a warning.

| Column | Type | Default | What the converter does with it |
| --- | --- | --- | --- |
| `sIndex` | i16 | required | Wave row number. A negative number is skipped with a warning. |
| `bLevel` | u8 | required | Level band (2 or 3) the wave belongs to. A band with no converted challenge war is skipped with a warning. |
| `bStage` | u8 | required | Stage of the wave. |
| `sTime` | i16 | required | Start time of the wave, copied as stored. |
| `sSid` | i16 | required | Monster template, a `K_MONSTER.sSid`. A template that was not converted is skipped with a warning. |
| `sCount` | i16 | required | How many monsters. |
| `sPosX` | i16 | required | Spawn X, in metres. |
| `sPosZ` | i16 | required | Spawn Z, in metres. |
| `bRange` | u8 | required | Spawn spread, in metres. |

### Tables that are accepted but not read

These tables may be in the folder. The converter never opens them, and the report lists them under
`server.accepted_not_read` (`accepted table left unread`):

- `K_WARPINFO`
- `K_OBJECTEVENT`
- `ITEMUP_PROBABILITY`
- `MAKE_ITEM`
- `ITEM_GROUP`
- `K_NPC_ITEM`
- `KNIGHTS_CAPE`
- `EVENT_TRIGGER`, when the client has a `Quest_Helper` table
- `SERVER_RESOURCE`
- `MAGIC_TYPE6`
- `MAGIC_TYPE7`
- `MAGIC_TYPE9`

## The rates file (`--server-rates`)

`--server-rates <file>` replaces the experience of chosen monsters and NPCs. It needs `--server`. Without it, no
rates file is read. The file is TOML in UTF-8, at most 16 MiB, kept outside the export folder:

```toml
format = 1
experience = [
  { table = "K_MONSTER", key = 7, value = 1200 },
  { table = "K_NPC", key = 15, value = 0 },
]
```

| Key | Meaning |
| --- | --- |
| `format` | Must be `1`. |
| `experience` | Optional. An array of at most 65,536 entries. |
| `table` | `"K_MONSTER"` or `"K_NPC"`, in capitals. |
| `key` | The template's `sSid`. It must be a row of that table. |
| `value` | The experience, from 0 to 2147483647. It replaces the template's `iExp`. |

Each table and key may appear once, and entries take no other keys. Any error stops the run with exit code 2,
for example `<file>: K_MONSTER key 7 is not in its table` or
`<file>: K_NPC key 15: a second entry for the same table and key`. The report gives the number of templates the
file set as `server.rates_templates`.

## Checks, messages and exit codes

### Errors that stop the run

These stop `cs-convert convert` before it writes anything, with exit code 2. The message is printed as
`cs-convert: <file>[:<line>]: <reason>`. The file is relative to the export folder, or is the choices or rates
file.

| Reason | Cause |
| --- | --- |
| `case-insensitive name collisions: ...` | Two file names that differ only in letter case. |
| `expected a regular file of at most 1 GiB` | A file over 1 GiB, or not a regular file. |
| `missing manifest` | `export.toml` is missing. |
| `format must be the integer 1` | `export.toml` lacks `format = 1`. |
| `encoding must be utf-8, cp949 or windows-1252` | Another `encoding`. |
| `row_order must be database or unknown` | Another `row_order`. |
| `<key> must be a string` | `encoding`, `null`, `row_order` or `exported` is not a string. |
| `unknown key <key>`, `unknown key timer.<key>` | A key the manifest doesn't have. |
| `TOML must be UTF-8`, or a TOML syntax message | `export.toml` can't be read as TOML. |
| `timer must be a table`, `timer requires <key>`, `timer.<key> must be an integer`, `timer.<key> must be from 0 to <max>`, `timer.weather outside int32` | A wrong `timer`. |
| `missing required table` | A required table's CSV file is missing. |
| `forbidden column <name>`, `column #<n>: forbidden column` | A refused column (see [Refused data](#refused-data)). |
| `missing required column <name>` | A required column is not in the header. |
| `duplicate column <name>`, `empty column name` | A column name appears twice, or is empty. |
| `BOM requires utf-8` | A UTF-8 byte order mark with another encoding. |
| `column #<n>: cannot decode CSV in the declared encoding` | A header name is not valid in the manifest's encoding. |
| `column <name>: cannot decode CSV in the declared encoding` | A key or number cell is not valid in the manifest's encoding. |
| `row exceeds 64 KiB`, `file exceeds 1 GiB` | A size limit. |
| `unterminated quoted field`, `invalid unquoted field`, `expected comma after quoted field` | A header that is not valid CSV, or a quoted cell still open at the end of the file. |
| `<TABLE> key [<key>] line <line> names no duplicate` | A `--server-choices` entry that names no duplicate row. |
| `the folder holds both CSV tables (...) and a database backup (...)` | Give either the CSV files or the backup. |
| `<backup>: unsupported backup: ...`, `<backup>: damaged backup: ...` | A backup that can't be read; see [A database backup in place of the CSV files](#a-database-backup-in-place-of-the-csv-files). |
| `more than one backup holds a game database ...`, `none of the backups (...) is the game database ...` | Keep the one backup that holds `K_MONSTER`. |
| `<backup>:<TABLE>: damaged table: ...` | A damaged page in a table the converter reads. |
| `choices must be an array of tables`, `each choice must be a table`, `choice requires table`, `choice requires an integer key or a pair of integer keys`, `key outside int32`, `choice requires an integer line of at least 2`, `multiple choices for the same table and key` | A wrong `--server-choices` file. |
| `table must be "K_MONSTER" or "K_NPC"`, `experience entry requires an integer key`, `experience entry requires an integer value from 0 to 2147483647`, `experience has <n> entries; at most 65536 are allowed`, `rates file exceeds 16 MiB`, `<TABLE> key <key> is not in its table`, `<TABLE> key <key>: a second entry for the same table and key` | A wrong `--server-rates` file. |

`--server-choices` and `--server-rates` without `--server` are refused as invalid arguments, also with exit code 2.

### Findings

Everything else the converter finds in the export is a finding: a line in `report.json` under `server.findings`,
with its `severity` (`error` or `warning`), `file`, `line`, `column` and `reason`. An error finding skips its row (a
missing `HOME` nation skips nothing); a warning keeps the row or says what was left out.
`server.counts` gives, per table, the rows read (`input_rows`), the rows kept (`kept_rows`) and the identical
duplicates (`identical_duplicates`).

Findings don't change the exit code: `convert` exits with 0 when nothing else failed. With `--strict`, an error
finding stops the run before it writes a package; the report is written and the exit code is 1.

Error findings from the reader:

| Reason | Cause |
| --- | --- |
| `wrong number of cells`, `invalid unquoted field`, `expected comma after quoted field` | A row that is not valid CSV for its header. |
| `NULL in required numeric column` | A null cell in a number column without a default. |
| `invalid Uint8 value`, `invalid Int16 value`, `invalid Int32 value`, `invalid Float64 value`, `invalid Text value` | A cell that doesn't fit its column's type (`u8`, `i16`, `i32`, `f64` or `text`); `invalid Text value` is a text over 4096 bytes. |
| `must be at least 1`, `must be nonnegative`, `must be 1–65535`, `must be 0–2`, `must be 0–3 or 100–103`, `must be a decimal integer` | A value out of the range given in the column lists. |
| `template is absent from K_MONSTER`, `template is absent from K_NPC`, `zone is absent from ZONE_INFO` | A `K_NPCPOS` row that names a missing template or zone. |
| `missing nation 1`, `missing nation 2` | A `HOME` row is missing. |
| `missing preceding level <n>` | A `LEVEL_UP` row after a gap in the levels. |

Warning findings from the reader:

| Reason | Cause |
| --- | --- |
| `optional columns defaulted: <names>` | Optional columns absent from the header. |
| `unrecognized column ignored` | A column the table doesn't use. |
| `optional table absent` | An optional table is missing. For the skill tables, the message also names the client's columns used instead. |
| `accepted table left unread` | A table that is accepted but not read. |
| `cannot decode CSV text cell in the declared encoding; using absent-value default` | A text cell that is not valid in the manifest's encoding; it takes its default. |
| `cannot decode unread CSV column in the declared encoding` | The same in a column the converter ignores; reported once per column. |
| `duplicate key [...]: ...` | See [Duplicate rows](#duplicate-rows-and---server-choices). |
| `unknown act type is aggressive` | `byActType` above 7. |
| `invalid path ignored` | A `path` on a spawn that doesn't walk a path, in the wrong form. |
| `move type 4 has no movement in the stock server; the spawn is placed as stationary` | A `K_NPCPOS` row with `ActType` 4 or 104. |
| `move type requires a path of 8 × DotCnt ASCII digits; without one the spawn is placed as stationary` | A `K_NPCPOS` row that walks a path without a valid `path`. |
| `0 takes <n> (SVD-112)` | A template's `sSize`, `sBulk`, `sAttackDelay` or `sStandtime` of 0, as a structure that never acts has; it takes 100, 1, 1,000 or 1,000. |
| `strZoneName names no map file; the zone converts without a server map where its client zone does (SVD-147)` | A `ZONE_INFO` map that is found nowhere. |
| `trap event type 3; row skipped`, `unsupported event type; row skipped` | An `EVENT` row whose `Type` is not 1. |
| `event zone is absent from ZONE_INFO; row skipped`, `destination is absent from ZONE_INFO; row skipped` | An `EVENT` row with a missing zone. |
| `weapon is absent from ITEM; template and weapon number kept` | A template weapon that is not an item. |
| `drop row is absent from K_MONSTER_ITEM`, `drop row is unused by templates` | A drop row that is missing or that no template uses. |
| `<n> level row(s) ask 1 experience or no more than the level before (levels ...); the table may be edited` | `LEVEL_UP` values that don't rise. |

The conversion adds further warnings about rows it could not use, for example a template look or zone the client
lacks; they are in the same list.
