#!/bin/sh
# Runs the P5 tests. Needs Screen Recording for com.rendis.lazyworker.p5capture.
# Usage: sh run.sh <scratch dir> [watch|cover|hide|sharing|all]
# Pictures and reports are test data: delete the scratch dir after the check.
set -e
cd "$(dirname "$0")"
S="$1"; WHAT="${2:-all}"
APP=build/P5Capture.app
mkdir -p "$S/png"
p5() { open -W -n "$APP" --args "$@"; }
cputime() { ps -A -o time=,comm= | awk -v n="$1" '$2 ~ n {print $1}' | head -1; }

if [ "$WHAT" = watch ] || [ "$WHAT" = all ]; then
  rm -f "$S/target.id"
  p5 target --seconds 40 --every 5 --idfile "$S/target.id" --out "$S/target.json" &
  while [ ! -s "$S/target.id" ]; do sleep 0.2; done
  sleep 1
  echo "replayd before $(cputime replayd)  WindowServer before $(cputime WindowServer)"
  p5 watch --window "$(cat "$S/target.id")" --seconds 30 --fps 1 --png "$S/png" --out "$S/watch.json"
  echo "replayd after  $(cputime replayd)  WindowServer after  $(cputime WindowServer)"
  wait
fi

cover_run() { # $1 = mode, $2.. = extra cover flags
  MODE="$1"; shift
  p5 cover --seconds 14 --mode "$MODE" "$@" --out "$S/cover-$MODE.json" &
  sleep 4
  p5 record --seconds 6 --fps 30 --png "$S/png" --max-png 4 --out "$S/record-$MODE.json"
  wait
}
[ "$WHAT" = cover ] || [ "$WHAT" = all ] && cover_run cover
[ "$WHAT" = hide ] || [ "$WHAT" = all ] && cover_run hide
# sharingType none: a cover that never fires (poll every 100 s), so only sharingType can hide the marker.
[ "$WHAT" = sharing ] || [ "$WHAT" = all ] && cover_run sharing --sharing none --poll 100
echo done
