import assert from "node:assert/strict";
import test from "node:test";
import { connectionSummary, groupApps, providerName, summaryState, wayOf } from "./proxy-groups.ts";
import type { ProxyApp } from "../bridge/desktop-types.ts";

const app = (id: string, name = id): ProxyApp => ({
  id, name, icon: "terminal", command: null, quickStart: false, route: { kind: "plan" },
  models: { opus: "", sonnet: "", haiku: "", model: "" },
} as ProxyApp);

test("built-in tools group by vendor and keep their order", () => {
  const groups = groupApps([app("claude-app"), app("claude-code"), app("codex-app"), app("codex-code")]);
  assert.deepEqual(groups.map(group => [group.key, group.apps.map(entry => entry.id)]),
    [["claude", ["claude-app", "claude-code"]], ["codex", ["codex-app", "codex-code"]]]);
  assert.deepEqual(groups.map(providerName), ["Claude", "Codex"]);
});

test("an added app is a provider of its own and keeps its name", () => {
  const groups = groupApps([app("claude-app"), app("mine", "My tool"), app("claude-code")]);
  assert.deepEqual(groups.map(group => group.key), ["claude", "mine"]);
  assert.deepEqual(groups[0].apps.map(entry => entry.id), ["claude-app", "claude-code"]);
  assert.equal(providerName(groups[1]), "My tool");
});

test("a provider with one way has one app", () => {
  assert.equal(groupApps([app("codex-code")])[0].apps.length, 1);
});

test("each way knows what it is", () => {
  assert.deepEqual(["claude-app", "claude-code", "x"].map(id => wayOf(app(id))), ["app", "code", "custom"]);
});

test("a card says its one connection, or how many when its ways differ", () => {
  const several = (count: number) => `${count} connections`;
  assert.equal(connectionSummary(["This device", "This device"], several), "This device");
  assert.equal(connectionSummary(["MacBook", "This device"], several), "2 connections");
  assert.equal(connectionSummary(["Office"], several), "Office");
  assert.equal(connectionSummary([], several), "");
});

test("the dot of a card is amber when any way is blocked, then green, then gray", () => {
  assert.equal(summaryState(["ok", "warning"]), "warning");
  assert.equal(summaryState(["none", "ok"]), "ok");
  assert.equal(summaryState(["none", "none"]), "none");
});
