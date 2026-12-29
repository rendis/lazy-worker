#!/bin/sh
# Runs the rules that choose which display records are old (src-tauri/native/mirror/Displays.swift).
set -e
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
xcrun swiftc -parse-as-library -module-cache-path "$out/cache" -import-objc-header src-tauri/native/mirror/VirtualDisplay.h src-tauri/native/mirror/Displays.swift src-tauri/native/mirror/tests/DisplaysTests.swift -o "$out/displays-tests"
"$out/displays-tests"
