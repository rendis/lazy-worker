# P1: transcription models

This harness answers P1 in the [Meetings proposal](../../../docs/design/meetings/proposal.md#proofs-of-concept). It runs every transcription candidate on one audio file and compares them with a human reference transcript.

For each candidate it writes one row to `results/<name>.md`:

- word error rate (WER): lowercase, no punctuation, no tags such as `[BLANK_AUDIO]` or `{vocalsound}`, apostrophes dropped, digits as words in the reference language; also WER-nf, the same without hesitations (uh, um, eh, ...),
- real-time factor (RTF): transcription time divided by audio length; model load is shown in its own column,
- peak resident size and peak memory footprint, from `/usr/bin/time -l` of the runtime process,
- size of the model files on disk,
- whether the runtime can run on an Intel Mac.

The transcripts and server logs go to `results/<name>/`, which git ignores.

## Privacy

- No audio goes to any service. The llama.cpp server listens on a UNIX socket only and runs with `--offline`.
- The only network use is `fetch`, which downloads the pinned models.
- Git ignores audio, transcripts and model files (see `.gitignore`).
- A real test meeting is recorded outside the app, with the consent of everyone in it, and deleted after the test.

## Candidates

| Candidate | Runtime | Files (from `models.lock`) | Intel Mac |
| --- | --- | --- | --- |
| Whisper large-v3 | `whisper-cli` | `ggerganov/whisper.cpp` `ggml-large-v3.bin` (F16) | yes, CPU |
| Whisper large-v3-turbo | `whisper-cli` | `ggerganov/whisper.cpp` `ggml-large-v3-turbo.bin` (F16) | yes, CPU |
| Parakeet TDT 0.6B v3 | `sherpa-onnx` (Python) | `k2-fsa/sherpa-onnx` GitHub release `asr-models`, int8 | yes, x86_64 wheel |
| Gemma 4 E2B | `llama-server` | `ggml-org/gemma-4-E2B-it-GGUF` Q8_0 + mmproj Q8_0 | yes, CPU |
| Gemma 4 E4B | `llama-server` | `ggml-org/gemma-4-E4B-it-GGUF` Q8_0 + mmproj Q8_0 | yes, CPU |
| LFM2.5-Audio-1.5B | `llama-server` | `LiquidAI/LFM2.5-Audio-1.5B-GGUF` Q8_0 + mmproj Q8_0 | yes, CPU |
| EmbeddingGemma 2 + reader | - | skipped: the reader layers come from personal accounts, not an allowed publisher | - |

The model download source and each file's SHA-256 and size are pinned in `models.lock`. `fetch` refuses a file that does not match.

Every candidate except Whisper gets the audio cut into chunks of at most 28 s, at the quietest 300 ms between 10 s and 28 s. Gemma 4 takes 30 s of audio at most. The texts of the chunks are joined with a space. `whisper-cli` takes the whole file and detects the language once (`-l auto`).

Gemma gets the ASR prompt from its model card, text first and then audio. LFM2.5-Audio gets the system prompt `Perform ASR.` from its model card. `llama-server` runs with `--reasoning off`: with thinking on, Gemma 4 E4B spent up to 512 tokens per chunk and cut the transcript. A chunk that still hits `max_tokens` shows in the Status column.

Two sources are not on Hugging Face under the runtime org. The whisper.cpp weights come from `ggerganov/whisper.cpp`, the repository that the whisper.cpp download script uses (`ggml-org` has no Whisper weights). The Parakeet int8 export comes from the `k2-fsa/sherpa-onnx` GitHub release, which the sherpa-onnx docs link.

## Run it

Requirements:

- [uv](https://docs.astral.sh/uv/). It installs Python, `numpy` and `sherpa-onnx` from the inline metadata in `p1.py`.
- `ffmpeg`, and `say` for the smoke test (part of macOS).
- `whisper-cli` from whisper.cpp (tested with 1.9.2).
- `llama-server` from llama.cpp with Gemma 4 and LFM2 audio (tested with build 12110). Check with `strings "$(brew --prefix llama.cpp)/lib/libmtmd.dylib" | grep -x -e gemma4a -e lfm2a`. Both names must print.
- About 21 GB of free disk for the models.

```sh
cd poc/meetings/p1-models
./p1.py fetch                     # all models, into ~/.cache/lazy-worker-poc/models
./p1.py fetch gemma-4-e2b         # or one candidate
./p1.py smoke                     # synthetic clips from `say`: smoke-es, smoke-en, smoke-mix
./run.sh meeting.wav meeting.txt  # one real recording and its reference transcript
./run.sh meeting.wav meeting.txt --only parakeet-tdt-0.6b-v3,gemma-4-e4b --name m2-meeting
```

Set `P1_MODELS` to keep the models in another folder. Convert a recording first:

```sh
ffmpeg -i meeting.m4a -ar 16000 -ac 1 -c:a pcm_s16le meeting.wav
```

Give the result a name per Mac (`--name m2-meeting`, `intel-meeting`), so the tables do not overwrite each other.

### On an Apple silicon Mac

`brew install uv ffmpeg whisper-cpp llama.cpp`, then the commands above.

### On an Intel Mac with macOS 12

Not tested yet. What should work:

- `uv`, `numpy` and `sherpa-onnx` have x86_64 builds for macOS 10.15 and later, so Parakeet needs nothing else.
- Homebrew may not ship bottles for macOS 12. If `brew install whisper-cpp llama.cpp` fails or builds a version without Gemma 4 audio, build both from source with CMake (`cmake -B build && cmake --build build -j --config Release`), and put `build/bin` first in `PATH`. The harness finds `whisper-cli` and `llama-server` through `PATH`.
- llama.cpp and whisper.cpp run on the CPU there. Expect a much higher RTF. The large Whisper and Gemma E4B models may not reach real time.
- Copy `~/.cache/lazy-worker-poc/models` from another Mac to skip the downloads. `fetch` checks the hashes again.

### Real speech from open corpora

`data.py` builds three test files from open corpora with human transcripts, into `~/.cache/lazy-worker-poc/data` (set `P1_DATA` for another folder). `data.lock` pins the sources, their licenses and the SHA-256 of every downloaded and built file.

```sh
./data.py fetch    # AMI ES2004a (CC BY 4.0) and the VoxPopuli es test split (CC0)
./data.py build    # en-ami, es-voxpopuli, mix: .wav, .txt and the turns, segments or pieces as JSON
./data.py voices   # voices/: each person of the VoxPopuli split, day by day, through the codec of a call
D=~/.cache/lazy-worker-poc/data
./run.sh $D/en-ami.wav $D/en-ami.txt --name real-en-ami --lang en
./run.sh $D/es-voxpopuli.wav $D/es-voxpopuli.txt --name real-es-voxpopuli --lang es
./run.sh $D/mix.wav $D/mix.txt --name real-mix --lang mix
./run.sh $D/mix.wav $D/mix.txt --name real-mix-cpu --lang mix --cpu   # no GPU, to judge an Intel Mac
```

- `--lang` sets the language in which digits become words, as in the references. For `mix`, a number takes the language of the words around it.
- `--cpu` turns the GPU off in whisper.cpp (`-ng`) and llama.cpp (`--device none -ngl 0 --no-mmproj-offload`). sherpa-onnx runs on the CPU in every case.
- `--only parakeet-tdt-0.6b-v3-whole,whisper-large-v3-turbo-chunks` runs two checks: Parakeet on the whole file without chunks, and Whisper turbo on the pause chunks, where each chunk detects its own language.
- A run keeps the rows of the candidates it does not run, so one candidate can run again alone.

See [RESULTS.md](RESULTS.md) for the outcome.

## Files

- `p1.py`: the harness (`fetch`, `run`, `smoke`), a uv script.
- `data.py`, `data.lock`: the real-speech test files and their pinned sources.
- `RESULTS.md`: the ranking and the recommendation.
- `run.sh`: `p1.py run` with uv.
- `models.lock`: pinned model files.
- `results/<name>.md`: the tables. `results/<name>/`: transcripts and logs, ignored by git.
- `audio/`: synthetic smoke-test clips and their reference texts, ignored by git.
