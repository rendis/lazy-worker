# Meetings: build log

One section per stage of [build-plan.md](build-plan.md). Each section lists what was built, the interfaces that later stages extend, the sources followed, how it was checked, and what is open.

## S0. The section and its skeleton

Branch `claude/meetings-poc`. Commits: `feat: add the Meetings backend skeleton`, `feat: add the Meetings section skeleton`.

### Built

Rust (`src-tauri/src/`):
- `platform/meetings.rs`: trait `MeetingSupport { fn support(&self) -> Support }`, with `Support::{Supported, Unsupported(Reason)}` and `Reason::{Processor, SystemVersion, System}` (serialized `processor`, `systemVersion`, `system`). Adapters: `platform/macos/meetings.rs` (Apple silicon from `cfg!(target_arch = "aarch64")`, version from `sysctl kern.osproductversion`, 14.2 or later), `platform/unsupported/mod.rs` (`Reason::System`), `platform/fake/meetings.rs` (`MeetingSupport(Support)`, supported by default). Field `System::meeting_support`, flag `Capabilities::meetings`.
- `meetings/mod.rs`: `Meetings` (the tool: `new(support)`, `status()`, `set_active(bool)` = detection on or off, `state()`), `Status` (the shape of every tool's status), `State` (`supported`, `reason`, `detecting`, `recording`, `models`), `Recording`, `run(request, controller)` which answers every `Meetings*` request, and the codes `NOT_YET` (`meetingsNotYet`), `UNSUPPORTED` (`meetingsUnsupported`), `NOT_FOUND` (`meetingNotFound`).
- `meetings/settings.rs`: `Settings` with every row of storytelling section 9 and its default (`OnStart`, `FloatingMode`, `LiveSummary`, `SummaryLanguage`, `Engine`, `Output`, `Relock`, `Retention`, plus the booleans), `Settings::validate`, `Engine::validate`. Saved in `Preferences.meetings` (`preferences.json`, 0600). Serialized camelCase, strict (`deny_unknown_fields`).
- `meetings/model.rs`: wire shapes for the library (`Item`, `Folder`, `Library`, `Filter`, `Change`), `valid_id`, `ModelKind`, `ModelState`/`Models` and the pinned sizes (`TRANSCRIPTION_BYTES`, `LOCAL_BYTES`).
- `capabilities.rs`: `Capability::Meetings` (last, so no bit moved) and `Module::Meetings`. No default level grants it: Custom must list it, `Level::pairing_default` and the legacy migration do not, and Full control grants it because it grants every capability.
- `main.rs` and `tray.rs`: `ToolId::Meetings`, `Statuses.meetings`, `Tools.meetings`, Quick start, resume after an update, last used, stop on exit, and a tray item (Detect Meetings / Stop Detecting Meetings, English and Spanish). `preferences.rs`: `QuickStart.meetings`, `LastUsed.meetings`, `Preferences.meetings`.
- `dispatch.rs`: the requests below. `SetPinnedTools` now allows four tools.

Webview:
- `src/modules.ts`: tool `meetings` (icon `calendar-days`, no `section`, so Tools files it under Other). The header has the Record button (`[data-meetings-record]`, `recordButton`) before the power button.
- `index.html`: `data-module-view="meetings"` with `#meetings-body`, and the window `#meetings-engine-window`.
- `src/meetings.ts` and `src/meetings.css`: `mountMeetings(host)` builds the two tabs (Reuniones, Ajustes), the empty library placeholder, the settings card with the four tabs (General, Inteligencia, Conexión, Privacidad), the not-supported state, and the engine window. It returns `render(settings, available, supports)`, `retranslate()`, `refresh()`.
- `src/desktop.ts`: types `MeetingsSettings`, `MeetingEngine`, `MeetingsState`, `MeetingVoice`; calls `saveMeetingsSettings`, `getMeetingsState`, `startMeetingRecording`, `downloadMeetingModel`, `testMeetingEngine`, `createMeetingRecoveryPhrase`, `listMeetingVoices`; preview data (`?meetings=processor`, `?meetings=system-version`, `?meetings=models-ready`).
- `src/remote.ts`, `src/device-capabilities.ts`: the Local-only requests, `meetings` capability, its words.
- `src/messages.ts`: every string in English and Spanish (`meetings*`, `capMeetings`, `remoteLogEvent*Meeting*`).

### Interfaces for the next stages

Requests (`dispatch::Request`, camelCase command names). Access, `is_read`, `runs_on_viewer` are declared in `dispatch.rs` for each; `run` in `meetings/mod.rs` answers them.

| Request | Access | Answer now | Stage |
| --- | --- | --- | --- |
| `getMeetingsState` | Local-only, read | `State` | all |
| `saveMeetingsSettings { settings }` | Local-only | saves | S0 |
| `setMeetingEngine { engine }` | Local-only | saves `settings.engine` (the S0 webview saves the engine inside the settings; S5's picker should use this one and add sign-in checks) | S5 |
| `testMeetingEngine`, `downloadMeetingModel { model }` | Local-only | `meetingsNotYet` | S5, S3 |
| `startMeetingRecording` | Local-only | `meetingsUnsupported` or `meetingsNotYet` | S2 |
| `stopMeetingRecording`, `pauseMeetingRecording { paused }`, `markMeetingMoment`, `answerMeetingPrompt { record }` | Local-only | `meetingsNotYet` | S2, S4 |
| `unlockMeetings`, `lockMeetings`, `createMeetingRecoveryPhrase` | Local-only | `meetingsNotYet` | S1 |
| `listMeetings { filter }`, `searchMeetings { query, filter }`, `getMeeting { id }` | `Capability::Meetings`, not `is_read` (each remote read is logged), callable through `RemoteCall` | empty library, empty list, `meetingNotFound` | S6 |
| `updateMeeting { id, change }`, `deleteMeeting { id }`, `keepOnlyMeetingSummary { id }` | Local-only | `meetingsNotYet` | S6 |
| `listMeetingVoices`, `renameMeetingVoice`, `deleteMeetingVoice`, `nameMeetingSpeaker` | Local-only | `[]`, `meetingsNotYet` | S7 |
| `setToolActive`/`setQuickStart` with `meetings` | Local-only (turning detection on or arming it); `setQuickStart` with `include: false` needs Tools | works | S2 |

Detection is the power of the tool: `Meetings::set_active`. S2 starts and stops the watcher there, and `Status.error` reports a failure. The pieces of recording state go in `State.recording`.

To add a request: a variant in `Request`, its arm in `access`, `is_read`, `runs_on_viewer`, the group arm in `dispatch::run` (so it reaches `meetings::run`), its arm in `meetings::run`, its name in `src/remote.ts` (`localOnly` or `needs`), and its test in `dispatch.rs` (`a_device_reads_meetings_with_their_capability_and_everything_else_stays_local`).

Settings: to add a row, add the field with its default to `meetings::Settings` and to `defaults.meetings` in `src/desktop.ts`, its type in `MeetingsSettings`, its row in `src/meetings.ts` (`row`, `choice`, `toggle`, `select`, `action`), and its strings.

Platform: S2 and later put each system concern in its own trait next to `MeetingSupport`, with the same four files.

### Sources followed

- The app's own patterns: `tabset` (`src/tabs.ts`), `.segments`, `.switch`, `.setting-row`, `mountWindow`, `labels`, `setHidden`, `card`-less tool registration in `src/modules.ts`, and the new-tool checklist in `CONTRIBUTING.md`.
- Mockups 04, 09, 10, 11 for the settings rows (the engine picker of mockups 12 to 15 is S5's).
- No library was added.

### Verified by

- `cargo test --manifest-path src-tauri/Cargo.toml`: 754 passed, 0 failed (new: settings defaults and strict reading, support by version, detection state, access of every request, a remote origin reading default settings; two older tests now expect `Meetings` among the capabilities that Full control has and Custom lacks).
- `npm run build` (includes `tsc --noEmit`): green.
- `npm run check:platform`: exit 0, no count raised (new system code is only under `src-tauri/src/platform/`).
- Browser preview (Chromium, `npm run dev`, 1280x800): Meetings opens from the sidebar and from Tools; the four settings tabs match mockups 04, 09, 10 and 11; a choice changed the preview preferences (Output "Another device" showed its rows); the engine window opens and picks "This device"; Output "Another device" opens the device list and the permission warning; the not-supported state shows with `?meetings=processor`; the power button turns the dot and the timer on; Record answers with the "not ready yet" notice; Spanish checked on the unsupported state and the library tab. No console errors.

### Not verified

- Native app on a device: the macOS adapter is only unit-tested for its version logic; `sysctlbyname` on a real Apple silicon device with macOS 14.2 or later, and the "not supported" text on an Intel Mac or on macOS 13 or older, are device checks.
- Layout in WebKit (Playwright `webkit`) and on macOS 12, which AGENTS.md asks for before a build. Spanish was only looked at on two screens.
- Windows and Linux `cargo check` (the Linux target is not installed here). New Rust files use no `cfg`.
- A window that controls another device (`?remote=`): only the code path (settings tab hidden, recording and settings refused) was written; it was not exercised.

### Open items

- TODO(S8): the help popover has text only. The clip and poster come from the clay workshop (`npm run export -- meetings`); then add them to the `meetings` entry in `src/modules.ts`.
- TODO(S5): the engine window is a placeholder. Only "This device" can be chosen, and the other rows show "Coming soon".
- TODO(S7): "Voces conocidas / Administrar" is disabled. The count is `listMeetingVoices`.
- The tool has no `section`, so Tools files its card under "Other". If the owner wants a category (for example with Proxy under AI), give it a `section` in `src/modules.ts`.
- The top tabs use the shared `tabset` (a segmented bar), not the underlined tabs of the mockups. The mockups' underlined bar belongs to sections, which would need a second tool.
- The preview's Meetings power survives only until reload, as for every tool.

### Decisions made for the owner

- `ToolId::Meetings` is a real tool (status dot, Quick start, power = detection), so Tools, the tray, resume after an update, and `SetToolActive` cover it like the others. Turning detection on from another device is refused (Local-only), because detection can start a recording.
- Full control grants `Capability::Meetings` (every capability is in Full control, by the existing rule); Custom, Paired only and the pairing default do not.
- A remote read of a meeting is not marked `is_read`, so the device log keeps a line for each one.
- Default engine is "This device" (local), as the proposal says; defaults for Touch ID and "hide when the screen is recorded" are on, as in the mockups; the running summary defaults to every 10 minutes.

## S1. The vault

Commit: `feat: add the Meetings vault`.

### Built

Rust (`src-tauri/src/`):
- `meetings/vault/container.rs`: the own container of p3 (backend B). One file `meetings/vault.lwv` under the config folder (0600, the folder 0700 through `preferences::prepare`). Records of 4 KiB multiples, XChaCha20-Poly1305, one random key per meeting wrapped by the vault key, each header bound to its offset and sealed with the sub kind inside it. Changes from p3: ids are random u64 (shown as 16 hex digits), the tombstone is gone (a destroyed key record is the mark), the header has a recovery wrap, and a complete record in the middle that fails to authenticate stops the open as `vaultCorrupt` and cuts nothing (p3 cut everything after it; only a last record that reaches the end of the file counts as torn).
- `meetings/vault/crypto.rs`: `SecretKey` (heap, `mlock`ed, wiped and unlocked on drop), seal/open, padding, HKDF for the recovery key. Argon2 is gone: the vault key is random.
- `meetings/vault/records.rs`: the record API types. `Meta` (a library line), `Segment` (stable `id`, a later record with the same id replaces it), summary (any JSON, S5 defines its shape), notes, `PictureInfo` plus bytes, `Voiceprint`, folders. The last record of a kind wins, so the file only appends.
- `meetings/vault/mod.rs`: `Vault`, the lock and the API: `state`, `unlock(verify)`, `lock`, `tick(require, relock)`, `recording()` (a guard that keeps the vault open), `create_recovery_phrase`, `recover`, `create_meeting`, `put_meta`, `append_segment`, `put_summary`, `put_notes`, `put_picture`/`picture`, `put_voiceprint`/`voiceprints` (per meeting, or the known voices with `None`), `put_folders`, `list(filter)`, `read(id)`, `update(id, change)`, `delete(id)`, `keep_only_summary(id)`. `harden()` turns core dumps off (called first in `main`).
- Delete: the key record body is overwritten and synced (the meeting is unreadable from there), then `rotate` writes a new file with a new random vault key and without the meeting. Keep only the summary does the same and also gives that meeting a new meeting key that seals only the properties, summary and notes; the old key is not in the new file. The new vault key goes to the Keychain as `vault-key-next` before the rename and is promoted after it; `unlock` finishes a step that a crash cut.
- Recovery phrase: 24 words (BIP-39, 256 bits). The header holds the vault key sealed with HKDF of the phrase's entropy. The Keychain also holds that wrap key (`recovery-key`), so every rotation can wrap the new vault key again. The words are never stored. `recover` opens a vault whose Keychain item is gone.
- Platform: `UserVerification` (`platform/verification.rs`; macOS: LocalAuthentication, `LAPolicyDeviceOwnerAuthentication`), `SessionActivity` (screen locked, idle seconds; macOS: Core Graphics session dictionary and event source), the macOS `SecretStore` adapter (login Keychain, not synchronizable; it was a stub), and the plain functions of `platform/unix/secure.rs` (private file, positional read and write, `F_FULLFSYNC`, `mlock`, core dump limit). Fakes for the two traits; `unsupported/` answers. Fields `System::verification` and `System::session_activity`.
- `main.rs`: the vault is built from `system` and kept in `Meetings` (`Meetings::vault()` returns an `Arc`, which callers use with no app lock held). The one-second loop calls `vault.tick` after it releases the lock.
- Requests (`dispatch.rs`, `meetings::run`): `unlockMeetings`, `lockMeetings`, `createMeetingRecoveryPhrase` (returns the words), new Local-only `recoverMeetings { phrase }`, and now real: `listMeetings`, `getMeeting`, `updateMeeting`, `deleteMeeting`, `keepOnlyMeetingSummary`. `State.vault` = `{ exists, locked, recovery }`. A locked vault answers `meetingsLocked`, also to a device that reads. With Touch ID off in Settings, library requests open the vault by themselves.

Webview: `desktop.ts` (`MeetingsState.vault`, `createMeetingRecoveryPhrase(): Promise<string>`, `unlockMeetings`, `lockMeetings`, `recoverMeetings`), the Privacidad recovery row now opens a window with the 24 words (shown once, cleared on close; the row says when a phrase exists), the words of every new error code in English and Spanish.

### Rules the vault keeps

- Lock: on screen lock with either choice; after 600 s of system idle with "After 10 min idle"; never during a recording (`Vault::recording()`), the next tick locks after it; no auto lock when Touch ID is off.
- Appends are one `pwrite` plus `F_FULLFSYNC` each (about 4 ms): a kill loses only the record in flight.
- Not a library: no ids, titles or text in any error, and no file but `vault.lwv` (and the `.compact` file while a rewrite runs, which holds ciphertext).

### Sources followed

- `poc/meetings/p3-vault` (container, crypto, hardening), `RESULTS.md` findings 1, 2 and 5.
- `chacha20poly1305` 0.11 and `hkdf` 0.12 (RustCrypto); `bip39` 2.2 for the phrase (`Mnemonic::from_entropy`, `parse`, `to_entropy`).
- Apple LocalAuthentication `evaluatePolicy:localizedReason:reply:` with `LAPolicyDeviceOwnerAuthentication` (2); Core Graphics `CGSessionCopyCurrentDictionary` (`CGSSessionScreenIsLocked`) and `CGEventSourceSecondsSinceLastEventType`; the existing `providers/keys.rs` Keychain pattern.

### Verified by

- `cargo test --manifest-path src-tauri/Cargo.toml`: 777 passed, 0 failed, 6 ignored (the ignored ones are by hand; `kill_child` is the child that the kill test starts). New: 24 vault tests (kill during a meeting loses at most the record in flight, over a real `SIGKILL` of a child process; a marker leak check over the vault folder and the files the system's temporary folder gained, with a positive control; a deleted meeting is unreadable, its ciphertext is gone from the file, and the old vault key opens nothing; crash in the middle of a delete and of a rotation are finished at unlock; keep only the summary; recovery phrase before and after a rotation; lock, idle, screen lock and recording; torn tail versus damage; padding; core dumps off; keys locked) and a private-file test in `platform/unix/secure.rs`.
- `npm run build` green. `npm run check:platform` exit 0 (no count raised; the vault uses only `platform::` functions).
- Browser preview (Chromium): Privacidad, Create phrase opens the window with 24 words and the row changes to "Create a new phrase".

### Not verified

- The macOS adapters at runtime: Touch ID prompt, the Keychain `SecretStore` (compiles; same calls as `providers/keys.rs`), screen lock and idle on a real session. Nothing here prompts the Keychain or Touch ID by itself, so run the app and open Meetings.
- Power loss (`F_FULLFSYNC` cost is the p3 measurement, no cable pulled). Snapshots and Time Machine can keep the old key block (p3 finding 2).
- Memory: only the keys are locked. Decrypted records and the index of titles are wiped on lock by dropping them, but may be swapped.
- Linux and Windows `cargo check`; WebKit and Monterey for the phrase window.

### Open items

- TODO(S6): the unlock screen of the library. It calls `unlockMeetings` when `state.vault.locked`, and offers `recoverMeetings` (the words) when it answers `vaultKeyMissing`. S6 also adds the desktop.ts calls `listMeetings`, `getMeeting`, `updateMeeting`, `deleteMeeting`, `keepOnlyMeetingSummary` and the search (`searchMeetings` still answers an empty list).
- TODO(S2, S3): a recording holds `vault.recording()` and writes through `create_meeting` and `append_segment`. A recording that starts while the vault is locked must unlock it first (`unlockMeetings`).
- The vault grows by 4 KiB per record until a delete or keep-only rewrites it. A size limit or an idle rewrite is not built.
- The recovery phrase can be replaced but not removed.

## S2. Capture

Commits: `feat: capture meeting audio` (helper, platform trait and adapters, pipeline), `feat: detect meetings and record them` (detection, recorder, prompt, menu bar, webview).

### Built

Helper (`src-tauri/native/capture/main.swift`, `Info.plist`): its own binary `meeting-capture-helper`, built in `build.rs` with a macOS 14.2 target (the app and the activity helper keep 12.0), bundled as a sidecar (`tauri.macos.conf.json`). It watches Core Audio processes every second (pid, bundle id, input, output) and the route (headphones, lid closed, built-in microphone), and on `capture` starts:
- the process tap of the meeting program (`CATapDescription` of all its processes, so a browser's helpers too), or of every program but ours for a call nothing detected; a private aggregate device with the default output as main sub-device and the tap with drift compensation (Apple's sample); rebuilt on a change of the default output device, on a change of the set of processes, and by a watchdog when no audio came for a second (`rebuilt` event);
- the microphone through `AVAudioEngine` on the default input set explicitly, restarted on `AVAudioEngineConfigurationChange` and on a change of the default input, with a retry every 2 s when it cannot start.
Both give 16 kHz mono floats with the host time (nanoseconds) of their first sample. Frames over stdin and stdout (`[kind u8][length u32 le][payload]`, at most 1 MiB; commands `capture`, `stop`, `quit`; audio and events as described at the top of the file). A reader that falls behind loses audio (4 MiB queue), never memory. Closing stdin ends it.

Rust:
- `platform/meeting_audio.rs`: trait `MeetingAudio::open()` giving an `AudioSession` (`send(Command)`, `receive(wait) -> Option<Message>`), with `Channel`, `AudioProcess`, `Route`, `Source`, `Event`, `Message`. `platform/macos/meeting_audio.rs` starts the helper through `spawn::command` and parses frames (`read_message`, tested); `unsupported/` answers `UNSUPPORTED`; `fake/meeting_audio.rs` replays scripted messages or two recordings (`replay`), with `wav` and `wav_samples` so a test builds its WAV in memory. `System::meeting_audio`.
- `meetings/detect.rs`: the known programs (Zoom, Teams, Webex, Slack, Discord, FaceTime, Skype; Chrome, Safari, Firefox, Edge, Brave, Arc, Opera, Vivaldi), `meeting_in(processes)` (a known program with input open; output alone never counts), and `Detector` (ask once per call, "Ahora no" stays quiet until the program stops listening, the question closes as "Ahora no" after `PROMPT` = 20 s, automatic recording, no question during a recording).
- `meetings/capture/pipeline.rs` and `echo.rs`: the stream for S3 (below). AEC3 through `webrtc-audio-processing` 2.1 (`bundled`), `EchoCanceller::Full` with AEC3's own delay estimate and the high-pass filter, as `p2-echo` recommended; noise suppression and gain control off. With headphones the canceller is skipped (the route says it).
- `meetings/recorder.rs`: `Recorder` (one thread owns the audio session while detection is on or a recording runs; `start`, `stop`, `pause`, `answer`, `set_detecting`, `stop_and_wait`), `Host` (ask, withdraw, warn, changed), `Consumer` (where S3 plugs in). A start unlocks the vault (Touch ID per settings), holds `vault.recording()`, and creates the meeting at once with the title `<program> <date time>` and `app` = the program key. A recording started by detection ends 30 s after its program stops listening. Pause stops the capture itself and keeps the meeting open.
- `notifications.rs`: `MeetingHost` shows the question as a banner with the buttons "● Grabar" and "Ahora no" (category `lazyworker.meeting.prompt`, set again each time for the language), no content in it, and the browser sentence; it withdraws the banner; banners for a closed lid with the built-in microphone, a missing microphone permission, no microphone, and meeting audio that cannot be heard. Clicking the banner body opens Meetings and answers nothing.
- `tray.rs`: item "Record Meeting / Stop Recording" (Grabar reunión / Detener grabación); a recording counts as a running tool (the key turns terracotta) even with detection off. `meetings::Status.recording`.
- Requests now real: `startMeetingRecording`, `stopMeetingRecording`, `pauseMeetingRecording`, `answerMeetingPrompt` (all Local-only as before); `markMeetingMoment` still `meetingsNotYet` (S4). `State.recording` carries `warning`.
- Webview: the header button is "Record" and becomes "Stop" while one runs; new strings in English and Spanish.
- `.cargo/config.toml`, `docs/development.md`, the check workflow (meson and ninja), `Info.plist` (microphone and audio capture usage texts), `Cargo.toml` (`webrtc-audio-processing`, objc2 features).

### The stream for S3 (`meetings::capture`, doc at the top of `capture/mod.rs`)

`Recorder::set_consumer(Arc<dyn Fn(&str) -> Sink>)` gives the `SyncSender<Signal>` of each recording (called with the meeting id when its capture begins). `Signal` is `Audio(Frame)`, `Gap { speaker, start_ms, ms }`, `Paused { at_ms }`, `Resumed { at_ms }`, `Ended { at_ms }`. `Frame { speaker: You | Others, start_ms, samples }`: 16 kHz mono `f32`, 10 to 100 ms, `You` = microphone with the meeting's echo removed, `Others` = the meeting. The meeting clock counts ms from the first sample and goes on through a pause. The frames of a speaker are contiguous (a hole of less than 5 s is filled with silence, and a `Gap` says so when it is 200 ms or more), so the transcriber needs no clock of its own. The queue holds `QUEUE` = 1024 signals; a signal that does not fit is dropped. Until S3 sets a consumer, nobody reads the stream.

### Sources followed

- Apple, "Capturing system audio with Core Audio taps" (tap, aggregate device, I/O block), as `p2-capture` ran it; `AVAudioEngine` with explicit input device and configuration-change restart (p2 finding 5).
- `p2-echo` for AEC3 (crate `webrtc-audio-processing` 2.1 `bundled`; the crate's `examples/simple.rs` for the calls) and its packaging notes: abseil is linked statically by an empty pkg-config and the 12.0 target is set in `.cargo/config.toml`.
- `UNNotificationCategory` and `UNNotificationAction` for the two buttons (objc2-user-notifications), in the style of the existing delegate.

### Verified by

- `cargo test --manifest-path src-tauri/Cargo.toml`: 808 passed, 0 failed (new: frame parser of the helper protocol (audio, clamping, events, skipped frames, limits, commands); detection rules on fake process lists (output-only video, browser helpers, a near name is not the program, program before browser, ask once, "Ahora no", 20 s timeout, automatic start, call ends); pipeline (two channels on one clock with a late start, echo reduced by more than 15 dB through AEC3, headphones leave the microphone as it came, a hole announced and filled, jitter is not a hole, pause jumps the clock, a channel that never starts); recorder with the fake audio (a WAV replay through the canceller into the stream with the meeting kept, the question and "Ahora no", "Grabar" captures the right program, automatic recording, helper that ends, busy and pause, audio that cannot open leaves no empty meeting)).
- `npm run build` green. `npm run check:platform` exit 0 (no count raised: `notifications.rs` and `tray.rs` are macOS modules and add no `cfg`; the platform code is under `platform/`).
- `otool -L` of the debug binary names no `absl` or `webrtc` library (statically linked); the library objects have `minos 12.0`.
- The built helper, run by hand with no capture command (no privacy prompt), sent `ready`, `processes` and `route` frames that a script parsed, and ended on `quit` with exit code 0.
- Browser preview (Chromium, port 1531): Meetings opens, Record becomes Stop, no console errors.

### Not verified

- Everything that needs the devices: a real call with and without headphones, the process tap on Zoom, Meet and Teams (the bundle ids of Teams, Webex and Safari's WebKit GPU process are from memory), the permission prompts (microphone, audio capture) and their wording, a headset that connects mid-call (the test owed from p2: the rebuild paths exist but nothing ran them), a closed lid, the banner buttons (macOS shows them on hover or in the Alerts style), the menu bar key during a recording, Touch ID during an automatic start, and AEC3 on a live stream (only synthetic noise ran).
- The hardened runtime: the helper reads the microphone, which a hardened app needs `com.apple.security.device.audio-input` for. The release has no entitlements file, and `scripts/release.mjs` refuses entitlements that loosen the runtime; audio-input is not one of them, but nobody has added or signed it yet. Without it a notarized build may be refused the microphone silently.
- The Intel bundle compiles the helper for x86_64 at 14.2; it never starts there (`MeetingSupport`).
- Windows and Linux `cargo check` (the crate builds on Linux with meson and ninja; Windows is a baseline that may fail).

### Open items

- TODO(S3): set the consumer (`Recorder::set_consumer`) and turn frames into segments (`vault.append_segment`).
- TODO(S4): "Marcar", the floating window, and where `Recording.warning` shows. A recording started with detection off cannot be stopped from the power button (the button stops detection); use Stop or the menu.
- The microphone needs the audio-input entitlement in the signed build (see above). Decide before the release.
- Echo: the suppressor still cuts about half of a near-end voice during double talk (`p2-echo`). Tuning needs the crate's `experimental-aec3-config` feature, which activates private headers; not done. The text-level fallback (drop microphone text that repeats meeting text from the same seconds) belongs to S3.
- A denial of the audio capture permission is not detectable: the tap then gives silence. The first run on a device will show how macOS words it.
- A recording from the button taps every program but ours (music included); detection taps only the program that asked.
