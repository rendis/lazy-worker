import assert from "node:assert/strict";
import { test } from "node:test";
import { later, stepOf, stepOfStage } from "./summary-steps.ts";

const state = (pass: "final" | "classify" | "format" | "running", value: "working" | "done" | "failed" | "queued" | "current") =>
  ({ kind: "state", meeting: "m", pass, state: value, code: null }) as const;
const stage = (value: "sending" | "waiting" | "checking" | "part" | "merging", pass: "final" | "classify" = "final") =>
  ({ kind: "stage", meeting: "m", pass, stage: value, part: null, of: null }) as const;

test("the stages of the summary call are its steps", () => {
  assert.equal(stepOfStage("sending"), "sent");
  assert.equal(stepOfStage("waiting"), "thinking");
  assert.equal(stepOfStage("part"), "thinking");
  assert.equal(stepOfStage("checking"), "writing");
  assert.equal(stepOfStage("merging"), "writing");
});

test("a pass that classifies ends at Listo only when the classification does", () => {
  assert.equal(stepOf(state("final", "working"), true), "sent");
  assert.equal(stepOf(stage("waiting"), true), "thinking");
  assert.equal(stepOf(state("final", "done"), true), "classifying");
  assert.equal(stepOf(state("final", "done"), false), "done");
  assert.equal(stepOf(state("classify", "working"), true), "classifying");
  assert.equal(stepOf(stage("waiting", "classify"), true), null);
  assert.equal(stepOf(state("classify", "done"), true), "done");
  assert.equal(stepOf(state("format", "working"), true), null);
  assert.equal(stepOf(state("final", "failed"), true), null);
});

test("steps only move forward", () => {
  assert.equal(later("writing", "thinking"), "writing");
  assert.equal(later("thinking", "writing"), "writing");
  assert.equal(later(null, "sent"), "sent");
  assert.equal(later("sent", null), "sent");
});
