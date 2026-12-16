import assert from "node:assert/strict";
import { test } from "node:test";
import { CHOICE_WAIT_MS, engineOf, modelChanges, pendingChoice, speechModelName, type SpeechChoice } from "./speech-model";

test("a model is named for the person, and an unknown one by its id", () => {
  assert.equal(speechModelName("whisper-large-v3-turbo"), "Large v3 Turbo");
  assert.equal(speechModelName("cohere-nano"), "Cohere Nano");
  assert.equal(speechModelName("future-model"), "future-model");
  assert.equal(engineOf("cohere-nano"), "cohereNano");
  assert.equal(engineOf(null), undefined);
});

test("only the line where the model changes is marked, and a line with no model never is", () => {
  const lines = [
    { id: 1, model: "whisper-large-v3-turbo" }, { id: 2 }, { id: 3, model: "whisper-large-v3-turbo" },
    { id: 4, model: "cohere-nano" }, { id: 5, model: "cohere-nano" }, { id: 6, model: "whisper-large-v3-turbo" },
  ];
  assert.deepEqual([...modelChanges(lines)], [4, 6]);
  assert.deepEqual([...modelChanges([{ id: 1 }, { id: 2 }])], []);
});

test("a chosen model waits for the recording to name it, and never longer than the wait or the recording", () => {
  const choice: SpeechChoice = { engine: "cohereNano", meeting: "m1", at: 1000 };
  const running = { id: "m1", speechModel: "whisper-large-v3-turbo" };
  assert.equal(pendingChoice(choice, running, 2000), choice);
  assert.equal(pendingChoice(choice, { id: "m1", speechModel: "cohere-nano" }, 2000), null);
  assert.equal(pendingChoice(choice, running, 1000 + CHOICE_WAIT_MS), null);
  assert.equal(pendingChoice(choice, null, 2000), null);
  assert.equal(pendingChoice(choice, { ...running, id: "m2" }, 2000), null);
  assert.equal(pendingChoice(null, running, 2000), null);
});
