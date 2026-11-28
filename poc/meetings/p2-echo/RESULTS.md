# P2 echo: echo canceller on a real recording

Date: 2026-11-28. Machine: Apple M2 Max, macOS 26.6.2. Offline test, not live capture.

## What was tested

- Input: the "Echo without headphones" run from `p2-capture` (monitor speakers, iPhone microphone through Continuity, nobody speaking near the microphone). The microphone holds only the meeting echo and room noise.
- Both files are aligned by their first host times, as in `p2-capture/analyze.py`. The canceller gets the meeting channel (process tap) as its reference, 16 kHz mono, 10 ms frames, in order: reference frame first, then microphone frame.
- `aec/` is one Rust program with both candidates: WebRTC AEC3 through the `webrtc-audio-processing` crate 2.1 (feature `bundled`, high-pass filter on, no noise suppression, no gain control), and SpeexDSP 1.2.1 from Homebrew through a small FFI block.
- `run.py` prepares the files, runs every configuration, and measures. All audio and outputs stay in the session scratch folder, never in the repository.

```sh
brew install meson ninja speexdsp
CARGO_TARGET_DIR=<scratch>/p2-echo-target cargo build --release --manifest-path aec/Cargo.toml
uv run run.py <capture dir> <scratch>/p2-echo <scratch>/p2-echo-target/release/aec
```

Metrics:
- ERLE: microphone energy over output energy in the 5 seconds with meeting speech (windows moved by the 125 ms echo delay). The room noise floor is 0.0037 rms against 0.056 rms of echo, so a canceller that leaves the noise alone tops out near 23 dB. Values far above that mean the output is gated to near silence.
- Correlation: `analyze.py`'s metric (best normalized cross-correlation with the meeting channel within 0 to 400 ms), per speech second. Before: 0.79, 0.64, 0.47, 0.57, 0.53.
- Double talk (synthetic): a `say -v Paulina` sentence (3.8 s, resampled to 16 kHz with `afconvert`) added into the microphone signal. Three cases: over meeting speech at about the echo level (0.05 rms), over meeting speech 10 dB louder, and a control in seconds with no meeting speech. "Kept" is the least-squares level of the voice in the output (1.0 = full level), at the best lag within 50 ms. "Cut" is the share of 20 ms voice frames where the output is 10 dB or more below the voice. This voice is synthetic and added digitally; it is not a person in the room.
- CPU: the program's processing time on the recording tiled to 318 s, three runs, single thread. The machine was under other load (load average 6 to 49), so treat these as upper bounds.

## WebRTC AEC3

| Configuration | ERLE (all / after 2 s) | Correlation after | RMS in speech | Double talk: kept, cut (echo level / +10 dB / control) | CPU per audio second |
| --- | --- | --- | --- | --- | --- |
| delay estimated by AEC3 | 20.5 / 24.7 dB | 0.27, 0.29, 0.03, 0.09, 0.03 | 0.0558 to 0.0053 | 0.37, 50% / 0.46, 39% / 0.81, 0% | 18 to 22 ms |
| reference pre-shifted 120 ms | 18.8 / 19.8 dB | 0.20, 0.33, 0.29, 0.12, 0.08 | 0.0558 to 0.0064 | 0.41, 44% / 0.46, 35% / 0.81, 0% | not timed separately |
| delay set to 125 ms | 23.7 / 24.5 dB | 0.19, 0.30, 0.03, 0.25, 0.07 | 0.0558 to 0.0036 | 0.40, 46% / 0.47, 37% / 0.81, 0% | 27 to 38 ms |

- It removes the echo: ERLE above 20 dB and correlation at or below 0.30 in every speech second, with either the AEC3 delay estimate or a fixed 125 ms. The first speech second (second 0) is the weakest because the canceller is still adapting. Pre-shifting the reference does not help; leave the delay to AEC3 or give it the measured delay.
- It cuts the near-end voice during double talk: while the meeting speaks, the added voice keeps about 40% of its level and about 40 to 50% of its 20 ms frames drop by 10 dB or more. Without meeting speech the voice keeps 81% and no frames are cut. This is AEC3's suppressor at work (it also gates the room noise, which is why some seconds reach 35 to 58 dB).
- The output is about 7.5 ms later than the input.

## SpeexDSP

| Configuration | ERLE (all / after 2 s) | Correlation after | RMS in speech | Double talk: kept, cut (echo level / +10 dB / control) | CPU per audio second |
| --- | --- | --- | --- | --- | --- |
| 300 ms filter, no shift | 2.9 / 5.6 dB | 0.36, 0.52, 0.53, 0.32, 0.31 | 0.0558 to 0.0401 | 0.87, 0% / 0.84, 0% / 0.87, 0% | about 12 ms (one run) |
| shift 120 ms, 150 ms filter | 7.5 / 8.6 dB | 0.38, 0.40, 0.49, 0.22, 0.31 | 0.0558 to 0.0235 | 0.84, 0% / 0.86, 0% / 0.87, 0% | 7 to 9 ms |
| same, no preprocessor | 7.6 / 8.6 dB | 0.38, 0.40, 0.49, 0.22, 0.31 | 0.0558 to 0.0233 | 0.84, 0% / 0.86, 0% / 0.85, 0% | about 7 ms (one run) |
| same, preprocessor denoise and residual echo suppression | 10.5 / 13.6 dB | 0.39, 0.38, 0.43, 0.11, 0.28 | 0.0558 to 0.0166 | 0.60, 3% / 0.71, 0% / 0.74, 1% | 8 to 9 ms |

- It does not remove enough echo: at best 10.5 dB, and correlation stays at 0.38 to 0.49 in three of five seconds. The words would still be transcribed twice.
- It keeps the near-end voice well, because it removes little.
- The Speex preprocessor suppresses residual echo only while its denoise is on; with denoise off it changes nothing (rows 2 and 3).
- A likely reason for the weak linear filter: the iPhone microphone runs on its own clock (Continuity), so the echo path drifts. Not proven.

Three configurations per candidate were tried (Speex had a fourth, the denoise fix). Speex was not tuned further.

## Recommendation for the app (Rust side)

Use WebRTC AEC3 through `webrtc-audio-processing` with the `bundled` feature. Feed the tap as the render stream and the microphone as the capture stream, both at 16 kHz in 10 ms frames, aligned by host time. Let AEC3 estimate the delay, or pass the measured delay; do not pre-shift. It meets the target on this recording (ERLE above 20 dB, correlation at or below 0.30) at 2 to 4% of one core.

Do not rely on it alone for the user's words while the meeting speaks. AEC3 cuts about half of a near-end voice at echo level during double talk. Two follow-ups before the design is final:
1. Tune the suppressor for transcription, not calls, through the crate's `experimental-aec3-config` feature (less aggressive suppression in double talk), and measure again with the same script.
2. Keep the text-level fallback from `p2-capture`: drop microphone text that repeats meeting text from the same seconds.

Packaging notes for the app:
- The bundled build needs `meson` and `ninja` at build time.
- On this machine meson found Homebrew's abseil and linked it dynamically (`otool -L` shows `/opt/homebrew/opt/abseil/lib/libabsl_*.dylib`). A shipped app must link abseil statically (the meson subproject), or it will not start on other Macs.
- The macOS 12.0 deployment target was not checked for this library.

SpeexDSP loses: it is smaller and keeps the near-end voice, but its echo removal (at most 10.5 dB) is far from the target.

## Not verified

- Live, streaming use inside the app (this test reads files).
- A real person speaking near the microphone; double talk here is synthetic and added digitally.
- Other rooms, microphones, speaker volumes, and the built-in MacBook microphone (lid open).
- The Intel Mac and macOS 12.
- Long meetings: delay or clock drift over minutes.
- Transcription quality on the cleaned output (the goal behind these metrics).
