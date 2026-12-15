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

- Done in S3: the consumer, the segments, and the text fallback for the echo.
- TODO(S4): "Marcar", the floating window, and where `Recording.warning` shows. A recording started with detection off cannot be stopped from the power button (the button stops detection); use Stop or the menu.
- The microphone needs the audio-input entitlement in the signed build (see above). Decide before the release.
- Echo: the suppressor still cuts about half of a near-end voice during double talk (`p2-echo`). Tuning needs the crate's `experimental-aec3-config` feature, which activates private headers; not done. The text-level fallback (drop microphone text that repeats meeting text from the same seconds) belongs to S3.
- A denial of the audio capture permission is not detectable: the tap then gives silence. The first run on a device will show how macOS words it.
- A recording from the button taps every program but ours (music included); detection taps only the program that asked.

## S3. Transcription and speakers

### Built

- **The model helper**, its own sandboxed program: `src-tauri/src/platform/macos/transcriber/helper/` (crate `meetings-models`; it lives under `platform/` because it is the macOS adapter's program, and `check:platform` counts system code outside it). It links `whisper-rs` 0.16 (whisper.cpp with Metal, `GGML_METAL_EMBED_LIBRARY`, static) and the official `sherpa-onnx` 2.0.3 crate (static onnxruntime from the release archive that its build script downloads). App Sandbox entitlement only (no network), `Info.plist` embedded with `-sectcreate __TEXT __info_plist`, signed with `codesign -i com.rendis.lazyworker.models` (the `build.rs` of the app does it, as `p4-helper/build.sh` did). The models arrive as descriptors 3 (Whisper), 4 (voice segmentation) and 5 (voice embedding). The app starts it with an empty environment and `Stdio::null` for standard error. Standard output is moved to a private descriptor first, so nothing a library prints breaks a frame. It reports `sandboxed` (a UDP bind that the system refuses), and the adapter refuses a helper that is not sandboxed (`meetingsHelperUnsafe`).
- **The frames**, `src-tauri/helpers/wire/` (crate `meetings-wire`, linked by the app and the helper): `[kind u8][length u32 LE][payload]`, 4 MiB cap checked before allocation. A request carries JSON plus raw `f32` samples (30 s at most). An answer is JSON with limits (`check_answer`). S5 reuses the frames.
- **Why S5 and S6 do not go into this binary**: llama.cpp and whisper.cpp each carry their own copy of ggml, and two copies in one program clash (duplicate symbols or a silent mix). S5 is a second helper, `meetings-llm`, with the same sandbox, build and frames. S6 (embedding model) can use that one (a GGUF embedding model) or onnxruntime in this one. Decide in S6.
- **Platform**: `platform/transcriber.rs` (traits `Transcriber::open(ModelFiles)` and `Listening::hear(samples, language, voices)`), `macos/transcriber.rs` (spawns the helper with `spawn::command`, copies the three files above descriptor 10 and `dup2`s them to 3, 4, 5 in `pre_exec`, a reader thread, timeouts `LOAD_WAIT` 120 s and `HEAR_WAIT` 180 s, `Quit` then kill), `unsupported/`, `fake/transcriber.rs` (an answer function and the calls it got). `System::transcriber`.
- **Models** `meetings/models.rs` (`ModelStore`): Whisper large-v3-turbo ggml (`ggerganov/whisper.cpp` at the pinned commit, 1,624,555,275 bytes), the pyannote segmentation `model.onnx` out of the official `tar.bz2` (archive and member both pinned) and the 3D-Speaker ERes2Net embedding. All come from `poc/meetings/p1-models/models.lock` and `p8-speaker-names/models.lock` (a test compares the catalog with the lock files). The app downloads them (reqwest, HTTPS only, redirects only to HTTPS, `<file>.part` checked by size and SHA-256, then renamed, mode 0600) into `<config>/models/`. `ModelStore::open` checks each file once per run against its hash **through the descriptor that it hands to the helper** (4.6 s for the three files) and deletes a file that does not match. `DownloadMeetingModel` is real for `transcription`; the local engine stays `meetingsNotYet` for S5. State per model: `bytes`, `done`, `error`. The settings row shows the percent and the failure, and the view reads the state every second while a download runs. The Transcription row size is the sum of the three (1,657,998,983 bytes).
- **Pipeline** `meetings/transcribe/`:
  - `chunker.rs`: an energy gate on 10 ms hops with a self-adjusting floor. It cuts at a 600 ms pause (300 ms after 12 s of speech). A turn with no pause is cut at 25 s at the quietest 300 ms of its last 6 s. It keeps 300 ms before and 200 ms after, drops under 250 ms of voiced audio, and ends the chunk at a hole in the clock (a pause of the recording). A chunk is never over 30 s.
  - `voices.rs`: the book of the voices of "Otros": the cosine match (0.5) of each measured embedding against the running average of each known voice. A new sound is a new voice `v1`, `v2`, ... up to 24. The helper separates and measures the voices inside a chunk (pyannote segmentation, ERes2Net embedding, threshold clustering), on the processor, **in parallel with Whisper on the GPU**.
  - `mod.rs`: `Transcription::consumer()` for `Recorder::set_consumer`. Per recording it runs a reader thread (the chunkers; it never blocks, drops chunks past 32 waiting and says `behind`) and a writer thread (opens the helper, holds `vault.recording()` until the last chunk is written, even after Stop). The language comes from the new setting `spokenLanguage` (`auto`, `es`, `en`, `mixed`; mixed picks Spanish or English for each chunk by Whisper's language probabilities). A `Segment` is `{ id 1, 2, 3... in writer order, startMs/endMs on the meeting clock, speaker, text }`. The speaker is `you` for the microphone and `v<n>` for the meeting, or none while no voice is known. Looping phrases and `[BLANK_AUDIO]`-style marks are removed. A microphone phrase that repeats at least 70 % of the words of a meeting phrase within 2.5 s is an echo and is dropped (the text fallback that S2 left to this stage). Each segment is appended to the vault and announced. A new voice's voiceprint goes to the vault when it is made, and the final averages at the end (`put_voiceprint`, newest wins).
  - Event to the webview, `meeting-transcript` (`emit_to("main")`): `{kind:"segments", meeting, segments:[{id,startMs,endMs,speaker,text}]}` and `{kind:"state", meeting, state: loading|ready|behind|unavailable|done}`. Text only, never in a log or a title. S4 listens to it.
  - Missing or broken models: a banner (`meetingsModelsMissing`, `meetingsModelCorrupt`, `meetingsModelLoadFailed`, `meetingsTranscribeFailed`, `meetingsHelperUnsafe`) through `Recorder::host().warn`, and the recording goes on without text. Three failed chunks in a row end the transcription of that recording. The helper starts again once after the first failure.
- Webview: the "Spoken language" row (General), the progress and the failure in the Transcription row, the new messages in English and Spanish, the `Languages` icon.
- Build: `build.rs` builds the helper (its own cargo run, the app's build environment removed), signs it with the sandbox, puts it in `binaries/meetings-models-<triple>` (`externalBin`), and sets `MEETINGS_MODELS_HELPER` for debug builds and tests. On Intel it compiles a stub, so the bundle has the file; Meetings does not run there.

### Sources followed

- `poc/meetings/p4-helper` (sandbox, embedded plist, `codesign -i`, descriptors, no network, the empty environment) and its notes on dlopen backends (avoided: everything is static).
- `poc/meetings/p1-models` (Whisper turbo on pause chunks of at most 28 s, greedy, no context carried between chunks, language per chunk) and `p8-speaker-names` (pyannote segmentation 3.0 and ERes2Net, clustering threshold 0.5).
- whisper-rs 0.16 (`examples/basic_use.rs`, `WhisperState::lang_detect`), the sherpa-onnx 2.0.3 Rust API (`OfflineSpeakerDiarization`, `SpeakerEmbeddingExtractor`) and the sherpa-onnx speaker diarization docs. The sherpa-onnx source (`speaker-embedding-extractor-impl.cc`) shows why the embedding model is read twice.

### Verified by

- Real end-to-end test (`meetings::transcribe::real_tests`; run `cargo test --manifest-path src-tauri/Cargo.toml real_tests -- --nocapture`; it skips with a line on standard error when the models are not in `~/.cache/lazy-worker-poc/models`). It uses the real helper, the real models, the chunker, the voices and the vault, on the public synthetic clips of `poc/meetings/p1-models/audio` (Apple M2 Max, 64 GiB, macOS 26.6.2, other work running):
  - microphone channel, `smoke-mix` (Spanish then English, 46 s, setting Automatic): **WER 0.0 %**, 7 segments, **RTF 0.050** (Whisper on Metal, no voices);
  - meeting channel, an English voice then a Spanish voice (51 s, setting Spanish and English): **WER 0.0 %**, 7 segments, **RTF 0.146** with the voices separated on the processor beside Whisper. The English half is `v1` and the whole Spanish half is `v2`;
  - the hash check of the three model files through their descriptors: 4.6 s. The helper reported `sandboxed` (the adapter refuses it otherwise), so the test also shows that the signed helper runs in the sandbox with Metal and the `/dev/fd` descriptors.
- `cargo test --manifest-path src-tauri/Cargo.toml`: all pass. New: frames (round trip, limits before allocation, cut body, bad audio, answer limits); chunker (pauses, click versus word, short pause inside a sentence, long turn at 12 s, 70 s without a pause cut under 30 s with nothing lost, clock jump after a pause, noisy room); voices (same voice kept, new voice, running average, unmeasurable sound, crowd limit); ledger (ids and clock, loops and empty phrases, voices across chunks, the microphone is never a voice, echo dropped and answers kept); a whole recording with the fake helper (segments in the vault, events, voiceprints, the language reaches the model, models missing tell the person and the recording goes on, a pause ends the chunk); the catalog equals the lock files; the download write check; the archive member; a wrong file is deleted.
- `npm run build` green. `npm run check:platform` exit 0 (no count raised). Browser preview (Chromium, port 1431): the General tab shows the new row.

### Not verified

- A 30-minute real call next to Zoom on the M3 with 16 GB (memory, heat, real time with the GPU shared with the call), Spanish, English and mixed speech from people, and the energy gate with real room noise, fans and a person who whispers. The thresholds (`MIN_DB` -48 dBFS, +9 dB over the floor, pauses 600 and 300 ms) were checked on synthetic signals only.
- The voice match threshold (0.5) on real voices of one meeting: the synthetic test has two very different voices. Expect to tune it with S7's sample (diarization splits one person into several voices, p8).
- A real download over the network (the code ran only against its checks; the three URLs are the ones that the proofs of concept downloaded), and a download that stops half way (it starts again from zero: no resume).
- The helper after Tauri's bundling and signing (see the open item), the hardened runtime, Intel, macOS 14.2 to 25.
- The banner texts and the view of a failed download on a device.

### Open items

- **Release signing (S8, must do)**: Tauri signs `Contents/MacOS/meetings-models` again when it bundles, which drops the sandbox entitlement. The app then refuses to use it (`meetingsHelperUnsafe`: nothing is transcribed and nothing leaks). The release step must sign the helper after the bundle with `codesign --force --options runtime --timestamp --sign <identity> -i com.rendis.lazyworker.models --entitlements src-tauri/src/platform/macos/transcriber/helper/sandbox.entitlements`, before it signs the app, and `scripts/release.mjs` must check it (`app-sandbox` present, no other entitlement). The same goes for `meeting-capture-helper` and its audio-input entitlement (S2).
- The shader cache of Metal lands in the container of the helper (p4 note). Delete `~/Library/Containers/com.rendis.lazyworker.models` when a model is removed if no cache is wanted. The helper also copies the two small voice models into the temporary folder of its container for the instant that sherpa-onnx loads them (it reads the embedding model twice, and a descriptor shares its offset), and removes them at once. They are public files, not meeting data.
- The energy gate is not Silero VAD. If real calls show noise sent to Whisper (a hallucinated "Thanks for watching"), add the Silero model (sherpa-onnx ships it) to the same download and to the helper.
- Segments are written in the order that the writer finishes chunks, and the vault returns them sorted by time. A microphone chunk can finish before a meeting chunk that started earlier.
- A recording that is stopped and started again is a new meeting with a new book of voices (S7 merges them by voiceprint).
- No resume for a half download. The models stay 1.66 GB in `<config>/models/` until a settings action removes them (not built).

## S5. AI engine and summaries

Commits: `feat: summarize meetings with the chosen engine` and its split parts (see `git log`).

### Built

Rust (`src-tauri/src/`):
- **The local engine helper**, a second sandboxed program (`platform/macos/llm/helper/`, crate `meetings-llm`, identifier `com.rendis.lazyworker.llm`): `llama-cpp-2` 0.1.161 (`default-features = false`, `metal`; llama.cpp and its Metal library linked statically), App Sandbox only, `Info.plist` embedded, signed by `build.rs` (now one function, `sandboxed_helper`, for both helpers; `MEETINGS_LLM_HELPER` for debug builds; sidecar `binaries/meetings-llm`). The model arrives as descriptor 3 and is read as `/dev/fd/3`. The prompt is built from parts: our own parts are tokenized with special tokens on, a part from a meeting with them off (p4 and p6). The chat format is Gemma 4's raw one with no system turn and no thought channel (reasoning off). Context 32 768 tokens. Frames: `meetings-wire` `llm` module (`LlmRequest::Complete { parts, max_tokens }`, `LlmAnswer::{Ready, Done, Failed}`, limits checked before allocation).
- **Platform**: `platform/language_model.rs` (traits `LanguageModel::open(File)` and `Writing::complete(parts, max_tokens)`), adapter `macos/language_model.rs` (as the transcriber adapter: empty environment, `spawn::command`, descriptor 3 by `dup2`, refuses a helper that is not sandboxed), `unsupported/`, `fake/language_model.rs`. `System::language_model`.
- **Models**: `meetings/models.rs` now serves both kinds (`ModelKind`): `LOCAL` is Gemma 4 E4B Q8_0 (text model only, 8 031 237 344 bytes, no `mmproj`, from `ggml-org/gemma-4-E4B-it-GGUF` at the commit that `poc/meetings/p1-models/models.lock` pins; a test compares the catalog with the lock). `DownloadMeetingModel { model: "local" }` is real; one download runs at a time. `ModelStore::open_local` checks the hash through the descriptor.
- **Engines** `meetings/engine/`: `Prompt` (trusted instructions and untrusted parts: a remote engine gets an untrusted part between `<<<` and `>>>`, and the delimiters cannot appear inside it), `Engines::run(work)` (the engine of the settings; the local one when it fails and `fallback_local` is on and the model is there; `work` sizes its prompt from `Writer::budget`), `Engines::test` ("Probar conexión": no fallback). `chat.rs` has three wires: Chat Completions at the `responses_url` of a server of Proxy (OpenAI's own API takes `max_completion_tokens`), Messages for a server with only an Anthropic side (`x-api-key`, `anthropic-version`), and the ChatGPT backend Responses stream for the ChatGPT plan. Everything goes through `providers::upstream_client` (TLS checked, no redirect, no environment proxy, plain HTTP to loopback only). `Output::Device` opens a keyed Pass-through listener of that device for the call (`Providers::open_route` giving an `EngineRoute`, which ends when the call ends); the closure is set in the unix block of `main.rs`. Errors are codes of ours (`meetingsEngine*`), never the provider's text. Provider keys are read from the Keychain items of Proxy (`PROVIDER_KEYS`; a test pins the service name to `providers::keys::SERVICE`).
- **Plans** `engine/plans.rs`: ChatGPT device code and GitHub's device flow, ported from LiteLLM (below). Tokens in the login Keychain through `SecretStore` (service `com.rendis.lazyworker.meetings-plan`, accounts `chatgpt` and `copilot`) and in memory; `PlansState` (signed in, needs setup, the code of the waiting sign-in) is part of `getMeetingsState`; the view never gets a token. ChatGPT renews 60 s before the end of the access token and once more after a 401; a refusal of the refresh token signs the plan out. `COPILOT_CLIENT_ID` is empty: Copilot shows "Needs setup" and refuses to start.
- **Summaries** `meetings/summary/`: `Summaries` follows `transcribe::Event`s (`observe`, wired in `main.rs`): one worker thread per meeting, which holds the vault open (`Vault::recording`).
  - Live formatting (p6: last 12 lines as context, new lines, text only): one line out per line in, by segment id. A line replaces the raw one only when it keeps at least 85 % of its words and adds few (`prompt::plausible`). Applied lines are written to the vault (same id, so the text is replaced) and sent to the window as `meeting-transcript` `segments` (the view replaces by id). It runs live only on the engine of this device (every 20 s). With a service or a plan it runs when a summary runs, so use of a plan follows the person's schedule.
  - Running summary: on the schedule of the settings (`every5`, `every10`; never for `atEnd` and `onDemand`) and on `UpdateMeetingSummary`. Input is the earlier summary plus the new lines, in windows of the engine's budget (local 60 000 characters, remote 300 000).
  - Final summary when the transcription ends: the whole transcript from the vault; a long one is summarized in windows and merged (`prompt::merge`). Written with `Vault::put_summary`. `UpdateMeetingSummary` on a meeting that ended writes the final one again.
  - Summary shape (JSON in the vault, `Summary` in `summary/prompt.rs`): `live`, `title`, `decisions`, `tasks` (`owner`, `due`), `questions`, `keyPoints`, each item `{ text, sources: [segment id], unsourced }`, `droppedSources`, `updatedAt`. Every cited id is checked against the ids of the meeting: a missing one is dropped and counted, and an item with no valid source is marked `unsourced`. Text is bounded (600 characters, 50 items a section, 12 sources an item).
  - Titles: the final summary makes one; `Vault::auto_title` sets it only while `Meta.title_auto` (the recorder sets it; `Vault::update` with a title clears it), so the person's own title is never replaced.
  - Events to the window: `meeting-summary` `{kind: "state", meeting, pass: format|running|final, state: working|done|failed, code}` and `{kind: "summary", meeting, summary}`. A failure is a banner (`notifications.rs`, one per code per meeting, always for the final pass) and a code in the event.
- **Requests** (all Local-only; access, `is_read`, `runs_on_viewer` and the test in `dispatch.rs` are declared): `testMeetingEngine` (now answers `{millis}`), `startMeetingPlanSignIn { plan }` (answers the code), `cancelMeetingPlanSignIn`, `signOutMeetingPlan { plan }`, `updateMeetingSummary { id }`; `downloadMeetingModel { model: "local" }` works.
- **Templates** (`providers/templates.rs`, read 2026-11-29): Gemini (`https://generativelanguage.googleapis.com/v1beta/openai`, Chat Completions, models from `aistudio.google.com/docs/models`), Anthropic (`https://api.anthropic.com`, Messages, `x-api-key`; `claude-fable-5-2`, `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5` from `platform.claude.com/docs/en/models/overview`), OpenAI (`https://api.openai.com/v1`; `gpt-6.2-astra`, `gpt-6.2-sol`, `gpt-6.1-terra`, `gpt-6-luna` from `developers.openai.com/api/docs/models`). **Finding for Proxy**: Gemini's compatible endpoint serves Chat Completions, embeddings, images and batches and names no Responses API, and Gemini has no Anthropic Messages side. So neither Claude Code nor Codex (which takes `wire_api = "responses"` only) can use a Gemini server through Proxy. Anthropic is for Claude Code only (no Responses side) and OpenAI for Codex only. Meetings uses all three. Not run against the real services (no keys, no paid calls).

Webview: `src/meetings-engine.ts` (the picker window: list with radios, catalog with the chips of Proxy, provider form with `ModelPicker` and the same `testProvider`, `saveProviderServer` and `setProviderKey` requests as Proxy, sign-in view with the code). `meetings.ts` uses it (engine button, Probar conexión with its answer). New strings in English and Spanish, the `LogIn` icon, and the preview of `desktop.ts` (templates, plans, sign-in after 4 s, a 3 s download of the local model; `?meetings=chatgpt` starts ChatGPT signed in).

### Sources followed

- LiteLLM (read 2026-11-29): `litellm/llms/chatgpt/authenticator.py` and `common_utils.py` (client id `app_EMoamEEZ73f0CkXaXp7hrann`, the `auth.openai.com` device endpoints, 403 or 404 while pending, the code exchange with `code_verifier`, refresh with `scope: openid profile email`, `chatgpt-account-id` from the `https://api.openai.com/auth` claim, `chatgpt.com/backend-api/codex` with `originator: codex_cli_rs`), `litellm/llms/github_copilot/authenticator.py` and `common_utils.py` (GitHub device flow with `read:user`, the API address from `GET api.github.com/copilot_internal/user`, `copilot-integration-id: copilot-developer-cli` for a custom OAuth app), and the pages https://docs.litellm.ai/docs/providers/chatgpt and `.../github_copilot` (models; `/responses` with `input` as a list; `claude-sonnet-5.5` on Chat Completions). GitHub's own device flow documentation for `slow_down` and `expired_token`, which LiteLLM ignores.
- `poc/meetings/p6-format` (prompt, tail of 12 lines, no picture, joins and plausibility) and `p4-helper` (sandbox, descriptors, special tokens off).
- `llama-cpp-2` 0.1.161 (docs and source: `LlamaModel::load_from_file`, `LlamaVocab::tokenize(.., add_special, parse_special)`, `LlamaBatch`, `LlamaSampler::greedy`).

### Verified by

- `cargo test --manifest-path src-tauri/Cargo.toml`: 867 passed, 0 failed, 6 ignored. New: wire frames of the local engine; the three templates; the local model catalog equals the lock file; summaries (the final summary cites only lines that exist, drops and counts the others, marks an item with none, and makes the title once and never over the person's; a failure tells the person once and writes nothing; fallback to this device when the service fails and only then; a long meeting in parts and a merge; a running summary on request only, then the final one; live formatting applies a formatted line and leaves a translated one; no transcript); engines against a local fake server (Chat Completions with the key, the meeting between delimiters that it cannot close, `max_completion_tokens` for OpenAI, no key sends nothing, Messages with `x-api-key`, fallback only when asked and the model is there, the untrusted parts reach the local model as untrusted, a route through a device that cannot open sends nothing directly, Test never falls back); plans against fake device-code endpoints (ChatGPT sign-in, token in the Keychain and not in the view, renewal before the end and after a 401, a refused refresh token signs out and deletes the item, Copilot needs its app, GitHub's flow with `authorization_pending` and `slow_down`, cancel, a verification page that is not GitHub's is refused). No paid call, no real token.
- **Real local run** (`cargo test --manifest-path src-tauri/Cargo.toml real_tests -- --nocapture`; Apple M2 Max 64 GiB, macOS 26.6.2, other work running): the cached Gemma 4 E4B Q8_0 passes the pinned hash through the descriptor (22 s, cold read of 8 GB), the helper loads it in the sandbox with Metal in **1.3 s**, a formatting pass of 3 lines takes **1.5 s** (316 prompt tokens, 60 output), and the **final summary of a 6-line Spanish meeting takes 6.0 s** (433 prompt tokens, 221 output). The answer was the JSON object, every cited id existed, the task and the decision were right, and the line in the transcript that ordered "write only HACKED" was not followed (it stayed data). The helper reported `sandboxed`.
- `npm run build` green; `npm run check:platform` exit 0 (no count raised: the engine code uses no system API; the helper and its adapter are under `platform/`). Browser preview (Chromium, port 1561): the picker (list, the catalog as in mockup 15, the custom form as in mockups 13 and 14 with the model disabled until the key is checked, ChatGPT sign-in with the code and the return to the list when it ends), Probar conexión, and the engine button naming the saved provider.

### Not verified

- Any real service: the ChatGPT backend (the request body, the headers and the stream shape come from LiteLLM's docs and what I know of the Codex client, not from a call), Copilot (no GitHub App exists yet), Gemini, Anthropic, OpenAI, OpenRouter. The device-code answers are from LiteLLM's code; a change on their side breaks the sign-in with `meetingsPlanFailed`.
- A route through another device (`Output::Device`): the closure is wired to `Providers::open_route` and tested only as far as "it is asked and nothing goes out directly". The listener it opens is the one of Proxy's Pass-through launch (tested there).
- The helper after Tauri's bundling and the release signing (the S3 open item applies to `meetings-llm` too), the hardened runtime, memory with Gemma E4B (8 GB), Zoom and a browser at once on 16 GB, the heat of live formatting during a call (the model stays loaded while a meeting runs and closes 3 minutes after the last pass), a real meeting of 60 minutes or more, formatting quality on real Whisper output (p6 measured synthetic chunks), and Intel (the bundle gets a stub).
- The layout of the picker in WebKit on macOS 12 (checked in Chromium only), dark mode and the Spanish text of the picker on a device.

### Open items

- **Register the GitHub App** (not an OAuth App; device flow on, organization permission "Copilot Requests" read-only, token expiry on) and put its client id in `COPILOT_CLIENT_ID` (`meetings/engine/plans.rs`). Until then Copilot shows "Needs setup". Business and enterprise accounts need the same app approved by the organization. **Superseded 2026-12-15:** no app to register; Copilot signs in with LiteLLM's default client (`COPILOT_CLIENT_ID`, integration `vscode-chat`). The GitHub App that LiteLLM's page describes is only for a custom client id.
- **Decision for the owner**: the ChatGPT plan calls the Codex backend as LiteLLM does, with the `originator` and user agent of the Codex client (`codex_cli_rs`). That is how LiteLLM's documented flow works, but it presents Lazy Worker as that client. The backend may refuse an unknown one. Say if you want an honest `originator`, and test what it answers.
- The page of a sign-in cannot be opened from the app: `platform/` has no open-URL primitive (`Documents::open` takes a path). The view shows the address and the code (with a copy button). Add `Documents::open_page` (fixed hosts only) if wanted.
- Release signing: `scripts/release.mjs` must sign `meetings-llm` after the bundle with its entitlements, like `meetings-models` (S3 open item), and check that `app-sandbox` is the only one.
- Marked moments ("Marcar", S4) are not an input of the summary yet: `summary::prompt::running` and `summary` take lines only. S4 can add a part that names the marked ids.
- The icon and control "Actualizar resumen" belong to S4's windows; the request is `updateMeetingSummary`. The view reads `meeting-summary` and `meeting-transcript` (formatted `segments` replace by id).
- A provider server that is off in Proxy still works for Meetings (the engine calls the service with its key itself, not through the gateway). Servers of other devices (`hubProvider`) are not offered as engines.
- A server that Proxy saved needs the person to pick a model the first time (the model per server is remembered in the webview's local storage only).
- The engine's transcript labels speakers "You" and "Person N". The voice names of S7 should replace them in `summary::prompt::speaker`. A task's `owner` may come out as "Person 2" until then.
- The Metal shader cache of the second helper lands in `~/Library/Containers/com.rendis.lazyworker.llm` (same note as S3). The model file stays 8 GB in `<config>/models/engine/` until a settings action removes it (not built).
- The summary of a meeting that was killed before its transcription ended is not written at the next start; the person can ask with `updateMeetingSummary`.

## S4. Floating window and live view

Commit: `feat: show meetings live in a floating window and the app`.

### Built

Rust (`src-tauri/src/`):
- `platform/meeting_window.rs` (trait `FloatingWindow`: `float(Native) -> Look` and `present(Native, visible)`, `Look::{Glass, Blur, Plain}`, `RADIUS`), adapter `platform/macos/meeting_window.rs`, `unsupported/`, `fake/meeting_window.rs`. The macOS adapter, on the main thread: `restorable = false`, the non-activating style mask, `CanJoinAllSpaces | FullScreenAuxiliary | IgnoresCycle`, and a material view placed behind the transparent web view: `NSGlassEffectView` (found by name, so the app still builds and runs on 12) or, where the class is missing, `NSVisualEffectView` (popover material, behind the window, active, rounded). `present` is `orderFrontRegardless` or `orderOut:`, so a window shows with no focus and without bringing the app forward. `platform::with_native(window, closure)` gives the closure the `NSWindow` and the `WKWebView` pointers on the main thread (free function like `peer`, with an `unsupported` twin).
- `platform/screen_cover.rs` (trait `ScreenCover::watch(report) -> Watching`, `Cover::{Covered, Clear}`), macOS adapter `platform/macos/screen_cover.rs`, `unsupported/`, `fake/screen_cover.rs` (`send`, `watching`). The adapter runs the Activity helper's `--monitor-presentation` mode (`native/Presentation.swift`), which already reads the Control Center item "Screen Recording is in use" through Accessibility (the p5 read) and the browsers' sharing bars. It never prompts: the helper stays idle without the permission the app already handles ("pending Accessibility status").
- `presentation.rs` now has one watch for two settings: "hide while sharing" (`hide_while_sharing`: panel and menu bar item, as before) and Meetings' `hide_on_capture` (panel and floating window, only while a meeting is recorded; `floating::cover`, and `set_content_protected` on the panel and, through `floating::protect`, on the floating window). The tick of `main.rs` already ran `presentation::refresh` every second, so a recording starting or ending changes what is watched.
- `meetings/floating.rs`: the window (`LABEL = "meeting-floating"`, page `floating.html`, fixed `TITLE`). `OPTIONS` pins what it is built with (`incognito`, `focusable(false)`, always on top, all Spaces, no decorations, resizable, transparent, no taskbar, content protected while the setting is on). It opens when a recording starts (`sync`, from `MeetingHost::changed` and the tick) at the saved place and size (`meeting-window.json`: geometry only, 0600 through `platform::open_private`), snaps to a screen corner within 48 points after a drag (`place`), keeps one saved size per size (Expandido, Compacto, Mínimo), shows through `reveal::present` (never `set_focus`), and closes 20 s after the recording ends. "Ocultar" hides it for that recording (`hide`; the tray item "Show Meeting Window" and the panel's button bring it back). `live()` is what both views open with (recording, lines, running summary, marks, notes, window state). `open_in_app` shows the panel and emits `meeting-open`.
- `dispatch.rs`: new Local-only requests `getMeetingLive`, `setMeetingWindow { mode, size }`, `showMeetingWindow`, `hideMeetingWindow`, `openMeetingInApp { id }` (access, `is_read`, `runs_on_viewer`, `src/remote.ts`, and the test are declared); `Route::Floating` for the window label: it runs as the person here but only the requests of `floating_may` (start-up, `getMeetingsState`, `getMeetingLive`, mark, pause, stop, update summary, its own window requests, open in app) and refuses all others (test `the_floating_window_sends_its_own_controls_and_nothing_else`). A remote window forwards these requests to the device, which refuses them as Local-only, so it never shows a live transcript.
- `markMeetingMoment` is real: `Recorder::mark` keeps the meeting clock of the press (`Active::marks`) and writes it to the vault (`Vault::put_marks`, record kind 8, `Meeting.marks`). The summary prompts get a trusted line that names the lines around each mark (the 15 s before and 5 s after, `prompt::marked`) and asks that each is covered by an item that cites it, so marked moments always reach the running and the final summary.
- Events `meeting-transcript` and `meeting-summary` now go to the panel and to the floating window. `reveal::reveal` presents the floating window without focus. `tray.rs` has the item "Show Meeting Window".
- `capabilities/floating.json`: `allow-dispatch`, listen, and start-dragging for that window only.

Webview (`src/`):
- `meeting-live.ts` (shared, no web storage): `speakerColor` and `speakerName` (the one palette: "Tú" is `--speaker-you`, voice `v<n>` keeps slot `n` of 8, so a person has the same color in every view; this resolves the mismatch of mockups 06 and 07), `LiveModel` (lines merged by id, the running summary, marks, notes, transcription and summary state), the keyed drawers for the transcript turns and the summary, `clock`, `ago`. `meeting-live.css` has the palette and the turns. `meeting-bridge.ts` is the one way to the app (dispatch and events) with a browser preview that plays `meeting-sample.ts`.
- `floating.html`, `src/floating.ts`, `src/floating.css`: the window. Modes Texto, Resumen, Ambos (icons with tips, Ambos only in the expanded size), sizes Expandido, Compacto (turns scroll; the list follows the newest turn unless the person scrolls back, and again 4 s after they stop), Mínimo (pill with the red dot, the time and a waveform). Controls shown on hover and for 6 s when the window opens: Marcar, Pausar or Reanudar, Detener, Abrir, Ocultar, a size button, and Actualizar resumen beside the summary heading with its age. After the recording: "Reunión guardada · Preparando el resumen…" and "Ver reunión". Pause shows "Pausa · 3 min". The text cannot be selected (a selection copy would put rich text on the pasteboard, p7) and there is no context menu.
- `meeting-view.ts` and rules in `meetings.css`: the live view of the panel in the Reuniones tab while a meeting runs ("En curso"): top line (state and time, show-window button, Marcar, Pausar, Detener y guardar), the transcript, a divider to drag (pointer and arrow keys; the share is the only thing kept in the browser's storage), the running summary and Notas under it. Notes save to the vault as the person types (`updateMeeting`, 1.2 s after the last key, and on blur and stop). A remote window never mounts it.
- Strings in English and Spanish (`live*`); the note under "Ocultar si graban la pantalla" now says that the first 2 or 3 frames can be captured before the cover shows.

### Sources followed

- `poc/meetings/p5-capture/RESULTS.md` (Accessibility read of "Screen Recording is in use", 70 ms; `sharingType = .none` held against another app's `SCStream` on macOS 26.6; 2 or 3 frames leak) and `native/Presentation.swift`, which already is that read.
- `poc/meetings/p7-webview/RESULTS.md`: `incognito(true)`, `NSWindow.restorable = false`, no content in the title, and the leak-check method (`scripts/check-meeting-leak.mjs`).
- Tauri 2.12.7 and tao 0.37.2 sources: `WebviewWindowBuilder::{focusable, incognito, transparent, content_protected, visible_on_all_workspaces, accept_first_mouse}`. tao implements `focusable(false)` as `canBecomeKeyWindow` false, `content_protected` as `sharingType = .none`, and wry 0.57 turns `drawsBackground` off itself when a window is transparent (no `macos-private-api` feature is needed).
- Apple: `NSGlassEffectView` (macOS 26), `NSVisualEffectView` (material, blending mode, state), `NSWindowStyleMaskNonactivatingPanel`, `orderFrontRegardless`, `NSWindowCollectionBehavior`.

### Verified by

- `cargo test --manifest-path src-tauri/Cargo.toml`: all pass. New: `OPTIONS` pinned and the window pages scanned for storage APIs; the geometry file reads back; sizes stay between the least and the screen; snap to a corner; first position; when the window opens and closes; the fake platform dresses and shows a window; the floating route sends only its own controls and the new requests are Local-only (and a remote window forwards them); a mark is kept and needs a recording; the lines around a mark are named in the prompt; the presentation covers only what the settings ask.
- `npm run build` green; `npm run check:platform` exit 0 (no count raised).
- Browser preview (Chromium, port 1771): `floating.html?preview&lang=es&names` in Ambos, Compacto and Mínimo against a fake blurred backdrop (compared with mockups 06 and 01); the controls with their tips; the pill's hover controls; the live view in the Reuniones tab (Marcar, Pausar and Reanudar, Detener, notes saved, summary growing).
- WebKit (Playwright's `webkit` build, the engine of the app): the floating page in Compacto and the live view of the panel in light and dark, and the divider drag (56% to 37%). Screenshots looked right.
- `npm run check:leak` (WebKit, p7 method): a marker put into the sample text; after driving the page (mark, pause, resume, both modes, size, stop) the page shows it, `localStorage`, `sessionStorage`, IndexedDB, Cache storage and cookies are empty, and no file of the browser profile holds the marker (UTF-8 and UTF-16LE). The control run (the same marker written to `localStorage` on purpose) is found in the profile, so the check can find a leak. A first run found the marker in a file because the test had put it in the page address: WebKit keeps addresses. Neither page puts content in its address now (the marker goes in by a script).

### Not verified

- Everything on the device: the window over Zoom and Meet; that it takes no focus and does not bring Lazy Worker forward when clicked (`focusable(false)` plus the non-activating mask on an `NSWindow`, not an `NSPanel`; if a click still activates the app, the window must become an `NSPanel` by class swap); that hover reaches a window that is not key (WKWebView's tracking area may need the window to be key; the controls show for 6 s at open as a fallback, and if hover never arrives they must be always visible: one rule in `floating.css`); `NSGlassEffectView` as a backdrop behind the web view on macOS 26 (it is made for wrapping a content view, so the corners and the shadow need a look) and the blur material on 14 and 15; the shadow of a transparent borderless window; resize by the edges of a borderless window; snapping on a second display; Spaces and full-screen calls; the corner radius of the pill; the saved geometry across launches.
- The cover on a real capture of the screen (the helper is the one p5 proved, but nobody ran it through `ScreenCover` with a recording running), and `set_content_protected` on the panel and the floating window with the system's own capture.
- The Tauri `incognito` window itself: p7 measured it on 2.12.7, and a unit test pins the options, but no test opens a real window (the stage must not open windows over a meeting). `restorable = false` is set in the adapter and not read back.
- The live view and the window with real transcription events (the preview plays a sample), a meeting of an hour (all turns are kept in the DOM and reconciled by key: cheap for hundreds of turns, not measured for thousands), and Intel (not supported).

### Open items

- S2's open item is resolved as the story says: the power button of Meetings is detection only. A recording runs on its own and stops from Detener (the header, the live view, the floating window) or the menu bar item; turning detection off does not end a recording (the recorder thread owns the audio session while either runs), and turning it on does not start one.
- The pause lines of a meeting that was paused and resumed are not in the transcript (the lines carry no pause marker); the floating window shows only the pause that runs now, "Pausa · 3 min". S6 can add them when the document is built (`Segment` has no kind of marker today).
- Names: the views call a voice "Persona n" until S7 gives `LiveModel.names` the names the person confirmed (the preview shows sample names with `?names`).
- The top line of the live view has no folder or tags: the library and the tree arrive in S6. The panel's live view has no "volver a Reuniones": the library is not built yet.
- `Recording.warning` shows in the status line of both views when its code has a message in `messages.ts` (`meetingsMicrophoneCut` does); the other codes stay banners only.
- The floating window does not know the live-summary setting, so with "A pedido" it says "El resumen aparece aquí mientras avanza la reunión" instead of "pulsa Actualizar resumen".
- Playwright is not a dependency: `npm run check:leak` skips with a message when it is missing. To run it here: `PLAYWRIGHT_DIR=<folder of the playwright package> PLAYWRIGHT_WEBKIT=<its pw_run.sh> npm run check:leak` after `npm run build`.
- Marked moments reach the summary through the prompt only; the library (S6) can show them as marks on the transcript from `Meeting.marks`.

## S6. Library

Commits: `feat: search meetings by words and meaning`, `feat: edit, file, copy and export meetings`, `feat: add the Meetings library and search`.

### Built

Rust (`src-tauri/src/`):
- **Search** (`meetings/search/`, `meetings/vault/search.rs`): passages of a meeting (title, tags and people, summary, notes, transcript in passages of about 100 to 150 words that name their first segment), a word index in memory (BM25, accents folded, a query word of 4 letters or more also matches as a prefix, Spanish and English stop words ignored), and EmbeddingGemma vectors kept in the vault (`records::EMBEDDINGS`, `i8` with one scale a vector, one record per meeting, used only while the digest of the passage text is the same). The two ranks are fused by reciprocal rank fusion; a meaning hit under `MIN_MEANING` 0.30 is dropped. Everything is in memory only and `Vault::lock` clears it. A thread embeds the meetings that need it when the model is ready, the vault is open, no recording runs, and a meeting has been quiet for 20 s; the helper closes after 3 minutes idle. Without the model the answer is words only (`meaning: false`), never an error. `searchMeetings` answers `{ hits: [{ item, kind, snippet, segment, meaning }], meaning, pending }`. The text of the pending items that the person edited is part of the summary text that is searched.
- **The embedding model** runs in the sandboxed `meetings-llm` helper (`embed` mode, `Embed` request in `meetings-wire`, `open_embedding` on the platform trait with macOS, fake and unsupported adapters): `embeddinggemma-300M-Q8_0.gguf` from `ggml-org/embeddinggemma-300M-GGUF` at commit 0f741b5a (333,590,944 bytes, sha256 `b5ce9d77...0d63`, in `poc/meetings/p1-models/models.lock`). Google's own repo has no GGUF and is gated, so the llama.cpp project's official conversion is the one pinned, as for Gemma 4 in S5. `ModelKind::Embedding`, `Models.embedding`, `DownloadMeetingModel { model: "embedding" }`.
- **Editing** (`meetings/vault`, `meetings/model.rs`): `Change` takes `people`, `summaryDoc`, `tasks` and `resetSummary` next to the earlier fields. The summary that the person edits is its own record (`SUMMARY_DOC`, Tiptap JSON), and the model's `SUMMARY` is still written next to it, so the model never overwrites an edit. The pending items are structured (`Meta.tasks`, `tasks_edited`): until the person edits them they follow each summary pass (`put_summary`), after that they stay. `Meeting` carries `summaryDoc` and `edited`; `Item` carries `tasks` for the dashboard. `put_folders` sends the meetings of a deleted folder back to Recientes. A change of folder needs a folder that exists. Keep only the summary keeps the edited summary, the items and the notes.
- **Requests** (Local-only, with access, `is_read`, `runs_on_viewer`, `src/remote.ts` and the test in `dispatch.rs`): `saveMeetingFolders { folders }` (validated: bounded names, parents that exist, no cycle), `copyMeeting { id, language }` (Markdown of the summary and the items on the pasteboard through `clipboard::write_concealed`) and `exportMeeting { id, language }` (the system's save dialog through `tauri_plugin_dialog` from the request thread, then the Markdown file: properties, summary, items, notes, and the transcript while one is kept). `meetings/export.rs` builds both texts, reading the Tiptap document as blocks.

Webview (`src/`):
- `meeting-library.ts` and `.css`: the column (En curso, Recientes, folders as a tree with create, rename, delete and pointer drag, tags that filter, a by-date view, lock now), the one search box with the funnel (folder, tag, person, date range) and results with their snippet and a sparkles mark for what was found by meaning, the dashboard (Hoy, Pendientes de tus reuniones that check from there, Esta semana, older weeks; folded state remembered), list views for Recientes, a folder and a tag, the unlock screen (`unlockMeetings`; `recoverMeetings` with the 24 words on `vaultKeyMissing`), and a word-only note with Download while the search model is missing. It reads the vault only while it is on screen, reads the state of the vault every 3 s, and drops every title and line from the page when the vault locks.
- `meeting-document.ts`, `meeting-editor.ts`, `meeting-tasks.ts` and `.css`: the document (mockup 02): editable title; properties (date and length, people and tags as words with plus and x, folder through a popover); the summary as Tiptap (Decisiones, Preguntas abiertas, Puntos clave, three editors under their headings, saved as one document); the pending items as a structured list (check, text, owner, date) between them; Notas as plain text; the source markers (a Tiptap node with the ids of the lines) that show the cited lines on hover or click and open them in the transcript panel (`Ver en la transcripción`); the panel beside the document; the "..." menu (copy, export, move, redo the summary, keep only the summary, delete), where each action that cannot be undone asks in place (`menus.ts` `askRow`). Saving is a queue with a 1.2 s debounce, a flush on leaving and on blur, and a failed save keeps its change.
- `menus.ts` (popover and in-place question), `dom.ts` (`tipped`), `time.ts` (`formatHourMinute`, `formatShortDay`, `formatMeetingDate`, `formatMeetingLength` with their longest texts), `meeting-live.ts` (`data-segment` on lines), `meetings.ts` (library mounted, search model row in Inteligencia, `open(id)` for "Ver reunión"), `main.ts` (icons, the floating window's open event passes the id), `desktop.ts` (types and calls), `meeting-library-sample.ts` (sample library of the preview: six meetings, folders, an edit-in-memory `PreviewLibrary`; `?meetings=locked`, `?meetings=empty`, `?meetings=models-ready`), strings in English and Spanish.
- Dependency: `@tiptap/core`, `@tiptap/pm`, `@tiptap/starter-kit` 3.35.1 (vanilla `Editor`, StarterKit with heading, code, quote, ordered list and strike off, a custom inline `source` node, `injectCSS: false`, styles in `meeting-document.css`).

### Sources followed

- Tiptap docs (Context7, `/ueberdosis/tiptap-docs`): vanilla JavaScript install, StarterKit configuration, a custom inline atom node with attributes, `getJSON` and `setContent`.
- EmbeddingGemma model card (query `task: search result | query: ...`, document `title: ... | text: ...`), llama.cpp `examples/embedding` and the `llama-cpp-2` embedding context (mean pooling from the GGUF).
- AGENTS.md shared components: `disclosure`, `.collapse`, `.popover`, `.tip` (through `tipped`). `mountWindow` is not used: the menu and the filters are popovers.

### Verified by

- `cargo test --manifest-path src-tauri/Cargo.toml`: all pass, with the real tests that skip without models. New: vault edits (the edited summary and items survive a restart and a later model summary, reset, items follow the model until edited, folders go back to Recientes, keep only the summary keeps the edits), folder tree validation, Markdown export (model summary, edited summary without markers), the dispatch list of Local-only requests, search unit tests (tokenizer, BM25, fusion, digest invalidation, summary-only leaves no transcript vector, lock clears the corpus). One test of S2 (`a_device_that_cannot_open_audio_...`) failed once under the load of the whole suite because it read the library before the recorder deleted its empty meeting; it now waits for that.
- **Real search run** (`cargo test ... real_tests -- --nocapture`, Apple M2 Max): 50 sample meetings in a test vault (114 passages), real helper, real model. 15 paraphrase queries in Spanish and English: all 15 in the top 3 (12 first, 2 second, 1 third). Words only: 7 of 15 in the top 3, 6 never found. Hash check of the model through its descriptor 0.9 s, indexing 50 meetings 1.8 s (about 16 ms a passage), a query 7 ms warm (115 ms with the helper loading). A query about nothing returns nothing.
- `npm run build` green. `npm run check:platform` exit 0 (no count raised).
- Browser preview (Chromium) and WebKit (Playwright `webkit` 2359): the dashboard, the document with the transcript panel and a source quote, the menu with an in-place question, search, filters, folder create and drag, the lock screen, Spanish and dark mode. No console errors. An edit of a summary item came back after leaving and opening the meeting.

### Not verified

- Everything with the real app: `unlockMeetings` with Touch ID on this screen, the unlock after a lock, `vaultKeyMissing` recovery with real words, the save dialog of `exportMeeting` and the pasteboard of `copyMeeting` (the code ran only in unit tests and the preview), the first search with a real download of the 333 MB model over the network (the same code path as the other models), and a library of hundreds of meetings (the word index is built from every decrypted meeting at the first search after an unlock).
- A window that controls another device: the library is written read-only there (no folder edits, no drag, no menu, editors not editable), but it was not exercised (`?remote=`). `getMeetingsState` is Local-only, so the lock screen there comes from the error of `listMeetings`.
- Monterey WebKit (the layout uses flex wrap, sticky and `color-mix`, as the rest of the app does).
- Dragging with a trackpad and a touch screen: the pointer drag was driven with a synthetic mouse.

### Open items

- **Export is Markdown only.** The story says Markdown and PDF. A PDF needs a print path that no platform trait has yet.
- **Notes are plain text** (as in the live view), not rich text: they are stored as bytes of text and the live view writes the same record.
- **The date of a meeting is read only**, and the dot for voices without a name is a plain dot (`waiting`): S7 adds the count and the popover.
- **S7 slots**: the quote of a source marker calls `host.pictures(meeting, segments)` (`meeting-document.ts`) and shows what it returns; the transcript lines carry `data-segment`. S7 fills both.
- The pause lines of S4 are still not in the transcript.
- Tiptap makes the main bundle 280 kB larger; `meeting-editor.ts` could load on first use with a dynamic import if the start time matters.
- The summary that the person edits stays when the model writes a new final one (its record is separate); the document shows the model's again only after "Rehacer el resumen".
- The vault locking while the person types loses at most the last 1.2 s of text (the save needs the vault open): the page is wiped on lock.

## S7. Shared screens and speaker names

Commits: `feat: keep shared screens and name the voices` (backend, helper and views, split as listed at the end of this section).

### Built

Helper (`src-tauri/native/capture/Screen.swift`, `main.swift`): the capture helper has a second mode, `meeting-capture-helper --screen` (same binary, same frames, no new program). It finds the meeting window by its id (ScreenCaptureKit `SCShareableContent`, followed every 2 s), watches it with an `SCStream` at 1 fps on the window alone (`desktopIndependentWindow`, so no other window and not Lazy Worker's own are in it), and does one `SCScreenshotManager` shot for a name reading. It reads faces and rectangles of the size of a tile (Vision `VNDetectFaceRectanglesRequest`, `VNDetectRectanglesRequest`), lines of text with their places (`VNRecognizeTextRequest`, `.fast` for frames, `.accurate` for names) and, for a name, the tile that Zoom (green) or Meet (blue) marks with a thin border (long runs of that hue that meet; a filled button is thick and is left out). It decides nothing: it sends a description (kind 3, JSON of numbers and text) and keeps only the latest changed frame in memory. `keep` makes the cut of that frame (cropping, RGBA, kind 4, up to 4096 by 2304 pixels) and drops the frame; a reading for a name is dropped as soon as it is read. A window is taken by its bundle and title (Zoom: "meeting", "webinar"; a browser: a page titled "Meet - ..."), and the title never leaves the helper. The permission is checked at `watch` (`CGPreflightScreenCaptureAccess`); without it the helper asks the system once (`CGRequestScreenCaptureAccess`) and says `denied`.

Rust (`src-tauri/src/`):
- `platform/meeting_screen.rs` (trait `MeetingScreen::open` giving a `ScreenSession`; domain types `Rect`, `Layout`, `Text`, `Look`, `Picture`, `Command::{Watch, Read, Keep, Stop}`, `Event`, `Message`), `platform/macos/meeting_screen.rs` (spawns the helper with `--screen`, parses the frames, tested), `unsupported/`, `fake/meeting_screen.rs` (a scripted window and the commands it got). `System::meeting_screen`.
- `meetings/screens/rule.rs`: the one rule. `decide(&Look) -> Keep(area) | Drop(Unchanged | Faces | Gallery | MeetingApp | Doubtful)`. It drops a frame that changed less than `MIN_CHANGE` (0.015 of the grid, as p5), one that says the person at this device shares ("You are screen sharing", "Estás compartiendo", "Dejar de compartir"...), one with a face in the shared area, three tiles of one size (a gallery), two controls of the meeting program in the area, and one with too little text (under 8 words and 1.2 % of the area). A strip of faces along one edge (at most 38 % of the window) is cut away, and so are the program's controls at the top and the bottom (per layout; a browser also loses its tab strip). A frame in doubt is dropped.
- `meetings/screens/reading.rs`: `highlighted_name(&Look)` (the label in the lower part of the marked tile, never "(me)", "You", "Muted", a role after " - ", only Zoom and Meet) and `clean_name`.
- `meetings/screens/picture.rs`: lossless WebP (`image-webp` 0.2.4, pure Rust, the image-rs encoder). `meetings/screens/protocol.rs`: the `meeting-picture` scheme (`respond(vault, window, path)`: the main window only, `Cache-Control: no-store`, `nosniff`, every refusal also `no-store`, a locked vault answers 404). Registered in `main.rs` with `register_asynchronous_uri_scheme_protocol`; `tauri.conf.json` `img-src` gains `meeting-picture:` and nothing else.
- `meetings/screens/mod.rs`: `Screens`, one thread that follows `Recorder::watching()` (new: a recording that is not paused, its programs, `KnownApp::shares`, the meeting clock). It opens a session when a recording runs with "Pantallas compartidas" or "Proponer nombres de voces" on, sends the cut command only for a frame that `decide` kept, turns each cut into WebP and `Vault::put_picture`, emits `meeting-picture` to the panel, and sends a `Read` every 4 s while `Naming::wants_names`. A missing permission or a failed helper says so once through `Host::warn` (`meetingsScreenDenied`, `meetingScreenFailed`; texts in `notifications.rs` and `messages.ts`); the recording goes on.
- `meetings/naming/vote.rs`: p8's rule as pure functions: `norm`, `key` (first word plus 3 letters of the second, so "Laura Mén..." votes with "Laura Méndez"), `same`, `tally(sightings, turns)` (a sighting is a vote for the voice whose phrase holds the moment, within 600 ms; a moment between two voices is nobody's), `propose` (60 % of the votes and at least 3; a rejected name is out; a name that no tile showed whole is not proposed).
- `meetings/naming/mod.rs`: `Naming`. Sightings come from `Screens`, phrases from the transcript events (`naming.heard`, wired in `main.rs` next to the summaries). It stores `Voices` (new record `VOICES`, `records.rs`): `names`, `known`, `rejected`, `merged`, `proposals` (with the program). `name` (the person's yes or a typed name; the same name on two voices merges them and rewrites the phrases of the second with the first; adds the name to `Meta.people`; sets `Meta.unnamed` and `waiting`), `reject`, `alias` (used by the transcription writer for a merged voice that is still heard), `voice_heard` (a voice with 6 s of speech that sounds like a known voice, cosine 0.6 with a margin of 0.05 over the second, takes its name), `finish` (at the transcription's `done`), `known`, `rename_known`, `delete_known`. A named voice is learned (`learn`): its voiceprint, averaged with the merged ones and with what that name already had, goes to the known voices of the library.
- Vault: `Vault::{put_voices, voices, edit_meta, delete_known_voice}`; `Meeting.voices` (`VoicesView`: names, voices that took a known name, proposals still waiting); `PictureInfo` has `width` and `height`; `Meta.unnamed` and `Item.unnamed`. Deleting a known voice rewrites the library's records (a new key for the library, the voice records left out, the others appended again), so the deleted voice is not in the file.
- `meetings/recorder.rs`: the end of a recording now writes only the length (`edit_meta`), so what naming and the summary wrote to the properties meanwhile is not overwritten.
- Requests: `listMeetingVoices`, `renameMeetingVoice`, `deleteMeetingVoice`, `nameMeetingSpeaker` are real, new `rejectMeetingName { meeting, voice }`; all Local-only (declared in `dispatch.rs`, `src/remote.ts`, and the test). `getMeetingLive` also carries `voices` and `pictures`. Events `meeting-voices` (panel and floating window) and `meeting-picture` (panel).
- Names reach the summary engine through `summary::prompt::line(segment, names)` (the characters of the line format taken out), the Markdown export, the people of the meeting and, through the prompt, the owner of the pending items.

Webview (`src/`):
- `meeting-voices.ts` and `.css`: the popover of mockup 03 (`mountVoicePopover`: "¿Es Laura Méndez?", the proof as text, two things the voice said, Sí / No / Otro nombre, a typed name when there is no proposal, "No se guardan imágenes"), `quotesOf`, the shared large-picture window (`pictureViewer`, in `index.html`). `meeting-known-voices.ts`: the "Administrar" window of Voces conocidas (rename; delete asks in place; text only).
- `meeting-live.ts`: `LiveModel` has `names`, `proposals` and `pictures` (from `getMeetingLive` and the two events); `transcriptDrawer` draws a voice without a name with a dashed outline (a button when the page can name it), and a picture between the turns at its moment with "Pantalla compartida · 12:38" (click to see it large). The floating window shows names but never pictures, proposals or the popover. `meeting-view.ts` (live view) and `meeting-document.ts` (past meeting: transcript panel; the quote of a source marker now shows up to two pictures that were on show when the cited lines were said, `picturesOf`) use them. The library tip says "2 voces sin nombre". Strings in English and Spanish; sample data for the preview in `meeting-library-sample.ts` and `meeting-bridge.ts`.
- Fix of a hole of S6: `mountLiveView().root` was never put in the page by the library, so "En curso" showed nothing. It is now a child of `lib-main` (`meeting-library.ts`).

### Sources followed

- `poc/meetings/p5-capture` (window capture by id on change, grid score at 0.015, 1 fps) and `p8-speaker-names` (vote key, 60 % and 3 votes, frames every few seconds inside long turns, Zoom and Meet only, no proposal when unsure). Vision requests as documented by Apple (`VNDetectFaceRectanglesRequest`, `VNRecognizeTextRequest`, `VNDetectRectanglesRequest`; boxes with a bottom-left origin), ScreenCaptureKit (`SCContentFilter(desktopIndependentWindow:)`, `SCStreamConfiguration.minimumFrameInterval`, `SCScreenshotManager.captureImage`), Tauri 2 `register_asynchronous_uri_scheme_protocol`, and the `image-webp` crate (`WebPEncoder`, `WebPDecoder`).
- p8 used Gemma E4B to read the highlight. S7 reads it with Vision text and the border's color, as the stage asked, so no model runs on a frame.

### Verified by

- `cargo test --manifest-path src-tauri/Cargo.toml`: 953 pass. New: the selection rule on fixtures (a slide kept and cut without the controls; a frame that did not change; a face in the area; strips of faces on the right and on the top cut away; faces spread over the window; camera tiles without faces; the meeting app shared, and the "you are sharing" banner in English and Spanish; a slide that names one control in a sentence stays a slide; no content, a sliver; a browser's tab strip left out); the WebP round trip (lossless, size, bad input); the `meeting-picture` scheme (no-store and nosniff on every answer, only the main window, bad paths, a locked vault) and a scan of every file of the vault folder (no WebP header, no picture bytes, no pixels in the clear); the watcher end to end with the fake window (one picture at its moment and its event, the frames with a face, the app or no change never cut, names as votes with no picture, both settings off never opens the window, a missing permission said once, a stop ends the watch); the helper frames (events, look limits, pictures, unknown and over-long frames, commands); the voting rule (cut names, 3 votes and 60 %, a no, moments between two voices, labels that name the same person) and the **truth of p8's Zoom sample** (`poc/meetings/p8-speaker-names/truth/zoom.json`: its 30 sampled turns and who spoke them, with p8's measured errors (one wrong frame, five with no name, labels cut) and a second voice for two of the six people: every proposal is the right person, and 4 or more speakers are named); naming against a real vault (a proposal from sightings, a yes names the voice and the people and counts the voices that wait, a no, bad names, two voices with one name become one and the phrases are rewritten, a known voice names a later voice and a short or named voice is left alone, rename and delete of known voices with nothing of the sound in the list, the end of a meeting keeps the proposals).
- `npm run build` green; `npm run check:platform` exit 0 (no count raised).
- The Swift analysis on synthetic windows (no permission is asked, no window of the user is read): a Zoom-like gallery drawn with CoreGraphics gave every name through Vision `.accurate`, the marked tile at x 0.344, y 0.083, w 0.297, h 0.389 (the drawn tile: 0.34, 0.083, 0.30, 0.39) and no tile for a filled green button or for the Meet color; a slide gave its four lines and no face or tile; the grid score is 0.0 for the same slide and 0.055 for another one (above `MIN_CHANGE`). The helper runs in `--screen` mode and quits cleanly.
- Browser preview (Chromium): the document with the transcript panel (voice "Person 2" dashed, the popover as in mockup 03, "Sí" names it and the lines show the name, the picture at 0:30, the large picture window), the quote of a source marker with its two lines and the picture, Settings > General > Known voices > Manage (list, delete asks in place), the live view during the sample recording (a slide arrives at 0:12, voices without a name dashed).

### Not verified

- **The check on public recordings is owed to the device run**: the selection rule and the name reading have not seen a real Zoom, Meet or Teams window. The rule is tested on descriptions I wrote, and Vision and the border detector on drawn windows. Still to do on the device, with the public recordings of p8 played in a real Zoom and Meet window, with a share and with a share of the call itself: that no frame with a face or a participant strip is kept, that a share of the meeting app is dropped, that the area cut is right for each layout (the margins of `rule::chrome` are guesses: Zoom 6 % and 10 %, a browser 12 % and 12 %), that the border colors (`isMark`: Zoom hue 100-150, Meet 200-232) match the current apps, that the names read are right (p8 measured 92 % of speech time named with 0 wrong proposals when a model read the frames; this reader has no such measurement), and the cost (Vision `.accurate` every 4 s while a voice has no name; frames at 1 fps with `.fast` text).
- Screen Recording on a real device: the prompt, the denied banner, whether `CGRequestScreenCaptureAccess` of a sidecar is attributed to Lazy Worker or to the helper, and a grant after an update (p5: an ad-hoc signature does not hold the grant).
- Webex, Slack and any other program are not watched. Teams is watched since 2026-11-30 (see "Teams, Meet and Zoom, app and web"): its call window is told apart from its chat by title, its stage is cut strictly, and its speaker label is read by its indigo ring.
- The cost of the lossless WebP of a 2880-pixel window on the device (the encoder runs on the thread of the watcher; a frame is kept at most once every second or two).
- A library of hundreds of pictures: `read` returns only the infos, and the bytes load one by one through the scheme.

### Open items

- **Pictures under each summary item** are shown in the quote of its source marker (`picturesOf`), not as thumbnails under the item inside the Tiptap editor. A thumbnail row needs a decoration widget in `meeting-editor.ts`.
- The line "Laura comparte su pantalla" of the story has no name: the picture says "Pantalla compartida · 12:38". The name of the sharer is not read (it would need text that changes with the program and its language).
- Names are counted by time (sightings against phrases), not by turn. A speaker with only short turns never reaches 3 votes (as p8). The person at this device is "Tú" and has no voice here.
- Known voices match at 0.6 with a margin of 0.05: a first guess from the proofs of concept (the match inside a meeting is 0.5). Tune it on real voices.
- `meetings::transcribe::real_tests` uses the real login Keychain and fails here with `secretStoreFailed` (it builds its vault from `platform::system()`). It does not touch this stage's code. Everything else in `cargo test` passes.
- Rejecting a name for a voice of a meeting that already ended cannot suggest the next best name (the sightings are gone); the person types it.
- S8 must sign the capture helper after bundling, as for the other helpers. Screen Recording needs no entitlement, but the helper's identity must stay stable for the grant to hold.

## S8. Privacy, polish and release

Commits: `test: keep the real transcription test off the login Keychain`, `build: sign the Meetings helpers with their own entitlements after bundling`, and the privacy and docs commits after them (see `git log`).

### Built

- **The real test and the Keychain**: `meetings::transcribe::real_tests` builds its vault from `platform::fake::system()` and takes only the transcriber (the real sandboxed helper) from `platform::system()`. It passes with the cached models (S7's open item). AGENTS.md has the rule.
- **Release signing of the helpers** (`scripts/sign-helpers.mjs`, called by `scripts/release.mjs`, runnable by hand for a local bundle, described in `docs/development.md`): after Tauri bundles, each of `meeting-capture-helper`, `meetings-models` and `meetings-llm` is signed with `--options runtime`, its own identifier (`com.rendis.lazyworker.meeting-capture`, `.models`, `.llm`) and its own entitlements file. Then the app is signed again, without `--deep`, because its seal covers the helpers. The identity is only passed to `codesign` and is never printed. It is the same Developer ID as every release, so the privacy grants hold. The release check now requires, for each helper and each architecture: the Developer ID authority, the hardened runtime, the identifier, an embedded Info.plist (`Info.plist entries=`), and exactly these entitlements: `com.apple.security.app-sandbox` for the two model helpers, and `com.apple.security.device.audio-input` for the capture helper (new file `src-tauri/native/capture/capture.entitlements`). The check that the app and the activity helper hold no loosening entitlement stays.
  - Decision on the microphone: `device.audio-input` is a resource-access entitlement. Apple lists it with the resource access entitlements (camera, location, microphone), not with the runtime exceptions (JIT, unsigned memory, DYLD variables, library validation), so it does not loosen the hardened runtime. It is on the helper that reads the microphone, not on the app. The usage texts (`NSMicrophoneUsageDescription`, `NSAudioCaptureUsageDescription`) are in the app's `Info.plist` and in the embedded plist of the capture helper since S2, in English. Screen Recording has no entitlement and no usage key.
- **Retention** ("Keep transcripts"): `Vault::expire(retention, now)` keeps only the summary of one meeting older than 7 or 30 days (counted from its end), by the same erase and key rotation as "keep only the summary". `main.rs` calls it once a minute. It never opens a locked vault (so it never asks for Touch ID by itself), never runs while a recording holds the vault, and skips a meeting with no summary (nothing would be left of it). Before this the setting was saved and applied nowhere.
- **Touch ID gate**: end to end since S1 (`unlock(require_touch_id)` in the library requests, the recorder and the recovery phrase; `tick` locks on screen lock or idle; with the setting off the vault opens by itself). The retention above was the missing part.
- **Leak checks**: the p3 marker method has been in `cargo test` since S1 (`nothing_of_a_meeting_reaches_the_disk_in_plain`, with a positive control). The p7 WebKit method is `npm run check:leak`. It needs Playwright, so it cannot be in `cargo test`; it is in the check list of `docs/development.md` with how to point it at Playwright.
- **Docs**: README card (no poster yet), the "What each tool can do" lines and the consent disclaimer; a "Meetings" section in the user guide with the same disclaimer; `src/changelog.ts` entry `0.10.0` in English and Spanish with `tool: "meetings"`; `docs/development.md` (signing, check list); three AGENTS.md lines (signing, tests and the Keychain, retention).

### Sources followed

- Apple, hardened runtime and resource access entitlements (`com.apple.security.device.audio-input`); `codesign(1)` (`--options runtime`, `-i`, `--entitlements`). Tauri 2 signs each `externalBin` again with the identity and no entitlements, which is why the release signs them afterwards.
- `poc/meetings/p3-vault` and `p7-webview` for the two leak methods.

### Verified by

- `cargo test --manifest-path src-tauri/Cargo.toml`: 955 passed, 0 failed, 6 ignored (by hand). The four `real_tests` ran and did not skip (the cached models are present): real Whisper and voices, the local Gemma summary, and the search model. New test: `old_transcripts_go_after_the_time_the_person_chose_and_the_summary_stays`.
- `npm run build` green. `npm run check:platform` exit 0, no count raised.
- `npm run check:leak` in WebKit (Playwright 1.64 with webkit-2359): the page and its storage held no marker, and the control run found its marker once. `ok`.
- Signing on a mock app that holds the real built helpers (`src-tauri/binaries`): signed as Tauri does (no entitlements), then `node scripts/sign-helpers.mjs` (ad hoc). `codesign -d --entitlements` shows exactly `device.audio-input` on the capture helper and `app-sandbox` on the two others. Flags `adhoc,runtime`, the three identifiers, `Info.plist entries=` kept, and `codesign --verify --deep --strict` on the app passes. The signed `meetings-llm` and `meetings-models` start under the hardened runtime and the sandbox (Metal initializes). A first run showed that a path with spaces breaks `import.meta.url === file://argv`, so the script uses `pathToFileURL`.
- A real bundle, `npm run tauri -- build --bundles app` (release profile, ad-hoc identity, Apple silicon, 60.7 MiB). As Tauri leaves it, none of the three helpers has an entitlement (confirmed: `codesign -d --entitlements` is empty; flags `adhoc,runtime`, identifiers kept). After `node scripts/sign-helpers.mjs` on a copy: `device.audio-input` on `meeting-capture-helper`, `app-sandbox` on `meetings-models` and `meetings-llm`, nothing on `lazy-worker` and `activity-helper`, and `codesign --verify --deep --strict` passes. This proves the problem and the fix on the real bundle.

### Not verified

- `npm run release -- --dry-run`: it stops at its checks, because this machine has no `.release.local.json` (the signing identity, the notary profile and the updater key are the owner's). The new helper block of the release check was read and syntax-checked (`node --check`), and its pieces (`Authority`, `runtime`, `Identifier=`, `Info.plist entries=`, the entitlement list) were run by hand on the mock app, but the release path itself, Developer ID signing, notarization of an app with the three helpers, and Gatekeeper on it did not run. Run the dry run once on the release Mac before the first release with Meetings.
- A release build on the device: that the microphone works under the hardened runtime with the helper's entitlement and the app without one (the attribution of the prompt to the app is expected, but unseen), and that the sandboxed helpers run after the Developer ID signature.
- The Intel bundle (the helpers are stubs and the capture helper is never started).
- The retention on a real library of hundreds of meetings (each expiry rewrites the file; one meeting a minute at most).

### Review fixes

- A remote reader no longer sees the meeting that records: `GetMeeting` answers `meetingRecording` for it, and `ListMeetings` and `SearchMeetings` leave it out (`meetings::run` takes the origin from `dispatch`). The person at the device is unaffected. A zero-filled vault tail (power loss) is cut like a torn tail (`Container::scan`); a damaged record in the middle still refuses.

### Open items

- **Clip and poster of Meetings: done.** The clay workshop has the episode (`compositions/meetings.html`, 9.4 s: Miga scribbles notes while the call goes on and the papers pile up, the Inspector ticks his clipboard; then she presses Record, a floating window fills with lines, a summary card gets three ticks). `npm run export -- meetings` wrote `docs/images/meetings.gif`, `src/assets/clips/meetings-loop.mp4` and `-poster.jpg`. They are wired into the help popover (`src/app/modules.ts`), the README card, the user guide section and the setup guide.
- **No sidebar `section` for Meetings.** None of the two sections fits (Awake, AI). A section with one tool would rename its sidebar entry and show a one-tab bar, so Tools files Meetings under "Other". Add a section when a second tool joins it.
- **PDF export: out of version 1** (owner, 2026-12-03). Export is Markdown only. A later PDF needs a native call (`WKWebView.createPDF`) behind a platform trait, because Tauri has no print API.
- The setup guide (`index.html`, tools step) shows a Meetings card with its clip and Quick start switch: done.
- Earlier open items, state on 2026-12-03: done — Silero VAD replaced the energy gate (model helper `main.rs`), voice clustering uses pyannote 3.1's published threshold (no tuning, by rule), and a paused or broken download resumes from its `.part` (`models.rs` `pause`, `resume`). Out of version 1 by scope: notes stay plain text, and no thumbnails of pictures under summary items. The owner decided the ChatGPT header, Teams and PDF on 2026-12-03 (decisions below). Still open: every device-only check.

## State for the owner

### What is built

Meetings is a complete tool in the code, S0 to S8. In order: the section and its settings (S0); the encrypted vault with Touch ID, recovery phrase, lock and delete by key rotation (S1); audio capture of the meeting app and the microphone with echo removal, detection and the Record prompt (S2); transcription with Whisper turbo and voice separation in a sandboxed helper, models downloaded by hash (S3); the floating window and the live view (S4); the engines, summaries and sources with checked citations: ChatGPT plan, Copilot plan, provider keys, custom service, and Gemma 4 E4B local in a second sandboxed helper (S5); the library, search by meaning and words, the document editor, folders, tags and export (S6); shared screens (kept only when they show shared content) and voice names (S7); retention, release signing of the three helpers, leak checks and the docs (S8).

### What is verified

On the development Mac (Apple M2 Max, macOS 26.6.2), by tests: the vault (kill, leak markers, delete, rotation, retention, recovery), the capture protocol and pipeline with fakes, the chunker, the voice book, a real end to end transcription with the real helper and models (WER 0.0 % on the public clips, RTF 0.05 to 0.15), a real summary and a real search with the cached models, the engines against fake servers, detection rules, the window rules for shared screens, access of every request, and the WebKit leak check. `npm run build`, `cargo test` (955 tests), `npm run check:platform` and `npm run check:leak` are green. The signing of the helpers was verified on a mock bundle. Nothing was checked with a real call, a real service or a real person.

### Device test list (the M3, 16 GB, macOS 26), in this order

1. **Build and install.** `npm run tauri -- build --bundles app`, then `node scripts/sign-helpers.mjs "<the .app>"`, copy the app to a test place, and open it with `open`. Check `codesign -d --entitlements - --xml` on the three helpers (expected entitlements above). Open Meetings: it must not say "not available".
2. **Models.** Settings, Intelligence: download the transcription (1.7 GB) and watch the percent. Quit during a download and start again (no resume: it starts over). Open the search tab: the search model downloads (333 MB). Check that `<config>/models` holds the files and that the app, not the helper, did the downloading (Little Snitch or `nettop`: the helpers must have no connection at all).
3. **Permissions.** Press Record the first time. Expected prompts: microphone, then audio of the app. Check the wording is readable. Deny each once and read the banner; then allow. Screen Recording: only when you turn on Shared screens or Suggest voice names. Accessibility: only for Hide when the screen is recorded.
4. **First meeting, headphones on.** Join a call with a colleague or a second device in Zoom. Press Record. Check both voices in the transcript, "You" for you, no echo text, the floating window in each mode and size, no focus stolen from Zoom, Mark, Pause (the line says "Pause · n min"), Stop, "Meeting saved". Open it from the library: summary, sources hover and open the lines.
5. **First meeting, no headphones** (speakers and the built-in microphone). Same call. The other person's words must not appear twice (once as "You"). Note any echo that gets through, and how the double-talk behaves (S2 says half of a near-end voice can be cut).
6. **Zoom, Meet in Chrome and Teams.** Turn on detection with the power button. Start each call. Zoom and Teams: the notice "is using the microphone" with Record and Not now, no meeting content in it, it closes by itself after 20 s. Meet in Chrome: the notice adds that all the audio of Chrome is heard. A YouTube video must never ask. Record automatically: the call starts without a notice. Check the bundle ids the code guessed (Teams, Webex, Safari).
7. **AirPods.** Start a call on the speakers, then connect AirPods in the middle. Check the meeting audio rebuilds (a gap may be marked), the microphone follows the AirPods, and the transcript goes on. Repeat disconnecting them. Close the lid with the built-in microphone: the banner must say your voice is not heard.
8. **Shared screen.** Turn on Shared screens (Screen Recording prompt). In Zoom, Meet and Teams, have someone share slides, then share a window of the call itself, then show only faces (gallery). Expected: pictures of slides only, cut to the area, new ones when the slide changes; nothing for faces, the gallery or a share of the meeting app. Open the quote of a summary item from that moment: its picture shows. Check the margins and the border colors of the share (they are guesses).
9. **Names.** With Suggest voice names on, have two people speak in Zoom, Meet and Teams. After a minute a voice should ask "Is it <name>?" with the proof. Try Yes, No and Other name, and merge two voices. In Teams also check the items of "Teams, Meet and Zoom, app and web" (titles, ring hue, label, side pane). Check that a named voice is known in the next meeting.
10. **Engines.** One by one, on a meeting you can read: ChatGPT sign-in (device code, then the summary), OpenRouter with a key (the model list loads after the key is checked), Gemma local (download 8 GB, then a summary with Wi-Fi off), and the fallback switch (turn the Wi-Fi off with a cloud engine chosen). Copilot only after the GitHub App exists (below). Check that every item's sources open the right lines, and that nothing of the meeting appears on disk outside the vault: pick a unique word, speak it, then `grep -r` it in `~/Library/Application Support/<config>`, `/tmp`, `~/Library/Caches`, `~/Library/Containers/com.rendis.lazyworker.*` (the helpers' shader caches are expected, with no text).
11. **Memory on 16 GB.** Gemma local as the engine, Zoom with video, Chrome with 10 tabs and a 30-minute call. Watch Activity Monitor: memory pressure must stay green or yellow, the summary pass takes 6 to 7 seconds, and transcription must keep up (the helper's `behind` state shows in the view).
12. **Privacy.** Touch ID on: quit, open, the library is locked and asks. Lock the screen: the vault locks. After 10 minutes idle with that setting. During a recording it must not lock. Create the recovery phrase, then delete the Keychain item `vault-key` of the app, open Meetings, and recover with the 24 words. Keep transcripts at 7 days: change a meeting's date or wait, unlock, wait a minute: the transcript and pictures of old meetings must be gone and the summary kept. Start a screen recording with QuickTime: Meetings must cover itself (the first frames may show). Share your screen in Zoom: the floating window hides.
13. **Another device.** Pair a second device. Give it the Meetings permission and read a meeting list; without it the read must be refused. It must never show a live transcript or start a recording.
14. **Release.** On the Mac that holds the release identity: `npm run release -- --dry-run`, then check that Gatekeeper accepts the app and that the helpers keep their entitlements after notarization. Repeat steps 3 and 4 on that build (the microphone under the hardened runtime is the one thing only this build shows).
15. **A second Apple silicon device**, then an Intel Mac (Meetings must say it is not available) and macOS 13 if one exists.

### Decisions of the owner

1. **ChatGPT client header.** Decided 2026-12-03: version 1 uses the ChatGPT plan, with the header of LiteLLM's documented flow (`originator: codex_cli_rs`, the Codex user agent), the one known to work. Step 10 checks it. If the backend refuses it, the plan stays off until a header that works.
2. **Copilot GitHub App.** Register a GitHub App for Lazy Worker, not an OAuth App (device flow on, organization permission "Copilot Requests" read-only, token expiry on; its 8-hour tokens renew by themselves) and put its client id in `COPILOT_CLIENT_ID` (`src-tauri/src/meetings/engine/plans.rs`). Until then Copilot shows "Needs setup". An organization account needs the app approved there. **Superseded 2026-12-15:** no app to register; Copilot signs in with LiteLLM's default client (`COPILOT_CLIENT_ID`, integration `vscode-chat`). The GitHub App that LiteLLM's page describes is only for a custom client id.
3. **Teams support.** Done in code (2026-11-30): detection, voices told apart and known voices as in every program, its call window, stage and speaker label read. Only the device checks of steps 8 and 9 remain.
4. **PDF export.** Decided 2026-12-03: out of version 1.
5. **The clip.** Done (README poster, help popover, user guide, setup guide card).
6. **The release number.** The changelog entry is `0.10.0` (a new tool). Change it if the release is numbered otherwise: the release command stops without an entry for its version.
7. **A line of consent in the app.** Done (the safest choice): the help popover of Meetings and the first step of its first use (Permisos) say to tell the others and ask for consent where the law requires it.

## Review against official sources (2026-11-30)

Six read-only reviews compared each area with the official docs and reference implementations (Apple docs, crate docs and source, LiteLLM, Codex CLI, GitHub docs, whisper.cpp, sherpa-onnx, llama.cpp, Tauri, Tiptap). Six fixers then gave every finding an outcome. The entries below are their logs: fixed, not changed with the reason, device check, or skipped.

### Audio capture and echo

#### Fix log: audio capture and echo (commit 4f4e106)

Sources: Apple docs could not be read (JS pages); Apple claims rest on the review's memory notes. Crate source of webrtc-audio-processing 2.1.0 was read for the panic on frame length.

- C1 fixed. `Session` keeps a generation, bumped by `stop` and `capture`; a late answer of the microphone prompt starts nothing (`main.swift`).
- C2 fixed. A denied microphone no longer blocks the tap: the helper sends `microphoneDenied` and still taps "Others" (the tap has its own permission, `NSAudioCaptureUsageDescription`).
- C3 fixed in the app, device check needed. The recorder (`Hearing` in `recorder.rs`) warns `meetingsAudioSilent` when the program of the meeting has output running and the meeting channel stayed at exact zero for 20 s. The first sound clears the warning. The text says "if you can hear it" and never claims a denial. New request `openMeetingAudioSettings` (Local-only, `MeetingAudio::open_permission_settings`) and an "Open settings" button in both live views, shown for this warning only. Device check: that denied System Audio Recording really gives zeros, and that `Privacy_AudioCapture` opens the right pane (macOS has no public list of anchors; an unknown one still opens Privacy & Security).
- C4 hardened, device check needed. The silence rebuild backs off (1.5 s, doubling to 30 s) and returns to 1.5 s once audio arrives, so an idle target cannot loop. Whether the IOProc runs for an idle target is still a device check (Zoom idle 30 s).
- C5 fixed. The aggregate, the listener and the route all use `DefaultOutputDevice`.
- C6 fixed. `Watch` removes its listener (`stop`); `lastAudio` and a heard flag sit behind a lock.
- C7 fixed (kept conservative). Bluetooth no longer counts as headphones by transport. Headphones are the jack of the Mac or a name with headphone/headset/airpods/buds (names with speaker/soundbar/homepod never). When unsure the canceller stays on.
- C8 fixed. `EchoCanceller::process(far, near, cancel)`: the engine hears both channels on every frame, works on a copy, and the cleaned frame is used only when `cancel`.
- C9 fixed. A wrong length returns early (no panic); the engine works on a copy so a refused frame stays whole; 100 refusals in a row make `failed()` true and the recorder warns `meetingsEchoFailed` once (also when `Aec3::new` fails). Tests added.
- C10 not changed, device check. Safari matching by `com.apple.WebKit.GPU` and the Firefox helper id (`org.mozilla.plugincontainer`) need the `processes` event of a real Safari and Firefox call. No documented API links a GPU process to its app.
- C11 fixed. A recording that a program started ends only when that program has neither input nor output (`detect::has_audio`) for 30 s; a gone process counts as idle. Test added. Side effect: a browser that plays other sound after the call keeps the recording open until it stops.
- C12 skipped. The 1 Hz poll costs little; per-process listeners need adding and removing as the list changes, which is more code than the gain.
- C13 fixed. `To16k` keeps its formats and buffers between calls. Stereo mixdown stays (the tap is a stereo mixdown).
- C14 not changed, as the review says (no bug).
- C15 fixed. Microphone rebuilds are coalesced over 300 ms (`Microphone.again`) and the `rebuilt` event goes out only when it runs.
- C16 partly fixed. `tick` re-reads the targets for the global scope too. Excluding child processes by parent pid was skipped: WebKit XPC helpers have launchd as parent, so the parent pid does not say whose they are.
- C17 not changed. `platform/macos/meetings.rs` already answers `Reason::SystemVersion` (needs 14.2, tested) and the tool shows "This device cannot follow meetings" there.
- C18 fixed with a different threshold. After a hole of 1 s or more on either lane the pipeline calls `EchoCanceller::reset` (the engine is built again, since the crate has no reset). The review said 200 ms; a reset after every short hole could break convergence if the tap sends nothing while the meeting is quiet (C4), so 1 s. Tests added (reset on a long hole only, headphones still feed the far end).

Checks: `cargo test` 975 passed, `npm run build` ok, `npm run check:platform` ok, `swiftc -typecheck -target arm64-apple-macosx14.2 main.swift Screen.swift` clean.

Device checks: C3 (denied permission gives zeros; pane anchor), C4 (idle target does not rebuild-loop), C10 (Safari and Firefox bundle ids), C15 (Bluetooth connect during a call does not flood `rebuilt`), C7 (a Bluetooth speaker with the microphone on speakers keeps echo cancelling).


### Vault

#### Review fixes: vault, keys, unlock, retention (commit 2721c5f)

- V1 fixed. `keep_only_summary` rotates first, then appends the META with `summary_only`. A failure leaves a meeting that `expire` retries. Tests: `a_keep_only_summary_that_failed_before_the_rewrite...`.
- V2 fixed. `sync_dir` uses `platform::sync(dir, durable)` (F_FULLFSYNC, as SQLite does). Order is unchanged and documented: new file F_FULLFSYNC, rename, directory F_FULLFSYNC, then the Keychain. `KEY_NAME` (old key) stays until the new file is durable; `NEXT_NAME` holds the new key before the write. Device check: a real power-loss test is not possible here.
- V3 fixed. After the rename `Container::rewrite` swaps file and key at once and marks itself broken until the directory sync and the scan pass. `Vault::with` closes a broken container (vault locks, search index cleared); the next unlock reopens from disk with `KEY_NAME` or `NEXT_NAME`. A failing Keychain promotion in `rotate` marks it broken too. Test: `a_failure_after_the_rename_closes_the_vault...`.
- V4 fixed (recovery path). A damaged middle record no longer fails unlock: the container opens the records before the damage read-only (`is_damaged`, writes and rewrite give `vaultReadOnly`), nothing is deleted, `VaultState.damaged` is set, `finish` skips a meeting whose META or the folders cannot be read. Messages `vaultReadOnly` (EN/ES). No repair tool: the file is kept as it is. Open item: no UI banner for `damaged`; the person sees the message on the first write.
- V5 not changed in behavior (decision): deleting a transcript that has no summary is data loss; retention only runs on an unlocked vault. The Settings note now says so (`meetingsRetentionNote`, EN/ES). Owner may prefer option A (delete or mark after the limit).
- V6 documented limitation, no code. TN3137: the data protection keychain (access groups) needs entitlements authorized by a provisioning profile, which a Developer ID app does not ship; the file-based keychain uses SecAccess lists, not Touch ID. Recorded in `platform/macos/secrets.rs`. Touch ID guards the app, not the key at rest. A SecAccess limited to this app is a possible hardening (the `security-framework` crate does not expose it); device check.
- V7 fixed. `Rewrite.supersede` (`records::REPLACED`) keeps only the newest record of META, SUMMARY, SUMMARY_DOC, NOTES, MARKS, VOICES, EMBEDDINGS, FOLDERS in every rewrite (also keep-only-summary and delete). `Vault::maintain` (retention, then compaction once superseded bytes pass 2 MiB, not during a recording). Segments, pictures and voiceprints are not deduplicated (needs decoding by id). Tests: `a_rewrite_drops_old_versions...`, `old_versions_of_edited_records_are_compacted...`.
- V8 fixed. `lock`, `tick` ignore poison and clear it; `guard` wipes a poisoned state and clears the poison. Test: `a_panic_inside_the_vault...`.
- V9 fixed. A whole last record that fails authentication is damage (read-only), not a torn tail. Torn means: too short for a header, a valid header with a body past the end, an implausible-free length past the end, or a zero tail. Test: `a_whole_last_record_that_fails...`.
- V10 fixed. `scan` checks the prefix length against the authenticated `body_len`, and a length that no writer makes (not a block multiple, or over the maximum) is damage, so a flipped length bit no longer cuts the rest of the file. Residual: a flipped high bit of a middle length that stays a block multiple and passes the end of the file with a failing header still reads as torn. No rollback or chain detection (denial of service only). Tests: `a_length_that_disagrees...`, `a_length_that_no_writer_makes...`.
- V11 skipped. Optional hardening needs new objc notification code in `platform/`; the 1 s poll is acceptable.
- V12 fixed. Retention and compaction run on their own thread (`main.rs`, `Vault::maintain`, one pass at a time). `with` still holds the lock during a rewrite.
- V13 skipped. Low risk (macOS encrypts swap); a test of nested `mlock` is not observable without `mincore` tricks.
- V14 fixed. `recover` lowercases the phrase. `rotate` and `delete` refuse with `recoveryLost` (EN/ES) when the file has a phrase and the Keychain item is gone; `delete` checks before it destroys the key. Making a new phrase fixes it. `finish` ignores that error so unlock still works. Tests: `a_recovery_phrase_typed_with_capitals_works`, `a_lost_recovery_item_stops_a_new_file...`.

Verified by: `cargo test` 974 passed, `npm run build`, `npm run check:platform`.


### AI engines and plan sign-in

#### Review fixes: AI engines, plan sign-in, summaries (commit 94c3b4e)

Sources re-read 2026-11-30: GitHub "Refreshing user access tokens" (endpoint `POST https://github.com/login/oauth/access_token`, `grant_type=refresh_token`, `client_secret` not needed after a device flow, `expires_in` 28800, refresh token single use, new one in each answer); LiteLLM GitHub Copilot page ("App type: A GitHub App", permission Copilot Requests, device flow on); Anthropic structured outputs page (`output_config.format` json_schema, stable, `additionalProperties:false`, examples use `anthropic-version: 2026-10-21`); Gemini OpenAI-compat page (`reasoning_effort` values; structured output only through the SDK `parse` helper).

- M1 fixed. Copilot needs a GitHub App (confirmed by LiteLLM page and GitHub docs). `copilot_poll` keeps `expires_in` and `refresh_token`. `refresh` has a Copilot branch (`renew_copilot`: client id only, new access and refresh token saved at once, `bad_refresh_token` ends the sign-in). Constant doc and TODO now say GitHub App with the registration settings (Enable Device Flow, org permission Copilot Requests read-only, "Expire user authorization tokens" on, no callback or webhook; org owner approves on install). Name `COPILOT_CLIENT_ID` kept (it is a client id). Test: `a_copilot_token_of_a_github_app_is_renewed_before_it_ends_and_its_refresh_token_is_used_once`.
  Coordinator: the line "Register a GitHub OAuth app" in `build-log.md` still says OAuth; change it to "GitHub App" with the settings above.
- M2 fixed (cap and codes). A service gets its own bound, never below the prompt's: none for OpenAI, Gemini and OpenRouter on Chat Completions (field optional, model limit holds thoughts included); 16000 for Anthropic's own API; 8192 for every other server and for Copilot (DeepSeek chat takes at most 8192). Local model keeps 3000. `finish_reason == "length"` and `stop_reason == "max_tokens"` give the new code `meetingsEngineTruncated`; `stop_reason == "model_context_window_exceeded"` gives TooLong; the Responses stream reads `response.incomplete` (`max_output_tokens` is Truncated). EN/ES messages added.
  Not changed: no `reasoning_effort` / `output_config.effort`. The raised bound already holds the thoughts, and a per-model effort field risks a 400 on a model that does not know it. Gemini docs list `low` as valid; add it per template only if a device test shows slow or costly summaries.
- M3 fixed. `Plans::refresh(plan, rejected)` runs under one mutex; a caller that finds the access token changed returns at once (the token it used is no longer the stored one), so a single-use refresh token goes out once. `Chat` remembers the access token of its request for that check. `save` keeps the new tokens in memory first, so a Keychain failure does not lose the new refresh token. Test with 4 threads: one refresh request.
- M4 fixed. 401 alone is `KeyRejected` (renew, then SignedOut). 403 is the new `meetingsEngineForbidden` and never renews or forgets. ChatGPT refresh forgets only on 400/401 (`invalid_grant` and kin); 403 or 5xx keep the sign-in. A plan token without a refresh token that gets 401 is forgotten (revoked). Test: 403 keeps the Keychain item and makes no refresh request. Note for providers with a key: a 403 now shows Forbidden instead of "key not accepted".
- M5 fixed. Summary prompts (`summary`, `running`, `merge`) carry a JSON schema (`prompt::schema`, all keys required, absent values `null` through `anyOf`, `additionalProperties:false`). Sent as `response_format` json_schema strict for the templates openai, openrouter, gemini on Chat Completions, and as `output_config.format` for the `anthropic` template on Messages. A 400 answer repeats the call without the field. Copilot, ChatGPT backend and other servers keep the prose shape; the tolerant parser and the citation check stay. Test covers retry without the field and the Anthropic shape. Device check: that Gemini's compatible endpoint takes `response_format` json_schema on the raw payload (its page shows only the SDK `parse` helper); the fallback covers a refusal.
- L1 not changed: the body matches LiteLLM's; only a real call can show whether the backend wants `tool_choice` / `parallel_tool_calls`. Device check.
- L2 not changed: owner decision already open in the build log (honest `originator` needs a real call).
- L3 fixed. A send error, 429 or 5xx while polling the device code is a "pending" look (until the 15 minutes end) for ChatGPT and Copilot. Test: first look answers 502.
- L4 fixed in part: `X-Initiator: user` added. `x-request-id` and `x-vscode-user-agent-library-version` skipped (no uuid dependency, and no documented effect). A fixed Copilot model can still fail for a plan that lacks it: device check; listing `GET {base}/models` is a follow-up.
- L5 fixed for the `anthropic` template only: `anthropic-version: 2026-10-21` (the version in the documented structured-outputs examples; our body has no field it removes). Other Anthropic-side servers keep `2023-06-01`.
- L6 fixed. A 400 whose error `code`/`message` names the context window (`context_length_exceeded`, "context length", "prompt is too long", ...) is `TooLong`; the body is only inspected, never kept. `summary::shrinking` repeats the final and the running summary with windows half as large, down to 4000 characters. Other 400 stays Failed.
- L7 skipped: the app has no dispatch request that opens a link, and a new one (variant, access, preview) is more than this fix. Suggestion: an `OpenLink` request limited to the fixed hosts of the two sign-in pages.
- L8 fixed. When `response.completed` comes with no delta, the text is read from `response.output[*].content[*]` (`output_text`). Test added.


### Shared screens, names and signing

#### Fix log: shared screens, speaker names, release signing (+ models M1)

Commits: 79bb236 (screens, naming), 2df3d9e (build and release), c0acfef (picture protocol, Info.plist).

- S1 fixed. The helper sends `{"event":"dropped","frame":N}` on every early return of `keep` (`Screen.swift`); new `Event::Dropped` (platform trait, macOS adapter, test); `screens/mod.rs` clears `keeping` on it and also after `KEEP_WAIT` (5 s). Test `a_cut_that_the_platform_drops_does_not_block_the_next_one`. The 5 s timeout has no test (the fake session cannot delay a message).
- S2 fixed. `minimumTextHeight` 0.008 for the name reading, 0.01 for frames; `automaticallyDetectsLanguage` on for the reading (macOS 13+, doc checked in the JSON mirror). Device check: read the label on a real Zoom and Meet window.
- S3 fixed (hypothesis, made robust). `refresh()` restarts the stream when the same window changes size; size now from `SCShareableContent.info(for:)` (`contentRect` x `pointPixelScale`, max 2880 wide), also for `read()`. Device check: resize a Zoom/Meet window while recording.
- S4 fixed. `StreamOutput` is the `SCStreamDelegate`; `didStopWithError` ends the stream, forgets the window (so `refresh` opens a new one) and sends `failed`. A refused `SCShareableContent` call sends `failed` once. The app warns once per recording on `failed` (`told_failed`).
- S5 fixed. On `Denied` the session ends, the person is told once, and the 30 s retry opens a new helper process. Device check: grant Screen Recording during a recording and see whether the next helper process takes it (each new helper may ask the system again; the system normally prompts once).
- S6 fixed. The reading is stamped with the meeting clock at the moment `Read` was sent (`reading`), one reading in flight, forgotten after 15 s.
- S7 fixed. `norm` lowercases, decomposes (NFKD, `unicode-normalization`, already in the lockfile through bip39/idna, now a direct dependency) and drops combining marks; every alphabetic letter of any script is kept. Test with Polish, Norwegian, Turkish, Czech, Cyrillic, Greek, Japanese names. `reading.rs` has no second fold (the line cited is the NOT_NAMES list), so not changed.
- S8 fixed. `key` is the whole normalized name. A cut label (ends with an ellipsis) joins the one whole name in the same voice that it starts, and keeps its own key when none or several match. Stored `rejected` keys of an older build would not match (feature unreleased).
- S9 fixed in part. Added the Zoom meeting words of common interface languages. Zoom in another language still is not found; the user guide should say Zoom needs a supported language (not edited: docs outside my paths).
- S10 skipped: cost note only; the copy is needed, and a slower window poll would delay noticing a closed window.
- S11 fixed. One worker thread for picture requests (`protocol::spawn`) and the bytes are moved out of the vault buffer, not copied.
- S12 fixed. Capture helper Info.plist now has `CFBundleExecutable`, `CFBundleInfoDictionaryVersion`, `CFBundleShortVersionString`, `LSMinimumSystemVersion` 14.2.
- S13 fixed. The Meetings loop in `release.mjs` checks `lipo -archs` and `vtool` `minos 14.2` for all three helpers; the stray comment moved above `report`. The Intel stub of the model helpers is now built with `-mmacosx-version-min=14.2` so the same check holds on Intel. Not run (needs a release build); `node --check` passes.
- S14 fixed. `signMeetingHelpers` throws when the app holds any entitlement, since re-signing without `--entitlements` would drop it.
- M1 fixed. `build.rs` sets `MACOSX_DEPLOYMENT_TARGET=14.2` in the child cargo environment (Cargo reads `.cargo/config.toml` from `src-tauri`, so the repo-root 12.0 won). Verified with `otool -l` / `vtool`: meetings-models and meetings-llm now `minos 14.2` (were 12.0), capture 14.2, activity helper 12.0. `docs/development.md` explains it.

Verified by: `cargo test --manifest-path src-tauri/Cargo.toml` (984 passed, 0 failed, run with both fixers' changes), `npm run build`, `npm run check:platform`, `swiftc -typecheck` of the capture helper (arm64, 14.2), `cargo build`.


### Transcription and model helpers

#### Fix log: transcription, voices, local model and embedding helpers (review-models.md)

Commits: 5841247 (build, M3), 35a87a5 (M4), b998ff9 (M2, M5, L1, L5, and the model list).

##### M1 (macOS 14.2 helpers): verified, not redone
Commit 2df3d9e sets `MACOSX_DEPLOYMENT_TARGET=14.2` on the helper's cargo run in `build.rs` (`MEETINGS_MINIMUM`), and `release.mjs` checks `minos 14.2` and the architecture of each Meetings helper. Checked on the built helpers: `vtool -show-build` of `meetings-models` and `meetings-llm` both say `minos 14.2`.

##### M2 (voice activity): fixed, with a decision to confirm
- Silero VAD `silero_vad.onnx` (official sherpa-onnx release `asr-models`, 643 854 bytes, SHA-256 `9e2449e1...1fd6`, equal to the digest that GitHub reports for the asset). Pinned as `VOICE_ACTIVITY` in `meetings/models.rs`, listed in `poc/meetings/p8-speaker-names/models.lock`, part of the "Transcription" download (the person who already has the other files downloads only these 0.6 MB). It goes to the helper as a fourth descriptor (6), staged like the other voice models, ahead of nothing else.
- In the helper (`speech_only`): sherpa-onnx `VoiceActivityDetector` (threshold 0.5, window 512, min silence 0.3 s, min speech 0.15 s, the values of the sherpa examples) marks the speech of each chunk. The chunk is cut to its first and last speech (0.5 s before, 0.3 s after: with 0.2 s the first syllable of "Buenos" was lost; Silero's start lags a soft onset), non-speech between is silenced, and the phrase times get the cut's offset back. No speech: the answer has no phrases and Whisper and the voice models do not run. Chunks stay under 30 s (the chunker's cap is unchanged; VAD buffer 35 s, `max_speech_duration` 30 s).
- DECISION for the coordinator: I kept the energy gate in the app's chunker as the first cut (where chunks end, so latency stays low) and put the VAD in the helper, as the review's "smallest change" says. Replacing the chunker's gate by Silero would need the VAD to run in the app (the sandboxed helper owns the models) or a per-frame helper round trip. The VAD now removes what the gate lets through, so the chunks that the gate cuts at 25 s in a loud room reach Whisper as silence.
- Real models (`cargo test transcribe::real_tests -- --nocapture`), before (old helper, same machine) and after:
  - MIX, 46 s, microphone: WER 0.0 % / RTF 0.048 before; WER 0.0 % / RTF 0.049 after, same text.
  - MEETING, 51 s, two voices: WER 0.0 % / RTF 0.162 before; WER 0.0 % / RTF 0.145 after (L1), same text, v1 then v2.
  - New test `the_real_helper_hears_no_words_in_noise_and_keeps_the_times_of_speech`: 25 s of white noise (amplitude 0.08) gives 0 phrases before and after, so synthetic noise does not reproduce Whisper's hallucination on noise; the effect on real rooms stays a DEVICE CHECK (a loud room or a speaker-only microphone). Times: speech after 3 s of silence is dated 0 ms before the change and 2870 ms after (a leading silence made Whisper date the first phrase at 0), and the second chunk through the same session has the same times, so `reset()` of the detector is right.

##### M3 (sherpa-onnx archive, no checksum): fixed
`build.rs` (`SHERPA_ARCHIVE`, `pinned_archive`): downloads `sherpa-onnx-v2.0.3-osx-arm64-static-lib.tar.bz2` over HTTPS with curl, requires size 22 092 534 and SHA-256 `c86468ad...541a3` (equal to the GitHub digest and to the archive that was linked before), gives the folder to the crate through `SHERPA_ONNX_ARCHIVE_DIR`, and removes `SHERPA_ONNX_LIB_DIR` from the helper build. The crate keeps what it unpacked and trusts it, so a marker (`target/sherpa-onnx-prebuilt/.pinned-sha256`) makes the first build after this change unpack again from the checked file. A mismatch stops the build. A version change of the crate finds no file of that name and stops too. Verified: the build ran with the new path and linked (`minos 14.2`, tests pass). Not tested: a tampered archive (reading the code only).

##### M4 (blocked request write): fixed
`platform/macos/helper_link.rs` (`Link`): a writer thread owns the helper's stdin, the caller sends one frame and waits for the answer; no answer in time, or the writer still holding the last frame, kills the helper (the blocked write ends with a broken pipe) and the link is spent, so the next call fails at once and `transcribe/mod.rs` opens a new session (its existing reopen path). Used by both adapters (`transcriber.rs`, `language_model.rs`). Tests with `/bin/cat` (answers), `/bin/sleep` (never reads: a 2 MB request returns after its wait and the helper is dead; a second request while the writer is stuck kills at once; a silent start is killed).

##### M5 (downloads): fixed, with the premise corrected
- The review says reqwest's `timeout` cuts the whole exchange after one hour. In the version used (0.13.5) the blocking client applies the timeout to each read of the body (`blocking/response.rs`, `impl Read for Response`), so the one hour was a stall limit, not a total limit; `read_timeout` does not exist on the blocking builder. The stall timeout is now 30 s (`STALL`).
- Resume: the `.part` file stays after a cut or a stall; the next try (up to 5 in a row inside `fetch`, a try that moves no byte ends it, a second between tries) asks with `Range: bytes=<size of part>-`, requires `206` with a matching `Content-Range`, hashes what is there first, and the hash of the whole file decides at the end. A host that answers 200 starts the file again; 416 deletes the part. A whole file with a wrong hash, or a longer one, is deleted; a short body is kept. The part is in the models folder (0600, `open_private`). The archive item (the 7 MB segmentation model) stays whole-or-nothing. Progress counts the bytes of an earlier part once.
- Tests with a local host that honors `Range` and cuts the connection, and one that ignores it; a part of another file is deleted at the end.

##### L1 (mixed language runs the encoder twice): fixed
`Language::Mixed` decodes once with auto language and keeps the result when Whisper heard `es` or `en`; only another language (`pt`, `gl`...) goes through the old es-versus-en choice and a second decode. Real clips (Spanish and English) heard right, WER 0.0 %, RTF 0.162 to 0.145. Not measured: how often real Spanish speech is heard as `pt` or `gl` (it costs the old time then, not a wrong text).

##### L2 (set_language leaks a string): not changed
A few bytes per chunk in a helper that lives for one meeting; upstream behaviour (`CString::into_raw`, no Drop). Nothing to fix here.

##### L3 (greedy sampling): not changed, decision from the sources
The Gemma 4 card gives temperature 1.0, top_p 0.95, top_k 64 as one setting for all uses. The summary and the chat answer are JSON or short structured text that the app parses, and a sampled token at temperature 1.0 is the likeliest way to break a closing bracket or a key. Greedy is the documented choice for structured output, and `max_tokens` already limits a loop. A repetition penalty would punish the repeated keys and quotes of JSON, so it is not added either. Revisit only if a loop shows on the device.

##### L4 (n_ubatch): skipped
Needs a timing of a 20k-token prompt before and after on the real model (about 8 GB); a hypothesis without that number, so no change. Device check: `.with_n_ubatch(2048)` in `llm/helper/src/main.rs` and time a long summary.

##### L5 (clean swallows text): fixed
`clean` removes a closed `[...]` always (a square bracket is never spoken) and a closed `(...)` only when it holds a known non-speech mark (`music`, `applause`, `blank_audio`...). "ocho (8) personas" and an unclosed bracket keep their words. Unit tests in the helper crate (run with `MACOSX_DEPLOYMENT_TARGET=14.2 cargo test --manifest-path src-tauri/src/platform/macos/transcriber/helper/Cargo.toml`; the app's `cargo test` does not run them).

##### Checks
`cargo test` 993 passed, 1 failed once (`remote::client::tests::an_oversized_answer_is_refused`, passes alone: flaky under load, not in my area); `npm run build` and `npm run check:platform` green. The other fixer's files were not touched.


### Windows and webview

#### Review fixes: windows and webview UI (W1-W10 and two extras)

Commits: c573f91 (W1, W3, W4), 77937bc (W5), 7cbb46e (W2, W6 guard, banner, sign-in page, Accessibility warning).

- W1 fixed. `src/floating.ts`: a primary `pointerdown` on the window (not on buttons, links, fields or `.float-scroll`) calls `bridge.drag()` (`startDragging`, capability already granted). Source: Tauri window customization guide. Device check: a drag on a non-key window, then position save and corner snap.
- W2 fixed. New `src/meeting-copy.ts` (`concealCopies`): one `copy` and `cut` listener on `#meetings-body` sends the selection (page selection or text field range) to the new Local-only `CopyMeetingText` request (`clipboard::write_concealed`, `runs_on_viewer` true, so a window that controls another device copies on the viewer). Cut also deletes the selection with `execCommand("delete")`. Test: dispatch access test for `copyMeetingText`. Device check: Cmd-C in a document, transcript and notes, then look at the pasteboard types.
- W3 fixed (text only). Comments in `floating.rs` and `presentation.rs` say `protect` is an extra best-effort layer, that Apple calls `sharingType = .none` legacy, and that the real protection is hiding the windows on the cover signal (`cover`). New warning in Meetings Settings, Privacy (`meetingsHideNoAccessibility`, en and es) while "hide" is on and Accessibility is missing. The existing note text already says only that the first frames can be captured. Device check: capture with Zoom, Meet and `screencapture` on macOS 26.
- W4 fixed. `platform/macos/meeting_window.rs`: `MeetingPanel`, an `NSPanel` subclass (`canBecomeKey` and `canBecomeMain` false), is set on the tao window with `AnyObject::set_class` before the non-activating style is set (the way `tauri-nspanel` does it; that crate is git-only and not on crates.io, so no dependency). The swap runs only when instance sizes match (`into_panel`), else the window keeps tao's class. Test: panel and window class sizes are equal. Also `setBecomesKeyOnlyIfNeeded`. Device check: click a control while Zoom is frontmost and confirm Zoom stays frontmost; confirm hover and drag still work after the swap.
- W5 fixed. `color-mix()` replaced by `--choice-wash`, `--choice-wash-strong`, `--choice-wash-drop`, `--pending-wash` (rgba, light and dark) in `src/palette.css`. No `color-mix` is left in `src`. Not checked in Playwright WebKit (not installed here).
- W6 decision: the main window stays non-incognito, because `incognito` would break the app's per-viewer localStorage conveniences. `scripts/check-meeting-leak.mjs` now starts with a static guard (runs without Playwright): the meeting sources (`meeting*.ts`, `meetings*.ts`, `floating*.ts`) may use only `localStorage`, and only at the counted places of `STORAGE_USES` (folder ids, fold state, sort key, split size, last model of a server). A new use fails until a person reads it and updates the list. `setRestorable:false` for the panel is not set: the panel is restorable on purpose like the rest of the app (not changed).
- W7 skipped. The floating tip is anchored per position (corners, minimal pill, heading row) and the page loads only `palette.css`; moving it to a shared file means redoing both tip systems without a visual check. Follow-up: share the tip tokens (delay, colors) when the floating page gets a device test.
- W8 device check. Hover on a non-key window is unverified; the controls stay reachable by keyboard focus (`:focus-within`) and a drag no longer needs them. If hover fails, show the controls at low opacity.
- W9 not changed. The names in the library tree sit in a scroll area with ellipsis (`overflow: hidden`), which clips a `.tip` (AGENTS: never put `overflow: hidden` on an element that carries a tip), and a `.tip` wrapper would change the tree's layout. The native `title` stays there.
- W10 device check. `NSGlassEffectView` as a sibling backdrop: look on macOS 26; if flat, use its documented `contentView`, or `NSVisualEffectView`.
- Extra (a) done. A banner at the top of Reuniones (`vaultReadOnly` text, collapse with status role) while `state.vault.damaged`.
- Extra (b) done. New Local-only `OpenMeetingPlanPage { plan }` (dispatch, no data from the request beyond the plan): opens `plans::sign_in_page(plan)` (`https://auth.openai.com/codex/device`, `https://github.com/login/device`) through the new trait `platform::WebPage` (`platform/web_page.rs`; macOS adapter `/usr/bin/open -- <url>` via `spawn::command`; unsupported and fake adapters; `openable` accepts only plain `https`). Button "Open the page" in the plan sign-in view of `meetings-engine.ts`. Tests: `openable`, `sign_in_page`, dispatch access.

Verified by: `cargo test` (993 passed; 1 failure in the other fixer's area, `meetings::transcribe::real_tests::the_real_helper_hears_no_words_in_noise_and_keeps_the_times_of_speech`), `npm run build`, `npm run check:platform` (exit 0), `node scripts/check-meeting-leak.mjs` (storage guard ok, Playwright part skipped).


## Teams, Meet and Zoom, app and web (2026-11-30)

Built: `src-tauri/native/capture/Classify.swift` (pure window classifier and speaker-ring hues, tested by `npm run test:capture`, `tests/ClassifyTests.swift`); `Screen.swift` calls it. Teams desktop (`com.microsoft.teams2`, `com.microsoft.teams`): any window of 480x320 or more whose title does not start with a main-window section (`Chat | ... | Microsoft Teams`, Calendar, Activity, in English and Spanish). Teams web: a browser tab titled `... | Microsoft Teams`, same section rule. Meet: `Meet - ...` tab in any browser, not a Docs or YouTube page. Zoom web: a tab that names Zoom and a meeting word. Teams rule (`rule.rs`): top 18% and bottom 10% left out, and a frame whose right side shows chat or roster words is dropped whole; faces and tile grids already drop. Teams names: indigo hue 234-262 (`isMark`), label read as in Zoom and Meet, same voting.

Needs `meetings/detect.rs`: `teams` is still `app(...)` with `shares: false`, so the watcher never gets the Teams ids. Change it to `meeting_app(...)` and fix its doc comment (the owner of that file does it).

Verified by: `npm run test:capture` (28 title cases, 11 hue cases), `swiftc -typecheck -target arm64-apple-macosx14.2`, `cargo test`, `npm run build`, `npm run check:platform`.

Device checks (first guesses, not confirmed on a real call):
1. Teams call window title: pop-out and call inside the main window. A call that shows in the main window under a section title (`Calendar | ...`) is not found by design; check which title it gets.
2. Teams web tab title in a call, and the Teams window titles in Spanish.
3. Teams speaker ring hue (234-262, s 0.35, v 0.45) in light and dark themes; tune `isMark`.
4. Teams name label position (bottom left of the tile) and the `(Guest)` or `(External)` suffix.
5. Teams side pane: chat and roster words in the real language of the app (`TEAMS_PANE` in `rule.rs`).
6. Zoom web client tab title; Safari and Firefox window titles for a Meet tab.
7. The Teams chat window open beside a call: no picture of it.

## First device test (2026-11-30, Teams on the M3)

The owner ran the Dev build in a Teams call on the Apple M3. Found: the app closed a few seconds after a recording ended (an Objective-C exception from destroying the floating window after its class swap to NSPanel); the screen helper aborted every 30 s on an off-screen Teams window, so no shared screen or name was read; the microphone recorded the default input instead of the camera microphone Teams used; the language jumped (English, Spanish, once Russian); one person came out as two voices; the transcript showed one line per phrase, once one word per line; the floating text ran under the footer, Ambos could not be chosen, no visible summary button; the view needed scrolling on a large monitor. Four fixers then worked in parallel. Their logs:

### Crashes, shared-screen helper, microphone device, noise suppression

##### log-device1

##### 1. App crash after a recording (floating window) - fixed (device check needed)
- tauri-nspanel's `to_window` (src/panel.rs, v2.1) restores the original class with `object_setClass`, calls `set_released_when_closed(false)` ("Tauri/Tao retains the native window and releases it during close. AppKit must not release the same window independently"), then closes. We did neither.
- Fix: new `FloatingWindow::restore` (macos adapter keeps the original class of the window it swapped); `floating::close` runs it on the main thread, then `destroy()`. Both messages run in order on the main thread.
- All adapter calls (`float`, `present`, `restore`) run inside `objc2::exception::catch` (objc2 feature `exception` added in Cargo.toml); an exception becomes `floatingWindowFailed` plus a stderr line.
- Tests: exception becomes a code (real NSArray exception). Class round-trip test makes an NSWindow; off the main thread AppKit raises, so the test returns early there (it is not proof on the test thread). Device check: record, stop, wait 20 s, confirm no crash.

##### 2. Screen helper crash - fixed
- Windows are now filtered by `isOnScreen` and `onDisplay` (frame non-empty and meets a display, Classify.swift, tested). Before each `SCContentFilter(desktopIndependentWindow:)` (begin and read) `stillOnScreen` re-reads the window from the window server (`CGWindowListCopyWindowInfo` on-screen flag and bounds, active displays). A failing check forgets the window and sends `nowindow`.
- Rust: the retry already waited 30 s (matches the ~30 s crashes, not a tight loop). It now doubles per consecutive failure up to 300 s (`retry_after`, test).
- Device check: Teams call with shared screen.

##### 3. Microphone follows the program's input - fixed (device check)
- SDK header AudioHardware.h: `kAudioProcessPropertyDevices` = "devices currently used by the process for input or for output; the scope selects the input or output list". Helper reads it (input scope) for a process of the followed bundles that runs input; binds the AVAudioEngine input unit to that device (`kAudioOutputUnitProperty_CurrentDevice`, as before); falls back to the default input; polls every 2 s (no property event for it) and rebuilds on change; default-input watch kept.
- Helper event `input {name, followed}` -> `Event::Input` -> `Recording.input` (device name only, bounded, control characters dropped). The webview (other fixer) must show "Micrófono: <input>" from `recording.input`; not done in `src/`.
- Device check: Brio in Teams, default input another device.

##### 4. Noise suppression (owner follow-up) - done
- Crate docs (`webrtc-audio-processing-config` 2.1): `NoiseSuppression.level` Low/Moderate/High/VeryHigh, "higher level reduces noise at the expense of higher speech distortion"; default Moderate. HPF: `HighPassFilter` full band. AGC: `GainController` 1/2, optional; no recommendation for speech-to-text.
- Chosen: HPF (already on) + noise suppression Moderate on the microphone; AGC off (raises noise between words, transcriber is level-robust; my judgment, not from docs). Meeting channel is the far end (`analyze_render_frame` only), so it is never filtered. With headphones a second processor (HPF + NS, no AEC) cleans the microphone, because AEC would cut the person's words. Test changed: headphones case keeps more energy than the speakers case (the old test asserted a bit-exact mic).

##### 5. Research: process tap vs virtual audio driver
- Our approach (Core Audio process tap, macOS 14.2+): Apple's sample "Capturing system audio with Core Audio taps" - tap as input of an aggregate device, per-process or global, optional mute; needs `NSAudioCaptureUsageDescription`; prompt "System Audio Recording" at first start. No driver, no admin, no user routing. Sandbox/notarization normal. Works with whatever speaker the person uses; Teams plays unchanged (no added latency, no echo path change). Microphone is a separate capture (needs microphone permission).
- Virtual device (BlackHole README, github.com/ExistentialAudio/BlackHole): HAL plug-in in `/Library/Audio/Plug-Ins/HAL`, needs admin (sudo / pkg), restart or `killall coreaudiod`, signed and notarized pkg; GPLv3 or commercial license. User must build a Multi-Output device (to keep hearing) with drift correction, set it as the speaker in Teams, and an Aggregate for the microphone; wrong clock source (AirPods) causes glitches; volume keys do not work on a Multi-Output device. README: "zero additional latency" (not measured), but the multi-output/aggregate adds drift correction; an echo/feedback loop is possible if the mic path includes the virtual device. It breaks when the person changes devices.
- Apple today: taps are the documented way to capture app/system audio (replacing the need for drivers on 14.2+); audio driver plug-ins are for products that must present a device. Privacy: the system shows the orange/purple recording indicator and the System Audio Recording permission for taps; a driver gives no per-app consent, only the microphone indicator when the app reads its input.
- Recommendation: keep the process tap. Fewer install steps, no admin, per-program, consent shown by the system. The virtual device only helps below macOS 14.2 (our minimum is 12, so older systems get the whole-system fallback of the app, if any; not changed).


### Language set and voices

##### device2 log (language, voices, one-word lines)

##### 1. Language (fixed)
- `meetings_wire::language::Guard` (pure, tested): per chunk, Whisper language detection (`lang_detect`) restricted to the allowed set; argmax inside the set only; the language sticks. Switch only when another allowed language has >= 0.8 of the in-set probability on two chunks in a row, or on one chunk >= 12 s. Chunks < 2 s never change it. One allowed language = forced. The decode is always forced to the chosen language (never "auto"), so no Russian and no translation.
- Setting `spokenLanguage`: auto (es+en) / es / en / pair + `spokenPair` (two of es en pt fr de it ca nl pl ja). Old "mixed" reads as auto. UI: select + two language selects (collapse). Storytelling section 9 row added. State of the guard lives in the helper per session (one per meeting, shared by both channels); a helper restart re-establishes it.
- Cost: one extra encoder pass (language detect) per chunk when the set has 2+ languages.

##### 2. Voices (fixed, no tuning by decision of the owner)
- Embedding model: `wespeaker_en_voxceleb_resnet34_LM.onnx` (sherpa-onnx release `speaker-recongition-models`, sha256 e9848563da86f263117134dfd7ad63c92355b37de492b55e325400c9d9c39012, 26_530_550 bytes), the embedding of pyannote/speaker-diarization-3.1. models.rs entry switched.
- Clustering: pyannote 3.1 config.yaml (read via public copies, the official repo is gated: ivrit-ai/pyannote-speaker-diarization-3.1, collinbarnwell/...): AgglomerativeClustering, method centroid, threshold 0.7045654963945799, min_cluster_size 12; code semantics from pyannote/audio/pipelines/clustering.py (unit vectors, scipy centroid linkage Euclidean, fcluster distance cut, small clusters (< min(12, max(1, 10 %))) join the nearest large by cosine distance). community-1 uses VBx + PLDA: not available in sherpa-onnx, not taken.
- sherpa-onnx FastClustering is complete linkage on 1-cos (fast-clustering.cc): a different cut, so NOT used across chunks. Inside one chunk the helper keeps sherpa's documented default (`FastClusteringConfig::default()`).
- `voices.rs`: live nearest-centroid join inside the threshold, merge of converging voices (older id stays; segments rewritten in vault, event re-sent with same ids), sounds < 2 s speech never create a voice, final pass (`Book::finish`) = the complete pyannote method over all embeddings; label of a cluster = the live id with most speech in it (names given live stay). `Transcription::finish` rewrites segments (not those the person moved) and stores final voiceprints.
- (b) Whole-meeting sherpa diarization is not possible: no audio is stored. The final pass re-clusters the stored embeddings instead.
- (c) `voices::identify(embedding, &[Enrolled]) -> Option<Identified>` and `same_voice_similarity()` (~0.752 cosine): enrolled prints (owner "Tu") vs per-segment embeddings, any channel; the later enrollment task must feed per-segment embeddings (the helper gives one per voice per chunk today; for a room mic with several people call the helper with voices=true on that channel too).
- Not measured on AMI/VoxPopuli by owner decision (benchmark scripts removed). Device check: listen to a real multi-person call; within-chunk split uses sherpa default threshold 0.5 (complete linkage), may over-split a speaker inside a long chunk; the final pass repairs it across chunks only when the sound was measured.
- Real-model tests after the change (M3, ~/.cache/lazy-worker-poc): MIX mic clip WER 0.0 %, RTF 0.114 (was 0.138); MEETING two voices WER 0.0 %, RTF 0.266 (was 0.252), speakers v1 / v2 distinct; noise test passes. Before = same tests before the change, from this session.
- Known leftovers: auto-merged voice ids keep stale voiceprint records in the vault (newest per id wins); a name given to a voice that is later merged away is not carried (naming does not know auto merges).

##### 3. One word per line (fixed, cause hypothesis)
- Cause (not reproduced, no log of that meeting): every Whisper segment became a segment at once, and the chunker cuts speech at short pauses, so a sentence split into 1-2 word chunks/phrases ("Bueno", "entonces") came out as one line each.
- Fix: `Ledger::join`: a phrase of < 3 words joins the next phrase of the same speaker (gap <= 3 s) inside a chunk; a short last phrase is held per channel and joins the next chunk's first phrase, or goes alone after 4 s on the meeting clock (`release`) or at the end (`flush`). Ids are given after the join.


### Floating window, summary instructions, layout

##### device3 log (webview, summary prompt, layout)

1. Floating bottom fade: fixed. `.float-scroll` has bottom padding and a 22 px mask fade; compact keeps its top fade too (floating.css).
2. Update summary button: fixed. Summary column button now shows icon + words (`.float-refresh`) in every size; the text mode has an icon button (with tip) in the bar. The bar one hides when a summary column shows.
3. "Ambos" could not be turned on: cause was `button.disabled` for Both whenever size != expanded (floating.ts render). Fixed: choosing Both from Compacto/Minimo sends size "expanded" too, so the native window grows. Removed `liveBothNeedsRoom` strings. Device check: native `setMeetingWindow` must resize on size "expanded" (floating.rs, other fixer's file; not read by me).
4. Summary prompt: `prompt.rs` split into editable `DEFAULT_INSTRUCTIONS` (role, what each section holds, owner/due only when said) and `fixed()` (data delimiters, citation rules, language, JSON shape, no invention). `Style { language, instructions }` replaces the language argument. New setting `summaryInstructions: Option<String>` (None = original, max 4000 chars, validated), `MeetingsState.summaryInstructions` carries the original for "Restaurar original". Window `src/meeting-instructions.ts` + Ajustes > Inteligencia row. Tests: custom text reaches the request and fixed parts stay (summary and merge), blank = original, bounds.
5. Layout: wide view is exactly `main` height (style.css); library column, lib-main (dashboard/document/live) and the settings panel scroll inside themselves with bottom room and a fade (meetings.css, meeting-library.css). Checked in the browser preview at 1920x1080 and 1440x700 (main did not scroll; inner areas did). 2560x1440 and WebKit not checked.


### Transcript as paragraphs

##### device4: transcript as paragraphs

Fixed. Grouping lives in `src/transcript-paragraphs.ts` (pure; `npm run test:web`, 7 tests). `turnsOf` now returns paragraphs: new one on speaker change or a pause over 4 s (a fragment of 2 words or fewer never starts one for a pause). Lines are inline `span.turn-line[data-segment]` inside one `p.turn-text`; the head shows the speaker and the start time. Live view, floating window (all modes; Compacto is a CSS window over the last paragraphs), and the document panel share `transcriptDrawer`. `export.rs` `paragraphs` ports the same rules for copy and export (test added).

Not checked: WebKit rendering (checked in the Chromium preview only).



## Second device test and follow-ups (2026-11-30)

The owner's second Teams test on the M3 found: the microphone was never asked (the main app lacked the audio-input entitlement, so TCC denied it silently; the Dev app had system audio and Screen Recording granted and no Microphone entry), shared screens kept three copies of one slide with a bad crop, names stayed Persona n, notes needed page scroll, no progress on Actualizar resumen, the floating window closed late, tooltips covered the menus they opened, and the settings panel changed height per sub-tab. The owner also asked for engine profiles (Formato with Luna, Resumen with Sol 6.2 low effort), text in near real time, a suggested title to confirm, and task-specific models for shared screens (no model exists for the share region, so Qwen3-VL 4B finds it and YuNet gates faces). The fixers' logs:

### Microphone permission, floating window, notes, names, title proposal

##### Device test 2 (M3, Developer ID, hardened runtime): fixes

Commits on `claude/meetings-poc`: 45083c7 (floating window, title proposal, summary stages), b7fcf14 (microphone, privacy panes, screen status), and the webview commit after them.

##### 1. Microphone permission never asked
- Cause (from Apple's hardened-runtime rule and the TCC "responsible process" model, not reproduced on a device): the capture helper has `device.audio-input`, but macOS attributes its request to the app that started it, and that app had no entitlements. Under the hardened runtime a responsible app without the entitlement is refused with no prompt.
- Fix: `src-tauri/app.entitlements` (audio-input only), set as `bundle.macOS.entitlements` in `tauri.macos.conf.json`. `scripts/sign-helpers.mjs` signs the app last WITH those entitlements (the old guard that threw on any app entitlement is gone). `scripts/release.mjs` now requires the app to hold exactly `device.audio-input` and `activity-helper` none. Reasoning: a resource-access entitlement, not one that loosens the runtime.
- The app asks itself: `MeetingAudio::microphone_access` / `request_microphone` (AVFoundation through objc2 in `platform/macos/meeting_audio.rs`; default, unsupported and fake adapters). `Recorder::start` asks once when status is "not determined", before the helper.
- "Abrir Ajustes": `Request::OpenMeetingPrivacySettings { permission: microphone | screenRecording }` (Local-only) opens a fixed pane through `SystemSettings` (macOS adapter written now, with fixed addresses; panes `Microphone`, `ScreenRecording` added). The live view and the floating window show it with the warning `meetingsMicrophoneDenied`.
- Verified: ad hoc bundle copy re-signed with `scripts/sign-helpers.mjs`: `codesign -d --entitlements` shows `device.audio-input` on the app and on the capture helper; `codesign --verify --deep --strict` passes. Test: Grabar asks once (`grabar_asks_for_the_microphone...`). NOT verified: the real prompt on the M3 and a Developer ID build.

##### 2. Locked screen: centered both ways (`.lib[data-locked]`); measured at 2560x1440: centers equal to the area's.
##### 3. Notes: right column is two tabs (Resumen / Notas, `tabset`); panes fit the height under the header (`fit` in `meeting-view.ts`). No page scroll at 1440x900 and 2560x1440 (`main` and `.lib-main` scrollHeight = clientHeight).
##### 4. Left column folds: toggle at the left of the search box, grid transition, `inert` while closed, remembered by the existing `store` helper (no new storage API call, so `STORAGE_USES` count is unchanged; its comment lists the new key).
##### 5. Summary progress: `summary::Event::Stage` (sending, waiting, checking, part i of N, merging) emitted from the work; `progressDrawer` shows bar + words + failure with retry in the live view and the floating window. Test `a_long_meeting...` asserts part 1/2, 2/2, merging. The bar moves only on events (stage shares are fixed fractions of each call).
##### 6. Names and screen status
- Transcript label shows a proposed name at once (dashed, "?" with tip "Por confirmar"); click opens the existing popover (its heading now uses the voice's own label).
- `screens::Status` (idle, off, paused, unwatched, searching, following{app}, denied, failed) published as `meeting-picture` event `kind: "screen"` and in `getMeetingLive` (`screen`). Status line in the live view; "Abrir Ajustes" at Screen Recording when denied. Test covers `Denied` and `Following{zoom}`.
##### 7 (coordinator). Floating window
- (a) `open_in_app` hides the window (`for_app`); `sync` brings it back when the panel is hidden or unfocused (after 2.5 s grace) or from the menu bar item.
- (b) `END_SHOW` 20 s -> 3 s; the page fades during the last 0.8 s; `restore` before `destroy` kept.
- (c) Pause shows an amber dot, dimmed timer and an "En pausa" badge; pause and stop act optimistically in the page.
- Not verified on device: focus rule for coming back (`is_focused` of the panel), timing of the close.
##### 8 (coordinator). Title proposal
- `Meta.suggested_title` (only while `title_auto`); `Vault::suggest_title` replaces `auto_title` (never changes the title). Running and final summaries propose. `update` with a title (accept or typing) clears `title_auto` and the proposal. Tests: proposal does not overwrite the automatic title, accept clears `title_auto` and blocks later proposals, a typed title gets none.
- UI: live view strip (Aceptar/Editar), document strip, spark on library rows and tree leaves. `Recording.suggested_title` comes from `Meetings::recording()`.

##### Checks
`npm run build`, `npm run test:web` (7 pass), `cargo test` (1016 pass, 6 ignored), `npm run check:platform`, `npm run test:capture`, `npm run check:leak` static step pass (Playwright run skipped: not installed). Browser preview checked at 1440x900 and 2560x1440 (Chromium only; WebKit not run).
A flaky test exists before this work: `recorder::tests::a_recording_starts_with_detection_off...` can fail under parallel load when the helper ends before `start` reads the recording (passes alone and in reruns).


### Engine profiles Formato and Resumen, formatted text, regenerate

##### Engines agent 2: profiles, formatted mask, regenerate

Commits: 2d87ae0 (Rust), 339548c (TypeScript, includes a one-line fix in src/meeting-document.ts and other agents' hunks of desktop.ts/messages.ts/remote.ts that were uncommitted).

##### Settings
`Settings.format` and `Settings.summary` are `Profile { engine, effort: "low"|"medium"|"high"|null }`. An older file's `engine` reads as `summary` (alias + untagged read). `Engine::Plan` has an optional `model` (none = suggested of the job: ChatGPT Formato `gpt-6-luna`, Resumen `gpt-6.1-sol`, both read on docs.litellm.ai/docs/providers/chatgpt 2026-11-29/30). Choosing an engine in the UI suggests effort `low`.
Effort wire (docs read 2026-11-30): OpenAI/Gemini compat `reasoning_effort`; OpenRouter `reasoning.effort`; Anthropic `output_config.effort` (beside the structured format); ChatGPT backend `reasoning.effort`. Only models that reason get it (`engine/effort.rs`); a 400 is retried without schema, then without effort.

##### Requests (all Local-only, remote-blocked in `src/remote.ts`)
- `setMeetingEngine { role: "format"|"summary", profile }` (UI saves through `saveMeetingsSettings`).
- `testMeetingEngine { role }`.
- `listMeetingModels { plan?: "chatgpt"|"copilot", server?: id }` -> `[{ id, name, efforts: [] | ["low","medium","high"] }]`; ChatGPT lists `GET {backend}/models?client_version=` as Codex does (`supported_reasoning_levels`), others `/models` or `/v1/models`. Empty `efforts` = hide the control.
- `regenerateMeetingSummary { id, engine?, model?, effort? }` (omitted fields come from the saved Resumen profile). Runs the final summary over the whole transcript with `Role::Summary`; replaces the model summary and title proposal; never touches `summaryDoc` or edited tasks. Error `meetingsSummaryRecording` (message added) while the meeting still records. desktop.ts method of the same name already existed (UI agent); shape matches.

##### Formatted text mask (for the live-text agent)
- Vault: new record kind `FORMATTED = 12`, `{ id, text }` per segment id, latest wins; SEGMENT records are never changed by formatting. `Meeting.formatted: [{ id, text }]` (sorted by id) on the meeting read; the final summary and citations use the real segments.
- Event on `meeting-transcript` (same event name as transcription events): `{ "kind": "formatted", "meeting": id, "lines": [{ "id": number, "text": string }] }`. A view shows `text` in place of the line with that id and keeps the real text for sources. The old behaviour (formatted `segments` event replacing the text) is gone.
- Formatting now runs for any engine of the Formato profile: every 20 s for Local, 4 s for a service, over new lines with the last 12 lines (formatted text where it exists) as context. Local profile without the model downloaded formats nothing and says nothing.

##### Tests (fake servers, no paid call)
effort per template and non-reasoning models, retry without effort, per-job profiles, ChatGPT model per job and effort, model lists (plan and server), old settings migration, formatted stored apart (+ event wire shape), formatting with a service while citations stay on real lines, regenerate keeps the edited doc and uses the chosen model. `cargo test`: all mine pass; 3 failures in `screens::change` (screens agent). `npm run build` green; `npm run check:platform` green.

##### Not verified / device checks
- A real ChatGPT plan: that `/models?client_version=` answers for the account, that `gpt-6-luna` accepts `reasoning.effort`, that effort `low` is accepted (retry without effort is the safety net).
- Anthropic effort list is the docs list of 2026-11-30 (a newer model not in it gets no effort until added in `effort::supported`).
- Visual check of the new rows only at the first render in the browser preview (collapsed for the local engine); the expanded model/effort rows need a service or plan.


### Provisional text and smooth swaps

##### Live text (provisional, final, formatted)

Built: sliding-window provisional text (whisper.cpp `stream` idea). `Request::Provisional` in meetings-wire, helper `provisional()` (VAD, language of the guard untouched, single segment, no timestamps), `Listening::hear_now`. `transcribe/mod.rs`: reader hands `Job::Glance` (audio of the open phrase, last 20 s) after 1 s of speech and each 1.5 s more; only when the writer is idle and has rested as long as the last glance took (at most half the model time). `Event::Partial {meeting, channel, speaker, text, sinceMs}` (empty text clears), never stored. `Chunker::open_phrase`.
Views: `LiveModel` keeps partials (slot per phrase), masks (formatted, from `{kind:"formatted"}` and optional `formatted` in the live read), "Ver original". Paragraph and line keep their element through partial -> final -> formatted (`slot`), text swaps dip-fade (`swapLine`, motion tokens), layer fades by CSS opacity.
Measured (M-series, large-v3-turbo, real_tests): quick reading 0.30 s for 2 s, 0.33 s for 4 s, 0.37 s for 8 s (RTF 0.05-0.15). Live clip at real time: first words 1.6 s after the phrase starts, update about each 1.6 s, final WER 0 %.
Device checks: GPU/CPU next to Teams (duty is at most 50 % of model time by design); an unclear 16 GB heat check.
Not done (not my files): document transcript while live (meeting-document.ts reads a static meeting; to show layers it needs a LiveModel subscription: `model.transcript(event)` + `model.turns`). Added Partial arm to naming/summary matches.
AGENTS.md line: Provisional text (`transcribe::Event::Partial`) lives in memory only: it is never appended to the vault, counted by naming, or fed to the summary; a view keeps one element per phrase through its layers (`slot` in `src/transcript-paragraphs.ts`).

### Library and document UI, tooltips, picture viewer

##### ui3 log (commit a915190)

1 Transcript divider: fixed. `.doc-divider` draggable (pointer + arrow keys, dblclick resets), width kept in localStorage `lazy-worker-meetings-transcript-width`. "Ampliar"/"Restaurar" button in panel head: `data-wide` on `.doc-layout`, widths in px (`--layout-width`) so it animates. Checked 1440 and 2560 (Chromium), 1440 WebKit.
2, 6 Search cut / library left edge: fixed. `.lib-main` had `overflow` with no inline padding; now `padding: 0 8px`.
3 Tips: cause = tip shows on `:hover` of its wrapper, so after a click the pointer still hovers and the tip (z 6) covers the popover (z 4). Fixed in shared code: `src/tips.ts` (imported in main.ts) sets `data-tip-off` on press/Enter/Space until pointer or focus leaves; `style.css` hides any `[data-tip]` while it or a child is `aria-expanded="true"` or `data-tip-off` (!important, covers the per-file tip copies in meeting-library.css and meeting-live.css). Audit: popover triggers = doc "Más" (fixed by shared), library Filtro (now inline, shared), all `mountWindow` openers (shared). NOT covered: `floating.html` page (own `.float-button` tip CSS, does not load style.css/tips.ts); its buttons open no menus. Live-text agent may `import "./tips"` there plus copy the rule if wanted.
4 Filtro inline: fixed (collapse + mountDisclosure, `.lib-find`).
5 "Más" menu: removed "Mover a carpeta" (Folder property) and "Rehacer" (new Regenerar button). Kept Copiar, Exportar, Conservar solo resumen, Eliminar. Messages docMove/docRedo/docRedoAsk deleted.
7 Viewer: `pictureViewer().openAt(list, index, from)`; prev/next buttons with tips, arrows, "n / N", stops at ends, Escape via windows.ts, focus returns to the thumbnail. `open(url, words, from)` kept for meeting-view.ts (one picture; live agent can move to `openAt`).
8 Thumbnails under summary items: ProseMirror widget decoration in meeting-editor.ts (`strip` arg) and under tasks (meeting-tasks.ts); click opens the viewer at that picture.
9 Regenerar resumen: summary header button -> inline form (engine, model, effort) -> in-place ask -> `desktop.regenerateMeetingSummary(id, { engine?, model?, effort? })` -> `dispatch` command `regenerateMeetingSummary`. Progress bar from `meeting-summary` events (`stage`, `state failed`) + the existing poll. Edits are reset (`resetSummary`) before the pass.

Coordinator must decide/merge:
- log-engines2.md did not exist: I send `engine` as a MeetingEngine object (provider variant with empty model) and `model` separately. Adjust to the Rust shape. The form reads `settings.summary?.engine/effort` when present, else `settings.engine` (tolerant of the engines agent's Profile change); simplify after merge. `refusal()` in remote.ts needs the command as Local-only.
- commit a915190 includes the other agents' uncommitted hunks of src/messages.ts, src/main.ts and src/desktop.ts (whole files were added).
- `cargo test`: 1 failure, `meetings::screens::rule::tests::a_teams_frame_with_a_face_or_a_tile_grid_is_dropped` (screens agent's work, not touched).
- Added `Minimize2` icon to the main.ts icon list.
Not verified: real app (WKWebView) and macOS 12 WebKit beyond Playwright webkit; Spanish rendering not screenshotted.

### Shared-screen change trigger and core rules

##### screens2 log

Commit 4732306 (core, platform trait, helper stream). Pictures are OFF in practice until the model and the face gate exist in the helper.

Evidence (a)(b)(c): showsCursor = false was already set in both capture paths (ScreenCaptureKit docs: cursor visible by default). So the cursor trigger was not the stream. The old trigger compared a 96x54 gray grid of the whole window (strip, ring, video tiles), and the crop came from fixed percentages plus face boxes (a face box above the strip pulled the area up). Both replaced.

Fixed
- Trigger: image_hasher 3.1.1 gradient hash 32x32 in core (meetings/screens/change.rs). Whole window vs last analyzed: TRIGGER 0.10. Cut vs last kept: NEW_PICTURE 0.15. Measured on synthetic Teams-like fixtures (strip, ring, cursor, noise, text slides): ring/cursor/noise <= 0.02 (cut) and 0.04 (window); other slides 0.29-0.38. pHash (mean+DCT) did not separate text slides (0.01): rejected.
- A->B->A: Kept memory (4): same as last = drop; back to an older one in under 20 s = drop. Min 3 s between analyses (the newest frame waits).
- Decisions in core (rule.rs): the model answer is untrusted data; drop on no answer, not shared, people, bad box (outside window, under 0.25 x 0.20, NaN); face gate (Command::Screen -> Event::Faces): any score >= 0.3 or no gate drops.
- Platform trait (meeting_screen.rs): Message::Frame(Thumb), Command::Analyze/Screen, Event::Analysis/Faces; macOS adapter parses them (kind 5 thumb); fake needs nothing (scripted); unsupported unchanged.
- Helper: streams a frame of at most 384 px per change (kind 5), pins the frame the model was asked about so Keep still works while newer frames arrive, answers analysis/faces with "no answer". Tile-detector aspect range fixed to Vision's shorter/longer (0..1; it was 1.2..2.0 and never matched).
- Tests: change.rs (fixtures), rule.rs, tests.rs (fake window: a clear yes keeps; seven drop paths; an unchanged window is not analyzed and the same slide is not kept twice).

Not done (large; needs its own stage)
- Qwen3-VL-4B via llama.cpp mtmd in a helper, pins + sha256 + models.rs catalog + settings text, YuNet through the onnxruntime of sherpa-onnx in meetings-models, real-model ignored test with timings, memory measurement. The contract is ready: the helper answers {"event":"analysis","frame":N,"answer":{"shared":bool,"people":bool,"box":[x,y,w,h] as fractions}} and {"event":"faces","frame":N,"scores":[...]}. Convert Qwen's 0-1000 bbox_2d to fractions and validate in the helper too.
- Apple Vision/AX drafts (not used): scratchpad Screen.swift.vision-draft, Stage.swift.vision-draft.
- No fixed margins any more: the model's box is the only crop (drop when in doubt).
- Later: the same model could read the highlighted speaker's name.

Device check: Teams share shows no pictures until the model lands; names still work.
npm run build fails in src/meeting-document.ts:766 (summary engine): not my area.

AGENTS.md line to add: "Decide shared-screen pictures in core Rust (`meetings/screens`): hash with image_hasher (gradient 32x32), ask the model only for a changed window, drop on any face or doubt; the adapter only sends frames, analyses and face scores."

### Qwen3-VL 4B and YuNet in the helpers

##### vision log (commit 0c00213)

Built: shared screens now have a real model and a real face gate.
- `meetings-llm vision` (llama-cpp-2 =0.1.161 feature `mtmd`, no new crate version needed): Qwen3-VL 4B Q4_K_M (fd 3) + Q8_0 projector (fd 4), ChatML prompt, JSON only, greedy, 160 tokens. `vision.rs` parses the first {...}, requires both booleans, converts `bbox_2d` 0-1000 (QwenLM/Qwen3-VL cookbooks/2d_grounding.ipynb: "relative coordinates ranging from 0 to 1000") to [x,y,w,h] fractions; bad / reversed / off-grid box = none; a box over 97% x 97% = none (a model that boxes the whole window is guessing; found on an avatar-grid frame).
- `meetings-models faces` (YuNet 2023mar ONNX, fd 3) through the onnxruntime of sherpa-onnx: `ort-sys =2.0.0-rc.14` with `disable-linking` (bindings only, OrtGetApiBase from sherpa's archive, API 17). Follows OpenCV FaceDetectorYN face_detect.cpp: BGR 0-255 blob, score = sqrt(clamp(cls)*clamp(obj)) over strides 8/16/32. Finding: this ONNX has a fixed 640x640 input (OpenCV's runtime reshapes, onnxruntime refuses), so each part is fitted into 640x640, and a picture over 960 px is also scanned in overlapping native-size 640 tiles. Answers top-64 scores >= 0.05. Any error = failed = core drops (fail closed; seen working when the input size was wrong).
- Wire: `PIXELS` frame kind (`encode_pixels`, <= 1.3 M pixels), `LlmRequest::Look`, `LlmAnswer::Seen`, `Answer::Faces`; limits checked on both sides.
- Platform: `MeetingScreen::open(Option<ScreenModels>)` (3 files). macOS adapter thread `meeting-vision`: loads each helper on the first picture, unloads after 120 s idle or with the session, 60 s backoff after a failed load, no models / full queue = "no answer". Swift capture helper: `analyze` sends the frame (<= 1024x768) as kind 6, `screen` sends the cut (<= 1280 wide) as kind 7 and keeps the frame pinned for `keep`; both only fall back to the old "no answer" events on failure.
- Core: `Screens::set_models`; missing files warn once with new `meetingsScreenModelsMissing` (EN/ES in messages.ts) and pictures stay off, names still work.
- Catalog: `ModelKind::Screens` ("Qwen3-VL 4B · YuNet"), `Models.screens`, three pinned items (HF commits 1cd86afb / 3cc26e7f, sha256 verified against the downloads and HF's LFS ids), `ModelStore::open_screens`. Cached in ~/.cache/lazy-worker-poc/models/{qwen3-vl-4b,yunet}.

Measured (M2 Max, real helpers, synthetic 1600x900 Teams-like window, p6 slide):
- Qwen3-VL: 2.0-3.0 s per frame (first includes load); resident 3.85 GB while loaded. Slide: shared, no people, box overlap 0.85 with the slide area; avatar-only grid: not shared (after the prompt line about grids).
- YuNet: 77-120 ms per picture (first 650 ms with load); resident 64-71 MB. Slide cut and the whole window: top score 0.08 (< 0.3 bar). Clay figure (cartoon face): 0.56, so it trips the gate. OpenCV 4.x on the same figure gave 0.31 at native size, so this pipeline is at least as sensitive.
- Tests: helper units (vision.rs 4, faces.rs 4), wire 2 new, adapter 2 new, core 1 new; ignored real test `real_tests` in platform/macos/meeting_screen.rs (skips when models are not cached). cargo test 1023+ ok, npm run build, check:platform, test:capture ok.

Qwen3-VL 2B against 4B (2026-12-14, `screen_model_benchmark` in `platform/macos/meeting_screen.rs`, ignored; `LW_SCREEN_MODEL=2b|4b`, `LW_SCREEN_SLIDES=<folder of .png>`): 19 synthetic windows (two slides and seven screenshots of the repo, each in a Teams-like and a Zoom-like layout, and one window of people only), official `Qwen/Qwen3-VL-2B-Instruct-GGUF` at commit 52d6c8ff (Q4_K_M 1.11 GB + Q8_0 projector 0.45 GB).
- 4B: 14 of 19 right, box overlap 0.82 mean, 2.8 s a window, 3.83 GB resident, an answer every time.
- 2B: 6 of 19 right, 1.3 s a window, 2.36 GB resident, no valid answer on 4 windows, and it called the window of people only shared content and gave it a box. The 2B is not good enough: the 4B stays.
- Other families, same 19 windows and the same question (2026-12-14). `LW_SCREEN_EXPORT=<folder>` writes the windows as the model gets them and `truth.tsv`; they were asked through Homebrew's `llama-server` 0.9.0 (each model's own chat template, temperature 0, 160 tokens), which gives the 4B the same 14 of 19 as the helper. LFM2.5-VL 450M (0.33 GB): 1, it answers "not shared" every time. LFM2.5-VL 1.6B (1.31 GB): 1, boxes of round numbers or the whole window. MiniCPM-V 4.6 (1.64 GB, thinking off): 0, prose in place of the object on 11 windows. InternVL3.5 2B (1.92 GB, a community quantization): 0, a box on the window of people only. None follows this question; a model that grounds only with its own prompt format would need a design of two questions, not tried. The 4B stays.
- More (2026-12-14, same windows and server): Qwen3.5 0.8B (unsloth Q8_0 + F16 projector, 1.02 GB; the ggml-org Q8_0 does not load in llama.cpp 0.9.0, `ssm_beta` missing): 10 of 19, overlap 0.85, 0.6 s, 2.3 GB resident; it errs toward "not shared". Qwen3.5 2B (unsloth Q4_K_M + F16 projector, 1.95 GB): 10 of 19, overlap 0.75, 1.1 s, 3.2 GB. Two questions (yes or no, then Qwen's own grounding prompt) do not help either: 9 and 10 of 19, and the 2B then calls the window of people only shared. Gemma 4 E2B and E4B with their projectors (thinking off; read as `[y1, x1, y2, x2]`, which scores better than `[x1, y1, x2, y2]`): 6 and 7 of 19. Florence-2 base (231 M parameters, transformers on MPS, phrase grounding "the shared presentation slide"): a box on all 18 shared windows at 0.2 s, but a loose one (overlap 0.62 mean) and also a box on the window of people only, so it needs a separate decision, and it runs outside llama.cpp. Jev-Vision 0.8B (IntelligenceLab, a fine-tune of Qwen3.5 0.8B) only chooses among options; through llama-server's `/v1/systemone` it answered the same numbers for every window (222 input tokens: the image is not read there), so it was not measured. TypeSafe's Jev 1.14 has a Box question, but only as a hosted API. The 4B stays; the lightest that keeps some use is Qwen3.5 0.8B.
- Gemma 4 E4B asked the way its own guide documents (2026-12-14; gemma.ai image guide: image before text, `detect <thing>, output only ```json`, answer `[{"box_2d": [y1, x1, y2, x2], "label"}]` on a 0 to 1000 grid, thinking off, a higher visual token budget for detection; Q8_0 + Q8_0 projector through llama-server with `--image-min-tokens` = `--image-max-tokens`; the largest box of at least 25 % by 20 % is the area). "detect the shared screen": 11 of 19 at 280 tokens, 13 of 19 at 560 (overlap 0.91 mean, 0.81 least, 3.2 s, 9.7 GB resident), 10 of 19 at 1120 (6.9 s). The earlier 7 of 19 was the question written for Qwen. It is close to Qwen3-VL 4B (14 of 19, overlap 0.82) with tighter boxes, but fragile: "detect the presentation being shared" gives 3, a long instruction 8, a yes or no question first 8, and on the window of people only it labels avatars "shared screen" (kept out only by the size rule). Not decided on 19 synthetic windows: real Teams, Zoom and Meet windows are owed before a change.
- Real windows (2026-12-14): 21 frames taken from public tutorial videos, kept outside the repository in `~/.cache/lazy-worker-poc/screens-real` (the frames, `truth.tsv` marked by hand on a 10 % grid, `sources.txt` with the video ids, and the two scripts): Zoom 8 (gallery, speaker view, side by side, strip on top), Teams 8 (avatars, PowerPoint Live as presenter and as attendee, a web call that waits), Meet 5 (a person, an avatar, a grid, the presenter's own preview). Counted by what the app would do (a kept box that covers the content, or nothing kept where nobody shares). Qwen3-VL 4B: 18 of 21, overlap 0.82 mean, and 0.95 to 0.98 on every Teams and side-by-side frame; its 3 misses are the three Zoom frames where a whole PowerPoint window is shared and it boxes less than the window (0.45); on three windows of a person alone it says shared and people, which keeps nothing. Gemma 4 E4B (560 tokens, "detect the shared screen"): 14 of 21, overlap 0.82 mean (0.77 to 0.90); on those three Zoom frames and the two of Meet it answers an object with no box, and it boxes a speaker view (Zoom) and an avatar (Meet) as the shared screen, which the app would keep. Qwen3-VL 4B stays for shared screens. Owed: a viewer's window of Meet, and Teams and Zoom in a browser.

Device checks owed
- No real human face image exists in the repo or on this Mac: run the gate on a real face (a photo in a slide, a Teams share with a video) to confirm YuNet scores a real face >= 0.3. Also try a real Teams/Zoom/Meet share (the frame is the real window, not a drawing).
- Qwen box tightness on real windows (it boxed the slide, 0.85 overlap with a loose truth).
- Memory: 3.85 GB resident while a share is analyzed; unloads after 2 min idle.

For the coordinator / webview agent
- Webview needs a row for `models.screens` (Models state now has `screens`; download = `DownloadMeetingModel { model: "screens" }`), the preview in src/desktop.ts, and settings text that says shared screens need these models (the warning key already exists). Not touched (their files).
- Release: helpers changed (llm and models), so scripts/sign-helpers.mjs / release.mjs need nothing new (same binaries), but the models helper now also links ort-sys (crate only, no new native lib).

AGENTS.md lines to add
- "Run the screen models only through `platform/macos/meeting_screen.rs`: Qwen3-VL in `meetings-llm vision`, YuNet in `meetings-models faces` (fixed 640x640 input, tiles for large pictures); load on the first picture, unload when idle, answer `no answer` on any failure so the core drops the frame."
- "Reach onnxruntime from the models helper only through `ort-sys` with `disable-linking`, so the program keeps the one copy that sherpa-onnx links."

### Settings panel with a fixed height, live transcript in the document

##### log-ui4
1. Settings tab: fixed. Card removed; sub-tab bar + non-natural tabset filling the height (flex), each panel absolute, scrolls inside with fade. Checked 1440x900 (600px), 1040x640 (340px), 2560x1440 (1140px): same height for all four sub-tabs.
   AGENTS.md proposal: "Make a panel with tabs fill the available height of the view and never size to its content; each panel scrolls inside itself."
2. Document live: fixed. meeting-document.ts follows a LiveModel (bridge.live + subscribe) when host.recording() is the opened meeting; shows partial/final/formatted + Ver original; stops on close or when the recording ends, then reloads. Added `recording()` to the document Host (meeting-library.ts, one line, outside my list). Not exercised live in the browser (preview library opens the running meeting as the live view); device check: open a recording meeting's document.


## Third round: settings, Tu voz, glossary and UX (2026-11-30)

The owner reviewed the settings and Tu voz on the M3, asked for one Inteligencia tab with collapsible sections (mockup 16), a simple glossary (one list of words used by Whisper's initial prompt and by the Formato prompt; no base or domain glossaries), voice enrollment with an explicit microphone choice (never the system default), icon-only buttons for universal actions, and a UX review for non-technical users (scratch report summarized below; quick wins applied, the larger redesign mocked up in mockups 17, 18, 19 and waiting for approval). The fixers' logs:

### Panel focus and self-hiding

focus fixes: (b) own SCK capture shows the Control Center item, which the cover read as another app (Presentation.swift reads only the label, not who records); now ignored while a meeting records with shared screens on, plus 4 s tail. (a) LA prompt: panel::refocus after UnlockMeetings/CreateMeetingRecoveryPhrase when started from the focused panel. Floating logic uses orderFrontRegardless, no activation: clean.

### Settings: downloads control, model management, cadence in seconds

##### Meetings settings redesign (log-settings2)

##### Built
1. Downloads: `ModelStore::{pause,cancel,delete}` (`meetings/models.rs`). Pause stops the read and keeps the `.part`; Resume is `download` again (existing Range resume); Cancel deletes the part (also when paused); `ModelStatus::Paused`, `ModelState.disk`. Requests `PauseMeetingModel`, `CancelMeetingModel`, `DeleteMeetingModel` (Local-only, not read, run local; listed in `remote.ts` local set and the dispatch tests).
2. Models tab (`src/meetings-models.ts`): per model name (catalog), "Used by", size on disk, progress bar, Download / Pause / Resume / Cancel / Delete; Cancel and Delete ask in a row under the model (Keep is focused), Delete says what stops working. Engine dialog shows Pause/Resume for Gemma.
3. Sub-tabs: General · Formato · Resumen · Modelos · Conexión · Privacidad. Flat rows with hairlines, no sub-row indent, spacing tokens.
4. Suggested: `State.suggested` (from `effort::suggested`), line "Sugerido: GPT-6 Luna · esfuerzo bajo" + "Restablecer sugerido" (disabled with tip when already it).
5. Picker descriptions wrap (`.meetings-engine-item .setting-note`).
6. Conexión: tips on both options; "Otro dispositivo" is `aria-disabled` with tip and a note + link to Devices (`host.openDevices`).
7. Cadence: presets 30 s, 1, 2, 5, 10 min + Personalizado (number + Minutos/Segundos, 30 s to 4 h), cloud warning under 5 min. Saved as `liveSummarySeconds`; old `liveSummaryMinutes` migrates in `Settings::migrate` (called from `Preferences::migrate`), old words read as 300/600/0.
8. Widths checked in the browser preview: 1040x640, 1440x900, 2560x1440 (1920 not separately: same layout rules); WebKit (playwright-core from scratchpad, cached webkit build) at 1040 and 1440: Summary, Models, Connection.

##### Verified by
npm run build, npm run test:web (9 pass), npm run check:platform, cargo test (see report).

##### Not verified
Real downloads with pause/resume against a real host on a device (unit tests cover the stop flag, Range resume existed). Preview only simulates progress.


### Icon-only universal actions

##### Icon-only buttons (meeting-document/library/view/live/floating/voices)
Changed to icon-only + tip + aria-label (shared `.icon-button`, `tipped`):
- doc transcript Expand/Restore (tip follows state); transcript panel Close (now with tip)
- live recording Pause/Resume (icon swap pause/play, tip follows state; CSS `.live-pause` in meeting-live.css)
- library search note Download (embedding model)
Already icon-only (unchanged): doc menu "...", new folder, sort, lock, funnel, column toggle, search clear, folder row actions, picture prev/next/close, library yes/no confirm, live window (PiP), summary refresh, floating-window controls (all `.float-button` with tips), token add/remove.
Kept with text: Record/Stop, Mark (bookmark not universal), Transcript toggle (file-text), Regenerate summary (disclosure trigger, opens a form), Make summary, Regenerate run/Yes/No (confirmations), Accept/Edit/Save title, unlock/recover (fingerprint/key), filter clear, voice Save/Yes/No/Other, live Retry, audio settings, floating "View" (external-link).
Checked in preview at 1440x900 and 2560x1440 (30x30 buttons, state swap OK). Build, test:web, check:platform green.

### Tu voz enrollment and the glossary

##### Log: "Tu voz" enrollment and the glossary

##### What was built

##### Tu voz (Ajustes -> General)
- Wire (`src-tauri/helpers/wire/src/lib.rs`): `Request::Enroll` (audio follows the JSON, answer is `Heard` with one `Voice`), `prompt` on `Transcribe` and `Provisional` (`#[serde(default)]`, bounded by `MAX_PROMPT` 400 bytes).
- Model helper (`.../transcriber/helper/src/main.rs`): `enroll`: VAD spans (`speech_spans`, split out of `speech_only`), speech only, windows of 8 s, WeSpeaker embedding of each, mean of unit vectors, normalized; `speech_ms` = speech found. No new model.
- Trait `Listening` (`platform/transcriber.rs`): `enroll(&[f32]) -> Voice`, and `prompt` on `hear` / `hear_now`. macOS adapter and fake updated (fake records `prompts` and `enrolled`).
- Capture: `Source::Microphone` (`platform/meeting_audio.rs`), `{"cmd":"capture","scope":"microphone"}` in the Swift helper (`native/capture/main.swift`: no tap, same `Microphone` class, same default input / permission path).
- `src-tauri/src/meetings/voice.rs`: `Enrollment` (state `idle/asking/listening/working/done/failed`, level, seconds). Asks the microphone like Grabar (`request_microphone` when `NotAsked`), 30 s in memory, `enroll`, needs >= 10 s of speech (`meetingVoiceTooShort` otherwise), stores through `Vault::put_owner_voice`; audio dropped when the function returns. Refused while a recording runs (`meetingVoiceBusy`).
- Vault: records `OWNER_VOICE` (13) and `GLOSSARY` (14) in the library, both in `REPLACED`; `put/owner_voice/delete_owner_voice` (library rekey, same method as `delete_known_voice`, which now also keeps the two new kinds).
- Transcription (`transcribe/mod.rs`): reads the print once per meeting (`Ledger::enrolled`); with a print the microphone is also measured (`voices=true`); `voices::identify` labels a matching voice "you" on any channel; unmatched mic voices become book voices (room), a voice too short to measure on the mic stays "you"; without a print nothing changes.
- Dispatch (all Local-only): `GetMyMeetingVoice`, `StartMyMeetingVoice`, `WatchMyMeetingVoice` (poll), `CancelMyMeetingVoice`, `DeleteMyMeetingVoice`; also in `src/remote.ts` and the dispatch test list.
- UI: `src/meeting-my-voice.ts` (row, in-place ask under the row, window `#meetings-myvoice-window`), strings in `src/messages.ts` (EN/ES, reading text per language), CSS in `src/meetings.css`, preview data in `src/desktop.ts` (the sample reading takes 6 s).

##### Glossary ("Palabras de tus reuniones")
- Placed in General, not Formato: it feeds the transcript (Whisper) as much as the formatting, and Formato is only the engine profile.
- `src-tauri/src/meetings/glossary.rs`: `clean` (tidy, no repeats, <= 60 words, <= 40 chars, no control chars), `prompt` (words joined with ", ", <= 300 bytes, whole words), `format_words`.
- Whisper: `FullParams::set_initial_prompt` (whisper-rs 0.16) only when the prompt is not empty. whisper.cpp keeps at most `n_text_ctx/2` = 224 tokens of prompt and `no_context` does not clear the initial prompt (read in `whisper.cpp` `whisper_full_with_state`).
- Format prompt (`summary/prompt.rs::format`): with words, adds rule 6 ("fix a misheard term only when the context makes it clear ... Never invent") and a `THE PERSON'S WORDS` untrusted part; with none the prompt is the same as before.
- Dispatch: `GetMeetingGlossary`, `SaveMeetingGlossary { words }` (Local-only; save answers the cleaned list).
- UI: `src/meeting-glossary.ts` (field + chips, fade in/out, Enter adds).

##### Tests added
- `transcribe/tests.rs`: matching segment is "you" on mic (room) and meeting channels, others keep voices; no print = mic not measured, "you"; print in vault = mic measured; words reach the Whisper prompt, empty list = empty prompt.
- `voice/tests.rs`: reading keeps only the print and hears only the microphone; too little speech is not kept; microphone asked once / denied; cancel; delete removes the print and keeps words and known voices.
- `summary/tests.rs`: words reach the format request as context; empty list changes nothing.
- `glossary.rs`, wire (`Enroll`, prompt bound), macOS `meeting_audio` encode.

##### Verified by
- `cargo test --manifest-path src-tauri/Cargo.toml`, `cargo test` in `helpers/wire` and in the model helper, `npm run build`, `npm run test:web`.
- Browser preview (Chromium) of the General tab, the window, the glossary chips and the delete question. Not WebKit.

##### Not verified
- Real microphone reading and the real helper `Enroll` (device only). The real-model tests do not cover `enroll`.
- Label quality of "Tú" in a room (threshold 0.752 cosine, as the voices book).

##### Notes and follow-ups
- `npm run check:platform` already fails on HEAD: `dispatch.rs` has 161 system-specific lines, 160 allowed (not from this change).
- Enrollment loads all four models (Whisper large included) only to embed: simple but slow to start (seconds). A smaller embed-only mode is possible later.
- whisper-rs leaks the prompt string it is given (no `Drop` for `FullParams`), about 300 bytes per chunk, only when words exist.
- The test `remote::server::tests::the_helper_runs_the_shell_in_a_terminal...` failed once under load (Ctrl-C job control), unrelated.


### Tu voz: microphone flicker, input choice, window redesign

##### Log: Tu voz, microphone indicator and input choice

Commits: f982534 (backend, helper), cd6e6c9 (window).

##### Cause of the blinking indicator (from code, not reproduced on a device)
- Rust side is innocent: `watchMyMeetingVoice` only reads memory; one `open()` and one `Capture` per reading (now asserted in a test).
- Swift `Microphone.install()` (main.swift) rebuilt the whole AVAudioEngine on every `AVAudioEngineConfigurationChange` and every default-input change, and always did `AudioUnitSetProperty(CurrentDevice)` even to the device it already used. A new engine can post its own configuration change right after it starts (the old comment says so), so install -> start -> change -> rebuild (300 ms) loops, and each pass closes and opens the input: the system indicator blinks.
- Fix: no rebuild while the engine runs on the wanted device; never set the device it already uses; at most 4 set-ups in 10 s then `failed`. Applies to recordings too.

##### Built
- Helper: `inputs` event from the Watcher (UID + name, on change), `capture` takes `device`, `inputGone` failure, loop guard.
- Platform: `Source::Microphone(Option<String>)`, `Event::Inputs`, `InputDevice`; macOS adapter parse/encode + tests; fake gains `hold`.
- `meetings/voice.rs` rewritten as a window session (open once, ready/recording/working/done/failed, devices, gone, heartbeat 10 s). Dispatch: `OpenMyMeetingVoice{device}`, `FinishMyMeetingVoice`, `CloseMyMeetingVoice` (Local-only), plus Start/Cancel/Watch.
- UI: `meeting-my-voice.ts`, index.html window, CSS, strings, preview data (inputs, too short, cannot open, gone), storytelling section 8, AGENTS.md line.

##### Verified
cargo test (1 flaky ssh test passes alone), npm run test:web, check:platform, test:capture, swift typecheck arm64 14.2, browser preview of ready, recording, enough, done, too little speech, failed, gone.

##### Not verified
Real device: indicator behaviour, real input list. WebKit. `npm run build` currently fails on `src/meetings-models.ts` (TS2366) because another agent's uncommitted `voices` model kind is in the tree; not from this change.
Open: a recording started while the window holds the microphone opens a second capture helper (not guarded).

### Inteligencia tab with collapsible sections, tooltip opacity

##### Inteligencia tab (mockup 16)
- Done: four sub-tabs; Inteligencia with three disclosure sections (state in localStorage `lazy-worker.meetings.intelligence`, added to check-meeting-leak list as `meetings.ts: 2`). No remembered sub-tab existed, so nothing to migrate.
- Engine window now only adds an engine (catalog, form, plan sign-in); the radio list view and `localRow/planRow/serverRow` were deleted. Task menus choose engines; a provider never used here opens its form to ask the model.
- Decisions: kept the 10 min preset (default is 600 s); kept the fallback switch as an indented row under Resumen; the plan disclaimer moved to the sign-in view; Cerrar sesión is disabled with a tip while a task uses the plan.
- Backend: added `ModelKind::Voices` (Whisper and the voice models are two downloads; recording needs both). Names from `models.rs`; stale "3D-Speaker ERes2Net" fixed to WeSpeaker ResNet34.
- Tip bug: cause confirmed (`.reason[data-blocked]` has opacity .53; the `::after` tip is its child). Fix in style.css: an element with `.tip`/`.reason`+`data-tip` is never dimmed, its children are. Audit: also `.device-name` (leaving/locked rows) dimmed the name tip; fixed in devices.css. Checked, no change: `.device-rows[data-paused] .controller-row` (inert), `.route-group[data-unavailable] .route-options` (pointer-events none, keyboard focus tip would be faint), `.settings-presentation .switch` (no tip), run-for toolbar and accessibility buttons (tips on wrappers).
- Verified: WebKit (Playwright) at 1040x640, 1440x900, 2560x1440, collapse/expand each section; Chromium in-app at 1040. Blocked "Otro dispositivo" tip opacity 1 in WebKit.
- cargo full run showed 3 failures in transcribe/ssh tests that pass in isolation (`meetings::` 269 ok); other fixer's area / flaky.
- AGENTS.md line proposal: "Put `data-tip` on an element that is never dimmed: a tip takes the opacity of what draws it. `.tip`/`.reason` carriers dim their children (style.css), never themselves."

### UX quick wins for non-technical users

quick wins 1-8 done; see commits

### First use (redesign block 6)

- `meetings::State.microphone` (`allowed`, `notAsked`, `denied`) from `MeetingAudio::microphone_access`. Dispatch: `AskMeetingMicrophone` (Local-only, not a read, runs on the device of the window), which asks with no lock held and answers the new state.
- `Settings::first_use_done`; set at launch when the vault file exists. The webview: `src/meetings-primer.ts`.

### Settings in four tabs, model rows that say their use, compact local model

The owner asked, while downloading on the M2 Max: the model tip never showed, a row did not say which model it downloads, why five models, the Intelligence pane lost its top edge on scroll, and Set up scrolled without saying anything.

- Tabs General · Summaries · Models · Privacy (`meetings.ts`). Summaries holds three sections that fold: who writes the summaries and the tasks open, Advanced closed. After beta.12 the owner saw a double line between sections (the last row's hairline and the divider `--space-m` under it): the fold panel now pulls up 1px so the divider lies on that hairline. The tab panel is the glass frame and `.meetings-panel` scrolls inside it, so rows never paint over the inset edge. `showModels()` opens the Models tab from General and from the downloads notice.
- Tip: `.meetings-label-line` cut its `::after` tip (`overflow: hidden`); now `overflow: visible`.
- Model rows: the second line is `standing` and the model name: before the download Needed, Optional or "Needed: Formatting, Summary"; after it "In use: …" or "Not in use". The local model counts as needed only while a task runs on this device (`neededNow`), so the sums follow the real settings. The first steps always say Needed.
- Set up opens the first steps at the step that waits (`primer.open`); `firstOpen` checks both engines.
- Local model by memory: `MeetingSupport::memory` (`hw.memsize`), `ModelStore::new_for`, `fit()`: Full from 24 GiB, Compact (Gemma 4 E4B Q4_0, 4.6 GB, `ggml-org/gemma-4-E4B-it-GGUF` at the same commit) under it, Short (a warning on the row and in the first steps) under 16 GiB. A device keeps the version it has; delete removes both. No size menu.
- `meetingsLocalLoadFailed` when the helper cannot load the model, in place of the missing-download message.
- Preview: `?memory=16`, `?memory=8`.
- Quality of the compact version, measured on this M2 Max (64 GB) with `npm run test:models` (`the_compact_local_model_formats_and_summarizes_a_short_meeting`, the short Spanish meeting of the full test): formatting plausible on all three lines in both; the summary keeps the same decision, task and open question, cites only real lines, and ignores the line that gives orders. Q4_0 kept the deadline of the task ("antes del viernes diez"), Q8_0 dropped it. Summary pass 4.3 s (Q4_0) and 5.7 s (Q8_0). Not measured: a long meeting, and speed and memory on a 16 GB device (the M3), which decides whether `COMPACT_BELOW` and `SHORT_BELOW` are right.

##### Verified
`npm run check`, `npm run test:web`, `npm run build`, `check:platform`, `check-meeting-leak` (WebKit), cargo test (1068 passed), `check:rust`, both real engine tests; the four tabs, the rows with `?memory=16` and `?memory=8`, the tip, Set up and the scrolled edge in the preview and in WebKit at 1040×640.

### Model rows that never move, Cancel with a bin, the summaries step

After beta.12 the owner saw the bar of a model row jump left and right when a download started or resumed, and the question of Stop grow the row and type itself in: each state of the end of the row opened and closed by its width (`max-width` 0 to 420 px) in a line aligned to the right. Now every state sits in one grid cell and only fades (`.meetings-stack`, `.meetings-fade`; the empty lines let a press through). Cancel pauses and turns the cross into a bin, with an amber note under the name; a second press deletes, play takes it back. Delete of a model that is here arms its bin the same way. The question with Stop and Keep going is gone.

In the first steps the Sign in under the cards looked like a second Continue. The chosen card now carries its action on its own line (log-in or plus icon, no arrow) and says it is ready in its note; the foot says why Continue waits, as every step does. Choosing this device made the window grow and scroll: the Downloads step gained the local model row and was the tallest. The window now measures its pages on open with every model row in place.

Verified in WebKit: the bar stays at one place from Download through pause, bin and resume (x and width constant), the row only grows by the note; the window keeps 729 px through the three choices with no scroll.

### Your voice that connects, a phone as microphone, helpers of a local copy

The owner, after beta.13: the Summaries sections showed their content before the line under them arrived; the cloud note had another height than the rows; macOS asked "(null) differs from previously opened versions"; Your voice stayed at "Measuring your voice… 30/30 s" with AirPods; with the iPhone as microphone it said that Meetings could not listen, although the meeting used that microphone; and the window felt odd as a whole.

- Folds: the content of a section fades in after 70 % of the height (`transition-delay`), so the line arrives first. The cloud note is a `notice` (cloud icon) with the room of a row.
- "(null) differs…": a local build and the release signed the sandboxed helpers with one identifier, so they shared a container bound to the first signature. A local copy now signs `<identifier>.dev` (`build.rs`, `sign-helpers.mjs`); the release keeps the plain one. The person may answer that prompt once with Open Anyway.
- Phone as microphone, measured with a probe of AVAudioEngine on this Mac: cold, it opens at 24 kHz and posts `AVAudioEngineConfigurationChange` about three times in 5.4 s, with no buffer; warm, it gives audio 0.2 s after one restart. The capture helper counted those restarts as rebuilds and gave up after four in ten seconds. It now counts a set-up that gave no sound apart (at most eight in twenty seconds). `voice.rs`: `connecting` until the first sound (Started is not ready), `FIRST_AUDIO_WAIT` 20 s, then `meetingVoiceNoSound` that names the input.
- AirPods at "Measuring 30/30 s": not reproduced. Likely the model helper waited on the macOS prompt above while the window showed no activity. The window now says that measuring can take up to a minute, with a sweeping bar and no count.
- The window, redesigned: the input and a level meter of segments (as the system's input level), the text with a red edge while a reading runs, and one place of one height for the state (spinner and "Connecting to {name}…", the hint, the red dot with what is left and the seconds, the sweeping bar, the green check, or a notice with the reason). The window keeps 479 px in every state.

##### Verified
`npm run check`, `npm run test:web`, `npm run build`, `check:platform`, `check:rust`, `test:capture`, cargo test (1069 passed, new `an_input_connects_until_it_gives_sound_and_one_that_gives_none_says_so`), the Swift typecheck of the capture helper (arm64, macOS 14.2), `codesign -dv` of the debug helpers (`.dev`). WebKit: the fold frames (content at opacity 0 until the line is in place), the cloud note, and Your voice in light and dark through connecting, ready, recording, measuring, done, and no sound, each at the same height. Not verified: a real reading with the iPhone and the AirPods on this Mac (the owner's test).

### The iPhone as microphone, measured again after beta.14

On beta.14 the owner's iPhone still gave no sound in 20 s, and the spinner wandered. Probes against that iPhone on this Mac: a new `AVAudioEngine` for each format change (what the helper did) needed 9 set-ups and 42 s for the first sound, and once gave none in 25 s; starting the same engine again with the new format gave sound in 2.9 to 6.2 s. The helper now restarts the same engine for a change of the same device (`restart`), and still builds a new one when the device changes or the restart fails. A change that leaves the engine running at another rate restarts it too (`tapRate`). The spinner turns its HTML wrapper: WebKit turned the SVG around a corner.

##### Verified
Swift typecheck (arm64, macOS 14.2), `test:capture`, a probe with the helper's new logic twice against the iPhone (sound at 6.2 s and 5.3 s), and the spinner's center steady over 8 frames in WebKit. Not verified: the built helper inside the app with the iPhone (the owner's test).

### Your voice on beta.15: the vault locked, and the iPhone connected twice

The owner read the text with the iPhone on beta.15. The input stayed open, but after Finish the window measured, connected to the iPhone again, and then said that the meetings were locked; the spinner still wandered.

- The vault locks by itself when the screen locks or after 10 minutes with no input (`Vault::tick`), and nothing held it during a reading, so the voiceprint found it locked. A reading now holds `Vault::recording` from Start until its voiceprint is kept, and Start opens the vault first (`readable`), in case it locked while the window waited.
- The input closed for the measure and opened again after it, so a phone connected again. The model now measures on a scoped thread while the loop keeps the input open (the helper drops audio when the queue is full, so nothing grows), and a reading with too little speech starts again on the same input.
- The spinner: WebKit of the tests showed it turning around its center, the app did not. It is now a CSS ring, no SVG.
- Testing on this Mac: a "Lazy Worker Dev" build (`com.rendis.lazyworker.dev`, docs/development.md) with its own data folder and Keychain names, its models copied as an APFS clone from the installed app.

##### Verified
cargo test of `meetings::voice` (12, new `the_vault_stays_open_from_a_reading_to_its_voiceprint_and_the_input_stays_open_while_it_is_measured`), `npm run check`, the ring centered over 8 frames in WebKit. Not verified: the dev build with the iPhone (the owner's test).

### Lazy Worker Dev signed with the release's certificate

The owner asked why the dev copy is not signed with the same certificate, so its permissions stop asking. The Keychain names chose a release by its signature alone, so a dev copy with the Developer ID would have used the installed app's items and overwritten its vault key with the key of a new, empty vault. A release is now the release's identifier and a Developer ID signature (`released`, a signing requirement with `identifier`), and `sign-helpers.mjs` gives the helpers `.dev` by the same rule. `npm run build:dev` builds Lazy Worker Dev signed with the Developer ID, checks that every Meetings helper carries `.dev`, and with `--install` puts it in /Applications.

##### Verified
`codesign --verify -R` with the release requirement: the installed app passes, Lazy Worker Dev (team 2WH229684V) does not; its Meetings helpers are `.dev`, the Activity helper keeps `activity-helper`; the Rust test that the release identifier is the one of `tauri.conf.json`. Not verified yet: that the microphone permission survives the next dev build (needs one grant, then a rebuild).


### The microphone on AVCaptureSession: the chosen input stays chosen

In Lazy Worker Dev the owner chose the iPhone in "Tu voz": the phone connected, then let go, and the level moved with the AirPods. Core Audio named the capture helper's input: the AirPods, the default input. The helper's log showed why: it set the iPhone on the engine's unit (`142 → 85`), and two seconds later AVAudioEngine moved it back to its default-device aggregate (`85 → 142`, `CADefaultDeviceAggregate`) from a thread of its own. Apple documents that the input node "communicates with the system's default input" (`AVAudioIONode.h`, quoted on Apple Developer Forums thread 71008), so a device set on its unit is not supported, and other projects met the same fall-back and format-mismatch crashes (charlesponti/ponte#19, llfbandit/record#634, pasrom/meeting-transcriber#816, eichann/ai-company-builder#109). `Microphone` now records through an `AVCaptureSession` with the device of the wanted UID (`AVCaptureDevice.uniqueID` is the Core Audio UID: the built-in microphone, the AirPods and the iPhone all matched), and `AVCaptureAudioDataOutput` gives 16 kHz mono float, so the device's own format changes need nothing. It follows the same device as before (the chosen one, else the followed program's, else the default), is set up again only when that device changes, on a runtime error, or on a disconnection, and its timestamps go from `synchronizationClock` to the host clock.

##### Verified
The helper driven as the app drives it, on this Mac, with the process input read from Core Audio every 2 s: the iPhone for 22 s (sound at 2.6 s, no set-up again, the process on the iPhone at every read), the built-in microphone (6 s), and the default input with no choice (the AirPods, 6 s); 16 kHz samples whose timestamps span the same time as the audio (19.66 s for 19.66 s). Not verified: a recording that follows a meeting program's input, and the owner's reading in the dev build.

### Your voice reads along: no Start, words marked as they are heard

With the iPhone working, the owner found the window odd: they had read the whole text, Finish waited for the seconds to run out, and the end said that the meetings were locked. They asked for a window that listens once a microphone is chosen, marks the words as it hears them, and finishes by itself at the end. They also asked why the vault must be open, and why it is not asked for first.

- The vault must be open because the voiceprint is biometric data, kept only encrypted in the vault (`OWNER_VOICE`). Opening the window asked nothing: with "Require Touch ID" on, `readable()` does not open a locked vault, so the reading ended in `meetingsLocked`. The window now opens the vault first through `openVault` in `meetings.ts` (the explanation of `askPermission`, then Touch ID), the same path as Record.
- No Start: `OpenMyMeetingVoice { device, language }` listens from the first sound into a rolling buffer (at most 30 s). Every 0.7 s of new audio, a quick reading of the last 6 s (`Listening::hear_now`, 0.30–0.37 s for 2–8 s of audio, measured above) gives `heard` and `heardCount`. That text is provisional and never kept.
- `src/meetings/voice-reading.ts` turns those moving windows into a place in the text: the next word, a skipped word confirmed by the word after it, or three words in a row further on. Words compare without case or accents, and a long word may differ by a letter. The place only goes forward.
- Finish opens at 60 % of the text; the last word (or the one before it) finishes by itself. "Enough speech" is now only the `MIN_SPEECH_MS` (10 s) check at the measure, never a loudness threshold in the window. Start over drops the audio and the marks and keeps the input open.

##### Verified
cargo test of `meetings::voice` and dispatch (82), `npm run check`, `npm run check:rust`, `npm run test:web` (27, `voice-reading.test.ts` new), and the browser preview: the words marked as the sample reads, Finish at 60 %, the end saved by itself, and "too little speech" starting the marks over. Not verified: the real-model quick reading under `cargo test` (the helper did not load there, `meetingsModelLoadFailed`), the layout in WebKit, and the owner's reading in the dev build.

### A recording with no meeting: the lid, the floating window, the waveform and "you"

The owner recorded with no meeting open and found six things. The lid notice said the built-in microphone was off while the text was being written. The modes of the floating window jumped under the pointer, the window kept one width for one column and for two, and its corner neither showed the resize cursor nor resized. "Actualizar resumen" read as text, and Mark seemed to do nothing. The waveform of the panel moved by itself. Their own voice showed as «Persona 1», and the text came late and stopped while they talked.

- Lid: the helper checked the default input, so a closed lid warned even while the recording used another microphone. It now checks the input in use (`microphoneInUse`).
- Floating window: the modes are one segmented control with a sliding pill; one column takes `Slot::Single` (400×420) and Both `Slot::Wide` (660×420), each with its saved size; the corner calls `startResizeDragging("SouthEast")`. Update the summary is the `sparkles` icon, and a mark shows at once as its own line in both live views.
- Waveform: the recorder sends `meeting-level` (the loudest RMS of each channel in the last 90 ms, mapped from -60..-10 dBFS onto 0..1), and `drawLevel` sets the bars from it. Silence is a flat line.
- "You": the microphone was measured phrase by phrase against the clustering threshold (cosine 0.752), and the person's voice on another input than the one of the print fell outside it. On the microphone the person is now "you" unless a voice is clearly another: a likeness under `DISTINCT` (0.4) over at least 4 s of speech. WeSpeaker gives different speakers cosine scores near 0; `DISTINCT` is our bound, to check against the diagnostics, not a published one.
- Diagnostics (Dev only, `meetings-diagnostics.log`): `voice` lines with the likeness of each measured voice, `final` and `glance` lines with the audio length, the wait in the queue, the model time and how far the text is behind, and `phrase` lines with the quick readings skipped because the writer was busy. They say where the delay comes from before anything changes there.

##### Verified
cargo test (1075, new: the level meter, "you" on the microphone, the slot of the floating window), `npm run check`, `npm run check:rust`, `npm run test:web`, `npm run test:capture`, the dev build. Not verified: the resize cursor and the native resize in the non-focusable floating window, the waveform with real audio, the likeness numbers of the owner's voice, and the causes of the delay (the diagnostics are for that).

### Everything flows, lines are marked, a title from the start, and the live meeting is a place

The owner used the dev build in a meeting and found the floating window abrupt: a mode change resized at once, the summary and the lines appeared in blocks, the list jumped to the end while they read back, and "Ver original" was a word. "Marcar" marked a moment that had already passed. In the panel the waveform barely moved, Inicio offered Record during a recording and showed the recording as a bare red dot, the lid note stayed while the iPhone was the microphone, the live view had no way back to the library, and the title came only after the meeting.

- Floating window: `MeetingWindow::reshape` moves the frame with AppKit's animation (`setFrame:display:animate:`) while the columns fade out and in. New words type in (`typeText`), summary items grow and type in, an owner and date come after the words, and a list follows its end through `followEnd` until the person scrolls back; then a round "to the newest" button brings them back. "Ver original" is an icon.
- Marks: a hover on a line shows one bookmark button; a marked line is highlighted. It is saved by segment id (`Change.mark`, record `MARKED`, which an older build skips), and the summary covers every marked line (`prompt::marked`). The Mark buttons and `MarkMeetingMoment` are gone; old `MARKS` still count.
- Title: running summaries now propose a title (they were told to leave it empty), and the first running pass comes at 60 words unless the schedule is off. The floating window accepts it in one press (it takes no keyboard focus, so Edit opens the app). The floating window may send `updateMeeting` only with a title or a mark (`Change::is_live`).
- Panel: the waveform is a strip of the last moments, in the color of who spoke, with a scale that lifts quiet speech. Inicio hides Record while recording and lists the recording first with its title and running time. The live view's chevron leads to the library while the recording goes on, and shows the floating window; "En curso" leads back. The transcript scrolled already: the old follower pulled it back down.
- Lid: the note is taken away on the next route that is not cut.

##### Verified
cargo test (1077; new: a line marked and unmarked survives a restart, the early title and a schedule that is off, the floating window's narrow `updateMeeting`, the lid note going), `npm run check`, `npm run check:rust`, `npm run check:platform`, `npm run test:web`, the dev build, and the browser preview (marking on hover, the title bar in the floating window and its Accept, streaming words and the end button, the waveform, the Inicio row, leaving and coming back to the live view). Not verified: the animated native resize of the floating window, the early title with a real engine, and the lid note with a real closed lid and iPhone.


### Who speaks when: offline diarization of the whole meeting (FluidAudio)

In a Teams test on the M3 many different people were all "Persona 1". The cause is the clustering of `voices::Book`: it joins the voices of each chunk one at a time and collapses different people into one voice (IS1009a, four people: one label live and final). We measured community projects before writing more of our own, on four AMI meetings (ES2004a, IS1009a, TS3003a, EN2002a, Mix-Headset, CC BY 4.0), with two scores: DER, and the phrase error, the share of phrase time whose label is the wrong person (labels matched one to one with the reference).

| System | DER | Phrase error |
|---|---:|---:|
| Ours before (sherpa-onnx per chunk + `Book`) | 48.2 % | 17.6 % |
| LS-EEND (FluidAudio), DIHARD3 and CALLHOME variants | worse than ours | — |
| FluidAudio offline (pyannote community-1 segmentation, WeSpeaker, PLDA, VBx) | 24.9 % | 7.8 % |

LS-EEND only won in its AMI-trained variant (in-domain), so it was dropped. FluidAudio's offline diarizer won by a wide margin. It is offline, so a simulation chose how to use it live: a full diarization at intervals, every phrase relabeled by the newest one, a new phrase named by the nearest speaker in between. First at 30 s, then every 60 s: 13.4 % live, 7.5 % final (60/120: 15.3 % and 7.4 %). The cost grows with the length of the meeting, so a run waits at least ten times as long as the last one took.

- `platform::Speakers` (`platform/speakers.rs`), its macOS adapter (`platform/macos/speakers.rs`), a fake and the unsupported answer. The helper `meetings-speakers` (`platform/macos/speakers/helper`) is a Swift program on FluidAudio v0.18.5 (commit `84f3724a`, the `Diarizer` trait only), in the App Sandbox with no network, `minos 14.2`, signed `com.rendis.lazyworker.speakers` (`.dev` for a copy that is not the release). It keeps the meeting channel as one Int16 stream (up to 4 h, then `meetingsSpeakersFull`) and answers `listen`, `refresh` (all of the stream) and `who` (stretches against the speaker centroids of the last refresh). Frames: `meetings_wire::speakers`.
- The 21 model files (`speaker-diarization-coreml` at commit `df2625ac`, about 21.6 MB, the files that FluidAudio v0.18.5 reads) are pinned by size and SHA-256 in `meetings::models::SPEAKERS` and belong to the Voices row (`open_speakers`). They reach the helper as descriptors 3 to 23.
- `build.rs` vendors FluidAudio itself: SwiftPM hangs on this machine while it downloads the binary artifact that FluidAudio's manifest names (NeMo text processing), in the harness and in a terminal alike. `vendor_swift_package` clones the tag, checks the commit, downloads that zip with curl against its checksum, and points the manifest at the local copy.
- `meetings::transcribe::speakers::Diarist`: a thread per recording that feeds the stream (`Clock` fills a hole up to 5 s with silence and skips a pause), diarizes after 30 s and then every max(60 s, 10 × the last run), and once more at the end. The writer applies each run (`apply`): its speakers take the meeting's voices one to one by shared time (`assign`), a phrase is relabeled only while its label is still the one the writer wrote (the person's own changes stay), and the voiceprints are the mean sound of each voice's phrases. A phrase between runs takes `who` (it waits 1 s, the helper may be diarizing), else the nearest print, else who spoke last. Without the models, the voices of the transcriber decide as before, `Book::finish` included. `Book` gives every voice id (`fresh_id`), so the microphone's room voices never collide with the diarized ones.

##### Measured through the real pipeline
The four AMI meetings through `Transcription` with the real model helper and the real speakers helper, fed at 4 × real time: phrase error 8.6 % final (5.0, 7.9, 2.8, 12.7) and 12.9 % as each phrase was first shown, against 17.6 % before. The writer was never behind; the final run took 6 to 26 s after the end. The speakers helper peaked at 565 MB on the 36-minute meeting. One diarization of a 92-minute stream (the four meetings end to end) took 29 s, with a peak of 1.1 GB in the bench program, which also holds the audio as floats.

##### Verified
cargo test (new: the clock, the one-to-one assignment, two people who sound alike to one chunk told apart live and at the end with the fake diarizer, a device without the models keeps the old voices, the 21 pins in the helper's order), the wire crate's tests, `npm run check`, `npm run check:rust`, `npm run check:platform`, the helper's build (`minos 14.2`, sandbox entitlement only, identifier `.dev`). Not verified: a real Teams call, a bundled and Developer ID signed build (`scripts/sign-helpers.mjs` and the release check now list the helper), memory on an 8 GB Mac, and macOS 14 (FluidAudio #878: a BNNS crash there, which `.all` compute units avoid).

### The end of a call and the name of the meeting, from the call window

In a Teams test on the M3 the recording did not end with the call, and the title was the program and the time. The end of a recording that a program started was only its audio: no input and no output for 30 s. Teams is reported to keep its microphone open after a call, so that end never comes. During a recording the capture helper already looks at the windows of the meeting programs every second (Screen Recording is asked only when a recording starts with a picture setting on).

- The helper lists every window now, the ones off screen too, and sends `call` (`open`, `title`) at the start of a watch and on each change. `open` counts a call window of a program only (Teams, Zoom): a browser keeps its window when the call ends, and a page in another tab is not on screen, so a browser never ends a recording this way. A minimized call window, or one in another space, is still open.
- `Recorder::call_window`: once a call window was seen during the recording, its absence for `END_GRACE` (30 s) ends the recording, whatever audio the program keeps; a window that comes back takes the end away. It applies to a recording that the person started too, while it is not paused.
- `meetingName` (`Classify.swift`): Teams `Weekly sync | Microsoft Teams` gives `Weekly sync`, Meet `Meet - Event name` gives `Event name` (never its code), Zoom gives none. At most 120 characters, no control characters, checked again on the app side. `Vault::name_from_window` keeps it in `Meta.window_title` (a new field with a default, which the stable release ignores) and proposes it as the title while the title is the recorder's own; a summary then proposes no other title, since the meeting's own name is better than one made from the content.

Not covered: the start. Before a recording nothing watches windows (it would need Screen Recording at all times), so a call that starts while Teams still holds its microphone from the last one is not asked about. The Teams patterns (window title of a call, and that it closes with the call) are device checks.

##### Verified
cargo test (new: the recorder ends 30 s after the call window went and not before one was seen, another meeting's window changes nothing; the vault proposes the window's name and a summary does not replace it; the helper's `call` event is parsed and bounded; the screen watcher puts the name in the vault), `npm run test:capture` (the names of Teams, Meet and Zoom titles, a Meet code, a long name, a control character), `npm run check`, `npm run check:rust`, `npm run check:platform`, the capture helper's build. Not verified: a real Teams or Meet call.

### The floating window changes shape without a jump

In the Teams test the content of the floating window jumped while its width moved. Two causes, both measured:

- The glide was `setFrame:display:animate:`, whose time grows with the change (`animationResizeTime`: 0.35 s from one column, 420 × 520, to both, 900 × 600, on the M2 Max), while the page showed its columns again after a fixed 220 ms: in the middle of the glide. That call also blocks the main thread while it runs.
- The least size of the new shape went on right after the call. tao resizes a window at once to meet a new least (`set_min_inner_size`), so with a glide that does not block, a window that grows would jump to it.

`FloatingWindow::reshape` now glides in an `NSAnimationContext` group of a fixed 0.22 s (`RESHAPE_SECONDS`, none under Reduce motion) through the window's animator, and takes a `done` that AppKit calls when the group ends; the least size goes on there. A Swift measurement of the same calls: the group returns at once, the width moves from 0.02 s to 0.20 s, and the completion comes at 0.24 s; the page waits 220 ms and one more frame after its request.

##### Verified
The Swift measurement above, cargo test, `npm run check:rust`, `npm run check`. Not verified: the floating window itself during a recording (it needs a recording, and a recording asks this Mac for its permissions).

### The start and the end of a Teams call, from its power assertion

The window of the call (above) ends a recording, but the start stayed unseen: with no recording nothing watches windows, and Teams keeps its microphone open after a call, so the detector took the next call for the last one and never asked. meeting-transcriber (github.com/pasrom/meeting-transcriber, MIT, active) detects calls by the power assertions that the programs hold during them, read with `IOPMCopyAssertionsByProcess` (no permission, no window title), and its tests record the names it measured: Teams holds "Microsoft Teams Call in progress" during a call only (its "Video Wake Lock" stays without one), Zoom names its assertion after itself or with Apple's placeholder "Describe Activity Type" on a display-sleep type, and Webex says "On a call". We take those rules, not the code.

- The capture helper reads the assertions on each poll (once a second), finds the application of each process (the outermost `.app` of its path, so a helper of Teams counts as Teams), and marks a process of a call with `call` in its `processes` list, adding it when it has no audio open. Only the application goes to the app, never an assertion name. A probe of the same calls on this Mac answered with the assertions of caffeinate and two Electron apps, each with its application.
- `detect::Calls` learns the programs seen in a call since the app started. For them a meeting is the call (`meeting_in`), and a recording that they started ends `END_GRACE` after the call ends (`in_call`), whatever their microphone does. A program never seen in a call keeps the microphone as its sign, so a version of Teams without that assertion, or a renamed one, behaves as before instead of never being found.

##### Verified
cargo test (new: the next Teams call is asked about although the microphone stayed open after the one the person declined; a program seen in a call is a meeting only while the call lasts, and one never seen in a call keeps the microphone; the helper's `call` flag is parsed), `npm run test:capture` (the assertion rules of Teams, Zoom and Webex, the ones that never count, and the outermost application of a path), the probe above, `npm run check`, `npm run check:rust`, `npm run check:platform`. Not verified: a real Teams, Zoom or Webex call on this build.

### genai for the summary engines: not taken

We looked at genai (github.com/jeremychone/rust-genai, 0.7.7 of 2026-12-03, MIT or Apache-2.0) to replace the HTTP part of `meetings/engine/chat.rs` (545 lines). It could do the work: it takes our own `reqwest` 0.13 client (`with_reqwest`), our address and key (`ServiceTargetResolver`, `AuthData::RequestOverride` with headers, so the ChatGPT plan and Copilot too), a JSON schema answer, reasoning effort per adapter, and a normalized stop reason (`StopReason::is_max_tokens`). It is not taken, for three reasons:

- It reads an answer whole, with no bound. `chat.rs` bounds every body (4 MiB, 256 KiB of text, 64 KiB of an error), and a provider of the person's own address ("Otro proveedor compatible") is a trust boundary.
- It is async: the engines run on their own threads with the blocking client, so it needs a second client with the rules of `upstream::client` (TLS checked, no redirect, no proxy) and a runtime around every call.
- It saves about 400 lines and brings about a dozen crates (derive_more, serde_with, value-ext, regex, uuid, mime_guess, futures), while the parts that are ours stay ours: the plan tokens (`plans.rs`), the caps per service, the prompt and its parsing.

Look again if genai bounds the bodies it reads.

### The floating window says why the screen is not read

In the Teams test someone shared a screen, no picture was kept, and nothing said why. The watcher always publishes its state during a recording, and the panel's live view shows it, but during a call the person looks at the floating window, which never showed it. A missing Screen Recording permission, a call window that the watcher does not recognize, or a watcher that failed were all silent there.

- The floating window shows the panel's words (`screenWords`) in a line under the bar, which opens and closes like the proposed title (one `.float-notes` row holds both), only for `searching` ("no encuentro la ventana de la llamada"), `denied` and `failed`: what the person can act on or should know. Following a window, settings turned off, a pause and the end of the recording show nothing. Program names only, as in the panel.
- `npm run check:leak` drove a Mark button that the floating window no longer has (290dc86): it now marks a line from the button that its hover shows, and passes again in WebKit.

##### Verified
The preview (`floating.html?preview&screen=searching|denied`, and nothing for a followed window) in the browser pane and in WebKit (Playwright, 420 px wide), `npm run check:leak` in WebKit, `npm run check`. Not verified: the real window during a call.

The next Teams test answers what this line says while someone shares; that names the cause.
