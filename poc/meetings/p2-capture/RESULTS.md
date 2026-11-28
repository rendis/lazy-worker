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

### With AirPods Pro as microphone and output (lid closed)

| Run | Change | Meeting channel | Microphone |
| --- | --- | --- | --- |
| 1 | tap first, then the microphone | 7 s of 14, then no more callbacks | no callbacks |
| 2 | microphone first, 2 s to settle, restart the engine on `AVAudioEngineConfigurationChange` | no callbacks | 48 kHz, all zeros (engine on the built-in microphone, not the AirPods) |
| 3 | also set the default input device on the engine; tap-only aggregate (no output sub-device) | no callbacks | AirPods at 24 kHz (call profile), one restart, all zeros |

What it shows:
- Opening the AirPods microphone switches them to the Bluetooth call profile (input at 24 kHz). The tap, built on the output device, stops at that switch and does not come back. This is the likely cause; it is not proven.
- The all-zero microphone in run 3 is not explained. Nobody spoke, and AirPods may send digital silence when they hear no voice. To test it, speak during a run.
- Stopped after three attempts. This is open, and it matters: many people take meetings with Bluetooth headsets. Next things to try: rebuild the tap when the default output device or its format changes (`kAudioHardwarePropertyDefaultOutputDevice` and `kAudioDevicePropertyNominalSampleRate` listeners); a tap tied to the meeting app's processes (`--app`) instead of a global tap; and ScreenCaptureKit audio with `--sck-mic` as the comparison.

### Echo without headphones (monitor speakers, iPhone microphone through Continuity)

The lid stays closed, so the test used the iPhone's microphone (`--mic iPhone`), picked by name without changing the system default.

| Run | Echo in seconds with meeting speech | Correlation | Delay |
| --- | --- | --- | --- |
| plain microphone | 5 of 5 | 0.47 to 0.79 | about 125 ms |
| macOS voice processing (`--vp`) | not measurable | - | - |

- Without headphones, the microphone clearly hears the meeting from the speakers. The same words would be transcribed twice, once under the user's name.
- macOS voice processing is not the fix: while it was on, the meeting audio dropped from about 0.08 to 0.003 RMS (macOS lowers other apps' audio for voice processing), so the user would hear the meeting much quieter. The microphone then came as 5 channels and our mono conversion gave silence. Rejected.
- The fix to test next: our own echo canceller, using the tap as the far-end reference (we have the exact meeting signal and the delay is stable, about 125 ms here), for example WebRTC AEC3. Simpler fallback: drop microphone text that repeats meeting-channel text from the same seconds.

### Watchdog for the tap

`Tap.startWatched` rebuilds the tap when no audio arrives for a second and records each rebuild. In the runs with the monitor speakers it never had to act (0 rebuilds). It is not yet tested with a Bluetooth headset, because the AirPods were no longer connected.

## Findings for the design

1. **Prefer the process tap on macOS 14.2+.** It needs only the audio capture permission, not Screen Recording, and it can tap only the meeting app (`--app <bundle id>`), so music or other apps stay out.
2. **ScreenCaptureKit is the path for macOS 13.0 to 14.1**, and it needs Screen Recording.
3. **Closed lid means no built-in microphone.** The app must detect it (default input is the built-in microphone and the lid is closed) and say plainly that the user's voice will not be transcribed, before the meeting starts. This matters because Lazy Worker already offers sleep with the lid closed.
4. The same Core Audio process list that the tap uses also detects the meeting: a process with `input=true`.

5. **Device changes are part of normal use.** A headset that joins, leaves or switches profile changes the input and output devices during a meeting. Capture must rebuild itself on every change and say so in the transcript (a gap marker), never fail silently.

## Still to run

- Bluetooth headset capture (see the AirPods table above).
- Echo: lid open (or an external microphone) and speakers. Postponed by the owner on 2026-11-28; not a blocker.
- ScreenCaptureKit with `--sck-mic` (microphone from the same stream, macOS 15+) after granting Screen Recording.
- Meet, Zoom and Teams with `--app`.
- The M2 (macOS 26) and the Intel Mac (macOS 12: expected unsupported).
