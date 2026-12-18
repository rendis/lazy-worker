import assert from "node:assert/strict";
import { test } from "node:test";
import type { MeetingsState } from "../bridge/desktop-types.ts";
import { describe, groupOf, permissionIds, type Reads } from "./permission-state.ts";

const meetings = (patch: Partial<MeetingsState>) => ({ supported: true, microphone: "allowed", screenRecording: true, ...patch }) as MeetingsState;
const reads = (patch: Partial<Reads>): Reads => ({ shows: true, ...patch });

test("every permission belongs to a group and shows no state before anything was read", () => {
  for (const id of permissionIds) {
    assert.ok(groupOf[id], `${id} has a group`);
    const shown = describe(id, reads({}));
    assert.equal(shown.state, undefined, `${id} shows no state before a read`);
  }
});

test("the microphone asks while never asked and leads to System Settings once refused", () => {
  assert.deepEqual(describe("microphone", reads({ meetings: meetings({ microphone: "notAsked" }) })).action, "allow");
  assert.deepEqual(describe("microphone", reads({ meetings: meetings({ microphone: "denied" }) })).action, "settings");
  const allowed = describe("microphone", reads({ meetings: meetings({ microphone: "allowed" }) }));
  assert.equal(allowed.state?.kind, "allowed");
  assert.equal(allowed.action, undefined);
});

test("permissions that macOS does not report only explain and lead to their place", () => {
  for (const id of ["localNetwork", "files"] as const) {
    const shown = describe(id, reads({ meetings: meetings({}), remoteLogin: "on", screen: { on: true, userAllowed: true } }));
    assert.equal(shown.state, undefined, `${id} reports no state`);
    assert.equal(shown.action, "settings");
  }
});

test("system audio asks once, then says it was asked and never claims allowed or missing", () => {
  const first = describe("systemAudio", reads({ meetings: meetings({}) }));
  assert.equal(first.state, undefined);
  assert.equal(first.action, "allow");
  const asked = describe("systemAudio", reads({ meetings: meetings({}), systemAudioAsked: true }));
  assert.equal(asked.state?.words, "permissionAsked");
  assert.equal(asked.action, "settings");
});

test("Accessibility is missing until granted, and hidden where the system has none", () => {
  assert.equal(describe("accessibility", reads({ accessibility: "required" })).state?.kind, "missing");
  assert.equal(describe("accessibility", reads({ accessibility: "required" })).action, "allow");
  assert.equal(describe("accessibility", reads({ accessibility: "unavailable" })).state?.kind, "missing");
  assert.equal(describe("accessibility", reads({ accessibility: "granted" })).state?.kind, "allowed");
  assert.equal(describe("accessibility", reads({ accessibility: "unsupported" })).visible, false);
});

test("a device that cannot follow meetings shows no Meetings row", () => {
  assert.equal(describe("microphone", reads({ meetings: meetings({ supported: false }) })).visible, false);
  assert.equal(describe("systemAudio", reads({ meetings: meetings({ supported: false }) })).visible, false);
});

test("notifications wait for the person only when the system banners were chosen", () => {
  assert.equal(describe("notifications", reads({ notifications: "notDetermined", notificationMode: "system" })).state?.kind, "missing");
  assert.equal(describe("notifications", reads({ notifications: "notDetermined", notificationMode: "app" })).state?.kind, "idle");
  assert.equal(describe("notifications", reads({ notifications: "denied", notificationMode: "system" })).action, "settings");
  assert.equal(describe("notifications", reads({ notifications: "authorized" })).state?.kind, "allowed");
  assert.equal(describe("notifications", reads({ notifications: "unknown" })).state, undefined);
});

test("remote access and Screen Sharing that are off are not needed yet and lead to Devices", () => {
  const off = describe("remoteAccess", reads({ remoteLogin: "off" }));
  assert.equal(off.state?.kind, "idle");
  assert.equal(off.action, "setup");
  assert.equal(describe("remoteAccess", reads({ remoteLogin: "on", remoteUserAllowed: true })).state?.kind, "allowed");
  assert.equal(describe("screenSharing", reads({ screen: { on: true, userAllowed: false } })).state?.kind, "idle");
});

test("nothing is listed outside macOS and its preview", () => {
  for (const id of permissionIds) assert.equal(describe(id, { shows: false }).visible, false, `${id} is not listed`);
});
