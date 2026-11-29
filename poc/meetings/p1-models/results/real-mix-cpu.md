# P1 results: real-mix-cpu

- Audio: `mix.wav`, 633.0 s, 36 chunks at pauses (max 28 s; whisper.cpp takes the whole file unless the name ends in -chunks)
- Reference: `mix.txt`, 1603 words after normalization (mix)
- Machine: Apple M2 Max, 64 GiB, macOS 26.6.2, arm64
- Runtimes: whisper-cli: whisper.cpp version: 1.9.2; llama-server: version: 0.9.0 (build 12110, commit cd959bae9); sherpa-onnx: 2.0.3

WER: lowercase, no punctuation, no tags such as `[BLANK_AUDIO]` or `{vocalsound}`, apostrophes dropped (it's = its), digits written as words in the reference language (num2words). WER-nf: the same without hesitations (ah, eh, ehm, em, er, erm, hm, hmm, huh, mhm, mm, mmm, uh, um, umm) on both sides. RTF: transcription time / audio length, model load excluded (shown apart). Memory: `/usr/bin/time -l` of the runtime process. Load avg: 1-minute load before and after the run (other work can share the machine).

| Candidate | Runtime | Device | WER | WER-nf | RTF | Load | Peak RSS | Peak footprint | Size on disk | Load avg | Date | Status |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |
| whisper-large-v3 | whisper.cpp | CPU | 81.3% | 80.8% | 0.845 | 0.9 s | 4.68 GB | 4.63 GB | 3.10 GB | 11.8 / 19.0 | 2026-11-28T20:36 | ok (language en) |
| whisper-large-v3-turbo | whisper.cpp | CPU | 77.5% | 76.8% | 1.069 | 0.5 s | 2.48 GB | 2.43 GB | 1.62 GB | 19.0 / 22.0 | 2026-11-28T20:47 | ok (language en) |
| parakeet-tdt-0.6b-v3 | sherpa-onnx | CPU | 16.2% | 14.3% | 0.037 | 1.0 s | 1.83 GB | 1.81 GB | 0.67 GB | 22.0 / 21.8 | 2026-11-28T20:47 | ok |
| whisper-large-v3-chunks | whisper.cpp | CPU | 13.9% | 11.4% | 2.081 | 0.8 s | 4.24 GB | 4.19 GB | 3.10 GB | 9.3 / 14.7 | 2026-11-28T21:25 | ok (languages en:17,es:19) |
| whisper-large-v3-turbo-chunks | whisper.cpp | CPU | 13.7% | 11.1% | 1.014 | 0.5 s | 2.04 GB | 1.98 GB | 1.62 GB | 14.7 / 22.7 | 2026-11-28T21:36 | ok (languages en:17,es:19) |
| gemma-4-e2b | llama.cpp | CPU | 14.3% | 12.7% | 0.208 | 4.3 s | 9.09 GB | 4.06 GB | 5.52 GB | 21.8 / 11.8 | 2026-11-28T20:50 | ok |
| gemma-4-e4b | llama.cpp | CPU | 12.5% | 10.9% | 0.506 | 23.7 s | 16.19 GB | 8.11 GB | 8.59 GB | 11.8 / 19.6 | 2026-11-28T20:56 | ok |
| lfm2.5-audio-1.5b | llama.cpp | CPU | 60.4% | 59.7% | 0.080 | 1.5 s | 3.42 GB | 2.14 GB | 1.54 GB | 19.6 / 14.3 | 2026-11-28T20:56 | ok |

Intel Mac: whisper.cpp: yes, CPU (AVX2); not verified on macOS 12; sherpa-onnx: yes, x86_64 wheel for macOS 10.15+; not verified; llama.cpp: yes, CPU; needs a llama.cpp build with Gemma 4 / LFM2 audio for macOS 12; not verified.
Skipped: embeddinggemma-2 + reader: No reader layer from an allowed publisher. The runnable ones (tc3oliver/Embed2ASR-v1, mlboydaisuke/EmbeddingGemma-2-Transcribe-*) are personal accounts. English only.
