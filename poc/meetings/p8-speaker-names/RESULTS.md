# P8 results: speaker names from the meeting window

Question: can the Meetings tool name anonymous voices by reading which participant the meeting app highlights?

Answer: yes for Zoom and Google Meet in gallery view, no for Microsoft Teams with this model. On Zoom and Meet, every proposal at every threshold tried was right (11 right, 0 wrong), and the voices with a right proposal hold 92 % of the speech time. On Teams the model never sees the highlight, so it proposes nothing (no wrong names either). Proposals need two changes from the plan: tell the model how the running app marks the speaker, and take a frame every 8 s inside long turns, not one per turn.

- Machine: Apple M2 Max, 64 GiB, macOS 26.6.2. Date: 2026-11-29.
- Runtimes: sherpa-onnx 2.0.3 (Python, CPU); Homebrew llama.cpp 0.9.0 through `build/p8-helper` (P6's helper), every layer on Metal, greedy, at most 32 output tokens.
- Models: diarization `sherpa-onnx-pyannote-segmentation-3-0` plus `3dspeaker_speech_eres2net_sv_en_voxceleb_16k` (official k2-fsa releases, `models.lock`), default clustering threshold 0.5. Name reading: Gemma 4 E4B Q8_0 with its projector (P1's lock), reasoning off.
- The Mac was busy with other work. The load average went from 3 to 439 during the runs (each row says its range). Times are pessimistic.

## Data

Three public recordings, each published by the meeting's own organization (`data.lock`), 720p, deleted after the run.

| Video | Language | Length used | Layout | How the app marks the speaker |
| --- | --- | --- | --- | --- |
| Zoom | English | 11.6 min | gallery, about 9 tiles | thin green tile border; labels "name - role", often cut with "..." |
| Meet | Spanish | 12 min | gallery, 9 tiles plus "5 más" | blue tile border and a blue sound-wave icon |
| Teams | English | 12 min | 3x3 grid of large tiles plus a strip of initials | only the name label turns purple; no border. Branded backgrounds print names in each tile too |

**Ground truth**: by hand, from the frames. 30 turns per video were sampled (seeded, at least 1 s long, two per voice first). For each, I checked the platform highlight in three frames (at 25, 50 and 75 % of the turn) for Zoom, and in the full-size middle frame for Meet and Teams (their marks are small). The truth is who the app highlights, not who talks: where the highlight disagreed or was unclear, the turn is marked `?` and left out (Meet 1, Teams 1). No video had captions with names. The sample is in `truth/`; the names stay outside git.

## Results per video

Best variant: 1120 vision tokens per frame, the platform hint, and one frame every 8 s inside long turns. Proposal threshold: 60 % of the votes with at least 3 votes.

| Video | Turns | Voices | Speakers in sample | Sampled turns with the right voice | Frames: right / wrong / none | Voices: right / wrong / no proposal | Speakers named | Speech time in rightly named voices | Load avg |
| --- | ---: | ---: | ---: | ---: | --- | --- | ---: | ---: | --- |
| Zoom | 73 | 14 | 6 | 29 of 30 | 24 / 1 / 5 | 8 / 0 / 6 | 5 of 6 | 92 % | 15-439 |
| Meet | 89 | 11 | 3 | 28 of 29 | 20 / 2 / 7 | 3 / 0 / 6 | 3 of 3 | 92 % | 11-74 |
| Teams | 51 | 9 | 5 | 29 of 29 | 1 / 0 / 28 | 0 / 0 / 8 | 0 of 5 | 0 % | 3-72 |

- "Right voice": each anonymous voice maps to the true speaker of most of its sampled turns; a turn is right when its voice maps to its speaker. "Voices" counts the voices that appear in the sample.
- "Frames" is the middle frame of each sampled speaker turn. "None" means the model answered `none`.
- "Speakers named": at least one of the speaker's voices got a right proposal and none a wrong one.

### What changed the result

Frames right of the sampled speaker turns, and speakers named at 60 % / 3 votes:

| Variant | Zoom | Meet | Teams |
| --- | --- | --- | --- |
| 280 vision tokens (Gemma's default), 3 test frames | 0 of 3 | 0 of 3 | 0 of 3 |
| 1120 tokens, one frame per turn | 15 of 30; 2 of 6 named | 19 of 29; 2 of 3 | 0 of 29; 0 of 5 |
| 1120 tokens + platform hint, one frame per turn | 24 of 30; 4 of 6 | 20 of 29; 2 of 3 | 1 of 29; 0 of 5 |
| + one frame every 8 s inside long turns | same frames; 5 of 6 | same frames; 3 of 3 | not run |
| 2240 tokens + hint, Teams sample only | - | - | 0 of 30 |

- At the default 280 tokens the model reads no label. 1120 tokens (2.5 times the prompt) makes labels readable.
- The hint ("the speaking participant's tile has a thin green border") took Zoom from 15 to 24 right frames. The app knows which meeting app runs, so it can always send the hint.
- One frame per turn gives too few votes: a speaker with a few long turns gets 1 or 2 votes and no proposal. Extra frames in long turns gave the missing votes (Meet S3: 2 votes to 5 on its main voice; Zoom S4: 1 to 5) and added no wrong vote that changed a proposal.
- The threshold did not matter here: 50, 60, 70 % with 3 votes and 60, 80 % with 5 votes gave the same proposals with the extra frames, and no threshold ever gave a wrong proposal. The wrong frames (Zoom 1, Meet 2) were each outvoted.

### Diarization

- It almost never mixes two people in one voice (86 of 88 sampled turns right). It splits one person into several voices: Zoom 14 voices, Meet 11, Teams 9, for 6, 3 to 4, and 5 people seen. Small voices with 1 or 2 short turns get no proposal. Two voices that the user confirms with the same name should merge.
- Speed on CPU, under load: 407 s for the 697 s Zoom section, 695 s for 720 s (Meet), 821 s for 720 s (Teams, load up to 130). This is the offline API on a whole file, not a live run.

### Name reading cost

Median 6.2 s per frame at 1120 tokens (max 8.8 s), 17 to 23 s at 2240 tokens, on a busy GPU. A frame every 8 s of speech would keep the GPU busy most of the time, so a live tool should only read frames until each voice has a confirmed name, or read after the meeting.

## Where it fails

- **Teams**: the only mark is the purple background of the name label. Gemma 4 E4B did not see it at 1120 or 2240 tokens, with or without the hint (1 right frame of 88). It answered `none`, never a wrong name. A program could find the purple label by its color, with no model; not tried.
- **Names cut off**: Zoom labels such as "First Last - Ro..." or "First Las..." come back cut. The vote groups a cut label with the full one (first word plus the first 3 letters of the second). The app should show the longest form it read.
- **Delayed highlight**: Meet moves the border a moment after a person starts. Short turns (under 2 s) and overlaps often show the previous speaker. These are the wrong frames.
- **Short-turn speakers**: a person who only says short things (Zoom S5, two turns of about 5 s) never reaches 3 votes.
- **Text in backgrounds**: the Teams tiles print names in their branded backgrounds. The model did not read them as the speaker, but it never named anyone there.
- **Not in the data**: screen share with small thumbnails, speaker view, and gallery view without any highlight. No sample had them, so their failure is expected but not measured.

## Recommendation

- **Build it for Zoom and Google Meet**, as a proposal the user confirms: "Voice 2 is <name>?". Never assign without a yes. Merge voices the user confirms with the same name.
- **Threshold**: 60 % of the votes with at least 3 votes. No threshold in the tested range gave a wrong proposal, so take the one that names more people; the user's confirmation is the safety net.
- **Frames**: 1120 vision tokens, the platform hint in the prompt, the middle of each turn plus one frame every 8 s in long turns. Stop reading a voice once its name is confirmed.
- **Teams**: do not offer it with Gemma 4 E4B. Try a color check of the name label first, then a stronger model, before a Teams version.
- **Other layouts**: before shipping, test screen share and speaker view, and stay silent (no proposal) when the frame has no tiles.

## What failed

- Gemma's default image budget (280 tokens): no label read.
- Teams, three attempts (no hint, hint, 2240 tokens): no highlight seen.
- The first vote grouping (first two words) split a full surname and its cut form into two names; fixed with a first-3-letters key.

## Not verified

- Screen share, speaker view, gallery without highlight, or a layout change in the middle of a meeting.
- Live use: the frames were extracted from a recording at the turn times found by an offline pass over the whole section. Live diarization, live frame capture by window id, and the latency between voice and highlight in a real call were not tested.
- More than one video per platform, and Teams with a newer layout or a colored border.
- An idle Mac: all times come from a shared, busy machine.
- Intel Macs and the smaller tiers. Gemma 4 E4B is the Best quality tier's model.
- The ground truth was made by one person from frames; it measures the highlight, not the true voice.
