# Optional Windows desktop reproduction from a Mac

Start with [When to test each system](../development.md#when-to-test-each-system). GitHub runs the native checks and can test the installed package. Use this guide only for an interactive desktop case that remains uncovered. Routine checks and releases need no VM.

How to install, drive and test Lazy Worker on Windows 11 in a [UTM](https://mac.getutm.app) virtual machine on an Apple silicon Mac. Everything goes through [`scripts/windows-vm/vm.sh`](../../scripts/windows-vm/vm.sh). It does not use your mouse or keyboard, and UTM can stay hidden. Run `vm.sh help` for the list of commands.

## Set it up once

You need UTM 5, Node 22, about 60 GB of free disk and 8 GB of memory to spare.

1. Download the [Windows 11 Arm64 image](https://www.microsoft.com/en-us/software-download/windows11arm64) from Microsoft and compare its SHA-256 with the one on that page. The link lasts 24 hours.
2. Install Windows. It asks nothing, makes an SSH key for this machine only, and ends when Windows answers. Allow about 40 minutes: the last step waits for Windows to download its SSH server.

   ```sh
   scripts/windows-vm/vm.sh create ~/Downloads/<image>.iso
   ```

3. Install the build tools, about 20 minutes, then save a snapshot to go back to:

   ```sh
   scripts/windows-vm/vm.sh tools
   scripts/windows-vm/vm.sh stop
   /Applications/UTM.app/Contents/MacOS/utmctl snapshot create "Lazy Worker Windows 11" --name clean
   ```

The first time, macOS asks whether your terminal may control UTM. Allow it. Windows stays without activation, which is enough for tests.

| Variable | What it changes | Default |
| --- | --- | --- |
| `LW_VM` | Name of the machine in UTM | `Lazy Worker Windows 11` |
| `LW_VM_HOME` | Its folder: setup disc and known host | `~/.lazy-worker-winvm` |
| `LW_VM_KEY` | Its SSH key | `~/.ssh/lazy-worker-winvm` |
| `LW_VM_MEMORY`, `LW_VM_CORES` | Size, only for `create` | 8192 MB, half of the cores |
| `LW_VM_SECONDS` | Longest `cargo` run | 3600 |

## Work on a change

```sh
vm=scripts/windows-vm/vm.sh
$vm start
npm run build && $vm sync                                    # this working tree, to C:\lw
$vm cargo test platform:: -- --test-threads=4                # tests, in the desktop session
$vm cargo build --features tauri/custom-protocol             # the app with its pages inside
$vm app 'C:\lw\src-tauri\target\debug\lazy-worker.exe'       # open it
$vm page page.png 'click("Settings"); await wait(500); return document.title'
$vm shot screen.png                                          # the whole screen
$vm stop
```

- Run only the tests of the part you change, then all of them once at the end. The first build takes about 10 minutes and the next ones are short, because `sync` keeps `target`.
- `app` closes the copy that is open and uses the same data as the installed app. `page` sees the words in the language of the app.
- Without `--features tauri/custom-protocol` the app looks for the development server and shows an empty window.
- Start a long `cargo` run in the background and go on with something else. Its output arrives when it ends.
- Before you send a change to the machine, `npm run verify` on the Mac finds most of the failures sooner.

## Choose the right way in

| To | Use | Because |
| --- | --- | --- |
| Read files, processes, the registry or logs | `ssh` | Fast. It has no desktop. |
| Run tests, open apps, use windows, the tray, the clipboard or a shortcut | `desk <file.ps1>` | It runs in the session of the person, as the app does. |
| Press buttons and read text of the app | `page` | Exact, and it needs no coordinates. |
| See the taskbar, notices, menus, installers and Windows questions | `shot` | `page` only sees the inside of the app. |
| Answer them, or open something that needs a real press | `click`, `type`, `keys` | They arrive as hardware, so Windows does not refuse them. |

`click` takes the pixels of the last `shot`, so do not scale the picture before you measure. Photograph again after each click: do not click twice on a guess.

## Pair it with the Mac

Never use the installed app of the Mac for a test. Use one of these:

- **Without a window on the Mac**, which is enough for most changes: `scripts/device-by-hand.sh`, explained in [Two systems by hand](remote-and-devices.md#two-systems-by-hand).
- **With the screens of both**: Lazy Worker Dev on the Mac, with `npm run tauri dev`. Its data is apart from the installed app.

Windows opens the connection in both directions, so **the remote access that has to be on is always the one of the Mac**, and nothing is turned on at Windows.

1. **The Mac controls Windows:** on Windows, **Devices → Connect a device → Let another control this one**, choose what the Mac may do, and it shows a code. On the Mac, **Connect a device**, choose the Windows device and type the code.
2. **Windows controls the Mac:** on the Mac, **Devices → Connect a device → Let another control this one** makes the code. On Windows, **Connect a device** and type it.
3. Try what the change touches in both directions, and compare it with [What works on each system](../platforms.md): tools, actions, terminal, mailbox, shared internet and the Hub.
4. Turn the remote access of the Mac off and on: the page of the Windows device says that it is offline, and it comes back by itself.
5. When you finish, **Forget** the device on both sides.

Two Windows devices cannot be paired with each other yet.

## Test the installer as a person would

1. Build both with `node scripts/windows-installers.mjs --out <folder>`. It needs `windowsBuilder` in `.release.local.json`. For this machine, with the address that `vm.sh status` gives:

   ```json
   "windowsBuilder": { "ssh": ["-i", "~/.ssh/lazy-worker-winvm", "-o", "UserKnownHostsFile=~/.lazy-worker-winvm/known_hosts", "-o", "HostKeyAlias=lazy-worker-windows-11", "lw@<address>"] }
   ```

2. `vm.sh copy` the `-setup.exe`, and give it the mark of a download. Without it SmartScreen stays silent:

   ```powershell
   Set-Content C:\lw-tools\<name>-setup.exe -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"
   ```

3. Open it with `Start-Process explorer.exe <path>` in a `desk` script, then go through it with `shot` and `click`.
4. Check the version, the first start, an update from the previous version, and what the uninstaller leaves behind.

The x64 installer also runs here, because Windows on ARM emulates it.

## Rules that save time

- **Put a script in a file.** A long command through `ssh` loses its quotes on the way. `desk` also keeps accents and the exit code.
- **Never test `ssh.exe` from `ssh`.** It inherits a variable of the server (`…_POSIX_FD_STATE`) and stalls after 64 KB. From `desk` it works.
- **Wait for a sign, not for a time:** a file, a process or a text in the page.
- **Start it with `vm.sh start`, not from UTM.** macOS lowers an idle UTM, and a machine that starts then stays at the lowest priority until it is off, about three times slower. The script opens UTM again when no other machine is on, and warns if the priority is still low.
- **Turn it off with `vm.sh stop`.** Windows may install updates first and start again in the middle, for several minutes. The command waits. Forcing it can break the machine.
- **Look at `utmctl list` after you turn it off** when another machine is on in UTM.
- **Watch the disk.** `C:\lw\src-tauri\target` grows by gigabytes, and it can go at any time.
- **Ask for the screen first** when it does not answer: `vm.sh shot` works even without network.
- **A photograph can be old.** It froze once while Windows went on working. When nothing changes, compare its clock with `vm.sh ssh Get-Date`. Turning the machine off and on brings it back.
- **Do not open the folder of UTM** (`~/Library/Containers/com.utmapp.UTM`). macOS stops the command until a person answers a question on the screen. Ask UTM instead, with `utmctl` or AppleScript (`sdef /Applications/UTM.app` lists what it knows).
- **Do not sign in to real accounts there.** The test account has no password. Only the SSH key gets in, and only from the network of this Mac.

## What it cannot tell you

A virtual machine says nothing about a battery, a closed lid, sleep, a pen, several screens, a real graphics card, or speed, and it only emulates x64. Say so when you report a test, and ask for a physical PC when the change is about one of these.
