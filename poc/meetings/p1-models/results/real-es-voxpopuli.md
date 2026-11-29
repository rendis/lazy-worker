# P1 results: real-es-voxpopuli

- Audio: `es-voxpopuli.wav`, 935.4 s, 51 chunks at pauses (max 28 s; whisper.cpp takes the whole file unless the name ends in -chunks)
- Reference: `es-voxpopuli.txt`, 2521 words after normalization (es)
- Machine: Apple M2 Max, 64 GiB, macOS 26.6.2, arm64
- Runtimes: whisper-cli: whisper.cpp version: 1.9.2; llama-server: version: 0.9.0 (build 12110, commit cd959bae9); sherpa-onnx: 2.0.3

WER: lowercase, no punctuation, no tags such as `[BLANK_AUDIO]` or `{vocalsound}`, apostrophes dropped (it's = its), digits written as words in the reference language (num2words). WER-nf: the same without hesitations (ah, eh, ehm, em, er, erm, hm, hmm, huh, mhm, mm, mmm, uh, um, umm) on both sides. RTF: transcription time / audio length, model load excluded (shown apart). Memory: `/usr/bin/time -l` of the runtime process. Load avg: 1-minute load before and after the run (other work can share the machine).

| Candidate | Runtime | Device | WER | WER-nf | RTF | Load | Peak RSS | Peak footprint | Size on disk | Load avg | Date | Status |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |
| whisper-large-v3 | whisper.cpp | default | 88.0% | 88.0% | 0.124 | 2.1 s | 4.41 GB | 4.36 GB | 3.10 GB | 27.4 / 15.7 | 2026-11-28T20:09 | ok (language es) |
| whisper-large-v3-turbo | whisper.cpp | default | 41.4% | 41.4% | 0.033 | 0.6 s | 2.20 GB | 2.15 GB | 1.62 GB | 15.7 / 10.0 | 2026-11-28T20:10 | ok (language es) |
| parakeet-tdt-0.6b-v3 | sherpa-onnx | default | 7.7% | 7.7% | 0.074 | 1.0 s | 1.85 GB | 1.82 GB | 0.67 GB | 10.0 / 37.0 | 2026-11-28T20:11 | ok |
| parakeet-tdt-0.6b-v3-whole | sherpa-onnx | default | - | - | - | - | - | - | 0.67 GB | 9.7 / 9.7 | 2026-11-28T21:01 | failed: RuntimeError: Non-zero status code returned while running Add node. Name:'/layers.0/self_attn/Add_2' Status Message: /Users/runner/work/onnxruntime-libs/onnxruntime-libs/onnxruntime/core/providers/cpu/math/element_wise_ops.h:563 void onnxruntime::BroadcastIterator::Init(ptrdiff_t, ptrdiff_t) |
| whisper-large-v3-chunks | whisper.cpp | default | 7.1% | 7.1% | 0.150 | 0.9 s | 4.27 GB | 4.21 GB | 3.10 GB | 9.7 / 9.3 | 2026-11-28T21:03 | ok (languages es:51) |
| whisper-large-v3-turbo-chunks | whisper.cpp | default | 8.4% | 8.4% | 0.102 | 0.5 s | 2.06 GB | 2.00 GB | 1.62 GB | 11.7 / 23.7 | 2026-11-28T20:26 | ok (languages es:51) |
| gemma-4-e2b | llama.cpp | default | 10.4% | 10.4% | 0.101 | 4.5 s | 6.70 GB | 1.71 GB | 5.52 GB | 37.0 / 26.4 | 2026-11-28T20:13 | ok |
| gemma-4-e4b | llama.cpp | default | 9.4% | 9.4% | 0.187 | 6.3 s | 11.61 GB | 3.60 GB | 8.59 GB | 26.4 / 6.4 | 2026-11-28T20:16 | ok |
| lfm2.5-audio-1.5b | llama.cpp | default | 127.1% | 127.1% | 0.070 | 1.0 s | 2.05 GB | 0.76 GB | 1.54 GB | 6.4 / 4.8 | 2026-11-28T20:17 | ok (4 chunk(s) hit max_tokens) |

Intel Mac: whisper.cpp: yes, CPU (AVX2); not verified on macOS 12; sherpa-onnx: yes, x86_64 wheel for macOS 10.15+; not verified; llama.cpp: yes, CPU; needs a llama.cpp build with Gemma 4 / LFM2 audio for macOS 12; not verified.
Skipped: embeddinggemma-2 + reader: No reader layer from an allowed publisher. The runnable ones (tc3oliver/Embed2ASR-v1, mlboydaisuke/EmbeddingGemma-2-Transcribe-*) are personal accounts. English only.
