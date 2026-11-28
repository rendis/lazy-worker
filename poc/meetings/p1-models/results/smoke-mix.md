# P1 results: smoke-mix

- Audio: `smoke-mix.wav`, 46.5 s, 2 chunks at pauses (max 28 s; whisper.cpp takes the whole file)
- Machine: Apple M2 Max, 64 GiB, macOS 26.6.2, arm64
- Date: 2026-11-28T18:10
- Runtimes: whisper-cli: whisper.cpp version: 1.9.2; llama-server: version: 0.9.0 (build 12110, commit cd959bae9); sherpa-onnx: 2.0.3

WER: words, lowercase, no punctuation. RTF: transcription time / audio length, model load excluded (shown apart). Memory: `/usr/bin/time -l` of the runtime process.

| Candidate | Runtime | WER | RTF | Load | Peak RSS | Peak footprint | Size on disk | Intel Mac | Status |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| whisper-large-v3 | whisper.cpp | 51.6% | 0.177 | 2.2 s | 4.24 GB | 4.19 GB | 3.10 GB | yes, CPU (AVX2); not verified on macOS 12 | ok |
| whisper-large-v3-turbo | whisper.cpp | 50.8% | 0.086 | 1.5 s | 2.04 GB | 1.98 GB | 1.62 GB | yes, CPU (AVX2); not verified on macOS 12 | ok |
| parakeet-tdt-0.6b-v3 | sherpa-onnx | 0.0% | 0.212 | 2.6 s | 1.51 GB | 1.49 GB | 0.67 GB | yes, x86_64 wheel for macOS 10.15+; not verified | ok |
| gemma-4-e2b | llama.cpp | 0.0% | 0.098 | 2.9 s | 5.91 GB | 0.89 GB | 5.52 GB | yes, CPU; needs a llama.cpp build with Gemma 4 / LFM2 audio for macOS 12; not verified | ok |
| gemma-4-e4b | llama.cpp | 0.0% | 0.204 | 5.2 s | 9.12 GB | 1.07 GB | 8.59 GB | yes, CPU; needs a llama.cpp build with Gemma 4 / LFM2 audio for macOS 12; not verified | ok |
| lfm2.5-audio-1.5b | llama.cpp | 1.6% | 0.081 | 2.1 s | 1.93 GB | 0.65 GB | 1.54 GB | yes, CPU; needs a llama.cpp build with Gemma 4 / LFM2 audio for macOS 12; not verified | ok |
| embeddinggemma-2 + reader | - | - | - | - | - | - | - | - | skipped: No reader layer from an allowed publisher. The runnable ones (tc3oliver/Embed2ASR-v1, mlboydaisuke/EmbeddingGemma-2-Transcribe-*) are personal accounts. English only. |
