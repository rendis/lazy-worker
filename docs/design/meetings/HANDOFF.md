# Meetings: hand-over for the next agent session

Date: 2026-11-30. Written so a new agent (Codex) can continue without losing anything. Read this file first, then `AGENTS.md`, then the documents it points to.

## Where the work is

- Worktree: `/Users/rendis/Projects/Workshop/open source/lazy-worker/.claude/worktrees/meetings-poc`, branch `claude/meetings-poc`. Work only here. `main` is not touched, nothing is pushed, there is no PR.
- The branch has main 0.9.0 merged in (`efb1001`), then the design (up to `c20139b`), then about 80 commits that built and refined the Meetings tool ("Reuniones").
- Untracked scratch in `.claude/` (launch config, reference screenshots, `.claude/ux/` UX screenshots). Never commit it.

## Read these, in order

1. `AGENTS.md`: project rules. Its Meetings lines (search "Meetings", "meeting") record every rule learned while building, and "Building views" lists the shared components. Follow them exactly.
2. `docs/design/meetings/storytelling.md`: the user side, screen by screen (source of truth for words and behavior).
3. `docs/design/meetings/build-plan.md`: stages S0 to S8 and the hard rules (section 2).
4. `docs/design/meetings/build-log.md`: what each stage built, which source it followed, what is verified, plus the review against official sources and three rounds of device-test fixes. Its "State for the owner" section has the device test list and open decisions.
5. `docs/design/meetings/ux-review.md`: UX review for non-technical users (top 10 problems, proposed structure and first-run flow).
6. `docs/design/meetings/proposal.md` ("Version 1, decided" section) and the mockups in `docs/design/meetings/mockups/` (each PNG has a `.json` with its prompt).

## How to work with the owner

- Talk to the owner in Spanish, short plain sentences (about ASD-STE100). Code, comments, docs and commits in English. Conventional Commits, no AI attribution, no Co-Authored-By.
- The target user is NOT technical: plain words, sensible defaults, technical options under "Avanzado".
- Use documented, proven solutions. Take models, thresholds and configs from the published reference setup (example: pyannote 3.1's config). No benchmarks or proofs of concept to choose between documented options; test only what no document answers. Never stay with a technology because it was picked first: switch when a better documented option exists.
- Keep it simple: the owner stops over-engineering (example: the glossary is one list of words, nothing more).
- Before a visual redesign, make an image proposal with the image skill, built on screenshots of the real app (browser preview with sample data), never invented UI. Get approval, then build.
- Device-generic wording ("dispositivo", not "Mac") except real platform limits.
- Universal actions (expand, close, previous/next, copy, more, filter, pause, download, delete, refresh) are icon-only buttons with a tip and an accessible label. Primary actions (Grabar, Detener, Marcar) and confirmations keep their words.
- Every state change animates; panels with tabs keep a fixed height (never sized to content); a tip never inherits a dimmed parent's opacity.
- System code only under `src-tauri/src/platform/` behind a trait (`npm run check:platform`; the allowlist only shrinks). Business logic stays system-agnostic.
- Security: nothing of a meeting on disk in plain (all in the encrypted vault), audio never stored or sent, voiceprints never leave the device, only the person at the device starts a recording, never hide macOS indicators. Keys and tokens never in chat, files, argv, env or logs. Do not print signing identity names. Ask before destructive or outward actions.

## Checks

`npm run build`, `npm run test:web`, `npm run check:platform`, `npm run test:capture`, `cargo test --manifest-path src-tauri/Cargo.toml` (about 1050 tests; a full run can take over 10 minutes; `remote::ssh::tests::a_shell_passes_through...` is flaky under full-suite load and passes alone). Real-model tests are `#[ignore]` and use the models cached in `~/.cache/lazy-worker-poc/models`.

## Testing on the owner's device

- The test device is the owner's Apple M3, 16 GB, macOS 26, reachable as `ssh agilistik` (BatchMode works). The owner calls it "la M2" sometimes; it is the M3. This Mac (where the code is) is an M2 Max.
- A separate app "Lazy Worker Dev" (identifier `com.rendis.lazyworker.dev`) is installed beside the owner's real Lazy Worker, never replacing it.
- **One step to build and install it:** `sh scripts/meetings-dev-deploy.sh` (add `--no-build` to reinstall the app already built). It builds the Dev app signed with the release identity (read from `.release.local.json`, never printed), signs the helpers with their entitlements, verifies the signature, copies it to the device, quits and replaces the Dev app there, opens it, and restores the real app's pairing line (see below). Build output goes to `.claude/dev-deploy/build.log`. `DEVICE=<ssh alias>` targets another device.
- Tell the owner before installing: it quits and reopens Lazy Worker Dev on the device (never the real app), so do not run it while he records a meeting with the Dev app.
- Why the pairing step exists: when the Dev app starts, its `refresh_all` removes the pairing line (`lazy-worker:` comment) that the owner's real app keeps in `~/.ssh/authorized_keys` on the device, because two instances in one account manage the same file. The script keeps a backup in `~/.ssh/authorized_keys.lw-backup` on the device, restores it after the launch and checks there is exactly one such line. Root cause not fixed yet.
- To put the models on a new device without downloading them there: they are cached on this Mac in `~/.cache/lazy-worker-poc/models/` (pinned names and hashes in `src-tauri/src/meetings/models.rs`). Copy each file with `scp` to the catalog's path under `~/Library/Application Support/com.rendis.lazyworker.dev/models/` on the device (folders 0700, files 0600) and compare `shasum -a 256` with the catalog. Otherwise the app downloads them itself from Ajustes.
- To look at the UI without a device: `npx vite --port 1583` and open http://localhost:1583 (browser preview with sample data from `src/desktop.ts`; Settings → Español; query params such as `?meetings=locked`, `?meetings=empty`, `?meetings=models-ready`). Screenshots for mockups come from there.
- Models are already copied to the device under `~/Library/Application Support/com.rendis.lazyworker.dev/models/` (speech, voices, search, screens), hash-checked. Gemma 4 E4B (8 GB) is not.
- Crash reports: `ssh agilistik 'ls -t ~/Library/Logs/DiagnosticReports/ | grep -i -E "lazy|meeting"'`. Permissions: user TCC db `~/Library/Application Support/com.apple.TCC/TCC.db` and system db `/Library/Application Support/com.apple.TCC/TCC.db` are readable over ssh with `sqlite3` (filter `client like '%lazyworker%'`).
- The current Dev build on the device has everything up to commit `e825b65` (UX quick wins).

## What is built (short)

Capture (Core Audio process tap of the meeting app + microphone that follows the meeting app's input device, WebRTC AEC3 and noise suppression), meeting detection and "Grabar" that follows the running meeting app, transcription (Whisper large-v3 turbo with Silero VAD, provisional text in ~1.6 s, language limited to an allowed set with hysteresis), voices (pyannote 3.0 segmentation + WeSpeaker ResNet34, pyannote 3.1 clustering config, final whole-meeting pass, "Tu voz" enrollment), engines (ChatGPT plan device-code sign-in, Copilot as a GitHub App with an empty client id, providers shared with Proxy, Gemma 4 E4B local; profiles Formato and Resumen with model and effort; formatted text stored apart from the original), summaries with validated citations and a suggested title to confirm, the encrypted vault, the library (folders, tags, hybrid search with EmbeddingGemma), the meeting document (Tiptap), the floating window (NSPanel, Liquid Glass), shared screens (perceptual hash trigger, Qwen3-VL 4B finds the shared area, YuNet drops faces) and names read from Teams/Meet/Zoom windows, settings (General · Inteligencia · Conexión · Privacidad; Inteligencia has collapsible Motores / Tareas / Modelos sections), a glossary, model downloads with pause/resume/cancel and deletion.

## Open now

1. **Waiting for the owner's approval:** the redesign in mockups `17-first-run.png` (guided first run, 6 steps), `18-settings-simple.png` (Ajustes → General · Resúmenes · Privacidad · Avanzado, "Resúmenes" for everyone) and `19-settings-advanced.png` (Avanzado with collapsible Descargas, Modelo y esfuerzo, Palabras y voces, Conexión). It replaces the current Inteligencia tab. Not built.
2. In Inteligencia the "Falta preparar los resúmenes" status shows twice (fix with the redesign).
3. Device checks still owed (see build-log "State for the owner" and each round's "device check" items): real Teams/Meet/Zoom with shared screens (Qwen3-VL crop, YuNet on real faces, dedupe), names in Teams (ring hue guessed), microphone permission prompt now that the app has the audio-input entitlement, "Tu voz" on a real microphone and "Tú" in a room, the floating window (no focus stolen, drag, hover), memory on 16 GB with Qwen3-VL (3.85 GB) loaded, ChatGPT plan model list and effort on real calls, provisional text latency next to Teams.
4. Owner decisions still open: the ChatGPT `originator: codex_cli_rs` header (taken from LiteLLM), registering the Copilot GitHub App and setting `COPILOT_CLIENT_ID`, PDF export, the changelog version number (0.10.0), an in-app consent line.
5. Known gaps: starting a recording while the Tu voz window is open opens a second capture helper; a name given to a voice that is later merged is not carried over; enrollment loads Whisper just to embed (slow start); the Dev app removes the real app's pairing line (above).
