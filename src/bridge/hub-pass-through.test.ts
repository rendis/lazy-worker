import assert from "node:assert/strict";
import { test } from "node:test";
import type { HubShareList } from "./desktop-types.ts";
import { findHubPassThrough, hubPassThroughItems, hubPassThroughKey, hubPassThroughState, sameMeetingsOutput } from "./hub-pass-through.ts";

const sampleHub = (overrides?: Partial<HubShareList>): HubShareList => ({
  hub: "hub-mac",
  name: "MacBook Pro Personal",
  shares: {
    passThrough: true,
    passThroughOn: true,
    providers: [],
    bridged: [
      { device: "office-mac", name: "Office iMac", passThrough: true, providers: [] },
      { device: "provider-only", name: "Lab Mac", passThrough: false, providers: [] },
    ],
  },
  ready: {
    passthrough: true,
    "via:office-mac:passthrough": true,
  },
  ...overrides,
});

test("hubPassThroughItems extracts direct and bridged pass-through entries and ignores provider-only bridges", () => {
  const items = hubPassThroughItems([sampleHub()]);
  assert.equal(items.length, 2);
  assert.deepEqual(items[0], {
    key: hubPassThroughKey("hub-mac"),
    hub: "hub-mac",
    hubName: "MacBook Pro Personal",
    on: true,
    ready: true,
    available: true,
  });
  assert.deepEqual(items[1], {
    key: hubPassThroughKey("hub-mac", "office-mac"),
    hub: "hub-mac",
    hubName: "MacBook Pro Personal",
    via: "office-mac",
    viaName: "Office iMac",
    on: true,
    ready: true,
    available: true,
  });
});

test("hubPassThroughState reports checking, available, off, offline, and gone without false positives", () => {
  const ready = [sampleHub()];
  assert.equal(hubPassThroughState([], false, "hub-mac"), "checking");
  assert.equal(hubPassThroughState(ready, true, "hub-mac"), "available");
  assert.equal(hubPassThroughState(ready, true, "hub-mac", "office-mac"), "available");
  assert.equal(hubPassThroughState(ready, true, "hub-mac", "provider-only"), "gone");
  assert.equal(hubPassThroughState([], true, "hub-mac"), "gone");

  const off = [sampleHub({ shares: { passThrough: true, passThroughOn: false, providers: [] } })];
  assert.equal(hubPassThroughState(off, true, "hub-mac"), "off");
  assert.equal(findHubPassThrough(off, "hub-mac")?.available, false);

  const linkDown = [sampleHub({ ready: { passthrough: false, "via:office-mac:passthrough": false } })];
  assert.equal(hubPassThroughState(linkDown, true, "hub-mac"), "offline");
  assert.equal(hubPassThroughState(linkDown, true, "hub-mac", "office-mac"), "offline");
  assert.equal(findHubPassThrough(linkDown, "hub-mac")?.available, false);
});

test("sameMeetingsOutput distinguishes direct, device, direct hub, and bridged hub routes", () => {
  assert.equal(sameMeetingsOutput({ kind: "direct" }, { kind: "direct" }), true);
  assert.equal(sameMeetingsOutput({ kind: "device", device: "a" }, { kind: "device", device: "a" }), true);
  assert.equal(sameMeetingsOutput({ kind: "device", device: "a" }, { kind: "hub", hub: "a" }), false);
  assert.equal(sameMeetingsOutput({ kind: "hub", hub: "h" }, { kind: "hub", hub: "h" }), true);
  assert.equal(sameMeetingsOutput({ kind: "hub", hub: "h" }, { kind: "hub", hub: "h", via: "v" }), false);
  assert.equal(sameMeetingsOutput({ kind: "hub", hub: "h", via: "v" }, { kind: "hub", hub: "h", via: "v" }), true);
});
