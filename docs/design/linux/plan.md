# Lazy Worker on Linux: plan

Status: approved, 2026-12-22. Stage 0 is done; stage 1 is under way on `linux-v1`. What stage 0 observed is in [build-log.md](build-log.md). Facts marked *(to prove)* are still hypotheses.

## Goal

Ubuntu becomes a full peer of the Mac: it controls and it is controlled. This is wider than Windows v1, which only dials out.

- **Target:** Ubuntu 26.04 LTS, GNOME 50 on Wayland, a `.deb` for arm64 and x86_64.
- **Later, not in this plan:** Debian 13, Fedora, KDE. Out: Ubuntu 24.04, wlroots desktops.
- **Done** means that every row of the parity table works in the installed `.deb`, on the test machine, against a real Mac. A row that cannot reach parity says so in the app, in Help and in the guide, in English and Spanish.

## Parity table

This table is the acceptance list. Each row closes with an observed result, not with a passing unit test alone.

| Capability | Way on Ubuntu | Stage | Expected |
| --- | --- | --- | --- |
| Window, tray, notices, start at login | GTK window, StatusNotifier, desktop notifications, XDG autostart | 2 | Full |
| Secrets | Secret Service (GNOME Keyring), with a time limit and an explanation when the keyring is locked or missing | 2 | Full |
| Keep awake, also with the lid closed | logind inhibitors, taken from the desktop session | 2 | Full; a real lid still has to be closed |
| Appear active | RemoteDesktop portal, input through libei | 2 | Asks for permission |
| Quick launcher | GlobalShortcuts portal, window through XWayland | 2 | Full; GNOME asks once for the shortcut |
| Open Claude and Codex, providers, gateways | Existing core, new app adapter | 3 | Full |
| Pairing, discovery, Shared internet both ways, Hub | OpenSSH, Avahi | 3 | Full |
| Terminal, tools and actions of a Mac | Existing Unix code | 3 | Full |
| Being controlled: tools, actions, terminal, files, mailbox, applications | `sshd` drop-in, polkit prompt, systemd | 4 | Full |
| Boards | Existing engine | 5 | Full |
| Drawing on the screen | XWayland overlay of type dock, no extension | 5 | Full |
| Handwriting to text | A local recognizer | 5 | *(to prove)* |
| Meetings: capture, transcript, voices, summaries | PipeWire, whisper.cpp with Vulkan, `speakrs` for the voices with a 2 s step | 6 | Voices are analyzed on the CPU while recording, so the end does not wait *(to prove)*; transcript and live names depend on the device |
| Meetings: shared screens | ScreenCast portal | 6 | Asks for permission |
| Screen of a Mac from Ubuntu | VNC client over the SSH link | 7 | Full |
| Screen of Ubuntu from a Mac | Own VNC host on the portals, opened by the Mac's Screen Sharing | 7 | Asks once |
| App windows, both ways | Same host and a Linux viewer | 7 | *(to prove)* |
| Hiding our windows from captures | No standard way known | – | Stated limit |
| Install, update, uninstall | `.deb` and the Tauri updater | 2, 8 | Full |

**State on 2026-12-23:** every row was closed with the installed package on the test machine, except what follows.

| Capability | State |
| --- | --- |
| Handwriting to text | Not offered on Ubuntu. It is a part of macOS, and the drawing itself is kept |
| Hiding our windows from captures | Another program that captures is noticed, and the window and the icons hide. The launcher and the drawing bar show, and so does a still picture of the desktop |
| App windows of a Mac on Ubuntu | Opened with the Mac's encoder and viewer. A real Mac as the host was not tried: it needs its permissions |
| Speed on a graphics card, NVIDIA, a real lid, several screens, a pen, x86_64 in use | Not tried. They need a physical device |

## Stages

Each stage ends with: Mac and Linux suites green, the installed `.deb` exercised, limits and Help of that stage written, and a commit series pushed.

### 0. Machine and risk checks (no change to the repository)

1. Install Ubuntu 26.04 arm64 in UTM unattended: test account, automatic login, `sudo` without password, SSH by key from this Mac only, snapshot. Scripts beside the ones of Windows: `~/.lazy-worker-linuxvm/{ssh,sync,cargo,tests,shot}.sh`.
2. Run the checks that can change the design, outside the repository:
   - **Windows on Wayland.** Global shortcut, launcher focus, place, always on top and click-through. Compare a native Wayland window, XWayland and a GNOME extension.
   - **Screen host.** ScreenCast and RemoteDesktop portals, permission kept after a restart, frames to the Mac's existing viewer.
   - **Meeting audio.** One program captured apart from the microphone. Voices with `speakrs` against today's FluidAudio on the same recordings.
   - **Controlled device.** Our `sshd` drop-in on Ubuntu's socket-activated `ssh`, and the polkit prompt.
3. **Gate:** each result fixes its row of the table. A failed check changes the design of that row or makes it a stated limit; it does not stop the others.

### 1. Core ready for a third system

- `platform/linux/` for what is of Linux; what it shares with macOS moves to `platform/unix/`.
- Move the macOS code that is still in the domain behind its trait: `remote/access.rs`, `remote/screen.rs`, `remote/helper/shell.rs`, `remote/files.rs`, `apps/macos.rs`, `providers.rs`, `providers/launch.rs`. The adapters `ssh_server`, `screen`, `documents` and `install` of macOS are still stubs.
- Words and Help per system take any system, not a macOS and Windows pair.
- `check-linux` runs the tests and blocks. The list in `scripts/platform-leaks.allow` only shrinks.
- **Gate:** no change of behavior on macOS or Windows.

### 2. Base app

Window, tray, notices, login start, secrets, Awake, launcher. The first `.deb` is built and installed here, not at the end.

### 3. AI and the connecting side

Claude and Codex, providers, Pass-through. Pair with the Mac, Shared internet both ways, terminal and actions of the Mac.

### 4. Ubuntu as a controlled device

Remote access with an explained prompt, permissions per device, terminal, files, mailbox, applications, actions. The security rules are those of the Mac: SSH only, keys only, app servers on `127.0.0.1`. Revoking a device ends its links at once, checked for real.

### 5. Boards and drawing on the screen

### 6. Meetings

**First, the cost of recording:** transcript and voices together, live, without a GPU: processor used, memory, delay, and the wait at the end. The models and the live features are chosen from that result, before the rest is built.

Capture, models in a confined helper with no network, vault, voices, summaries, shared screens. Quality is measured with `npm run test:speech` against the Mac's numbers. A device that cannot keep up says so before recording.

### 7. Screen and app windows

One Linux host serves both, because GNOME no longer builds VNC by default and the Mac's Screen Sharing speaks only VNC. It is last because it costs the most and nothing depends on it.

### 8. Release candidate

Update from one `.deb` to the next, clean uninstall that keeps the data, x86_64 build from CI, whole parity table again on a fresh snapshot, README, guide and changelog.

## What Windows taught

| What happened | Rule here |
| --- | --- |
| Two sessions shared one checkout; a commit took the other's files and had to be rebuilt | Own worktree and branch from the first change |
| The old machine had an unknown password and no network | New machine, unattended, snapshot before each risky step |
| Access was asked for in several rounds | Everything is asked for once, below |
| An apparent `ssh` hang was the test harness | Official docs first; suspect the harness before the product |
| Closing a TCP connection from another thread did not wake its reader on Windows | Check sockets, processes and signals on the real system early |
| The mailbox was promised in the table while two paths were still Mac-only | The table is checked against the installed app at each stage |
| Limits, Help and pictures piled up at the end, with 99 pictures changed by noise | Close them per stage; keep only pictures that really differ |
| The conversation was summarized 14 times | Progress, decisions and results live in `docs/design/linux/build-log.md` |

## Running beside Windows

- **Stage 0 can start now.** It touches no file of the repository except this folder.
- **Stage 1 waits until `windows-v1` is in `main`.** That branch changes 356 files, among them the platform boundary, `remote`, words and Help, which stage 1 changes too.
- If Windows is held up for long, branch from a pushed commit of `windows-v1` and accept one merge.
- Both efforts pair with the same Lazy Worker Dev on the Mac. Only one rebuilds or restarts it at a time.

## Permissions

**Asked for once**

1. Download the official Ubuntu image and own the test machine: installs, licenses of tools, restarts, snapshots.
2. Create the worktree and branch `linux-v1`, push it, and open a draft pull request.
3. Pair the machine with Lazy Worker Dev on this Mac, both ways, with terminal, files, internet, screen and applications.
4. Refactor the core where it makes it cleaner, with macOS and Windows kept green.
5. Download the speech models that the tests need.

**Stays with the owner:** merging to `main`, publishing, any cost, passwords, permission prompts of macOS, and scope changes.

**What the machine cannot prove:** speed of transcription on a real GPU, closing a real lid, and x86_64 on real hardware. CI covers the x86_64 build and tests. The rest needs a physical Ubuntu device before the release, or is reported as not tested.

## What would prove this plan wrong

- No window approach gives a usable launcher on GNOME: the launcher moves inside the app and drawing on the screen becomes a limit.
- The portals ask for permission at every start: Ubuntu's screen cannot be used unattended, and stage 7 shrinks to viewing the Mac.
- Voices with `speakrs` are clearly worse than on the Mac over the same four meetings: Meetings ships without automatic voices, or waits.
