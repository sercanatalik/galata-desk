#!/bin/sh
# Install Galata Desk from a GitHub release, on macOS.
#
#   curl -fsSL https://raw.githubusercontent.com/sercanatalik/galata-desk/main/scripts/install.sh | sh
#
# It downloads the latest release's app (or GALATA_DESK_VERSION's, such as
# 0.2.0), checks it against the release's SHA256SUMS, and puts
# "Galata Desk.app" in /Applications: in ~/Applications when /Applications
# is not writable, or in GALATA_DESK_DIR when that is set. Running it again
# updates the app. Nothing else is touched: settings and keys stay where the
# app keeps them.
set -eu

repo="sercanatalik/galata-desk"
app_name="Galata Desk.app"

say() { printf '%s\n' "$*"; }
fail() { printf 'galata-desk install: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = "Darwin" ] || fail "Galata Desk runs on macOS only"

if [ -n "${GALATA_DESK_BASE_URL:-}" ]; then
  # Where a release's files are served from, for testing this script.
  base="$GALATA_DESK_BASE_URL"
elif [ -n "${GALATA_DESK_VERSION:-}" ]; then
  base="https://github.com/$repo/releases/download/v${GALATA_DESK_VERSION#v}"
else
  base="https://github.com/$repo/releases/latest/download"
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/galata-desk.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

say "Fetching the release's checksums"
curl -fsSL "$base/SHA256SUMS" -o "$work/SHA256SUMS" ||
  fail "no release found at $base"
zip=$(sed -n 's/^[0-9a-f]\{64\}  \(galata-desk-.*-macos\.zip\)$/\1/p' "$work/SHA256SUMS" | head -1)
[ -n "$zip" ] || fail "the release lists no macOS zip"

say "Downloading $zip"
curl -fSL --progress-bar "$base/$zip" -o "$work/$zip"
(cd "$work" && grep "  $zip\$" SHA256SUMS | shasum -a 256 -c - >/dev/null) ||
  fail "$zip does not match its checksum; nothing was installed"

ditto -x -k "$work/$zip" "$work/unpacked"
[ -d "$work/unpacked/$app_name" ] || fail "$zip holds no $app_name"

dest="${GALATA_DESK_DIR:-/Applications}"
mkdir -p "$dest" 2>/dev/null || true
if [ -z "${GALATA_DESK_DIR:-}" ] && [ ! -w "$dest" ]; then
  dest="$HOME/Applications"
  mkdir -p "$dest"
fi

if pgrep -x galata-desk >/dev/null 2>&1; then
  say "Galata Desk is running: the new version starts the next time you open it."
fi

rm -rf "$dest/$app_name.new"
ditto "$work/unpacked/$app_name" "$dest/$app_name.new"
rm -rf "$dest/$app_name"
mv "$dest/$app_name.new" "$dest/$app_name"

version=$(defaults read "$dest/$app_name/Contents/Info" CFBundleShortVersionString 2>/dev/null || echo "?")
say "Installed Galata Desk $version in $dest"
say "Open it from Launchpad, or: open \"$dest/$app_name\""
