#!/bin/bash
# P3 vault: runs tests 1-5 for both backends. Usage: ./run.sh <data folder>
# Writes only under the data folder. Never prints the marker.
set -euo pipefail
DATA="${1:?usage: run.sh <data folder>}"
cd "$(dirname "$0")"
cargo build --release --quiet
BIN="$PWD/target/release/p3-vault"
RUN="$DATA/run-$(date +%Y%m%d-%H%M%S)"
mkdir -p "$RUN"
touch "$RUN/.start"
OUT="$RUN/report.txt"
export P3_PASS="p3 test passphrase"
MARKERS=()

say() { echo "$*" | tee -a "$OUT"; }

watch_files() { # pid file: poll every file the process has open
  while kill -0 "$1" 2>/dev/null; do lsof -p "$1" -Fn 2>/dev/null | sed -n 's/^n//p' >> "$2"; sleep 0.2; done
}

for B in a b; do
  M="LWMK$(openssl rand -hex 10)"
  MARKERS+=("$M")
  export P3_MARKER="$M"

  say "== backend $B: test 1, full 30 s meeting"
  V="$RUN/$B-full"
  "$BIN" meeting --backend "$B" --dir "$V" > "$RUN/$B-full.log" &
  P=$!
  watch_files "$P" "$RUN/$B-full.files" &
  wait "$P"
  wait
  say "acks: $(grep -c '^ack' "$RUN/$B-full.log")"
  grep '^sqlite-open' "$RUN/$B-full.log" | sed "s#$RUN#<run>#" | sort | uniq -c | tee -a "$OUT" || true
  "$BIN" verify --backend "$B" --dir "$V" | tee -a "$OUT"
  say "files the process had open (outside system paths):"
  sort -u "$RUN/$B-full.files" | grep -v -E '^(/System|/usr/lib|/dev|/Library/Preferences/Logging|->|pipe|count=|/private/var/db/(timezone|dyld))' | sed "s#$RUN#<run>#" | tee -a "$OUT" || true

  say "== backend $B: test 2, kill -9 at 17 s"
  V="$RUN/$B-kill"
  "$BIN" meeting --backend "$B" --dir "$V" > "$RUN/$B-kill.log" &
  P=$!
  until grep -q '^pid' "$RUN/$B-kill.log" 2>/dev/null; do sleep 0.05; done
  sleep 17
  kill -9 "$P"
  wait "$P" || true
  say "acks before kill: $(grep -c '^ack' "$RUN/$B-kill.log"), last ack: $(grep '^ack' "$RUN/$B-kill.log" | tail -1 | cut -d' ' -f2-3)"
  say "files after kill, before reopen: $(ls "$V" | tr '\n' ' ')"
  say "marker in vault files after kill (before reopen): $(grep -a -l -F -e "$M" "$V"/* 2>/dev/null | wc -l | tr -d ' ')"
  "$BIN" verify --backend "$B" --dir "$V" | tee -a "$OUT"

  say "== backend $B: test 4, delete"
  "$BIN" delete-test --backend "$B" --dir "$RUN/$B-full" | grep -v '^sqlite-open' | tee -a "$OUT"

  say "== backend $B: write cost"
  "$BIN" bench --backend "$B" --dir "$RUN/$B-bench" --n 200 | tee -a "$OUT"
  "$BIN" bench --backend "$B" --dir "$RUN/$B-bench-full" --n 100 --sync full | sed 's/^/F_FULLFSYNC /' | tee -a "$OUT"
done

say "== test 3, leak check"
PATS=()
for M in "${MARKERS[@]}"; do PATS+=(-e "$M"); done
USERDIR="$(dirname "$(getconf DARWIN_USER_TEMP_DIR)")"
# The run folder is searched whole. TMPDIR and the user's /var/folders entry
# are tens of GB, so only files created or changed since the run started are
# read there. Our own logs and lists hold no content and are left out.
say "searched: run folder (all), files changed during the run under TMPDIR=$TMPDIR and $USERDIR, files the processes opened"
hits() { tr '\n' '\0' | xargs -0 grep -a -l -F "${PATS[@]}" 2>/dev/null | sed "s#$RUN#<run>#" || true; }
find "$RUN" -type f ! -name '*.log' ! -name 'report.txt' ! -name '*.files' ! -name '*.list' ! -name '.start' > "$RUN/scan-run.list"
find "$TMPDIR" "$USERDIR" -type f -newer "$RUN/.start" 2>/dev/null > "$RUN/scan-new.list" || true
sort -u "$RUN"/*.files | grep '^/' | grep -v -F "$RUN/" | while read -r f; do [ -f "$f" ] && echo "$f"; done > "$RUN/scan-opened.list" || true
say "files searched: run $(wc -l < "$RUN/scan-run.list" | tr -d ' '), changed under temp/user folders $(wc -l < "$RUN/scan-new.list" | tr -d ' '), other opened $(wc -l < "$RUN/scan-opened.list" | tr -d ' ')"
H1=$(hits < "$RUN/scan-run.list")
H2=$(hits < "$RUN/scan-new.list")
H4=$(hits < "$RUN/scan-opened.list")
say "hits in run folder: ${H1:-none}"
say "hits in files changed under TMPDIR and the user folder: ${H2:-none}"
say "hits in other files the processes opened: ${H4:-none}"
# Positive control: the same search finds the marker in a plain file.
printf 'x %s y' "${MARKERS[0]}" > "$RUN/control.plain"
say "positive control finds a plain marker: $(echo "$RUN/control.plain" | hits | wc -l | tr -d ' ') of 1"
rm -f "$RUN/control.plain"
say "control: marker is in the logs? $(grep -l -F "${PATS[@]}" "$RUN"/*.log 2>/dev/null | wc -l | tr -d ' ') log files (must be 0)"

say "== test 5, hardening"
"$BIN" harden | tee -a "$OUT"
say "shell ulimit -c: $(ulimit -c)"
say "fs_usage without sudo: $(perl -e 'alarm 3; exec @ARGV' fs_usage -w -f filesys 2>&1 | head -1 || true)"
say "report: $OUT"
