import assert from "node:assert/strict";
import { test } from "node:test";
import type { ProxyApp, ProviderServerState, SharedProviderServer } from "../bridge/desktop-types.ts";
import type { ProxyContext, ProxyState } from "./proxy-context.ts";
import { reasonWords, routeFromKey, routeKey } from "./proxy-route-keys.ts";
import { blocked, cardStatus, needsRestart, reopenable } from "./proxy-rules.ts";

function makeContext(overrides: Partial<ProxyState> = {}, servers: ProviderServerState[] = []): ProxyContext {
  const state: ProxyState = {
    settings: { role: "client", port: 8899, apps: [], remotePower: true, moved: false },
    running: false,
    startedAt: null,
    peers: 0,
    log: [],
    subject: null,
    pickerApp: null,
    installs: { claudeApp: true, claudeCode: true, codexApp: true, codexCode: true, claudeAppRunning: false, codexAppRunning: false, claudeAppRouted: false, codexAppRouted: false, claudeAppManaged: false, codexAppManaged: false },
    lost: [],
    reopening: null,
    reopenError: null,
    logScope: "all",
    logQuery: "",
    linksOpen: false,
    modalDirty: false,
    customEditing: false,
    copied: [],
    pairedDevices: [],
    shareCounts: { passThrough: 0, providers: {} },
    devicesLoaded: true,
    devicesAsked: true,
    deviceOnline: new Map(),
    sharedCache: new Map(),
    hubShares: [],
    hubsLoaded: true,
    linkStreams: { hubs: {}, devices: {}, limit: 10 },
    remotePending: new Set(),
    remoteNotes: new Map(),
    remoteModels: new Map(),
    tlsChecks: new Map(),
    tlsStale: new Set(),
    locked: undefined,
    ...overrides,
  };
  return {
    host: {
      translate: key => key,
      quickStartHint: () => "",
      openDeviceShare: () => {},
      update: () => {},
      saved: async () => {},
      fail: () => {},
      refreshIcons: () => {},
    },
    view: {} as ProxyContext["view"],
    providers: {
      servers: () => servers,
      template: () => ({ id: "openrouter", name: "OpenRouter", icon: "openrouter", needsKey: true } as ReturnType<ProxyContext["providers"]["template"]>),
      render: () => {},
    } as unknown as ProxyContext["providers"],
    state,
    calls: { render: () => {}, setModal: () => {}, setPicker: () => {} },
  };
}

const app = (overrides: Partial<ProxyApp>): ProxyApp => ({
  id: "claude-code",
  name: "Claude Code",
  icon: "claude",
  command: null,
  quickStart: false,
  route: { kind: "plan" },
  models: {},
  ...overrides,
});

const server = (overrides: Partial<ProviderServerState> = {}): ProviderServerState => ({
  id: "srv-1",
  name: "OpenRouter",
  template: "openrouter",
  icon: "openrouter",
  port: 8787,
  anthropicUrl: "https://openrouter.ai/api",
  responsesUrl: "https://openrouter.ai/api/v1",
  on: true,
  startedAt: 1,
  hasKey: true,
  quickStart: false,
  models: {},
  ...overrides,
});

const sharedServer = (overrides: Partial<SharedProviderServer> = {}): SharedProviderServer => ({
  id: "srv-1",
  name: "OpenRouter",
  template: "openrouter",
  icon: "openrouter",
  anthropic: true,
  responses: true,
  on: true,
  hasKey: true,
  models: {},
  ...overrides,
});

test("routeKey and routeFromKey round-trip every route kind and reject malformed keys", () => {
  const routes = [
    { kind: "plan" as const },
    { kind: "provider" as const, server: "srv-1" },
    { kind: "devicePlan" as const, device: "dev-1" },
    { kind: "deviceProvider" as const, device: "dev-1", server: "srv-1" },
    { kind: "hubPassThrough" as const, hub: "hub-1" },
    { kind: "hubPassThrough" as const, hub: "hub-1", via: "dev-2" },
    { kind: "hubProvider" as const, hub: "hub-1", server: "srv-1" },
    { kind: "hubProvider" as const, hub: "hub-1", via: "dev-2", server: "srv-1" },
  ];
  for (const route of routes) {
    assert.deepEqual(routeFromKey(routeKey(route)), route);
  }
  assert.equal(routeFromKey("unknown:foo"), undefined);
  assert.equal(routeFromKey("via:onlyhub"), undefined);
  assert.equal(routeFromKey("device:a:b:extra"), undefined);
});

test("reasonWords groups connection failure codes cleanly", () => {
  assert.equal(reasonWords("streamsFull"), "logReasonFull");
  assert.equal(reasonWords("hubStreamsFull"), "logReasonFull");
  assert.equal(reasonWords("notPermitted"), "logReasonControl");
  assert.equal(reasonWords("passThroughOff"), "logReasonOff");
  assert.equal(reasonWords("appNotRunning"), "logReasonApp");
  assert.equal(reasonWords("sshTimeout"), "logReasonLink");
});

test("blocked validates install, legacy {server} placeholder, remote lock, and local providers", () => {
  const uninstalled = makeContext({ installs: { claudeApp: false, claudeCode: false, codexApp: true, codexCode: true, claudeAppRunning: false, codexAppRunning: false, claudeAppRouted: false, codexAppRouted: false, claudeAppManaged: false, codexAppManaged: false } });
  assert.equal(blocked(uninstalled, app({ id: "claude-code" })), "proxyNotDetected");

  const customWithPlaceholder = app({ id: "custom-1", name: "My CLI", command: "tool --proxy {server}" });
  assert.equal(blocked(makeContext(), customWithPlaceholder), "proxyNamesServer");

  const locked = makeContext({ locked: "localOnly" });
  assert.equal(blocked(locked, app({ route: { kind: "provider", server: "srv-1" } })), "localOnly");
  assert.equal(blocked(locked, app({ route: { kind: "plan" } })), undefined);

  assert.equal(blocked(makeContext({}, []), app({ route: { kind: "provider", server: "srv-1" } })), "providerChoose");
  assert.equal(blocked(makeContext({}, [server({ on: false })]), app({ route: { kind: "provider", server: "srv-1" } })), "providerOff");
  assert.equal(blocked(makeContext({}, [server({ hasKey: false })]), app({ route: { kind: "provider", server: "srv-1" } })), "openNeedsKey");
  assert.equal(blocked(makeContext({}, [server({ anthropicUrl: null })]), app({ id: "claude-code", route: { kind: "provider", server: "srv-1" } })), "providerNoClaudeCode");
  assert.equal(blocked(makeContext({}, [server()]), app({ id: "claude-app", route: { kind: "provider", server: "srv-1" } })), "providerNeedsCode");
  assert.equal(blocked(makeContext({}, [server()]), app({ id: "claude-code", route: { kind: "provider", server: "srv-1" } })), undefined);
});

test("blocked evaluates devicePlan, deviceProvider, and hub routes", () => {
  const ctx = makeContext({
    pairedDevices: [{ id: "dev-1", name: "Studio", online: true } as ProxyState["pairedDevices"][number]],
    deviceOnline: new Map([["dev-1", true]]),
    sharedCache: new Map([["dev-1", { control: true, usePassThrough: true, passThrough: false, remotePower: true, servers: [sharedServer({ on: false })] }]]),
    hubShares: [{
      hub: "hub-1",
      name: "Office",
      shares: {
        passThrough: true,
        passThroughOn: true,
        providers: [sharedServer({ id: "srv-1", on: true })],
        bridged: [{ device: "dev-2", name: "Mini", passThrough: true, providers: [] }],
      },
    }],
  });

  assert.equal(blocked(ctx, app({ route: { kind: "devicePlan", device: "missing" } })), "routeDeviceGone");
  assert.equal(blocked(ctx, app({ route: { kind: "devicePlan", device: "dev-1" } })), "passThroughOffOn");
  assert.equal(blocked(ctx, app({ route: { kind: "deviceProvider", device: "dev-1", server: "srv-1" } })), "providerOffOn");
  assert.equal(blocked(ctx, app({ route: { kind: "hubPassThrough", hub: "hub-1" } })), undefined);
  assert.equal(blocked(ctx, app({ route: { kind: "hubPassThrough", hub: "hub-1", via: "dev-2" } })), undefined);
  assert.equal(blocked(ctx, app({ route: { kind: "hubPassThrough", hub: "hub-1", via: "missing" } })), "hubNotShared");
  assert.equal(blocked(ctx, app({ route: { kind: "hubProvider", hub: "hub-1", server: "srv-1" } })), undefined);
});

test("cardStatus prioritizes lost launches, stream limits, TLS inspection, and running apps", () => {
  const lostCtx = makeContext({ lost: [{ id: "l1", client: "claude-app", route: { kind: "plan" }, reason: "restartPortTaken" }] });
  assert.equal(cardStatus(lostCtx, app({ id: "claude-app" })).text, "statusPortTaken");

  const fullHubCtx = makeContext({
    hubShares: [{ hub: "hub-1", name: "Office", shares: { passThrough: true, passThroughOn: true, providers: [] } }],
    linkStreams: { hubs: { "hub-1": 10 }, devices: {}, limit: 10 },
  });
  const hubStatus = cardStatus(fullHubCtx, app({ route: { kind: "hubPassThrough", hub: "hub-1" } }));
  assert.equal(hubStatus.warning, true);
  assert.equal(hubStatus.text, "streamsFull");

  const runningCtx = makeContext({
    installs: { claudeApp: true, claudeCode: true, codexApp: true, codexCode: true, claudeAppRunning: true, codexAppRunning: false, claudeAppRouted: false, codexAppRouted: false, claudeAppManaged: true, codexAppManaged: false },
  });
  const runningStatus = cardStatus(runningCtx, app({ id: "claude-app" }));
  assert.equal(runningStatus.running, true);
  assert.equal(runningStatus.managed, true);
  assert.equal(runningStatus.text, "statusManagedByApp");

  const externalDirectCtx = makeContext({
    installs: { claudeApp: true, claudeCode: true, codexApp: true, codexCode: true, claudeAppRunning: true, codexAppRunning: false, claudeAppRouted: false, codexAppRouted: false, claudeAppManaged: false, codexAppManaged: false },
  });
  const externalDirectStatus = cardStatus(externalDirectCtx, app({ id: "claude-app" }));
  assert.equal(externalDirectStatus.running, true);
  assert.equal(externalDirectStatus.external, true);
  assert.equal(externalDirectStatus.text, "statusOpenedOutside");
});

test("a desktop app that runs without its connection offers Close and reopen; one that runs through it, or direct, does not", () => {
  const running = { claudeApp: true, claudeCode: true, codexApp: true, codexCode: true, claudeAppRunning: true, codexAppRunning: false };
  const through = app({ id: "claude-app", route: { kind: "devicePlan", device: "dev-1" } });
  const open = makeContext({
    installs: { ...running, claudeAppRouted: false, codexAppRouted: false, claudeAppManaged: false, codexAppManaged: false },
    pairedDevices: [{ id: "dev-1" }] as ProxyState["pairedDevices"],
    sharedCache: new Map([["dev-1", { servers: [], passThrough: true, control: true }]]) as unknown as ProxyState["sharedCache"],
  });
  assert.equal(needsRestart(open, through), true);
  assert.equal(reopenable(open, through), true);
  const status = cardStatus(open, through);
  assert.equal(status.text, "statusExternalNoRoute");
  assert.equal(status.warning, true);
  // Already opened through that connection: nothing to restart.
  const routed = makeContext({ ...open.state, installs: { ...running, claudeAppRouted: true, codexAppRouted: false, claudeAppManaged: true, codexAppManaged: false } });
  assert.equal(needsRestart(routed, through), false);
  assert.equal(cardStatus(routed, through).text, "statusManagedByApp");
  // This device is the connection: the app runs as it is.
  assert.equal(needsRestart(open, app({ id: "claude-app", route: { kind: "plan" } })), false);
  // A terminal tool opens as many times as asked, and an app that is not running has nothing to close.
  assert.equal(needsRestart(open, app({ id: "claude-code", route: { kind: "devicePlan", device: "dev-1" } })), false);
  assert.equal(needsRestart(makeContext({ pairedDevices: open.state.pairedDevices, sharedCache: open.state.sharedCache }), through), false);
});
