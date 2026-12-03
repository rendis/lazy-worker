import assert from "node:assert/strict";
import { test } from "node:test";
import { startingInput } from "./voice-input.ts";

const listed = [{ id: "a", name: "Built-in" }, { id: "b", name: "USB" }];

test("with nothing chosen before, no input is preselected", () => {
  assert.deepEqual(startingInput(listed, null), { kind: "none" });
  assert.deepEqual(startingInput([], null), { kind: "none" });
});

test("an input the person chose before and that is still there is preselected", () => {
  assert.deepEqual(startingInput(listed, { id: "b", name: "USB" }), { kind: "use", input: { id: "b", name: "USB" } });
});

test("an input that is gone is not preselected, and its name is kept to say so", () => {
  assert.deepEqual(startingInput(listed, { id: "c", name: "Desk" }), { kind: "gone", name: "Desk" });
  assert.deepEqual(startingInput([], { id: "a", name: "Built-in" }), { kind: "gone", name: "Built-in" });
});
