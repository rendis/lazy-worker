# Development

This guide covers running, building, and releasing Lazy Worker. To propose a change, start with [Contributing](../CONTRIBUTING.md).

## Project layout

| Path | Holds |
| --- | --- |
| `src/` | The panel: TypeScript and CSS, no framework. One folder per feature (`home`, `meetings`, `devices`, `ai`, `awake`, `settings`), the component library in `ui`, the bridge to the native app (`desktop.ts`, with the browser-preview samples in `bridge/preview`) in `bridge`, the English and Spanish strings (`messages.ts`) in `i18n`, and the frame in `app` (`modules.ts` registers each tool). A feature imports only `ui`, `bridge`, `i18n` and its own folder, and `npm run check:layers` enforces it. |
| `src-tauri/src/` | The native app in Rust: the menu bar, the panel window, preferences, updates, and one module per tool. |
| `src-tauri/src/platform/` | Every system concern: one trait per intent, the macOS adapters, the unsupported adapter for other systems, and the test fakes. |
| `src-tauri/native/` | The Swift helper. It posts Activity's pointer events and detects screen sharing. |
| `docs/` | The user guide, this guide, the README images, and the [clay workshop](design/clay-workshop/README.md) that makes the tool clips. |
| `scripts/` | The release command and its update verifier. |
| [`AGENTS.md`](../AGENTS.md) | The project rules. They apply to every change, by people or by agents. |

## Run locally

Install Node.js 22.12 or newer, Rust stable, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform. macOS needs the Xcode command-line tools, including Swift, `cmake` (`brew install cmake`), which builds whisper.cpp inside the model helper of Meetings (`src-tauri/src/platform/macos/transcriber/helper`, built by `src-tauri/build.rs`; its first build downloads the static sherpa-onnx libraries, about 100 MB), and `meson` and `ninja` (`brew install meson ninja`), which build the echo canceller of Meetings. The first build of that library downloads the source of abseil, pinned by hash; `.cargo/config.toml` makes it link statically and target macOS 12. `build.rs` runs cargo for the two model helpers from `src-tauri`, so Cargo reads that file and not the helper's own; it sets `MACOSX_DEPLOYMENT_TARGET=14.2` for them itself. Check with `otool -l <helper> | grep -A4 LC_BUILD_VERSION` (`minos 14.2`).

```sh
npm ci
npm run tauri -- dev
```

Use `npm run dev` to open the interface in a browser. Browser mode simulates module sessions and saves preferences in browser storage. The installed desktop app runs the native helper and schedule. Add `?onboarding`, `?whatsnew`, `?update=<version>`, `?accessibility=granted` or `required`, or `?lid-external` to the address to see those states.

Run the checks with `npm run build` and `cargo test --manifest-path src-tauri/Cargo.toml`. `npm run check:platform` counts the system code outside `platform/`. Every test is deterministic, also on a loaded Mac: `npm run test:stress` runs three suites at once for eight rounds (about 16 minutes) and must pass every time, so run it after a change to tests that wait. The tests of the real models take minutes each and measure this Mac, so they leave the suite: `npm run test:models` runs them alone, one at a time, with the models in `~/.cache/lazy-worker-poc/models`. The [Check workflow](../.github/workflows/check.yml) runs the same checks on macOS for every pull request.

For a change to Meetings, two leak checks guard the rule that nothing of a meeting reaches the disk in plain. The first runs in `cargo test`: it puts random markers into a meeting, and looks for them in the vault folder and the system's temporary folder, with a positive control (`nothing_of_a_meeting_reaches_the_disk_in_plain`). The second drives the floating window's page in WebKit and looks for a marker in every file of the browser profile, also with a control: `npm run build`, then `npm run check:leak`. It needs Playwright with its WebKit build, which is not a dependency. Name its package with `PLAYWRIGHT_DIR` (the folder of the `playwright` package) and, when the browser is already downloaded, `PLAYWRIGHT_WEBKIT` (its `pw_run.sh`). Without Playwright it says so and passes. The real transcription, summary and search tests (`npm run test:models`) use the models in `~/.cache/lazy-worker-poc/models` and skip when they are missing.

A development launch may require enabling the terminal or the helper under Accessibility.

The isolated Preview uses an independent app identifier, data folder, Keychain services, helper identities and SSH sockets. To build it with the signing identity in `.release.local.json`, run the following from the repository root.

```sh
npm run build:dev -- --preview
```

Open `Lazy Worker Preview.app` directly from the target's `release/bundle/macos` directory. This command never installs, publishes or replaces an app. The preview disables updates, incoming device control and changes to the system's Remote Login, Screen Sharing and closed-lid sleep settings. To go back, quit Preview and open the installed app. Switching the speech engine in the settings of Meetings is independent of the app build.

For the optional local speech tests, point `LW_MEETING_TEST_COHERE` at the verified models directory containing `speech/cohere-nano` and `LW_MEETING_TEST_SPEAKERS` at its `speakers` folder. The public meeting fixtures live under `~/.cache/lazy-worker-poc/data`. Run the models one at a time. The tests below compare the same audio with both engines. The attribution test scores the same correctly recognized words and reports missing labels separately.

```sh
cargo test --manifest-path src-tauri/Cargo.toml cohere_real_tests -- --ignored --test-threads=1 --nocapture
```

The video replay uses an H.264 fixture, local model helpers and a temporary encrypted vault. It requires ffmpeg, the cached vision, speech and compact summary models, and `LW_MEETING_TEST_PORTRAIT` set to a public portrait such as the Matplotlib Grace Hopper sample. Run it once with `LW_MEETING_TEST_COHERE` unset for Whisper and once with it set for Nano. Set `LW_MEETING_TEST_HOUR=1` to repeat the two audio tracks for 60 minutes of meeting time. The simulated capture does not need microphone or screen access. Check the output for missing fixtures.

```sh
cargo test --manifest-path src-tauri/Cargo.toml a_shared_video_saves_only_the_slide -- --ignored --test-threads=1 --nocapture
```

The Home and meeting cover uses [Zhang liven’s mountain photograph](https://unsplash.com/photos/misty-blue-mountains-rise-above-calm-water-BiLh-YznD0I). The sandboxed transcription helper links the pinned [cohere-asr.c](https://github.com/antirez/cohere-asr.c) runtime. Its MIT notice ships with the app.

## Build for macOS

The app bundle and Swift helper target macOS 12.0 (Monterey) and later on Intel and Apple silicon.

```sh
rustup target add x86_64-apple-darwin
npm run tauri -- build --target x86_64-apple-darwin --bundles app
```

Use `aarch64-apple-darwin` to build for Apple silicon. Find the app under `src-tauri/target/<target>/release/bundle/macos/`.

Tauri signs every helper in the bundle again without its entitlements. That removes the sandbox of the two model helpers of Meetings (the app then refuses them) and the microphone entitlement of the capture helper. After a local bundle, sign them with their own entitlements, then the app (`scripts/sign-helpers.mjs`, ad hoc by default; the release command does the same with the Developer ID):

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

One command publishes a release from this Mac:

```sh
npm run release -- 1.1.0 --summary "One line about the release"
```

A version is stable (`1.1.0`) or a beta (`1.1.0-beta.1`). A beta shows the changelog entry of the release it leads to, so add its changes to the `1.1.0` entry. Run it on a clean `main`. It does these steps in order and stops at the first one that fails:

1. Checks the branch, the tools, the signing identity, both Rust targets, and that the updater key matches the last release.
2. Runs the build and the tests.
3. Sets the version in the five files that hold it and commits.
4. Builds Apple silicon and Intel with Developer ID, signs the three Meetings helpers again with their own entitlements and the app after them, and verifies each app's version, architecture, signature, hardened runtime, and macOS 12.0 target (the Meetings helpers: architecture and macOS 14.2).
5. Notarizes and staples each app.
6. Packages each one as a notarized disk image and a ZIP for manual installation. The disk image opens on a window with Miga, the app, and the Applications folder; its picture and layout are in `scripts/disk-image`. It also packages each one as a signed `.app.tar.gz` for the updater, with `latest.json` and `SHA256SUMS.txt`.
7. Rehearses the update: installs the last published release, beta or stable, in a scratch folder and updates it with the real Tauri updater. The first release has none and skips this step.
8. Tags, pushes, and creates a draft release on GitHub. A beta is a draft prerelease.

Review the draft, then publish it with the same command:

```sh
npm run release -- publish 1.1.0
```

It makes the draft public and moves the beta channel. Installed copies see the update at their next check.

There are two channels. **Stable**, the default in Settings › About, reads the latest release, which GitHub never sets to a prerelease, so it gets tested releases only. **Beta** reads `latest.json` of the release `channel-beta`, which `publish` keeps at the newest of the betas and the stable releases, so a beta tester also gets each stable release. Never delete `channel-beta`. A person on a beta can go back with **Go back to stable** in Settings › About: the app sets the channel to Stable and installs the newest stable release over the beta. So a beta writes only data that the last stable release reads (see `AGENTS.md`).

If the command stops after step 3, fix the cause and run it again with the same version. It continues from its version commit, which is not on GitHub until the last step.

Use `npm run release -- --dry-run` to rehearse the current version. A dry run does steps 1, 2 and 4 to 7, and changes nothing in the repository or on GitHub.

The command needs [uv](https://docs.astral.sh/uv/) on your `PATH`. Its `uvx` runs `dmgbuild`, the tool that builds the disk image, at the version the command pins.

The command reads local names from `.release.local.json`, which git ignores. Copy `scripts/release.local.example.json` and fill in the Developer ID identity, the `notarytool` keychain profile, and the keychain item that holds the updater key as JSON with `privateKey` and `publicKey`. Set `rustHome` when the release uses its own Rust toolchain. Keep the Tauri private key outside the repository and use the same key for every release.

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
| `src/devices/devices.ts` and its `device-*.ts` parts, `device-actions.ts`, `remote.ts`, `remote-banner.ts` | The Devices view, the action forms, the rules that say why a control is off, and the banner of a remote window. |

### How a remote request flows

1. A window of the controller sends a request through `dispatch`. Its label, `remote-<device id>`, decides the route. Nothing in the request does.
2. `Route::of_window` accepts the label only for a device this one controls. `plan` keeps `runs_on_viewer` requests and forwards the others.
3. `Service::forward` sends the request through `remote::client` to the system `ssh` with our config. One long session carries all requests of a device.
4. On the target, sshd runs the helper that the peer's `authorized_keys` line names. The helper relays lines to the app socket and nothing else.
5. `remote::server` reads the peer from the peers store, builds `Origin::Remote` with its permissions, and calls the same `handle` as the webview. `authorize` checks `access`.
6. The answer goes back the same way. A write, or a refused read, adds a line to the log.

### Test on two devices

1. On each device, open **Devices** and select **Turn on remote access**.
2. On the device to control, select **Allow control**. On the other one, select **Connect a Mac** and enter the code.
3. Select **Open interface** to open the remote window. Turn a tool on, open an application, and run an action.
4. Check **Open the log** on the controlled device.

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

## Add Windows support

Build the project on Windows using the [Windows development prerequisites](https://v2.tauri.app/start/prerequisites/#windows). The shared UI, scheduling rules, and preferences already have a platform boundary. Activity and Caffeinate display an unavailable state on Windows until Windows adapters are added. Proxy detects and opens its clients only on macOS, in `src-tauri/src/proxy/apps.rs`.

Implement the Windows worker alongside `src-tauri/src/activity/macos.rs` and select it by target in `src-tauri/src/activity/mod.rs`. A worker starts a session, reports whether it is running, and releases its resources when dropped. Keep the schedule and preferences outside that adapter.
