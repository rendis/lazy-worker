#!/bin/sh
# Smoke test: record N seconds while macOS speaks a sentence, then print the report.
# Usage: sh smoke.sh <out dir> <seconds> <p2 record flags...>
# The WAV files are test data: delete the out dir after the analysis.
set -e
cd "$(dirname "$0")"
OUT="$1"; SECS="$2"; shift 2
mkdir -p "$OUT"
(sleep 4; say -v Paulina "Hola, esta es una prueba de captura de audio. Uno, dos, tres."; say -v Samantha "This is the English part of the test.") &
open -W -n build/P2Capture.app --args record --seconds "$SECS" --out "$OUT" "$@"
wait
python3 - "$OUT/report.json" <<'EOF'
import json, sys
r = json.load(open(sys.argv[1]))
print("mode", r["mode"], "sckMic", r["sckMic"], "errors", r["errors"], "micAuth", r.get("micAuth"), "wall", round(r["wall"], 2))
for c in ("system", "mic"):
    x = r[c]
    print(f"  {c}: {x['seconds']:.2f} s, {x['callbacks']} callbacks, first {x['firstHost']:.3f}, {x['sourceFormat'][:70]}")
    print("    rms", x["rmsPerSecond"])
if r["system"]["firstHost"] > 0 and r["mic"]["firstHost"] > 0:
    print("  start offset system-mic:", round(r["system"]["firstHost"] - r["mic"]["firstHost"], 3), "s")
EOF
