#!/bin/sh
# Usage: ./run.sh <audio.wav> <reference.txt> [--only name,name] [--name NAME]
set -eu
cd "$(dirname "$0")"
exec uv run --script p1.py run "$@"
