# cs-convert

`cs-convert` turns your own installed Knight Online client (version 1534) and your own server data export into a
content package for the [Crescent Siege engine](https://github.com/crescentsiege/crescentsiege). The client gives
the package its models, textures, sounds, interface and text; the server data export gives it the zones, monsters,
NPCs, items and quests a realm needs.

- **It needs:** a Knight Online 1534 client folder that you own, and a server data export from your own server.
  Optionally, a folder with copies of your server programs.
- **It makes:** a package folder, `ko1534.base`, and a run report, `report.json`, side by side in the output folder
  you choose. The engine's `cs-pack` tool packs that folder into a signed release, and `cs-server` serves it to the
  Crescent Siege client.
- **It ships no game data.** This repository and its downloads hold only the converter. You must own the client
  you convert, and the output is for your own use. Don't share or publish the converted package.

**A realm needs your server data export.** The zones come only from it. Without `--server`, the package still builds
with `cs-pack`, but `cs-server` won't host it: it stops with "release contains no hosted zones". You make the export
yourself from your own server's database, in the
[server data export format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md); `cs-convert` can't make it for you
yet. A conversion of the client alone is only for inspecting the client's own data.

`cs-convert` only reads the client, the export and the server programs. It never changes them, and it never runs a
program: it reads program files as data, to find the game's own wording (see
[The game's own wording](#the-games-own-wording)).

## Contents

- [Quick start](#quick-start)
- [Install](#install)
- [Convert on Linux](#convert-on-linux)
- [Convert on Windows (PowerShell)](#convert-on-windows-powershell)
- [Convert from your server's database backup](#convert-from-your-servers-database-backup)
- [Which client versions convert](#which-client-versions-convert)
- [Build from a recipe](#build-from-a-recipe)
- [Scan a folder of mixed files](#scan-a-folder-of-mixed-files)
- [Import in one step](#import-in-one-step)
- [Import studio](#import-studio)
- [Run the result on the Crescent Siege engine](#run-the-result-on-the-crescent-siege-engine)
- [Options](#options)
- [Troubleshooting](#troubleshooting)
- [Licence](#licence)

## Quick start

The whole path from your client to a game you can log in to, on your own computer. The details are in the sections
below.

1. Get `cs-convert`: download a release or build it ([Install](#install)), and put its folder on your `PATH`.
2. Get the engine's playtest download, `CrescentSiege-0.2.1-cs-playtest-<system>`, from the engine's
   [0.2.1 release](https://github.com/crescentsiege/crescentsiege/releases/tag/v0.2.1), unpack it and put its
   folder on your `PATH` ([Download the engine tools](#download-the-engine-tools)). It holds the playtest realm tool
   `cs-playtest` with the `cs-pack`, `cs-server`, game client and launcher of the same release, and needs no Rust or
   compiler. Building the tools from the engine source also works
   ([Build the engine tools](#build-the-engine-tools)).
3. Have your server data export ready: a folder you made from your own server's database, in the
   [server data export format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md). In place
   of the CSV files, the folder may hold the database's full backup (a `.bak` file from SQL Server 2000 or 2008 to 2022) with the map
   files ([how](#convert-from-your-servers-database-backup)). Without it, `cs-server` can't host the realm.
4. Convert, pack and play: run the block for your system. Replace `~/KnightOnline` or `C:\KnightOnline` with your
   client folder, the one that holds `KnightOnLine.exe`, and `~/KnightOnline-server` or `C:\KnightOnline-server`
   with your server data export folder.

On Linux:

```sh
cs-convert convert --client ~/KnightOnline --server ~/KnightOnline-server --out ~/cs-converted
cs-pack build ~/cs-converted/ko1534.base --out ~/cs-release
cs-pack release --out ~/cs-release --realm ko1534 --channel live --number 1 \
  --created "$(date -u +%FT%TZ)" --package ko1534.base@0.2.1
cs-playtest --package-store ~/cs-release
```

On Windows, in PowerShell:

```powershell
cs-convert convert --client C:\KnightOnline --server C:\KnightOnline-server --out C:\cs-converted
cs-pack build C:\cs-converted\ko1534.base --out C:\cs-release
$created = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
cs-pack release --out C:\cs-release --realm ko1534 --channel live --number 1 --created $created --package ko1534.base@0.2.1
cs-playtest --package-store C:\cs-release
```

When the realm is ready, the game client starts. Log in as `Playtester`, create a character and enter the world.
Press Ctrl-C in the terminal to stop the realm.

Details below:

- the client folder, the server data export and the report: [Convert on Linux](#convert-on-linux) and
  [Convert on Windows](#convert-on-windows-powershell);
- the release and the playtest realm: [Quick path](#quick-path-a-local-playtest-realm);
- running your own realm: [Full path](#full-path-your-own-realm).

## Install

### Download a release

Download two files from this repository's [Releases](https://github.com/Open-KO/cs-convert/releases) page: the
archive for your system and `SHA256SUMS`.

- **Linux:** `cs-convert-<version>-linux-x86-64.tar.gz`
- **Windows:** `cs-convert-<version>-windows-x86-64.zip`

Each archive holds one folder with the executable, this README and the licence files. Check the archive against
`SHA256SUMS` before you unpack it.

On Linux, in the folder with both downloads:

```sh
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf cs-convert-*-linux-x86-64.tar.gz
```

`sha256sum` prints `OK` after the archive's name. The executable is `cs-convert` in the unpacked
`cs-convert-<version>-linux-x86-64` folder.

On Windows, in PowerShell, in the folder with both downloads:

```powershell
$zip = Get-Item cs-convert-*-windows-x86-64.zip
$expected = ((Select-String -Path SHA256SUMS -SimpleMatch $zip.Name).Line -split ' ')[0]
(Get-FileHash $zip -Algorithm SHA256).Hash.ToLower() -eq $expected
Expand-Archive $zip -DestinationPath .
```

The check prints `True`. The executable is `cs-convert.exe` in the unpacked
`cs-convert-<version>-windows-x86-64` folder.

The examples below call the program `cs-convert`. Run it from its folder (`./cs-convert` on Linux,
`.\cs-convert.exe` on Windows), or add the folder to your `PATH`.

### Build from source

Install Rust with [rustup](https://rustup.rs). The `rust-toolchain.toml` file in this repository picks the Rust
version, and rustup installs it on the first build.

- **Linux:** a C and C++ compiler is needed too. On Debian or Ubuntu, `sudo apt-get install build-essential`. On
  Fedora, `sudo dnf install gcc gcc-c++`.
- **Windows:** install the Visual Studio C++ Build Tools ("Desktop development with C++"), for example with
  `winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`.

Then, in a terminal:

```sh
git clone https://github.com/Open-KO/cs-convert.git
cd cs-convert
cargo build --locked --release -p cs-convert
```

The build downloads the engine crates it uses from GitHub. The program is `target/release/cs-convert`
(`target\release\cs-convert.exe` on Windows).

## Convert on Linux

The examples use these folders. Replace them with your own:

| Folder | Example |
| --- | --- |
| Your Knight Online client | `~/KnightOnline` |
| Your server data export | `~/KnightOnline-server` |
| The output | `~/cs-converted` |

Keep the output folder outside the client and export folders. `cs-convert` refuses an output folder inside them.

The client folder is the folder that holds `KnightOnLine.exe` and the game's data folders. `--client` takes that
folder only, not an installer or an archive file:

- **An installer:** install the game first, then point `--client` at the install folder. The installer is a Windows
  program; on Linux, run it with Wine, or install on Windows and copy the install folder.
- **An archive** (for example a `.zip`, `.rar` or `.7z` file): extract it first, for example with 7-Zip
  (`7z x KnightOnline.7z -o"$HOME/KnightOnline"`), then point `--client` at the extracted folder.

`cs-convert` refuses a file, or a folder without `KnightOnLine.exe`, with exit code 2. When the program is one folder
down, for example in `~/KnightOnline/Knight Online`, the message names that folder: give it instead.

The server data export is a folder you make yourself from your own server's database, in the
[server data export format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md).
In place of the CSV files, the folder may hold the database's full backup: the `.bak` file a SQL Server 2000 or 2008 to
2022 server's own backup tool writes, copied in unchanged, with the map files under `maps/` as usual. `cs-convert` reads
the game tables straight from it and needs no database server
([how](#convert-from-your-servers-database-backup)).
A realm needs one or the other: the zones come only from the server data, and `cs-server` won't host a package
without them.

1. Convert the client and your server data:

   ```sh
   cs-convert convert --client ~/KnightOnline --server ~/KnightOnline-server --out ~/cs-converted
   ```

   Without `--server`, the converter converts the client alone. That package builds with `cs-pack`, but `cs-server`
   won't host it; use it only to inspect the client's own data.

   Optional: to take the server's messages in the game's own wording, add `--server-programs` with a folder that
   holds copies of your server programs (see [The game's own wording](#the-games-own-wording)):

   ```sh
   cs-convert convert --client ~/KnightOnline --server ~/KnightOnline-server \
     --server-programs ~/KnightOnline-server-programs --out ~/cs-converted
   ```

   Optional, and not finished yet: to see how much of your Lua quest scripts would convert, add `--quest-scripts`
   with their folder. The converter reads them as text and never runs them. The report's `server.lua_scripts` counts
   the files, the events that convert and those that don't (and why), and names the functions it doesn't know yet.
   These events don't go into the package yet.

2. Wait for it to finish. It prints nothing while it works. A full conversion with server data took under a minute
   on a desktop PC with 6 worker threads, and the output folder took 1.4 GB. Keep twice that free when you convert
   again into the same folder: the new package is written next to the old one before it replaces it.

3. Check the exit code and the report:

   ```sh
   echo $?
   python3 -c 'import json, sys; r = json.load(open(sys.argv[1])); print(r["input"]); print(len(r["errors"]), "errors,", len(r["warnings"]), "warnings")' ~/cs-converted/report.json
   ```

   See [Read the report](#read-the-report) for what the numbers mean.

4. Verify the converted models and terrain against the client:

   ```sh
   cs-convert verify --client ~/KnightOnline --out ~/cs-converted
   ```

   It prints a JSON summary and exits with 0 when every check passes.

### What the output folder holds

```text
~/cs-converted/
  ko1534.base/     the package folder: package.toml and the converted assets
  report.json      the run report
```

`ko1534.base/package.toml` names the package and its version, which is the version of `cs-convert`. The package
folder holds `profile/`, `strings/`, `tables/` and one folder per asset kind (models, textures, sounds, terrain
and so on). With `--server`, the server data is in the same package, marked server-only.

A new run into the same output folder replaces the package only when the run finishes, so an interrupted run leaves
the previous package in place.

### Read the report

`report.json` is a JSON file. The parts to check first:

- `input`: how many files the converter found in the client folder (`indexed`) and how many of them it reads
  (`data`). If `indexed` is very small, `--client` points at the wrong folder.
- `kinds`: for each asset kind, how many files it `found`, `converted`, `skipped` and `failed`.
- `errors`: each file that failed, with the `stage` (`read`, `convert`, `validate` or `output`) and the `reason`.
- `unknown_files`: in a later client, each file its reader refused, with the `reason`: not yet supported, so not an
  error. Its kind counts it as `unknown`.
- `warnings`: known defects in the client files, and inputs that were absent and were given their documented
  default.
- `missing_references`: files that other files name but that the client lacks or that could not be converted.
- `server` (with `--server`): the server data findings (`findings`, each with a `severity` of `error` or
  `warning`), the row counts per table and what was not converted.
- `program_text`: where the game's own wording came from. For each source (`client`, `setup`, `server`):
  `files_scanned` (the program files read), `files_skipped` (too large or unreadable), `found` (the string IDs taken
  from those programs) and `fallback` (the string IDs that kept the plain text). When the source's programs were
  read, each fallback is also a warning naming the string ID and source. `client` also lists, without a warning, the
  `front.` messages the game has no wording for (registration results, the deletion question and the failed area
  load), which always keep the plain text. The report never holds the text itself.
- `stopped_early`: `true` when `--strict` stopped the run before it wrote a package.

### Exit codes

| Code | `convert` | `verify` |
| --- | --- | --- |
| 0 | Success, including runs with warnings. | Every check passed. |
| 1 | At least one file failed (listed under `errors`); the package still holds everything else. Or the run could not finish, for example on a full disk; then the previous package is kept. With `--strict`, also when the server data has an error finding. | A check failed, or the package could not be read. |
| 2 | Invalid arguments, an unreadable client, export or server programs folder, a `--client` that is a file or a folder without `KnightOnLine.exe`, or an output folder inside an input. Nothing is written. | Invalid arguments, an unreadable folder, or a `--client` that is a file or a folder without `KnightOnLine.exe`. |

### The game's own wording

This repository holds none of the game's own text. Most of it is in your client's data files, which the converter
converts. Some messages exist only inside the game's programs. For those the converter ships plain replacement text
and, at conversion time, looks for the original wording in your own program files. It recognises each original by a
fingerprint, so it needs no copy of the text. Each one it finds replaces the plain text in your package.

- **From your client:** the converter reads the client folder's programs (`.exe` files) for the front-end messages
  and version line, the loading-screen lines, the character-creation stat names, the object-use refusal, the quest
  progress and quest guide lines, the sealed-item slot line and the skill-state and familiar messages. It reads the
  settings tool's program (`Option.exe`) in the client folder for the settings window's labels.
- **From your server programs:** with `--server-programs <folder>`, it reads every file directly in that folder
  for the war and temple announcements, the notice frame around them, the war clock and the clan window's alliance
  total, notice title and unknown-rank labels (all of them in the package only with `--server`), and for the
  blocked words for character names.

When a program is missing or doesn't hold an original (for example in another game version), that text stays plain:
without the client's programs, the front-end messages, loading lines, stat names, quest lines and the other client
messages above; without `Option.exe`, the settings window labels; without `--server-programs`, the war, temple and
clan messages, and no character name is blocked unless you give `--name-filter`. The report's `program_text` lists
what was found and what fell back.

The converter only reads the program files, as bytes. It never runs or loads them, and it skips files over 256 MiB.

## Convert on Windows (PowerShell)

The examples use `C:\KnightOnline` for the client, `C:\KnightOnline-server` for the server data export and
`C:\cs-converted` for the output. Replace them with your own.

The client folder is the folder that holds `KnightOnLine.exe` and the game's data folders. `--client` takes that
folder only, not an installer or an archive file:

- **An installer:** install the game first, then point `--client` at the install folder, for example
  `C:\KnightOnline`.
- **An archive** (for example a `.zip`, `.rar` or `.7z` file): extract it first, for example with 7-Zip (right-click
  the file, then **7-Zip** > **Extract to**), then point `--client` at the extracted folder.

`cs-convert` refuses a file, or a folder without `KnightOnLine.exe`, with exit code 2. When the program is one folder
down, for example in `C:\KnightOnline\Knight Online`, the message names that folder: give it instead.

The server data export is a folder you make yourself from your own server's database, in the
[server data export format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md).
In place of the CSV files, the folder may hold the database's full backup: the `.bak` file a SQL Server 2000 or 2008 to
2022 server's own backup tool writes, copied in unchanged, with the map files under `maps/` as usual. `cs-convert` reads
the game tables straight from it and needs no database server
([how](#convert-from-your-servers-database-backup)).
A realm needs one or the other: the zones come only from the server data, and `cs-server` won't host a package
without them.

1. Convert the client and your server data:

   ```powershell
   .\cs-convert.exe convert --client C:\KnightOnline --server C:\KnightOnline-server --out C:\cs-converted
   ```

   Without `--server`, the converter converts the client alone. That package builds with `cs-pack`, but `cs-server`
   won't host it; use it only to inspect the client's own data.

   To take the server's messages in the game's own wording, add `--server-programs` with a folder that holds copies
   of your server programs, as on Linux.

2. Wait. Expect a time and disk use similar to the Linux numbers above.

3. Check the exit code and the report:

   ```powershell
   $LASTEXITCODE
   $report = Get-Content C:\cs-converted\report.json -Raw | ConvertFrom-Json
   $report.input
   "$($report.errors.Count) errors, $($report.warnings.Count) warnings"
   ```

4. Verify:

   ```powershell
   .\cs-convert.exe verify --client C:\KnightOnline --out C:\cs-converted
   $LASTEXITCODE
   ```

The output folder, report and exit codes are the same as on Linux.

## Convert from your server's database backup

You don't have to export your server's tables to CSV files. `cs-convert` can read them straight from the game
database's full backup, the `.bak` file your SQL Server's own backup tool writes. It needs no database server and
runs none, and it reads backups of **SQL Server 2000** and **SQL Server 2008 to 2022**.

1. Make a full backup of your server's game database, the one that holds the table `K_MONSTER`, to a single file.
   In SQL Server Management Studio, use **Back Up** with the backup type **Full** and no compression or encryption.
   In a query window, replace `<your game database>` and the path:

   - On SQL Server 2008 to 2022:

     ```sql
     BACKUP DATABASE [<your game database>] TO DISK = N'C:\backup\game.bak' WITH INIT, NO_COMPRESSION, CHECKSUM;
     ```

     `CHECKSUM` makes the server check every page as it writes the backup. `cs-convert` doesn't verify page checksums
     itself.
   - On SQL Server 2000:

     ```sql
     BACKUP DATABASE [<your game database>] TO DISK = N'C:\backup\game.bak' WITH INIT;
     ```

2. Make the server data folder: put the `.bak` file in it, unchanged, beside the `maps/` folder of the server's map
   files. `export.toml` is optional.

   ```text
   KnightOnline-server/
     game.bak
     maps/
       <map>.smd
       <zone>.evt
   ```

   Don't put CSV files in the same folder; a folder with both is refused. Other backups there, such as an account
   database's, are listed in the report and not read.
3. Convert as usual, with that folder as `--server`. On Linux:

   ```sh
   cs-convert convert --client ~/KnightOnline --server ~/KnightOnline-server --out ~/cs-converted
   ```

   On Windows, in PowerShell:

   ```powershell
   cs-convert convert --client C:\KnightOnline --server C:\KnightOnline-server --out C:\cs-converted
   ```

The package is the same as one converted from the same database's CSV export. Only the game tables are read. Every
other table, such as accounts, characters and logs, stays in the backup: the converter notes its name, columns and
row count in the report and never reads its rows. `report.json` gains a `server_backup` section that lists the
backup's SQL Server release, its date and every table, marked `read`, `personal` or `unknown`.

These stop the run with exit code 2, and the message says what was found:

| Found | Make instead |
| --- | --- |
| A backup from SQL Server 2005 | Restore it on SQL Server 2008 to 2022 and make a new full backup there, or the CSV export. |
| A backup from a release after SQL Server 2022, or an unknown one | The CSV export. |
| A compressed or encrypted backup | A full backup without compression or encryption. |
| A differential, incremental or transaction log backup | A full database backup. |
| A backup striped over several files | A full backup to a single file. |
| CSV files and a backup in the same folder | One or the other. |

A game table that uses page or row compression is treated like a missing table: a required one stops the run, and
the message names it. Rebuild the table without compression and make a new backup, or make the CSV export. The
backup's transaction log isn't replayed, so a backup made while the server was busy may lack its very last changes.
The [server data export format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md#a-database-backup-in-place-of-the-csv-files)
has the details.

## Which client versions convert

| Client | Version name | Converts |
| --- | --- | --- |
| 1534 | `ko1534` | Fully, with its server data. |
| 1.298 US | `ko1298` | The client: its models, textures, sounds, interface, texts and front end, under the same rules as 1534. With its server's database backup and `Map` folder: rows whose large text values are stored as text trees are left out and reported. |
| 1.264 US | `ko1264` | The client: its tables rewritten into the 1534 layouts, its interface under 1.298's older-HUD rules and its older front end ([ko1264.md](docs/versions/ko1264.md)). |
| 1.268 | `ko1268` | As 1.264: the same layouts, with a shorter window table and `_en` tables ([ko1268.md](docs/versions/ko1268.md)). |
| 1.453 US | `ko1453` | The client: eight tables rewritten into the 1534 layouts, and 1534's windows in place ([ko1453.md](docs/versions/ko1453.md)). |
| 1.097 | `ko1097` | As 1.264, with its own window table and older terrain ([ko1097.md](docs/versions/ko1097.md)). |
| 26xx (2613) | read as `ko1534` | Over a 1534 client and 1534 server data: its models, textures, sounds, texts and its own window layouts where they are mapped; the rules and numbers are 1534's ([a 26xx client](#a-26xx-client), [ko2613-windows.md](docs/versions/ko2613-windows.md)). |

`cs-convert` tells the version from the client's own files and records it in the report's `versions` section. A
client's own build number, the `Files` value under `[Version]` in its `Server.ini`, is shown beside the version as
what the client says (`client_says` in the report's `versions` section), for example `ko1298 (client says 1299)`. It
is only shown: the version always comes from the files, since a client's build number does not always match its
data. A 1.298 client converts into the same `ko1534.base` package; where 1.298 lacks something 1534 has (a table
column, a window, the petal weather), that part is left out and the report says so. Its damaged file
`fx/ice_target1_1.fxb` is reported as a warning. A client that matches neither version converts as 1534, and the report warns that the
version was assumed and lists the formats it found. A later client's packs are read in place; its version 7 textures
and the tables in its later table container are reported as found and not decoded. In a client detected as a later
version (2145 or the Steam client, which have no rules of their own yet), a file the readers refuse is not yet
supported: it is listed under `unknown_files` and counted as `unknown` under its kind, not as an error, and
everything that reads is still converted. To read a client as another version than its files show, give `--client-version` with one of
the version names above; the report warns when the files disagree. The details, table by table, are in
[docs/versions/ko1298.md](https://github.com/Open-KO/cs-convert/blob/main/docs/versions/ko1298.md).

Tables that hold displayed text carry a language tail in their file names: `_us` in the 1534 client
(`Data\Texts_us.tbl`), other tails or none in other clients. A client is read with its own tail, taken from its
`UIs` table: `_us` if it has one, else its only tail, else `_en`, then no tail, then the first by name. The report's
`client_tail` and the studio's sources name the tail used; `--client-tail` reads another.

### A 1.298 look over a 1534 client

`--front-end-client` and `--hud-client` take a second client folder whose windows the package draws: the look of
the login and selection screens, and of the HUD and every other window. Only a 1.298 client over a 1534 client is
offered for now, and one folder for both when both are given. The 1534 client's zones, items, effects, texts and
version stay the package's:

```text
cs-convert convert --client ~/ko1534 --hud-client ~/ko1298 --front-end-client ~/ko1298 --out ~/my-realm
```

The second client converts alone first, then its windows replace the first client's of the same name: their layouts
and images, under `ko1298/` where its files differ from the first client's of the same name. A window only the
first client has keeps its own. The look's version then decides what those windows show, as it does in a 1.298
package: a control the 1.298 window lacks is turned off. The cursors follow the HUD. The report's `versions.look`
names the version each part took, and its `look` section lists each window with its source, the files put under
`ko1298/` and the first client's layouts no window draws any more. A second client the converter does not
recognise is refused.

### A 26xx client

A 26xx client (2613) is detected from its files as `ko2613` and read as `ko1534` with its later layouts: the report's
`versions` section shows `client_detected = "ko2613"`, `client = "ko1534"` and `later.layouts = "Ko2613"`.
`--client-version` has no value for it. It converts with:

- the 26xx client, as `--client`;
- a 1534 client, as `--hud-client` and `--front-end-client`: the quest tables are read from it (see
  `--quest-client`), and so are the loading screens and every in-game window that keeps the 1534 layout;
- your 1534 server data, as `--server`, and optionally your server programs, as `--server-programs`.

```sh
cs-convert convert --client ~/ko2613 --hud-client ~/ko1534 --front-end-client ~/ko1534 \
  --server ~/KnightOnline-server --server-programs ~/KnightOnline-server-programs --all --out ~/my-realm
```

What it leaves out: the rules and the numbers (combat, items, skills, quests, wars) are 1534's and your server
data's, not the 26xx client's, and its own quest tables are kept as `tables/ko/` tables only. Each 26xx
window draws its own layout where the converter maps it; the others keep the 1534 layout. `report.json` lists them
under `/look/later_windows`, each with why. The 26xx look's text is drawn in a Verdana-metric family, as its client
draws it.

The front end is the 26xx client's own, not 1534's: the login and its world list, the nation choice and its
confirmation, the character selection with its four places, the character creation and the introduction draw the
26xx windows, in the 26xx scenes and camera paths. Only the loading screens keep the 1534 look. The 26xx client has
no front-end music or splash sound of its own, so neither plays; the report names both as absent.

## Build from a recipe

A recipe is a small TOML file that names your client folder, your server data and the options of a conversion, so
the same conversion can run again with one command:

```text
cs-convert build ~/my-realm.toml
```

`build` writes exactly what `convert` writes with the same folders and options: the package and `report.json` in the
recipe's output folder, with the same exit codes.

```toml
format = 1

[[source]]
id = "client"
kind = "client"
path = "KnightOnline"

[[source]]
id = "server"
kind = "server"
path = "KnightOnline-server"

# Which source each part of the game comes from. All client parts take the same client folder for now.
[layers]
front_end = "client"
hud = "client"
zones = "client"
items = "client"
effects = "client"
strings = "client"
server = "server"

[output]
dir = "cs-converted"

# `convert` options, by name without the leading `--`.
[options]
npc-hostility = "literal"
ko-neutral-town = true
```

- **`[[source]]`:** one per folder, each with an `id` of lower-case letters, digits, `-` or `_`, its `kind`
  (`client` or `server`) and its `path`. A server source is the export folder, or the folder holding your database
  backup and its `maps` folder.
- **`[layers]`:** `front_end`, `hud`, `zones`, `items`, `effects` and `strings` name the client source, and must
  all name the same one, except that `front_end` and `hud` may name a second client source, a
  [1.298 look](#a-1298-look-over-a-1534-client); `server` names the server source and may be left out for a
  client-only conversion.
- **`[output]`:** `dir` is the folder `--out` takes. `realm` and `channel` name the release `build --pack` makes
  (see below). `package` may be left out; if given, it must be the package the build writes, `ko1534.base@` and the
  version of `cs-convert`.
- **`[options]`:** any `convert` option except `client`, `server`, `front-end-client`, `hud-client`, `out` and
  `only`, named without the leading
  `--`, with the values `convert` takes: `true` or `false` for an option that takes no value, such as
  `strict = true`; one value for an option that takes one, such as `jobs = 4` or `server-programs = "programs"`; and
  a list for an option you can give more than once, such as `ko-preview-npcs = [10, 20]`. The options that need
  server data in `convert` need a `server` layer here. A recipe converts everything it chooses, so `only` is not
  an option.

Relative paths are relative to the recipe's folder, in `[options]` too: saved as `~/my-realm.toml`, the example
reads `~/KnightOnline` and `~/KnightOnline-server` and writes to `~/cs-converted`. An unknown key, an id no source has, or a value `convert` would
refuse stops `build` with exit code 2 and a message naming it, before anything is written.

### Pack a release in the same run

With `--pack`, `build` also packs the converted package into a release, as `cs-pack build` and `cs-pack release`
would with the same realm, channel, number and time:

```text
cs-convert build ~/my-realm.toml --pack --number 1 --created 2026-12-13T00:00:00Z
```

- The recipe's `[output]` must give `realm` and `channel`, for example `realm = "my-realm"` and `channel = "live"`.
- The release store is the `store` folder in the output folder. It holds the unsigned release,
  `channels/<channel>.release`, and its package, as `cs-pack release` leaves them; use it as you would that store.
- `--number` is the release number, 1 if you leave it out. Give each new release of a channel a higher number.
- `--created` is the release time in RFC 3339. Without it, `build` takes the time from `SOURCE_DATE_EPOCH` (Unix
  seconds), as `cs-pack release` does, and stops if that isn't set either.
- The same recipe, number and time give the same release, byte for byte.
- `build` packs only a conversion in which no file failed. If any file failed, it writes the package folder and
  `report.json` as `convert` does, packs nothing, says so, and exits with code 1; fix the failures and build again
  to pack. If the conversion stopped before writing a package (with `strict`), nothing is packed either.
- A packing failure exits with code 1 and a message that starts with `packing:`.

## Scan a folder of mixed files

`scan` says what a folder holds before anything is converted: clients, database backups and exports, folders of
server maps, quest scripts, server programs, archives and earlier outputs, with their versions, how well they fit,
and complete commands to run.

```text
cs-convert scan ~/realm-files
cs-convert scan --json ~/realm-files > scan.json
```

- **It only reads.** It runs no program it finds, changes nothing, opens no archive and follows no link. It looks at
  most 8 folders deep and at 500,000 entries, and says so when it reaches a limit.
- **`sources`:** each find with its kind, its path in the scanned folder, its version, what its files claim, why it
  is that kind (`evidence`) and the codes of what it lacks (`missing`). Two copies of one client are separate finds,
  the second naming the first in `same_as`.
- **`fit`:** for each database and folder of maps, how many of the database's zones find their map there by name;
  for each database and client, how many of its zones and items the client has.
- **`proposals`:** best first, each an `import` command as a list of arguments, with `<OUT>` for the new output folder
  you choose, what to expect and its warnings. Mixed versions give a proposal only where a look allows it: a 1.298
  client's look over a 1534 client, or a 1534 client's windows under a later client (see
  [Which client versions convert](#which-client-versions-convert)). Among equals, the client with more of the
  database's zones and items comes first. `expect.maps_missing` lists the zones without a server map (at most 64),
  each with the map file its database names, and, as a hint only, any map file found of the same name with another
  date (`name_0730.smd` beside `name_1220.smd`).
- **`needs`:** what stops a proposal, each with a code, a sentence and what would satisfy it.
- **Exit code:** 0 with a proposal, 1 without one, 2 when a folder given is not a folder.

Names found in the files are printed as data: JSON strings, or quoted in the text form.

An AI assistant helping you can follow [AGENTS.md](AGENTS.md), its guide to `scan`, `import` and hosting the result;
`cs-convert guide` prints the same text.

## Import in one step

`import` converts and packs in one run, with no recipe:

```text
cs-convert import --client ~/ko-client --server ~/ko-server --out ~/my-realm-import
```

- **What it writes:**
  - `convert/` holds exactly what `convert` writes: the package folder and `report.json`.
  - `store/` holds the release that `cs-pack build` and then `cs-pack release --number 1` would make of that
    package.
  - `report.html` is the same for people to read (below).
  - `inventory.json` lists every source, every file of each and every table of a database backup, each with one
    status (below).
  - `import.log` lists the run's steps.
  - `crescentsiege-support-<date>.zip`, when asked for (below).
  - `summary.json`, written last whatever the outcome: the exit code and its meaning, the client's and server's
    versions, counts (zones with and without a server map, spawns kept, moved and dropped, items, quests and
    scripts), at most 20 `problems` by importance (each with its code, count and one example) and `next`, the exact
    commands that host the release and open the report.
  - `import-state.json` records each finished stage (convert, scan, and pack with release) with the sizes, times
    and a hash of the files it read.
- **Running it again:** into the same `--out`, `import` keeps each stage whose inputs are unchanged and whose output
  is still there, and redoes everything from the first stage whose inputs changed. A changed source file redoes the
  conversion and everything after it; a changed `--realm`, `--channel` or `--created` redoes only the release. A
  stage that is redone starts from an empty `convert/` or `store/`.
- **Sources:** `--client` and `--server` can each be given more than once; the first of each is converted, and the
  others are only inventoried.
  `--server` takes the export's folder, a folder holding the database backup, or the backup (`.bak`) itself.
- **Release options:** `--realm` (default `ko1534`), `--channel` (default `live`) and `--created` (the release time,
  in RFC 3339).
  - Without `--created`, the release time is the newest modification time among the files of the converted client
    and server.
  - So the same input gives the same release, byte for byte.
- **Convert options:** every `convert` option works as it does for `convert`, anywhere on the command line, for
  example `--server-programs` or `--strict`.
- **The inventory:**
  - `sources`: each source's id (`client-1`, `server-1`, ...), role, form (`backup` or `csv`, for a server), path as
    given, version, the build the client says it is and the detection's fingerprint.
  - `files`: each file's source, path, size, SHA-256 (not for files a scan never opens), format, variant and status.
  - `tables`: each backup table's source, backup file, name, status (with why when unused or unknown), catalog row
    count and columns with their types. A table the conversion never reads is `unused`; one it knows but refused is
    `unknown`.
    No row of any table is in it.
  - **Statuses:**
    - `converted`. A file nothing refers to that `--all` writes anyway is `converted`, with why "carried by --all";
    - `unused`, with why (a program, a log, settings, a file nothing refers to, a source that is only inventoried,
      or a file of no kind the converter reads, or that its reader refuses, when the release doesn't need it);
    - `unknown`: a later client's file its reader refused, or a file in the server folder that isn't part of the
      export;
    - `damaged`: a file the conversion needed that its reader refused;
    - `failed`: read, but its conversion stopped;
    - `personal`, for backup tables of accounts, characters, clans, mail and logs.
  - Only a file the conversion needed and couldn't read or convert is `unknown`, `damaged` or `failed`, so an
    untouched stock client imports with exit 0.
  - It is sorted by source and path and holds no clock time, so the same input gives the same file.
- **Exit codes:**
  - 0: a release, everything known.
  - 1: a release in which something is unknown, damaged or failed, in any source.
  - 2: refused, as `convert` refuses.
  - 3: packing or the release failed.
- **The report** (`report.html`): one page to open in a browser, with no script and nothing loaded from elsewhere.
  - **What we found:** each source's version, form, size, and file and table counts.
  - **What will work:** the game's features the release carries.
  - **What won't work, and why:** the unknown, damaged and failed files and the missing features, grouped by reason.
  - **What you can do:** one thing to do per reason.
  - **Coverage by area:** converted, unused, unknown, damaged and failed counts for the world, characters, items,
    skills, the interface, quests and server data.
  - **Support:** where to write, and the support ZIP.
- **The support ZIP** (`crescentsiege-support-<date>.zip`): made when something is unknown, damaged or failed, for
  sending to the address the report names.
  - **When:** `--support-zip yes` makes it and `no` doesn't. `ask`, the default on a terminal, lists what it would
    hold and asks; elsewhere the default is `no`. `cs-convert support-zip <out> [--yes]` makes it later from the
    folder an `import` wrote, the same ZIP for the same folder.
  - **What it holds:** a `README.txt`; `inventory.json`, `report.html`, `versions.json` (the converter's and each
    source's version) and `import.log`; `schema/<source>/<backup>.json` with each backup table's name, columns,
    types and row count; and under `files/<source>/` the unknown, damaged and failed files, up to `--support-cap`
    (50 MB by default).
  - **What it never holds:** a database file (`.bak`, `.mdf`, `.ldf` and the like); a file named or shaped like
    settings, a log, credentials or a data export (`.ini`, `.log`, `.txt`, `.cfg`, `.csv` and the like); from a
    server source, a file outside its top folder, `maps/` and `quests/`; and any row of any table. Each such file,
    and each one over the cap, is listed in `files-over-cap.json` with its size, SHA-256 and why.
  - **Paths:** every source folder is written as its id (`client-1`, `server-1`, ...), and the output folder as
    `<out>`.

## Import studio

The import studio is a window for the same work: see what your client folder and server data hold, choose which
source each part of the game comes from, preview it, and save or build the recipe.

```text
cs-convert studio [--workspace <folder>] [--client <folder>]... [--server <folder or .bak>]...
```

Sources given on the command line are added and scanned when the window opens; you can also add them in the
window. The studio keeps its scan cache, recipes and previews in its workspace folder (`--workspace`, by default a
`cs-convert/studio` folder in your user data folder). It only reads your sources: nothing is ever written into them.

The window has six tabs on the left and the preview on the right:

- **Sources:** add a client folder, a server data folder or a database backup (`.bak`) with the system's folder
  and file dialog, or type its path and press Enter or an **Add** button. A new source is scanned at once, once the
  studio has found it exists; a path that does not exist is refused with a message. Each source shows its kind,
  path, detected version, language tail, size, file count and scan state. Beside the version is the build the client's
  `Server.ini` gives, for example `unknown (client says 1861), converts as ko1534`. **Scan** reads them again,
  with a progress bar and a **Cancel scan** button; scanning again reads only the files that changed. A scan reads
  several files at a time, using every core of your processor.
- **Index:** every file and server table of the scanned sources in one list, with filters by kind, source and
  status and a search by name, path or Crescent Siege asset ID. Select an entry and choose **Preview** (or
  double-click it).
- **Features:** each game feature (front end, HUD, zones, items, skills, quests and so on) is complete, partial or
  absent, for the current choices or for one source. A partial feature lists what is missing and which of your
  other sources has it. Zones need the server's map for every zone the server data lists: without them the realm
  hosts no zone, so zones are not complete. The HUD and the zones can be previewed from here.
- **Choices:** the source of each part of the game (front end, HUD, zones, items, effects, texts and server data).
  Click a part to move to its next source. Below, the number check between the chosen client and server data: item,
  monster and NPC numbers the client lacks (errors) and client rows the server data lacks (notes).
- **Recipe:** the output folder, realm, channel and package, then **Save** and **Load** for recipe files and
  **Build**. Build runs exactly what `cs-convert build` runs on the current choices; tick the pack box to pack a
  release as `build --pack` does, with its release number and time.
- **Report:** what each source's scan found, the last build's `report.json` (errors, warnings and missing
  references), and the index's unknown and damaged entries.

Layouts, the UI table (for the HUD), characters, models, the zones table and effect bundles (`.fxb`) have previews. A
preview converts only the selected file and what it refers to, with `convert`'s own code: a layout with its images,
the UI table that registers it and the texts; the HUD's windows the same way; a model or character with its parts,
textures and clips; an effect bundle with its effect shapes and the textures its parts draw.
A zone preview converts the zones table with all its zones, since the table converts them together. The result goes
into a temporary package in the workspace's `previews` folder, and the preview shows it with the engine's viewport:
a layout window or the whole HUD at a resolution you choose, a model, a character in its default pose or in each of
its clips, a zone from its start position, or an effect, played in a loop. An effect plug (`.n3fxplug`) and the
effect table have no preview of their own: preview the bundles they name. Drag to turn the camera, drag with the middle button to move it and
use the wheel to zoom. While the next preview converts and loads, the one before stays shown. A preview starts at
once, even during a scan; choosing another preview, or **Cancel**, stops the one still converting. If the conversion
fails, the preview lists its report lines instead. When a layout's conversion writes no window registry (the client
has no UI table, or one in another version's layout), the layout is shown alone, in its own place, and the status
line says why; the HUD preview then fails, with the same reason. Either way the report names the UI table looked for
and what the client has instead.

The window keeps answering while the dialog is open, a scan runs or a preview converts: scans, previews, builds and
the dialog all run in the background. While a preview converts, a scan leaves two of your processor's cores to it
(and keeps at least one).

Drag the edge of a column's header to make the column wider or narrower, or double-click the edge to fit the column
to its widest visible cell. The studio keeps each table's widths in its workspace for the next start. A table
wider than its panel scrolls sideways with its bar at the bottom, a sideways wheel, or the wheel with Shift held. A
path or name too wide for its column is shortened in the middle with `…`, keeping its start and its file or folder
name; hold the pointer over it to see the whole text.

For now:

- A build takes one client folder for every client part of the game but the front end and the HUD, which may take
  a 1.298 client over a 1534 one ([a 1.298 look](#a-1298-look-over-a-1534-client)).
- An effect preview plays no sound and has no timeline or speed controls.
- The window needs a desktop session. On Linux the folder and file dialog is the desktop portal's
  (`xdg-desktop-portal`); without one, type the paths instead.

## Run the result on the Crescent Siege engine

The converted package runs on the Crescent Siege engine at version `v0.2.1`, the version this `cs-convert` is built
against. Use that engine version, or a later one, to pack and serve it.
You need two engine tools: `cs-pack`, which packs the package folder into a release, and `cs-server`, the game
server. The engine's [v0.2.1 release](https://github.com/crescentsiege/crescentsiege/releases/tag/v0.2.1) offers
both as downloads for Linux and Windows, and a playtest download that holds the playtest realm tool, `cs-playtest`,
with both tools, the game client and the launcher ([Download the engine tools](#download-the-engine-tools)); you can
also build them from the engine source ([Build the engine tools](#build-the-engine-tools)).

### Download the engine tools

From the engine's [v0.2.1 release](https://github.com/crescentsiege/crescentsiege/releases/tag/v0.2.1), download
`SHA256SUMS` and the archives for your system.

For the [quick path](#quick-path-a-local-playtest-realm), the playtest download is all you need:

- **Linux:** `CrescentSiege-0.2.1-cs-playtest-linux-x86-64.tar.gz`
- **Windows:** `CrescentSiege-0.2.1-cs-playtest-windows-x86-64.zip`

It holds `cs-playtest` and the `cs-pack`, `cs-server`, `cs-client` and `cs-launcher` of the same release. It needs no
Rust or compiler. Keep the programs in its folder together: `cs-playtest` runs the ones beside it.

For the [full path](#full-path-your-own-realm), download `cs-pack` and `cs-server` on their own:

- **Linux:** `CrescentSiege-0.2.1-cs-pack-linux-x86-64.tar.gz` and
  `CrescentSiege-0.2.1-cs-server-linux-x86-64.tar.gz`
- **Windows:** `CrescentSiege-0.2.1-cs-pack-windows-x86-64.zip` and
  `CrescentSiege-0.2.1-cs-server-windows-x86-64.zip`

Each archive holds one folder of the archive's name, with the programs, a `README.txt` and the licence files. Check
the archives against `SHA256SUMS` before you unpack them, as for `cs-convert`
([Download a release](#download-a-release)).

On Linux, in the folder with the playtest download:

```sh
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf CrescentSiege-0.2.1-cs-playtest-linux-x86-64.tar.gz
export PATH="$PWD/CrescentSiege-0.2.1-cs-playtest-linux-x86-64:$PATH"
```

`sha256sum` prints `OK` after the archive's name. For `cs-pack` and `cs-server` on their own:

```sh
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf CrescentSiege-0.2.1-cs-pack-linux-x86-64.tar.gz
tar -xzf CrescentSiege-0.2.1-cs-server-linux-x86-64.tar.gz
export PATH="$PWD/CrescentSiege-0.2.1-cs-pack-linux-x86-64:$PWD/CrescentSiege-0.2.1-cs-server-linux-x86-64:$PATH"
```

On Windows, in PowerShell, in the folder with the playtest download:

```powershell
$zip = Get-Item CrescentSiege-0.2.1-cs-playtest-windows-x86-64.zip
$expected = ((Select-String -Path SHA256SUMS -SimpleMatch $zip.Name).Line -split ' ')[0]
(Get-FileHash $zip -Algorithm SHA256).Hash.ToLower() -eq $expected
Expand-Archive $zip -DestinationPath .
$env:PATH = "$PWD\CrescentSiege-0.2.1-cs-playtest-windows-x86-64;$env:PATH"
```

For `cs-pack` and `cs-server` on their own:

```powershell
foreach ($tool in 'cs-pack', 'cs-server') {
  $zip = Get-Item "CrescentSiege-0.2.1-$tool-windows-x86-64.zip"
  $expected = ((Select-String -Path SHA256SUMS -SimpleMatch $zip.Name).Line -split ' ')[0]
  (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower() -eq $expected
  Expand-Archive $zip -DestinationPath .
}
$env:PATH = "$PWD\CrescentSiege-0.2.1-cs-pack-windows-x86-64;$PWD\CrescentSiege-0.2.1-cs-server-windows-x86-64;$env:PATH"
```

Each check prints `True`. The `export` and `$env:PATH` lines last for that terminal only; repeat them in a new
terminal, or add the folders to your `PATH` for good.

### Build the engine tools

Instead of downloading the engine tools, you can build them from the engine source. Install the engine's
[requirements](https://github.com/crescentsiege/crescentsiege/blob/v0.2.1/README.md#requirements) first: Rust
through rustup, a C and C++ compiler, CMake, and on Linux the development packages it lists. Then:

```sh
git clone --branch v0.2.1 https://github.com/crescentsiege/crescentsiege.git ~/crescentsiege
cd ~/crescentsiege
rustup toolchain install
cargo build --locked --release -p cs-pack -p cs-server
export PATH="$HOME/crescentsiege/target/release:$PATH"
```

In PowerShell on Windows:

```powershell
git clone --branch v0.2.1 https://github.com/crescentsiege/crescentsiege.git C:\crescentsiege
cd C:\crescentsiege
rustup toolchain install
cargo build --locked --release -p cs-pack -p cs-server
$env:PATH = "C:\crescentsiege\target\release;$env:PATH"
```

The first build takes several minutes. The `export` and `$env:PATH` lines last for that terminal only; repeat them
in a new terminal. A source build has no `cs-playtest` on your `PATH`: for the quick path, run
`cargo run --release -p cs-playtest --` from the engine folder wherever the steps below run `cs-playtest`. It builds
the server, client and launcher on its first start.

### Quick path: a local playtest realm

`cs-playtest` starts a private realm on your own computer, with a fresh database and two test accounts, and starts
the game client against it. It works on Linux and Windows. It comes in the engine's playtest download with the
`cs-pack`, `cs-server`, game client and launcher it runs ([Download the engine tools](#download-the-engine-tools)),
and the steps below use the programs from that download's folder on your `PATH`. See the engine's
[local playtest guide](https://github.com/crescentsiege/crescentsiege/blob/v0.2.1/docs/playtest.md#from-a-release-download)
for how a run from the download works.

1. Pack the converted package into a release. The package version, `0.2.1` here, is the `version` in
   `ko1534.base/package.toml`, the same as `cs-convert --version`.

   ```sh
   cs-pack build ~/cs-converted/ko1534.base --out ~/cs-release
   cs-pack release --out ~/cs-release --realm ko1534 --channel live --number 1 \
     --created "$(date -u +%FT%TZ)" --package ko1534.base@0.2.1
   ```

   In PowerShell:

   ```powershell
   cs-pack build C:\cs-converted\ko1534.base --out C:\cs-release
   $created = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
   cs-pack release --out C:\cs-release --realm ko1534 --channel live --number 1 --created $created --package ko1534.base@0.2.1
   ```

   This packs the conversion with your server data from [Convert on Linux](#convert-on-linux) or
   [Convert on Windows](#convert-on-windows-powershell). `cs-pack build` took about two minutes, and the release
   folder took 360 MB. It prints warnings about table rows the package lacks; they don't stop the release.

2. Start the realm:

   ```sh
   cs-playtest --package-store ~/cs-release
   ```

   In PowerShell, `cs-playtest --package-store C:\cs-release`.

   When the realm is ready, the tool prints the realm's port, the passwords of the test accounts `Playtester` and
   `PlaytestGM`, and the client command, then starts the client. Log in as `Playtester`, create a character and
   enter the world. Any new account name and password also logs in: the playtest realm creates the account.

3. To stop the realm, press Ctrl-C in the tool's terminal, or run `cs-playtest --stop` from another terminal.

A playtest realm serves your release as it is, so it plays through the direct client, not the launcher. Each start
makes a new database.

### Full path: your own realm

These steps run a realm on one Linux computer that the launcher can add. On Windows, use the quick path above;
the hosting guide's [Windows](https://github.com/crescentsiege/crescentsiege/blob/v0.2.1/docs/hosting.md#windows)
section covers `cs-server` there. The engine's
[hosting guide](https://github.com/crescentsiege/crescentsiege/blob/v0.2.1/docs/hosting.md) explains each part in
detail, including hostnames, trusted TLS certificates, an HTTPS content host, a systemd service and backups. The
commands below need `openssl` and `python3`, and the engine tools on your `PATH`.

1. **Make a content signing key.** Keep it private, outside the realm folder.

   ```sh
   mkdir -p ~/.config/crescent
   cs-pack keygen --out ~/.config/crescent/realm-signing.pem
   ```

   It prints the key ID, then a line like `{ id = "…", key = "…" }`. Keep that line for the realm file.

2. **Pack, compose and sign the release.**

   ```sh
   mkdir -p ~/cs-realm && cd ~/cs-realm
   cs-pack build ~/cs-converted/ko1534.base --out ./release-1
   cs-pack release --out ./release-1 --realm ko1534 --channel live --number 1 \
     --created "$(date -u +%FT%TZ)" --package ko1534.base@0.2.1
   cs-pack sign ./release-1/channels/live.release --key ~/.config/crescent/realm-signing.pem
   ```

   Your server data is in the release as server-only assets. `cs-pack release` lists their blobs
   in `release-1/server-only.txt`, and only the game server reads them.

3. **Make a TLS certificate** for the game server, and print its pin:

   ```sh
   openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 365 \
     -subj /CN=127.0.0.1 -addext subjectAltName=IP:127.0.0.1 -keyout server.key -out server.crt
   openssl x509 -in server.crt -pubkey -noout | openssl pkey -pubin -outform DER \
     | openssl dgst -sha256 -binary | base64
   ```

4. **Write the realm file**, `~/cs-realm/ko1534.csrealm`. Paste the key line from step 1 into `content_keys` and the
   pin from step 3 into `tls_pins`:

   ```toml
   id = "ko1534"
   name = "My Knight Online realm"
   channel = "live"
   content_url = "http://127.0.0.1:8080"
   content_keys = [{ id = "<content key ID>", key = "<content public key>" }]
   tls_pins = ["<pin>"]

   [login]
   host = "127.0.0.1"
   port = 15100
   ```

   Then check the signed release against it:

   ```sh
   cs-pack verify ./release-1 --realm-file ./ko1534.csrealm
   ```

   It prints `verified <count> assets`.

5. **Configure the game server.** Save this as `~/cs-realm/server.toml`. Paths in it are relative to its folder.

   ```toml
   [login]
   address = "127.0.0.1"
   port = 15100

   [world]
   address = "127.0.0.1"
   port = 15101

   [tls]
   cert = "server.crt"
   key_file = "server.key"

   [content]
   release_dir = "release-1"
   realm_file = "ko1534.csrealm"

   [storage]
   path = "realm.sqlite"
   ```

6. **Check the content, create the database and an account, and start the server.**

   ```sh
   cs-server check-content --config server.toml
   cs-server migrate --config server.toml
   cs-server account create Player1 --config server.toml --generate-password
   cs-server run --config server.toml
   ```

   `check-content` ends with a line like `release ko1534/live #1: checked … server-side asset(s), … hosted
   zone(s), 0 problem(s)`, and its warnings don't stop the server. `account create` prints the account's password
   once; copy it. The server logs `cs-server ready` when players can connect. Leave it running, and stop it with
   Ctrl-C.

7. **Serve the content to the launcher.** The launcher downloads the release from `content_url`. In a second
   terminal, publish everything except the server-only blobs, and serve it on your own computer only:

   ```sh
   cd ~/cs-realm
   rm -rf public && mkdir public
   cp -rl release-1/blobs release-1/channels public/
   while read -r hash; do rm -f "public/blobs/${hash:0:2}/$hash"; done < release-1/server-only.txt
   cp ko1534.csrealm public/
   python3 -m http.server 8080 --bind 127.0.0.1 --directory public
   ```

   `cp -rl` links the files instead of copying them, so `public` takes no extra space.

8. **Connect with the launcher.** Download the launcher from the engine's
   [v0.2.1 release](https://github.com/crescentsiege/crescentsiege/releases/tag/v0.2.1) and open the realm file
   with it: start the launcher with the file's path, for example
   `./CrescentSiege-0.2.1-linux-x86-64.AppImage ~/cs-realm/public/ko1534.csrealm`. Accept the realm, press
   **Install**, then **Play**, and log in as `Player1` with the printed password.

To run the realm on another computer of yours, follow the hosting guide's
[game content](https://github.com/crescentsiege/crescentsiege/blob/v0.2.1/docs/hosting.md#game-content),
[realm file](https://github.com/crescentsiege/crescentsiege/blob/v0.2.1/docs/hosting.md#realm-file-and-news) and
[ports and TLS](https://github.com/crescentsiege/crescentsiege/blob/v0.2.1/docs/hosting.md#ports-and-tls)
sections. The converted content is for your own use: don't publish it.

## Options

`cs-convert --help` and `cs-convert <command> --help` list every option.

**Run from a script or an assistant:** no command asks a question when its input is not a terminal. `import`'s
`--support-zip` is then `no`. A run that takes longer than 30 seconds writes
`cs-convert <command>: still working (<stage>), <time>` to standard error every 30 seconds, so a slow run can be told
from a stopped one. Standard output holds only the result, and nothing is coloured.

### `convert`

```text
cs-convert convert --client <folder> --out <folder> [options]
```

| Option | What it does |
| --- | --- |
| `--client <folder>` | Your Knight Online 1534 client folder: the folder that holds `KnightOnLine.exe` and the game's data folders. Required. A folder only: install an installer or extract an archive first, then give that folder. |
| `--out <folder>` | The output folder. Required. It must not be inside the client or export folder. |
| `--server <folder>` | Your own server data export folder, in the [server data export format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md). In place of the CSV files, the folder may hold the server database's full backup (a `.bak` file from SQL Server 2000 or 2008 to 2022) with the map files ([details](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md#a-database-backup-in-place-of-the-csv-files)). Adds the server data, including the zones, to the package. A realm needs it: without it, `cs-server` won't host the package. |
| `--client-version ko1534\|ko1298\|ko1264\|ko1268\|ko1453\|ko1097` | Read the client as this version instead of the version its files show ([which versions convert](#which-client-versions-convert)). The report warns when the files disagree. |
| `--client-tail <tail>` | Read the client's tables that hold displayed text with this language tail (such as `_en`, or `none` for no tail) instead of the client's own ([which versions convert](#which-client-versions-convert)). |
| `--front-end-client <folder>` | Draw the login and selection screens from this 1.298 client's windows, over a 1534 client ([a 1.298 look](#a-1298-look-over-a-1534-client)), or from this 1534 client's under a 26xx client ([a 26xx client](#a-26xx-client)). Not with `--only`. |
| `--hud-client <folder>` | Draw the HUD and every other window from this 1.298 client's windows, over a 1534 client ([a 1.298 look](#a-1298-look-over-a-1534-client)), or, under a 26xx client, the windows that keep the 1534 layout from this 1534 client's ([a 26xx client](#a-26xx-client)). Not with `--only`. |
| `--quest-client <folder>\|none` | With a later client over 1534 server data: read the quest tables, as one set, from this 1534 client, or from none. By default they come from the `--hud-client` folder when that is a 1534 client. The later client's own quest tables are kept as `tables/ko/` tables only. Not with `--only`. |
| `--server-version ko1298\|ko1534` | With `--server`: read the server data as this version. Only the 1534 server data is read for now; another value is reported as a warning. |
| `--server-choices <file>` | With `--server`: a TOML file that picks which row to keep when the export has two rows with the same key ([format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md#duplicate-rows-and---server-choices)). Without it, the converter keeps the first and reports the choice as a warning. |
| `--server-rates <file>` | With `--server`: your realm's experience rates, a TOML file kept outside the export folder ([format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md#the-rates-file---server-rates)). Each value replaces that monster's or NPC's experience. An error in the file stops the run with exit code 2. |
| `--server-maps <folder>` | With `--server`: another server's export or backup folder, for the same client version, holding its map files and its `ZONE_INFO`, for a server source that came without its own maps (a database backup alone). Each zone whose map the server source lacks takes the map of the same name from that folder, else the map that folder's `ZONE_INFO` gives for the same zone number; a zone with neither gets no server data. A zone that takes a map also takes that folder's event script (`<zone>.evt`) for the zone, when there is one. Only that folder's maps, event scripts and `ZONE_INFO` are read. The report lists every zone's map and where it came from, each map taken is a warning, and a spawn with no walkable ground of the taken map in its area is dropped and reported. An unreadable folder stops the run with exit code 2. |
| `--npc-hostility peaceful\|literal` | With `--server`: `peaceful` (the default) makes NPCs from the NPC table unattackable and ignore players. `literal` keeps the export's own settings. |
| `--quest-random-rewards pick\|none` | With `--server`: `pick` (the default) turns a quest's random reward into a reward the player chooses. `none` leaves random rewards out. |
| `--councillor-entry` | With `--server`: use entry 1100 for the councillors spawned in the three war zones. |
| `--jobs <N>` | Use N worker threads. The default is one per CPU thread. |
| `--only <kind,...>` | Convert only these asset kinds (the names under `kinds` in the report), plus the files they depend on. |
| `--all` | Also convert files of the selected kinds that nothing in the client refers to. |
| `--strict` | Stop at the first file that fails. The run then writes only the report, keeps the previous package and exits with 1. |
| `--name-filter <file>` | Your realm's blocked words for character names (see below). Without it, the words found in your server programs are blocked, or none. |
| `--server-programs <folder>` | A folder with copies of your server programs. The converter reads every file directly in it (not in subfolders) for the server's messages in the game's own wording ([details](#the-games-own-wording)). An unreadable folder, or a folder that holds the output folder, stops the run with exit code 2. |

The `--ko-…` options choose between the original game's behaviour and the default conversion. All of them except
the last three need `--server`.

| Option | What it does |
| --- | --- |
| `--ko-neutral-town` | Forbid fighting between players in the neutral town. |
| `--ko-familiars-enabled true\|false` | Turn familiars and guards on (the default, `true`) or off. |
| `--ko-familiars-stock-command-window` | Use the original guard-command window where the engine supports it. |
| `--ko-preview-npcs <id,...>` | NPC IDs that open the preview window. |
| `--ko-fortune-npcs [<id,...>]` | NPC IDs that open the fortune draw. The default is `19005`. Give the option with no IDs to turn it off. |
| `--ko-disguise-consume-opener` | Use up the disguise item before showing its form choices. |
| `--ko-rental-beginner-hours <hours>` | How long a rented item from the category shop lasts, from 1 to 8760 hours. The default is 24. |
| `--ko-scroll-resurrection stock` | Give the resurrection scrolls no effect, as the original server does. |
| `--ko-continuance stock` | Convert the continuance skills without their extension, as the original server does. |
| `--ko-pvp-everywhere` | Recorded in the report only. It changes nothing yet. |

#### Blocked character names

Without `--name-filter`, the package blocks the words found in your server programs when you give
`--server-programs`, and no names otherwise. To block your own words instead, write a TOML file with one `[[row]]`
table per word, each holding `word = "<word>"` (1 to 64 bytes), and pass it with `--name-filter`; its words replace
the ones found. A new or renamed character is refused when its name, spaces removed, contains one of the words with
the same letter case. A key other than `row` or `word`, a missing word, or a word that is not a string or is too
long stops the run with exit code 2.

```toml
[[row]]
word = "admin"

[[row]]
word = "moderator"
```

### `build`

```text
cs-convert build <recipe>
```

Runs the conversion a recipe describes ([Build from a recipe](#build-from-a-recipe)), with `convert`'s output and
exit codes.

### `import`

```text
cs-convert import --client <dir>... [--server <dir or .bak>]... --out <dir> [--realm <name>] [--channel <name>]
                  [--created <RFC 3339>] [convert options]
```

Converts and packs in one run ([Import in one step](#import-in-one-step)).

### `scan`

```text
cs-convert scan <dir>... [--json] [--client-version <version>]
```

Says what the folders hold and proposes commands ([Scan a folder of mixed files](#scan-a-folder-of-mixed-files)).
`--client-version` reads every client found as that version, as `convert --client-version` does.

### `explain`

```text
cs-convert explain [<code>] [--json]
```

Every warning, error and `why` in `scan --json`, `inventory.json`, `report.json` and `summary.json` carries a stable
`code` beside its sentence, and `rule` when the sentence rests on one. `cs-convert explain <code>` says what the code
means, whether it matters in the game, and what to do. Without a code it lists them all; `--json` prints the same as
JSON. An unknown code exits 1.

### `guide`

```text
cs-convert guide
```

Prints [AGENTS.md](AGENTS.md), the guide for AI assistants using the converter.

### `studio`

```text
cs-convert studio [--workspace <folder>] [--client <folder>]... [--server <folder or .bak>]...
```

Opens the [import studio](#import-studio). `--client` and `--server` may each be given more than once.

### `verify`

```text
cs-convert verify --client <folder> --out <folder>
```

Converts the models, skeletons, characters, skins and terrain of the client again in memory and checks that the
package in `--out` holds the same numbers. Give it the same `--client` and `--out` as the conversion. It prints a
JSON object with `counts` (values checked) and `failures` (checks that failed; empty when all pass). Exit code 0
means every check passed, 1 that a check failed, 2 an invalid argument, an unreadable folder, or a `--client` that
is a file or a folder without `KnightOnLine.exe`.

### `inspect`

```text
cs-convert inspect <file>
```

Prints what the converter reads from one client file, as JSON. Use it to look into a file that the report lists
under `errors`. Exit code 1 means the file could not be read or its type is not known.

## Troubleshooting

| What you see | What to do |
| --- | --- |
| `cs-convert: No such file or directory (os error 2)` (or `--client <folder>: No such file or directory`), exit code 2 | The `--client` or `--server` folder does not exist. Check the path. |
| `--client <file>: this is a file, not a folder`, exit code 2 | `--client` names an installer or an archive. Install the game first and give the install folder, or extract the archive (for example with 7-Zip) and give the extracted folder. |
| `--client <folder>: this folder has no KnightOnLine.exe`, exit code 2 | `--client` points at the wrong folder, or the game is not installed or extracted yet. Give the folder that holds `KnightOnLine.exe` and the game's data folders. When the program is one folder down, the message ends with `It is in <folder>: give that folder.` |
| Exit code 0, but `input.indexed` in the report is tiny and `kinds` shows almost nothing | The client folder holds `KnightOnLine.exe` but few of the game's files. Give the folder that holds the program and the game's data folders, from a complete install or extract. |
| Many `errors` with a `read` stage | The client is probably not version 1534. `cs-convert` reads only that version. It doesn't refuse others, but their files may not read or may convert wrongly. |
| `output overlaps the read-only client tree` (or `server tree`), exit code 2 | Choose an output folder outside the client and export folders. |
| `export.toml: missing manifest`, `missing required table` or `forbidden column …`, exit code 2 | The `--server` folder doesn't match the [server data export format](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md); its [messages](https://github.com/Open-KO/cs-convert/blob/main/docs/server-export.md#checks-messages-and-exit-codes) section explains each one. Without `--server` the client converts alone, but `cs-server` can't host that package. |
| `the following required arguments were not provided: --server` | `--server-choices`, `--server-rates`, `--councillor-entry` and most `--ko-…` options need `--server`. |
| `unknown stock format kind "…"`, exit code 2 | Use a kind name from the report's `kinds` with `--only`. |
| `File exists (os error 17)`, exit code 1 | An earlier run was stopped and left `.cs-convert.lock` in the output folder. If no other run uses the folder, delete that file and run again. |
| `No space left on device (os error 28)`, exit code 1 | Free disk space (see [Convert on Linux](#convert-on-linux) for the sizes) and run again. The previous package is kept. |
| `missing_references` in the report | Files the client names but lacks. A complete 1534 client still has some; the converter writes the rest without them. |
| `cs-pack build` warns about missing strings or unknown item numbers | These come from gaps in the original data. They don't stop the release. |
| `cs-playtest` stops with `server failed`, and its `server.log` says the status socket path is over the limit of 107 bytes | The playtest run folder's path is too long for a Unix socket on Linux. Set `XDG_STATE_HOME` to a shorter folder, for example `export XDG_STATE_HOME="$HOME/.st"`, and run `cs-playtest` again. |
| `cs-server` stops with `release contains no hosted zones (SRV-004)` | The package was converted without `--server`, so it has no zones. Convert again with `--server` and your server data export, then pack and release again. |
| `cs-server check-content` prints many `WARNING` lines | They don't stop the server. Only lines starting with `ERROR` and a non-zero exit code do. |

Exit codes are listed under [Exit codes](#exit-codes).

## Licence

The `cs-convert` code is licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT),
at your option.

Two fonts are bundled with `cs-convert` and copied into every converted package: Liberation Sans and Nanum Gothic,
both under the [SIL Open Font License 1.1](https://openfontlicense.org). Their licence files ship with them, in
`crates/cs-convert/profile-source/fonts/` in this repository and in `fonts/` inside the package, and the package's
`package.toml` lists them.

`cs-convert` contains no Knight Online data. You must own the Knight Online client you convert, and any server
data you use. The converted output is for your own use only.
