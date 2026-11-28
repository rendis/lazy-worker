#!/bin/sh
# Builds build/P7Tauri.app (step 2, Tauri 2 at the app's versions), ad-hoc signed.
# Usage: sh build-tauri.sh <cargo target dir>
set -e
cd "$(dirname "$0")"
TARGET="$1"
CARGO_TARGET_DIR="$TARGET" cargo build --release --offline --manifest-path tauri/Cargo.toml
APP=build/P7Tauri.app
mkdir -p "$APP/Contents/MacOS"
cp tauri/Info.plist "$APP/Contents/Info.plist"
cp "$TARGET/release/p7-tauri" "$APP/Contents/MacOS/p7-tauri"
codesign --force --sign - "$APP"
codesign -dv "$APP" 2>&1 | grep -E "Identifier|Signature"
