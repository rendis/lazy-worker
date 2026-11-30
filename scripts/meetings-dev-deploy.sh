#!/bin/sh
# Builds "Lazy Worker Dev" for Apple silicon and installs it on the owner's test device over ssh, beside the real app.
#
#   sh scripts/meetings-dev-deploy.sh            # build, then install on the device and open it
#   sh scripts/meetings-dev-deploy.sh --no-build # install the app that is already built
#
# - The Dev app has its own identifier (com.rendis.lazyworker.dev), so it never replaces the installed Lazy Worker.
# - It is signed with the release identity from .release.local.json (`signingIdentity`), so macOS keeps its privacy
#   grants between builds. The identity name is never printed.
# - The helpers are signed again after bundling with their own entitlements (scripts/sign-helpers.mjs).
# - On the device, the Dev app's first run removes the pairing line of the real app from ~/.ssh/authorized_keys
#   (both apps manage the same file). The script restores it from ~/.ssh/authorized_keys.lw-backup, which it creates
#   the first time, and checks that exactly one `lazy-worker:` line is there.
# - Models are not copied here. They live on the device in
#   ~/Library/Application Support/com.rendis.lazyworker.dev/models/ (see docs/design/meetings/HANDOFF.md).
#
# Environment: DEVICE (ssh host alias, default "agilistik").
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
DEVICE="${DEVICE:-agilistik}"
APP="src-tauri/target/aarch64-apple-darwin/release/bundle/macos/Lazy Worker Dev.app"
WORK="$ROOT/.claude/dev-deploy"
mkdir -p "$WORK"

# The release settings sit in the main checkout; a worktree finds them by walking up.
find_release_config() {
  dir="$ROOT"
  while [ "$dir" != "/" ]; do
    if [ -f "$dir/.release.local.json" ]; then echo "$dir/.release.local.json"; return 0; fi
    dir="$(dirname "$dir")"
  done
  return 1
}

if [ "${1:-}" != "--no-build" ]; then
  CONFIG="$(find_release_config)" || { echo "No .release.local.json found above $ROOT" >&2; exit 1; }
  APPLE_SIGNING_IDENTITY="$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["signingIdentity"])' "$CONFIG")"
  export APPLE_SIGNING_IDENTITY
  echo "Building Lazy Worker Dev (log: $WORK/build.log)..."
  npm run tauri -- build --target aarch64-apple-darwin --bundles app \
    --config '{"identifier":"com.rendis.lazyworker.dev","productName":"Lazy Worker Dev"}' > "$WORK/build.log" 2>&1
  node scripts/sign-helpers.mjs "$APP" "$APPLE_SIGNING_IDENTITY" >> "$WORK/build.log" 2>&1
fi

codesign --verify --deep --strict "$APP"
echo "Signature verified."

rm -f "$WORK/lw-dev.zip"
ditto -c -k --keepParent "$APP" "$WORK/lw-dev.zip"
scp -q -o BatchMode=yes "$WORK/lw-dev.zip" "$DEVICE:lw-dev.zip"

ssh -o BatchMode=yes "$DEVICE" 'set -e
  test -f ~/.ssh/authorized_keys.lw-backup || { cp -p ~/.ssh/authorized_keys ~/.ssh/authorized_keys.lw-backup; chmod 600 ~/.ssh/authorized_keys.lw-backup; }
  osascript -e "tell application id \"com.rendis.lazyworker.dev\" to quit" 2>/dev/null || true
  sleep 3
  pkill -f "Lazy Worker Dev.app/Contents/MacOS" 2>/dev/null || true
  sleep 1
  rm -rf "/Applications/Lazy Worker Dev.app"
  ditto -x -k ~/lw-dev.zip /Applications/
  rm ~/lw-dev.zip
  codesign --verify --deep --strict "/Applications/Lazy Worker Dev.app"
  open -a "/Applications/Lazy Worker Dev.app"
  sleep 6
  cp -p ~/.ssh/authorized_keys.lw-backup ~/.ssh/authorized_keys
  sleep 8
  lines=$(grep -c "lazy-worker:" ~/.ssh/authorized_keys || true)
  [ "$lines" = 1 ] || { echo "Pairing line count is $lines, expected 1: restore ~/.ssh/authorized_keys.lw-backup by hand" >&2; exit 1; }
  pgrep -f "Lazy Worker Dev.app/Contents/MacOS/lazy-worker" >/dev/null
  echo "Installed and running on $(scutil --get ComputerName). Pairing line kept."'
