#!/bin/sh
# Builds the P4 helper in three variants, all ad-hoc signed:
#   build/plain/p4-helper     no sandbox (speed baseline)
#   build/bare/p4-helper      App Sandbox entitlement, no Info.plist (does it start?)
#   build/sandbox/p4-helper   App Sandbox entitlement, Info.plist embedded in __TEXT,__info_plist
# Needs Homebrew llama.cpp (tested with 0.9.0) and ggml.
set -e
cd "$(dirname "$0")"
LLAMA="$(brew --prefix llama.cpp)"
GGML="$(brew --prefix ggml)"
mkdir -p build/plain build/bare build/sandbox
CXX="clang++ -std=c++17 -O2 -Wall -I$LLAMA/include -I$GGML/include"
LIBS="-L$LLAMA/lib -L$GGML/lib -lllama -lmtmd -lggml -lggml-base -Wl,-rpath,$LLAMA/lib"

$CXX helper.cpp -o build/plain/p4-helper $LIBS
codesign --force --sign - build/plain/p4-helper

$CXX helper.cpp -o build/bare/p4-helper $LIBS
codesign --force --sign - --entitlements sandbox.entitlements build/bare/p4-helper

$CXX helper.cpp -o build/sandbox/p4-helper $LIBS -Wl,-sectcreate,__TEXT,__info_plist,Info.plist
codesign --force --sign - -i com.rendis.lazyworker.p4helper --entitlements sandbox.entitlements build/sandbox/p4-helper
# Homebrew's ggml loads its backends with dlopen from its libexec, which the sandbox cannot read.
# Copy them next to the helper, as an app would ship them in its bundle.
mkdir -p build/sandbox/backends
cp "$GGML"/libexec/*.so build/sandbox/backends/

for v in plain bare sandbox; do
  echo "== $v"
  codesign -d --entitlements - build/$v/p4-helper 2>&1 | grep -E "Identifier|app-sandbox|Info.plist" || true
done
