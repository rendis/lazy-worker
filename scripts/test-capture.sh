#!/bin/sh
# Runs the pure window and color rules of the capture helper (src-tauri/native/capture/Classify.swift).
set -e
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
xcrun swiftc -parse-as-library -module-cache-path "$out/cache" src-tauri/native/capture/Classify.swift src-tauri/native/capture/tests/ClassifyTests.swift -o "$out/classify-tests"
"$out/classify-tests"
