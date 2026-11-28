#!/bin/sh
# Builds P2Capture.app (ad-hoc signed) so macOS asks the permissions for this test app.
# Usage: sh build.sh [arm64|x86_64]   (default: this Mac)
set -e
cd "$(dirname "$0")"
ARCH="${1:-$(uname -m)}"
APP=build/P2Capture.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
swiftc -O -swift-version 5 -target "$ARCH-apple-macos12.0" main.swift -o "$APP/Contents/MacOS/p2"
cp Info.plist "$APP/Contents/Info.plist"
codesign --force --sign - "$APP"
echo "built $APP ($ARCH)"
