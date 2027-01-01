# Meeting speaker tests on macOS

Run `npm run test:voices` from the project root on a Mac set up to build the app. The default `replay` uses fixed turns, speaker vectors, meeting window readings, a simulated window picker and two pictures from the demo library. No models, client apps, accounts, microphone, desktop permissions or personal recordings are needed. The npm command only reads a folder specified by `LW_VOICES_DIR` when you choose `custom` explicitly.

```sh
npm run test:voices
npm run test:voices -- scenarios --audio-only
npm run test:voices -- ideal --platform teams
npm run test:voices -- scenarios --platform teams
npm run test:voices -- scenarios --platform teams --nemotron --realtime
npm run test:voices -- scenarios --platform teams --overlap --realtime
npm run test:voices -- typical-es --platform meet
npm run test:voices -- typical-en --platform zoom
npm run test:voices -- chaos-es --audio-only
npm run test:voices -- chaos-en --audio-only
npm run test:voices -- compare
npm run test:voices -- chaos-es --platform teams
npm run test:voices -- chaos-en --platform teams
npm run test:voices -- share --platform teams
npm run test:voices -- synth --platform teams --realtime
npm run test:voices -- windows
npm run test:voices -- core
npm run test:voices -- ami-391-476 --platform teams --realtime --out /tmp/voices-live.json
npm run test:voices -- overlap --platform meet --realtime --out /tmp/voices-overlap.json
npm run test:voices -- scan --out /tmp/voices-scan.json
```

A failed quality check exits nonzero **after** writing the JSON report. The command prints its location in a new temporary folder. To keep a baseline, pass `--out` a new filename outside the checkout. `core` adds the audio cases and native OCR. The ordinary Rust suite checks the scorer, discovery, the pending proposal and the presentation separately.

## Compare the same dialogue at three levels

Use `ideal`, `typical` or `chaos` for one level in both languages. Use `scenarios` for all six. Add `--overlap` to match the Mac app’s final pass. The plain command provides a control with neither Conv-TasNet nor Nemotron. Each batch records each call once, accepting the first actual suggestion if one appears. It uses one simulated meeting window per run (Teams by default). For `report.json`, each WAV, reference and pair of exported slides is in `report.calls/`. With `--audio-only` the JSON lists the inputs and no models run. To compare anonymous, pending and accepted suggestions, pass one of the six case names instead.

| Purpose | Spanish | English | Timing |
| --- | --- | --- | --- |
| Ordered control | `ideal-es` (121 s) | `ideal-en` (120 s) | Whole turns with pauses of 220–420 ms and no overlapping voices. |
| Everyday dialogue | `typical-es` (100 s) | `typical-en` (99 s) | Quiet stretches alternate with quick replies and interruptions. There are 6.66 s and 5.68 s of overlap respectively, including less than one second with three voices. |
| Stress test | `chaos-es` (62 s) | `chaos-en` (62 s) | Frequent interruptions, including all five voices at once. |

Each language reuses its original five voices, words, clip order, samples and gains. Only the start times change. The mixer moves word annotations, the host's three sightings and both slide events by the offset of the corresponding clip. Each observation must still have the same single speaker. The report records the actual times in `sightings_ms` and `slides_ms`. Timing defines the scenarios, not a distribution measured across customers' calls.

In the console, `bySpeaker` reports whether the saved transcript used the separate tracks. Read `detected` as the final raw voice count and `labels` as the number in the saved transcript. `attributed` counts words assigned to the correct anonymous speaker over **all** reference words. For matched words, `wrongVoice` counts a different speaker and `noVoice` counts abstentions. `proposal` distinguishes a live suggestion from one first seen after stop. `proposedErrors` and `savedErrors` show words under a wrong name over all matched words under a name. The table marks a missing suggestion or a transcript without named words separately. Judge changes on the everyday calls, check the ordered controls for regressions and use the stress cases to expose failures.

### Check the audio before judging the words

With `--overlap`, the test writer observes the actual samples sent to each decoder track. Only the scorer has access to the five isolated sources. The mixer exports these next to each invented call. The report separates three questions.

* **Who was speaking?** `diarization` scores the helper's turns against the active inputs every 20 ms. `routed.channels` scores the track intervals after separation. Each uses one best one-to-one assignment for the entire call. Check `mapping_tied`, each person's `channel_switches` and each track's `solo_by_person_ms`. `coverage` is the share of reference speech routed to its own track. Two simultaneous seconds of speech from two people count as four speaker-seconds. `wrongChannelMs` excludes silence. The anonymous track contributes to `undecidedMs` and earns no credit.
* **Which sound reached each track?** In crossings the expected channels can both be open with their audio swapped. `routed.signal` projects each 10 ms output onto all audible reference signals together, with no time shift. `dominant` counts reference speaker-time with the intended source supplying more than half the audible output power. `bleed` and `unidentified` are fractions of output energy from other voices and on the anonymous track respectively. Inspect both alongside coverage and `swap_ms`. Unexplained or inseparable energy stays in the residual. These measurements require the aligned synthetic sources.
* **Did the routing change?** Compare `routed.timeline_sha256` across runs of the same WAV. It covers track ids, excerpt positions, lengths and nonzero intervals before recognition. It excludes words, names and reference labels. Check `tracks` to see whether the saved transcript used the separate tracks.

## Compare the speaker models

Start with `ideal`. The helper gets just the meeting audio. The expected number of people, clip boundaries and script are for scoring only. The Mac helper uses FluidAudio’s offline diarization, then measures one clean stretch of each turn with its existing speaker model. It compares groups by [Ward linkage](https://docs.scipy.org/doc/scipy/reference/generated/scipy.cluster.hierarchy.linkage.html) weighted by speech duration and the existing PLDA model. A new voice needs at least two turns. A split that would merge simultaneous speakers falls back to the original labels for that exchange.

Use `--nemotron` to isolate the effect of [FluidAudio’s Nemotron 3](https://github.com/FluidInference/FluidAudio/blob/v0.18.5/Documentation/Diarization/Nemotron3.md) in the final speaker pass. Live refreshes use FluidAudio’s first pass alone, even on Mac with both models installed. The first run fetches the pinned [c128 split model](https://huggingface.co/FluidInference/nemotron-3-diarization-coreml) and checks the six files (102 MB) in `~/.cache/lazy-worker-poc/voice-tests/nemotron/speakers`. Later runs work offline. The lab supplies those files to its own sandboxed helper. It leaves the installed app’s models alone.

Nemotron can replace the timeline if it finds more speakers and more than half of its turns overlap. When it sees as many or fewer speakers, the helper aligns the two systems on isolated speech with FluidAudio's one-to-one assignment, following the two-system matching approach in [DOVER-Lap](https://github.com/desh2608/dover-lap). It consults the second set of labels only where both detectors report two people talking at once. Inspect the raw count, the words attributed to each person and both naming stages independently. A tile cannot vote while separation is pending or when speakers overlap within 600 ms of the observation. A missing proposal still fails a case that expects one.

## Review separate tracks

Use `--overlap` to exercise the full Mac review. The app downloads the two models with **Tell who speaks**. The lab checks or downloads Nemotron 3 and [Conv-TasNet Libri2Mix converted by welcomyou](https://huggingface.co/welcomyou/convtasnet-libri2mix-16k-onnx) (Joris Cosentino et al., CC BY-SA 4.0), about 122 MB together including the 102 MB above. Set `LW_VOICES_OVERLAP_DIR` to use a separate model folder. The app and the lab check the same pinned hashes. Audio and speaker vectors stay on the Mac. The `overlap` case selects public recordings. The `--overlap` flag selects the review and already includes Nemotron.

After recording ends, the app reads the encrypted meeting channel again. Before decoding each block, it checks short replies and changes after pauses against other solo turns, excluding the entire turn under review. It separates two-way crossings and compares both outputs with solo speech to assign tracks. Unresolved crossings, including three or more simultaneous voices, go to one anonymous track. Audio far from every detected turn goes there too. Cohere Transcribe reads each track independently in the meeting’s allowed languages. The microphone keeps its own pass. The app retries on the original mix if the review fails, or loses speech that the live transcript has (no remote words, fewer than half, or more than ten words and a fifth of them missing). The app discards the partial text and its speaker evidence together. Check `tracks` for the pass that was saved. The lab flags `unexpected-track-pass` when this disagrees with the requested review and the final speaker count.

Voice identification uses original solo speech measured before transcription. Longer turns provide disjoint samples of up to four seconds. A sample can support a screen name only once, even if the decoder splits it into several lines. A suggestion needs three independent observations, consistent voice samples and no competing speaker with a stronger match. An unverified line can block the suggestion for the whole channel. A suggestion never moves speech between channels or creates a new channel. The library never learns from a corrected, unresolved or mixed label. Check `reopened` and `learned` as well as name errors. An abstention counts separately from an accepted, correct name.

## Check the speech model in both recognition passes

Every transcription run uses the app’s speech helper: [Cohere Transcribe 2.0 in 8 bits](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf) and TinyLID, the language detector of the [Telegram pack](https://huggingface.co/TelegramMessenger/TinyASR/tree/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models) (2,356,239,852 bytes together). The lab reuses installed files and fetches missing ones into `~/.cache/lazy-worker-poc/voice-tests/speech`. The app’s [model catalog](../../../src-tauri/src/meetings/models.rs) pins their sizes and SHA-256 digests. The helper links [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and the [TinyASR Rust library](https://github.com/dkaraush/tinyasr/tree/c2e03f26442ab2e4b9e14c3919a85eede2f86d84) for the detector, and runs without network access.

The app’s automatic setting detects English or Spanish. A selected pair can contain any two of the nine languages. The six scripted calls each supply one language. They measure Spanish and English recognition separately.

Check `engine` and `final_models` for `cohere-transcribe-2.0-q8` on both the original mix and separate tracks. The lab reports `unexpected-engine` if the recorded model differs from the app’s model.

## Reproduce a name spreading across voices

1. Listen with `--audio-only`. Both 62 s calls use the same five fictional Sound profiles. The Spanish and English performances have their own wording and timing. This step writes a WAV and a JSON answer key with spoken turns and the number of audible voices per 20 ms. Jump to 14 s for interruptions, 26 s for disagreement over the time, 34 s for all five voices and 48 s for competing questions. No models or network are needed.
2. Run `compare` with the local speaker model. A fresh helper receives each language three ways. `grouped` puts each person's clips together, `serial` keeps the dialogue order without overlap and `overlap` uses the actual mix. Every version uses identical samples and levels. The check fails for any count other than five. A count alone cannot establish that the right person got each word.
3. Run the two language cases with the same `--platform` and `--overlap` for the Mac review. Repeat without `--overlap` to compare the control. Each first records anonymously, then with a pending suggestion, then with acceptance at the first actual suggestion. Look at the last `raw` count with naming off, then compare `proposal.wrong_name` and `final.wrong_name` across the two naming runs. The host alone speaks at the three window readings (1, 5 and 9 s). Two different guests speak at the slide times. The voices are all on one remote audio channel. The app never receives the isolated tracks or answer key.

The two [fixture pairs](../../../scripts/voice-meeting) are original scripted dialogue. Each lossless mono FLAC stores the isolated turns end to end. Its JSON rows hold the start in the mix (ms), zero-based person, clip length (ms), spoken words and optional pairs of word index and time in the mix (ms). The Mac decodes with `afconvert`. The mixer checks the finished PCM hash, disallows self-overlap and clipping, and verifies solo speakers at all five observations. Only the stress cases require at least 12 seconds of concurrent speech including 200 ms with five audible inputs. Sound, its account and the system speech voices are unnecessary for replay. A fixed recording makes input repeatable. Live callbacks and model results can still vary under load.

## Try separation on two voices

The optional [separator experiment](../../../poc/meetings/p1-models/separate.py) uses the same invented calls and requires `uv` and `ffmpeg`. It checks the size and SHA-256 of a pinned [Conv-TasNet](https://huggingface.co/welcomyou/convtasnet-libri2mix-16k-onnx) (20 MB) or [MossFormer2](https://huggingface.co/iazShadow/mossformer2-ss-16k-onnx) (228 MB) ONNX export. Pass `--weights /path/to/model.onnx` to reuse a local copy. Otherwise the script downloads the selected weights into memory. All audio processing is local. The Mac app downloads Conv-TasNet with the voice models. MossFormer2 is confined to this experiment.

```sh
uv run --python 3.13 poc/meetings/p1-models/separate.py conv
# Set pairs to the directory printed above. Use moss in both commands to try the other model.
pairs=/path/to/lw-pairs-xxxx
for input in mix conv clean; do
  npm run test:speech -- --dir "$pairs/es/sync/$input" --lang es --configs R
done
```

Use `es` or `en` in both the path and `--lang`. For each of the ten pairs, `timed` keeps their original relative timing with the other voices removed. `sync` starts two long turns together. `solo` checks one turn per voice for damage. The script reports the change in scale-invariant signal-to-distortion ratio (SI-SDR) for each pair in dB. Higher is better. Compare the final transcription's word error rate (row `R`) across the mix, the separated voices and the clean tracks. Lower is better.

These clips have known boundaries. The mix is scored in turn-start order, which can penalize a different order in concurrent speech. Clean references select the best channel assignment for scoring and the better output on solo clips. This measures recoverable speech under favorable conditions. It cannot establish when to run a separator, whether the other output would create spurious text, or which person spoke in a continuous meeting.

### Use the public overlap detected by the app

With the AMI data below, run the first command and keep its JSON even if the quality gate fails. The anonymous run records the helper’s final turns in `pair_turns_ms` for `mix-pair` only. The separator accepts one exchange with two overlapping speakers, joins gaps of up to 600 ms and keeps 200 ms of context. It rebuilds the mixture from the pinned public files. It never reads an audio path from the report. If no pair is detected, the experiment stops without substituting a reference interval.

```sh
npm run test:voices -- mix-pair --platform teams --nemotron --out /tmp/voice-pair.json
uv run --python 3.13 poc/meetings/p1-models/separate.py conv --ami-report /tmp/voice-pair.json
# Set pairs to the temporary directory printed by the separator.
pairs=/path/to/lw-pairs-xxxx
for input in mix conv leveled/mix leveled/conv; do
  npm run test:speech -- --dir "$pairs/$input" --lang en --configs R
done
```

The original levels test the app’s speech gate. In `leveled`, the mixture peaks at −3 dBFS and both separated channels have the same gain applied. Compare `chunks` as well as word error rate. A track can disappear before transcription. Replace `conv` with `moss` to compare the other separator. The score uses both full utterances even if the detected interval misses words. The same ordering limitation as in the scripted pairs applies. This isolated recognition check does not measure whether the meeting keeps a speaker’s name when that person returns.

## Sharing a screen

`share` runs just the simulated meeting windows and presentation. In `replay` and `core` the first selected window shows the presentation. In the six recorded scenarios and `synth` each recording plays it with the audio. A participant asks to see the screen. The test invokes the app's window choice, declines once and then selects the virtual call window. It checks that a frame queued on refusal never reaches analysis, and that a gallery, a duplicate and a frame marked as containing a face never become pictures. Meet uses a simulated Safari window. Slack has no native window reader here, so a separate demo window shows the slides. The app's rule excluding chat windows remains in force.

The window, screen classifier and face scores are scripted. The app decides which cuts to request, encodes WebP, notifies the view and saves to its encrypted meeting store. The test reopens the saved pictures and compares every pixel and their original meeting times despite a simulated 700 ms delivery delay. The default replay and the stress calls use 13 s and 25 s. A single run exports the two approved pictures in `report.slides/`. The JSON records each picture's metadata, SHA-256 and the transcript label at that instant. Speaking does not imply presenting. Two runs of `replay` on the same checkout and build should give byte-identical reports and pictures. Only the demo slides can be exported.

## Inputs

- `labels` needs no models. One person talks for nine seconds and two others reply for one second each. The first pass tests all five ways of grouping the three lines. `000` groups everyone together, `001` and `010` mix one reply with the host, `011` mixes the two replies and `012` keeps everyone separate. Three sightings of the host come from the selected window. Each case runs with the suggestion pending and with acceptance if offered before a perfect second pass. When voices disagree, the suggestion should wait for the split. The test flags a wrong name at proposal time even if it recovers later. It checks the saved transcript and whether a stored sample contains either other voice. All inputs and the order of events are fixed.
- `windows` uses the Swift compiler and Vision on macOS 14.2 or later. It draws invented labels on moving tiles in memory and exercises title classification, border detection, OCR, the helper reply decoder, name cleanup, voting and rejection. It checks the host, two other participants, the local tile, a missing label, an unmarked window, a conflicting vote and three concurrent speakers. Choose `--platform teams`, `meet`, `zoom` or `slack`. By default the tests with windows run all four. For Slack only, a script supplies the active rectangle and Vision reads the label. The native reader still sees an unsupported layout. These fixtures do not verify the appearance of any deployed client.
- Speech uses the [local model test cache](../../development.md#local-model-tests) and installed speaker models. Set `LW_SPEECH_MODELS` to a model directory in the app’s layout or `LW_MEETING_TEST_SPEAKERS` to a specific speakers folder.
- `synth` needs no corpus. It checks that the Mac lists Paulina, Mónica and Eddy (Spanish (Mexico)) before generating a 72 s Spanish call with short replies and simultaneous speech. It writes a WAV next to the report. Check its SHA-256 before comparing across Macs or voice versions. The generator counts voices above −41 dBFS in 20 ms frames on the separate inputs and requires at least 100 ms with all three. Only single-word clips get a midpoint. The recorder receives one audio frame every 20 ms of the meeting clock. The same recording stores the request, speech, suggestions and pictures. After the final pass, `evidence` compares the reference person with the saved transcript label at each slide. A missing label stays null. The first recording exports the images and each repetition verifies them independently.
- The public cases use P1 data in `~/.cache/lazy-worker-poc/data` or `P1_DATA`. With the P1 prerequisites installed, run `./data.py fetch` and `./data.py build` in [p1-models](../../../poc/meetings/p1-models). The lab checks file sizes and SHA-256 against `data.lock`.
- Public audio feeds 20 ms frames directly to the transcription consumer. Both audio paths use the real helpers, writer, naming, encrypted vault and final pass. They run at 4× by default. Use `--realtime` on an otherwise idle Mac to check live timing. The refresh can land on different audio boundaries under load. Each run gets a separate temporary vault with fake storage for its key. No account, call, microphone, screen recording or personal meeting is needed.

## Cases

| Input | What to compare |
| --- | --- |
| `ami-391-426`, `ami-391-476` | Three people in AMI ES2004a. Only C speaks at 396, 400 and 404 s. The window shows the same person in three different positions. The longer cut gives the app time to make a proposal before stop while other people keep talking. |
| `overlap` | `mix-host` is ten seconds of C. `mix-solo` has C, B and D in turn. `mix-pair` has C and B together, then D. `mix-trio` has all three together. Each source uses identical samples at one third gain. Only C's tile is highlighted at 1, 5 and 9 s. Each mix runs anonymously, with a pending suggestion and with acceptance of the first suggestion. Two original AMI cuts, `ami-495-525` and `ami-675-705`, include four-way overlap. |
| `ami-574-646` | A separate human English control in `overlap`. Four people speak in the original 72 s conversation, with rapid changes of speaker and two- and three-way overlap. |
| Other `core` cuts | One speaker, balanced three- and four-person exchanges, a dominant speaker, short replies and a weak opening. `silence` puts 30 s of zeros before `ami-864-904`. The first refresh should report zero voices and the last should hear the conversation. In `mix-trio`, uninterrupted overlap can also leave no clean voice. Check for a name even when the raw count is zero. |
| `es`, `es-headset`, `es-call` | The same six Spanish VoxPopuli utterances from three people, arranged into turns. All remote, one on a personal microphone, or remote Opus at 20 kbit/s using ffmpeg with libopus. Only utterance times are available here. |
| `scan` | Run only the speaker helper on the entire AMI meeting. Keep one assignment throughout. Rank 30 s windows at 15 s intervals by missing people, then by word times with a missing speaker label or an incorrect number of active labels. `extra_active` and `too_few_active` count those timing errors. Discovery prints replay commands and exits successfully when the scan completes. A fresh cut has less context and can behave differently. |
| `ami-START-END`, `full` | Replay any AMI cut in whole seconds or the entire recording through the writer. |
| `custom` | Set `LW_VOICES_DIR` to a directory of public English mono PCM16 WAVs at 16 kHz with 44-byte headers. Each `clip.wav` needs `clip.words.tsv` with start seconds, end seconds, speaker and word. Up to eight speakers. Compare anonymous output with a simulated manual name every two minutes for labels with at least 40 reference words. Only this manual action consults the reference. |

## Reading a result

For the invented recordings, `ms_by_active_voices[n]` counts the milliseconds with exactly n inputs above the per-track threshold. Each row of `overlap_ms` splits that duration by the number of distinct helper labels at each frame midpoint. This includes speech that never became text. For word scoring only isolated single words and manually marked words in the five-way exchange get a point in time. Other words keep their whole utterance interval.

The report lists the invented window proposals and votes. The speech runs omit transcript text, names, voice vectors and source filenames. Read `raw` for the speaker helper's result at each refresh, `first` for the first label of each written line, `proposal` for what the person saw before accepting, `stop` for the lines after the final speaker refresh, and `final` for the saved text after reprocessing. `proposal_after_end` distinguishes a live suggestion from one first seen while draining the recording.

`worst_live` checks each transcript change between the first suggestion and stop. It prioritizes how many reference speakers have words under that one name, then a collapse to a single label, then the count of misnamed words. `input_ms` measures playback in 20 ms frames at the observation. `through_ms` is how far the visible text reached on the meeting clock. The lab also flags temporary errors that the final pass repaired.

Per speaker the console prints **correct anonymous label / matched / reference** words. `correct` uses the best one-to-one assignment over the entire stage. `wrong_name` and `wrong_channel` independently check visible identity and microphone ownership. A correct anonymous match can still have the wrong name.

Alignment uses exact normalized tokens, one-to-one within their time spans with a 500 ms boundary margin. Each token is aligned independently so overlapping phrases can arrive in either order. Repeated words are ambiguous if two speakers say them simultaneously, if different people could equally well account for one recognized occurrence, or if the same word could match either of two transcript lines. They count in the reference and are excluded from identity judgments. An absent word stays in the denominator. This measures labeled word coverage. Insertions and exact word order need the separate `test:speech` benchmark.

Short turns have at most three words or last at most 1.5 s. For AMI, the number of distinct speakers at a reference word's midpoint gives `simultaneous`. The `concurrency` table compares these counts with the number of active raw helper labels at the same instants, including instants where no text survived. The overlap counts describe annotated word times, not the duration of speech or a diarization error rate. A dominant speaker must never hide the loss of another.

The strict gate flags a missing final helper result, a count mismatch, an incomplete transcript, at most half of one person's unambiguous words correctly attributed, losing a participant across their short or overlapping turns, wrong channels or names, and violations of the expected suggestion or confirmation. The simultaneous mixes deliberately demand abstention when all evidence comes from cross-talk. These are lab criteria. A nonzero exit identifies cases to investigate and does not change the app's decisions.
