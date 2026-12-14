# Changelog

## Unreleased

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
