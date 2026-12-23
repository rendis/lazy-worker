import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { previewSystem } from "../bridge/preview/facts.ts";
import type { SystemFacts } from "../bridge/system.ts";
import { platformsDocument, platformsSummary } from "../../scripts/platforms-doc.mjs";
import { topics } from "./articles.ts";
import { waitBetween, waitOf, features, missing, onDevice, platforms, shared, works } from "./platforms.ts";

const has = (facts: SystemFacts, need: string): boolean =>
  need.startsWith("awake.") ? facts.awake[need.slice(6) as keyof SystemFacts["awake"]] : facts.can[need as keyof SystemFacts["can"]];

for (const system of ["macos", "windows", "linux"] as const) {
  const facts = previewSystem(system);

  test(`the preview of ${system} declares what platform/${system}/mod.rs does`, () => {
    const source = readFileSync(new URL(`../../src-tauri/src/platform/${system}/mod.rs`, import.meta.url), "utf8");
    const block = /capabilities: Capabilities \{([^}]*)\}/.exec(source)![1];
    // `meetings` alone, with no value, is decided on the device.
    const declared = [...block.matchAll(/^\s*(\w+)(?:: true)?,$/gm)].map(([, name]) => name.replace(/_(\w)/g, (_, letter: string) => letter.toUpperCase()));
    assert.deepEqual(Object.keys(facts.can).filter(name => facts.can[name as keyof SystemFacts["can"]]).sort(), declared.sort());
  });

  test(`the preview of ${system} keeps awake what platform/${system}/power.rs does`, () => {
    const source = readFileSync(new URL(`../../src-tauri/src/platform/${system}/power.rs`, import.meta.url), "utf8");
    const block = /fn supports\(&self\) -> KeepAwake \{\s*KeepAwake \{([^}]*)\}/.exec(source)![1];
    const declared = [...block.matchAll(/(\w+): true/g)].map(([, name]) => name.replace(/_(\w)/g, (_, letter: string) => letter.toUpperCase()));
    assert.deepEqual(Object.keys(facts.awake).filter(name => facts.awake[name as keyof SystemFacts["awake"]]).sort(), declared.sort());
  });

  test(`the table says of ${system} what it declares`, () => {
    const wrong = features.filter(feature => feature.needs && works((feature.sides?.controlled ?? feature)[system]) !== has(facts, feature.needs)).map(feature => feature.name);
    assert.deepEqual(wrong, []);
  });
}

test("the Mac has every feature, and a limit always says which", () => {
  assert.deepEqual(features.filter(feature => feature.macos !== "yes").map(feature => feature.name), []);
  const unexplained = features.filter(feature => !feature.note && [feature.windows, feature.linux].some(support => support === "part" || support === "no"));
  assert.deepEqual(unexplained.map(feature => feature.name), []);
});

test("a device that opens the connection itself controls no other like it, and a Mac and Ubuntu do everything on each other", () => {
  const facts = (id: (typeof platforms)[number]["id"]) => previewSystem(id);
  assert.deepEqual(platforms.filter(({ dials }) => dials).map(({ id }) => id), platforms.filter(({ id }) => !facts(id).can.remoteLogin).map(({ id }) => id));
  for (const feature of shared) {
    assert.equal(onDevice(feature, "windows", "windows"), "todo", feature.name);
    for (const [from, to] of [["macos", "linux"], ["linux", "macos"], ["linux", "linux"], ["macos", "macos"]] as const) assert.equal(onDevice(feature, from, to), "yes", feature.name);
  }
});

test("what is pending says how much work it is, and nothing else does", () => {
  const pending = features.filter(feature => platforms.some(({ id }) => feature[id] === "todo" || feature.sides?.controls[id] === "todo" || feature.sides?.controlled[id] === "todo"));
  assert.deepEqual(pending.filter(feature => !waitOf(feature)).map(feature => feature.name), []);
  // Controlling another Windows device is the limit of a feature that works.
  assert.deepEqual(features.filter(feature => feature.pending && !pending.includes(feature)).map(feature => feature.name), ["platformPairRow"]);
  assert.deepEqual(Object.keys(missing).filter(part => !features.some(feature => feature.pending === part)), []);
  for (const feature of shared) for (const from of platforms) for (const to of platforms) {
    assert.equal(waitBetween(feature, from.id, to.id) !== undefined, onDevice(feature, from.id, to.id) === "todo", feature.name);
    // Two that can meet never wait for the connection.
    if (waitBetween(feature, from.id, to.id) === "link") assert.equal(`${from.id} ${to.id}`, "windows windows");
  }
});

test("every tool has its features in the table", () => {
  const listed = new Set(features.map(feature => feature.topic));
  // The Quick launcher is one feature, listed with the app.
  assert.deepEqual(topics.filter(topic => topic.id !== "launcher" && !listed.has(topic.id)).map(topic => topic.id), []);
});

test("docs/platforms.md is the table of today", () => {
  const written = readFileSync(new URL("../../docs/platforms.md", import.meta.url), "utf8");
  assert.equal(written, platformsDocument(), "run npm run docs:platforms");
  assert.ok(readFileSync(new URL("../../README.md", import.meta.url), "utf8").includes(platformsSummary()), "run npm run docs:platforms");
});
