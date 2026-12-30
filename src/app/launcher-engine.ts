import {
  builtInClient,
  type LauncherCachedApp,
  type LauncherDevice,
  type LauncherSnapshot,
} from "../bridge/desktop-types";
import { system } from "../bridge/system";
import type { ToolId } from "../bridge/tools";
import { nearestWords } from "./spelling";

export type LauncherSection =
  | "live"
  | "frequent"
  | "remoteApps"
  | "aiApps"
  | "tools"
  | "actions"
  | "devices"
  | "providers"
  | "meetings"
  | "help"
  /** The places of the panel that Cmd+K finds by their words: a view, a setting, a control. */
  | "places";

export type LauncherItemUsage = {
  count: number;
  lastUsed: number;
  actions: Record<string, number>;
};

export type LauncherQueryUsage = {
  itemId: string;
  count: number;
  lastUsed: number;
};

export type LauncherUsage = {
  items: Record<string, LauncherItemUsage>;
  queries: Record<string, LauncherQueryUsage>;
};

export function emptyUsage(): LauncherUsage {
  return { items: {}, queries: {} };
}

/** Records an executed launcher item + action + optional query prefix for future frecency ranking. */
export function recordUsage(
  usage: LauncherUsage,
  itemId: string,
  actionId: string,
  query: string,
  now = Date.now(),
): LauncherUsage {
  const prev = usage.items[itemId];
  const nextItems: Record<string, LauncherItemUsage> = {
    ...usage.items,
    [itemId]: {
      count: (prev?.count ?? 0) + 1,
      lastUsed: now,
      actions: {
        ...(prev?.actions ?? {}),
        [actionId]: ((prev?.actions?.[actionId]) ?? 0) + 1,
      },
    },
  };
  // Keep usage history bounded so storage stays tiny.
  const itemEntries = Object.entries(nextItems);
  if (itemEntries.length > 160) {
    itemEntries.sort((a, b) => b[1].lastUsed - a[1].lastUsed);
    for (const [staleId] of itemEntries.slice(160)) delete nextItems[staleId];
  }

  const nextQueries: Record<string, LauncherQueryUsage> = { ...usage.queries };
  const normQuery = normalize(query);
  if (normQuery.length >= 2 && normQuery.length <= 24) {
    const existing = nextQueries[normQuery];
    nextQueries[normQuery] = existing && existing.itemId === itemId
      ? { itemId, count: existing.count + 1, lastUsed: now }
      : { itemId, count: 1, lastUsed: now };
    const queryEntries = Object.entries(nextQueries);
    if (queryEntries.length > 80) {
      queryEntries.sort((a, b) => b[1].lastUsed - a[1].lastUsed);
      for (const [staleQ] of queryEntries.slice(80)) delete nextQueries[staleQ];
    }
  }

  return { items: nextItems, queries: nextQueries };
}

function recencyWeight(lastUsed: number, now: number): number {
  const ageMs = Math.max(0, now - lastUsed);
  const hour = 3_600_000;
  if (ageMs < hour) return 85;
  if (ageMs < 24 * hour) return 55;
  if (ageMs < 7 * 24 * hour) return 32;
  if (ageMs < 30 * 24 * hour) return 14;
  return 5;
}

export function frecencyBoost(entry: LauncherItemUsage | undefined, now = Date.now()): number {
  if (!entry || entry.count <= 0) return 0;
  return Math.round(recencyWeight(entry.lastUsed, now) * Math.min(3.2, 1 + Math.log2(entry.count)));
}

function queryPreferenceBoost(
  usage: LauncherUsage | undefined,
  normQuery: string,
  itemId: string,
  now: number,
): number {
  if (!usage || normQuery.length < 2) return 0;
  let best = 0;
  const exact = usage.queries[normQuery];
  if (exact && exact.itemId === itemId) {
    best = Math.round((recencyWeight(exact.lastUsed, now) / 85) * 140 * Math.min(1.5, 1 + Math.log2(exact.count) * 0.25));
  }
  for (const [savedQuery, entry] of Object.entries(usage.queries)) {
    if (entry.itemId !== itemId || savedQuery === normQuery) continue;
    if (savedQuery.startsWith(normQuery) || normQuery.startsWith(savedQuery)) {
      const score = Math.round((recencyWeight(entry.lastUsed, now) / 85) * 80);
      if (score > best) best = score;
    }
  }
  return best;
}

/** The action Enter runs by default: the first one that is not destructive or opted out, so Close/Turn off/Quit are never the default. */
export function safeActionIndex(actions: readonly LauncherItemAction[]): number {
  const index = actions.findIndex(action => action.tone !== "danger" && !action.noDefault);
  return index === -1 ? 0 : index;
}

/**
 * The secondary action of a row: "See in Lazy Worker", which opens the place of the thing in the panel. A row shows
 * only its own actions; this one is a key (Cmd+Enter) and an icon on the selected row, never a pill of every row.
 * An action that opens a place as its main job (Record, Read) has an intent and stays a pill.
 */
export function isOpenAction(action: LauncherItemAction): boolean {
  return action.exec.kind === "openInApp" && action.intents.length === 0;
}

/** The actions a row shows as pills, in order: all of them, except the open action when the row has others. */
export function shownActions(actions: readonly LauncherItemAction[]): LauncherItemAction[] {
  const others = actions.filter(action => !isOpenAction(action));
  return others.length > 0 ? others : [...actions];
}

/** Groups the matches by section, in the order each section first appears, so a heading shows once. */
export function groupBySection(matches: readonly LauncherMatch[]): LauncherMatch[] {
  const order: LauncherSection[] = [];
  for (const match of matches) if (!order.includes(match.item.section)) order.push(match.item.section);
  return order.flatMap(section => matches.filter(match => match.item.section === section));
}

function preferredActionIndex(
  item: LauncherItem,
  usage: LauncherUsage | undefined,
): number {
  const safe = safeActionIndex(item.actions);
  const counts = usage?.items[item.id]?.actions;
  if (!counts || item.actions.length <= 1) return safe;
  let bestIdx = safe;
  let bestCount = counts[item.actions[safe].id] ?? 0;
  for (let i = 0; i < item.actions.length; i++) {
    if (i === safe) continue;
    const act = item.actions[i];
    // Never auto-promote destructive actions (Quit/Turn off), opted-out defaults, or plain "Open in app" links above primary actions.
    if (act.tone === "danger" || act.noDefault || act.exec.kind === "openInApp") continue;
    const count = counts[act.id] ?? 0;
    if (count >= 2 && count > bestCount) {
      bestCount = count;
      bestIdx = i;
    }
  }
  return bestIdx;
}

export type VerbIntent =
  | "open"
  | "use"
  | "quit"
  | "copy"
  | "on"
  | "off"
  | "run"
  | "record"
  | "screen"
  | "shell"
  | "check";

export type LauncherExec =
  | { kind: "useApp"; deviceId: string; bundleId: string; appName: string; deviceName: string }
  | { kind: "endMirror"; deviceId: string; bundleId: string; appName: string }
  | { kind: "openRemoteApp"; deviceId: string; bundleId: string; appName: string; deviceName: string }
  | { kind: "quitRemoteApp"; deviceId: string; bundleId: string; appName: string; deviceName: string }
  | { kind: "launchAiApp"; id: string; withProvider: boolean; name: string }
  | { kind: "copyAiCommand"; id: string; name: string }
  | { kind: "setTool"; tool: ToolId; active: boolean; name: string }
  | { kind: "startCaffeinateFor"; seconds: number; name: string }
  | { kind: "startSelected" }
  | { kind: "stopSelected" }
  | { kind: "setProvider"; id: string; active: boolean; name: string; deviceId?: string; deviceName?: string }
  | { kind: "setRemotePassThrough"; deviceId: string; active: boolean; deviceName: string }
  | { kind: "runAction"; id: string; name: string; deviceId?: string; deviceName?: string }
  | { kind: "openScreen"; deviceId: string; deviceName: string }
  | { kind: "openShell"; deviceId: string; deviceName: string }
  | { kind: "openDeviceWindow"; deviceId: string; deviceName: string }
  | { kind: "checkDevice"; deviceId: string; deviceName: string }
  | { kind: "pauseRecording"; paused: boolean }
  | { kind: "resumeRecording"; id: string }
  | { kind: "answerMeeting"; record: boolean }
  | { kind: "stopRecording" }
  | { kind: "showMeetingWindow" }
  | { kind: "openMeeting"; id: string }
  | { kind: "startWhiteboardScreen" }
  | { kind: "openWhiteboardBoard" }
  | { kind: "newWhiteboardBoard" }
  | { kind: "openInApp"; route: string }
  /** A place of the panel itself (Cmd+K only): the panel opens it, nothing leaves the window. */
  | { kind: "navigate"; open: () => void };

export type LauncherItemAction = {
  id: string;
  label: string;
  glyph: string;
  intents: readonly VerbIntent[];
  tone?: "primary" | "secondary" | "danger";
  /** True when Enter should skip this action as default even though it is not destructive (e.g. closing a mirror window). */
  noDefault?: boolean;
  /** True when the label must stay visible even while another pill is active (e.g. "30 min" / "1 h" sharing one icon). */
  keepLabel?: boolean;
  /** Whether executing this action closes the launcher right away (vs keeping it open briefly for feedback). */
  closes: boolean;
  /** Whether closing should return focus to the previously active app (false when opening another window/app). */
  restoresFocus: boolean;
  exec: LauncherExec;
};

export type LauncherOrigin = {
  kind: "local" | "remote";
  label: string;
};

export type LauncherItem = {
  id: string;
  section: LauncherSection;
  title: string;
  subtitle: string;
  /** Where the item runs or lives so local ("This Mac") and remote ("Mac Mini") are unmistakable at a glance. */
  origin: LauncherOrigin;
  glyph: string;
  brand?: string;
  iconPath?: string;
  iconRef?: { deviceId: string; bundleId: string; version: string };
  badge?: string;
  statusDot?: "on" | "recording" | "pending";
  /** Extra searchable aliases (both EN and ES terms, device name, bundle id, etc.). */
  keywords: string[];
  /** Base priority for sorting when scores tie (higher = earlier). */
  priority: number;
  /** Whether this item belongs in the curated empty-query overview. */
  featured?: boolean;
  actions: LauncherItemAction[];
};

export type LauncherMatch = {
  item: LauncherItem;
  /** Actions reordered/highlighted for the current query; index 0 is the default Enter action. */
  actions: LauncherItemAction[];
  /** Index of the initially highlighted action pill. */
  defaultActionIndex: number;
  score: number;
};

export type MeetingHit = {
  id: string;
  title: string;
  subtitle: string;
};

/** An article of Help, found by its words: it opens in the panel. */
export type HelpHit = {
  id: string;
  title: string;
  subtitle: string;
  keywords: string[];
};

export type LauncherWords = {
  useHere: string;
  closeMirror: string;
  openHere: string;
  openThere: string;
  quit: string;
  open: string;
  copy: string;
  turnOn: string;
  turnOff: string;
  run: string;
  screen: string;
  shell: string;
  openWindow: string;
  check: string;
  record: string;
  pause: string;
  resume: string;
  stop: string;
  showWindow: string;
  openInApp: string;
  // Status & subtitles
  running: string;
  mirroredHere: string;
  on: string;
  off: string;
  online: string;
  offline: string;
  ownPlan: string;
  desktopApp: string;
  inTerminal: string;
  viaDevice: (name: string) => string;
  thisMac: string;
  // Tool & item names
  keepAwake: string;
  /** Turn Keep awake on for a set time, beside Turn on: "30 min", "1 h". */
  keepAwakeFor30: string;
  keepAwakeFor60: string;
  appearActive: string;
  sharedInternet: string;
  detectMeetings: string;
  quickStart: string;
  recordMeeting: string;
  recordingLive: string;
  recordingPaused: string;
  meetingDetected: string;
  sameMeeting: string;
  separateMeeting: string;
  notNow: string;
  recordNow: string;
  thisDevice: string;
  providerServer: string;
  /** What a provider is, shown beside its state: "AI provider". */
  aiProvider: string;
  actionLocal: string;
  /** The action of an article of Help: "Read". */
  read: string;
  /** Where an article lives: "Help". */
  help: string;
  report?: string;
  reportAbout?: string;
  whiteboard?: string;
  boardLibrary?: string;
  annotateScreen?: string;
  openBoard?: string;
  newBoard?: string;
  whiteboardDesc?: string;
  annotationDesc?: string;
  drawAction?: string;
};

export function normalize(text: string): string {
  return text
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .trim();
}

const VERB_MAP: Readonly<Record<string, readonly VerbIntent[]>> = {
  abrir: ["open", "use"],
  abre: ["open", "use"],
  open: ["open", "use"],
  launch: ["open", "use"],
  lanzar: ["open", "use"],
  lanza: ["open", "use"],
  usar: ["use"],
  usa: ["use"],
  use: ["use"],
  mirror: ["use"],
  espejo: ["use"],
  ventana: ["use", "open"],
  window: ["use", "open"],
  cerrar: ["quit"],
  cierra: ["quit"],
  quit: ["quit"],
  close: ["quit"],
  salir: ["quit"],
  matar: ["quit"],
  copiar: ["copy"],
  copia: ["copy"],
  copy: ["copy"],
  comando: ["copy"],
  command: ["copy"],
  encender: ["on"],
  enciende: ["on"],
  prender: ["on"],
  activar: ["on"],
  on: ["on"],
  start: ["on", "open"],
  apagar: ["off"],
  apaga: ["off"],
  desactivar: ["off"],
  detener: ["off"],
  parar: ["off"],
  off: ["off"],
  stop: ["off"],
  ejecutar: ["run"],
  ejecuta: ["run"],
  correr: ["run"],
  corre: ["run"],
  run: ["run"],
  grabar: ["record"],
  graba: ["record"],
  record: ["record"],
  pantalla: ["screen"],
  screen: ["screen"],
  vnc: ["screen"],
  shell: ["shell"],
  ssh: ["shell"],
  comprobar: ["check"],
  check: ["check"],
};

const VERB_WORDS = Object.keys(VERB_MAP);

/**
 * What separates two words. Dots, hyphens, underscores and colons stay inside a word: names such as "gpt-4",
 * "claude.ai" or "192.168.1.4" are typed whole.
 */
const SEPARATORS = /[\s/\\,;|()[\]{}"'¿?¡!]+/;

function matchVerbToken(token: string): readonly VerbIntent[] | undefined {
  if (!token) return undefined;
  const exact = VERB_MAP[token];
  if (exact) return exact;
  // Prefix match for verbs of at least 3 chars (e.g. "abr" -> abrir, "encend" -> encender, "copi" -> copiar).
  if (token.length >= 3) {
    for (const word of VERB_WORDS) {
      if (word.startsWith(token)) return VERB_MAP[word];
    }
  }
  return undefined;
}

export type ParsedQuery = {
  raw: string;
  intents: VerbIntent[];
  /** Tokens that were NOT purely consumed as leading/trailing verbs. */
  terms: string[];
  /** All tokens including verb words (used when a verb word is also part of a title, e.g. "OpenCode" or "Screen"). */
  allTokens: string[];
};

export function parseQuery(query: string): ParsedQuery {
  const raw = normalize(query);
  if (!raw) return { raw: "", intents: [], terms: [], allTokens: [] };
  const tokens = raw.split(SEPARATORS).filter(Boolean);
  const intents: VerbIntent[] = [];
  const terms: string[] = [];

  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    const matched = matchVerbToken(token);
    if (matched && (i === 0 || tokens.length === 1 || (i === tokens.length - 1 && terms.length > 0))) {
      for (const intent of matched) {
        if (!intents.includes(intent)) intents.push(intent);
      }
    } else {
      terms.push(token);
    }
  }

  return { raw, intents, terms, allTokens: tokens };
}

function routeSummary(
  route: LauncherSnapshot["proxyApps"][number]["route"],
  snapshot: LauncherSnapshot,
  w: LauncherWords,
): string {
  switch (route.kind) {
    case "plan":
      return w.ownPlan;
    case "provider": {
      const server = snapshot.providers.find(p => p.id === route.server);
      return server ? server.name : w.providerServer;
    }
    case "devicePlan": {
      const dev = snapshot.devices.find(d => d.id === route.device);
      return dev ? w.viaDevice(dev.name) : w.sharedInternet;
    }
    case "deviceProvider": {
      const dev = snapshot.devices.find(d => d.id === route.device);
      const srv = dev?.providers.find(p => p.id === route.server);
      if (srv && dev) return `${srv.name} · ${dev.name}`;
      return dev ? w.viaDevice(dev.name) : w.providerServer;
    }
    case "hubPassThrough":
      return route.via ? w.viaDevice(route.via) : w.sharedInternet;
    case "hubProvider":
      return route.via ? w.viaDevice(route.via) : w.providerServer;
  }
}

function remoteAppActions(
  device: LauncherDevice,
  app: LauncherCachedApp,
  mirrored: boolean,
  w: LauncherWords,
): LauncherItemAction[] {
  const actions: LauncherItemAction[] = [];
  // A terminal app needs Terminal there too. It keeps the action, so choosing it says so: without it, Return would open
  // the app only on the other device, with nothing to see here.
  const canMirror = system.can.deviceWindows && device.capabilities.includes("useApplications");
  const canOpen = device.capabilities.includes("applications") || device.capabilities.includes("useApplications");

  // An application already in a window here has it too: the same request brings that window back, minimized or not.
  if (mirrored || canMirror) {
    actions.push({
      id: "use-here",
      label: w.useHere,
      glyph: "app-window",
      // "Open Teams" means the window that is already here, not the application there.
      intents: mirrored ? ["open", "use"] : ["use", "open"],
      tone: "primary",
      closes: true,
      restoresFocus: false,
      exec: { kind: "useApp", deviceId: device.id, bundleId: app.bundleId, appName: app.name, deviceName: device.name },
    });
  }

  // Before Quit, so that "close Teams" closes the window here and not the application there.
  if (mirrored) {
    actions.push({
      id: "end-mirror",
      label: w.closeMirror,
      glyph: "x",
      intents: ["quit", "off"],
      tone: "secondary",
      noDefault: true,
      closes: false,
      restoresFocus: false,
      exec: { kind: "endMirror", deviceId: device.id, bundleId: app.bundleId, appName: app.name },
    });
  }

  if (canOpen) {
    actions.push({
      id: "open-there",
      label: w.openThere,
      glyph: "external-link",
      intents: ["open"],
      tone: actions.length === 0 ? "primary" : "secondary",
      // Past use never puts it before the window that is already here.
      noDefault: mirrored,
      // It opens where nobody here sees it, so the search stays to say that it did.
      closes: false,
      restoresFocus: false,
      exec: { kind: "openRemoteApp", deviceId: device.id, bundleId: app.bundleId, appName: app.name, deviceName: device.name },
    });
  }

  if (app.open && canOpen) {
    actions.push({
      id: "quit-there",
      label: w.quit,
      glyph: "power",
      intents: ["quit", "off"],
      tone: "danger",
      closes: false,
      restoresFocus: false,
      exec: { kind: "quitRemoteApp", deviceId: device.id, bundleId: app.bundleId, appName: app.name, deviceName: device.name },
    });
  }

  // "See in Lazy Worker" is a key and an icon, not a pill, so every app has it.
  if (actions.length > 0) {
    actions.push({
      id: "view-remote-app",
      label: w.openInApp,
      glyph: "arrow-up-right",
      intents: [],
      tone: "secondary",
      closes: true,
      restoresFocus: false,
      exec: { kind: "openInApp", route: `remote-app:${device.id}:${app.bundleId}` },
    });
  }

  return actions;
}

export function buildItems(
  snapshot: LauncherSnapshot,
  w: LauncherWords,
  meetings: readonly MeetingHit[] = [],
  help: readonly HelpHit[] = [],
): LauncherItem[] {
  const items: LauncherItem[] = [];
  const mirrorSet = new Set(snapshot.mirrors.map(m => `${m.deviceId}:${m.bundleId}`));

  // 1. Live recording controls (always top priority when active).
  const rec = snapshot.meetings.recording;
  if (rec) {
    const actions: LauncherItemAction[] = [
      {
        id: rec.paused ? "resume-rec" : "pause-rec",
        label: rec.paused ? w.resume : w.pause,
        glyph: rec.paused ? "play" : "pause",
        intents: rec.paused ? ["on", "record"] : ["off"],
        tone: "primary",
        closes: false,
        restoresFocus: false,
        exec: { kind: "pauseRecording", paused: !rec.paused },
      },
      {
        id: "stop-rec",
        label: w.stop,
        glyph: "square",
        intents: ["off", "quit"],
        tone: "danger",
        closes: false,
        restoresFocus: false,
        exec: { kind: "stopRecording" },
      },
    ];
    if (snapshot.meetings.floatingHidden) {
      actions.push({
        id: "show-float",
        label: w.showWindow,
        glyph: "app-window",
        intents: ["open"],
        tone: "secondary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "showMeetingWindow" },
      });
    } else {
      actions.push({
        id: "open-rec",
        label: w.openInApp,
        glyph: "arrow-up-right",
        intents: ["open"],
        tone: "secondary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "openMeeting", id: rec.id },
      });
    }
    items.push({
      id: `live:recording:${rec.id}`,
      section: "live",
      title: rec.title || w.recordingLive,
      subtitle: rec.paused ? w.recordingPaused : rec.app ? `${w.recordingLive} · ${rec.app}` : w.recordingLive,
      origin: { kind: "local", label: w.thisMac },
      glyph: "mic",
      statusDot: "recording",
      keywords: ["meeting", "reunión", "grabar", "record", "recording", "grabación", rec.app ?? ""],
      priority: 1000,
      featured: true,
      actions,
    });
  }

  // The recordings that wait: this one goes on, and the one that runs waits instead.
  for (const other of snapshot.meetings.held ?? []) {
    items.push({
      id: `live:held:${other.id}`,
      section: "live",
      title: other.title || w.recordingPaused,
      subtitle: w.recordingPaused,
      origin: { kind: "local", label: w.thisMac },
      glyph: "pause",
      keywords: ["meeting", "reunión", "grabar", "record", "recording", "grabación", "pausa", "paused", other.app ?? ""],
      priority: 990,
      actions: [{
        id: "resume-held", label: w.resume, glyph: "play", intents: ["on", "record"], tone: "primary", closes: false, restoresFocus: false,
        exec: { kind: "resumeRecording", id: other.id },
      }],
    });
  }

  // The question of the meeting card.
  const prompt = snapshot.meetings.prompt;
  if (prompt) {
    const separate = prompt.kind === "separate";
    items.push({
      id: "live:prompt",
      section: "live",
      title: w.meetingDetected.replace("{app}", prompt.app),
      subtitle: separate ? w.separateMeeting : w.recordMeeting,
      origin: { kind: "local", label: w.thisMac },
      glyph: "radio",
      keywords: ["meeting", "reunión", "grabar", "record", prompt.app],
      priority: 1010,
      featured: true,
      actions: [
        { id: "answer-yes", label: separate ? w.separateMeeting : w.recordNow, glyph: separate ? "split" : "mic", intents: ["on", "record"], tone: "primary", closes: false, restoresFocus: false, exec: { kind: "answerMeeting", record: true } },
        { id: "answer-no", label: separate ? w.sameMeeting : w.notNow, glyph: "x", intents: ["off"], tone: "secondary", closes: false, restoresFocus: false, exec: { kind: "answerMeeting", record: false } },
      ],
    });
  }

  // 2. AI Apps (Claude App, Claude Code, Codex App, Codex Code, custom clients).
  for (const app of snapshot.proxyApps) {
    const builtIn = builtInClient(app.id);
    const isDesktop = builtIn?.app ?? false;
    const isRunning =
      (app.id === "claude-app" && snapshot.proxyInstalls.claudeAppRunning) ||
      (app.id === "codex-app" && snapshot.proxyInstalls.codexAppRunning);
    const isProviderRoute =
      app.route.kind === "provider" ||
      app.route.kind === "deviceProvider" ||
      app.route.kind === "hubProvider";
    const routeText = routeSummary(app.route, snapshot, w);
    const subtitleParts = [
      isRunning ? w.running : isDesktop ? w.desktopApp : w.inTerminal,
      routeText,
    ];
    const actions: LauncherItemAction[] = [
      {
        id: "open-ai",
        label: isDesktop ? w.openHere : w.open,
        glyph: isDesktop ? "app-window" : "terminal",
        intents: ["open", "use", "run"],
        tone: "primary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "launchAiApp", id: app.id, withProvider: isProviderRoute, name: app.name },
      },
    ];
    if (!isDesktop) {
      actions.push({
        id: "copy-ai",
        label: w.copy,
        glyph: "copy",
        intents: ["copy"],
        tone: "secondary",
        closes: false,
        restoresFocus: true,
        exec: { kind: "copyAiCommand", id: app.id, name: app.name },
      });
    }
    actions.push({
      id: "view-ai",
      label: w.openInApp,
      glyph: "arrow-up-right",
      intents: [],
      tone: "secondary",
      closes: true,
      restoresFocus: false,
      exec: { kind: "openInApp", route: `ai:${app.id}` },
    });

    items.push({
      id: `ai:${app.id}`,
      section: "aiApps",
      title: app.name,
      subtitle: subtitleParts.join(" · "),
      origin: { kind: "local", label: w.thisMac },
      glyph: isDesktop ? "sparkles" : "terminal",
      brand: builtIn?.tool === "claude" ? "claude" : builtIn?.tool === "codex" ? "openai" : undefined,
      statusDot: isRunning ? "on" : undefined,
      keywords: [
        "ai",
        "ia",
        "apps de ia",
        "ai apps",
        "assistant",
        "asistente",
        "agent",
        "agente",
        "chat",
        "local",
        w.thisMac,
        app.id,
        builtIn?.tool ?? "",
        isDesktop ? "desktop escritorio app" : "cli terminal code código",
        routeText,
      ],
      priority: isRunning ? 830 : app.quickStart ? 820 : 800,
      featured: builtIn !== undefined || app.quickStart,
      actions,
    });
  }

  // 3. Remote Applications across all online paired devices.
  for (const device of snapshot.devices) {
    if (device.online !== true || device.refusal) continue;
    const pinnedSet = new Set(device.pinnedApps);
    for (const app of device.apps) {
      const mirrored = mirrorSet.has(`${device.id}:${app.bundleId}`);
      const actions = remoteAppActions(device, app, mirrored, w);
      if (actions.length === 0) continue;

      const subtitleParts: string[] = [];
      if (mirrored) subtitleParts.push(w.mirroredHere);
      else if (app.open) subtitleParts.push(w.running);
      if (app.routeThrough) subtitleParts.push(w.viaDevice(app.routeThrough));

      const isPinned = pinnedSet.has(app.bundleId);
      const hasBadge = Boolean(app.badge && app.badge.trim().length > 0);
      items.push({
        id: `remote-app:${device.id}:${app.bundleId}`,
        section: mirrored ? "live" : "remoteApps",
        title: app.name,
        subtitle: subtitleParts.join(" · "),
        origin: { kind: "remote", label: device.name },
        glyph: app.terminal ? "terminal" : "app-window",
        iconPath: app.iconPath,
        iconRef: app.iconPath ? undefined : { deviceId: device.id, bundleId: app.bundleId, version: app.version },
        badge: app.badge,
        statusDot: mirrored || app.open ? "on" : undefined,
        keywords: [
          device.name,
          app.bundleId,
          "remote",
          "remota",
          "remoto",
          "app",
          "aplicación",
          "application",
          "programa",
          "program",
          mirrored ? "mirror espejo" : "",
          app.open ? "open abierta running ejecución" : "",
        ],
        priority: (mirrored ? 940 : isPinned ? 770 : app.open ? 760 : 720) + (hasBadge ? 65 : 0),
        featured: mirrored || hasBadge,
        actions,
      });
    }
  }

  // 4. Local Tools — exhaustive over `ToolId` so adding a new tool in `src/bridge/tools.ts` enforces registration here.
  const toolSpecs: Record<ToolId, {
    name: string;
    glyph: string;
    keywords: string[];
    defaultFeatured: boolean;
  }> = {
    caffeinate: {
      name: w.keepAwake,
      glyph: "coffee",
      keywords: ["caffeinate", "awake", "keep awake", "stay active", "mantener despierto", "mantener activo", "despierto", "actividad", "sleep", "reposo", "suspensión", "suspender", "dormir", "no dormir", "no sleep", "insomnio", "insomnia", "cafeína", "caffeine", "coffee"],
      defaultFeatured: true,
    },
    activity: {
      name: w.appearActive,
      glyph: "mouse-pointer-2",
      keywords: ["activity", "appear active", "awake", "stay active", "parecer activo", "mantener activo", "activo", "actividad", "despierto", "mouse", "ratón", "cursor", "jiggler", "mover", "move", "ausente", "away", "inactivo", "idle", "disponible", "available", "presencia", "presence"],
      defaultFeatured: true,
    },
    proxy: {
      name: w.sharedInternet,
      glyph: "globe",
      keywords: ["proxy", "pass-through", "passthrough", "shared internet", "internet compartido", "compartir", "share", "red", "network", "conexión", "connection", "túnel", "tunnel"],
      defaultFeatured: false,
    },
    meetings: {
      name: w.detectMeetings,
      glyph: "radio",
      keywords: ["meetings", "reuniones", "detect", "detectar", "llamadas", "calls", "videollamadas", "video calls", "avisar", "notify", "zoom", "meet"],
      defaultFeatured: false,
    },
  };

  for (const id of Object.keys(toolSpecs) as ToolId[]) {
    const spec = toolSpecs[id];
    const status = snapshot.statuses[id];
    if (!status?.supported) continue;
    const on = status.mode !== "off";
    items.push({
      id: `tool:${id}`,
      section: on ? "live" : "tools",
      title: spec.name,
      subtitle: on ? w.on : w.off,
      origin: { kind: "local", label: w.thisMac },
      glyph: spec.glyph,
      statusDot: on ? "on" : undefined,
      keywords: [...spec.keywords, w.thisMac, "local"],
      priority: on ? 900 : 650,
      featured: on || spec.defaultFeatured,
      actions: [
        {
          id: on ? "turn-off" : "turn-on",
          label: on ? w.turnOff : w.turnOn,
          glyph: "power",
          intents: on ? ["off"] : ["on"],
          tone: on ? "danger" : "primary",
          closes: false,
          restoresFocus: true,
          exec: { kind: "setTool", tool: id, active: !on, name: spec.name },
        },
        // Keep awake turns on for a set time in one press, so nobody has to open the panel to pick a duration.
        ...(id === "caffeinate" && !on
          ? ([[w.keepAwakeFor30, 30 * 60], [w.keepAwakeFor60, 60 * 60]] as const).map(([label, seconds]) => ({
            id: `turn-on-${seconds / 60}`,
            label,
            glyph: "timer",
            intents: ["on"] as const,
            tone: "secondary" as const,
            keepLabel: true,
            closes: false,
            restoresFocus: true,
            exec: { kind: "startCaffeinateFor", seconds, name: spec.name } as const,
          }))
          : []),
        {
          id: "open-tool",
          label: w.openInApp,
          glyph: "arrow-up-right",
          intents: [],
          tone: "secondary",
          closes: true,
          restoresFocus: false,
          exec: { kind: "openInApp", route: `tool:${id}` },
        },
      ],
    });
  }

  // Record a meeting shortcut (when supported and not already recording).
  if (snapshot.meetings.supported && !rec) {
    items.push({
      id: "meeting:record",
      section: "meetings",
      title: w.recordMeeting,
      subtitle: "",
      origin: { kind: "local", label: w.thisMac },
      glyph: "mic",
      keywords: ["record", "grabar", "meeting", "reunión", "audio", "transcribir", "transcribe", "transcripción", "transcript", "voz", "voice", "micrófono", "microphone", "llamada", "call", "notas", "notes", "dictar", "dictate"],
      priority: 790,
      featured: true,
      actions: [
        {
          id: "record-meeting",
          label: w.record,
          glyph: "mic",
          intents: ["record", "open", "on"],
          tone: "primary",
          closes: true,
          restoresFocus: false,
          exec: { kind: "openInApp", route: "meetings:record" },
        },
      ],
    });
  }

  // Quick Start bulk toggle (if any tool is marked for Quick Start).
  if (snapshot.quickStart.canStartSelected || snapshot.quickStart.canStopSelected) {
    const allSelectedOn = !snapshot.quickStart.canStartSelected && snapshot.quickStart.canStopSelected;
    const actions: LauncherItemAction[] = [];
    if (snapshot.quickStart.canStartSelected) {
      actions.push({
        id: "qs-start",
        label: w.turnOn,
        glyph: "zap",
        intents: ["on", "run"],
        tone: "primary",
        closes: false,
        restoresFocus: true,
        exec: { kind: "startSelected" },
      });
    }
    if (snapshot.quickStart.canStopSelected) {
      actions.push({
        id: "qs-stop",
        label: w.turnOff,
        glyph: "power",
        intents: ["off"],
        tone: allSelectedOn ? "danger" : "secondary",
        closes: false,
        restoresFocus: true,
        exec: { kind: "stopSelected" },
      });
    }
    actions.push({
      id: "open-qs",
      label: w.openInApp,
      glyph: "arrow-up-right",
      intents: [],
      tone: "secondary",
      closes: true,
      restoresFocus: false,
      exec: { kind: "openInApp", route: "tool:quick-start" },
    });
    items.push({
      id: "tool:quick-start",
      section: allSelectedOn ? "live" : "tools",
      title: w.quickStart,
      subtitle: allSelectedOn ? w.on : w.off,
      origin: { kind: "local", label: w.thisMac },
      glyph: "zap",
      statusDot: allSelectedOn ? "on" : undefined,
      keywords: ["turn on at open", "encender al abrir", "quick start", "inicio rápido", "rápido", "herramientas", "tools", "startup", "automático", "automatic", "todo", "all"],
      priority: allSelectedOn ? 870 : 660,
      featured: snapshot.quickStart.canStartSelected || allSelectedOn,
      actions,
    });
  }

  // Two destinations share the drawing engine but have different Enter actions.
  items.push({
    id: "tool:whiteboard",
    section: "tools",
    title: w.whiteboard ?? "Boards",
    subtitle: w.whiteboardDesc ?? w.thisMac,
    origin: { kind: "local", label: w.thisMac },
    glyph: "pen-tool",
    keywords: [...BOARD_NAMES, ...DRAW_NAMES, "boceto", "diagram", "diagrama", "esquema", "flowchart", "canvas", "lienzo", "library", "biblioteca"],
    priority: 680,
    featured: true,
    actions: [
      {
        id: "wb-in-app",
        label: w.boardLibrary ?? "Library",
        glyph: "layout-grid",
        intents: [],
        tone: "primary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "openInApp", route: "tool:whiteboard" },
      },
      {
        id: "wb-board",
        label: w.openBoard ?? "Open board",
        glyph: "pen-tool",
        intents: ["open", "use"],
        tone: "secondary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "openWhiteboardBoard" },
      },
      {
        id: "wb-new",
        label: w.newBoard ?? "New board",
        glyph: "plus",
        intents: ["open"],
        tone: "secondary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "newWhiteboardBoard" },
      },
    ],
  });
  items.push({
    id: "tool:annotate-screen",
    section: "tools",
    title: w.annotateScreen ?? "Annotate screen",
    subtitle: w.annotationDesc ?? w.thisMac,
    origin: { kind: "local", label: w.thisMac },
    glyph: "monitor",
    keywords: [...SCREEN_NAMES, ...DRAW_NAMES, "anotar", "annotate", "anotación", "annotation", "marcar", "mark", "subrayar", "underline", "señalar", "laser", "puntero", "pointer", "overlay", "presentar", "present"],
    priority: 675,
    actions: [
      {
        id: "wb-screen",
        label: w.drawAction ?? "Draw",
        glyph: "pen-tool",
        intents: ["open", "run", "screen"],
        tone: "primary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "startWhiteboardScreen" },
      },
    ],
  });

  // 5. Local & Remote Provider Servers.
  for (const provider of snapshot.providers) {
    items.push({
      id: `provider:local:${provider.id}`,
      section: provider.on ? "live" : "providers",
      title: provider.name,
      subtitle: `${w.aiProvider} · ${provider.on ? w.on : w.off}`,
      origin: { kind: "local", label: w.thisMac },
      glyph: "server",
      statusDot: provider.on ? "on" : undefined,
      keywords: [...PROVIDER_NAMES, provider.template, provider.name, w.thisMac],
      priority: provider.on ? 860 : 600,
      featured: provider.on,
      actions: [
        {
          id: provider.on ? "provider-off" : "provider-on",
          label: provider.on ? w.turnOff : w.turnOn,
          glyph: "power",
          intents: provider.on ? ["off"] : ["on"],
          tone: provider.on ? "danger" : "primary",
          closes: false,
          restoresFocus: true,
          exec: { kind: "setProvider", id: provider.id, active: !provider.on, name: provider.name },
        },
        {
          id: "open-provider",
          label: w.openInApp,
          glyph: "arrow-up-right",
          intents: [],
          tone: "secondary",
          closes: true,
          restoresFocus: false,
          exec: { kind: "openInApp", route: `provider:${provider.id}` },
        },
      ],
    });
  }

  for (const device of snapshot.devices) {
    if (device.online !== true || device.refusal || !device.remotePower) continue;
    if (device.capabilities.includes("passThrough") && device.passThroughOn !== undefined) {
      const on = device.passThroughOn;
      items.push({
        id: `remote-passthrough:${device.id}`,
        section: "providers",
        title: w.sharedInternet,
        subtitle: on ? w.on : w.off,
        origin: { kind: "remote", label: device.name },
        glyph: "globe",
        statusDot: on ? "on" : undefined,
        keywords: ["proxy", "pass-through", "shared internet", "internet compartido", device.name, "remoto"],
        priority: 590,
        actions: [
          {
            id: on ? "pt-off" : "pt-on",
            label: on ? w.turnOff : w.turnOn,
            glyph: "power",
            intents: on ? ["off"] : ["on"],
            tone: on ? "danger" : "primary",
            closes: false,
            restoresFocus: true,
            exec: { kind: "setRemotePassThrough", deviceId: device.id, active: !on, deviceName: device.name },
          },
          {
            id: "open-remote-pt",
            label: w.openInApp,
            glyph: "arrow-up-right",
            intents: [],
            tone: "secondary",
            closes: true,
            restoresFocus: false,
            exec: { kind: "openInApp", route: `device:${device.id}` },
          },
        ],
      });
    }
    if (device.capabilities.includes("providers")) {
      for (const provider of device.providers) {
        items.push({
          id: `provider:${device.id}:${provider.id}`,
          section: "providers",
          title: provider.name,
          subtitle: `${w.aiProvider} · ${provider.on ? w.on : w.off}`,
          origin: { kind: "remote", label: device.name },
          glyph: "server",
          statusDot: provider.on ? "on" : undefined,
          keywords: [...PROVIDER_NAMES, provider.template, device.name, "remoto"],
          priority: 585,
          actions: [
            {
              id: provider.on ? "rprovider-off" : "rprovider-on",
              label: provider.on ? w.turnOff : w.turnOn,
              glyph: "power",
              intents: provider.on ? ["off"] : ["on"],
              tone: provider.on ? "danger" : "primary",
              closes: false,
              restoresFocus: true,
              exec: {
                kind: "setProvider",
                id: provider.id,
                active: !provider.on,
                name: provider.name,
                deviceId: device.id,
                deviceName: device.name,
              },
            },
          ],
        });
      }
    }
  }

  // 6. Local & Remote Actions.
  for (const action of snapshot.localActions) {
    items.push({
      id: `action:local:${action.id}`,
      section: "actions",
      title: action.name,
      subtitle: action.description ?? "",
      origin: { kind: "local", label: w.thisMac },
      glyph: "play",
      keywords: [...ACTION_NAMES, w.thisMac, action.description ?? ""],
      priority: 690,
      actions: [
        {
          id: "run-action",
          label: w.run,
          glyph: "play",
          intents: ["run", "open"],
          tone: "primary",
          closes: false,
          restoresFocus: true,
          exec: { kind: "runAction", id: action.id, name: action.name },
        },
        {
          id: "open-actions",
          label: w.openInApp,
          glyph: "arrow-up-right",
          intents: [],
          tone: "secondary",
          closes: true,
          restoresFocus: false,
          exec: { kind: "openInApp", route: `action:local:${action.id}` },
        },
      ],
    });
  }

  for (const device of snapshot.devices) {
    if (device.online !== true || device.refusal) continue;
    for (const action of device.actions) {
      items.push({
        id: `action:${device.id}:${action.id}`,
        section: "actions",
        title: action.name,
        subtitle: action.description ?? "",
        origin: { kind: "remote", label: device.name },
        glyph: "play",
        keywords: [...ACTION_NAMES, device.name, "remoto", action.description ?? ""],
        priority: 685,
        actions: [
          {
            id: "run-remote-action",
            label: w.run,
            glyph: "play",
            intents: ["run", "open"],
            tone: "primary",
            closes: false,
            restoresFocus: true,
            exec: { kind: "runAction", id: action.id, name: action.name, deviceId: device.id, deviceName: device.name },
          },
          {
            id: "open-remote-action",
            label: w.openInApp,
            glyph: "arrow-up-right",
            intents: [],
            tone: "secondary",
            closes: true,
            restoresFocus: false,
            exec: { kind: "openInApp", route: `remote-action:${device.id}:${action.id}` },
          },
        ],
      });
    }
  }

  // 7. Paired Devices (Screen, Shell, Open device window, Check).
  for (const device of snapshot.devices) {
    const isOnline = device.online === true && !device.refusal;
    const actions: LauncherItemAction[] = [];
    if (isOnline) {
      if (system.can.screenSharing && device.capabilities.includes("screen")) {
        actions.push({
          id: "open-screen",
          label: w.screen,
          glyph: "monitor",
          intents: ["screen", "open"],
          tone: "primary",
          closes: true,
          restoresFocus: false,
          exec: { kind: "openScreen", deviceId: device.id, deviceName: device.name },
        });
      }
      if (device.shellActive) {
        actions.push({
          id: "open-shell",
          label: w.shell,
          glyph: "terminal",
          intents: ["shell", "open"],
          tone: actions.length === 0 ? "primary" : "secondary",
          closes: true,
          restoresFocus: false,
          exec: { kind: "openShell", deviceId: device.id, deviceName: device.name },
        });
      }
      if (system.can.deviceWindows) actions.push({
        id: "open-device-win",
        label: w.openWindow,
        glyph: "panel-top",
        intents: ["open", "use"],
        tone: actions.length === 0 ? "primary" : "secondary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "openDeviceWindow", deviceId: device.id, deviceName: device.name },
      });
    } else {
      actions.push({
        id: "check-device",
        label: w.check,
        glyph: "refresh-cw",
        intents: ["check"],
        tone: "primary",
        closes: false,
        restoresFocus: false,
        exec: { kind: "checkDevice", deviceId: device.id, deviceName: device.name },
      });
      actions.push({
        id: "open-devices-tab",
        label: w.openInApp,
        glyph: "arrow-up-right",
        intents: [],
        tone: "secondary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "openInApp", route: `device:${device.id}` },
      });
    }

    items.push({
      id: `device:${device.id}`,
      section: "devices",
      title: device.name,
      subtitle: isOnline ? w.online : w.offline,
      origin: { kind: "remote", label: device.name },
      glyph: device.kind === "laptop" ? "laptop" : "monitor",
      statusDot: isOnline ? "on" : undefined,
      keywords: [
        "device",
        "dispositivo",
        ...(device.held ? ["windows", "pc"] : ["mac"]),
        "computer",
        "computadora",
        "computador",
        "ordenador",
        device.kind,
        isOnline ? "online conectado" : "offline desconectado",
        device.capabilities.includes("screen") ? "screen pantalla vnc" : "",
        device.shellActive ? "shell terminal ssh" : "",
      ],
      priority: isOnline ? 710 : 540,
      featured: isOnline,
      actions,
    });
  }

  // 8. Saved Meetings search hits (populated asynchronously when vault is already unlocked).
  for (const hit of meetings) {
    items.push({
      id: `meeting:${hit.id}`,
      section: "meetings",
      title: hit.title,
      subtitle: hit.subtitle,
      origin: { kind: "local", label: w.thisMac },
      glyph: "file-text",
      keywords: ["meeting", "reunión", "notes", "notas", "summary", "resumen"],
      priority: 620,
      actions: [
        {
          id: "open-meeting",
          label: w.open,
          glyph: "arrow-up-right",
          intents: ["open"],
          tone: "primary",
          closes: true,
          restoresFocus: false,
          exec: { kind: "openMeeting", id: hit.id },
        },
      ],
    });
  }

  // The way to tell us about a problem or an idea. It never crowds the empty overview either.
  items.push({
    id: "report",
    section: "help",
    title: w.report ?? "Report a problem or an idea",
    subtitle: w.reportAbout ?? w.help,
    origin: { kind: "local", label: w.help },
    glyph: "message-square",
    keywords: ["report", "reportar", "problem", "problema", "bug", "error", "falla", "fallo", "issue", "crash", "feedback", "idea", "mejora", "sugerencia", "suggestion", "github"],
    priority: 390,
    actions: [
      {
        id: "report",
        label: w.openInApp,
        glyph: "message-square",
        intents: ["open"],
        tone: "primary",
        closes: true,
        restoresFocus: false,
        exec: { kind: "openInApp", route: "report" },
      },
    ],
  });

  // 9. The articles of Help, found by their title and words. They never crowd the empty overview.
  for (const article of help) {
    items.push({
      id: `help:${article.id}`,
      section: "help",
      title: article.title,
      subtitle: article.subtitle,
      origin: { kind: "local", label: w.help },
      glyph: "book-open",
      keywords: ["help", "ayuda", "how", "como", ...article.keywords],
      priority: 380,
      actions: [
        {
          id: "read-help",
          label: w.read,
          glyph: "book-open",
          intents: ["open"],
          tone: "primary",
          closes: true,
          restoresFocus: false,
          exec: { kind: "openInApp", route: `help:${article.id}` },
        },
      ],
    });
  }

  return items;
}

const PROVIDER_NAMES = ["provider", "proveedor", "ai", "ia", "llm", "model", "modelo", "api key", "clave"];
const ACTION_NAMES = ["action", "acción", "script", "comando", "command", "shortcut", "atajo", "automation", "automatización"];
const BOARD_NAMES = ["board", "boards", "whiteboard", "whiteboards", "pizarra", "pizarras"];
const SCREEN_NAMES = ["screen", "pantalla"];
/** What people call drawing by hand and its tools, which Boards and Annotate screen share. */
const DRAW_NAMES = [
  "draw", "dibujar", "drawing", "dibujo", "paint", "pintar", "sketch", "scribble", "rayar", "garabato", "trazar",
  "pencil", "lápiz", "pen", "pluma", "bolígrafo", "brush", "pincel", "marker", "marcador", "plumón",
  "highlighter", "resaltador", "highlight", "resaltar", "arrow", "flecha", "shapes", "figuras", "eraser", "goma", "borrador",
];

function drawingDestination(tokens: string[]): string | undefined {
  if (tokens.length === 0) return;
  const [first, second] = tokens;
  if (tokens.length === 1 && BOARD_NAMES.includes(first)) return "tool:whiteboard";
  if (tokens.length === 1 && ["anotar", "annotate"].includes(first)) return "tool:annotate-screen";
  if (tokens.length > 2 || (second && !["anotar", "annotate", "draw", "dibujar", "marcar"].includes(first))) return;
  const target = second ?? first;
  if (SCREEN_NAMES.some(name => name === target || (target.length >= 4 && name.startsWith(target)))) {
    return "tool:annotate-screen";
  }
}

function scoreText(text: string, token: string): number {
  if (!text || !token) return 0;
  if (text === token) return 120;
  if (text.startsWith(token)) return 95;
  // Match at the start of any word inside the title (e.g. "teams" in "microsoft teams").
  const words = text.split(/[\s._-]+/);
  if (words.some(word => word === token)) return 90;
  if (words.some(word => word.startsWith(token))) return 75;
  if (text.includes(token)) return 45;
  return 0;
}

function actionMatchesIntent(action: LauncherItemAction, intents: readonly VerbIntent[]): number {
  if (intents.length === 0) return 0;
  let best = 0;
  for (let i = 0; i < intents.length; i++) {
    const intent = intents[i];
    const pos = action.intents.indexOf(intent);
    if (pos !== -1) {
      // Exact primary intent match scores highest.
      const score = (i === 0 ? 40 : 25) + (pos === 0 ? 15 : 5);
      if (score > best) best = score;
    }
  }
  return best;
}

/**
 * Filters, ranks, and promotes matching actions for `query`.
 *
 * - Empty query: returns the curated live/featured items.
 * - Verb-only query (e.g. "abrir", "open", "cerrar", "apagar"): returns items that support that action,
 *   with the matching action promoted as primary.
 * - Verb + target (e.g. "cerrar teams", "copiar claude"): matches target and promotes the requested action.
 * - Target-only (e.g. "teams", "claude"): returns all matching items with all their available actions visible.
 */
export function filterItems(
  items: readonly LauncherItem[],
  query: string,
  limit = 40,
  usage?: LauncherUsage,
  now = Date.now(),
): LauncherMatch[] {
  const parsed = parseQuery(query);

  if (!parsed.raw) {
    // Live items always lead, then learned frequent items ("Frequent" / "Más usados"), then curated defaults.
    const live: LauncherMatch[] = [];
    const frequent: LauncherMatch[] = [];
    const rest: LauncherMatch[] = [];
    const seen = new Set<string>();

    for (const item of items) {
      if (item.actions.length === 0) continue;
      const boost = frecencyBoost(usage?.items[item.id], now);
      if (item.section === "live") {
        seen.add(item.id);
        live.push({
          item,
          actions: item.actions,
          defaultActionIndex: preferredActionIndex(item, usage),
          score: item.priority + boost * 0.25,
        });
      } else if (boost > 0) {
        seen.add(item.id);
        frequent.push({
          item: { ...item, section: "frequent" },
          actions: item.actions,
          defaultActionIndex: preferredActionIndex(item, usage),
          score: 880 + boost + item.priority * 0.05,
        });
      } else if (item.featured) {
        seen.add(item.id);
        rest.push({
          item,
          actions: item.actions,
          defaultActionIndex: safeActionIndex(item.actions),
          score: item.priority,
        });
      }
    }

    live.sort((a, b) => b.score - a.score || a.item.title.localeCompare(b.item.title));
    frequent.sort((a, b) => b.score - a.score || a.item.title.localeCompare(b.item.title));
    rest.sort((a, b) => b.score - a.score || a.item.title.localeCompare(b.item.title));
    return [...live, ...frequent.slice(0, 5), ...rest].slice(0, 12);
  }

  const destination = drawingDestination(parsed.allTokens);
  const results: LauncherMatch[] = [];

  for (const item of items) {
    if (item.actions.length === 0) continue;

    const normTitle = normalize(item.title);
    const normSub = normalize(item.subtitle);
    const normOrigin = normalize(item.origin.label);
    const normKeywords = item.keywords.map(normalize).filter(Boolean);
    const normActionLabels = item.actions.map(action => normalize(action.label));
    const usageScore = frecencyBoost(usage?.items[item.id], now) * 0.35
      + queryPreferenceBoost(usage, parsed.raw, item.id, now);

    // Check verb intent match against this item's actions.
    let bestActionIndex = preferredActionIndex(item, usage);
    let bestIntentScore = 0;
    if (parsed.intents.length > 0) {
      bestActionIndex = safeActionIndex(item.actions);
      for (let i = 0; i < item.actions.length; i++) {
        const s = actionMatchesIntent(item.actions[i], parsed.intents);
        if (s > bestIntentScore) {
          bestIntentScore = s;
          bestActionIndex = i;
        }
      }
    }

    if (item.id === destination) bestActionIndex = safeActionIndex(item.actions);

    // Match remaining target tokens against title, origin, subtitle, keywords, or action labels.
    let textScore = 0;
    let matchedTarget = true;
    for (const token of parsed.terms) {
      const titleHit = scoreText(normTitle, token);
      const originHit = scoreText(normOrigin, token) * 0.7;
      const subHit = scoreText(normSub, token) * 0.6;
      const kwHit = Math.max(0, ...normKeywords.map(kw => scoreText(kw, token))) * 0.55;
      const actHit = Math.max(0, ...normActionLabels.map(lbl => scoreText(lbl, token))) * 0.5;
      const best = Math.max(titleHit, originHit, subHit, kwHit, actHit);
      if (best === 0) {
        matchedTarget = false;
        break;
      }
      textScore += best;
    }

    // Fallback: if the user typed a word that is ALSO a verb (like "OpenCode" or "Screen Sharing")
    // and no action intent matched, check all tokens against title/origin/keywords directly.
    if (parsed.intents.length > 0 && bestIntentScore === 0) {
      let fallbackScore = 0;
      let fallbackOk = true;
      for (const token of parsed.allTokens) {
        const best = Math.max(
          scoreText(normTitle, token),
          scoreText(normOrigin, token) * 0.7,
          scoreText(normSub, token) * 0.6,
          Math.max(0, ...normKeywords.map(kw => scoreText(kw, token))) * 0.55,
        );
        if (best === 0) {
          fallbackOk = false;
          break;
        }
        fallbackScore += best;
      }
      if (!fallbackOk) continue;
      results.push({
        item,
        actions: item.actions,
        defaultActionIndex: preferredActionIndex(item, usage),
        score: fallbackScore + usageScore + item.priority * 0.05,
      });
      continue;
    }

    if (!matchedTarget) continue;

    // Verb-only query: require a matching action intent and boost apps/executable targets nicely.
    if (parsed.terms.length === 0) {
      if (bestIntentScore === 0) continue;
      const appBoost =
        parsed.intents.includes("open") && (item.section === "remoteApps" || item.section === "aiApps" || item.section === "live")
          ? 60
          : 0;
      results.push({
        item,
        actions: item.actions,
        defaultActionIndex: bestActionIndex,
        score: bestIntentScore + appBoost + usageScore + item.priority * 0.1,
      });
      continue;
    }

    // Target (+ optional verb) query.
    const exactPhraseBonus = normTitle.startsWith(parsed.terms.join(" ")) ? 50 : 0;
    results.push({
      item,
      actions: item.actions,
      defaultActionIndex: bestActionIndex,
      score: textScore + exactPhraseBonus + bestIntentScore + usageScore + item.priority * 0.08,
    });
  }

  results.sort((a, b) => b.score - a.score || b.item.priority - a.item.priority || a.item.title.localeCompare(b.item.title));
  // Bare Board/Screen searches take precedence over learned remote device actions.
  const exactName = destination && results.some(match => normalize(match.item.title) === parsed.raw && match.item.id !== destination);
  // An installed app whose name starts with what was typed, such as "Screens", is what the person looks for.
  const app = destination && results.some(match => /^(remote-app|ai):/.test(match.item.id) && normalize(match.item.title).startsWith(parsed.raw));
  if (destination && !app && (!exactName || BOARD_NAMES.includes(parsed.raw) || SCREEN_NAMES.includes(parsed.raw))) {
    const index = results.findIndex(match => match.item.id === destination);
    if (index > 0) results.unshift(...results.splice(index, 1));
  }
  return results.slice(0, limit);
}

/** Every text of a row that the search reads. */
function textsOf(item: LauncherItem): string[] {
  return [item.title, item.subtitle, item.origin.label, ...item.keywords, ...item.actions.map(action => action.label)];
}

/** What a query was taken for: each reading as the person would write it, and as it is searched. */
function readings(items: readonly LauncherItem[], query: string): { shown: string; searched: string }[] {
  const { allTokens } = parseQuery(query);
  const plain = items.flatMap(textsOf).map(normalize);
  const known = (token: string) => matchVerbToken(token) !== undefined || plain.some(text => text.includes(token));
  if (allTokens.every(known)) return [];

  // A misspelled word is only taken for a name, an alias, an action or a verb. The sentences of the rows and the steps
  // of Help are left out: their everyday words are near too many others.
  const vocabulary = new Map<string, string>(VERB_WORDS.map(verb => [verb, verb]));
  const names = items.flatMap(item => item.section === "help"
    ? [item.title] : [item.title, item.origin.label, ...item.keywords, ...item.actions.map(action => action.label)]);
  for (const text of names) {
    for (const word of text.toLowerCase().split(/[^\p{L}\p{M}\p{N}]+/u)) {
      const key = normalize(word);
      // The spelling with its accents is the one to show.
      if (key && (vocabulary.get(key) ?? key) === key) vocabulary.set(key, word);
    }
  }
  let found = [{ shown: "", searched: "" }];
  for (const token of allTokens) {
    const nearest = known(token) ? [] : nearestWords(token, vocabulary.keys());
    const words = nearest.length > 0 ? nearest : [token];
    found = found.flatMap(before => words.map(word => ({
      shown: `${before.shown} ${vocabulary.get(word) ?? word}`.trim(),
      searched: `${before.searched} ${word}`.trim(),
    })));
  }
  return found.filter(reading => reading.searched !== allTokens.join(" ")).slice(0, 6);
}

export type LauncherSearch = {
  matches: LauncherMatch[];
  /** What a misspelled query was taken for, to say so over its results. Empty when it was searched as typed. */
  corrected: string[];
};

/**
 * Searches as typed. Only a word that no row and no verb has is taken for the nearest ones they do have, and the same
 * search runs with those, so a word that is written right never brings approximate results.
 */
export function searchItems(
  items: readonly LauncherItem[],
  query: string,
  limit = 40,
  usage?: LauncherUsage,
  now = Date.now(),
): LauncherSearch {
  const best = new Map<string, LauncherMatch>();
  const corrected: string[] = [];
  for (const { shown, searched } of readings(items, query)) {
    const found = filterItems(items, searched, limit, usage, now);
    if (found.length > 0) corrected.push(shown);
    for (const match of found) {
      // A guess never makes a destructive action the one that Enter runs.
      const guessed = match.actions[match.defaultActionIndex]?.tone === "danger"
        ? { ...match, defaultActionIndex: safeActionIndex(match.actions) } : match;
      const previous = best.get(match.item.id);
      if (!previous || previous.score < match.score) best.set(match.item.id, guessed);
    }
  }
  if (corrected.length === 0) return { matches: filterItems(items, query, limit, usage, now), corrected };
  const matches = [...best.values()];
  // One reading keeps the order that its search gave.
  if (corrected.length > 1) matches.sort((a, b) => b.score - a.score || b.item.priority - a.item.priority);
  return { matches: matches.slice(0, limit), corrected };
}
