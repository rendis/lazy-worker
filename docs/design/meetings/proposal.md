# Meetings: proposal

> Historical design record. See the [current system design](../README.md) and [user guide](../../user-guide.md) for the shipped behavior.

Build plan: [build-plan.md](build-plan.md). Status: proposal, 2026-11-28; revised 2026-11-29 (see "Version 1, decided" and the [user story](storytelling.md), which win where older sections differ). Nothing is built. The proofs of concept in the last section come first, and their results can change this design.

Origin: the ECOS project (a local meeting recorder, six Rust proofs of concept, no product). This proposal brings that idea into Lazy Worker as one tool.

## Goal

A tool that follows a meeting on the user's device and leaves a private record of it:

- who said what, with the time, in real time;
- a formatted transcript and, at the end, a summary with agreements and pending items;
- notes, folders and tags around the meetings, with search by meaning;
- sharing with a paired device, on demand.

Everything runs on the Mac. No meeting content goes to a server.

## Not goals

- No audio or video is ever stored. Nothing can be listened to again or transcribed again. The owner accepts this.
- The app does not hide from, or work against, any security or management tool (MDM, Netskope, Forescout, or similar). It only adds privacy for the user.
- The app does not tell the other people in the meeting. Telling them is the user's responsibility. The app reminds the user when a recording starts.

## Hard rules

1. Nothing reaches the disk in plain. The app encrypts in memory, then writes. No step writes plain data "to process it later". This covers text, pictures, voiceprints, the search index and any buffer.
2. Audio lives in memory only while it is transcribed, then it is dropped.
3. Only the app can read what is stored.
4. Only the person at the device starts a recording. A remote device never starts one.
5. Voiceprints never leave the device.
6. macOS shows its microphone and screen capture indicators and names the app. The app never tries to hide them.

## Threat model

Protect against: other programs and other users on the Mac, the network, and a copy of the disk or of a backup.

Accepted limits, stated to the user in plain words:

- The device's administrator and management tools can see more.
- An app the user gave Accessibility, Screen Recording or Input Monitoring can read what is on screen or typed. The app cannot detect a read through Accessibility.
- An observer sees that Lazy Worker uses the microphone, captures a window, runs a model and writes to one file. It does not see the content.
- What the user copies or exports out of the app is outside the vault.
- The guarantees hold for release builds only (hardened runtime, no `get-task-allow`).

## What the user sees

- When the app detects a meeting, it asks whether to record. "Always record" is a setting the user turns on.
- A small floating window shows the live transcript. It does not take the focus.
- The transcript always appears at once. Formatting is the user's choice: live, or after the meeting.
- After the meeting: the formatted transcript, the pictures, the summary. The user can name a voice, add notes and tags, and put the meeting in a project.
- "Keep only the summary" removes the full transcript and its pictures. It cannot be undone, so the app asks first, in that place.
- Models come in named tiers (Light, Balanced, Best quality). The app recommends one for the machine. At most three, all tested.

## Version 1, decided on 2026-11-29

Second round (owner, same day):  the Meetings section works like Obsidian (folders, tags, dashboard, one search box by meaning); one AI engine at a time with an optional local fallback; a Record button that works with detection off. Details in [storytelling.md](storytelling.md).

The owner chose the simplest version that keeps the best quality, for their own use first and the team later.

- **Platform:** Apple silicon, macOS 14.2 or later. No Intel, no macOS 12 or 13, no model tiers. First Mac: the owner's M3 with 16 GB.
- **Transcription stays on the device, always.** Whisper large-v3-turbo, cut at pauses (2 GB, about 2 points of error above the best model in P1). Audio never leaves the device and is never stored.
- **The text work runs where the user chooses:**
  - "On this device": Gemma 4 E4B, fully local.
  - "My AI account": the user's subscription through its official command-line tool (`codex exec` with a ChatGPT plan, `claude -p`, `gemini -p`), or an API key (OpenRouter, OpenAI, Anthropic) kept in the Keychain by the existing providers module. No unofficial use of subscription tokens. Copilot only if it has an official path (to check).
  - In "My AI account" mode the transcript text goes to that provider (no audio, no images). Engines in version 1: Claude Code (plan, official CLI), Copilot (plan, official CLI if any), OpenRouter (key), a custom OpenAI-compatible service (address, key, model), and Gemma 4 E4B on the device. The app says so plainly before the user turns it on. Local is the default.
- **Engines (fourth round, 2026-11-29):** ChatGPT (Codex) and Copilot plans through in-app sign-in (ChatGPT device code; GitHub OAuth for Copilot), following the flows LiteLLM documents ([chatgpt](https://docs.litellm.ai/docs/providers/chatgpt), [github_copilot](https://docs.litellm.ai/docs/providers/github_copilot), [subscriptions](https://docs.litellm.ai/docs/subscriptions)), built into our Rust providers module with tokens in the Keychain. LiteLLM itself is not bundled: it would add a Python runtime and a local HTTP port, and its PyPI package was compromised twice in 2026 (March and October) with credential stealers. Keys: OpenRouter, Anthropic, OpenAI, and any OpenAI-compatible service. No Claude plan. No engine program is installed or run, so nothing of the meeting lands in an engine's session files.
- **Echo:** WebRTC AEC3 with the tap as the far-end reference, configured as its documentation recommends; no further proof of concept.
- **One transcription model** for Spanish, English and mixed speech (Whisper turbo detects the language per chunk); no per-language models.
- **Pictures** stored as WebP.
- **Route:** the provider call leaves directly, or through a paired device with the existing relay and Pass-through (the key stays on that device; TLS goes end to end). Same rules and same disclaimer as the rest of Lazy Worker.
- **Two views of one meeting:**
  - **Transcript:** clean and corrected, who said what, with times.
  - **Extract:** what matters (decisions, pending items with owner and date, open questions, key points), without the small talk. Every item links to the transcript segments it comes from. Hovering or clicking an item highlights those segments; one item can cite several moments of the meeting.
- **Speaker names:** a diarization model splits the voices; the app reads the highlighted speaker's name on the meeting window and proposes "Person 1 is <name>?". A name is set only when the user confirms. P8 (public calls): on Zoom and Google Meet in gallery view it named 92% of the speech time rightly with no wrong proposal (threshold 60%, at least 3 votes; a hint naming how the app marks the speaker; 1120 image tokens; an extra frame every 8 s in long turns). On Microsoft Teams the local model saw no name (its only mark is a purple label): not offered there in version 1; a color check on the label, or the hosted model, are untested options. Voices the user confirms with the same name are merged, because diarization splits one person into several voices. Stop reading frames for a voice once named.

### User story and mockups

The full flow, every control and why it exists, with mockups: [storytelling.md](storytelling.md). The running summary during the meeting is in version 1 (the floating window shows it).

### How the model is used

Each transcript segment gets a stable id (meeting, time, speaker). The model never sees more than it needs:

1. **Live, per chunk:** clean the new text (punctuation, joins, lists). Input: the new segments plus a short tail of the document. Output: only the new part.
2. **At the end:** extract from the whole clean transcript (an hour is about 15,000 tokens, small and cheap for a hosted model). Output: structured items, each with the segment ids it rests on.
3. **Check before showing:** every cited id must exist, and each item shows the quoted lines it cites. An item with no valid source is dropped. Model output is shown as text only.

### Version 2 (not now)

- Telling the user when someone asks them something, with the context.
- Sharing meetings with paired devices and the team.

## Pipeline

1. **Detect.** Core Audio reports that another process uses the microphone (the ECOS watcher did this with `IsRunningSomewhere`, and names the process on macOS 14+).
2. **Capture two channels.** The microphone is the user. The meeting audio is everyone else. So the user needs no voiceprint to be named.
3. **Clean and cut.** Voice activity detection cuts at pauses, never at a fixed length. Without headphones the microphone also hears the speakers, so the same words arrive on both channels: remove the echo, or drop microphone text that repeats the other channel. (New in this review.)
4. **Speakers.** A fixed, small voiceprint model labels the voices of the meeting channel. It also labels the microphone channel when several people share one room.
5. **Transcribe.** One transcription model per tier. The raw transcript is always kept as the source.
6. **Shared screens and speaker names.** Capture the meeting window by window id. Keep a picture only of shared screen content, cut to its area, when it changes; drop frames of people (camera tiles, speaker view, gallery) and of the meeting app itself, using the app's share layout plus macOS Vision face and text detection; drop a frame in doubt. Frames read for speaker names are dropped at once. Pictures are encrypted in the vault and never sent to the AI engine (owner, third round, 2026-11-29).
7. **Format.** A language model gets a short tail of the document and the new text (no picture; P6 showed pictures make it invent). It writes only the new part. It fixes punctuation at the joins and makes lists.
8. **Summarize** at the end.
9. **Index** for search: a small embedding model on this device (EmbeddingGemma class, a few hundred MB), text only; the index lives in the vault and never goes to the AI engine. Search combines words and meaning.

One meeting clock orders the two channels.

### Models

Each role sits behind an interface: transcribe, speakers, format and summarize, search. A change of model is a new adapter. At most two runtimes (`llama.cpp`, `sherpa-onnx`).

Candidates, all kept until the test decides:

| Role | Candidates | Known limits |
| --- | --- | --- |
| Transcribe | Parakeet v3, Whisper large-v3, Gemma 4 E2B/E4B audio, LFM2.5-Audio, EmbeddingGemma 2 with a reader layer | Gemma 4: clips of 30 s, no timestamps, Spanish not listed. LFM2.5-Audio and the reader layer: English only on their cards. |
| Speakers | a small speaker-embedding model through `sherpa-onnx` | fixed for every tier, so voiceprints stay comparable |
| Format, pictures, summary | Gemma 4 E2B or E4B, an LFM2 text model | speed on Intel |
| Search | an embedding model | a change of model forces a new index |

Decided after P1 (real speech: an AMI meeting, VoxPopuli Spanish, a mix) and P6 (live formatting):

| Tier | Transcribe | Format | Why |
| --- | --- | --- | --- |
| Best quality (Apple silicon, 16 GB or more) | Gemma 4 E4B | Gemma 4 E4B, live | Lowest error on the meeting (22.8%) and the mix (12.5%), 9.4% on Spanish; the only model that formats well live; one model and one runtime for both roles |
| Balanced (Apple silicon, 8 GB) | Whisper large-v3-turbo, cut at pauses | Gemma 4 E4B after the meeting, if memory allows | About 2 points above E4B on each file, 2 GB, fast |
| Light (Intel, CPU only) | Parakeet v3, cut at pauses | after the meeting | The only model fast enough without a GPU (0.037 of real time on CPU); best on Spanish (7.7%), but drops short replies and overlapping speech in meetings (34.3%) |

Rules found on the way:
- Always cut audio at pauses into chunks under 30 s. Whisper on a whole file repeats phrases and detects the language once (79 to 88% error); Parakeet's ONNX export fails on files over about 6.6 minutes.
- LFM2.5-Audio is out: it translates real Spanish speech into English.
- Gemma 4 runs with reasoning off, or it spends its tokens thinking.
- Not verified: a real Intel Mac and a base Apple silicon chip (estimates only), live latency of a chunk (up to 28 s to close), language switches inside one sentence.

Before a model enters a tier, read its license for redistribution and commercial use. (New in this review.)

Models are downloaded on demand, pinned by hash. The download shows the model host that this device fetched a model. That is accepted.

## Storage: the vault

- One container file, so the sizes and times of single meetings do not show.
- One key per meeting, wrapped by the vault key. Deleting a meeting destroys its key.
- The vault key is in memory only while the vault is unlocked. The vault locks on screen lock and after idle time. Touch ID is optional.
- Recovery is the user's choice: one plain question at setup, a phrase to copy or print, and it can be turned on later. Without it, a lost Keychain or a new Mac means the vault is gone. The app says this in plain words.
- Unnamed voiceprints live inside their meeting and go with its transcript. Naming one makes it a known voice.
- The search index, embeddings included, lives in the vault. It is opened in memory at unlock. (New.)

New in this review:

- **Write as the meeting goes.** With no plain copy on disk, a crash loses what is only in memory. So the app appends encrypted pieces every few seconds. A crash loses seconds, not the meeting.
- **Deletion does not reach old backups.** Time Machine and APFS snapshots keep older copies of the container, with the wrapped meeting key inside. The data stays encrypted, but "deleted" is not complete there. Decision: keep the container in backups, because losing every meeting with the disk is worse, and state the limit. Offer "keep out of backups" as an option. P3 showed it is worse than stale ciphertext: an old snapshot keeps the meeting's wrapped key, and the current vault key opens it. So a delete also rotates the vault key: the app makes a new random vault key, wraps the remaining meeting keys with it, and destroys the old one. An old snapshot then needs a key that no longer exists. Then compact the container.
- **Memory.** Wipe keys and audio buffers after use. Keep keys out of swap (`mlock`). Turn off core dumps for the app and the helper.
- **Voices of other people.** A voiceprint is biometric data in several laws. The user is responsible, as with the recording. The app keeps known voices in one list with a clear delete.

## Windows and the screen

- A cover hides meeting content while something captures the screen. It is on by default, with "show anyway". It reuses the capture signals of `src-tauri/native/Presentation.swift`.
  P5 (macOS 26): the window list gives no signal; the Control Center item "Screen Recording is in use", read through Accessibility, does. The cover then closes in about 70 ms, but the first 2 or 3 frames are already taken. So the cover limits exposure and cannot promise none; tell the user, and offer "hide now" and "keep hidden until I open it". Without Accessibility there is no signal at all.
- Set `sharingType = .none` on meeting windows: in P5 it kept a window out of another app's ScreenCaptureKit display capture on macOS 26. It is not the main defense.
- Window pictures by window id, only on change, cost almost nothing (0.18 s CPU in 31 s) and never include our floating window (P5).
- When the user shares their own screen and chose to hide the app, the Meetings windows and the floating window hide too.
- Do not rely on `NSWindow.sharingType = .none`: on macOS 15+ ScreenCaptureKit is reported to ignore it. Hide the window.
- An incoming Lazy Worker Screen session is a capture: the cover applies. (New.)
- Meeting windows are Tauri windows with `incognito(true)` (P7: no trace on disk; the default store wrote the transcript to LocalStorage and IndexedDB) and `restorable = false`. Copy through native code with the concealed type; WebKit's own copy cannot carry it.
- Meeting windows use a WebKit store that does not persist. No content in `localStorage` or in the saved window state. Pictures are served decrypted from memory through an own protocol.
- No content in notifications, native window titles, Spotlight, logs or the device log: ids only. Copied text is marked concealed for clipboard managers.
- Model output is shown as text only. Speech and slides are untrusted input, and the model has no tools. Tokenize that text with special-token parsing off, so words such as `<|turn>` or `<__media__>` in speech or on a slide stay plain text (found in P4).

## The model helper

- A helper process of our own that links the runtime. It talks to the app over inherited pipes only: no localhost port, no named socket.
- It has no network access: App Sandbox with no network entitlement. P4 proved it: connect, DNS and UDP fail with `EPERM`, and Metal keeps its speed.
- The app opens the model files and passes them as inherited file descriptors, so the helper can read no file by name.
- Ship it in `Contents/MacOS` with an embedded Info.plist, and link llama.cpp and ggml statically with their backends built in, so it loads nothing after start and passes the hardened runtime.
- It gets text, audio and pictures from the app, and writes nothing to disk.

## Remote devices and sharing

- A new per-device permission, Meetings, off by default, set only at the device that holds the vault.
- Every request that starts, stops or configures a recording is Local-only in the dispatcher.
- A remote window never shows a live transcript.
- Sharing is on demand, like browsing a drive: the other device reads a meeting through the existing link and may save it into its own vault, encrypted with its own keys. Voiceprints are never sent; speaker names go as text.
- The exact sharing flow is open (see Open decisions).

## Platform

- Meeting audio needs ScreenCaptureKit audio (macOS 13+) or Core Audio process taps (macOS 14.2+). macOS 12 has neither without a third-party audio driver, and we will not install one.
- P2: prefer the process tap on macOS 14.2+. It needs only the audio capture permission, not Screen Recording, and it can tap only the meeting app. ScreenCaptureKit is the path for 13.0 to 14.1.
- P2: a MacBook cuts its built-in microphone with the lid closed. Detect it and tell the user before the meeting.
- P2: a Bluetooth headset switches to its call profile when its microphone opens, and the tap stopped at that switch. Capture must rebuild itself on every device change and mark the gap. Not solved yet.
- Decision: Meetings is not available on macOS 12. The tool shows as not supported there, and the rest of the app keeps its macOS 12 target. P2 fixes the exact minimum.
- Capture sits behind the platform adapters, like the activity adapters.
- Intel Macs may only reach the Light tier, or transcript without live formatting. The test decides.

## Open decisions

1. Sharing flow between devices: what the other side can do (read, save, search) and for how long.
2. ~~The container format~~: decided by P3, an own append-only container (XChaCha20-Poly1305, 4 KiB padded records, one file, mode 0600). It was 3 to 4 times faster per append than SQLCipher, keeps one file, and writes plain data nowhere by design.
3. Minimum macOS version (P2).
4. The tiers and their models (P1).
5. The editor (Tiptap is acceptable) and what a note can embed. No remote content.

## Proofs of concept

A test meeting needs a recording to compare models. That recording is made outside the app, with the consent of everyone in it, and deleted after the test. It is the only exception to "no stored audio", and it is not part of the product.

Leak check used in several tests: say or type a rare marker string in the test meeting, then search for it in the app folders, WebKit folders, logs, the unified log, crash reports and temporary folders. It must appear nowhere.

| # | Question | Method | Pass | Proves the design wrong if |
| --- | --- | --- | --- | --- |
| P1 | Which models transcribe Spanish and English well enough, on which Mac? | One real meeting, both languages and a mix, on the three Macs. Compare every transcribe candidate: word error, speed against real time, memory, size on disk. | One model per tier runs faster than real time with usable error. | No candidate is faster than real time on the Intel Mac, or Spanish error is too high for all. |
| P2 | Can we capture two clean channels, and from which macOS? | Capture microphone and meeting audio on each Mac with Meet, Zoom and Teams. Test with and without headphones. Note the indicators macOS shows. | Two channels, in step, echo handled. | Meeting audio needs a driver on a version we must support. |
| P3 | Can the vault hold the hard rules? | Build the smallest vault both ways (SQLCipher, own file). Append during a fake meeting, kill the app, reopen. Run the leak check. Delete a meeting and try to read it. | No marker on disk. A kill loses seconds only. A deleted meeting cannot be read. | A library writes plain temporary files we cannot turn off. |
| P4 | Can the model run with no port and no network? | A helper that links `llama.cpp`, driven over inherited pipes, sandboxed. Check with `lsof` and a network attempt from inside. | No listening socket, the network attempt fails, speed close to the normal server. | The runtime needs a socket or network, or the sandbox stops the GPU. |
| P5 | What do pictures cost, and what does macOS show? | Capture one window by id, only on change. Note the capture indicator and the repeated Screen Recording prompt on macOS 15+. Test the cover and the hide path while another app shares the screen. | Pictures only on change, our floating window never in them, the cover closes before a frame leaks. | Single captures need a permission flow that users will not accept. |
| P6 | Is live formatting fast enough, and does it hurt the call? | Time one formatting pass (document so far, new text, picture) per tier, during a real call. Watch the call's audio and video. | A pass ends before the next one is due, and the call stays smooth. | The call stutters on the recommended tier. Then formatting runs after the meeting only. |
| P7 | Does the webview leak content? | Show a transcript and pictures in a window with a non-persistent store. Run the leak check after closing. | No marker anywhere. | WebKit writes content to disk in a mode we cannot turn off. |

Order: P1 and P2 first, because they decide whether the tool is possible. Then P3 and P4. Then P5, P6 and P7.

## Not verified

These come from vendor pages, third-party posts or memory. A proof of concept or a doc check must confirm each one.

- Gemma 4 audio limits, sizes and speeds; `llama.cpp` support for Gemma 4 audio.
- Spanish coverage of Parakeet v3.
- All model sizes and speeds on Apple silicon and Intel.
- That a single window capture shows the capture indicator, and how often macOS 15+ asks again.
- That ScreenCaptureKit ignores `sharingType = .none` on macOS 15+.
- That a sandboxed helper keeps GPU access.
- The licenses of the candidate models.
