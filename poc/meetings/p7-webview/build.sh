#!/bin/sh
# Builds build/P7Webview.app (step 1, plain WKWebView), ad-hoc signed.
set -e
cd "$(dirname "$0")"
APP=build/P7Webview.app
mkdir -p "$APP/Contents/MacOS"
cp swift/Info.plist "$APP/Contents/Info.plist"
swiftc -O -target arm64-apple-macos12.0 swift/main.swift -o "$APP/Contents/MacOS/P7Webview"
codesign --force --sign - "$APP"
codesign -dv "$APP" 2>&1 | grep -E "Identifier|Signature"
