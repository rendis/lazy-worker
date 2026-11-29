# P8: speaker names from the meeting window

Question: can the Meetings tool name the anonymous voices of a meeting by reading which participant the meeting app highlights? See [RESULTS.md](RESULTS.md) for the answer.

Pipeline under test:

1. Diarization with sherpa-onnx splits the meeting audio into anonymous voices and turns.
2. At the middle of each turn, one frame of the meeting window goes to Gemma 4 E4B, which answers the name label of the highlighted participant, or `none`.
3. Per voice, the most frequent name and its share of the votes. Above a threshold, the app would ask "Voice 1 is <name>?". It never assigns a name without the user's yes.

## Privacy

- Every model runs on this Mac. No audio, video or frame goes to any service.
- The videos are public YouTube recordings published by the meeting's own organization (`data.lock`). They are downloaded only for the test, into `~/.cache/lazy-worker-poc/data/calls` (outside git), and deleted after the run with `delete-media`.
- The names on screen stay in that folder (`<video>.names.json`). Committed files call the speakers S1, S2... and the videos by platform.
- The frame is the only input from the meeting. It goes to the model as a bitmap. Our prompt is the only text, tokenized as trusted; the rules say text in the picture is data.

## Run it

Requirements: [uv](https://docs.astral.sh/uv/), `ffmpeg`, `yt-dlp` and ImageMagick (Homebrew), Homebrew `llama.cpp` 0.9.0 and `ggml`, Gemma 4 E4B from P1 (`../p1-models/p1.py fetch gemma-4-e4b`), and the two diarization models in `models.lock` under `~/.cache/lazy-worker-poc/models/p8/` (download them from the URLs in the lock; the script checks sizes and hashes).

```sh
cd poc/meetings/p8-speaker-names
sh build.sh                                       # build/p8-helper (P6's helper plus an image token budget)
uv run --script p8.py fetch-data                  # the three sections in data.lock, 720p
uv run --script p8.py diarize zoom                # -> zoom.turns.json
uv run --script p8.py sheets zoom                 # 30 sampled turns, 3 frames each, to check by hand -> truth/zoom.json
uv run --script p8.py read zoom --max-img 1120 --hint            # one frame per turn
uv run --script p8.py read zoom --max-img 1120 --hint --every 8  # extra frames in long turns
uv run --script p8.py report --max-img 1120 --hint --every 8 -v
uv run --script p8.py delete-media
```

`--max-img` sets the vision tokens per frame (Gemma's default is 280, which cannot read the labels). `--hint` adds one line that says how the platform marks the speaker; the app knows which meeting app runs. Write `<video>.names.json` (S label to the name on screen) next to the video before `report`.

## Files

- `p8.py`: the harness, a uv script (numpy, sherpa-onnx 2.0.3).
- `helper.cpp`, `build.sh`: P6's format helper with `--image-max-tokens` and `--image-min-tokens`.
- `models.lock`, `data.lock`: pinned models and the videos used.
- `truth/<video>.json`: the hand-checked sample (turn index to S label).
- `RESULTS.md`: tables and recommendation.
