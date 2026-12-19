import assert from "node:assert/strict";
import { test } from "node:test";
import { runSpend, runTokens } from "./run-estimate.ts";

const all = { summary: true, classify: true };
const copilot = (multiplier: number) => ({ id: "m", name: "M", efforts: [], cost: { multiplier, input: null, output: null } });

test("a run with no engine chosen has nothing to say", () => {
  assert.deepEqual(runSpend("unset", undefined, 40_000, all), { kind: "none" });
});

test("a plan counts one use for each ticked step, times what the model costs", () => {
  assert.deepEqual(runSpend("plan", copilot(1), 40_000, all), { kind: "uses", uses: 2 });
  assert.deepEqual(runSpend("plan", copilot(3), 40_000, { summary: false, classify: true }), { kind: "uses", uses: 3 });
  assert.deepEqual(runSpend("plan", copilot(0), 40_000, all), { kind: "included" });
  assert.deepEqual(runSpend("plan", undefined, 40_000, { summary: true, classify: false }), { kind: "uses", uses: 1 });
});

test("a plan never says dollars, even when its model also lists token prices", () => {
  const priced = { id: "m", name: "M", efforts: [], cost: { multiplier: 1, input: 2, output: 10 } };
  assert.deepEqual(runSpend("plan", priced, 40_000, all), { kind: "uses", uses: 2 });
  assert.deepEqual(runSpend("plan", { ...priced, cost: { multiplier: null, input: 2, output: 10 } }, 40_000, all), { kind: "uses", uses: 2 });
});

test("a key with prices says dollars, from only the ticked steps", () => {
  const model = { id: "m", name: "M", efforts: [], cost: { multiplier: null, input: 2, output: 10 } };
  const summary = runSpend("provider", model, 40_000, { summary: true, classify: false });
  assert.equal(summary.kind, "dollars");
  const both = runSpend("provider", model, 40_000, all);
  assert.ok(both.kind === "dollars" && summary.kind === "dollars" && both.dollars > summary.dollars);
  assert.deepEqual(runTokens(40_000, { summary: false, classify: true }).input < runTokens(40_000, all).input, true);
});

test("a key without prices says the calls, and nothing ticked spends nothing", () => {
  assert.deepEqual(runSpend("provider", { id: "m", name: "M", efforts: [] }, 1000, all), { kind: "calls", calls: 2 });
  assert.deepEqual(runSpend("plan", copilot(1), 1000, { summary: false, classify: false }), { kind: "none" });
});

test("a key's model that costs nothing says free, not zero dollars", () => {
  const model = { id: "m:free", name: "M", efforts: [], cost: { multiplier: null, input: 0, output: 0 } };
  assert.deepEqual(runSpend("provider", model, 40_000, all), { kind: "free" });
});
