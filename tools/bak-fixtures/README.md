# Backup fixtures (test-only)

`make-fixtures.sh` makes the database backups that the T-SVD-17 test converts: backups of one synthetic game database
made by real SQL Server releases, and the backups that each refusal must stop. Nobody needs it to use `cs-convert`;
it only refreshes test fixtures.

## The licence: you accept it, not the script

The script runs Microsoft SQL Server in containers. Doing that means accepting Microsoft's licence terms for the SQL
Server container images and for the edition you run. **The script does not accept them for you.** It stops at once
unless you set `ACCEPT_EULA=Y` in your own environment, and it never sets that variable itself. Read the terms first;
set it only if you accept them.

The edition is `Developer` unless you set `MSSQL_PID` to another one. That choice is yours as well.

## What it needs

- a machine where you may run SQL Server containers, with Docker or Podman (`CONTAINER_RUNTIME=podman`);
- network access to pull `mcr.microsoft.com/mssql/server:2017-latest`, `2019-latest` and `2022-latest` (override any
  of them with `IMAGE_2017`, `IMAGE_2019` or `IMAGE_2022`);
- a Rust toolchain: the script writes the database's rows with this repository's tests.

## Running it

```sh
# after reading the licence terms, and only if you accept them:
export ACCEPT_EULA=Y
tools/bak-fixtures/make-fixtures.sh
cargo test -p cs-convert --test server_export_acceptance t_svd_17
```

`RELEASES` picks the releases (default `2017 2019 2022`), `REFUSALS_FROM` the one that also makes the refusal fixtures
(default `2022`), and `OUT` the output folder.

## What it makes

1. The cs-convert test `write_bak_fixture_sources` writes the synthetic game database's CSV export and `create.sql`,
   a script that creates the same tables with the same rows. The tables are the stock tables the converter reads,
   with the stock column names. Every row is made up; there is no game data in them. Three extra tables (`TB_USER`,
   `USERDATA` and `SERVER_NOTES`) hold a marker text that must never reach any output.
2. For each release, a fresh container creates the database `synthetic_game`, runs `create.sql`, and takes an
   uncompressed full backup. The container is then removed.
3. The release named by `REFUSALS_FROM` also makes the refusal fixtures: a differential backup, a compressed backup,
   an encrypted backup (left out if the server cannot make one), a backup in which the table `K_NPCPOS` uses page
   compression, and a transaction log backup.

Everything goes to `crates/cs-convert/tests/fixtures/bak/`:

| Path | What |
|---|---|
| `export/` | the CSV export of the same rows, the reference the backups must convert like |
| `sql2017.bak`, `sql2019.bak`, `sql2022.bak` | uncompressed full backups, a few MB each |
| `refused/differential.bak`, `compressed.bak`, `encrypted.bak`, `page-compressed.bak`, `log.bak` | backups each refusal must stop |

The T-SVD-17 test converts `export/` and each `*.bak` with the same synthetic client, and requires byte-identical
output. It requires each refusal fixture to stop with exit code 2 and the message that the same refusal gives on the
synthetic backups. The fixtures are committed, so the test runs by default; while the folder holds no backup, the
test prints a note and passes.

The databases keep SQL Server's default page verification (`CHECKSUM`). The backup reader cannot verify page
checksums (see `crates/mssql-bak/README.md`), so these backups also show how it reads pages that carry one.
