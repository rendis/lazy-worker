#!/bin/sh
# One leak-check run of a test app.
# Usage: sh run.sh <runs dir> <name> <app bundle> <bundle id> <host> <mode> <restorable> <close> [--sweep]
#   mode: persistent | ephemeral; restorable, close: true | false
# The app gets <run>/config.json and -NSQuitAlwaysKeepsWindows YES, so macOS keeps the saved
# window state on quit whatever the system setting is.
set -e
cd "$(dirname "$0")"
RUN="$1/$2"; APP="$3"; ID="$4"; HOST="$5"; MODE="$6"; REST="$7"; CLOSE="$8"; SWEEP="$9"
python3 -I p7.py prepare "$RUN" "$HOST"
python3 -I config.py "$RUN" "$MODE" "$REST" "$CLOSE"
touch "$RUN/start.stamp"
sleep 1
open -n -W "$APP" --args "$RUN/config.json" -NSQuitAlwaysKeepsWindows YES
# WebKit's network process flushes storage after the app quits.
sleep 10
cat "$RUN/report.json"
python3 -I p7.py check "$RUN" "$ID" $SWEEP
