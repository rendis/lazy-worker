# P2: capture results

Test tool: `main.swift`, built as `build/P2Capture.app` by `build.sh` so macOS asks the permissions for the test app. `smoke.sh` records while macOS speaks a sentence; `analyze.py` measures echo. WAV files are test data and are deleted after each analysis.

## MacBook Pro M2 Max, macOS 26.6.2 (2026-11-28)

| Check | Result |
| --- | --- |
| Builds for arm64 and x86_64 with a macOS 12 target | yes (features behind `#available`) |
| Detect who uses the microphone (`p2 procs`, Core Audio process list, 14.2+) | yes: names the process and bundle id (`input=true`) |
| Meeting channel through a Core Audio process tap | yes: 48 kHz stereo float, 1055 callbacks in 11.2 s, no gaps; only the "audio capture" permission, no Screen Recording |
| Meeting channel through ScreenCaptureKit | needs Screen Recording; refused until granted ("The user declined TCCs for application, window, display capture") |
| Microphone through AVAudioEngine | permission granted, but every sample is 0: the lid is closed (`AppleClamshellState = Yes`), and a MacBook cuts its built-in microphone in hardware with the lid closed |
| Start offset between channels | known per channel from host time (0.7 to 1.5 s); `analyze.py` aligns them |
| Echo without headphones | not measured yet: needs a working microphone |

## Findings for the design

1. **Prefer the process tap on macOS 14.2+.** It needs only the audio capture permission, not Screen Recording, and it can tap only the meeting app (`--app <bundle id>`), so music or other apps stay out.
2. **ScreenCaptureKit is the path for macOS 13.0 to 14.1**, and it needs Screen Recording.
3. **Closed lid means no built-in microphone.** The app must detect it (default input is the built-in microphone and the lid is closed) and say plainly that the user's voice will not be transcribed, before the meeting starts. This matters because Lazy Worker already offers sleep with the lid closed.
4. The same Core Audio process list that the tap uses also detects the meeting: a process with `input=true`.

## Still to run

- Echo: lid open (or an external microphone) and speakers, then with headphones.
- ScreenCaptureKit with `--sck-mic` (microphone from the same stream, macOS 15+) after granting Screen Recording.
- Meet, Zoom and Teams with `--app`.
- The M2 (macOS 26) and the Intel Mac (macOS 12: expected unsupported).
