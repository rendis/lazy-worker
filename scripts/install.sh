#!/bin/sh
# Installs Lazy Worker on this Mac, or updates it to the newest version. One command does both:
#
#   curl -fsSL https://raw.githubusercontent.com/rendis/lazy-worker/main/scripts/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/rendis/lazy-worker/main/scripts/install.sh | sh -s -- --beta
#
# It picks the build of this Mac (Apple silicon or Intel), downloads it from the GitHub release, checks its SHA-256
# against the release's list, checks that Apple notarized it, quits a running Lazy Worker, puts the new one in
# /Applications, and opens it. Your settings and data stay where they are.
#
#   --beta     the newest version of the Beta channel: a beta, or a stable version when it is newer
#   --force    install even when this version is already there
#   --dry-run  download and check, then stop before anything changes
set -eu

REPOSITORY="rendis/lazy-worker"
APP="/Applications/Lazy Worker.app"
channel="stable"
force=0
dry_run=0
for argument in "$@"; do
  case "$argument" in
    --beta) channel="beta" ;;
    --force) force=1 ;;
    --dry-run) dry_run=1 ;;
    *) echo "Lazy Worker: unknown option $argument" >&2; exit 2 ;;
  esac
done

say() { printf '%s\n' "$*"; }
fail() { printf 'Lazy Worker: %s\n' "$*" >&2; exit 1; }

# macOS 12 or later.
[ "$(uname -s)" = "Darwin" ] || fail "this installer is for macOS."
major=$(sw_vers -productVersion | cut -d. -f1)
[ "$major" -ge 12 ] || fail "Lazy Worker needs macOS 12 or later."

# The build of this Mac. A shell under Rosetta still runs on Apple silicon.
arch=$(uname -m)
if [ "$arch" = "x86_64" ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = "1" ]; then
  arch="arm64"
fi
case "$arch" in
  arm64) name="Apple silicon" ;;
  x86_64) name="Intel" ;;
  *) fail "this Mac's chip ($arch) is not supported." ;;
esac

# The version to install: the latest release on Stable, the beta channel's manifest on Beta.
if [ "$channel" = "beta" ]; then
  manifest="https://github.com/$REPOSITORY/releases/download/channel-beta/latest.json"
else
  manifest="https://github.com/$REPOSITORY/releases/latest/download/latest.json"
fi
version=$(curl -fsSL "$manifest" 2>/dev/null | sed -n 's/^[[:space:]]*"version":[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
if [ -z "$version" ]; then
  if [ "$channel" = "stable" ]; then
    fail "there is no stable version yet. Run it again with --beta for the newest beta."
  fi
  fail "could not read the newest version. Check the network and try again."
fi
case "$version" in
  *[!0-9A-Za-z.-]*) fail "the release named an unexpected version." ;;
esac

installed=""
if [ -d "$APP" ]; then
  installed=$(/usr/bin/plutil -extract CFBundleShortVersionString raw "$APP/Contents/Info.plist" 2>/dev/null || true)
fi
if [ "$installed" = "$version" ] && [ "$force" -eq 0 ]; then
  say "Lazy Worker $version is already installed."
  [ "$dry_run" -eq 1 ] || open -a "$APP"
  exit 0
fi
if [ "$installed" = "$version" ]; then
  say "Installing Lazy Worker $version for $name again..."
elif [ -n "$installed" ]; then
  say "Updating Lazy Worker $installed to $version for $name..."
else
  say "Installing Lazy Worker $version for $name..."
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/lazy-worker-install.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM
asset="Lazy-Worker-$version-macos-$arch.zip"
base="https://github.com/$REPOSITORY/releases/download/v$version"
curl -fsSL --retry 2 -o "$work/$asset" "$base/$asset" || fail "the download failed. Check the network and try again."
curl -fsSL --retry 2 -o "$work/SHA256SUMS.txt" "$base/SHA256SUMS.txt" || fail "the list of checksums could not be downloaded."

# The file is the one the release lists, byte for byte.
expected=$(awk -v file="$asset" '$2 == file { print $1 }' "$work/SHA256SUMS.txt")
[ -n "$expected" ] || fail "the release does not list $asset."
actual=$(shasum -a 256 "$work/$asset" | awk '{ print $1 }')
[ "$expected" = "$actual" ] || fail "the download does not match its checksum. Nothing was installed."

ditto -x -k "$work/$asset" "$work/app" || fail "the download could not be opened."
new="$work/app/Lazy Worker.app"
[ -d "$new" ] || fail "the download holds no app."
# Signed, sealed, and notarized by Apple.
codesign --verify --deep --strict "$new" 2>/dev/null || fail "the app's signature is not valid. Nothing was installed."
spctl -a -t exec -vv "$new" 2>&1 | grep -q "Notarized Developer ID" || fail "Apple did not notarize this app. Nothing was installed."
[ "$(/usr/bin/plutil -extract CFBundleShortVersionString raw "$new/Contents/Info.plist")" = "$version" ] || fail "the app is not version $version."

if [ "$dry_run" -eq 1 ]; then
  say "Checked Lazy Worker $version for $name: checksum, signature and notarization. Dry run: nothing changed."
  exit 0
fi

# A running Lazy Worker quits first, as Restart to update does; its tools start again when it opens.
if pgrep -xq lazy-worker; then
  osascript -e 'quit app "Lazy Worker"' >/dev/null 2>&1 || true
  waited=0
  while pgrep -xq lazy-worker && [ "$waited" -lt 20 ]; do sleep 1; waited=$((waited + 1)); done
  pgrep -xq lazy-worker && fail "Lazy Worker did not quit. Quit it from its menu and run this again."
fi

[ -w /Applications ] || fail "this account cannot write to /Applications. Use an administrator account."
# The old app waits aside until the new one is in place, so a failure leaves the old one.
if [ -d "$APP" ]; then
  mv "$APP" "$work/previous.app" || fail "the installed app could not be moved aside."
fi
if ! ditto "$new" "$APP"; then
  [ -d "$work/previous.app" ] && mv "$work/previous.app" "$APP"
  fail "the new app could not be copied. The previous one is back."
fi

open -a "$APP"
say "Lazy Worker $version is installed and open. Run the same command any time to update it."
[ "$channel" = "beta" ] && say "To get the next betas inside the app too, choose Beta in Settings > About > Kind of updates."
exit 0
