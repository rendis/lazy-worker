# Development

This guide covers running, building, and releasing Lazy Worker. See [System design](design/README.md) for request routing, the meeting pipeline and data storage. To propose a change, start with [Contributing](../CONTRIBUTING.md).

## Project layout

| Path | Holds |
| --- | --- |
| `src/` | The panel: TypeScript and CSS, no framework. One folder per feature (`home`, `meetings`, `devices`, `ai`, `awake`, `settings`), the component library in `ui`, the bridge to the native app (`desktop.ts`, with the browser-preview samples in `bridge/preview`) in `bridge`, the English and Spanish strings (`messages.ts`) in `i18n`, and the frame in `app` (`modules.ts` registers each tool). Features can import their own folder, `ui`, `bridge`, `i18n` and the registry in `app/modules.ts`. Run `npm run check:layers` to check the boundaries. |
| `src-tauri/src/` | The native app in Rust: the menu bar, the panel window, preferences, updates, and one module per tool. |
| `src-tauri/src/platform/` | Every system concern: one trait per intent, the macOS adapters, the unsupported adapter for other systems, and the test fakes. |
| `src-tauri/native/` | The Swift Activity helper posts pointer events and detects screen sharing. The separate meeting capture helper lives in `capture/`. |
| `docs/` | The user guide, this guide, the README images, and the [clay workshop](design/clay-workshop/README.md) that makes the tool clips. |
| `scripts/` | The release command and its update verifier. |
| [`AGENTS.md`](../AGENTS.md) | The project rules. They apply to every change, by people or by agents. |

## Run locally

Install Node.js 22.18 or a newer LTS release, Rust stable and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform. On macOS, install Xcode with its command-line tools. The Swift package for speaker recognition requires Swift 6.2. Install the native build tools with `brew install cmake meson ninja`. Meson and Ninja build the WebRTC echo canceller.

Allow time and network access for the first build. The echo canceller fetches Abseil and links it statically. On Apple silicon, [build.rs](../src-tauri/build.rs) also fetches pinned dependencies for the Meetings helpers, including the TinyASR library sources (for its language detector), sherpa-onnx and FluidAudio. Cargo builds transcribe.cpp from its crate, which needs CMake. Ubuntu uses the same speech helper, with `speakrs` for speaker recognition. The app targets macOS 12. The build script sets `MACOSX_DEPLOYMENT_TARGET=14.2` for the Rust model helpers because Cargo reads the repository's `.cargo/config.toml` when launched from `src-tauri`.

```sh
npm ci
npm run tauri -- dev
```

Use `npm run dev` to open the interface in a browser. Browser mode simulates module sessions and saves preferences in browser storage. The installed desktop app runs the native helper and schedule. Add `?onboarding`, `?whatsnew`, `?update=<version>`, `?accessibility=granted` or `required`, or `?lid-external` to the address to see those states.

For a native build follow [Ubuntu](#work-on-the-ubuntu-version) or [Windows](#work-on-the-windows-version). On either system, run `npm run build` and `npm run test:web` before the native tests. The release archive tests require the `zip` and `unzip` commands on your PATH.

### When to test each system

Start from `main` on a short branch. Use invented data and run focused tests as you work. Follow the [contributor checks](../CONTRIBUTING.md#workflow) before review. On Mac, run `npm run verify` once on the final code, adding any applicable flags below. This includes the app Clippy check. Only [Markdown-only verification](#markdown-only-verification) can replace this command locally. Web text and image changes still need local verification. Only the developer's machine can compare changes with `private/`.

| Change | Where to verify it |
| --- | --- |
| Existing web label, translation, documentation or Help picture | Check the interface with `npm run dev`. For UI changes, update the affected Help and pictures per [AGENTS.md](../AGENTS.md) and use `npm run verify -- --ui` for WebKit. Check the complete diff against the fast path below. |
| Shared Rust, platform code, new translation key, native label or mixed change | [Check](../.github/workflows/check.yml) runs `check-macos`, `check-windows` and `check-linux` in parallel after web checks. Each compiles and runs native tests. macOS also runs Clippy and checks the release verifier. No local VM is needed for these checks. |
| Windows or Ubuntu installer, startup or native UI | Check the installed build with [Packages](../.github/workflows/packages.yml). For a Windows tray change, also open the menu and exercise its actions on a Windows desktop. For a GNOME portal change, accept and cancel the request in a graphical Ubuntu session. |
| macOS integration or permissions | Use `npm run verify -- --macos` for noninteractive contracts or `npm run verify -- --full` to include WebKit too. On a Mac, exercise denial, approval and the affected operation when permissions change. |
| Hardware, sleep or real recording | Test on an affected physical device. Keep real data out of GitHub and the repository. |

**Automatic checks.** Every PR runs web checks, site build, dependency audit and `ready`. The [scope check](../scripts/ci-scope.mjs) takes the web-only path for Markdown at the root or under `docs/`, `docs/images/`, Help pictures (`src/assets/help/*.webp`) and edits to existing string values in `src/i18n/messages.ts`. These changes also build the frontend on the web runner. Editing a GitHub label alone does not trigger Check. Manual Check runs, release candidates and unreadable diffs always use all three systems. Wait for the required `ready` result on the current commit. Keep `main` protected against force pushes and deletion. The release command can fast-forward it to an already checked version commit.

**CI timings.** After Check, open [CI timings](../.github/workflows/ci-timings.yml) in Actions and select the report with the Check run ID. It links to the measured jobs and warns when a phase takes at least 30% and 30 seconds longer than its median. The report uses up to ten comparable samples from the previous 30 successful runs and needs at least three. Native builds and Ubuntu package downloads distinguish cold and warm caches. The report runs separately from `ready`. To review a past run, launch CI timings on `main` with the numeric Check run ID.

**Installed app.** Check selects Packages automatically on PRs that touch the packaging or desktop test paths listed in [the workflow](../.github/workflows/check.yml). For other installer, startup or native UI changes, run `gh workflow run packages.yml --ref <branch>` on the reviewed branch if authorized. Verify that run separately. The Windows and Ubuntu x64 jobs install the packages, choose the dark theme, move through setup, check the saved preference and capture the webview. ARM64 jobs build the other two packages. Artifacts expire after one day. To check the already published beta, use `gh workflow run desktop.yml --ref main`. That run cannot verify unpublished changes.

**Interactive checks.** When an integration changes, its dependencies or OS change, or a regression is reported, test the actual behavior the automated checks miss. Use an available desktop first. The [Windows](agents/windows-vm.md) and [Ubuntu](agents/linux-vm.md) VM guides are for reproducing a specific desktop issue if needed. No VM is required for a release. If the right environment is unavailable, state what remains unverified.

**Stress and capture.** Run [Stress](../.github/workflows/stress.yml) once on the final branch before merging with `gh workflow run stress.yml --ref <branch>` only when Rust changes to threads, locks, channels, waits, time limits or child processes risk an ordering bug. Wait for the result. If GitHub is unavailable, run `npm run test:stress` locally before committing instead. Tests, UI, text, docs or a release alone do not need it. For changes to capture window titles or speaker colors, run `npm run test:capture`.

For a change to how Meetings follows calls, `npm run test:calls` drives the real capture helper with a simulated call program (`CallSimulator.swift`): a call that starts, ends, and gives way to another one. It needs no meeting and no account. Before a release, repeat it with the official test calls of Zoom and Teams.

For a change to Meetings, two leak checks guard the rule that nothing of a meeting reaches the disk in plain. The first runs in `cargo test`: it puts random markers into a meeting, and looks for them in the vault folder and the system's temporary folder, with a positive control (`nothing_of_a_meeting_reaches_the_disk_in_plain`). The second drives the floating window's page in WebKit and looks for a marker in every file of the browser profile, also with a control: `npm run build`, then `npm run check:leak`. It needs Playwright with its WebKit build, which is not a dependency. Name its package with `PLAYWRIGHT_DIR` (the folder of the `playwright` package) and, when the browser is already downloaded, `PLAYWRIGHT_WEBKIT` (its `pw_run.sh`). A skipped WebKit check means the browser profile was not tested. Look for the positive control and the final `check-meeting-leak: ok`.

A development launch may require enabling the terminal or the helper under Accessibility.

The isolated Preview uses an independent app identifier, data folder, Keychain services, helper identities and SSH sockets. To build it with the signing identity in [the release configuration](#publish-a-macos-release), run the following from the repository root.

```sh
npm run build:dev -- --preview
```

Open `Lazy Worker Preview.app` directly from the target's `release/bundle/macos` directory. This command never installs, publishes or replaces an app. The preview disables updates, incoming device control and changes to the system's Remote Login, Screen Sharing and closed-lid sleep settings. To go back, quit Preview and open the installed app.

### Markdown-only verification

On Mac, reuse a successful native run only when the entire change is Markdown at the repository root or under `docs/`. Find a commit on the base branch where all three native jobs passed. Compare your final checkout with that commit using `git diff --name-only --no-renames <commit>` and include untracked files from `git ls-files --others --exclude-standard`. Check deletions and both sides of renames too. If the base is uncertain, any other file changed, or a native job was skipped on the chosen commit, run `npm run verify`.

For a qualifying change run the web and platform checks below instead of recompiling Rust. These commands leave native caches alone. Keep the usual hooks and wait for `ready` on the PR.

```sh
npm run check:platform && npm run build && npm run test:web && npm run site:build
```

### Build cleanup

At the start of `npm run verify`, Lazy Worker measures all managed native build folders in this checkout, including recent ones. It removes folders with no changes in 14 days. If the total before cleanup exceeds 15 GB, it also clears Rust's incremental caches in the remaining folders. The next build can grow beyond that threshold.

Keep recent builds for the next edit. When space is tight or you are finished with a worktree, use `npm run clean -- --dry-run` there to preview the paths and sizes for a full cleanup. After checking the preview and confirming removal is authorized, run `npm run clean` to remove the generated Rust, Swift, Tauri, web and site outputs in this checkout. The next build will take longer and may need to download native dependencies again. Cleanup leaves installed dependencies, private data, models, signed release candidates and global caches alone. It defers when a native build is running or a custom Cargo target is set.

A successful release or rehearsal also removes the helper builds in its dedicated worktree. An interrupted release keeps its builds for a retry. Nothing runs on a schedule.

### Local model tests

Run `npm run test:voices` on macOS for the [meeting speaker lab](design/meetings/voice-tests.md). The default replay covers short turns, overlapping voices, name suggestions and screen sharing without models. Listen to the same five speakers at three levels of overlap in Spanish and English with `npm run test:voices -- scenarios --audio-only`. Run `npm run test:voices -- scenarios --overlap` to exercise the full Mac review with Cohere Transcribe, Conv-TasNet and Nemotron 3, including suggestions and saved slides. Omit `--overlap` for the control without the two overlap models. Use `typical-es` or `typical-en` for individual runs, `compare` for quick speaker counts, `core` for public audio and `scan` to find more failing excerpts in the public AMI recording.

`npm run test:models` runs the ignored `real_tests` suites one test at a time. It checks the speech model on speech, changes of language and noise, measures speed and word errors, and compares speaker attribution before and after the final pass on public AMI recordings. Check the output for missing fixtures because some tests skip when files are absent.

Use `LW_SPEECH_MODELS` for a model directory in the app’s layout and `LW_MEETING_TEST_SPEAKERS` for a specific `speakers` folder. The tests also look for installed models and cached voice files in `~/.cache/lazy-worker-poc/models`. Missing speech files (2.4 GB) download to `~/.cache/lazy-worker-poc/voice-tests/speech` and are checked against the app’s catalog. The corpus tests read public recordings from `~/.cache/lazy-worker-poc/data` or `P1_DATA`. The attribution test compares the same correctly recognized words and reports missing labels separately. The known voices test needs `poc/meetings/p1-models/data.py voices` once: it checks, with real people through the codec of a call, that a voice takes the right name or none.

```sh
npm run test:models
npm run test:speech -- --configs A,O,R
```

The video replay uses an H.264 fixture, local model helpers and a temporary encrypted vault. It requires ffmpeg, the YuNet face detector, voice and speech models, and `LW_MEETING_TEST_PORTRAIT` set to a public portrait such as the Matplotlib Grace Hopper sample. The replay uses a sample summary unless `LW_REAL_URL` and `LW_REAL_MODEL` point to a service, in which case it sends the transcript to that service. Set `LW_MEETING_TEST_HOUR=1` to repeat the two audio tracks for 60 minutes of meeting time. The simulated capture does not need microphone or screen access. Check the output for missing fixtures.

```sh
cargo test --manifest-path src-tauri/Cargo.toml a_shared_video_saves_only_the_slide -- --ignored --test-threads=1 --nocapture
```

### Assets and attribution

The optional Home and meeting covers use [Zhang liven’s mountain photograph](https://unsplash.com/photos/misty-blue-mountains-rise-above-calm-water-BiLh-YznD0I). The sandboxed transcription helper uses [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) ([MIT notice](../src-tauri/src/meetings/LICENSE-transcribe-cpp.txt)) with [Cohere Transcribe 2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) (Apache 2.0), and the language detector of [Telegram TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) with its [Rust library](https://github.com/dkaraush/tinyasr) ([Apache 2.0 notice](../src-tauri/src/meetings/LICENSE-tinyasr.txt)).

## Build for macOS

The app and Activity helper target macOS 12.0 (Monterey) on Intel and Apple silicon. Meetings requires Apple silicon and macOS 14.2 or later. The Intel bundle includes stubs for the model and speaker helpers.

```sh
rustup target add x86_64-apple-darwin
npm run tauri -- build --target x86_64-apple-darwin --bundles app
```

Use `aarch64-apple-darwin` to build for Apple silicon. Find the app under `src-tauri/target/<target>/release/bundle/macos/`.

Tauri signs the bundled helpers with the app's entitlements. After a local build, run [sign-helpers.mjs](../scripts/sign-helpers.mjs) to restore each helper's entitlements and sign the app last. The capture helper needs microphone access. The transcription, language model and speaker helpers each need the App Sandbox. The script uses ad hoc signing by default. The release command supplies the Developer ID.

```sh
node scripts/sign-helpers.mjs "src-tauri/target/<target>/release/bundle/macos/Lazy Worker.app"
codesign -d --entitlements - --xml "<app>/Contents/MacOS/meetings-models"   # app-sandbox only; the capture helper holds device.audio-input only
```

`com.apple.security.device.audio-input` is a resource-access entitlement, not one that loosens the hardened runtime: macOS needs it to let a hardened program use the microphone. The app holds it too (`src-tauri/app.entitlements`, set in `tauri.macos.conf.json`): macOS attributes the microphone request of the capture helper to the app that started it, and under the hardened runtime that app needs the entitlement, or macOS refuses with no prompt. The app asks for the permission itself. The release command allows exactly these entitlements and no other: the microphone on the app, and each helper's own.

Local macOS builds use an ad-hoc signature for testing. They keep their Keychain items under names of their own (`.dev`), apart from the installed app, so a local build starts without its provider keys and cannot block it. Distribution requires its own signing and notarization setup.

To test on this Mac beside the installed app, build Lazy Worker Dev:

```sh
npm run build:dev -- --install
```

It has its own identifier (`com.rendis.lazyworker.dev`), name, data folder and Keychain names, and it is signed with the Developer ID of `.release.local.json`, so macOS keeps its permissions (microphone, screen, Keychain access) from one build to the next. It is not notarized and runs on this Mac only. A copy counts as a release only with the release's identifier and a Developer ID signature (`released` in `platform/macos/secrets.rs`, `scripts/sign-helpers.mjs`), so this one never takes the vault key, the device key or the helper folders of the installed app. `--install` quits a running copy, puts it in `/Applications` and opens it. Its data starts empty: copy the models with `cp -c -R` (an APFS clone) from the installed app's `models` folder to save the download.

macOS may keep an Accessibility entry enabled after an ad-hoc update even when it no longer matches the installed app. If Activity reports a permission error while Lazy Worker is enabled, select its entry in Accessibility and click **−**. Click **+**, choose `/Applications/Lazy Worker.app`, and enable it again. Use a stable signing identity for builds that need their permission to survive updates. Test the packaged build on the actual Intel Mac before claiming Monterey support for a release.

### Publish a macOS release

Prepare a draft from the last commit of `main`, after updating [the changelog](../src/app/changelog.ts) in both languages. Run `npm run verify` before that commit: the release leaves the tests to Check on GitHub, so a failure shows late.

```sh
npm run release -- 1.1.0 --summary "One line about the release"
```

A version is stable (`1.1.0`) or a beta (`1.1.0-beta.1`). A beta shows the changelog entry of the release it leads to, so add its changes to the `1.1.0` entry. The release command stops at the first failure. It builds in a copy of its own, a worktree in `~/Library/Caches/lazy-worker/release-source`, so you can go on working in the checkout. Changes with no commit stay out of the release.

1. Checks everything that it needs before it builds: the branch, the tools, the signing identity, Apple’s notary, both Rust targets, that the updater key matches the last release, that the pictures show the interface of now, and access to GitHub.
2. Sets the version in the five files that hold it and commits. Local `main` takes that commit. Pushing `ci-packages-<commit>` starts Check and Packages while the Mac builds. Keep the branch until publication. Cargo and the native helpers default to eight parallel build jobs for a release. Set `CARGO_BUILD_JOBS` and `CMAKE_BUILD_PARALLEL_LEVEL` to adjust the limits.
3. Builds the pages. The tests run in Check, on that exact commit. A rehearsal has no Check, so it runs them on the Mac, unless they passed for these same sources.
4. Builds for Apple silicon and Intel with Developer ID, signs the four Meetings helpers again with their own entitlements and the app after them, and verifies each app's version, architecture, signature, hardened runtime, and macOS 12.0 target (the Meetings helpers: architecture and macOS 14.2).
5. Notarizes and staples each app. Waits for both GitHub workflows on the exact version commit, and stops if one fails. Meanwhile it gets the update rehearsal ready. Checks the four archive digests and their filenames before signing the installers on the Mac.
6. Packages each one as a notarized disk image and a ZIP for manual installation. The disk image opens on a window with Miga, the app, and the Applications folder; its picture and layout are in `scripts/disk-image`. It also packages each one as a signed `.app.tar.gz` for the updater, with `latest.json` and `SHA256SUMS.txt`.
7. Rehearses the update: installs the last published release, beta or stable, in a scratch folder and updates it with the real Tauri updater. The first release has none and skips this step.
8. Tags, pushes, and creates a draft release on GitHub. A beta is a draft prerelease.

Review the draft and its assets, then publish that version.

```sh
npm run release -- publish 1.1.0
```

It checks the tag, workflow results, files, hashes and manifest before publishing. It verifies the fixed download links before replacing the beta manifest and starting Pages. If interrupted, repeat `publish` for the same version to repair the channel. On first publication the command removes the temporary branch if it still points to the verified commit.

There are two channels. **Stable**, the default in Settings › About, reads the latest release, which GitHub never sets to a prerelease, so it gets tested releases only. **Beta** reads `latest.json` of the release `channel-beta`, which `publish` keeps at the newest of the betas and the stable releases, so a beta tester also gets each stable release. Never delete `channel-beta`. To leave a beta, choose **Stable** in Settings › About. When a stable release is available, the app offers it as an update even if its version is older. A beta must therefore write only data that the last stable release can read. See [macOS releases](../AGENTS.md#macos-releases).

If a workflow fails, inspect it on GitHub. Rerun a transient failure on the candidate. For expired artifacts dispatch Packages again on that branch. If code needs fixing before the tag exists, commit the fix on main and repeat the release with the same version. A tag can only be retried at the original commit. Never move an existing tag. Each run reports its timings in `~/Library/Caches/lazy-worker/release-times.jsonl`.

For a rehearsal, run `gh workflow run packages.yml --ref main` on the current published source branch, wait for success, then run `npm run release -- --dry-run` at that exact commit. The local command reads packages from GitHub and rehearses the update without creating a commit, tag or release. It still contacts Apple for notarization.

The command needs [uv](https://docs.astral.sh/uv/) on your `PATH`. Its `uvx` runs `dmgbuild`, the tool that builds the disk image, at the version the command pins.

The command reads local names from `.release.local.json`, which git ignores. Copy `scripts/release.local.example.json` and fill in the Developer ID identity, the `notarytool` keychain profile, and the keychain item that holds the updater key as JSON with `privateKey` and `publicKey`. Set `rustHome` when the release uses its own Rust toolchain. Keep the Tauri private key outside the repository and use the same key for every release.

## The journal and the reports

The app keeps a journal of what it did for 7 days at most, for the report that a person may send from **Settings › About**. [Journal and reports](agents/journal-and-reports.md) says what it takes by itself, what new code has to add, what may never enter, and how to read a report.

## Remote control

Devices lets one device control another over the system SSH server. [Devices](user-guide.md#devices) in the user guide shows the steps, and [Security](user-guide.md#security) lists the risks.

### Module map

| Path | Holds |
| --- | --- |
| `src-tauri/src/dispatch.rs` | The `Request` enum and the one `dispatch` command. `access`, `is_read`, and `runs_on_viewer` declare what each request needs, with no default arm. `Route` decides from the window label where a request runs. |
| `src-tauri/src/remote/access.rs` | The state of Remote Login, and the one administrator script that limits SSH to keys. |
| `src-tauri/src/remote/ssh.rs`, `destination.rs`, `known_hosts.rs` | The hardened system ssh client: our own `-F` file, a validated `Destination`, and pinned host keys. |
| `src-tauri/src/remote/client.rs` | The controller side: one line out and one line back over one long link. |
| `src-tauri/src/remote/helper.rs`, `wire.rs` | What sshd starts as `remote --peer <id>` or `remote --pair`. It relays bounded lines to the app socket. `main.rs` calls `run_if_requested` before any window code. |
| `src-tauri/src/remote/server.rs` | The socket in the app, and the one place where a remote request meets the dispatcher. |
| `src-tauri/src/remote/peers.rs`, `controlled.rs`, `authorized_keys.rs` | The devices that control this one, the devices this one controls, and the managed `authorized_keys` lines. |
| `src-tauri/src/remote/pairing.rs`, `pair_client.rs`, `pake.rs`, `pairing_key.rs` | Pairing on both sides, and the SPAKE2 messages. |
| `src-tauri/src/remote/service.rs` | What the app uses: it keeps the peers, the log, the lines, and the server in step. |
| `src-tauri/src/remote/shell.rs`, `log.rs`, `icons.rs`, `window.rs`, `discovery.rs`, `identity.rs` | The full shell, the log, the application icons, the remote window, Bonjour discovery, and the device identity. |
| `src-tauri/src/remote/attach.rs`, `terminal.rs` | The full shell through the app: the program that Terminal runs, the app's own ssh of the shell, and the frames and keystroke tick that both legs share. |
| `src-tauri/src/actions.rs`, `actions/`, `apps.rs`, `apps/` | Saved actions with their schedules, and the application list of a device. |
| `src/devices/devices.ts` and its `device-*.ts` parts, `src/bridge/remote.ts`, `src/app/remote-banner.ts` | The Devices view, the action forms, the rules that say why a control is off, and the banner of a remote window. |

### How a remote request flows

1. A window of the controller sends a request through `dispatch`. Its label, `remote-<device id>`, decides the route. Nothing in the request does.
2. `Route::of_window` accepts the label only for a device this one controls. `plan` keeps `runs_on_viewer` requests and forwards the others.
3. `Service::forward` sends the request through `remote::client` to the system `ssh` with our config. One long session carries all requests of a device.
4. On the target, sshd runs the helper that the peer's `authorized_keys` line names. The helper relays lines to the app socket and nothing else.
5. `remote::server` reads the peer from the peers store, builds `Origin::Remote` with its permissions, and calls the same `handle` as the webview. `authorize` checks `access`.
6. The answer goes back the same way. A write, or a refused read, adds a line to the log.

### Test on two devices

1. On the device to control, open **Devices**, select **Connect a device**, then **Let another control this one**. Turn on remote access there if it asks, and leave **Recommended** under the code.
2. On the other one, select **Connect a device**, choose the first one and enter the code.
3. On the page of the device, select **Open its Lazy Worker** to open the remote window. Turn a tool on, open an application, and run an action.
4. Check the **Log** tab on the controlled device.

Use two devices. A device cannot pair with itself.

### Set up a test Mac in the local network

Install a test build on another Mac without copying files by hand. The build runs beside an installed Lazy Worker: it has its own identifier, data folder, device key, and pairing.

1. Build it for the other Mac's chip, with its own identifier and name. For an Intel Mac:

   ```sh
   npm run tauri -- build --target x86_64-apple-darwin --bundles app \
     --config '{"identifier":"com.rendis.lazyworker.dev","productName":"Lazy Worker Dev"}'
   ```

   Use `aarch64-apple-darwin` for Apple silicon. The Intel target needs a Rust toolchain that has it (`rustup target add x86_64-apple-darwin`).
2. Serve it to the local network:

   ```sh
   npm run serve:test -- --app "src-tauri/target/x86_64-apple-darwin/release/bundle/macos/Lazy Worker Dev.app"
   ```

   It prints one short line. Run it in Terminal on the other Mac: `curl -s <this Mac's address>:8765/i.sh | sh`. The script checks the download's SHA-256, quits a running copy, installs the app in `/Applications`, and opens it. The server stops after 30 minutes or with Ctrl-C.
3. On the other Mac, quit the installed Lazy Worker while you test. Both manage the same SSH server drop-in.
4. On this Mac, run the app with the same identifier: `npm run tauri -- dev --config '{"identifier":"com.rendis.lazyworker.dev"}'`. Then pair the two as in [Test on two devices](#test-on-two-devices).

The server uses plain HTTP. Use it only on a network you trust, and never to ship the app to users.

The in-process tests need no second device. `cargo test --manifest-path src-tauri/Cargo.toml` runs the dispatcher routing and access tests, the pairing exchange, the socket server with a fake helper, the client with a fake transport, and the managed `authorized_keys` lines.

## Work on the Ubuntu version

Its adapters are in `src-tauri/src/platform/linux/`, one file per intent, and what it shares with macOS is in `src-tauri/src/platform/unix/`. [Lazy Worker on Ubuntu](user-guide.md#lazy-worker-on-ubuntu) says what differs for the person.

You need Ubuntu 26.04 with Rust, Node and the packages that [the Ubuntu build action](../.github/actions/linux-deps/action.yml) installs. `.cargo/config.toml` hides the libraries of the system, so set them back in each terminal:

```bash
export PKG_CONFIG_LIBDIR=$(pkg-config --variable pc_path pkg-config)
```

- Run it: `npm run tauri dev`. The shortcuts, the shared applications and the updates need the installed package.
- Test it: `cargo test --locked --manifest-path src-tauri/Cargo.toml`.
- Build the package for this device: `node scripts/linux-package.mjs`. Add `--debug` for a faster one.
- See its interface from another system: open the browser preview with `?system=linux`.

From a Mac, use [Packages](#when-to-test-each-system) for the hosted desktop check. For interactive diagnosis, see [Testing on Ubuntu from a Mac](agents/linux-vm.md).

## Work on the Windows version

What it does and what it leaves out is in [Lazy Worker on Windows](user-guide.md#lazy-worker-on-windows). Its adapters are in `src-tauri/src/platform/windows/`, one file per intent. An intent without an adapter answers `unsupported`, and its flag in `capabilities` stays off, so the interface says so instead of offering it.

You need Windows 11 with the [prerequisites of Tauri](https://v2.tauri.app/start/prerequisites/#windows), Rust and Node. On an ARM device, also add the Clang component of the Visual Studio build tools.

- Run it: `npm run tauri dev`.
- Test it: `cargo test --locked --manifest-path src-tauri/Cargo.toml`. The tests of what only a controlled device does need macOS.
- Build the installer: `npm run tauri build -- --bundles nsis`. It installs for the current user, with no administrator, and Windows lists it in Settings → Apps to uninstall it.
- See its interface from another system: open the browser preview with `?system=windows`.
- From a Mac, use [Packages](#when-to-test-each-system) for both installers and the hosted desktop check. For interactive diagnosis with a Windows device over SSH, follow [Testing on Windows from a Mac](agents/windows-vm.md).
