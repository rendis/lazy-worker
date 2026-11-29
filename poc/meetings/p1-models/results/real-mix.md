# P1 results: real-mix

- Audio: `mix.wav`, 633.0 s, 36 chunks at pauses (max 28 s; whisper.cpp takes the whole file unless the name ends in -chunks)
- Reference: `mix.txt`, 1603 words after normalization (mix)
- Machine: Apple M2 Max, 64 GiB, macOS 26.6.2, arm64
- Runtimes: whisper-cli: whisper.cpp version: 1.9.2; llama-server: version: 0.9.0 (build 12110, commit cd959bae9); sherpa-onnx: 2.0.3

WER: lowercase, no punctuation, no tags such as `[BLANK_AUDIO]` or `{vocalsound}`, apostrophes dropped (it's = its), digits written as words in the reference language (num2words). WER-nf: the same without hesitations (ah, eh, ehm, em, er, erm, hm, hmm, huh, mhm, mm, mmm, uh, um, umm) on both sides. RTF: transcription time / audio length, model load excluded (shown apart). Memory: `/usr/bin/time -l` of the runtime process. Load avg: 1-minute load before and after the run (other work can share the machine).

| Candidate | Runtime | Device | WER | WER-nf | RTF | Load | Peak RSS | Peak footprint | Size on disk | Load avg | Date | Status |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |
| whisper-large-v3 | whisper.cpp | default | 81.3% | 80.7% | 0.087 | 1.1 s | 4.35 GB | 4.30 GB | 3.10 GB | 4.8 / 4.8 | 2026-11-28T20:18 | ok (language en) |
| whisper-large-v3-turbo | whisper.cpp | default | 83.8% | 83.3% | 0.039 | 0.6 s | 2.15 GB | 2.09 GB | 1.62 GB | 4.8 / 4.6 | 2026-11-28T20:18 | ok (language en) |
| parakeet-tdt-0.6b-v3 | sherpa-onnx | default | 16.2% | 14.3% | 0.039 | 1.2 s | 1.79 GB | 1.76 GB | 0.67 GB | 4.6 / 7.3 | 2026-11-28T20:19 | ok |
| parakeet-tdt-0.6b-v3-whole | sherpa-onnx | default | - | - | - | - | - | - | 0.67 GB | 13.5 / 19.8 | 2026-11-28T20:57 | failed: RuntimeError: Non-zero status code returned while running Add node. Name:'/layers.0/self_attn/Add_2' Status Message: /Users/runner/work/onnxruntime-libs/onnxruntime-libs/onnxruntime/core/providers/cpu/math/element_wise_ops.h:563 void onnxruntime::BroadcastIterator::Init(ptrdiff_t, ptrdiff_t) |
| whisper-large-v3-chunks | whisper.cpp | default | 13.8% | 11.3% | 0.137 | 1.1 s | 4.25 GB | 4.20 GB | 3.10 GB | 19.8 / 12.0 | 2026-11-28T20:58 | ok (languages en:17,es:19) |
| whisper-large-v3-turbo-chunks | whisper.cpp | default | 13.7% | 11.1% | 0.085 | 0.5 s | 2.04 GB | 1.99 GB | 1.62 GB | 22.9 / 11.8 | 2026-11-28T20:27 | ok (languages en:17,es:19) |
| gemma-4-e2b | llama.cpp | default | 14.6% | 13.1% | 0.084 | 3.1 s | 6.48 GB | 1.49 GB | 5.52 GB | 7.3 / 6.5 | 2026-11-28T20:20 | ok |
| gemma-4-e4b | llama.cpp | default | 12.5% | 10.9% | 0.162 | 4.3 s | 10.92 GB | 2.91 GB | 8.59 GB | 6.5 / 2.9 | 2026-11-28T20:22 | ok |
| lfm2.5-audio-1.5b | llama.cpp | default | 59.0% | 58.3% | 0.048 | 1.2 s | 2.09 GB | 0.80 GB | 1.54 GB | 2.9 / 6.2 | 2026-11-28T20:22 | ok |

Intel Mac: whisper.cpp: yes, CPU (AVX2); not verified on macOS 12; sherpa-onnx: yes, x86_64 wheel for macOS 10.15+; not verified; llama.cpp: yes, CPU; needs a llama.cpp build with Gemma 4 / LFM2 audio for macOS 12; not verified.
Skipped: embeddinggemma-2 + reader: No reader layer from an allowed publisher. The runnable ones (tc3oliver/Embed2ASR-v1, mlboydaisuke/EmbeddingGemma-2-Transcribe-*) are personal accounts. English only.
