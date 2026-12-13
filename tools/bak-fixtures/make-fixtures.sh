#!/usr/bin/env bash
# Makes the backup fixtures of T-SVD-17 with SQL Server's Linux container images: one synthetic game database (made-up
# rows only), backed up by SQL Server 2017, 2019 and 2022, and the backups each refusal must stop. Test-only; see
# README.md.
#
# This script never accepts SQL Server's licence for you: it stops unless you set ACCEPT_EULA=Y yourself.
set -euo pipefail

if [ "${ACCEPT_EULA:-}" != "Y" ]; then
    cat >&2 <<'MESSAGE'
This script runs Microsoft SQL Server in containers. Running it means accepting the licence terms of the SQL Server
container images and of the edition you run (MSSQL_PID, "Developer" unless you set another).

Read those terms. If you accept them, set ACCEPT_EULA=Y in your own environment and run this script again. The script
never sets it for you.
MESSAGE
    exit 1
fi

RUNTIME=${CONTAINER_RUNTIME:-docker}
EDITION=${MSSQL_PID:-Developer}
RELEASES=${RELEASES:-"2017 2019 2022"}
# The release whose server also makes the refusal fixtures.
REFUSALS_FROM=${REFUSALS_FROM:-2022}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT=${OUT:-$ROOT/crates/cs-convert/tests/fixtures/bak}
DATABASE=synthetic_game
BACKUPS=/var/opt/mssql/backup

command -v "$RUNTIME" >/dev/null || {
    echo "no container runtime '$RUNTIME' (set CONTAINER_RUNTIME, for example to podman)" >&2
    exit 1
}

WORK=$(mktemp -d)
CONTAINER=
cleanup() {
    if [ -n "$CONTAINER" ]; then
        "$RUNTIME" rm -f "$CONTAINER" >/dev/null 2>&1 || true
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT

# A throwaway administrator password for the throwaway containers: upper and lower case, digits and a symbol.
PASSWORD="Fx$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')!a1"

echo "writing the synthetic database's CSV export and SQL script"
(cd "$ROOT" && CS_BAK_FIXTURE_SOURCES="$WORK/sources" cargo test -q -p cs-convert --test server_export_acceptance \
    -- --ignored --exact write_bak_fixture_sources)
test -f "$WORK/sources/create.sql"

sqlcmd_path() {
    for candidate in /opt/mssql-tools18/bin/sqlcmd /opt/mssql-tools/bin/sqlcmd; do
        if "$RUNTIME" exec "$CONTAINER" test -x "$candidate"; then
            if [ "$candidate" = /opt/mssql-tools18/bin/sqlcmd ]; then
                echo "$candidate -C"
            else
                echo "$candidate"
            fi
            return
        fi
    done
    echo "no sqlcmd in the container" >&2
    exit 1
}

# Runs sqlcmd in the container with the given arguments; stops on the first SQL error.
sql() {
    # shellcheck disable=SC2086
    "$RUNTIME" exec -e SQLCMDPASSWORD="$PASSWORD" "$CONTAINER" $SQLCMD -S localhost -U sa -b "$@"
}

backup() {
    local file=$1 options=$2
    sql -Q "BACKUP DATABASE [$DATABASE] TO DISK = N'$BACKUPS/$file' WITH FORMAT, INIT, $options"
}

mkdir -p "$WORK/out/refused"
for release in $RELEASES; do
    image_variable="IMAGE_$release"
    image=${!image_variable:-mcr.microsoft.com/mssql/server:$release-latest}
    CONTAINER="cs-bak-fixtures-$release-$$"
    echo "SQL Server $release: starting $image"
    "$RUNTIME" run -d --name "$CONTAINER" -e ACCEPT_EULA="$ACCEPT_EULA" -e MSSQL_PID="$EDITION" \
        -e MSSQL_SA_PASSWORD="$PASSWORD" "$image" >/dev/null
    SQLCMD=$(sqlcmd_path)
    for _ in $(seq 1 90); do
        if sql -Q "SELECT 1" >/dev/null 2>&1; then
            break
        fi
        sleep 2
    done
    sql -Q "SELECT @@VERSION"
    "$RUNTIME" exec "$CONTAINER" mkdir -p "$BACKUPS"
    "$RUNTIME" cp "$WORK/sources/create.sql" "$CONTAINER:/tmp/create.sql"
    sql -Q "CREATE DATABASE [$DATABASE]; ALTER DATABASE [$DATABASE] SET RECOVERY SIMPLE;"
    sql -d "$DATABASE" -i /tmp/create.sql
    sql -Q "CHECKPOINT"
    backup "sql$release.bak" "NO_COMPRESSION"
    "$RUNTIME" cp "$CONTAINER:$BACKUPS/sql$release.bak" "$WORK/out/sql$release.bak"

    if [ "$release" = "$REFUSALS_FROM" ]; then
        echo "SQL Server $release: refusal fixtures"
        # A differential backup on top of the full one above.
        sql -d "$DATABASE" -Q "INSERT INTO [dbo].[SERVER_NOTES] VALUES ('made-up change');"
        backup differential.bak "NO_COMPRESSION, DIFFERENTIAL"
        # A compressed backup.
        backup compressed.bak "COMPRESSION, COPY_ONLY"
        # An encrypted backup, with a throwaway certificate in this throwaway server.
        if sql -Q "CREATE MASTER KEY ENCRYPTION BY PASSWORD = '$PASSWORD';
                   CREATE CERTIFICATE fixture_certificate WITH SUBJECT = 'T-SVD-17 fixture';" &&
            backup encrypted.bak "NO_COMPRESSION, COPY_ONLY,
                ENCRYPTION (ALGORITHM = AES_256, SERVER CERTIFICATE = fixture_certificate)"; then
            :
        else
            echo "SQL Server $release: no encrypted backup (left out)" >&2
        fi
        # A table that SVD-103 requires, rebuilt with page compression.
        sql -d "$DATABASE" -Q "ALTER TABLE [dbo].[K_NPCPOS] REBUILD WITH (DATA_COMPRESSION = PAGE);"
        backup page-compressed.bak "NO_COMPRESSION, COPY_ONLY"
        # A transaction log backup.
        sql -Q "ALTER DATABASE [$DATABASE] SET RECOVERY FULL;"
        backup log-base.bak "NO_COMPRESSION"
        sql -d "$DATABASE" -Q "INSERT INTO [dbo].[SERVER_NOTES] VALUES ('another made-up change');"
        sql -Q "BACKUP LOG [$DATABASE] TO DISK = N'$BACKUPS/log.bak' WITH FORMAT, INIT, NO_COMPRESSION"
        for name in differential compressed encrypted page-compressed log; do
            "$RUNTIME" cp "$CONTAINER:$BACKUPS/$name.bak" "$WORK/out/refused/$name.bak" 2>/dev/null || true
        done
    fi
    "$RUNTIME" rm -f "$CONTAINER" >/dev/null
    CONTAINER=
done

echo "writing $OUT"
mkdir -p "$OUT/refused"
rm -rf "$OUT/export"
cp -R "$WORK/sources/export" "$OUT/export"
cp "$WORK"/out/*.bak "$OUT/"
if compgen -G "$WORK/out/refused/*.bak" >/dev/null; then
    cp "$WORK"/out/refused/*.bak "$OUT/refused/"
fi
ls -l "$OUT" "$OUT/refused"
echo "done: run the T-SVD-17 test (cargo test -p cs-convert --test server_export_acceptance t_svd_17)"
