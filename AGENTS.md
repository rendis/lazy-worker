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
| Testing on Ubuntu | [docs/agents/linux-vm.md](docs/agents/linux-vm.md) | anything that Ubuntu runs: `platform/linux/`, `platform/unix/`, `tauri.linux.conf.json`, the `.deb`, or a view that differs there |
| Testing on Windows | [docs/agents/windows-vm.md](docs/agents/windows-vm.md) | anything that Windows runs: `platform/windows/`, `tauri.windows.conf.json`, the Windows installer, or a view that differs there |

## Global invariants

- **Language & docs:** write code, comments, and documentation in English. Keep English and Spanish webview strings together in `src/i18n/messages.ts` and native menu labels in `src-tauri/src/tray.rs`. Keep the new-tool checklist in [CONTRIBUTING.md](CONTRIBUTING.md) in step with these rules.
- **Frontend layers (`src/`):** one folder per feature (`home`, `meetings`, `devices`, `ai`, `awake`, `settings`), shared primitives in `src/ui/`, native bridge and browser-preview samples in `src/bridge/`, strings in `src/i18n/`, and shell frame in `src/app/`. Features import only their own folder, `ui`, `bridge`, `i18n`, and `app/modules.ts` — never each other (`npm run check:layers` enforces this).
- **Hexagonal platform boundary (`src-tauri/src/platform/`):** keep business logic platform-free. Put every OS concern behind an intent trait in `platform/<intent>.rs` with adapters in `macos/`, `unsupported/`, and `fake/`, picked once in `platform/mod.rs` and wired into `System` in `main.rs`. System-specific code (`cfg(target_os)`, `libc`, `objc2`, `/usr/...`, `launchctl`, `osascript`) belongs inside `platform/`; `npm run check:platform` enforces a shrinking allowlist (`scripts/platform-leaks.allow`).
- **Single dispatch & security boundary (`src-tauri/src/dispatch.rs`):** route every webview call through `dispatch`. Every `Request` variant declares `access`, `is_read`, and `runs_on_viewer` explicitly (no default arms). Derive origin from the window label, never request data. Keep commands, address lists, and permissions `Access::LocalOnly`. Render all remote data as text only. Carry all inter-device traffic over SSH and bind every app server to `127.0.0.1` only.
- **Process, storage, and Keychain hygiene:** spawn every child process via `spawn::command` (never `Command::new`, to avoid inherited listening sockets on macOS). Create config directories via `preferences::prepare` (`0700`) and write config files `0600`. Gate first-launch automatic Keychain reads behind `keychain_gate`. Access Keychain only via `platform::SecretStore` (which isolates non-release copies under `.dev`).
- **Product docs & clips:** introduce Lazy Worker independently of its current tools in `README.md` (3-column tool cards with clip posters + one-line entries under "What each tool can do"; steps stay in `docs/user-guide.md` with moving clips). Produce clips from [docs/design/clay-workshop/README.md](docs/design/clay-workshop/README.md) with `npm run export -- <tool>`. Any user-visible capability change updates `src/app/guide.ts` (`can`: three cards per tool, each with its Help article; `steps`: its first step, EN + ES) and the matching article in `src/help/articles.ts` (generated words live in `src/i18n/messages.ts` as `help<Article>…`) in the same change; regenerate its pictures with `npm run help:shots -- <article>` after a UI change they show. Any new tool (`ToolId`) or executable user action also registers in the Quick launcher (`src/app/launcher-engine.ts`, `Route::Launcher` in `src-tauri/src/dispatch/policy.rs`, and its `openRoute` spotlight deep-link in `src/app/routes.ts` — see [docs/agents/ui-and-views.md](docs/agents/ui-and-views.md)).
- **Every system:** the Mac comes first, and each feature says where it stands on the others. A change that adds a feature, or takes one to another system, updates its row in `src/help/platforms.ts` (available, in part, pending with its effort in `missing`, or not possible) after checking whether Windows and Linux can do it, then runs `npm run docs:platforms`. Help shows that list, and its test compares it with what each system declares.
- **Help stays true:** any change that alters how a screen looks, a flow's steps, a control's place or name, or a word the user reads updates, in the same change, every Help article that shows or describes it (`src/help/articles.ts`, EN + ES) and regenerates its pictures (`npm run help:shots -- <article>`), so no article ever shows an old screen, a moved button or a removed step. Check the affected articles before reporting a UI change done.
- **Required checks:** run `npm run verify` (runs `build`, `test:web`, `check:platform`, `check:rust`, and `cargo test`; pass `--ui` for WebKit smoke tests, `--macos` for OS contracts, or `--full` for all). Keep `npm run check:rust` (Clippy `-D warnings`) clean across the app, `helpers/wire`, and `platform/unix/helpers/*`. Use `npm run test:stress`, `npm run test:capture`, `npm run check:leak`, and `npm run test:models` when touching concurrency, capture rules, Meetings leaks, or local models.

## Real meetings

Nothing of a real meeting enters the repository: not in a sample, a test, a prompt, a picture, a doc or a commit message. This covers names, and also topics, phrases and terms of someone's work. When someone hands you one to test with (a transcript, a summary, audio, a screenshot, or a phrase in the chat):

1. **Save it first** in `private/meetings/` at the root of the main checkout, as text when it has text. Git ignores `private/`, and every worktree reads that one folder. Add its people, companies and projects to `private/terms.txt`, one a line. A phrase from the chat goes there too.
2. **Work from there.** A script or a test that needs the real file takes its path as an argument or a variable, and stays out of `cargo test` and CI. Scratch files with its content stay in `private/`.
3. **Invent what you commit.** To keep a case, find what makes it fail (two people with one name, a sentence cut in two) and write another meeting with that shape: other people, another trade, other words. Changing the names is not enough. Take pictures only of the invented library of `src/bridge/meeting-library-sample.ts`.
4. **Let the check decide.** `npm run check:private` compares the repository with `private/`. The hooks of `.githooks/`, which `npm ci` turns on, refuse a commit or a push that holds a private term or six words in a row of a private text. Never skip them (`--no-verify`). They cannot read pictures or sound: look at each one yourself.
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
