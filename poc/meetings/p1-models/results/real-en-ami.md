# P1 results: real-en-ami

- Audio: `en-ami.wav`, 1049.4 s, 58 chunks at pauses (max 28 s; whisper.cpp takes the whole file unless the name ends in -chunks)
- Reference: `en-ami.txt`, 2645 words after normalization (en)
- Machine: Apple M2 Max, 64 GiB, macOS 26.6.2, arm64
- Runtimes: whisper-cli: whisper.cpp version: 1.9.2; llama-server: version: 0.9.0 (build 12110, commit cd959bae9); sherpa-onnx: 2.0.3

WER: lowercase, no punctuation, no tags such as `[BLANK_AUDIO]` or `{vocalsound}`, apostrophes dropped (it's = its), digits written as words in the reference language (num2words). WER-nf: the same without hesitations (ah, eh, ehm, em, er, erm, hm, hmm, huh, mhm, mm, mmm, uh, um, umm) on both sides. RTF: transcription time / audio length, model load excluded (shown apart). Memory: `/usr/bin/time -l` of the runtime process. Load avg: 1-minute load before and after the run (other work can share the machine).

| Candidate | Runtime | Device | WER | WER-nf | RTF | Load | Peak RSS | Peak footprint | Size on disk | Load avg | Date | Status |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |
| whisper-large-v3 | whisper.cpp | default | 24.0% | 20.1% | 0.161 | 5.9 s | 4.43 GB | 4.38 GB | 3.10 GB | 37.1 / 6.4 | 2026-11-28T19:55 | ok (language en) |
| whisper-large-v3-turbo | whisper.cpp | default | 79.0% | 78.0% | 0.070 | 1.8 s | 2.22 GB | 2.17 GB | 1.62 GB | 6.4 / 6.7 | 2026-11-28T19:56 | ok (language en) |
| parakeet-tdt-0.6b-v3 | sherpa-onnx | default | 34.3% | 32.0% | 0.025 | 0.9 s | 1.77 GB | 1.75 GB | 0.67 GB | 17.3 / 17.6 | 2026-11-28T21:37 | ok |
| parakeet-tdt-0.6b-v3-whole | sherpa-onnx | default | - | - | - | - | - | - | 0.67 GB | 12.0 / 10.7 | 2026-11-28T20:59 | failed: RuntimeError: Non-zero status code returned while running Add node. Name:'/layers.0/self_attn/Add_2' Status Message: /Users/runner/work/onnxruntime-libs/onnxruntime-libs/onnxruntime/core/providers/cpu/math/element_wise_ops.h:563 void onnxruntime::BroadcastIterator::Init(ptrdiff_t, ptrdiff_t) |
| whisper-large-v3-chunks | whisper.cpp | default | 25.9% | 22.3% | 0.131 | 1.0 s | 4.24 GB | 4.19 GB | 3.10 GB | 10.7 / 9.7 | 2026-11-28T21:01 | ok (languages cy:1,en:57) |
| whisper-large-v3-turbo-chunks | whisper.cpp | default | 24.4% | 20.8% | 0.064 | 0.5 s | 2.03 GB | 1.98 GB | 1.62 GB | 17.6 / 21.1 | 2026-11-28T21:38 | ok (languages en:58) |
| gemma-4-e2b | llama.cpp | default | 25.4% | 22.9% | 0.061 | 3.3 s | 6.90 GB | 1.90 GB | 5.52 GB | 21.1 / 12.3 | 2026-11-28T21:39 | ok |
| gemma-4-e4b | llama.cpp | default | 22.8% | 20.3% | 0.129 | 5.8 s | 12.08 GB | 4.21 GB | 8.59 GB | 12.3 / 12.9 | 2026-11-28T21:42 | ok |
| lfm2.5-audio-1.5b | llama.cpp | default | 26.5% | 23.5% | 0.047 | 1.0 s | 2.19 GB | 0.91 GB | 1.54 GB | 8.2 / 27.4 | 2026-11-28T20:07 | ok |

Intel Mac: whisper.cpp: yes, CPU (AVX2); not verified on macOS 12; sherpa-onnx: yes, x86_64 wheel for macOS 10.15+; not verified; llama.cpp: yes, CPU; needs a llama.cpp build with Gemma 4 / LFM2 audio for macOS 12; not verified.
Skipped: embeddinggemma-2 + reader: No reader layer from an allowed publisher. The runnable ones (tc3oliver/Embed2ASR-v1, mlboydaisuke/EmbeddingGemma-2-Transcribe-*) are personal accounts. English only.
