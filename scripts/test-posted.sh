#!/bin/sh
# Runs cross-process notify state and local-input rules shared by activity-helper and app-mirror-helper.
set -e
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
xcrun swiftc -parse-as-library -module-cache-path "$out/cache" src-tauri/native/Posted.swift src-tauri/native/tests/PostedTests.swift -o "$out/posted-tests"
"$out/posted-tests"
