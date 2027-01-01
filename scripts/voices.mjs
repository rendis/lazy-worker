// Run the opt-in quality gate independently from the tests of the scoring code.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, parse, resolve } from "node:path";
import { parseArgs } from "node:util";
import { scenarios, syntheticMeeting } from "./voice-meeting.mjs";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { platform: { type: "string" }, out: { type: "string" }, realtime: { type: "boolean" },
    "audio-only": { type: "boolean" }, nemotron: { type: "boolean" }, overlap: { type: "boolean" }, help: { type: "boolean" } },
});
const usage = `npm run test:voices -- [replay|share|labels|compare|scenarios|ideal|typical|chaos|${scenarios.join("|")}|synth|windows|core|overlap|mix-host|mix-solo|mix-pair|mix-trio|scan|full|ami-START-END|silence|es|es-headset|es-call|custom]
  [--platform teams|meet|zoom|slack] [--realtime] [--nemotron|--overlap] [--audio-only] [--out FILE]
The default replay runs without models or recordings. Use scenarios for all six five-person calls with acceptance of the first suggestion (default teams).
Use ideal, typical or chaos to run that level in both languages. A single call runs anonymous, pending and accepted modes.
Use synth for three system voices.
Use --overlap to reproduce the macOS pass by speaker with Conv-TasNet and Nemotron 3 (122 MB). Omit it for the control.
Live and final speech use Cohere Transcribe 2.0 (2.35 GB).
Use --nemotron to try the extra overlap model (102 MB once in the lab cache, no audio upload).
With --audio-only, these calls export the WAV and reference JSON without starting the models or testing recognition.
Use compare for fast speaker counts in both languages, grouped by person, in sequence and overlapping.
Reports go to a new temporary directory by default. Sharing also writes two pictures next to the report.
The quality gate exits nonzero after writing the report if it finds speaker or naming errors.`;
if (values.help || positionals.length > 1) {
  console.log(usage);
  process.exit(values.help ? 0 : 1);
}
if (process.platform !== "darwin") throw new Error("The voice suite currently requires macOS.");
const selection = positionals[0] ?? "replay";
const calls = scenarios.filter(call => selection === "scenarios" || call.split("-")[0] === selection);
const batch = calls.length > 0;
const recorded = batch || selection === "synth" || scenarios.includes(selection);
if (values.overlap && (values.nemotron || ["compare", "scan"].includes(selection))) throw new Error("--overlap includes Nemotron and needs a transcription run.");
if ((values.nemotron || values.overlap) && (values["audio-only"] || ["replay", "labels", "share", "windows"].includes(selection))) {
  throw new Error("This option requires a run with the speaker models.");
}
if (selection === "compare" && (values.platform || values.realtime)) {
  throw new Error("compare uses only the speaker model. Use chaos-es or chaos-en for a full replay.");
}
if (values["audio-only"] && (!recorded || values.platform || values.realtime)) {
  throw new Error("Use --audio-only with scenarios, a recorded call or synth and optionally --out FILE.");
}
const out = values.out ? resolve(values.out) : resolve(mkdtempSync(resolve(tmpdir(), "lw-voices-")), "report.json");
const { dir, name } = parse(out);
const slides = join(dir, name + ".slides");
if (!statSync(dir, { throwIfNoEntry: false })?.isDirectory()) throw new Error("Choose an existing folder for the voice report.");
if (existsSync(out) || (!values["audio-only"] && (recorded || ["replay", "share", "core"].includes(selection)) && (slides === out || existsSync(slides)))) {
  throw new Error("Choose a new path for the voice report and its pictures.");
}
const env = { ...process.env, LW_VOICES_CASE: selection, LW_VOICES_SPEED: values.realtime ? "1" : "4", LW_VOICES_OUT: out };
const speech = !["replay", "labels", "windows", "share", "compare", "scan"].includes(selection);
delete env.LW_VOICES_OVERLAP;
if (values.overlap) env.LW_VOICES_OVERLAP = "1";
if (values.nemotron || values.overlap) env.LW_VOICES_NEMOTRON = process.env.LW_VOICES_OVERLAP_DIR ?? join(homedir(), ".cache", "lazy-worker-poc", "voice-tests", "nemotron");
else delete env.LW_VOICES_NEMOTRON;
if (values.platform) env.LW_VOICES_PLATFORM = values.platform;
if (batch) {
  const folder = join(dir, name + ".calls");
  if (folder === out) throw new Error("Choose a JSON report name.");
  mkdirSync(folder, { mode: 0o700 });
  env.LW_VOICES_PLATFORM = values.platform ?? "teams";
  for (const call of calls) {
    const ref = join(folder, call + ".reference.json");
    writeFileSync(ref, syntheticMeeting(join(folder, call + ".json"), call, { sources: values.overlap }), { flag: "wx" });
  }
  if (values["audio-only"]) writeFileSync(out, JSON.stringify({ folder, scenarios: calls }), { flag: "wx" });
} else if (recorded) {
  const ref = values["audio-only"] ? out : join(dir, name + ".reference.json");
  if (existsSync(ref)) throw new Error("Choose a new path for the reference.");
  writeFileSync(ref, syntheticMeeting(out, selection, { sources: values.overlap }), { flag: "wx" });
}
if (values["audio-only"]) {
  console.log("Audio and references only, speech recognition did not run", out);
  process.exit(0);
}
const controls = selection === "compare" && mkdtempSync(join(tmpdir(), "lw-voice-controls-"));
let child;
try {
  if (controls) {
    for (const call of ["chaos-es", "chaos-en"]) syntheticMeeting(join(controls, call + ".json"), call, { controls: true });
    env.LW_VOICES_CONTROLS = controls;
  }
  child = spawnSync("cargo", ["test", "--manifest-path", "src-tauri/Cargo.toml", "voice_bench::the_voices_of_a_meeting",
    "--", "--ignored", "--nocapture", "--test-threads=1"], { stdio: "inherit", env });
} finally {
  if (controls) rmSync(controls, { recursive: true, force: true });
}
if (child.error) throw child.error;
if (child.status === 0 && !existsSync(out)) throw new Error("The voice suite did not produce a report.");
if (existsSync(out)) {
  const { engine, failed, runs } = JSON.parse(readFileSync(out, "utf8"));
  if (speech && engine !== "cohere-transcribe-2.0-q8") throw new Error("The report did not use Cohere Transcribe.");
  if (engine) console.log("Speech recognition", engine);
  if (batch) {
    const calls = runs.filter(r => r.names === "Confirm");
    if (values.overlap) {
      const percent = value => value == null ? "–" : (value * 100).toFixed(1) + "%";
      console.log("Before transcription · time on the correct channel and sound from other speakers during overlaps");
      console.table(calls.map(({ case: call, routed }) => {
        if (!routed) return { call, tracks: "unavailable" };
        const { channels, signal } = routed;
        return { call, tracks: channels.channels.length, coverage: percent(channels.total.recall),
          solo: percent(channels.solo.recall), overlapping: percent(channels.overlap.recall),
          wrongChannelMs: channels.other_ms, undecidedMs: routed.undecided_ms,
          dominant: percent(signal.reference_ms ? signal.target_dominant_ms / signal.reference_ms : null),
          bleed: percent(signal.total.bleed_share), unidentified: percent(signal.total.unassigned_share) };
      }));
    }
    console.table(calls.map(r => {
      const sum = (key, stage = r.final) => Object.values(stage.people).reduce((n, p) => n + p[key], 0);
      const errors = stage => sum("named", stage) ? `${stage.wrong_name}/${sum("named", stage)}` : "unassigned";
      return { call: r.case, bySpeaker: r.tracks, detected: r.raw.at(-1)?.voices.Ok ?? "missing", labels: r.final.labels,
        attributed: `${sum("correct")}/${sum("total")}`, wrongVoice: sum("matched") - sum("correct") - sum("unlabeled"),
        noVoice: sum("unlabeled"), proposal: !r.proposal ? "none" : r.proposal_after_end ? "after stop" : "live",
        proposedErrors: r.proposal ? errors(r.proposal) : "no proposal", savedErrors: errors(r.final), slides: r.evidence.slides.length };
    }));
  }
  console.log("Voice report", out);
  if (failed.length) console.error("Speaker quality checks failed. See failed and each run's issues in the report.");
}
process.exit(child.status ?? 1);
