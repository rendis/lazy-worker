#!/bin/sh
# Builds the P6 format helper and the audio stand-in into build/, and draws the test picture.
# Needs Homebrew llama.cpp (tested with 0.9.0, build 12110), ggml, and ImageMagick 7.
set -e
cd "$(dirname "$0")"
LLAMA="$(brew --prefix llama.cpp)"
GGML="$(brew --prefix ggml)"
mkdir -p build
clang++ -std=c++17 -O2 -Wall -I"$LLAMA/include" -I"$GGML/include" helper.cpp -o build/p6-helper \
  -L"$LLAMA/lib" -L"$GGML/lib" -lllama -lmtmd -lggml -lggml-base -Wl,-rpath,"$LLAMA/lib"
clang -O2 -Wall audioload.c -o build/audioload
# The test picture: a slide with a title and three bullets, all made up.
magick -size 1280x720 xc:'#f4f1ea' -fill '#2b2b2b' -font Helvetica-Bold -pointsize 56 \
  -annotate +80+130 'Greenhouse sensors: Q3 rollout' \
  -fill '#b5532f' -draw 'rectangle 80,160 400,166' \
  -fill '#2b2b2b' -font Helvetica -pointsize 40 \
  -annotate +100+280 '- Pilot in 3 greenhouses (Norte, Sur, Lago)' \
  -annotate +100+370 '- Battery target: 18 months per sensor' \
  -annotate +100+460 '- Go / no-go review: 14 August' \
  -fill '#777777' -pointsize 24 -annotate +80+680 'Lumen Farms (fictional) - internal draft' \
  build/slide.png
echo "built build/p6-helper build/audioload build/slide.png"
