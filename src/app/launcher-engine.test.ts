import assert from "node:assert/strict";
import { test } from "node:test";
import { defaultLauncherShortcut, type LauncherSnapshot } from "../bridge/desktop-types.ts";
import { formatShortcut, keyFromEvent, keyFromEventCode } from "../ui/shortcut.ts";
import {
  buildItems,
  emptyUsage,
  filterItems,
  groupBySection,
  isOpenAction,
  parseQuery,
  recordUsage,
  searchItems,
  shownActions,
  type LauncherWords,
} from "./launcher-engine.ts";

const words: LauncherWords = {
  useHere: "Abrir aquí",
  closeMirror: "Cerrar espejo",
  openHere: "Abrir aquí",
  openThere: "Abrir allí",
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
  keepAwakeFor30: "30 min",
  keepAwakeFor60: "1 h",
  appearActive: "Parecer activo",
  sharedInternet: "Internet compartido",
  detectMeetings: "Detectar reuniones",
  quickStart: "Encender al abrir",
  recordMeeting: "Grabar una reunión",
  recordingLive: "Grabando",
  recordingPaused: "En pausa",
  meetingDetected: "Reunión detectada en {app}",
  sameMeeting: "Es la misma",
  separateMeeting: "Separar",
  notNow: "Ahora no",
  recordNow: "Grabar ahora",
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
      claudeAppRouted: false,
      codexAppRouted: false,
      claudeAppManaged: false,
      codexAppManaged: false,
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

test("a terminal app of a device with Terminal off is still opened here first, so the search can say why it cannot", () => {
  const snapshot = sampleSnapshot();
  snapshot.devices[1].apps.push({ bundleId: "dev.warp.Warp-Stable", name: "Warp", version: "1", open: true, terminal: true });
  const [warp] = filterItems(buildItems(snapshot, words), "Warp");
  assert.equal(warp.actions[warp.defaultActionIndex].id, "use-here");
  // What happens only on the other device keeps the search open, which says it.
  assert.equal(warp.actions.find(action => action.id === "open-there")?.closes, false);
});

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
  // Open Teams on Mac Mini shows Open here, Open there, and Quit.
  assert.deepEqual(
    matches[0].actions.map(a => a.id),
    ["use-here", "open-there", "quit-there", "view-remote-app"],
  );
  assert.equal(matches[0].actions[1].label, "Abrir allí");
  // Closed Teams on MacBook Trabajo shows Open here, Open there, and Open in app deep link.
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

test("a shortcut keeps the letter of the keyboard, and on macOS its place", () => {
  // The keys of a French keyboard: the one that writes Q here writes A there, and the one of M writes a comma.
  assert.equal(keyFromEvent({ code: "KeyQ", key: "A" }, false), "a");
  assert.equal(keyFromEvent({ code: "Semicolon", key: "m" }, false), "m");
  assert.equal(keyFromEvent({ code: "KeyM", key: "," }, false), "comma");
  assert.equal(keyFromEvent({ code: "KeyM", key: "?" }, false), null);
  // A keyboard without Latin letters, and the keys that write none.
  assert.equal(keyFromEvent({ code: "KeyK", key: "л" }, false), "k");
  assert.equal(keyFromEvent({ code: "Space", key: " " }, false), "space");
  assert.equal(keyFromEvent({ code: "Digit1", key: "!" }, false), "1");
  assert.equal(keyFromEvent({ code: "KeyQ", key: "å" }, true), "q");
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
  const help = [{ id: "pair", title: "Emparejar un dispositivo", subtitle: "Un código de 6 dígitos", keywords: ["Que otro controle este"] }];
  const items = buildItems(sampleSnapshot(), words, [], help);
  assert.ok(!filterItems(items, "").some(match => match.item.section === "help"));
  const found = filterItems(items, "emparejar");
  const hit = found.find(match => match.item.id === "help:pair");
  assert.ok(hit);
  assert.deepEqual(hit.actions[hit.defaultActionIndex].exec, { kind: "openInApp", route: "help:pair" });
});

test("Keep awake offers one-press timed starts only while it is off", () => {
  const off = sampleSnapshot();
  off.statuses.caffeinate = { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null };
  const item = buildItems(off, words).find(entry => entry.id === "tool:caffeinate")!;
  assert.deepEqual(item.actions.map(action => action.id), ["turn-on", "turn-on-30", "turn-on-60", "open-tool"]);
  const timed = item.actions.filter(action => action.exec.kind === "startCaffeinateFor");
  assert.ok(timed.every(action => action.keepLabel === true));
  assert.deepEqual(timed.map(action => action.exec), [
    { kind: "startCaffeinateFor", seconds: 1800, name: "Mantener despierto" },
    { kind: "startCaffeinateFor", seconds: 3600, name: "Mantener despierto" },
  ]);
  // "encender" still promotes the plain Turn on, as it did before.
  const match = filterItems(buildItems(off, words), "encender mantener")[0];
  assert.equal(match.actions[match.defaultActionIndex].id, "turn-on");
  // Running, it offers Turn off and Open only.
  const running = buildItems(sampleSnapshot(), words).find(entry => entry.id === "tool:caffeinate")!;
  assert.deepEqual(running.actions.map(action => action.id), ["turn-off", "open-tool"]);
});

test("'See in Lazy Worker' is a key and an icon, never one of the pills of a row", () => {
  const items = buildItems(sampleSnapshot(), words);
  for (const item of items.filter(entry => entry.section !== "help")) {
    const open = item.actions.filter(isOpenAction);
    assert.ok(open.length <= 1, item.id);
    const shown = shownActions(item.actions);
    assert.ok(shown.length > 0, item.id);
    if (item.actions.length > 1) assert.ok(!shown.some(isOpenAction), item.id);
  }
  // A remote app with three actions (Use here, Open on, Quit) has it too.
  const teams = items.find(entry => entry.id.includes("com.microsoft.teams2") && entry.section === "remoteApps")!;
  assert.ok(teams.actions.length >= 4);
  assert.ok(teams.actions.some(isOpenAction));
  // What opens a place as its main job keeps its pill: Record has an intent, and an article of Help has only Read.
  const record = items.find(entry => entry.id === "meeting:record");
  if (record) assert.ok(shownActions(record.actions).some(action => action.id === "record-meeting"));
  const help = buildItems(sampleSnapshot(), words, [], [{ id: "pair", title: "Emparejar", subtitle: "", keywords: [] }]).find(entry => entry.id === "help:pair")!;
  assert.deepEqual(shownActions(help.actions).map(action => action.exec.kind), ["openInApp"]);
});

test("a mirrored remote app leads with Open here, which brings its window back, and closes only when asked", () => {
  const snap = sampleSnapshot();
  snap.mirrors = [{ deviceId: "mac-mini", bundleId: "com.microsoft.teams2" }];
  const matches = filterItems(buildItems(snap, words), "");
  const teams = matches.find(m => m.item.id === "remote-app:mac-mini:com.microsoft.teams2")!;
  assert.ok(teams);
  assert.deepEqual(teams.actions.map(action => action.id), ["use-here", "end-mirror", "open-there", "quit-there", "view-remote-app"]);
  assert.equal(teams.actions[teams.defaultActionIndex].id, "use-here");
  assert.equal(teams.actions[teams.defaultActionIndex].exec.kind, "useApp");
  assert.equal(teams.actions[1].tone, "secondary");
  for (const [query, expected] of [["teams", "use-here"], ["abrir teams", "use-here"], ["cerrar teams", "end-mirror"]] as const) {
    const match = filterItems(buildItems(snap, words), query).find(m => m.item.id === teams.item.id)!;
    assert.equal(match.actions[match.defaultActionIndex].id, expected, query);
  }
  // Open there led these rows before, so many people have it as their most used action.
  let usage = emptyUsage();
  for (let i = 0; i < 5; i++) usage = recordUsage(usage, teams.item.id, "open-there", "teams", Date.now());
  const chosen = (from: LauncherSnapshot, query: string) => {
    const match = searchItems(buildItems(from, words), query, 40, usage).matches.find(m => m.item.id === teams.item.id)!;
    return match.actions[match.defaultActionIndex].id;
  };
  for (const query of ["", "teams", "abrir teams"]) assert.equal(chosen(snap, query), "use-here", `used before: ${query}`);
  assert.equal(chosen(sampleSnapshot(), ""), "open-there", "with no window here, what the person uses still leads");
});

test("a destructive action still never leads, and nothing the launcher could not run was added", () => {
  const kinds = new Set(buildItems(sampleSnapshot(), words).flatMap(item => item.actions.map(action => action.exec.kind)));
  // `navigate` belongs to the rows that Cmd+K adds from the page, never to the engine.
  assert.ok(!kinds.has("navigate"));
  for (const match of filterItems(buildItems(sampleSnapshot(), words), "")) {
    assert.notEqual(match.actions[match.defaultActionIndex].tone, "danger", match.item.id);
  }
});

test("Board and screen queries override the last used action in either language", () => {
  const items = buildItems(sampleSnapshot(), words);
  const now = Date.now();
  for (const [query, previous, expected] of [
    ["Pizarra", "wb-screen", "openInApp"],
    ["pizarras", "wb-new", "openInApp"],
    ["boards", "wb-board", "openInApp"],
    ["board", "wb-new", "openInApp"],
    ["pizzarra", "wb-screen", "openInApp"],
    ["pizarra", "wb-new", "openInApp"],
    ["baord", "wb-new", "openInApp"],
    ["screen", "wb-new", "startWhiteboardScreen"],
    ["scre", "wb-new", "startWhiteboardScreen"],
    ["scren", "wb-new", "startWhiteboardScreen"],
    ["pantalla", "wb-new", "startWhiteboardScreen"],
    ["pantala", "wb-new", "startWhiteboardScreen"],
    ["anotar pantala", "wb-new", "startWhiteboardScreen"],
    ["anotar   pantalla", "wb-new", "startWhiteboardScreen"],
    ["annotate screen", "wb-in-app", "startWhiteboardScreen"],
  ] as const) {
    const usage = recordUsage(emptyUsage(), "tool:whiteboard", previous, query, now);
    const first = searchItems(items, query, 40, usage).matches[0];
    assert.equal(first.item.id, expected === "openInApp" ? "tool:whiteboard" : "tool:annotate-screen", query);
    assert.equal(first.actions.some(a => a.id === "wb-screen"), expected !== "openInApp");
    const exec = first.actions[first.defaultActionIndex].exec;
    assert.equal(exec.kind, expected, query);
    if (exec.kind === "openInApp") assert.equal(exec.route, "tool:whiteboard");
  }
});

test("Small typos work across names without changing device-specific screen actions", () => {
  const items = buildItems(sampleSnapshot(), words);
  assert.match(searchItems(items, "teasm").matches[0].item.title, /Teams/);
  const device = items.find(item => item.actions.some(a => a.id === "open-screen"))!;
  const matches = filterItems(items, "screen " + device.title);
  assert.equal(matches[0].item.id, device.id);
  assert.equal(matches[0].actions[matches[0].defaultActionIndex].id, "open-screen");
  assert.ok(!matches.some(m => m.item.id === "tool:annotate-screen"));
});

test("A near match does not displace an exact app name or let learned usage override screen", () => {
  const snapshot = sampleSnapshot();
  snapshot.devices[0].apps.push({ bundleId: "local.beard", name: "Beard", version: "1", open: false });
  const items = buildItems(snapshot, words);
  assert.equal(searchItems(items, "beard").matches[0].item.title, "Beard");
  const device = items.find(item => item.actions.some(a => a.id === "open-screen"))!;
  let usage = emptyUsage();
  for (let i = 0; i < 5; i++) usage = recordUsage(usage, device.id, "open-screen", "screen");
  assert.equal(filterItems(items, "screen", 1, usage)[0].item.id, "tool:annotate-screen");
});

test("An installed app whose name starts with the query comes before Annotate screen", () => {
  const snapshot = sampleSnapshot();
  snapshot.devices[0].apps.push({ bundleId: "com.edovia.screens", name: "Screens 5", version: "5", open: false });
  const items = buildItems(snapshot, words);
  // A misspelled word gives what the word it was taken for gives.
  for (const query of ["screen", "screens", "Screens 5", "scren"]) assert.equal(searchItems(items, query).matches[0].item.title, "Screens 5", query);
  // A longer request still means the drawing tool.
  for (const query of ["annotate screen", "anotate scren"]) assert.equal(searchItems(items, query).matches[0].item.id, "tool:annotate-screen", query);
});

test("Drawing is found by what people call it, in either language", () => {
  const items = buildItems(sampleSnapshot(), words);
  for (const query of ["lápiz", "lapiz", "pintar", "rayar", "resaltar", "plumón", "pencil", "paint", "highlighter", "lápiz pintar"]) {
    const found = filterItems(items, query).map(match => match.item.id);
    assert.ok(found.includes("tool:annotate-screen"), query);
    assert.ok(found.includes("tool:whiteboard"), query);
  }
});

test("Every tool is found by everyday words for what it does", () => {
  const items = buildItems(sampleSnapshot(), words);
  for (const [id, queries] of [
    ["tool:caffeinate", ["no dormir", "insomnia", "cafeína"]],
    ["tool:activity", ["ausente", "idle", "mover mouse"]],
    ["tool:proxy", ["red", "conexión", "network"]],
    ["tool:meetings", ["videollamadas", "zoom"]],
    ["meeting:record", ["transcripción", "micrófono", "voice"]],
  ] as const) {
    for (const query of queries) assert.ok(filterItems(items, query).some(match => match.item.id === id), query);
  }
});

test("Words are also separated by punctuation, and names keep theirs", () => {
  assert.deepEqual(parseQuery("lápiz/pintar").terms, ["lapiz", "pintar"]);
  assert.deepEqual(parseQuery("¿dibujar, anotar?").terms, ["dibujar", "anotar"]);
  assert.deepEqual(parseQuery("gpt-4 claude.ai 192.168.1.4").terms, ["gpt-4", "claude.ai", "192.168.1.4"]);
  const items = buildItems(sampleSnapshot(), words);
  for (const query of ["lapiz/pintar", "dibujar/anotar", "pencil, paint"]) {
    assert.ok(filterItems(items, query).some(match => match.item.id === "tool:annotate-screen"), query);
  }
  assert.deepEqual(filterItems(items, "/"), []);
});

test("A misspelled word is taken for the nearest one, and the search says which", () => {
  const items = buildItems(sampleSnapshot(), words);
  for (const [query, corrected, id] of [
    ["lapis", "lápiz", "tool:annotate-screen"],
    ["lappis", "lápiz", "tool:annotate-screen"],
    ["laips", "lápiz", "tool:annotate-screen"],
    ["lappis/pintar", "lápiz pintar", "tool:annotate-screen"],
    ["anotar pantaya", "anotar pantalla", "tool:annotate-screen"],
    ["pissara", "pizarra", "tool:whiteboard"],
    ["pencli", "pencil", "tool:annotate-screen"],
    ["trnascripsion", "transcripción", "meeting:record"],
    ["ensender mantener", "encender mantener", "tool:activity"],
  ] as const) {
    const found = searchItems(items, query);
    assert.deepEqual(found.corrected, [corrected], query);
    assert.ok(found.matches.some(match => match.item.id === id), query);
    assert.deepEqual(found.matches, filterItems(items, corrected), query);
  }
});

test("A word that the rows or the verbs have is searched as typed", () => {
  const items = buildItems(sampleSnapshot(), words);
  for (const query of ["", "/", "lapiz", "pant", "encender", "teams", "cerrar teams", "xyzwk", "lap", "gpt-9"]) {
    assert.deepEqual(searchItems(items, query), { matches: filterItems(items, query), corrected: [] }, query);
  }
});

test("A word is never taken for one of a sentence of Help", () => {
  const items = buildItems(sampleSnapshot(), words, [], [{ id: "pair", title: "Emparejar", subtitle: "Una vez por cada dispositivo", keywords: ["Abre la caja"] }]);
  assert.deepEqual(searchItems(items, "casa"), { matches: [], corrected: [] });
  assert.deepEqual(searchItems(items, "emparegar").corrected, ["emparejar"]);
});

test("Words that are equally near are all searched", () => {
  const items = buildItems(sampleSnapshot(), words);
  const found = searchItems(items, "activs");
  assert.ok(found.corrected.length > 1, String(found.corrected));
  for (const reading of found.corrected) {
    for (const match of filterItems(items, reading)) assert.ok(found.matches.some(other => other.item.id === match.item.id), reading);
  }
});

test("A guessed verb never makes a destructive action the one that Enter runs", () => {
  const items = buildItems(sampleSnapshot(), words);
  for (const [query, corrected] of [["apagr", "apaga"], ["serrar teams", "cerrar teams"]]) {
    const exact = filterItems(items, corrected);
    assert.ok(exact.some(match => match.actions[match.defaultActionIndex].tone === "danger"), corrected);
    const found = searchItems(items, query);
    assert.deepEqual(found.corrected, [corrected]);
    for (const match of found.matches) assert.notEqual(match.actions[match.defaultActionIndex].tone, "danger", `${query}: ${match.item.id}`);
  }
});

test("a recording that waits goes on from the launcher, and the question of a detected meeting is answered there", () => {
  const snapshot = sampleSnapshot();
  snapshot.meetings.recording = { id: "b", paused: false, seconds: 10, title: "Second", app: "zoom" };
  snapshot.meetings.held = [{ id: "a", paused: true, seconds: 60, title: "First", app: "teams" }];
  snapshot.meetings.prompt = { key: "zoom", app: "Zoom", browser: false, kind: "ask", holds: true, leftMs: 1000, totalMs: 5000 };
  const items = buildItems(snapshot, words);
  const held = items.find(item => item.id === "live:held:a");
  assert.deepEqual(held?.actions[0]?.exec, { kind: "resumeRecording", id: "a" });
  const prompt = items.find(item => item.id === "live:prompt");
  assert.equal(prompt?.title, "Reunión detectada en Zoom");
  assert.deepEqual(prompt?.actions.map(action => action.exec), [{ kind: "answerMeeting", record: true }, { kind: "answerMeeting", record: false }]);
});

test("The report of a problem or an idea is found by the words people use, and stays out of the overview", () => {
  const items = buildItems(sampleSnapshot(), words);
  for (const query of ["reportar", "bug", "falla", "sugerencia"]) {
    const found = filterItems(items, query)[0]?.item;
    assert.equal(found?.id, "report", query);
    assert.deepEqual(found?.actions[0]?.exec, { kind: "openInApp", route: "report" });
  }
  assert.ok(!filterItems(items, "").some(match => match.item.id === "report"));
});
