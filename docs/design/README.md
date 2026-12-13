# Lazy Worker system design

This map follows the current source tree. See the [desktop interface standard](interface.md) for layout, interaction and review criteria. For setup and controls, see the [user guide](../user-guide.md). For builds, releases and the remote protocol, see [development](../development.md).

## From a window to a device

| Boundary | Responsibility |
| --- | --- |
| [Navigation](../../src/app/navigation.ts) | Opens tools, meeting favorites and the task list. The sidebar and Meetings use the same task view. |
| [Desktop bridge](../../src/bridge/desktop.ts) | Sends typed requests from the webview. The browser preview uses sample data and cannot verify macOS permissions, capture or signing. |
| [Dispatcher](../../src-tauri/src/dispatch.rs) | Establishes the origin from the window or paired device, checks access and routes each request. A device window can read meetings with permission. Recording and speaker assignments stay local. |
| [Platform adapters](../../src-tauri/src/platform/mod.rs) | Supply device capabilities to the core. macOS owns native windows, audio capture, Keychain access and helper processes. |

## A meeting from start to finish

1. [Detection](../../src-tauri/src/meetings/detect.rs) watches for meeting activity when enabled. New users can opt out during setup. The default recording policy asks first. Manual recording opens [preparation](../../src/meetings/meeting-preparation.ts) to check the source and permissions.
2. The [recorder](../../src-tauri/src/meetings/recorder.rs) owns the audio session and opens the meeting in the [encrypted vault](../../src-tauri/src/meetings/vault/). The capture pipeline separates microphone and meeting audio. Audio stays in memory. Notes-only sessions do not require speech models.
3. [Transcription](../../src-tauri/src/meetings/transcribe/) splits speech at pauses, runs local inference and writes segments to the vault. The live view receives updates as they arrive. Capture gaps can leave a partial transcript. Retrying cannot reconstruct lost audio.
4. [Naming](../../src-tauri/src/meetings/naming/) associates the detected voices with names. The [participant list](../../src/meetings/meeting-participants.ts) and transcript use the same [picker](../../src/meetings/meeting-voices.ts). Saved voices are selected by ID. Only names and identifiers reach the picker.
5. The [summary engine](../../src-tauri/src/meetings/summary/) builds summaries from text. A configured cloud engine receives text. Shared-screen images are processed locally. The [meeting document](../../src/meetings/meeting-document.ts) links the result to the transcript and tasks.

### Transcription models

The Models tab shows one radio button per transcription model. Download state and selection are independent. The [webview](../../src/bridge/meeting-asr.ts) and [native model store](../../src-tauri/src/meetings/models.rs) must agree on which files a recording needs.

| Selected model | Language setting | Required transcription models |
| --- | --- | --- |
| Whisper | Any | Whisper |
| Cohere Nano | Fixed English or Spanish | Cohere Nano |
| Cohere Nano | Automatic or two languages | Cohere Nano and Whisper. Whisper detects the language and handles unsupported speech. |

[Preferences](../../src-tauri/src/preferences.rs) store the engine at the top level on disk. Older readers reject unknown fields inside meeting settings and could otherwise lose privacy choices on downgrade. The webview still receives the engine with the meeting settings.

### Voice corrections

A merge requires confirmation. It rewrites the affected transcript lines and keeps aliases for later turns in that meeting. Available samples contribute to local matching in future meetings. A match still depends on audio quality and the distance from competing matches. **That’s me** assigns speech to **You** in the current meeting. It leaves the owner's enrolled voiceprint unchanged.

### Floating window

The [native controller](../../src-tauri/src/meetings/floating.rs) separates the preview from a recording. The preview uses sample content and keeps edits in memory. During recording, the panel accepts keyboard focus for notes. [Note writes](../../src/meetings/float-writing.ts) include the previous text so a stale edit cannot silently replace another edit. Window geometry is stored separately from meeting content.

## Design history

The [original meeting proposal](meetings/proposal.md), [build plan](meetings/build-plan.md), [build log](meetings/build-log.md) and [visual explorations](redesign/README.md) explain earlier decisions. For present behavior, use this map and the user guide. The [clay workshop](clay-workshop/README.md) describes how to produce tool clips.
