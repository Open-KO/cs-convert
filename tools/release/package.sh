#!/usr/bin/env bash
# Usage: tools/release/package.sh <linux-x86-64|windows-x86-64> OUT_DIR
#
# Packs the release build of cs-convert (`cargo build --release --locked -p cs-convert`, run first) for one
# platform into OUT_DIR:
#   linux-x86-64    cs-convert-<version>-linux-x86-64.tar.gz
#   windows-x86-64  cs-convert-<version>-windows-x86-64.zip (needs pwsh)
# Each archive holds one folder, cs-convert-<version>-<platform>/, with the program (cs-convert or
# cs-convert.exe), README.md, AGENTS.md, LICENSE-APACHE and LICENSE-MIT. <version> comes from tools/release/version.sh.
# The script replaces only the archive it writes.
set -euo pipefail

usage() {
  echo "usage: tools/release/package.sh <linux-x86-64|windows-x86-64> OUT_DIR" >&2
  exit 2
}

[[ $# -eq 2 && -n $2 ]] || usage
platform=$1
out=$2
case $platform in
  linux-x86-64) exe=cs-convert ;;
  windows-x86-64) exe=cs-convert.exe ;;
  *) usage ;;
esac

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
root=$(cd -- "$here/../.." && pwd -P)
version=$("$here/version.sh")
target_dir=$(cd "$root" && cargo metadata --no-deps --format-version 1 | jq -r .target_directory | tr -d '\r')
if command -v cygpath > /dev/null; then
  target_dir=$(cygpath -u "$target_dir")
fi
bin="$target_dir/release/$exe"
[[ -f $bin ]] || { echo "package.sh: $bin is missing; run cargo build --release --locked -p cs-convert" >&2; exit 1; }

# The program must start and report the version it is packed under.
reported=$("$bin" --version | tr -d '\r')
if [[ $reported != "cs-convert $version" ]]; then
  echo "package.sh: $bin reports '$reported', expected 'cs-convert $version'" >&2
  exit 1
fi

name="cs-convert-$version-$platform"
mkdir -p "$out"
out=$(cd -- "$out" && pwd -P)
stage=$(mktemp -d "$out/.stage.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
mkdir "$stage/$name"
cp -- "$bin" "$stage/$name/$exe"
cp -- "$root/README.md" "$root/AGENTS.md" "$root/LICENSE-APACHE" "$root/LICENSE-MIT" "$stage/$name/"

case $platform in
  linux-x86-64)
    archive="$out/$name.tar.gz"
    rm -f -- "$archive"
    (cd "$stage" && tar --sort=name --owner=0 --group=0 --numeric-owner -czf "$archive" "$name")
    ;;
  windows-x86-64)
    archive="$out/$name.zip"
    rm -f -- "$archive"
    # Relative names: pwsh resolves them against this directory.
    (cd "$stage" && pwsh -NoProfile -NonInteractive -Command \
      "\$ErrorActionPreference = 'Stop'; Compress-Archive -Path '$name' -DestinationPath '$name.zip' -CompressionLevel Optimal")
    mv -- "$stage/$name.zip" "$archive"
    ;;
esac
echo "wrote $archive"
