#!/bin/sh
# Builds P5Capture.app (ad-hoc signed) so macOS asks Screen Recording for this test app.
# Usage: sh build.sh [arm64|x86_64]   (default: this Mac)
set -e
cd "$(dirname "$0")"
ARCH="${1:-$(uname -m)}"
APP=build/P5Capture.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
swiftc -O -swift-version 5 -target "$ARCH-apple-macos14.0" main.swift -o "$APP/Contents/MacOS/p5"
cp Info.plist "$APP/Contents/Info.plist"
# A stable identity keeps the Screen Recording grant across rebuilds; ad-hoc ties it to one binary.
codesign --force --sign "${P5_SIGN_IDENTITY:-Apple Development}" "$APP"
echo "built $APP ($ARCH)"
