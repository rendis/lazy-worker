#!/bin/sh
# Fails when system-specific code appears outside src-tauri/src/platform/.
# scripts/platform-leaks.allow holds "path:count" lines (matching lines per file).
# A file's count may only fall. A file that is not listed must have none.
# Run: npm run check:platform. Run with --write to rewrite the allowlist after a step shrinks it.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
allow=scripts/platform-leaks.allow
patterns=$(mktemp)
counts=$(mktemp)
trap 'rm -f "$patterns" "$counts"' EXIT

cat > "$patterns" <<'PATTERNS'
cfg(target_os
cfg(unix)
cfg(not(unix))
cfg(windows)
std::os::unix
std::os::windows
libc::
objc2
security_framework
"/usr/
"/bin/
"/sbin/
"/System/
launchctl
osascript
.command"
PATTERNS

# Rust sources outside the platform folder and the build script.
find src-tauri -name '*.rs' -not -path 'src-tauri/target/*' \
  -not -path 'src-tauri/src/platform/*' -not -path 'src-tauri/build.rs' | sort |
while IFS= read -r file; do
  n=$(grep -F -f "$patterns" "$file" | grep -v 'windows_subsystem' | wc -l | tr -d ' ')
  if [ "$n" -gt 0 ]; then
    printf '%s:%s\n' "$file" "$n"
  fi
done > "$counts"

if [ "${1:-}" = "--write" ]; then
  cp "$counts" "$allow"
  echo "Wrote $allow"
  exit 0
fi

total=0
fail=0
while IFS=: read -r file n; do
  total=$((total + n))
  limit=$(grep "^$file:" "$allow" 2>/dev/null | head -n 1 | cut -d: -f2 || true)
  limit=${limit:-0}
  printf '%6s  %s (allowed %s)\n' "$n" "$file" "$limit"
  if [ "$n" -gt "$limit" ]; then
    echo "ERROR: $file has $n system-specific lines, $limit allowed. Put the code under src-tauri/src/platform/." >&2
    fail=1
  fi
done < "$counts"
echo "Total: $total system-specific lines outside src-tauri/src/platform/"
exit "$fail"
