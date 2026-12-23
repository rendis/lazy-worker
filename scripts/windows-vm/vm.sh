#!/bin/bash
# Installs and drives a Windows 11 test machine in UTM, from the Mac that hosts it. `vm.sh help` lists the commands, and
# docs/agents/windows-vm.md explains how to work with them.
set -euo pipefail

name=${LW_VM:-Lazy Worker Windows 11}
home=${LW_VM_HOME:-$HOME/.lazy-worker-winvm}
key=${LW_VM_KEY:-$HOME/.ssh/lazy-worker-winvm}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
utmctl=/Applications/UTM.app/Contents/MacOS/utmctl
options=(-i "$key" -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new -o ConnectTimeout=5
  -o ServerAliveInterval=15 -o "UserKnownHostsFile=\"$home/known_hosts\"" -o "HostKeyAlias=${name// /-}")

fail() { echo "vm.sh: $*" >&2; exit 1; }
utm() { osascript -e "tell application \"UTM\" to $1"; }
machine() { echo "virtual machine named \"$name\""; }
state() { "$utmctl" status "$name"; }
# UTM starts the machine and still answers -10004 to `--hide` when it has no window to hide.
turn_on() { "$utmctl" start "$name" --hide 2> >(grep -v 'OSStatus error -10004' >&2); }

# The address changes between starts, so the guest agent gives it each time.
address() { "$utmctl" ip-address "$name" 2>/dev/null | grep -E '^[0-9]+(\.[0-9]+){3}$' | grep -v '^169\.254' | head -1; }
# Sets `ip`. It never leaves it empty, because `ssh lw@` with no address reaches this Mac.
find_it() { ip=$(address || true); [ -n "$ip" ] || fail "\"$name\" has no address. Is it on? (vm.sh start)"; }
remote() { find_it; ssh "${options[@]}" "lw@$ip" "$@"; }
copy() { find_it; scp -q "${options[@]}" "$@" "lw@$ip:C:/lw-tools/"; }

ready() {
  local end=$((SECONDS + $1))
  until (remote exit) >/dev/null 2>&1; do
    [ $SECONDS -lt $end ] || fail "Windows did not answer in $1 s. See its screen with: vm.sh shot screen.png"
    sleep 3
  done
  echo "Windows answers at $(address)"
}

# Runs the PowerShell of stdin in the desktop session of the test machine: desk <seconds>. Windows PowerShell reads a file
# as UTF-8 only with its mark, and the name of its own lets two of them run at once.
desk() {
  local work step code=0; work=$(mktemp -d); step=step-$$.ps1
  { printf '\xef\xbb\xbf'; cat; } > "$work/$step"
  copy "$here/guest/desk.ps1" "$work/$step"; rm -r "$work"
  remote "powershell -NoProfile -ExecutionPolicy Bypass -File C:\\lw-tools\\desk.ps1 C:\\lw-tools\\$step $1; \$code = \$LASTEXITCODE; Remove-Item C:\\lw-tools\\$step; exit \$code" || code=$?
  return $code
}

create() {
  [ -f "${1:-}" ] || fail "usage: vm.sh create <Windows 11 Arm64 .iso>"
  local iso work; iso=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
  "$utmctl" list | grep -qF " $name" && fail "\"$name\" exists already."
  mkdir -p "$home"; chmod 700 "$home"
  [ -f "$key" ] || ssh-keygen -q -t ed25519 -N '' -C lazy-worker-winvm -f "$key"
  work=$(mktemp -d); cp "$here"/setup/* "$work"; cp "$key.pub" "$work/key.pub"
  rm -f "$home/setup.iso"; hdiutil makehybrid -quiet -iso -joliet -default-volume-name LWSETUP -o "$home/setup.iso" "$work"; rm -r "$work"
  osascript - "$name" "$iso" "$home/setup.iso" "${LW_VM_MEMORY:-8192}" "${LW_VM_CORES:-$(($(sysctl -n hw.ncpu) / 2))}" <<'A'
on run {vmName, iso, setupIso, megabytes, cores}
  with timeout of 900 seconds
    tell application "UTM"
      set vm to make new virtual machine with properties {backend:qemu, configuration:{name:vmName, architecture:"aarch64", machine:"virt", memory:(megabytes as integer), cpu cores:(cores as integer), hypervisor:true, uefi:true, tpm:true, rtc local time:true, network interfaces:{{mode:shared}}, displays:{{hardware:"virtio-ramfb", dynamic resolution:true}}, drives:{{removable:true, interface:USB, source:(POSIX file iso)}, {removable:false, interface:NVMe, guest size:102400}, {removable:true, interface:USB, source:(POSIX file setupIso)}, {removable:true, interface:USB}}}}
      install guest tools vm
    end tell
  end timeout
end run
A
  turn_on
  # The disc starts only when a key is pressed in its first seconds.
  for _ in $(seq 1 14); do utm "input keystroke ($(machine)) text \" \"" >/dev/null 2>&1 || true; sleep 1; done
  echo "Windows is installing by itself."
  ready 3600
  until (remote 'if (-not (Test-Path C:\lw-tools\ready)) { exit 1 }') >/dev/null 2>&1; do sleep 3; done
  # With the disc in, a key at any later start would install Windows again over this one.
  stop >/dev/null
  osascript - "$name" <<'A'
on run {vmName}
  tell application "UTM"
    set vm to virtual machine named vmName
    set config to configuration of vm
    set kept to {}
    repeat with one in drives of config
      if not removable of one then set end of kept to contents of one
    end repeat
    set drives of config to kept
    update configuration of vm with config
  end tell
end run
A
  turn_on
  ready 300
}

# Windows may install its updates first, and start again in the middle: asks until it is off, and never cuts it.
stop() {
  local end=$((SECONDS + 1800)) asked=-60
  while [ "$(state)" != stopped ]; do
    [ $SECONDS -lt $end ] || fail "Windows is still on. See its screen with: vm.sh shot screen.png"
    if [ $((SECONDS - asked)) -ge 60 ]; then asked=$SECONDS; (remote 'shutdown /s /t 0') >/dev/null 2>&1 || "$utmctl" stop "$name" --request || true; fi
    sleep 3
  done
  "$utmctl" list
}

# Tracked and new files, and the built pages. The build folder and the packages of the test machine stay.
sync() {
  local work; work=$(mktemp -d); cd "$root"
  [ -d dist ] || fail "build the pages first: npm run build"
  { git ls-files --cached --others --exclude-standard; find dist -type f; } | sort -u | while IFS= read -r file; do [ ! -f "$file" ] || printf '%s\n' "$file"; done > "$work/files"
  COPYFILE_DISABLE=1 tar -czf "$work/tree.tgz" -T "$work/files"; copy "$work/tree.tgz"; rm -r "$work"
  remote 'New-Item -ItemType Directory -Force C:\lw | Out-Null; Get-ChildItem C:\lw -Force | Where-Object Name -notin "node_modules", "src-tauri" | Remove-Item -Recurse -Force; if (Test-Path C:\lw\src-tauri) { Get-ChildItem C:\lw\src-tauri -Force | Where-Object Name -ne "target" | Remove-Item -Recurse -Force }; tar -xzf C:\lw-tools\tree.tgz -C C:\lw; if ($LASTEXITCODE) { exit 1 }; "copied to C:\lw"'
}

run_cargo() {
  desk "${LW_VM_SECONDS:-3600}" <<P
\$clang = Get-ChildItem 'C:\\Program Files*\\Microsoft Visual Studio\\*\\*\\VC\\Tools\\Llvm\\ARM64\\bin\\clang.exe', 'C:\\Program Files*\\Microsoft Visual Studio\\*\\*\\VC\\Tools\\Llvm\\bin\\clang.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
\$env:Path = "\$env:USERPROFILE\\.cargo\\bin;\$(\$clang.DirectoryName);\$env:Path"
Set-Location C:\\lw\\src-tauri
cmd /c 'cargo $* 2>&1'
exit \$LASTEXITCODE
P
}

# Starts a copy of the app with the debugging port that `page` uses.
app() {
  desk 60 <<P
\$app = "${1:-\$env:LOCALAPPDATA\\Lazy Worker\\lazy-worker.exe}"
if (-not (Test-Path \$app)) { "not found: \$app"; exit 1 }
Get-Process lazy-worker -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 1
\$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9222'
Start-Process \$app; Start-Sleep 5
Get-Process lazy-worker | ForEach-Object { "\$(\$_.Path) \$(\$_.MainModule.FileVersionInfo.ProductVersion)" }
P
}

# The tunnel ends by itself once the page is done with it.
page() {
  [ $# -ge 1 ] || fail "usage: vm.sh page <shot.png|-> [javascript...]"
  local port=$((20000 + RANDOM))
  find_it
  ssh -f "${options[@]}" -o ExitOnForwardFailure=yes -L "127.0.0.1:$port:127.0.0.1:9222" "lw@$ip" 'Start-Sleep 3' >/dev/null
  node "$here/page.mjs" "$port" "$@"
}

command=${1:-help}; [ $# -eq 0 ] || shift
case $command in
  create) create "$@" ;;
  start) [ "$(state)" = started ] || turn_on; ready 300 ;;
  stop) stop ;;
  status) "$utmctl" list; address || true ;;
  ssh) remote "$@" ;;
  copy) copy "$@" ;;
  desk) desk "${2:-60}" < "$1" ;;
  tools) copy "$here/guest/tools.ps1"; remote 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\lw-tools\tools.ps1; exit $LASTEXITCODE' ;;
  sync) sync ;;
  cargo) run_cargo "$@" ;;
  app) app "$@" ;;
  page) page "$@" ;;
  shot) case ${1:?usage: vm.sh shot <file.png>} in /*) file=$1 ;; *) file=$PWD/$1 ;; esac; utm "capture screen ($(machine)) to (POSIX file \"$file\")" ;;
  click) utm "input mouse click ($(machine)) at {$1, $2}" ;;
  type) utm "input keystroke ($(machine)) text \"$1\"" ;;
  keys) codes=$*; utm "input scan code ($(machine)) codes {${codes// /, }}" ;;
  help) cat <<'H'
vm.sh create <windows.iso>        make the test machine and install Windows on it, with no questions
vm.sh tools                       install the build tools: Visual Studio C++, Rust, Node
vm.sh start | stop | status       turn it on, turn it off, see it
vm.sh ssh [command]               PowerShell over SSH, with no desktop
vm.sh desk <file.ps1> [seconds]   run a file of this Mac in the desktop session
vm.sh copy <file...>              copy files to C:\lw-tools
vm.sh sync                        copy this working tree to C:\lw
vm.sh cargo <arguments>           run cargo there, in the desktop session
vm.sh app [path]                  open the installed app, or another copy of it, ready for `page`
vm.sh page <shot.png|-> [js...]   run JavaScript in the app and photograph its page
vm.sh shot <file.png>             photograph the whole screen
vm.sh click <x> <y>               click a point of that photograph
vm.sh type <text>                 type ASCII text
vm.sh keys <scan code...>         press keys by their PC AT codes: 1 129 is Esc
H
  ;;
  *) fail "unknown command: $command (vm.sh help)" ;;
esac; exit
