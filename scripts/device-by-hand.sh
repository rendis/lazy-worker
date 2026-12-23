#!/bin/bash
# A Lazy Worker device without a window on this Mac, to pair with the app of another system by hand. It keeps everything in
# a folder of its own and never touches the installed app. "Two systems by hand" in docs/agents/remote-and-devices.md
# explains it.
set -euo pipefail

home=${LW_DEVICE_HOME:-$HOME/.lwmac}
run=$home/run
source=$(cd "$(dirname "$0")/../src-tauri" && pwd)
fail() { echo "device-by-hand.sh: $*" >&2; exit 1; }
alive() { [ -f "$run/pid" ] && kill -0 "$(cat "$run/pid")" 2>/dev/null; }

case ${1:-help} in
  start)
    alive && fail "it is running already."
    [ -x "$source/target/debug/lazy-worker" ] || fail "build the program first: cargo build --features tauri/custom-protocol"
    test=$(cd "$source" && cargo test --no-run 2>&1 | sed -n 's/.*Executable unittests src.main.rs (\(.*\))/\1/p')
    [ -n "$test" ] || fail "the tests did not build: cargo test --no-run"
    # A new run has a new key, so what the last one kept is of no use.
    rm -rf "$run" "$home/Library"; mkdir -p "$run"; chmod 700 "$home" "$run"; mkfifo "$run/in"
    # Copies, so building again does not change the ones that run.
    cp "$source/target/debug/lazy-worker" "$run/lazy-worker"; cp "$source/$test" "$run/device"
    printf '#!/bin/sh\nHOME=%q exec %q "$@"\n' "$home" "$run/lazy-worker" > "$run/helper"; chmod 700 "$run/helper"
    (exec 3<> "$run/in"; HOME=$home LAZY_WORKER_BY_HAND=$home LAZY_WORKER_TEST_PROGRAM=$run/lazy-worker LAZY_WORKER_TEST_HELPER=$run/helper \
      nohup "$run/device" a_device_by_hand --ignored --nocapture <&3 > "$run/out" 2>&1 & echo $! > "$run/pid")
    sleep 3; cat "$run/out" ;;
  send)
    alive || fail "it is not running (device-by-hand.sh start)."
    before=$(wc -l < "$run/out"); printf '%s\n' "${2:?usage: device-by-hand.sh send <json>}" > "$run/in"
    for _ in $(seq 300); do [ "$(wc -l < "$run/out")" -gt "$before" ] && break; sleep .2; done
    tail -n +$((before + 1)) "$run/out" ;;
  stop) if alive; then kill "$(cat "$run/pid")"; fi; rm -f "$run/pid" ;;
  *) echo "device-by-hand.sh start | send '<json>' | stop" ;;
esac
