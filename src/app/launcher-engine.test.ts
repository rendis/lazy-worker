import assert from "node:assert/strict";
import { test } from "node:test";
import { defaultLauncherShortcut, type LauncherSnapshot } from "../bridge/desktop-types.ts";
import { formatShortcut, keyFromEventCode } from "../ui/shortcut.ts";
import {
  buildItems,
  emptyUsage,
  filterItems,
  groupBySection,
  parseQuery,
  recordUsage,
  type LauncherWords,
} from "./launcher-engine.ts";

const words: LauncherWords = {
  useHere: "Abrir aquí",
  closeMirror: "Cerrar espejo",
  openHere: "Abrir aquí",
  openThere: "Abrir allí",
  openOn: device => `Abrir en ${device}`,
  quit: "Cerrar",
  open: "Abrir",
  copy: "Copiar",
  turnOn: "Encender",
  turnOff: "Apagar",
  run: "Ejecutar",
  screen: "Pantalla",
  shell: "Shell",
  openWindow: "Abrir ventana",
  check: "Comprobar",
  record: "Grabar",
  pause: "Pausar",
  resume: "Reanudar",
  stop: "Detener",
  showWindow: "Mostrar ventana",
  openInApp: "Abrir en Lazy Worker",
  running: "Abierta",
  mirroredHere: "En ventana aquí",
  on: "Encendido",
  off: "Apagado",
  online: "Conectado",
  offline: "Sin conexión",
  ownPlan: "Tu plan",
  desktopApp: "App de escritorio",
  inTerminal: "En la terminal",
  viaDevice: name => `Vía ${name}`,
  thisMac: "Este dispositivo",
  keepAwake: "Mantener despierto",
  appearActive: "Parecer activo",
  sharedInternet: "Internet compartido",
  detectMeetings: "Detectar reuniones",
  quickStart: "Encender al abrir",
  recordMeeting: "Grabar una reunión",
  recordingLive: "Grabando",
  recordingPaused: "En pausa",
  thisDevice: "Este dispositivo",
  providerServer: "Proveedor",
  aiProvider: "Proveedor de IA",
  actionLocal: "Este dispositivo",
  read: "Leer",
  help: "Ayuda",
};

function sampleSnapshot(): LauncherSnapshot {
  return {
    look: "glass",
    refreshing: false,
    statuses: {
      caffeinate: { mode: "manual", supported: true, secondsLeft: null, elapsedSeconds: 300, error: null },
      activity: { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null },
      proxy: { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null },
      meetings: { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null },
    },
    quickStart: {
      activity: true,
      caffeinate: true,
      proxy: false,
      canStartSelected: true,
      canStopSelected: true,
    },
    meetings: {
      supported: true,
      floatingHidden: false,
      vaultUnlocked: true,
    },
    proxyApps: [
      { id: "claude-app", name: "Claude App", icon: "sparkles", custom: false, quickStart: false, route: { kind: "devicePlan", device: "mac-mini" } },
      { id: "claude-code", name: "Claude Code", icon: "sparkles", custom: false, quickStart: true, route: { kind: "provider", server: "p1" } },
      { id: "codex-code", name: "Codex Code", icon: "terminal", custom: false, quickStart: false, route: { kind: "plan" } },
    ],
    proxyInstalls: {
      claudeCode: true,
      claudeApp: true,
      codexCode: true,
      codexApp: false,
      claudeAppRunning: false,
      codexAppRunning: false,
    },
    providers: [
      { id: "p1", name: "Anthropic", template: "anthropic", icon: "claude", on: true, hasKey: true },
    ],
    localActions: [
      { id: "a1", name: "Clean Docker", description: "Prune stopped containers" },
    ],
    devices: [
      {
        id: "mac-mini",
        name: "Mac Mini",
        kind: "desktop",
        online: true,
        pinnedApps: ["com.microsoft.teams2"],
        loading: false,
        capabilities: ["applications", "useApplications", "actions", "screen"],
        shellActive: true,
        apps: [
          { bundleId: "com.microsoft.teams2", name: "Microsoft Teams", version: "24.1", open: true, badge: "2" },
          { bundleId: "com.apple.Safari", name: "Safari", version: "18.0", open: false },
        ],
        actions: [{ id: "ra1", name: "Restart Staging" }],
        remotePower: true,
        providers: [],
      },
      {
        id: "mac-work",
        name: "MacBook Trabajo",
        kind: "laptop",
        online: true,
        pinnedApps: [],
        loading: false,
        capabilities: ["applications", "useApplications"],
        shellActive: false,
        apps: [
          { bundleId: "com.microsoft.teams2", name: "Microsoft Teams", version: "24.1", open: false },
        ],
        actions: [],
        remotePower: false,
        providers: [],
      },
    ],
    mirrors: [],
  };
}

test("typing Teams lists Teams across all connected devices with explicit origin and inline actions", () => {
  const items = buildItems(sampleSnapshot(), words);
  const matches = filterItems(items, "Teams");
  assert.equal(matches.length, 2);
  assert.deepEqual(
    matches.map(m => m.item.origin),
    [
      { kind: "remote", label: "Mac Mini" },
      { kind: "remote", label: "MacBook Trabajo" },
    ],
  );
  // Open Teams on Mac Mini shows Mirror here, Open on Mac Mini, and Quit.
  assert.deepEqual(
    matches[0].actions.map(a => a.id),
    ["use-here", "open-there", "quit-there"],
  );
  assert.equal(matches[0].actions[1].label, "Abrir en Mac Mini");
  // Closed Teams on MacBook Trabajo shows Mirror here, Open on MacBook…, and Open in app deep link.
  assert.deepEqual(
    matches[1].actions.map(a => a.id),
    ["use-here", "open-there", "view-remote-app"],
  );
});

test("typing Claude distinguishes local 'This Mac' AI apps with deep-link Open in app routes", () => {
  const items = buildItems(sampleSnapshot(), words);
  const matches = filterItems(items, "Claude");
  assert.equal(matches[0].item.id, "ai:claude-code");
  assert.equal(matches[1].item.id, "ai:claude-app");
  assert.deepEqual(matches[0].item.origin, { kind: "local", label: "Este dispositivo" });
  assert.equal(matches[1].actions[0].label, "Abrir aquí");
  assert.deepEqual(matches[0].actions.map(a => a.id), ["open-ai", "copy-ai", "view-ai"]);
  assert.deepEqual(matches[0].actions[2].exec, { kind: "openInApp", route: "ai:claude-code" });
});

test("verb-only query 'abrir' or 'open' shows openable apps with open/use action ready", () => {
  const items = buildItems(sampleSnapshot(), words);
  for (const verb of ["abrir", "open"]) {
    const matches = filterItems(items, verb);
    assert.ok(matches.length >= 5, `expected openable items for '${verb}'`);
    const ids = matches.map(m => m.item.id);
    assert.ok(ids.includes("ai:claude-app"));
    assert.ok(ids.includes("remote-app:mac-mini:com.microsoft.teams2"));
    // Tools without an open intent (keep awake only turns on/off) are excluded from verb-only "abrir".
    assert.ok(!ids.includes("tool:caffeinate"));
  }
});

test("verb + target 'cerrar teams' promotes Quit as the default action", () => {
  const items = buildItems(sampleSnapshot(), words);
  const matches = filterItems(items, "cerrar teams");
  assert.equal(matches.length, 1);
  assert.equal(matches[0].item.id, "remote-app:mac-mini:com.microsoft.teams2");
  assert.equal(matches[0].actions[matches[0].defaultActionIndex].id, "quit-there");
});

test("verb + target 'copiar claude' promotes Copy as the default action", () => {
  const items = buildItems(sampleSnapshot(), words);
  const matches = filterItems(items, "copiar claude");
  assert.equal(matches.length, 1);
  assert.equal(matches[0].item.id, "ai:claude-code");
  assert.equal(matches[0].actions[matches[0].defaultActionIndex].id, "copy-ai");
});

test("verb 'apagar' only matches active tools/providers and promotes Turn off", () => {
  const items = buildItems(sampleSnapshot(), words);
  const matches = filterItems(items, "apagar");
  const ids = matches.map(m => m.item.id);
  assert.ok(ids.includes("tool:caffeinate"));
  assert.ok(ids.includes("provider:local:p1"));
  assert.ok(!ids.includes("tool:activity"));
  for (const m of matches) {
    assert.ok(m.actions[m.defaultActionIndex].intents.includes("off"));
  }
});

test("empty query shows live tools/providers first, then frequent items, then curated defaults", () => {
  const items = buildItems(sampleSnapshot(), words);
  const now = 1_700_000_000_000;
  let usage = emptyUsage();
  usage = recordUsage(usage, "action:local:a1", "run-action", "docker", now - 60_000);
  usage = recordUsage(usage, "action:local:a1", "run-action", "docker", now - 10_000);
  const matches = filterItems(items, "", 40, usage, now);
  assert.ok(matches.length > 0 && matches.length <= 12);
  assert.equal(matches[0].item.id, "tool:caffeinate");
  const freq = matches.find(m => m.item.id === "action:local:a1");
  assert.ok(freq, "expected frequently run local action in empty-query results");
  assert.equal(freq?.item.section, "frequent");
});

test("frecency learns preferred query prefix and safe preferred action per item", () => {
  const items = buildItems(sampleSnapshot(), words);
  const now = 1_700_000_000_000;
  let usage = emptyUsage();
  // User repeatedly picks Teams on MacBook Trabajo for "tea", and copies Claude Code.
  usage = recordUsage(usage, "remote-app:mac-work:com.microsoft.teams2", "use-here", "tea", now - 30_000);
  usage = recordUsage(usage, "remote-app:mac-work:com.microsoft.teams2", "use-here", "tea", now - 5_000);
  usage = recordUsage(usage, "ai:claude-code", "copy-ai", "claude", now - 20_000);
  usage = recordUsage(usage, "ai:claude-code", "copy-ai", "claude", now - 5_000);

  const teams = filterItems(items, "tea", 40, usage, now);
  assert.equal(teams[0].item.id, "remote-app:mac-work:com.microsoft.teams2");

  const claude = filterItems(items, "claude", 40, usage, now);
  assert.equal(claude[0].item.id, "ai:claude-code");
  assert.equal(claude[0].actions[claude[0].defaultActionIndex].id, "copy-ai");

  // Explicit verb overrides learned action preference.
  const explicitOpen = filterItems(items, "abrir claude", 40, usage, now);
  assert.equal(explicitOpen[0].actions[explicitOpen[0].defaultActionIndex].id, "open-ai");
});

test("parseQuery handles accent folding and prefix verbs", () => {
  const parsed = parseQuery("Ejecutar Docker");
  assert.deepEqual(parsed.intents, ["run"]);
  assert.deepEqual(parsed.terms, ["docker"]);
});

test("shortcut formatting and DOM keycode mapping match macOS expectations", () => {
  assert.equal(formatShortcut(defaultLauncherShortcut, "Espacio"), "⌥Espacio");
  assert.equal(formatShortcut({ enabled: true, alt: false, cmd: true, ctrl: false, shift: true, key: "space" }), "⇧⌘Space");
  assert.equal(keyFromEventCode("Space"), "space");
  assert.equal(keyFromEventCode("KeyK"), "k");
  assert.equal(keyFromEventCode("F12"), "f12");
  assert.equal(keyFromEventCode("CapsLock"), null);
});

test("the default action of a live row is never a destructive one", () => {
  const items = buildItems(sampleSnapshot(), words);
  const live = filterItems(items, "");
  assert.ok(live.length > 0);
  for (const m of live) assert.notEqual(m.actions[m.defaultActionIndex].tone, "danger", m.item.id);
  const target = filterItems(items, "mantener despierto");
  assert.notEqual(target[0].actions[target[0].defaultActionIndex].tone, "danger");
});

test("a provider row says what it is", () => {
  const items = buildItems(sampleSnapshot(), words);
  const provider = items.find(item => item.id === "provider:local:p1")!;
  assert.match(provider.subtitle, /^Proveedor de IA · /);
});

test("groupBySection keeps each section together", () => {
  const items = buildItems(sampleSnapshot(), words);
  const grouped = groupBySection(filterItems(items, ""));
  const seen: string[] = [];
  for (const m of grouped) if (seen[seen.length - 1] !== m.item.section) seen.push(m.item.section);
  assert.equal(new Set(seen).size, seen.length);
});

test("an article of Help is found by its title and opens Help at it", () => {
  const help = [{ id: "pair", title: "Emparejar un dispositivo", subtitle: "Un código de 6 dígitos", keywords: ["Permitir control"] }];
  const items = buildItems(sampleSnapshot(), words, [], help);
  assert.ok(!filterItems(items, "").some(match => match.item.section === "help"));
  const found = filterItems(items, "emparejar");
  const hit = found.find(match => match.item.id === "help:pair");
  assert.ok(hit);
  assert.deepEqual(hit.actions[hit.defaultActionIndex].exec, { kind: "openInApp", route: "help:pair" });
});
