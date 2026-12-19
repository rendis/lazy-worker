import assert from "node:assert/strict";
import { test } from "node:test";
import type { MeetingsModelState, MeetingsSettings, MeetingsState } from "./desktop-types.ts";
import { canRecord, needs, progressOf } from "./meeting-readiness.ts";
import { summariesChosen } from "./meeting-summaries.ts";

const model = (status: MeetingsModelState["status"], bytes = 1000, done = status === "ready" ? bytes : 0): MeetingsModelState => ({
  status,
  bytes,
  done,
  error: null,
  variant: null,
});

const allModels = (overrides: Partial<MeetingsState["models"]> = {}): MeetingsState["models"] => ({
  transcription: model("ready", 500),
  cohereNano: model("missing", 800),
  voices: model("ready", 200),
  screens: model("missing", 3000),
  embedding: model("ready", 300),
  ...overrides,
});

const settings = (overrides: Partial<MeetingsSettings> = {}): MeetingsSettings => ({
  autoRecord: "ask",
  transcriptionEngine: "whisper",
  spokenLanguage: "auto",
  summaryLanguage: "es",
  liveSummarySeconds: 180,
  hideWhileRecording: false,
  sharedScreens: false,
  keepTranscriptDays: 0,
  summary: { engine: { kind: "unset" }, effort: null },
  format: { engine: { kind: "unset" }, effort: null },
  planLimit: { mode: "off", percent: 20 },
  summaryInstructions: "",
  ...overrides,
});

test("needs follows the speech engine and the sharedScreens toggle, and never a summary model", () => {
  assert.deepEqual(needs(settings(), undefined), []);

  const base = needs(settings(), allModels());
  assert.deepEqual(base.map(n => [n.kind, n.essential]), [
    ["transcription", true],
    ["voices", true],
    ["embedding", false],
  ]);

  // Cohere Nano in auto mode requires both cohereNano and Whisper (transcription) as essential.
  const cohereAuto = needs(
    settings({ transcriptionEngine: "cohereNano", spokenLanguage: "auto", sharedScreens: true }),
    allModels(),
  );
  assert.deepEqual(cohereAuto.map(n => [n.kind, n.essential]), [
    ["cohereNano", true],
    ["transcription", true],
    ["voices", true],
    ["screens", false],
    ["embedding", false],
  ]);
});

test("canRecord depends only on essential speech and voice models", () => {
  const readyToRecord = needs(
    settings({ sharedScreens: true }),
    allModels({ screens: model("missing", 3000), embedding: model("downloading", 300, 50) }),
  );
  assert.equal(canRecord(readyToRecord), true);

  const missingVoices = needs(settings(), allModels({ voices: model("downloading", 200, 100) }));
  assert.equal(canRecord(missingVoices), false);
});

test("progressOf computes remaining bytes, moving/paused states, and completion share", () => {
  const downloading = needs(
    settings({ sharedScreens: true }),
    allModels({
      voices: model("downloading", 200, 100),
      screens: model("paused", 800, 200),
    }),
  );
  const p = progressOf(downloading);
  assert.equal(p.open.length, 2);
  assert.equal(p.all, 1000);
  assert.equal(p.left, 700);
  assert.ok(Math.abs(p.share - 0.3) < 1e-9);
  assert.equal(p.moving, true);
  assert.equal(p.paused, false);
  assert.equal(p.started, true);

  const onlyPaused = needs(settings({ sharedScreens: true }), allModels({ screens: model("paused", 1000, 250) }));
  assert.equal(progressOf(onlyPaused).moving, false);
  assert.equal(progressOf(onlyPaused).paused, true);

  const allDone = needs(settings(), allModels());
  assert.equal(progressOf(allDone).open.length, 0);
  assert.equal(progressOf(allDone).share, 1);
  assert.equal(progressOf(allDone).started, false);
});

test("summaries are chosen once an engine writes them", () => {
  assert.equal(summariesChosen(settings()), false);
  assert.equal(summariesChosen(settings({ summary: { engine: { kind: "plan", plan: "chatgpt", model: "gpt" }, effort: "low" } })), true);
  assert.equal(summariesChosen(settings({ summary: { engine: { kind: "provider", server: "ollama", model: "qwen" }, effort: null } })), true);
});
