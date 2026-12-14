# Changelog

## Unreleased

- **Long text values in backups.** A text, ntext or image value stored as a tree of text records is now read when
  its root has the published layout (the root SQL Server 2005 and later write), through its intermediate records to
  its data. A tree whose root has another layout, such as the 1.298 backup's, still leaves its row out with a
  warning. See `crates/mssql-bak/README.md`.
- **Padding.** The trailing spaces of fixed-width (`char` and `nchar`) text columns are removed before any check, in
  CSV exports and backups alike. `EVENT` rows whose `Exec1`–`Exec3` failed only for their padding now convert. See
  "CSV files" in `docs/server-export.md`.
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
