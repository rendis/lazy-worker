# Lazy Worker working notes

Global project invariants. Detailed subsystem rules live in `docs/agents/` — read the matching guide before changing code in that area.

## Domain guides (read before editing)

| Area | Guide | Read when changing… |
| --- | --- | --- |
| UI & views | [docs/agents/ui-and-views.md](docs/agents/ui-and-views.md) | `src/ui/`, `src/app/`, `src/home/`, `src/awake/`, `src/settings/`, `index.html`, CSS, search, guide, bell, or any view layout |
| Remote & Devices | [docs/agents/remote-and-devices.md](docs/agents/remote-and-devices.md) | `src/devices/`, `src-tauri/src/remote/`, `actions/`, `apps/`, `capabilities.rs`, SSH, pairing, Files, Mailbox, Shell, Screen, or App Mirror |
| AI apps & Hub | [docs/agents/ai-and-proxy.md](docs/agents/ai-and-proxy.md) | `src/ai/`, `src-tauri/src/proxy/`, `src-tauri/src/providers/`, Pass-through, gateways, provider keys, or Hub / Hub bridge |
| Meetings | [docs/agents/meetings.md](docs/agents/meetings.md) | `src/meetings/`, `src-tauri/src/meetings/`, `floating.html`, capture/model/LLM/speaker helpers, vault, summaries, or shared screens |
| macOS, builds & releases | [docs/agents/macos-and-releases.md](docs/agents/macos-and-releases.md) | `panel.rs`, `tray.rs`, `notifications.rs`, `updates.rs`, `build.rs`, signing, entitlements, `scripts/release.mjs`, or test harnesses |
| Testing across systems | [When to test each system](docs/development.md#when-to-test-each-system) | Before choosing checks for macOS, Windows, Ubuntu, shared code, installers or releases |
| Build space | [Build cleanup](docs/development.md#build-cleanup) | Before removing build outputs or caches |

## Choosing checks

- Start with focused local tests. Before review on Mac, run `npm run verify` once on the final changes. The only exception is [Markdown-only verification](docs/development.md#markdown-only-verification) with a confirmed native baseline. If uncertain, run the full command. GitHub Actions handles the three native systems for code changes. Check the results for the actual commit and wait for `ready`.
- Use GitHub for Windows and Ubuntu builds and installed app smoke tests. A green Check alone does not prove desktop behavior. Follow the guide above for Packages, interactive tests and hardware. Use a local VM only to reproduce a specific gap that needs its desktop. Never provision one as routine setup.
- Let verification and successful releases handle routine cleanup. For space pressure, preview `npm run clean -- --dry-run` in the intended checkout. Run `npm run clean` only when a full rebuild is acceptable and removal is authorized.

## Global invariants

- **Language & docs:** write code, comments, and documentation in English. Keep English and Spanish webview strings together in `src/i18n/messages.ts` and native menu labels in `src-tauri/src/tray.rs`. Keep the new-tool checklist in [CONTRIBUTING.md](CONTRIBUTING.md) in step with these rules.
- **Frontend layers (`src/`):** one folder per feature (`home`, `meetings`, `devices`, `ai`, `awake`, `settings`), shared primitives in `src/ui/`, native bridge and browser-preview samples in `src/bridge/`, strings in `src/i18n/`, and shell frame in `src/app/`. Features import only their own folder, `ui`, `bridge`, `i18n`, and `app/modules.ts` — never each other (`npm run check:layers` enforces this).
- **Hexagonal platform boundary (`src-tauri/src/platform/`):** keep business logic platform-free. Put every OS concern behind an intent trait in `platform/<intent>.rs` with adapters in `macos/`, `unsupported/`, and `fake/`, picked once in `platform/mod.rs` and wired into `System` in `main.rs`. System-specific code (`cfg(target_os)`, `libc`, `objc2`, `/usr/...`, `launchctl`, `osascript`) belongs inside `platform/`; `npm run check:platform` enforces a shrinking allowlist (`scripts/platform-leaks.allow`).
- **Single dispatch & security boundary (`src-tauri/src/dispatch.rs`):** route every webview call through `dispatch`. Every `Request` variant declares `access`, `is_read`, and `runs_on_viewer` explicitly (no default arms). Derive origin from the window label, never request data. Keep commands, address lists, and permissions `Access::LocalOnly`. Render all remote data as text only. Carry all inter-device traffic over SSH and bind every app server to `127.0.0.1` only.
- **Process, storage, and Keychain hygiene:** spawn every child process via `spawn::command` (never `Command::new`, to avoid inherited listening sockets on macOS). Create config directories via `preferences::prepare` (`0700`) and write config files `0600`. Gate first-launch automatic Keychain reads behind `keychain_gate`. Access Keychain only via `platform::SecretStore` (which isolates non-release copies under `.dev`).
- **Product docs & clips:** introduce Lazy Worker independently of its current tools in `README.md` (3-column tool cards with clip posters + one-line entries under "What each tool can do"; steps stay in `docs/user-guide.md` with moving clips). Produce clips from [docs/design/clay-workshop/README.md](docs/design/clay-workshop/README.md) with `npm run export -- <tool>`. Any user-visible capability change updates `src/app/guide.ts` (`can`: three cards per tool, each with its Help article; `steps`: its first step, EN + ES) and the matching article in `src/help/articles.ts` (generated words live in `src/i18n/messages.ts` as `help<Article>…`) in the same change; regenerate its pictures with `npm run help:shots -- <article>` after a UI change they show. Any new tool (`ToolId`) or executable user action also registers in the Quick launcher (`src/app/launcher-engine.ts`, `Route::Launcher` in `src-tauri/src/dispatch/policy.rs`, and its `openRoute` spotlight deep-link in `src/app/routes.ts` — see [docs/agents/ui-and-views.md](docs/agents/ui-and-views.md)).
- **Every system:** the Mac comes first, and each feature says where it stands on the others. A change that adds a feature, or takes one to another system, updates its row in `src/help/platforms.ts` (available, in part, pending with its effort in `missing`, or not possible) after checking whether Windows and Linux can do it, then runs `npm run docs:platforms`. Help shows that list, and its test compares it with what each system declares.
- **Help stays true:** any change that alters how a screen looks, a flow's steps, a control's place or name, or a word the user reads updates, in the same change, every Help article that shows or describes it (`src/help/articles.ts`, EN + ES) and regenerates its pictures (`npm run help:shots -- <article>`), so no article ever shows an old screen, a moved button or a removed step. A change of the interface ends with `npm run pictures`, which takes the pictures of the README, the site and Help and records the code that they show; look at the ones that changed. A release stops at its start without it. The README, `docs/user-guide.md` and the site follow the same rule: `npm run test:web` fails when a guide names a control that the app no longer shows. Check the affected articles before reporting a UI change done.
- **Required checks:** `npm run verify` covers the web build and tests, platform rules, Clippy and Rust tests. Use `npm run verify -- --ui` for WebKit smoke tests, `-- --macos` for noninteractive OS contracts, or `-- --full` for both. `npm run check:rust` targets the app. Keep `helpers/wire` and `platform/unix/helpers/*` clean with their [separate Clippy checks](docs/agents/macos-and-releases.md#deterministic-testing-rules). Use `npm run test:capture`, `npm run check:leak`, and `npm run test:models` when touching capture rules, Meetings leaks, or local models. Run `npm run test:stress` by itself, without being asked, only when the change justifies it: it adds or alters, in the Rust code of the app, a thread, a lock, a channel, a wait or time limit, or the life of a child process, and a wrong order there could lose data, hang, or give a wrong result. Run it once on the final code before merge using the [Stress workflow](.github/workflows/stress.yml) on the pushed branch, or locally before committing when no remote run is available. It is not for anything else: a change that only touches tests, Swift, TypeScript, text, settings or docs, code that moves with the same behavior, a `main` that moved, or a release. A fix of an order of events always brings a test that forces that order, because the load finds it only by chance. When the load test fails in what the change touches, fix the cause with such a test and repeat that area, not the whole run; when it fails elsewhere, report it as a task of its own, and the change can proceed.

## Real meetings

The owner tests with real meetings and hands over their captures and transcripts, so treat everything they send as real. Nothing of a real meeting enters the repository: not in a sample, a test, a prompt, a picture, a doc or a commit message. This covers names, and also topics, phrases and terms of someone's work. When someone hands you one to test with (a transcript, a summary, audio, a screenshot, or a phrase in the chat):

1. **Save it first** in `private/meetings/` at the root of the main checkout, as text when it has text. Git ignores `private/`, and every worktree reads that one folder. Add its people, companies and projects to `private/terms.txt`, one a line. A phrase from the chat goes there too.
2. **Work from there.** A script or a test that needs the real file takes its path as an argument or a variable, and stays out of `cargo test` and CI. Scratch files with its content stay in `private/`.
3. **Invent what you commit.** To keep a case, find what makes it fail (two people with one name, a sentence cut in two) and write another meeting with that shape: other people, another trade, other words. Changing the names is not enough. Take pictures only of the invented library of `src/bridge/meeting-library-sample.ts`.
4. **Let the check decide.** `npm run check:private` compares the repository with `private/`. The hooks of `.githooks/`, which `npm ci` turns on, refuse a commit or a push that holds a private term or six words in a row of a private text. Never skip them (`--no-verify`). They cannot read a picture, a sound, a video or a document, so they refuse every new or changed one until you open it and list it with `node scripts/check-private.mjs --seen <file>`. List only what is invented: a capture of a real meeting, call or screen is never listed, not even cropped or blurred. `docs/images/screens` and `src/assets/help` need no line, because only `npm run shots` and `npm run help:shots` write there; never put another picture in them.
5. **If it is already in a commit**, rewrite that commit before any push: a later commit does not take it out. If it was pushed, tell the owner at once. A pull request that removes it shows it in its diff, for good.

## Building views

Build every screen from `src/ui/ui.ts` and its sibling helpers (`tabs.ts`, `segments.ts`, `cards.ts`, `windows.ts`, `menus.ts`, `dom.ts`, `motion.ts`, `time.ts`), leaving `data-ui` slots and `<template data-ui="window">` in HTML for `mountUi`. Never write library classes by hand or toggle `.hidden` directly (`npm run check:ui` enforces both). Full component, glass, motion, search, and view rules live in [docs/agents/ui-and-views.md](docs/agents/ui-and-views.md).

## Words

One behavior uses one word in English and Spanish (`src/i18n/messages.test.ts` enforces banned terms):

- **Record / Grabar** — start a recording (button is always "Record" / "Grabar"; Home header says "Record a meeting" / "Grabar una reunión").
- **Delete / Eliminar** — destroy data permanently (never "Borrar").
- **Remove / Quitar** — remove from a list or revoke access while the item survives.
- **Clear / Vaciar** — empty a list (notifications, conversation, search).
- **Forget / Olvidar** — a device only. **Revoke / Revocar** — a copied command line.
- **On / Encendido**, **Off / Apagado** — switch/tool state; **Turn on / Encender**, **Turn off / Apagar** — verbs (never Start/Iniciar, Enabled/Active/Activado/Desactivado/Habilitado). **Running / En ejecución** — processes/runs only.
- **Pair / Emparejar** — link two devices (never "vincular"); **Connect a device / Conectar un dispositivo** — controlling entry point.
- **Provider / Proveedor** — AI service with a key; **Apps de IA** — the module; "server / servidor" appears only under Advanced port settings.
- **Device / Dispositivo** — hardware (never "equipo", which means a team of people).
- **Confirm at the button** — `confirmCard`: a small card anchored to the button that asked (nothing moves), question + filled action verb with icon + Cancel cross.
- **Try again / Reintentar**, **Check / Comprobar**, **Done / Listo**.

## macOS releases

Target macOS 12.0 for the app and Activity helper and macOS 14.2 for the four Meetings helpers, re-signing helpers with `scripts/sign-helpers.mjs` after bundling. Beta releases must only write data readable by the latest stable release so Stable downgrades preserve user data. Update `src/app/changelog.ts` (EN + ES) before publishing with `npm run release -- <version> --summary "<line>"`. Full signing, build, update-channel, and deterministic testing rules live in [docs/agents/macos-and-releases.md](docs/agents/macos-and-releases.md).
