# Lazy Worker on Linux: build log

What was observed, newest stage last. The plan is in [plan.md](plan.md).

## Stage 0: machine and risk checks (2026-12-22)

Machine: Ubuntu 26.04 LTS arm64 in UTM (6 cores, 12 GB, virtual GPU), GNOME Shell 50.1 on Wayland. Source: `windows-v1` at d185e75, copied out of the repository. The checks are small programs outside the repository, not app code.

### The app as it is

- `cargo build` passes with 12 warnings. The app opens, shows its first screen and its tray icon.
- The tray icon is black on GNOME's dark bar and larger than its neighbors. It needs a light, smaller one.
- The test build fails on one missing name, `imp::symlink`. With that line added in the copy, 1364 tests pass, 80 fail and 13 are ignored. The failures are in `remote::server` (36), `providers` (16), `actions` (17) and 11 others. The stubs explain at least part of them: `local::peer` answers nobody and `UserSession` has no home and no shell. Each one still has to be checked in stage 1.

### Results that fix the design

| Check | Observed | Decision |
| --- | --- | --- |
| Global shortcut | The portal asks once, with our combination filled in. A new process and a new login get it with no question | GlobalShortcuts portal |
| Launcher | Opened by the shortcut over a focused app, it takes the keyboard on native Wayland and on XWayland. Only XWayland puts it where we ask | XWayland for the launcher |
| Drawing on the screen | An XWayland window of type dock covers the whole screen, stays above a full-screen app, and lets clicks through. Also right at scale 1.25. A utility window does not cover the bar and the dock of the desktop | XWayland, type dock. A GNOME extension is not needed, so it was not tried |
| Screen and control | The portals give frames, pointer and keyboard. "Remember" survives a new process and a new login. GNOME shows its own sharing mark while it runs | Own host on the portals |
| Mac viewer | macOS Screen Sharing opened a minimal VNC server on those frames through SSH: picture and keys arrived. It speaks RFB 3.3 to us and did not get past a server without a password; with VNC authentication it opened at once | VNC on `127.0.0.1`, with a new random password for each connection. The SSH link stays the real protection |
| Audio of one app | Two programs played different tones; the capture of one held no trace of the other | PipeWire stream capture by target |
| Awake | A process of the desktop session may block idle, sleep and the lid switch. A plain SSH login may not | logind inhibitors, held by the app |
| Secrets | With automatic login and no password there is no default keyring, and storing waits for a dialog that nobody sees | A time limit, then an explanation; never a hang |
| SSH rules | Our `sshd` rules pass `sshd -t` on OpenSSH 10.2, apply with a reload, keep key logins with a forced command and `ExposeAuthInfo`, and refuse a password login | Same rules as on the Mac |
| Administrator prompt | `pkexec` shows GNOME's prompt and names the command, `/usr/bin/id` in the check | `pkexec` with a polkit action of our own, so the prompt says what it is for |

### Voices with `speakrs` 0.8.1, CPU only

`speakrs` (Apache-2.0) runs in Rust the same pipeline that FluidAudio runs on the Mac. It replaces sherpa-onnx in the plan, which the project had already measured as clearly worse (`docs/design/meetings/build-log.md`).

What its authors publish (README of 0.8.1): on AMI with headsets, DER 17.0 % when the window moves every 1 s and 17.4 % every 2 s. They suggest 2 s for meetings. They publish no CPU time and nothing about longer steps.

What we saw on the four AMI meetings that the Mac was measured on, four people each (DER with no collar, overlap counted):

| Window moves every | ES2004a | IS1009a | TS3003a | EN2002a | All |
| --- | --- | --- | --- | --- | --- |
| 1 s | 18.7 % | 19.7 % | 17.6 % | 22.0 % | 20.2 % |
| 2 s | 18.7 % | 20.7 % | not run | not run | – |
| 3 s | 18.9 % | 19.9 % | 20.8 %, heard 2 of 4 people | 22.8 % | 21.3 % |
| 5 s | 20.3 % | 27.2 %, heard 3 of 4 people | not run | not run | – |

- **Decision: 2 s**, the step that the authors document for meetings. 3 s looked free on the first two meetings and lost two people on the third. The command line has no step for the CPU; the library does (`SegmentationModel::new`).
- The Mac's recorded DER over these four is 24.9 %. Its scorer is not in the repository, so the two numbers are close evidence, not a proof that Linux is better.
- Times are only a rough guide: from 2 to 13 times real time over whole meetings, at every step. The Mac that hosts the machine was busy with other work (load 49 on 12 cores when it was looked at), so they are not a clean measure. In one-minute clips, 3 s was about 3 times faster than 1 s.
- **Waiting minutes for the voices after a meeting is too long** (owner, 2026-12-22). Stage 6 does the work while the meeting is recorded: each window is analyzed once, as its audio arrives, and the end only groups the voices. It relies on `speakrs` giving access to those two steps apart, which is not checked yet; if it does not, we change that upstream or in a fork.
- **Alternative from the docs:** NVIDIA's streaming Sortformer v2, which `parakeet-rs` runs in Rust. A [published ONNX export](https://huggingface.co/DimQ1/sortformer-4spk-v2-onnx-int4-cpu) reports 23 to 29 times real time on a CPU with 12 threads. Its limit is four people, so it cannot be the only way.
- **Discarded:** the cluster-size fix that lets a pyannote 3.1 pipeline use a 3 s step ([arXiv 2606.08505](https://arxiv.org/html/2606.08505)). It changes a setting of AHC clustering; `speakrs` groups with VBx and has no such setting.
- No more measurements of voices before stage 6.

### Not proven

- Meetings with a GPU, closing a real lid, and x86_64 hardware: this machine cannot show them.
- Two screens, and scales other than 1 and 1.25.
- Speed of the screen host: the check sent raw frames of 1280×800.
- App windows on their own, in either direction.

### Traps of the machine

- With MTU 1500, TLS to some servers (rust-lang.org, crates.io, GitHub downloads) timed out from the machine and not from the Mac: the post-quantum hello takes two packets. MTU 1380 fixes it.
- Waking the portal over SSH before the desktop is ready leaves it stuck. The app starts inside the session, so this is only a trap for tests.

## Stage 1: the core (2026-12-23)

| Suite | Before | After |
| --- | --- | --- |
| `cargo test` in Ubuntu 26.04 (arm64) | about 80 failed | 1454 passed, 0 failed, 14 ignored |
| `cargo test` on the Mac | | 1529 passed, 0 failed, 25 ignored |

- **New seams.** `SshServer`, `ScreenSharing` and `Applications` now do on the Mac what `remote/access.rs`, `remote/screen.rs` and `apps/macos.rs` did. What a system shares with another one has one place: `unix/` for the Mac and Linux (sshd settings, terminals, echo canceller), `zip` and `launch_watch` for Windows and Linux.
- **Who logged in.** Ubuntu hides the program of a root process, so the walk up to sshd proves nothing. The login manager does: the control group `session-N.scope` right under the slice of the user, which only root makes, and logind says that sshd opened it.
- **Which application is open.** No Linux desktop tells a program. Control groups are no answer: ChatGPT calls its own `org.chromium.Chromium`, and what the message bus starts has none. The adapter goes by the program of the process, then by what GIO notes in its environment (`GIO_LAUNCHED_DESKTOP_FILE_PID`).
- **Quitting an application** is `SIGTERM`. Claude and ChatGPT end in a second. Claude did not while GNOME waited for a password for a new keyring.
- **Shared folders.** The places that no device may write to now include the Linux ones (`.config/systemd`, `.local/share/applications`, `.local/bin`, `bin`…). The list is one for every system, so `.local/bin` and `bin` are closed on the Mac too.

### Traps of the machine

- With automatic login there is no keyring, so the first application that asks for it gets a prompt. The machine has one with an empty password now.
- GTK belongs to the main thread, and tao gives the main context back between turns: `MainContext::invoke` can run on the caller. `main_thread::run` queues instead.

## Stages 2 to 4: the base app, and a pair with the Mac (2026-12-23)

- **Keys.** Outside macOS a shortcut is held by the letter that the keyboard writes, not by its place. The suggestions are the ones that Ubuntu's GNOME leaves free, and a test asks the desktop itself. GNOME asks once before it gives a shortcut, so shortcuts start off and the setting says why.
- **The launcher takes the focus** only when its window is presented with the time of the X server; with any other time GNOME shows "is ready" and keeps the focus where it was.
- **Appear active** is a pointer move of nothing through the RemoteDesktop portal. GNOME asks once, and the idle time of the desktop goes back to zero each 45 s.
- **One administrator prompt.** `pkexec` starts this same program for one fixed task, which the package names in a polkit policy. The task takes no data. A task that is not known ends the program: a first version opened the whole app as root.
- **The server.** Ubuntu has no `openssh-server`. The first time, our settings are in place before the package is installed, so it never takes a password (11 s in the machine). `sshd -t` needs `/run/sshd`, which only the running service makes, so the task makes it.
- **The Mac controls Ubuntu**, with the real service and `ssh` of the Mac: pairing by code, state, Keep awake on and off, applications (list, icon, open, quit), files (folder, upload, read, rename, delete; a link out of the folder is refused) and a message, which arrives as a notice of GNOME.

## Stage 6: capture and transcription (2026-12-23)

- **Speech.** Parakeet TDT 0.6B v3 (int8, sherpa-onnx) is the default on Linux: it keeps up on the processor alone. Whisper large-v3-turbo stays as a choice for a graphics card (Vulkan). In the machine, a call of 105 s through the confined helper: 7.0 % of words wrong live, 5.0 % in the final text, 9.6 s of work after the end.
- **Confinement.** The helpers of the models confine themselves before they read anything: Landlock for files, seccomp for sockets, programs and the memory of others. The app refuses a helper that is not held.
- **Capture** makes its own PipeWire links, by program, so our own sound never enters and muting the speakers changes nothing.
- **The gap at the start** of a recording in the machine is real and is not ours: a second recorder of the system loses the same half second. The sound server has no real-time priority there and the model loads at that moment. To look at again on a physical device.
- **The floating window** is a window of X11 that stays above, on every desktop, and takes the keyboard only for the notes. GNOME draws no shadow for it, so its menu draws an edge.
- **Private pages.** Tauri registers the address of the app's pages once for each profile, and an incognito page takes it away: the second window never loaded. On Linux all private pages share one profile in the runtime folder of the person, which is memory.
- **Opening Meetings** asks through polkit (`com.rendis.lazyworker.open-meetings`), with our words. The machine has a rule for tests (`/etc/polkit-1/rules.d/49-lazy-worker-test.rules`) that answers yes; the package has none.

## Stage 6: voices, summaries and the vault

- **Voices.** `src/platform/linux/speakers/helper` runs speakrs 0.8.1 (Apache-2.0) confined, with the frames of the Mac helper. A window of 10 s depends on nothing else, so a thread measures each one once, as its audio arrives, and a refresh only groups them. `stretches.patch` adds to the crate the two calls that this needs (`first`, `join`); the build downloads the crate, checks its hash and patches it.
- **Same result.** The 17.5 minutes of ES2004a in pieces give the 262 turns and the 18.7 % of the whole file. Grouping them takes about 0.6 s. Before, the end of the meeting would have waited 4.6 minutes.
- **Cost while recording:** about 60 % of one core of this machine, 455 MB. The helper asks for a lower priority than the call.
- **The voice of a stretch** is measured with the 10 s around it and a mask, as the meeting is. Followed by silence it sounded like nobody (median likeness 0.16, now 0.78; 101 of 116 stretches get their own speaker).
- **Models per system.** `SPEAKER_ENGINE` chooses the files, so Ubuntu no longer downloads those of Core ML.
- **Seen in the app:** names while recording, the summary with its tasks and sources (with a stand-in service), copy, export with the picker of the desktop, search by meaning ("wild animals that fly" finds the vampire bat), and the 24 words after the key was deleted from the keyring.
- **Lists with no words.** GNOME 50 tells the programs of XWayland to smooth text with the colors of the pixels, though the desktop uses greys. The virtual graphics of this machine cannot draw that, and every list opened empty. The app now asks for greys.
- **A list of models that never came.** In a debug build, a request that waits for a service ended the thread it shared. Those requests now run apart, on every system.

## Stage 7: the screen (2026-12-23)

Ubuntu shares its screen and opens the one of another device. GNOME's own VNC is off in the packages, so the host is ours, on a session of the RemoteDesktop portal; it listens on no port. The viewer on Ubuntu is Remmina, which Ubuntu brings.

| Tried | Result |
| --- | --- |
| Turn on, with and without "Allow Remote Interaction" | Without it, the app says what is missing and stays off. With it, the desktop does not ask again |
| Ubuntu → Ubuntu with Remmina | Picture, pointer, wheel, keys and clipboard both ways, with no password asked |
| Ubuntu from Screen Sharing of macOS | It opens and stays on the changes only. Its keys were not tried: nobody was at the Mac |
| A letter that no key of the keyboard makes (ñ, á, €) | The desktop drops it, so it goes by its code. The desktop needs about 50 ms after each one |
| Lock | The desktop ends the session, and a new try says that the device is locked |
| Cost, debug build, 1280×800 | Still screen: about 0.4 KB/s and 2 % of a core. A page that moves everywhere: about 0.5 MB/s to the Mac |

- Screen Sharing of macOS asks for pixels of depth 32 and still expects three bytes in ZRLE, against the standard. With four, it starts again every 0.6 s.
- A session of the portal ends with the bus connection that opened it.
- Remmina reads an encrypted password of an address wrong when it has `=`, so it gets a private connection file.

### The window of a call

The desktop gives a program the picture of a window that the person chose, and neither its title nor its program. So Tesseract, a package of Ubuntu, reads the address of the browser and the name on the marked tile, on this device.

| Tried, with a page like Meet in Firefox | Result |
| --- | --- |
| Record, choose the window | The page is recognized, each new slide is kept once, and the voice gets "Laura Méndez" as a suggestion |
| Pause and go on | It does not ask again |
| Another tab, and back | No pictures of the other tab; it goes on by itself |
| Cancel the question, or close the window | A notice, and **Choose the window** in the live view, which asks again |

- The address of Firefox is a pale grey that Tesseract reads wrong. Each letter now counts by how much it differs from what is around it, and two wrong letters in the host are forgiven. A reading takes about 0.15 s, and only when the top of the window changed.
- The picture of a window comes as large as the screen, with black around it: the part that counts comes apart (`SPA_META_VideoCrop`).
- PipeWire says nothing when a chosen window closes. The portal does.
- Every start of a recording loses about half a second in this machine, and the app says so. Its virtual sound card trips at each start with any recorder (164 errors in 4 s with `pw-record`), so this waits for a real device.

### Hiding from a capture

PipeWire tells every program of the person which stream reaches which program, so a capture by another one is known at once, needs no permission, and is told apart from ours (macOS can do neither). With the recorder of GNOME, the window, the icon in the top bar and the one in the dock went away, and came back when it ended. A browser that shares the screen uses the same portal and was not tried apart. The desktop has no way to leave a window out of a capture, so what the person opens on purpose shows in it, and the words of Ubuntu say so.

### An app in a window of another device

Tried in the machine between two accounts that were paired for real, and with the Mac's own encoder, decoder and viewer.

| Tried | Result |
| --- | --- |
| Open, click, type, shortcuts, wheel, file dialogs, drag of the window, two apps at once | They work, and what is typed reaches only the app of that window |
| Someone uses Ubuntu meanwhile | Both windows pause and offer **Resume** |
| The app closes its last window, the host or the viewer is killed, one minute without use | The other end closes, the app's windows go back, and nothing is left behind |
| Ubuntu shown by the Mac | Its viewer opened, and its decoder read all 101 pictures of the run |
| The Mac shown by Ubuntu | Pictures of the Mac's encoder show with the right colors, and Ctrl C arrives as Command C. The Mac's own capture was not tried: it needs its permissions |
| Shortcuts of a Mac in the Text Editor and the terminal | Copy, paste, select all, by word, to the start and end, and Ctrl C to stop |

- The portal refuses points on a virtual screen, because it checks them against a size that it does not know yet. libei does not.
- The clock of the last input of GNOME also starts again when a screen comes or goes, and about a second after an app opens. A person never does one thing alone, so one lone input does not pause a window.
- A second portal identity on the same bus connection is refused, and GTK registers one by itself.
- In this machine the dock draws nothing when it has more icons than fit, with or without our windows.

## Stage 5: Boards (2026-12-23)

Boards, drawing over the screen, the capture and the export with the desktop's file window work on GNOME with Wayland, with no extension.

- A keyring that is closed is not a lost key: the app asks to open it and leaves the encrypted boards alone.
- The page cannot move its own window on Wayland, so the desktop moves the bar from the press.
- WebKit draws no words in the lists of a transparent window, so the lists of the text panel are ours.
- Handwriting to text uses the same Tesseract as the Mac, which the package brings. An earlier note here said that it needs a part of macOS: it does not.

## Stage 8: updates, both packages and speed (2026-12-23)

Tried with three packages signed with a throwaway key and a server of updates inside the machine.

| Tried | Result |
| --- | --- |
| Update from the notice | The bar moves, no password is asked, and the app comes back in the new version with What's new |
| Leave it alone with an update waiting | It updated itself after six minutes and came back |
| Go back to an older stable version | Ubuntu asks for the password; closing the question changes nothing |
| A changed package, one with no signature, the same version again | Refused by the side that runs as root |
| Ask for the update from an SSH session | Refused by the desktop's permissions |
| Uninstall | Every file of the package goes, the data of the person stays, and the SSH server stays as it was |

- The updater of Tauri asks for a password each time, and after a refusal it asks again in a window of its own and then with `sudo`. So the installed program puts the package in place itself (`platform/linux/install.rs`).
- An app started as a service of systemd does not come back after its restart, because the service ends with its first process. The desktop opens apps in a scope, where it does. That was the harness, not the app.
- **Idle with its window open:** 43 % of a processor core before, 9 % after, in a debug build. Two spinners in closed windows kept the page drawing. It helps the Mac too.
- **Start:** half of it went to finding fonts. WebKit of Linux does not know `system-ui` and looks up every family of the list again for each size and weight, about 0.4 s for each family. With the font of Ubuntu first, the window shows in 1.7 s where it took 3.3 s (debug build).

## A clean machine, as a person installs it (2026-12-23)

Made with `scripts/linux-vm/vm.sh create`, with the release package put in from App Center.

- **The window opened behind the one in use.** GNOME brings a window forward only when the request says when the person asked, and the one of Tauri does not. Every window now shows through `panel_window::show_with_focus`.
- **App Center installs the package but does not list it.** Its Manage page shows only what the catalog of Ubuntu has, so the way to uninstall is `sudo apt remove lazy-worker`. An app that is open keeps running until it quits.
- The App Center of the first image of 26.04 never finishes loading Manage. The next version of that snap does, and Ubuntu updates it by itself.
- A double click on a `.deb` opens File Roller, before and after that update: the way in is **Open With…**.
- Settings showed the mark of a missing permission with no list of permissions to go to. On Ubuntu the tool asks for it in place.
- Handwriting to text read a word written with the mouse.

## The Meetings round of 23 December on Ubuntu (2026-12-23)

Tried in the machine with a stand-in for Meet in Firefox, in English and Spanish, light and dark.

- **Which call is which.** PipeWire has streams and no calls, and a program opens new ones when its microphone changes, so their numbers would cut a call in two: `call_ids` stays empty on Linux. The room in the address of the chosen window tells a call from the next one, and a pause in the sound asks "Is this another meeting?". Teams and Zoom have only the pause.
- **A dark browser was not read.** At twice their size, the letters of its address came in pieces, and the app said that it did not find the call. At three times they are read in both themes, for 0.28 s instead of 0.19 s, and only when the bars change.
- **The card** needs its own permission file to name Linux, or it cannot answer. It draws its own background, as the menu does.
- **The panel starts solid.** With no blurred material behind it, the 40 % of glass of the Mac leaves its words over whatever is below. The slider still goes down to 20 %.
- **Holding still is not letting go.** The compositor moves the window, but the X server still knows that the button is down, so the panel settles into a corner or a size only at the release.
- **The panel did not hear what became of the shared screen** after it opened, on the Mac too: it kept saying that it did not find the window.
- **The panel, its menu and the card said the words of a Mac**, in its letters: their pages never read which system they are on. The interface test now opens each one as Ubuntu.
- **The detection of calls went off by itself once** ("could not listen to the audio of this device"), and did not come back in 11 starts nor with 700 short sounds. Not reproduced, so the cause is a guess: the adapter ended its session on any error that the server gave to the connection, and the server also gives there the answers about things that are gone. Now only a broken connection (`EPIPE`) ends it, as in `pw-dump` and `pw-cat`, and any other error is written to the journal.
- Each recording asks for its window, also when only the room changed in the same one.
