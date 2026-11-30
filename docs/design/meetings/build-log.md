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

- Any real service: the ChatGPT backend (the request body, the headers and the stream shape come from LiteLLM's docs and what I know of the Codex client, not from a call), Copilot (no OAuth app exists), Gemini, Anthropic, OpenAI, OpenRouter. The device-code answers are from LiteLLM's code; a change on their side breaks the sign-in with `meetingsPlanFailed`.
- A route through another device (`Output::Device`): the closure is wired to `Providers::open_route` and tested only as far as "it is asked and nothing goes out directly". The listener it opens is the one of Proxy's Pass-through launch (tested there).
- The helper after Tauri's bundling and the release signing (the S3 open item applies to `meetings-llm` too), the hardened runtime, memory with Gemma E4B (8 GB), Zoom and a browser at once on 16 GB, the heat of live formatting during a call (the model stays loaded while a meeting runs and closes 3 minutes after the last pass), a real meeting of 60 minutes or more, formatting quality on real Whisper output (p6 measured synthetic chunks), and Intel (the bundle gets a stub).
- The layout of the picker in WebKit on macOS 12 (checked in Chromium only), dark mode and the Spanish text of the picker on a device.

### Open items

- **Register the GitHub OAuth app** (device flow on, Copilot Requests permission) and put its client id in `COPILOT_CLIENT_ID` (`meetings/engine/plans.rs`). Until then Copilot shows "Needs setup". Business and enterprise accounts need the same app approved by the organization.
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
