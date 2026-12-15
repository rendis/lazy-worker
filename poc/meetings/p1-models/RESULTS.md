# P1 results: which transcription model

Real speech with human reference transcripts, on an Apple M2 Max (12 CPU cores, 38 GPU cores, 64 GiB, macOS 26.6.2). The full tables are in [results/real-en-ami.md](results/real-en-ami.md), [results/real-es-voxpopuli.md](results/real-es-voxpopuli.md), [results/real-mix.md](results/real-mix.md) and [results/real-mix-cpu.md](results/real-mix-cpu.md). The sources, licenses and hashes are in [data.lock](data.lock).

| File | Content | Length | Reference words |
| --- | --- | ---: | ---: |
| `en-ami` | AMI ES2004a, a 4-person design meeting, headset mix (CC BY 4.0) | 17.5 min | 2614 |
| `es-voxpopuli` | first 67 gold segments of the VoxPopuli `es` test split, 44 speakers, 0.5 s apart (CC0) | 15.6 min | 2521 |
| `mix` | 3 AMI pieces and 3 VoxPopuli pieces of about 100 s, alternated | 10.5 min | 1597 |

## Summary tables

WER after normalization (see below). WER-nf: without hesitations; it matters for AMI only. RTF: transcription time / audio length, on the default device (Metal GPU for whisper.cpp and llama.cpp; sherpa-onnx is always CPU). "-chunks": the audio cut at the quietest 300 ms between 10 and 28 s, as the harness does for Parakeet and Gemma.

| Candidate | en-ami WER / WER-nf | es WER | mix WER / WER-nf | RTF en / es / mix | RTF mix, CPU only | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Whisper large-v3, whole file | 24.0% / 20.1% | 88.0% | 81.3% / 80.7% | 0.161\* / 0.124\* / 0.087 | 0.845 | 4.4 GB |
| Whisper large-v3-turbo, whole file | 79.0% / 78.0% | 41.4% | 83.8% / 83.3% | 0.070 / 0.033 / 0.039 | 1.069 | 2.2 GB |
| Whisper large-v3, chunks | 25.9% / 22.3% | **7.1%** | 13.8% / 11.3% | 0.131 / 0.150 / 0.137 | 2.081 | 4.2 GB |
| **Whisper large-v3-turbo, chunks** | 24.4% / 20.8% | 8.4% | 13.7% / 11.1% | 0.064 / 0.102 / 0.085 | 1.014 | 2.0 GB |
| **Parakeet TDT 0.6B v3**, chunks | 34.3% / 32.0% | 7.7% | 16.2% / 14.3% | **0.025** / 0.074 / 0.039 | **0.037** | 1.8 GB |
| Parakeet TDT 0.6B v3, whole file | failed | failed | failed | - | - | - |
| Gemma 4 E2B, chunks | 25.4% / 22.9% | 10.4% | 14.6% / 13.1% | 0.061 / 0.101\* / 0.084 | 0.208 | 6.9 GB |
| **Gemma 4 E4B**, chunks | **22.8% / 20.3%** | 9.4% | **12.5% / 10.9%** | 0.129 / 0.187 / 0.162 | 0.506 | 12.1 GB |
| LFM2.5-Audio 1.5B, chunks | 26.5% / 23.5% | 127.1% | 59.0% / 58.3% | 0.047 / 0.070 / 0.048 | 0.080 | 2.2 GB |

\* The 1-minute load was above 25 at the start or end of that run, from other work on the machine. I ran the key AMI speed numbers again at a load of 12 to 21: Parakeet 0.337 became 0.025, Gemma E2B 0.078 became 0.061, Gemma E4B 0.144 became 0.129, Whisper turbo chunks 0.100 became 0.064. The WER did not change (decoding is greedy, temperature 0). The tables show the second run where there is one. The other speeds may still be up to about 1.5 times too slow.

Gemma 4 E4B again (2026-12-15, same harness, files and machine; llama.cpp 0.9.0), for the two things the first run left out. The first run is reproduced: 9.4% on es with the "in its original language" prompt.

| Gemma 4 E4B | es WER | en-ami WER / WER-nf | Peak RSS |
| --- | ---: | ---: | ---: |
| Q8_0, the model card's prompt that names the language ("in Spanish into Spanish text") | 9.4% | 22.9% / 20.3% | 11.7 to 12.3 GB |
| Q4_0 (the compact model of the app) with the Q8_0 projector, same prompt | 9.2% | 23.6% / 21.1% | 8.2 to 8.8 GB |

Naming the language changes nothing. The compact model loses under 1 point on the meeting and none on Spanish, with about 3.5 GB less. The speed of these runs (RTF 0.12 to 0.20) was taken with other work on the machine.

## What the numbers show

1. **Whisper on the whole file is not usable for meetings.** whisper.cpp decodes long audio with its previous text as context. On AMI turbo repeats "So it's 50 million euros" for minutes. On VoxPopuli large-v3 repeats "Gracias, señora presidenta" and drops segments. It also detects the language once, so the mix file comes out as English (81 to 84% WER). With pause chunks both Whisper models are among the best, and each chunk detects its own language (mix: 17 chunks detected as English, 19 as Spanish; not checked chunk by chunk).
2. **Parakeet must get chunks.** On the whole file the sherpa-onnx int8 export fails on every test file (10.5 to 17.5 min) in the first attention layer: `Attempting to broadcast an axis by a dimension other than 1. 2913 by 7913`. Its peak footprint reached 7.8 to 19 GB before the failure. The 41 s smoke clip worked. Likely cause (not tested): the export has a fixed positional table of about 5000 encoder frames (about 6.6 min). With the pause chunks of the harness it works, and it is the fastest model by far.
3. **Parakeet drops meeting speech.** On AMI it has 28% deletions against 13% for Whisper and Gemma (substitutions 3.3%, about the best). It leaves out short replies ("yeah", "okay": 65 of 166 kept, Gemma E4B kept 106), overlapping and quiet speech, and some chunks come back empty. On clean single-speaker speech (VoxPopuli) it is the best after Whisper large-v3.
4. **LFM2.5-Audio translates Spanish to English** with the model card's `Perform ASR.` prompt. It transcribed the synthetic Spanish smoke clip, but it translated most real VoxPopuli speech into English. Usable for English only.
5. **Gemma 4 E4B is the most accurate on meetings and on the mix.** It is about 2 times slower than Whisper turbo chunks and needs 8.6 GB of model on disk (12 GB RSS, of which about 4 GB is its own memory; the rest is the mapped model file). E2B is close to Whisper turbo in accuracy, and it is 4 times faster than E4B on the CPU.
6. **whisper.cpp on the CPU is slow.** With `-ng` and 8 threads, turbo with chunks reaches only RTF 1.0, and large-v3 reaches 2.1, on an M2 Max. The chunks make the CPU case worse, because Whisper pads every chunk to 30 s. Parakeet (0.037) and Gemma E2B (0.21) stay well under real time on the CPU.

## Ranking per role

Live transcription (keep up with speech, little memory, stable over hours, both languages):

1. Whisper large-v3-turbo with pause chunks: accuracy within 2 points of the best in all three files, a correct language per chunk, 2 GB, RTF 0.06 to 0.10 on the GPU.
2. Parakeet TDT 0.6B v3 with pause chunks: the fastest and the smallest, best on the CPU. It loses about 10 points on real meeting speech, mostly short replies and overlaps.
3. Gemma 4 E2B: close to Whisper turbo in accuracy, but 5.5 GB on disk and a generative model (it can invent text; it did not here: 2.7% insertions).
4. Gemma 4 E4B: the most accurate, but too heavy to run beside a video call on most Macs.
5. Not for this role: LFM2.5-Audio (translates Spanish), Whisper on whole files (loops, one language).

Final pass after the meeting (best text, time does not matter): Gemma 4 E4B, then Whisper large-v3 with chunks (best on Spanish, 7.1%).

## Recommendation per machine tier

| Tier | Live model | Evidence | Confidence |
| --- | --- | --- | --- |
| Apple silicon, high (M-Pro/Max, 32 GB or more) | Whisper large-v3-turbo, pause chunks, on Metal. Optional final pass with Gemma 4 E4B. | Measured on M2 Max: RTF 0.06 to 0.10, E4B 0.13 to 0.19. | measured |
| Apple silicon, base (M1/M2/M3, 8 to 16 GB) | Whisper large-v3-turbo, pause chunks, on Metal. Parakeet as the fallback on 8 GB or when the GPU is busy. | Inferred: a base chip has about 1/4 of the GPU cores, so RTF about 0.25 to 0.4 for turbo, still real time. 2 GB of memory fits. E4B (8.6 GB) does not fit beside other apps on 8 GB. | inferred, not measured |
| Intel Mac, CPU only | Parakeet TDT 0.6B v3, pause chunks. | On the M2 Max CPU: Parakeet 0.037, Gemma E2B 0.21, Whisper turbo 1.0. An Intel Mac CPU is likely 2 to 4 times slower (inference): Parakeet about 0.1 to 0.15, Whisper not real time. | inferred from forced CPU |

All three tiers need the same pause cutter (or a real VAD) in front of the model. The tool must never hand an hour of audio to one call.

## Normalization

Both the reference and the hypothesis go through `normalize` in `p1.py`:

- lowercase (NFC), no punctuation, no tags (`[BLANK_AUDIO]`, `(laughs)`, `{vocalsound}`, `<...>`),
- apostrophes dropped (`it's` = `its`), hyphens split (`mm-hmm` = `mm hmm`),
- digits as words with num2words in the language of the reference, as in the VoxPopuli `normalized_text` and in AMI, which writes numbers as words: thousands separators go, `%` becomes `percent` / `por ciento`, decimals become `point` / `coma`, English ordinals (`3rd`) become words. In the mix file a number takes the language of the 4 words on each side.
- WER-nf also drops hesitations: uh, um, umm, hmm, hm, mm, mmm, mhm, huh, er, erm, ah, eh, ehm, em. Spanish `este`, `pues` and `bueno` stay, because they are also real words.
- AMI reference: the `<w>` words of the manual annotations 1.6.2 (no punctuation, no `vocalsound`, `disfmarker` or `gap`), spelled acronyms joined (`L_C_D_` = `LCD`), speaker turns (AMI segments) in time order of their start. Words of overlapping turns keep their turn, so overlap adds some order errors for every model.
- Still counted as errors: `gonna` against `going to`, and British against American spelling (AMI writes `programme`, `colour`).

## Not verified

- Intel Mac and base Apple silicon: no run on that hardware; the tiers above are inferred from forced CPU and from GPU size.
- Live latency: these are batch runs over the chunks. A live pipeline waits up to 28 s for a chunk to end; a shorter cut or a real VAD (whisper.cpp `--vad` with Silero, sherpa-onnx VAD) was not tested.
- Own meetings: no recording with our microphones, echo or Spanish-English switching inside one sentence. The mix only switches between speakers, every 100 s.
- Per-language WER inside the mix file, and speaker turns (`en-ami.turns.json` is kept for a later diarization test).
- Quantized Whisper (q5/q8) and Parakeet on CoreML or with the CoreML provider of ONNX Runtime: only F16 Whisper and int8 Parakeet on the CPU were run.
- The exact Parakeet length limit: the failure is seen at 10.5 min and above, the 6.6 min limit is a hypothesis.
- Load: other GPU work ran at the same time (load up to 66). The key numbers were run again at load 12 to 21, not on an idle machine.
