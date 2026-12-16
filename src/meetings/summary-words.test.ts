import assert from "node:assert/strict";
import { test } from "node:test";
import { messages } from "../i18n/messages.ts";
import { failureKey, formatWords } from "./summary-words.ts";

test("a failure says its reason when the code has words, and the generic line when it has none", () => {
  assert.equal(failureKey("meetingsLocalMissing"), "liveSummaryNoModel");
  assert.equal(failureKey("meetingsEngineKeyRejected"), "meetingsEngineKeyRejected");
  assert.equal(failureKey("meetingsPlanLow"), "meetingsPlanLow");
  assert.equal(failureKey("meetingsEngineNoServer"), "meetingsEngineNoServer");
  assert.equal(failureKey("meetingsEngineTruncated"), "meetingsEngineTruncated");
  assert.equal(failureKey("meetingsEngineTooLong"), "meetingsEngineTooLong");
  assert.equal(failureKey("meetingsSummaryFailed"), "liveSummaryFailed");
  assert.equal(failureKey("somethingNew"), "liveSummaryFailed");
  assert.equal(failureKey(null), "liveSummaryFailed");
});

test("the text correction says what it does, why it is off, or that it failed, and nothing when all is well", () => {
  const t = (key: keyof typeof messages.en) => messages.en[key];
  assert.equal(formatWords({ working: false, code: null }, t), "");
  assert.equal(formatWords({ working: true, code: null }, t), messages.en.liveFormatting);
  assert.equal(formatWords({ working: false, code: "meetingsLocalMissing" }, t), messages.en.liveFormatOff);
  assert.equal(formatWords({ working: false, code: "meetingsEngineBusy" }, t), messages.en.liveFormatFailed);
});
