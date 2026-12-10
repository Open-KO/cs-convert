#!/usr/bin/env bash
# Prints the release version: the version that every workspace member shares ([workspace.package] in Cargo.toml),
# read with `cargo metadata`. Fails when the members disagree or the version is not MAJOR.MINOR.PATCH. Run from
# anywhere in the checkout. Needs cargo and jq.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd "$root"
# jq on Windows may end its lines with CR.
versions=$(cargo metadata --no-deps --format-version 1 |
  jq -r '.workspace_members as $members | .packages[] | select(.id as $id | $members | index($id)) | .version' |
  tr -d '\r' | LC_ALL=C sort -u)
if [[ -z $versions || $versions == *$'\n'* ]]; then
  printf 'version.sh: expected one workspace version, found: %s\n' "${versions:-none}" >&2
  exit 1
fi
if ! [[ $versions =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo "version.sh: '$versions' is not a MAJOR.MINOR.PATCH version" >&2
  exit 1
fi
echo "$versions"
