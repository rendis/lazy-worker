#!/bin/sh
# Builds the P8 name-reading helper into build/. Needs Homebrew llama.cpp (tested with 0.9.0) and ggml.
set -e
cd "$(dirname "$0")"
LLAMA="$(brew --prefix llama.cpp)"
GGML="$(brew --prefix ggml)"
mkdir -p build
clang++ -std=c++17 -O2 -Wall -I"$LLAMA/include" -I"$GGML/include" helper.cpp -o build/p8-helper \
  -L"$LLAMA/lib" -L"$GGML/lib" -lllama -lmtmd -lggml -lggml-base -Wl,-rpath,"$LLAMA/lib"
echo "built build/p8-helper"
