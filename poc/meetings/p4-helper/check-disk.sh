#!/bin/sh
# Check 4: did the helper leave prompt data on disk?
# Searches the sandbox container and the helper's per-app cache and temp folders for the rare
# strings of the prompts (text marker, and the spoken code name as the models wrote it).
# Usage: sh check-disk.sh <runs dir>
RUNS="$1"
ID=com.rendis.lazyworker.p4helper
CONTAINER="$HOME/Library/Containers/$ID"
CACHE="$(getconf DARWIN_USER_CACHE_DIR)$ID"
TMP="$(getconf DARWIN_USER_TEMP_DIR)$ID"
echo "== files in the container (excluding the system symlinks)"
find "$CONTAINER" -type f -exec ls -l {} \;
echo "== files in the per-app cache and temp folders"
find "$CACHE" "$TMP" -type f -exec ls -l {} \; 2>/dev/null
echo "== search for ZQXMARKER7731 and Brambl (case-insensitive, binary too)"
grep -r -a -i -l -E "ZQXMARKER7731|Brambl" "$CONTAINER" "$CACHE" "$TMP" 2>/dev/null || echo "no match"
echo "== regular files the helper had open for writing (lsof FD with w or u)"
grep -h -E " [0-9]+[wu] +REG " "$RUNS"/*/*/lsof-*.txt | awk '{print $1, $4, $NF}' | sort -u
