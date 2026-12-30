# Contributing

Thanks for helping with Lazy Worker. It is a toolbox: each tool removes one limit, and every tool shares the same panel, menu, and Quick start.

## Before you start

- **Report a bug.** [Open an issue](https://github.com/rendis/lazy-worker/issues) with your processor architecture, operating system and its version, the Lazy Worker version from **Settings**, and the steps that show the problem. Issues are public: never attach a real transcript, a summary, audio or a screenshot of a meeting. Describe the case with invented people and words.
- **Report a vulnerability.** Never in an issue: follow [SECURITY.md](SECURITY.md).
- **Propose a tool or a larger change.** Open an issue first. Describe the limit it removes and who meets it. Agree on the scope before you write code.
- **Fix something small.** A typo or a clear bug can go straight to a pull request.

## Set up

Follow [Run locally](docs/development.md#run-locally) in the development guide. [Project layout](docs/development.md#project-layout) shows where each part lives.

## Workflow

1. Start a short-lived branch from the latest `main`, in a fork if you do not have write access. Name the branch after the change, for example `feat/clipboard-tool` or `fix/schedule-midnight`.
2. Read [AGENTS.md](AGENTS.md). It holds the project rules, and they apply to people as much as to agents.
3. Keep the change focused on one purpose. Put unrelated fixes in their own pull request.
4. Keep real meetings out. Test with your own only from `private/`, which Git ignores, and invent every sample you commit. `npm ci` turns on hooks that refuse a commit or a push with text from that folder. If you already use your own `core.hooksPath`, call the scripts of `.githooks/` from it. See [Real meetings](AGENTS.md#real-meetings).
5. During development run the tests for the change. Before review, run `npm run verify` on macOS. For changes limited to Markdown, use [Markdown-only verification](docs/development.md#markdown-only-verification) if the native checks already passed on the same code. On Ubuntu or Windows follow [development on your system](docs/development.md#run-locally) and run the web and native tests available there. In the PR, describe the action you tested, the system and architecture, the observed result and anything still unverified. Never put real data in a public log or screenshot.
6. Use [Conventional Commits](https://www.conventionalcommits.org/) for commits and the pull request title, for example `fix: keep the scroll bar from shifting the content`.
7. Open a pull request against `main`. A maintainer reviews external contributions and squash merges after `ready` passes. Delete the topic branch after merge. Maintainers use the same checks for their own branches. The release command alone prepares version commits and tags.

[Check](.github/workflows/check.yml) tests the webview, docs, site build and platform boundaries, audits the app, verifier and helper dependencies, and runs native checks on all three systems for code changes. Changes limited to documentation, Help pictures or existing web translation values keep the web build, tests and audit. New message keys, native labels and mixed changes run all three systems. A green build does not exercise the installed desktop. For changes to installers or the native interface, ask a maintainer to run [Packages](.github/workflows/packages.yml) on a reviewed branch. It builds four installers and exercises the two x64 desktops. See [when to test each system](docs/development.md#when-to-test-each-system) and [how build cleanup works](docs/development.md#build-cleanup).

## Add a tool

Every feature also has a row in `src/help/platforms.ts`, with where it works on each system. Run `npm run docs:platforms` after you change it.

A new tool touches the same places every time. Use this list, and see [AGENTS.md](AGENTS.md) for the detail behind each step.

1. **Register it.** Add the module to `src/app/modules.ts`, which mounts its header, its sidebar entry, its row in Home, and its power and Quick start pills (`toolPills`: name what its switch does in `pill`). Build its view from the shared components in [Building views](AGENTS.md#building-views): buttons, links, tips, questions, status, power and Quick start switches, copy buttons, notices, fields, switches, choices, rows and empty states from `src/ui/ui.ts` (the module icon is `Tool.icon`), and tabs, cards, windows, collapses, disclosures, and popovers from their modules, with the motion and size tokens. Never build one of them by hand: `npm run check:ui` refuses it. A feature can import its own folder, `ui`, `bridge`, `i18n` and the registry in `app/modules.ts`. Register a new feature folder in `FEATURES` in `scripts/check-layers.mjs` and run `npm run check:layers`. In `index.html` a piece is a slot (`data-ui="…"`) and a window is a `<template data-ui="window">`, which `mountUi` builds from `src/ui/ui.ts`; the page never writes their classes. A missing piece is added to `src/ui/ui.ts` first.
2. **Name it in both languages.** Add its English and Spanish strings to `src/i18n/messages.ts`, and its menu entries to `src-tauri/src/tray.rs`.
3. **Keep the system behind an adapter.** Reach system APIs only through `src-tauri/src/platform/`. A new intent adds a trait in `platform/<intent>.rs` that states it, its macOS adapter in `macos/`, its answer in `unsupported/`, its fake in `fake/`, and its field in `System`; the tool takes that field. Shared scheduling and preferences must work without the adapter.
4. **Show times through `src/ui/time.ts`.** A tool can stay on for weeks.
5. **Make its clip.** Build an episode in the [clay workshop](docs/design/clay-workshop/README.md), run `npm run export -- <tool>` there, and add the clip and poster to the tool's help in `src/app/modules.ts`. Add the tool's first step to `steps` and three cards of what it can do to `can` in `src/app/guide.ts`, so the guide and its tour show them. Write its articles in `src/help/articles.ts` (steps, each with the scene of its picture), set `help.article` in `src/app/modules.ts` for the **?** of its header, and run `npm run help:shots -- <article>`.
6. **Document it.** Add a section to the [user guide](docs/user-guide.md) with the clip at its top. Copy a tool card in the [README](README.md), with the poster of the clip, and link it to the new section. List what the tool can do under **What each tool can do** there, one line for each function. A change that adds a function to a tool adds its line too.
7. **Announce it.** Add the tool to the next release in `src/app/changelog.ts` with its `tool`, so What’s new links to it. Add a settings row for it to the tools step of the setup guide in `index.html` when a new user should meet it there.
8. **Work from another device.** Every new request runs on the device of the window that sent it. Declare its `access`, `is_read`, and `runs_on_viewer` in `src-tauri/src/dispatch.rs`, with the capability it needs (`Access::Capability`). A new tool declares its own capability in `src-tauri/src/capabilities.rs` (`Capability`, `ALL`, `module`), with its one plain line in `src/i18n/messages.ts` (`cap*`) and `src/devices/device-capabilities.ts`, and a request for it in `capability_requests` of the dispatch tests. Show its data as text, and keep a control that the device will not take from a remote window off with a reason (`src/bridge/remote.ts`). The tool must work when its data comes from another device. Reach another device only over SSH, and bind any server the tool runs to loopback.
9. **Check the view.** Follow the [desktop interface standard](docs/design/interface.md) and exercise the layout and keyboard checks in both languages.
10. **Expose it in the Quick launcher.** Dynamic items (remote apps, AI apps, providers, actions, devices, unlocked meetings) appear automatically from `launcher::snapshot`. When you add a new `ToolId` or a new executable action, register it in `src/app/launcher-engine.ts` (`toolSpecs` is exhaustive over `ToolId` so `tsc` flags new tools), allow any new local-only command in `Route::Launcher` (`src-tauri/src/dispatch/policy.rs`), and add its deep-link spotlight route in `src/app/routes.ts` (`openRoute`) so "Open in app" lands on the right tab and highlights the item.
11. **Make its failures reach a report.** Follow [What you add](docs/agents/journal-and-reports.md#what-you-add): the mode of the tool, the cause of each failure, the work that no request starts, and its helper or window. Then make it fail on purpose and read the record.
12. **Record what you learned.** Add new subsystem rules to the matching guide in `docs/agents/` (or to [AGENTS.md](AGENTS.md) only if the rule applies across the whole project).

### Where a tool is registered

Step 1 touches these places. The TypeScript and Rust compilers report most of the ones you miss, because each tool is a key in a typed record or an arm in a `match`.

| File | What to add |
| --- | --- |
| `src/bridge/tools.ts` | Add the ID to `ToolId`. |
| `src/app/modules.ts` | Add an entry to `tools` with its title, description, icon and help. Add `section` when it sits under a broader sidebar entry, and `view` when it shares one view with the other modules of its section (then its controls go in its `[data-tool-card]`). Add `row` when its row in Home needs its own name, and `note` for the line that says what it does. |
| `index.html` | A `data-module-view="<id>"` block that holds a `.module-body`. `mountViewHeader` mounts the header before that body. |
| `src/bridge/desktop.ts`, `desktop-types.ts`, `preview/` | The tool in `defaults.quickStart` (`desktop-types.ts`), in `previewStatuses`, and in the list `startPreviewTools` walks (`preview/awake.ts`). Send each new native call through `call`, which uses the one `dispatch` command, and give it a browser-preview result. |
| `src/app/main.ts` | The tool in the initial `statuses`, in `startFailures`, and in `unsupportedTools`. |
| `src/app/icons.ts` | Import each new icon and register it in `renderIcons`. |
| `src-tauri/src/<tool>.rs` | The tool itself: its settings, its status, and its worker behind a platform adapter. |
| `src-tauri/src/platform/` | A trait for each new system intent, its macOS adapter, its unsupported answer, its fake, its field in `System`, and its flag in `Capabilities`. |
| `src-tauri/src/main.rs` | The tool in `ToolId`, `Statuses`, and `Tools`, in `set_active` and `start_selected`, in the one-second clock, and in the stop on exit. Add each new native operation to `Request` in `src-tauri/src/dispatch.rs` and declare its access in `access`; `generate_handler!` registers only `dispatch`. |
| `src-tauri/src/preferences.rs` | The tool's flag in `QuickStart`, and its settings in `Preferences` when it has any. |
| `src-tauri/src/tray.rs` | The tool's state, its start and stop labels in both languages, its menu item, and its action. |
| `src/app/launcher-engine.ts`, `src/app/routes.ts`, `src-tauri/src/dispatch/policy.rs` | Add the new `ToolId` entry to `toolSpecs` (compile-checked) and its deep-link spotlight route (`tool:<id>`) in `openRoute`. Add any new executable `Request` variant to `Route::Launcher` in `policy.rs` and `executeNative` in `src/app/launcher.ts`. |

Run `npm run dev` to work on the panel in a browser with simulated sessions, and `npm run tauri -- dev` for the native app.

## Guidelines

- Write code, comments, and documentation in English. Keep every interface string in English and Spanish.
- Prefer what the project, Tauri, and the installed packages already offer. A few lines of code never justify a new dependency.
- Write documentation in plain language: short sentences, one idea per sentence, the same word for the same thing.
- Never commit secrets or signing keys. Release settings live in `.release.local.json`, which git ignores.
- Only maintainers publish releases. The steps are in [Publish a macOS release](docs/development.md#publish-a-macos-release).

## License

By contributing, you agree that your work is released under the [MIT License](LICENSE).
