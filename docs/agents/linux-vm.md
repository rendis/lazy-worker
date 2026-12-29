# Optional Ubuntu desktop reproduction from a Mac

Start with [When to test each system](../development.md#when-to-test-each-system). GitHub runs the native checks and can test the installed package. Use this guide only for an interactive desktop case that remains uncovered. Routine checks and releases need no VM.

How to install, drive and test Lazy Worker on Ubuntu 26.04 in a [UTM](https://mac.getutm.app) virtual machine on an Apple silicon Mac. Everything goes through [`scripts/linux-vm/vm.sh`](../../scripts/linux-vm/vm.sh). It does not use your mouse or keyboard, and UTM can stay hidden. Run `vm.sh help` for the list of commands. [Testing on Windows](windows-vm.md) works the same way.

## Set it up once

You need UTM 5, about 40 GB of free disk and 8 GB of memory to spare.

1. Download `ubuntu-26.04-desktop-arm64.iso` and `SHA256SUMS` from [the releases of Ubuntu](https://cdimage.ubuntu.com/releases/26.04/release/), and compare them:

   ```sh
   grep 'desktop-arm64.iso' SHA256SUMS | shasum -a 256 -c -
   ```

2. Install Ubuntu. It asks nothing, makes an SSH key for this machine only, and ends when the desktop answers. Allow about 30 minutes, because it also downloads the updates of Ubuntu.

   ```sh
   scripts/linux-vm/vm.sh create ~/Downloads/ubuntu-26.04-desktop-arm64.iso
   ```

3. Install the build tools, then save a snapshot to go back to:

   ```sh
   scripts/linux-vm/vm.sh tools
   scripts/linux-vm/vm.sh stop
   /Applications/UTM.app/Contents/MacOS/utmctl snapshot create "Lazy Worker Ubuntu 26.04" --name clean
   ```

The first time, macOS asks whether your terminal may control UTM. Allow it.

| Variable | What it changes | Default |
| --- | --- | --- |
| `LW_VM` | Name of the machine in UTM | `Lazy Worker Ubuntu 26.04` |
| `LW_VM_HOME` | Its folder: the known host | `~/.lazy-worker-linuxvm` |
| `LW_VM_KEY` | Its SSH key | `~/.ssh/lazy-worker-linuxvm` |
| `LW_VM_MEMORY`, `LW_VM_CORES` | Size, only for `create` | 8192 MB, half of the cores |
| `LW_VM_SECONDS` | Longest `cargo` run | 3600 |

## Work on a change

```sh
vm=scripts/linux-vm/vm.sh
$vm start
npm run build && $vm sync                         # this working tree, to ~/lw
$vm cargo test platform::                         # tests, in the desktop session
$vm cargo +1.96.0 clippy --all-targets -- -D warnings     # the version of the Mac: rustc --version
$vm package --debug                               # the .deb, built there and installed
$vm app                                           # open it as the desktop does
$vm shot screen.png                               # the whole screen, 1280 × 800
$vm click 236 507                                 # a point of that photograph
$vm stop
```

- Run only the tests of the part you change, then all of them once at the end. The first build takes minutes and the next ones are short, because `sync` keeps `target`.
- **Run Clippy there too, with the version of the Mac.** The one of the Mac does not read `platform/linux/`, and a newer one has rules that the rest of the code does not follow yet. `rustup toolchain install <version> --profile minimal -c clippy` adds it.
- To look at a view only, the browser preview is faster: open it with `?system=linux`.
- Start the machine with `vm.sh start`, not from UTM. macOS lowers an idle UTM, and a machine that starts then stays slow until it is off. The script opens UTM again when no other machine is on.
- `app` closes the copy that is open. The data is in `~/.config/com.rendis.lazyworker`.

## Choose the right way in

| To | Use | Because |
| --- | --- | --- |
| Read files, processes or logs | `ssh` | Fast. It has no desktop. |
| Use `gsettings`, `gnome-extensions`, `busctl --user`, the clipboard or a window | `desk` | It has the session of the person. |
| Run tests | `cargo` | It is a unit of the session. The portals of the desktop refuse a program that `ssh` started. |
| See the app, the top bar, notices and the questions of the desktop | `shot` | It photographs the whole screen. |
| Answer them | `click`, `mouse`, `type`, `keys` | They arrive as hardware, so the desktop accepts them. |

`click` takes the pixels of the last `shot`, so do not scale the picture before you measure. Photograph again after each click: do not click twice on a guess.

## Pair it with the Mac

Never use the installed app of the Mac for a test. Use one of these:

- **Without a window on the Mac**, which is enough for most changes: `scripts/device-by-hand.sh`, explained in [Two systems by hand](remote-and-devices.md#two-systems-by-hand). With `LAZY_WORKER_TEST_DIALS=1` it behaves as a Windows device.
- **With the screens of both**: Lazy Worker Dev on the Mac, with `npm run tauri dev`. Its data is apart from the installed app.

The order that works, for either:

1. On Ubuntu, **Devices → Connect a device → Let another control this one**: turn on remote access, then make a code. Turning it on asks for the password of an administrator, which this account does not have: see [Questions for a password](#questions-for-a-password).
2. On the Mac, **Connect a device** with the address of `vm.sh status`, the user `lw` and the code.
3. Repeat it the other way round. The Mac needs its own remote access on.
4. Try what the change touches **in both directions**, and compare it with [What works on each system](../platforms.md): tools, actions, terminal, mailbox, files, screen, applications, shared internet and the Hub.
5. Turn one device off and on: the links come back by themselves.
6. When you finish, **Forget** the device on both sides.

## Test the package as a person would

1. `vm.sh package` builds the same `.deb` that is published and installs it. Without `--debug` it takes longer and is the only one whose speed and memory mean something.
2. Install it once from App Center too, as the [README](../../README.md#ubuntu-2604) says, and read what it shows. Open it from the applications of the desktop with `shot` and `click`, not only with `vm.sh app`.
3. Check the first start, the icon in the top bar, **Open when you sign in** with `vm.sh sign-in`, an update from the previous version, and what `sudo apt remove lazy-worker` leaves behind.
4. After a change of `linux/extension/`, run `vm.sh sign-in`: the desktop reads an extension only when the session starts.

## Questions for a password

The account signs in by itself and has no password, so nobody can answer when the desktop asks for one. Do not give it a real one:

- **The keyring** has an empty password. `vm.sh start` opens it. If the app says that the keyring did not answer, run `vm.sh start` again.
- **An administrator's question** (`pkexec`): photograph it to check its words, and cancel it. To go past it, allow that action while you test, and delete the rule at the end:

  ```sh
  echo 'polkit.addRule(function (action, subject) { if (action.id === "<id>" && subject.user === "lw") return polkit.Result.YES; });' |
    scripts/linux-vm/vm.sh ssh 'sudo tee /etc/polkit-1/rules.d/49-lazy-worker-test.rules'
  ```

  The actions of the app are in `src-tauri/linux/`, and App Center asks for `org.freedesktop.packagekit.package-install-untrusted`. When nothing changes, `journalctl -u polkit` says why the rule was refused.

## Rules that save time

- **Do not mix `package` and `package --debug` over the same data.** A debug build keeps its keys under other names, so the published one says that the key of the boards and meetings of the other is missing. Go back to the snapshot, or move `~/.config/com.rendis.lazyworker` away.
- **Wait for a sign, not for a time:** a file, a process or a line of the log.
- **Colours in a photograph are lighter than the real ones.** Do not judge a palette by them.
- **Open the app with `vm.sh app`, never as a service.** A service cannot start itself again after an update.
- **`pkill -f` and `pgrep -f` find the shell that carries the same words.** Use `-x lazy-worker`.
- **The address of the machine can change.** Ask `vm.sh status`, and do not write it in a script.
- **Watch the disk.** `~/lw/src-tauri/target` grows by gigabytes, and `target/debug/incremental` can go at any time.
- **Ask for the screen first** when it does not answer: `vm.sh shot` works even without network.
- **Turn it off when you finish.** With the window of the app open it uses the processor of the Mac.
- **Do not open the folder of UTM** (`~/Library/Containers/com.utmapp.UTM`). macOS stops the command until a person answers a question on the screen. Ask UTM instead, with `utmctl` or AppleScript.
- **Do not sign in to real accounts there.** Only the SSH key gets in, and only from the network of this Mac.

## What it cannot tell you

A virtual machine says nothing about a graphics card, a battery, a closed lid, sleep, a pen, a fingerprint reader, several screens or speed, and this one is ARM64: the x64 package is only built, and its dependencies resolved, by [linux-packages.mjs](../../scripts/linux-packages.mjs). Say so when you report a test, and ask for a physical device when the change is about one of these.
