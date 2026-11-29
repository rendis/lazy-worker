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
