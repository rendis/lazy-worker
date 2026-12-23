#!/bin/bash
# Installs and drives an Ubuntu 26.04 test machine in UTM, from the Mac that hosts it. `vm.sh help` lists the commands, and
# docs/agents/linux-vm.md explains how to work with them.
set -euo pipefail

name=${LW_VM:-Lazy Worker Ubuntu 26.04}
home=${LW_VM_HOME:-$HOME/.lazy-worker-linuxvm}
key=${LW_VM_KEY:-$HOME/.ssh/lazy-worker-linuxvm}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
utmctl=/Applications/UTM.app/Contents/MacOS/utmctl
options=(-i "$key" -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new -o ConnectTimeout=5
  -o ServerAliveInterval=15 -o "UserKnownHostsFile=\"$home/known_hosts\"" -o "HostKeyAlias=${name// /-}")
# Rust, and the libraries of the system, which .cargo/config.toml hides from the build of macOS.
tools='export PATH=$HOME/.cargo/bin:$PATH PKG_CONFIG_LIBDIR=$(pkg-config --variable pc_path pkg-config);'
# What a program needs to belong to the desktop of the person.
session='export XDG_RUNTIME_DIR=/run/user/$(id -u); export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus WAYLAND_DISPLAY=wayland-0 DISPLAY=:0 XDG_CURRENT_DESKTOP=ubuntu:GNOME XDG_SESSION_TYPE=wayland; export XAUTHORITY=$(ls -t $XDG_RUNTIME_DIR/.mutter-Xwaylandauth.* 2>/dev/null | head -1);'

fail() { echo "vm.sh: $*" >&2; exit 1; }
utm() { osascript -e "tell application \"UTM\" to $1"; }
machine() { echo "virtual machine named \"$name\""; }
state() { "$utmctl" status "$name"; }
# UTM starts the machine and still answers -10004 to `--hide` when it has no window to hide.
turn_on() { "$utmctl" start "$name" --hide 2> >(grep -v 'OSStatus error -10004' >&2); }
codes() { local all=$*; utm "input scan code ($(machine)) codes {${all// /, }}"; }
shot() { utm "capture screen ($(machine)) to (POSIX file \"$1\")"; }

# The address changes between starts, so the guest agent gives it each time.
address() { "$utmctl" ip-address "$name" 2>/dev/null | grep -E '^[0-9]+(\.[0-9]+){3}$' | grep -v '^169\.254' | head -1; }
# Sets `ip`. It never leaves it empty, because `ssh lw@` with no address reaches this Mac.
find_it() { ip=$(address || true); [ -n "$ip" ] || fail "\"$name\" has no address. Is it on? (vm.sh start)"; }
remote() { find_it; ssh "${options[@]}" "lw@$ip" "$@"; }
copy() { find_it; scp -q "${options[@]}" "$@" "lw@$ip:"; }
desk() { remote "$session $*"; }

# In a subshell, because `remote` ends the script when the machine has no address yet.
wait_for() {
  local end=$((SECONDS + $1)); shift
  until ("$@") >/dev/null 2>&1; do [ $SECONDS -lt $end ] || return 1; sleep 3; done
}

# Ready is a desktop in front, not only a network. The account signs in by itself, so nothing gives the keyring its
# password, which is empty: this opens it.
ready() {
  wait_for "$1" remote 'pgrep -u lw -x gnome-shell && test -S /run/user/$(id -u)/wayland-0' || fail "Ubuntu did not answer in $1 s. See its screen with: vm.sh shot screen.png"
  local open='busctl --user get-property org.freedesktop.secrets /org/freedesktop/secrets/collection/login org.freedesktop.Secret.Collection Locked 2>/dev/null | grep -q false'
  desk "$open" || desk 'systemctl --user stop gnome-keyring-daemon.service gnome-keyring-daemon.socket; pkill -x gnome-keyring-d; sleep 1; (echo | setsid gnome-keyring-daemon --unlock --components=secrets,pkcs11 >/dev/null 2>&1 &); sleep 2;'" $open" ||
    echo "vm.sh: the keyring is still locked, so the app cannot keep a key" >&2
  echo "Ubuntu answers at $(address)"
}

# Whether the menu of the installer is in front: its first line is marked, so there is a light bar where the logo that
# comes before it, with a screen of the same size, is black.
at_menu() {
  shot "$work/menu.png" && [ "$(sips -g pixelWidth "$work/menu.png" | awk 'END { print $2 }')" = 800 ] || return 1
  sips -c 4 4 --cropOffset 146 600 -s format bmp "$work/menu.png" --out "$work/bar.bmp" && [ "$((0x$(tail -c 1 "$work/bar.bmp" | xxd -p)))" -gt 100 ]
}

create() {
  [ -f "${1:-}" ] || fail "usage: vm.sh create <ubuntu-26.04-desktop-arm64.iso>"
  local iso; iso=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
  "$utmctl" list | grep -qF " $name" && fail "\"$name\" exists already."
  mkdir -p "$home"; chmod 700 "$home"
  [ -f "$key" ] || ssh-keygen -q -t ed25519 -N '' -C lazy-worker-linuxvm -f "$key"
  work=$(mktemp -d); mkdir "$work/seed"; cp "$here/setup/meta-data" "$work/seed"
  sed "s|@KEY@|$(cat "$key.pub")|" "$here/setup/user-data" > "$work/seed/user-data"
  rm -f "$home/seed.iso"; hdiutil makehybrid -quiet -iso -joliet -default-volume-name CIDATA -o "$home/seed.iso" "$work/seed"
  osascript - "$name" "$iso" "$home/seed.iso" "${LW_VM_MEMORY:-8192}" "${LW_VM_CORES:-$(($(sysctl -n hw.ncpu) / 2))}" <<'A'
on run {vmName, iso, seedIso, megabytes, cores}
  with timeout of 600 seconds
    tell application "UTM"
      make new virtual machine with properties {backend:qemu, configuration:{name:vmName, architecture:"aarch64", machine:"virt", memory:(megabytes as integer), cpu cores:(cores as integer), hypervisor:true, uefi:true, network interfaces:{{mode:shared}}, displays:{{hardware:"virtio-gpu-gl-pci", dynamic resolution:false}}, sound devices:{{hardware:"intel-hda"}}, drives:{{removable:true, interface:USB, source:(POSIX file iso)}, {removable:false, interface:VirtIO, guest size:81920}, {removable:true, interface:USB, source:(POSIX file seedIso)}}}}
    end tell
  end timeout
end run
A
  turn_on
  wait_for 90 at_menu || fail "the menu of the installer did not appear. See the screen with: vm.sh shot screen.png"
  # Without this word at the end of its start line, the installer stops to ask before it erases the disk: `e` to edit,
  # three lines down, to the end of the line, the word, and F10 to start.
  utm "input keystroke ($(machine)) text \"e\""; sleep 3
  for _ in 1 2 3; do codes 224 80 224 208; sleep 1; done
  codes 29 18 146 157; sleep 1
  utm "input keystroke ($(machine)) text \" autoinstall\""; sleep 3
  codes 68 196; rm -r "$work"
  echo "Ubuntu is installing by itself."
  off() { [ "$(state)" = stopped ]; }
  wait_for 3600 off || fail "Ubuntu is still installing after an hour. See its screen with: vm.sh shot screen.png"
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
  rm -f "$home/seed.iso"
  turn_on
  ready 300
}

stop() {
  (remote 'sudo systemctl poweroff') >/dev/null 2>&1 || "$utmctl" stop "$name" --request || true
  off() { [ "$(state)" = stopped ]; }
  wait_for 180 off || fail "Ubuntu is still on. See its screen with: vm.sh shot screen.png"
  "$utmctl" list
}

# Tracked and new files, and the built pages. What the test machine built stays.
sync() {
  local work; work=$(mktemp -d); cd "$root"; find_it
  [ -d dist ] || fail "build the pages first: npm run build"
  { git ls-files --cached --others --exclude-standard; find dist -type f; } | sort -u | while IFS= read -r file; do [ ! -e "$file" ] || printf '%s\n' "$file"; done > "$work/files"
  COPYFILE_DISABLE=1 tar --no-xattrs -czf "$work/tree.tgz" -T "$work/files"; copy "$work/tree.tgz"; rm -r "$work"
  remote 'mkdir -p lw && cd lw && find . -mindepth 1 -maxdepth 1 ! -name node_modules ! -name src-tauri -exec rm -rf {} + && { [ ! -d src-tauri ] || find src-tauri -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +; } && tar -xzf ../tree.tgz && rm ../tree.tgz && echo "copied to ~/lw"'
}

# In a unit of the desktop session, as the app runs. A program that `ssh` started is refused by the portals.
run_cargo() {
  desk "$tools cd ~/lw/src-tauri && systemd-run --user --pipe --wait --quiet --collect -d -p RuntimeMaxSec=${LW_VM_SECONDS:-3600} -E PATH -E PKG_CONFIG_LIBDIR -E DISPLAY -E XAUTHORITY -E WAYLAND_DISPLAY -E XDG_CURRENT_DESKTOP -E XDG_SESSION_TYPE cargo $* 2>&1"
}

# The same package that a person downloads, installed as they would.
package() {
  remote "$tools"' cd ~/lw && npm ci --no-audit --no-fund --silent && node scripts/linux-package.mjs '"$*"' > ~/package.log 2>&1 || { tail -40 ~/package.log; exit 1; }; file=$(tail -1 ~/package.log); sudo apt-get install -y -qq --reinstall --allow-downgrades "$file" > ~/install.log 2>&1 || { tail -20 ~/install.log; exit 1; }; ls -lh "$file"; dpkg-query -W lazy-worker'
}

# From its entry and in a scope of its own, as the desktop does. As a service it could not start itself again.
app() {
  desk 'pkill -u lw -x lazy-worker; sleep 1; setsid systemd-run --user --scope --quiet --collect --slice app.slice gtk-launch com.rendis.lazyworker > /tmp/lazy-worker.log 2>&1 < /dev/null & sleep 5; pgrep -a -x lazy-worker || { cat /tmp/lazy-worker.log; exit 1; }'
}

mouse() { remote "cat > /tmp/mouse.py && sudo python3 -I /tmp/mouse.py $*" < "$here/guest/mouse.py"; }

command=${1:-help}; [ $# -eq 0 ] || shift
case $command in
  create) create "$@" ;;
  start) [ "$(state)" = started ] || turn_on; ready 300 ;;
  stop) stop ;;
  status) "$utmctl" list; address || true ;;
  ssh) remote "$@" ;;
  copy) copy "$@" ;;
  desk) desk "$@" ;;
  tools) copy "$here/guest/tools.sh"; remote 'bash tools.sh' ;;
  sync) sync ;;
  cargo) run_cargo "$@" ;;
  package) package "$@" ;;
  app) app ;;
  shot) case ${1:?usage: vm.sh shot <file.png>} in /*) shot "$1" ;; *) shot "$PWD/$1" ;; esac ;;
  click) mouse "$1,$2" click ;;
  mouse) mouse "$@" ;;
  type) utm "input keystroke ($(machine)) text \"$1\"" ;;
  keys) codes "$@" ;;
  sign-in) remote 'sudo systemctl restart gdm'; sleep 5; ready 120 ;;
  help) cat <<'H'
vm.sh create <ubuntu.iso>         make the test machine and install Ubuntu on it, with no questions
vm.sh tools                       install the build tools: Rust, Node and the libraries
vm.sh start | stop | status       turn it on, turn it off, see it
vm.sh sign-in                     end the desktop session and open a new one
vm.sh ssh [command]               a command with no desktop
vm.sh desk <command>              a command in the desktop session
vm.sh copy <file...>              copy files to the home folder
vm.sh sync                        copy this working tree to ~/lw
vm.sh cargo <arguments>           run cargo there, in the desktop session
vm.sh package [--debug]           build the .deb there and install it
vm.sh app                         open the installed app again, as the desktop does
vm.sh shot <file.png>             photograph the whole screen
vm.sh click <x> <y>               click a point of that photograph
vm.sh mouse <step...>             move and drag: 100,200 down 300,400 up w0.5
vm.sh type <text>                 type ASCII text
vm.sh keys <scan code...>         press keys by their PC AT codes: 1 129 is Esc
H
  ;;
  *) fail "unknown command: $command (vm.sh help)" ;;
esac; exit
