# Meetings: build plan for version 1

> Historical design record. See the [current system design](../README.md) and [user guide](../../user-guide.md) for the shipped behavior.

Status: plan, 2026-11-29. Branch `claude/meetings-poc` (main 0.9.0 merged in). Nothing of the tool is built yet.

Read with:
- [storytelling.md](storytelling.md): every screen, control and why (the source of truth for the user side), with the mockups in `mockups/`.
- [proposal.md](proposal.md): goals, hard rules, threat model, technical decisions. Where it differs from the story, the story and the "Version 1, decided" section win.
- Proofs of concept in `poc/meetings/` (each has a `RESULTS.md`): p1 models, p2 capture, p2-echo, p3 vault, p4 helper, p5 window capture and cover, p6 live formatting, p7 webview, p8 speaker names.

## 1. What version 1 is

A Lazy Worker section, "Reuniones", that follows a meeting on the user's device and leaves a private record: who said what, the shared screens, a running and a final summary with linked sources, notes, folders and tags, and search by meaning. First user: the owner, on an Apple M3 with 16 GB and macOS 26. Then the team.

Not in version 1: links between meetings, folder suggestions by the agent, sharing with other devices, "te están preguntando a ti", Intel, macOS before 14.2, a Claude plan.

## 2. Rules that every stage keeps

Hard rules (owner):
1. Nothing reaches the disk in plain. The app encrypts in memory, then writes. No temporary plain files, journals or caches.
2. Audio lives in memory only while it is transcribed. It is never stored and never sent anywhere.
3. Only the app reads what is stored.
4. Only the person at the device starts a recording. A remote device never does.
5. Voiceprints never leave the device.
6. macOS's microphone and capture indicators are never hidden.

Decided rules:
- Pictures: only shared screen content, cut to its area, kept when it changes, encrypted, stored as WebP. Never people (camera tiles, speaker view, gallery) or a share that shows the meeting app. A frame in doubt is dropped. Frames read for speaker names are dropped at once. Pictures never go to the AI engine.
- The AI engine gets transcript text only. Model output is shown as text only; untrusted text (speech, screen text) is tokenized with special tokens off.
- No local HTTP port and no named socket for helpers; inherited pipes only.
- Every webview call goes through `dispatch` (`src-tauri/src/dispatch.rs`) with `access`, `is_read`, `runs_on_viewer` declared. Starting, stopping and configuring a recording are `Access::LocalOnly`. A new per-device `Capability::Meetings`, off by default, gates any remote read of meetings. A remote window never shows a live transcript.
- No content in notifications, window titles, Spotlight, logs or the device log (ids only). Copy through native code with the concealed pasteboard type.
- Text: English and Spanish strings together in `src/messages.ts`; device-generic wording ("dispositivo", not "Mac") except for real platform limits.
- Prefer documented libraries; test only what no doc answers (memory note "use documented solutions").

## 3. Technical choices (decided and why)

| Part | Choice | Evidence |
| --- | --- | --- |
| Platform | Apple silicon, macOS 14.2+; the app keeps its macOS 12 target and shows the tool as not supported below 14.2 | p2: meeting audio needs a Core Audio process tap (14.2+) without Screen Recording |
| Meeting audio | Core Audio process tap of the meeting app's processes; rebuild on device change with a watchdog and mark the gap | p2 |
| Microphone | AVCaptureSession on the wanted device (AVAudioEngine follows only the system's default input), set up again when that device changes; warn when the lid is closed and the built-in microphone is the input | p2 |
| Echo | WebRTC AEC3 (`webrtc-audio-processing`, statically linked), tap as far-end reference, configured per its docs | p2-echo: 20–24 dB ERLE |
| Meeting detection | Core Audio process list, a known meeting app or browser with `isRunningInput`; for a browser, warn that its whole audio is heard | p2 |
| Cutting | voice activity cuts at pauses, chunks under 30 s | p1: whole files break Whisper and Parakeet |
| Transcription | Whisper large-v3-turbo through whisper.cpp, one model for Spanish, English and mixed speech | p1: within ~2 points of the best on real AMI/VoxPopuli/mix, 2 GB |
| Speakers | sherpa-onnx diarization (pyannote segmentation + speaker embedding); "Tú" from the microphone channel | p8 |
| Speaker names | read the highlighted name on the meeting window at turns; propose at 60% with 3+ votes; Zoom and Meet only; merge voices given the same name | p8: 92% of speech time named, 0 wrong proposals; Teams 0% |
| AI engine | one at a time; plans (ChatGPT/Codex, Copilot) with in-app sign-in ported from LiteLLM's documented flows; keys (OpenRouter, Anthropic, OpenAI, Gemini, the Proxy catalog, custom OpenAI-compatible) through the shared providers module; Gemma 4 E4B local as engine or fallback | owner decisions; LiteLLM not bundled (Python, local port, two 2026 PyPI compromises) |
| Live formatting | text only, bounded tail of the document plus new text; never the whole document; never a picture | p6: E4B 6–7 s per pass, pictures make it invent |
| Summary | items with transcript segment ids; every cited id must exist and its lines are shown; schedule set by the user | p6, story |
| Local model helper | own binary linking llama.cpp statically, App Sandbox with no network, model files as inherited fds, embedded Info.plist | p4 |
| Vault | own append-only container: XChaCha20-Poly1305, 4 KiB padded records, one file, mode 0600; one key per meeting wrapped by the vault key; delete rotates the vault key, then compacts | p3 |
| Vault key | random, in the Keychain, opened with Touch ID or password; locks on screen lock or idle; optional recovery phrase; keys `mlock`ed, core dumps off | p3, story |
| Search | local embedding model (EmbeddingGemma class), text only, hybrid with keyword search, index inside the vault | documented; owner |
| Windows | Tauri windows with `incognito(true)`, `restorable = false`, no content in titles; pictures through an own URI scheme from memory with `no-store` | p7 |
| Floating window | Liquid Glass on macOS 26 (system material before), never takes focus, resizable, three modes and three sizes | story, mockups 06 and 01 |
| Cover | the Control Center "Screen Recording is in use" item read through Accessibility; hide our windows; `sharingType = .none` as an extra layer; tell the user the first 2–3 frames can leak | p5 |
| Shared screens | capture the meeting window by id on change; keep only shared content using the share layout plus macOS Vision face and text detection | rule from the owner; not tested yet |

## 4. Stages

Each stage ends with its tests green (`npm run build`, `cargo test --manifest-path src-tauri/Cargo.toml`), the check listed, and a commit. The owner tries each stage on the M3.

### S0. The section and its skeleton
- Register "Reuniones" in `src/modules.ts` with its shared header (help popover, status, quick start bolt, power = detection, plus a "● Grabar" button), and its two tabs "Reuniones" and "Ajustes".
- Settings card with tabs General, Inteligencia, Conexión, Privacidad, rows as in the story (section 9), wired to preferences.
- Platform gate: an unsupported adapter below macOS 14.2 and on other systems; the section says so.
- `Capability::Meetings` (off by default) and the `dispatch` request variants as stubs.
- Check: browser preview shows every screen with sample data (`src/desktop.ts`); strings in English and Spanish.

### S1. The vault
- Port p3's container (backend B) into `src-tauri/src/meetings/vault.rs`: append, read, delete with vault key rotation, compaction, recovery phrase, Touch ID unlock, lock on screen lock and idle.
- Check: p3's tests (kill during a meeting loses seconds; marker leak check finds nothing in plain; a deleted meeting cannot be read; core dumps off; keys locked in memory) run in `cargo test`.

### S2. Capture
- Swift helper in `src-tauri/native/` (or a module of the existing helper): process tap per meeting app, microphone, device-change rebuild, lid check, meeting detection; frames to the app over a pipe.
- AEC3 in Rust on the two channels.
- The detection prompt ("Grabar" / "Ahora no", closes as "Ahora no" after 20 s; browser warning), the menu bar item, "Grabar automáticamente".
- Check: record a real call on the M3 with and without headphones; both channels in step; no echo text; rebuild works when AirPods connect mid-call (test owed from p2).

### S3. Transcription and speakers
- Sandboxed helper (p4 pattern) with whisper.cpp and sherpa-onnx; models downloaded on demand, pinned by hash; chunks cut at pauses; segments with stable ids and the meeting clock.
- Diarization labels; "Tú" from the microphone.
- Check: a 30-minute real call transcribes in real time on the M3 next to Zoom, memory within 16 GB; Spanish, English and mixed.

### S4. Floating window and live view
- Floating window: modes Texto, Resumen, Ambos (split); sizes Expandido, Compacto (last five turns, follows unless the user scrolls), Mínimo; resizable; controls on hover (Marcar, Pausar, Detener, Abrir, Ocultar, Actualizar resumen); speaker labels with one color per person, the same everywhere.
- Live view in the app: full width, draggable divider, transcript, running summary, notes.
- Hide on our own screen share and when the cover signal fires; `sharingType = .none`.
- Check: works over Zoom and Meet on the M3; no focus stolen; the leak check after closing finds nothing (p7 method).

### S5. AI engine and summaries
- Engine picker as in mockups 12 and 15, sharing the providers list with Proxy; add Gemini, Anthropic and OpenAI to the catalog (test each with Claude Code and Codex in Proxy too).
- Plan sign-in: ChatGPT device code; Copilot through Lazy Worker's own GitHub OAuth app (register it). Tokens in the Keychain, renewed by themselves. Disclaimer next to "Con tu plan".
- Custom provider form: Modelo disabled until the key is checked, then loaded from the service (mockups 13 and 14).
- Gemma 4 E4B local as engine or fallback ("Si el motor no responde, usar este dispositivo"), reasoning off.
- Live formatting, running summary on the user's schedule plus "Actualizar resumen", final summary with validated citations, titles made from content.
- Every engine call over HTTPS from the app, directly or through another device (Conexión tab); no engine program is run.
- Check: one real meeting summarized by ChatGPT plan, OpenRouter and Gemma; every item's sources open the right lines; nothing of the meeting appears on disk outside the vault (marker check).

### S6. Library
- Section layout as in mockup 05: column with En curso, Recientes, folder tree (drag to move), tags; dashboard with collapsible Hoy, Pendientes de tus reuniones, Esta semana.
- One search box: hybrid keyword and meaning search, local embedding model, index in the vault; filters behind the funnel icon.
- Meeting document (mockup 02): editable title and properties, summary as rich text (Tiptap), task list, source markers with hover quotes, notes, transcript side panel; "…" menu (copy, export with a warning, move, keep only the summary, delete — the last two ask in place).
- Check: 50 sample meetings: search by meaning finds the expected ones; editing never loses text; delete and keep-only-summary pass the vault checks.

### S7. Shared screens and speaker names
- Window capture by id on change (p5); keep only shared content (share layout, Vision faces and text); WebP; encrypted; shown in the transcript and under the summary items from that moment.
- Speaker name proposals (p8 parameters), merge, known voices (rename, delete) in settings.
- Check: the "only shared content" rule on several public recordings of Zoom, Meet and Teams with screen shares and with self-shares of the call (test owed); proposals never wrong on the sample.

### S8. Privacy, polish and release
- Cover with the Accessibility capture signal; Touch ID gate; retention setting ("Guardar transcripciones").
- Automated leak checks (marker method from p3 and p7) in the test suite.
- README card and "What each tool can do" lines, user guide section with the clip (clay workshop), `src/changelog.ts` entry in English and Spanish, CONTRIBUTING checklist, AGENTS.md lines learned on the way.
- Check: release build with the hardened runtime; the whole flow on the M3; then on a second Apple silicon device.

## 5. Owed checks and open items

- Shared-screen selection rule (S7) and AirPods capture (S2): not tested yet.
- Copilot: register Lazy Worker's GitHub OAuth app; confirm the flow LiteLLM documents.
- Gemini in Proxy: its OpenAI-compatible endpoint is Chat Completions; Codex needs Responses.
- Diarization on Spanish beyond the one Meet video.
- The company GLM: confirm it speaks the OpenAI API.
- Same color per person in the floating window and the app (mockups differ).
- Memory on 16 GB with Gemma local, Zoom and a browser at once.
