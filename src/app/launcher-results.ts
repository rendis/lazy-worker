import { commandDown, commandKey, joinKeys, returnKey, tabKey } from "../ui/shortcut";
import { defaultBoardPaper } from "../whiteboard/engine/preferences";
import "./launcher-rows.css";
import { convertFileSrc } from "@tauri-apps/api/core";
import claudeBrand from "../assets/brands/claude.svg";
import openaiBrand from "../assets/brands/openai.svg";
import { desktop, type LauncherSnapshot } from "../bridge/desktop";
import { native } from "../bridge/preview/base";
import { appFailure } from "../devices/app-failures";
import { articles } from "../help/here";
import { messages, type Message } from "../i18n/messages";
import { drawIcons, h, icon } from "../ui/dom";
import { durations, easing, reducedMotion } from "../ui/motion";
import {
  buildItems,
  emptyUsage,
  filterItems,
  groupBySection,
  isOpenAction,
  recordUsage,
  searchItems,
  shownActions,
  type HelpHit,
  type LauncherExec,
  type LauncherItemAction,
  type LauncherMatch,
  type LauncherSection,
  type LauncherUsage,
  type LauncherWords,
  type MeetingHit,
} from "./launcher-engine";

// One search that executes. The Quick launcher (its own window) and Cmd+K (a window of the panel) are two surfaces of this
// module: the same engine builds and ranks the rows (`launcher-engine.ts`), the same renderer draws them, the same keys
// move through them and the same code runs their actions. A surface only supplies what differs (see `ResultsHost`).

const USAGE_KEY = "lazy-worker-launcher-usage";

function loadUsage(): LauncherUsage {
  try {
    const raw = localStorage.getItem(USAGE_KEY);
    if (!raw) return emptyUsage();
    const parsed = JSON.parse(raw) as Partial<LauncherUsage>;
    return {
      items: parsed && typeof parsed.items === "object" && parsed.items ? parsed.items : {},
      queries: parsed && typeof parsed.queries === "object" && parsed.queries ? parsed.queries : {},
    };
  } catch {
    return emptyUsage();
  }
}

function saveUsage(usage: LauncherUsage): void {
  try {
    localStorage.setItem(USAGE_KEY, JSON.stringify(usage));
  } catch {
    // Storage full or unavailable; keep in memory for this session.
  }
}

const BRANDS: Record<string, string> = { claude: claudeBrand, openai: openaiBrand };

export const SECTION_KEYS: Record<LauncherSection, Message> = {
  live: "launcherSectionLive",
  frequent: "launcherSectionFrequent",
  remoteApps: "launcherSectionRemoteApps",
  aiApps: "launcherSectionAiApps",
  tools: "launcherSectionTools",
  actions: "launcherSectionActions",
  devices: "launcherSectionDevices",
  providers: "launcherSectionProviders",
  meetings: "launcherSectionMeetings",
  help: "help",
  places: "launcherSectionPlaces",
};

export function launcherWords(t: (key: Message) => string): LauncherWords {
  return {
    useHere: t("launcherUseHere"),
    closeMirror: t("launcherCloseMirror"),
    openHere: t("launcherOpenHere"),
    openThere: t("launcherOpenThere"),
    quit: t("launcherQuit"),
    open: t("open"),
    copy: t("copy"),
    turnOn: t("meetingsLiveFormatTurnOn"),
    turnOff: t("remoteAccessDisableAccept"),
    run: t("launcherHintRun"),
    screen: t("launcherScreen"),
    shell: t("launcherShell"),
    openWindow: t("launcherOpenWindow"),
    check: t("meetingsFormCheck"),
    record: t("meetingsRecord"),
    pause: t("livePause"),
    resume: t("liveResume"),
    stop: t("liveStop"),
    showWindow: t("launcherShowWindow"),
    openInApp: t("launcherOpenInApp"),
    running: t("launcherRunning"),
    mirroredHere: t("launcherMirroredHere"),
    on: t("manual"),
    off: t("off"),
    online: t("deviceOnline"),
    offline: t("deviceOffline"),
    ownPlan: t("launcherOwnPlan"),
    desktopApp: t("clientKindApp"),
    inTerminal: t("clientKindTerminal"),
    viaDevice: name => t("launcherViaDevice").replace("{name}", name),
    thisMac: t("launcherThisMac"),
    keepAwake: t("caffeinate"),
    keepAwakeFor30: t("runForPreset30m"),
    keepAwakeFor60: t("runForPreset1h"),
    appearActive: t("activity"),
    sharedInternet: t("proxy"),
    detectMeetings: t("meetingsDetection"),
    quickStart: t("quickStart"),
    recordMeeting: t("homeRecord"),
    recordingLive: t("meetingLiveRecording"),
    recordingPaused: t("homeRecordingPaused"),
    meetingDetected: t("cardDetected"),
    sameMeeting: t("cardSame"),
    separateMeeting: t("cardSeparate"),
    notNow: t("cardNotNow"),
    recordNow: t("cardNow"),
    thisDevice: t("thisDevice"),
    providerServer: t("launcherProvider"),
    aiProvider: t("launcherAiProvider"),
    actionLocal: t("thisDevice"),
    read: t("helpLauncherRead"),
    help: t("help"),
    report: t("reportTitle"),
    reportAbout: t("reportRowAbout"),
    whiteboard: t("whiteboard"),
    boardLibrary: t("wbLibrary"),
    annotateScreen: t("wbAnnotateScreen"),
    openBoard: t("wbOpenBoard"),
    newBoard: t("wbNewBoard"),
    whiteboardDesc: t("wbLauncherDesc"),
    annotationDesc: t("wbAnnotationDesc"),
    drawAction: t("wbDrawAction"),
  };
}

/** How long an action that turns off, closes or stops something waits, so the same press again cancels it. */
const WAIT_MS = 3000;

/** What waits before it runs. What opens, copies or turns on runs at once. */
function waitsToRun(exec: LauncherExec): boolean {
  return ["endMirror", "quitRemoteApp", "stopRecording", "stopSelected"].includes(exec.kind) || ("active" in exec && !exec.active);
}

/** How a button looks now, so that it can turn into what comes next. */
type Look = { width: number; parts: Node[]; narrow: boolean };
const PARTS = ":scope > .lucide, :scope > .ln-act-label";
function lookOf(button: HTMLElement): Look {
  const shown = [...button.querySelectorAll<HTMLElement>(PARTS)].filter(part => part.getBoundingClientRect().width > 0);
  return { width: button.getBoundingClientRect().width, parts: shown.map(part => part.cloneNode(true)), narrow: shown.length < 2 };
}

/** Turns a button into its new words and icon: the old ones fade under them while the width goes from one to the other. */
function morph(button: HTMLElement, from: Look): void {
  if (reducedMotion.matches) return;
  // A button that was only its icon is opening its words: this change takes over, up to the width it will have.
  for (const running of button.getAnimations({ subtree: true })) {
    if (running instanceof CSSTransition && !running.transitionProperty.includes("color")) running.finish();
  }
  const width = button.getBoundingClientRect().width;
  for (const part of button.querySelectorAll(PARTS)) part.animate([{ opacity: 0 }, { opacity: 0, offset: .25 }, { opacity: 1 }], { duration: durations.move, easing: "ease-out" });
  button.animate([{ width: `${from.width}px` }, { width: `${width}px` }], { duration: durations.move, easing });
  button.querySelector(".ln-old")?.remove();
  const old = h("span", { class: "ln-old", "aria-hidden": "true", ...(from.narrow ? { "data-narrow": "true" } : {}) }, ...from.parts);
  button.append(old);
  old.animate([{ opacity: 1 }, { opacity: 0 }], { duration: durations.fadeOut, easing: "ease-in", fill: "forwards" }).onfinish = () => old.remove();
}

/** The articles of Help, in the language shown, for the search. */
function helpHits(t: (key: Message) => string): HelpHit[] {
  return articles.map(article => ({
    id: article.id,
    title: t(article.title),
    subtitle: t(article.summary),
    keywords: article.steps.map(step => t(step.title)),
  }));
}

function errorText(error: unknown, t: (key: Message) => string, exec?: LauncherExec): string {
  if (typeof error === "string" && exec && "bundleId" in exec && "deviceName" in exec) {
    const words = appFailure(t, error, { app: exec.appName, name: exec.deviceName });
    if (words) return words;
  }
  return typeof error === "string" && error in messages.en ? t(error as Message) : t("launcherActionFailed");
}

/** A row of the surface's own, drawn by the same renderer as the rest: a place of the panel, a meeting that matched. */
export function ownMatch(row: { id: string; section: LauncherSection; title: string; subtitle: string; glyph: string; label: string; open(): void }): LauncherMatch {
  const action: LauncherItemAction = {
    id: `go-${row.id}`, label: row.label, glyph: "arrow-right", intents: [], tone: "primary", closes: true, restoresFocus: false,
    exec: { kind: "navigate", open: row.open },
  };
  return {
    item: { id: row.id, section: row.section, title: row.title, subtitle: row.subtitle, origin: { kind: "local", label: "" }, glyph: row.glyph, keywords: [], priority: 0, actions: [action] },
    actions: [action], defaultActionIndex: 0, score: 0,
  };
}

/** What the rows are built from before the app has answered: nothing is on, nothing is paired. */
export function emptySnapshot(): LauncherSnapshot {
  const status = { mode: "off" as const, supported: false, secondsLeft: null, elapsedSeconds: null, error: null };
  return {
    look: null,
    refreshing: true,
    statuses: { caffeinate: { ...status }, activity: { ...status }, proxy: { ...status }, meetings: { ...status } },
    quickStart: { activity: false, caffeinate: false, proxy: false, canStartSelected: false, canStopSelected: false },
    meetings: { supported: false, floatingHidden: false, vaultUnlocked: false },
    proxyApps: [],
    proxyInstalls: { claudeCode: false, claudeApp: false, codexCode: false, codexApp: false, claudeAppRunning: false, codexAppRunning: false, claudeAppRouted: false, codexAppRouted: false, claudeAppManaged: false, codexAppManaged: false },
    providers: [],
    localActions: [],
    devices: [],
    mirrors: [],
  };
}

export type ResultsHost = {
  t(key: Message): string;
  /** False in a window of another device, where there is nothing of this device to run: only `extra` rows show. */
  engine?: boolean;
  /** What the engine builds its rows from, as the surface last read it. */
  snapshot(): LauncherSnapshot;
  /** Meetings that matched the words, which the launcher window shows among its rows. */
  meetingHits?(): MeetingHit[];
  /** Rows of the surface itself, after those of the engine. */
  extra?(query: string): LauncherMatch[];
  /** An action leaves Lazy Worker's own place: the panel opens it by itself, the launcher window asks the panel to. */
  openRoute?(route: string): void;
  /** What the surface shows while it works and when it is done. */
  say(text: string, tone?: "neutral" | "ok" | "error", clearAfter?: number): void;
  /** The panel hides while the screen is shared, so an action that needs it did not run: says so, with `show` as the way on. */
  panelHidden?(show: () => void): void;
  busy(on: boolean): void;
  /** Reads the snapshot again after an action changed something. */
  refresh(): Promise<void>;
  /** An action that is done with the surface closes it. */
  close(action: LauncherItemAction): void | Promise<void>;
  /** The rows changed, so the surface may change its size. */
  drawn?(): void;
};

/** The keys under the rows, the same on both surfaces. */
export function launcherHints(t: (key: Message) => string): { root: HTMLElement; retranslate(): void } {
  const hint = (keys: string, key: Message) => ({ node: h("span", { class: "ln-hint" }, h("span", { class: "ln-key" }, keys), h("span", { "data-text": key })), key });
  const hints = [hint("↑↓", "launcherHintMove"), hint(returnKey, "launcherHintRun"), hint(tabKey, "launcherHintSwitch"), hint(joinKeys(commandKey, returnKey), "launcherHintOpen"), hint("Esc", "close")];
  const root = h("div", { class: "ln-hints" }, ...hints.map(entry => entry.node));
  const retranslate = () => { for (const { node, key } of hints) node.lastElementChild!.textContent = t(key); };
  retranslate();
  return { root, retranslate };
}

export function mountResults(body: HTMLElement, input: HTMLInputElement, host: ResultsHost) {
  const { t } = host;
  let usage = loadUsage();
  let matches: LauncherMatch[] = [];
  let selectedRow = 0;
  let selectedAction = 0;
  let tabChoice: { item: string; action: string } | undefined;
  /** The action that waits to run. It runs at its time, or before if the person goes on to something else. */
  let waiting: { match: LauncherMatch; action: LauncherItemAction; query: string; since: number; timer: number } | undefined;
  let lastPointerX = -1;
  let lastPointerY = -1;
  let working: Promise<void> | undefined;
  let searched = "";
  let guessed = false;
  const resolvedIcons = new Map<string, string>();
  const fetchingIcons = new Set<string>();
  body.dataset.nav = "keyboard";
  const spoken = h("span", { class: "ln-spoken", role: "status" });
  body.after(spoken);

  const iconKey = (ref: { deviceId: string; bundleId: string; version: string }) => `${ref.deviceId}:${ref.bundleId}:${ref.version}`;

  function hydrateIcons(visible: readonly LauncherMatch[]): void {
    if (!native) return;
    let queued = 0;
    for (const match of visible) {
      const ref = match.item.iconRef;
      if (!ref || match.item.iconPath) continue;
      const key = iconKey(ref);
      if (resolvedIcons.has(key) || fetchingIcons.has(key)) continue;
      fetchingIcons.add(key);
      queued++;
      void desktop
        .remoteAppIcon(ref.deviceId, ref.bundleId, ref.version)
        .then(src => {
          if (!src) return;
          resolvedIcons.set(key, src);
          const img = body.querySelector<HTMLImageElement>(`img[data-icon-key="${CSS.escape(key)}"]`);
          if (img) img.src = src;
          else render();
        })
        .catch(() => {})
        .finally(() => fetchingIcons.delete(key));
      if (queued >= 8) break;
    }
  }

  function renderIcon(match: LauncherMatch): HTMLElement {
    const { item } = match;
    const cachedSrc = item.iconPath && native ? convertFileSrc(item.iconPath) : item.iconRef ? resolvedIcons.get(iconKey(item.iconRef)) : undefined;
    const box = h("span", { class: "ln-ico", "aria-hidden": "true" });
    if (cachedSrc) {
      box.dataset.hasImg = "true";
      box.append(h("img", { class: "ln-app-img", src: cachedSrc, alt: "", ...(item.iconRef ? { "data-icon-key": iconKey(item.iconRef) } : {}) }));
    } else if (item.brand && BRANDS[item.brand]) {
      box.append(h("img", { class: "ln-brand-img", src: BRANDS[item.brand], alt: "", "data-brand": item.brand }));
    } else {
      box.append(icon(item.glyph));
    }
    if (item.badge) box.append(h("span", { class: "ln-badge" }, item.badge));
    else if (item.statusDot) box.append(h("span", { class: "ln-dot", "data-state": item.statusDot }));
    return box;
  }

  /**
   * The pills of a row and its default among them, apart from "See in Lazy Worker", which has its own key and icon.
   * After a misspelled search, `first` is -1 when that one is the default: a guess never turns off or quits anything.
   */
  function pills(match: LauncherMatch): { shown: LauncherItemAction[]; first: number; open?: LauncherItemAction } {
    const shown = shownActions(match.actions);
    const open = shown.length < match.actions.length ? match.actions.find(isOpenAction) : undefined;
    const preferred = match.actions[match.defaultActionIndex];
    // Library is a primary action alongside opening or creating a board.
    if (open?.id === "wb-in-app") shown.unshift(open);
    const first = shown.indexOf(preferred);
    return { shown, first: guessed ? first : Math.max(0, first), open };
  }

  function updateSelection(scroll: boolean): void {
    const rows = body.querySelectorAll<HTMLElement>(".ln-row");
    rows.forEach((row, index) => {
      const selected = index === selectedRow;
      row.setAttribute("aria-selected", String(selected));
      row.querySelectorAll<HTMLButtonElement>(".ln-act").forEach((button, at) => {
        const active = selected && at === selectedAction;
        if (active) {
          button.dataset.active = "true";
          button.setAttribute("aria-current", "true");
        } else {
          delete button.dataset.active;
          button.removeAttribute("aria-current");
        }
      });
      const open = row.querySelector<HTMLButtonElement>(".ln-open");
      if (open) {
        open.tabIndex = -1;
        if (selected && selectedAction < 0) open.dataset.active = "true";
        else delete open.dataset.active;
      }
      if (!selected) return;
      input.setAttribute("aria-activedescendant", row.id);
      if (!scroll) return;
      if (index === 0) {
        body.scrollTop = 0;
      } else {
        const previous = row.previousElementSibling;
        if (previous?.classList.contains("ln-section-label")) previous.scrollIntoView({ block: "nearest" });
        row.scrollIntoView({ block: "nearest" });
      }
    });
    if (rows.length === 0) input.removeAttribute("aria-activedescendant");
  }

  /** Whether this is the action that waits to run. */
  function waits(match: LauncherMatch, action: LauncherItemAction | undefined): boolean {
    return waiting !== undefined && waiting.match.item.id === match.item.id && waiting.action.id === action?.id;
  }

  /** The button of the action that waits says Cancel, over a bar that fills until it runs. */
  function paintWaiting(fluid: boolean, from?: Look): void {
    const changed: [HTMLElement, Look][] = [];
    body.querySelectorAll<HTMLElement>(".ln-row").forEach((row, index) => {
      const { shown } = pills(matches[index]);
      row.querySelectorAll<HTMLButtonElement>(".ln-act").forEach((button, at) => {
        const on = waits(matches[index], shown[at]);
        if (on === (button.dataset.waiting === "true")) return;
        if (fluid) changed.push([button, (on && from) || lookOf(button)]);
        const label = on ? t("cancel") : shown[at].label;
        button.title = label;
        button.setAttribute("aria-label", label);
        button.querySelector(".ln-act-label > span")!.textContent = label;
        button.querySelector(":scope > .lucide")?.replaceWith(icon(on ? "x" : shown[at].glyph));
        button.querySelector(".ln-wait")?.remove();
        if (on) {
          button.dataset.waiting = "true";
          const bar = h("span", { class: "ln-wait", "aria-hidden": "true" });
          bar.style.setProperty("--wait", `${WAIT_MS}ms`);
          // The rows can be drawn again while it waits: the bar goes on from where it was.
          bar.style.setProperty("--waited", `${Math.round(waiting!.since - performance.now())}ms`);
          button.append(bar);
        } else delete button.dataset.waiting;
      });
    });
    drawIcons();
    for (const [button, look] of changed) morph(button, look);
  }

  /** The selected button of the rows on screen. Drawn again with other words, it turns into them instead of jumping. */
  function selectedButton(): { item: string; at: number; label: string; waited: boolean; button: HTMLElement; look: Look } | undefined {
    const button = body.querySelectorAll(".ln-row")[selectedRow]?.querySelectorAll<HTMLElement>(".ln-act")[selectedAction];
    return button && { item: matches[selectedRow].item.id, at: selectedAction, label: button.title, waited: button.dataset.waiting === "true", button, look: lookOf(button) };
  }

  function render(): void {
    const before = selectedButton();
    const query = input.value;
    const words = launcherWords(t);
    const own = host.extra?.(query) ?? [];
    const items = host.engine === false ? [] : buildItems(host.snapshot(), words, host.meetingHits?.() ?? [], helpHits(t));
    // A word that a place of the panel shows is not misspelled, so it is searched as typed.
    const { matches: found, corrected } = own.some(match => match.item.section === "places")
      ? { matches: filterItems(items, query, 40, usage), corrected: [] }
      : searchItems(items, query, 40, usage);
    // What is learned from a misspelled query belongs to the words it was taken for.
    searched = corrected.length === 1 ? corrected[0] : query;
    guessed = corrected.length > 0;
    const taken = corrected.length > 0
      ? t("launcherCorrected").replace("{words}", corrected.map(reading => t("launcherCorrectedWords").replace("{words}", reading)).join(", ")) : "";
    if (taken) input.setAttribute("aria-description", taken);
    else input.removeAttribute("aria-description");
    // A heading shows once: the matches of a section sit together.
    const sections = query.trim().length === 0 || found.length + own.length > 4;
    matches = [...(sections ? groupBySection(found) : found), ...own];
    // Late meeting hits and device snapshots can reorder both rows and actions.
    const chosenRow = tabChoice ? matches.findIndex(match => match.item.id === tabChoice?.item) : -1;
    if (chosenRow >= 0) selectedRow = chosenRow;
    if (selectedRow >= matches.length) selectedRow = 0;
    const current = matches[selectedRow] ? pills(matches[selectedRow]) : undefined;
    const chosenAction = chosenRow >= 0 ? current?.shown.findIndex(action => action.id === tabChoice?.action) : -1;
    if (chosenAction === undefined || chosenAction < 0) {
      tabChoice = undefined;
      selectedAction = current?.first ?? 0;
    } else {
      selectedAction = chosenAction;
    }

    if (matches.length === 0) {
      body.replaceChildren(h("div", { class: "ln-empty" }, t("launcherNoResults")));
      input.removeAttribute("aria-activedescendant");
      host.drawn?.();
      return;
    }

    const fragment = document.createDocumentFragment();
    if (taken) fragment.append(h("p", { class: "ln-corrected", role: "presentation" }, taken));
    let lastSection: LauncherSection | null = null;
    matches.forEach((match, rowIndex) => {
      if (sections && match.item.section !== lastSection) {
        lastSection = match.item.section;
        fragment.append(h("p", { class: "ln-section-label", role: "presentation" }, t(SECTION_KEYS[lastSection])));
      }
      const { shown, first, open } = pills(match);
      const buttons = shown.map((action, at) => {
        const button = h("button", {
          type: "button", class: "ln-act", tabindex: "-1",
          title: action.label, "aria-label": action.label,
          ...(at === first ? { "data-primary": "true" } : {}),
          ...(action.tone ? { "data-tone": action.tone } : {}),
          ...(action.keepLabel ? { "data-keep-label": "true" } : {}),
        }, icon(action.glyph), h("span", { class: "ln-act-label" }, h("span", {}, action.label))) as HTMLButtonElement;
        button.addEventListener("mousedown", event => event.preventDefault());
        button.addEventListener("click", event => {
          event.stopPropagation();
          const look = lookOf(button);
          tabChoice = undefined;
          selectedRow = rowIndex;
          selectedAction = at;
          updateSelection(false);
          press(match, action, event.detail > 1, look);
        });
        return button;
      });
      const openButton = open && !shown.includes(open) ? h("button", {
        type: "button", class: "ln-open", tabindex: "-1", title: open.label, "aria-label": open.label,
      }, icon("arrow-up-right")) as HTMLButtonElement : undefined;
      openButton?.addEventListener("mousedown", event => event.preventDefault());
      openButton?.addEventListener("click", event => {
        event.stopPropagation();
        press(match, open!);
      });
      // A device is named only on a row about another device: what is on this one needs no name.
      const origin = match.item.origin.kind === "remote" && match.item.section !== "devices"
        ? h("span", { class: "ln-origin", "data-kind": "remote", title: match.item.origin.label }, icon("laptop"), h("span", { class: "ln-origin-text" }, match.item.origin.label)) : undefined;
      const row = h("div", { id: `ln-row-${rowIndex}`, class: "ln-row", role: "option", "aria-selected": String(rowIndex === selectedRow) },
        renderIcon(match),
        h("div", { class: "ln-meta" },
          h("div", { class: "ln-title-line" }, h("span", { class: "ln-title" }, match.item.title), origin),
          match.item.subtitle ? h("div", { class: "ln-sub-line" }, h("span", { class: "ln-sub" }, match.item.subtitle)) : undefined),
        h("div", { class: "ln-actions" }, ...buttons, ...(openButton ? [openButton] : [])));

      row.addEventListener("pointermove", event => {
        // Ignore the pointermove that WebKit fires when keyboard scrolling slides a row under a still cursor.
        if (lastPointerX === -1 && lastPointerY === -1) {
          lastPointerX = event.clientX;
          lastPointerY = event.clientY;
          return;
        }
        if (Math.hypot(event.clientX - lastPointerX, event.clientY - lastPointerY) < 2) return;
        lastPointerX = event.clientX;
        lastPointerY = event.clientY;
        if (body.dataset.nav === "keyboard") delete body.dataset.nav;
        if (selectedRow !== rowIndex) {
          tabChoice = undefined;
          selectedRow = rowIndex;
          selectedAction = first;
          updateSelection(false);
        }
      });
      row.addEventListener("mousedown", event => event.preventDefault());
      row.addEventListener("click", event => {
        selectedRow = rowIndex;
        const action = shown[selectedAction] ?? shown[first] ?? open;
        if (action) press(match, action, event.detail > 1);
      });
      fragment.append(row);
    });
    body.replaceChildren(fragment);
    drawIcons();
    if (waiting) paintWaiting(false);
    updateSelection(false);
    // An action that ended can leave its place to another one, such as Quit to Open.
    const next = before && selectedButton();
    if (before && next && next.item === before.item && next.label !== before.label && (next.at === before.at || before.waited)) morph(next.button, before.look);
    hydrateIcons(matches.slice(0, 12));
    host.drawn?.();
  }

  async function execute(exec: LauncherExec): Promise<string> {
    if (exec.kind === "navigate") {
      exec.open();
      return t("launcherDone");
    }
    if (exec.kind === "openInApp" && host.openRoute) {
      host.openRoute(exec.route);
      return t("launcherDone");
    }
    if (!native) return (await import("./launcher-preview")).executePreview(host.snapshot(), exec, t);
    switch (exec.kind) {
      case "useApp":
        await desktop.useApplication(exec.deviceId, exec.bundleId);
        return t("launcherOpeningOn").replace("{app}", exec.appName).replace("{device}", exec.deviceName);
      case "endMirror":
        await desktop.endAppMirror(exec.deviceId, exec.bundleId);
        return t("launcherClosedMirror").replace("{app}", exec.appName);
      case "openRemoteApp":
        await desktop.remoteOpenApplication(exec.deviceId, exec.bundleId);
        return t("launcherOpeningOn").replace("{app}", exec.appName).replace("{device}", exec.deviceName);
      case "quitRemoteApp":
        await desktop.remoteQuitApplication(exec.deviceId, exec.bundleId);
        return t("launcherQuitSent").replace("{app}", exec.appName);
      case "launchAiApp":
        if (exec.withProvider) await desktop.launchWithProvider(exec.id, null);
        else await desktop.launchProxyApp(exec.id);
        return t("launcherOpening").replace("{name}", exec.name);
      case "copyAiCommand":
        await desktop.copyProxyCommand(exec.id);
        return t("launcherCopied").replace("{name}", exec.name);
      case "setTool":
        await desktop.setToolActive(exec.tool, exec.active);
        return `${exec.name}: ${exec.active ? t("manual") : t("off")}`;
      case "startCaffeinateFor":
        await desktop.startCaffeinateFor(exec.seconds);
        return `${exec.name}: ${t("manual")}`;
      case "startSelected":
        await desktop.startSelectedTools();
        return t("launcherDone");
      case "stopSelected":
        await desktop.stopSelectedTools();
        return t("launcherDone");
      case "setProvider":
        if (exec.deviceId) await desktop.remoteSetProviderActive(exec.deviceId, exec.id, exec.active);
        else await desktop.setProviderActive(exec.id, exec.active);
        return `${exec.name}: ${exec.active ? t("manual") : t("off")}`;
      case "setRemotePassThrough":
        await desktop.remoteSetToolActive(exec.deviceId, "proxy", exec.active);
        return `${exec.deviceName}: ${exec.active ? t("manual") : t("off")}`;
      case "runAction":
        await desktop.runAction(exec.deviceId ?? null, exec.id);
        return t("launcherRunningAction").replace("{name}", exec.name);
      case "openScreen":
        await desktop.openScreen(exec.deviceId);
        return t("launcherOpening").replace("{name}", exec.deviceName);
      case "openShell":
        await desktop.openShell(exec.deviceId);
        return t("launcherOpening").replace("{name}", exec.deviceName);
      case "openDeviceWindow":
        await desktop.openRemoteWindow(exec.deviceId);
        return t("launcherOpening").replace("{name}", exec.deviceName);
      case "checkDevice": {
        const online = await desktop.checkDevice(exec.deviceId);
        if (online) void desktop.refreshLauncher().catch(() => {});
        return `${exec.deviceName}: ${online ? t("deviceOnline") : t("deviceOffline")}`;
      }
      case "pauseRecording":
        await desktop.pauseMeetingRecording(exec.paused);
        return exec.paused ? t("homeRecordingPaused") : t("meetingLiveRecording");
      case "resumeRecording":
        await desktop.resumeMeetingRecording(exec.id);
        return t("meetingLiveRecording");
      case "answerMeeting":
        await desktop.answerMeetingPrompt(exec.record);
        return t("launcherDone");
      case "stopRecording":
        await desktop.stopMeetingRecording();
        return t("launcherDone");
      case "showMeetingWindow":
        await desktop.showMeetingWindow();
        return t("launcherDone");
      case "openMeeting":
        await desktop.openMeetingInApp(exec.id);
        return t("launcherDone");
      case "startWhiteboardScreen":
        await desktop.startWhiteboardScreen();
        return t("launcherDone");
      case "openWhiteboardBoard":
        await desktop.openWhiteboardBoard(false);
        return t("launcherDone");
      case "newWhiteboardBoard": {
        const created = await desktop.createWhiteboardBoard(t("wbUntitled"), null, defaultBoardPaper());
        await desktop.openWhiteboardBoard(false, created.summary.id);
        return t("launcherDone");
      }
      case "openInApp":
        await desktop.openInApp(exec.route);
        return t("launcherDone");
    }
  }

  function stopWaiting(): typeof waiting {
    const was = waiting;
    if (!was) return undefined;
    window.clearTimeout(was.timer);
    waiting = undefined;
    spoken.textContent = "";
    return was;
  }

  /** Runs what waits, now: its time is up, or the person left or went on to another action. */
  async function finishWaiting(): Promise<void> {
    const was = stopWaiting();
    if (!was) return;
    // Most actions end at once and the row is drawn again with the next one. A slow one gets its own words back first.
    const slow = window.setTimeout(() => paintWaiting(true), 300);
    await working;
    await run(was.match, was.action, was.query);
    window.clearTimeout(slow);
    paintWaiting(true);
  }

  /**
   * What the person presses. An action that ends something waits first, and the same press again cancels it. `same` is a
   * held key or the second click of a double click: still the same press. `look` is how the button was before it was selected.
   */
  function press(match: LauncherMatch, action: LauncherItemAction, same = false, look?: Look): void {
    if (waits(match, action)) {
      if (!same && stopWaiting()) paintWaiting(true);
      return;
    }
    if (waiting) {
      if (!same) void finishWaiting().then(() => press(match, action, false, look));
      return;
    }
    if (working) return;
    if (!waitsToRun(action.exec)) {
      void run(match, action);
      return;
    }
    waiting = { match, action, query: searched, since: performance.now(), timer: window.setTimeout(() => void finishWaiting(), WAIT_MS) };
    selectedAction = pills(match).shown.indexOf(action);
    // The rows can be drawn again while it waits: the selection stays on what cancels it.
    tabChoice = { item: match.item.id, action: action.id };
    updateSelection(false);
    paintWaiting(true, look);
    spoken.textContent = t("launcherWaiting").replace("{action}", action.label).replace("{name}", match.item.title);
  }

  function run(match: LauncherMatch, action: LauncherItemAction, query = searched): Promise<void> {
    return working ??= start(match, action, query).finally(() => { working = undefined; });
  }

  async function start(match: LauncherMatch, action: LauncherItemAction, query: string): Promise<void> {
    host.busy(true);
    host.say(`${action.label}…`);
    // Going to a place closes the surface first, as the place takes the focus.
    const closesFirst = action.closes && (action.exec.kind === "navigate" || (action.exec.kind === "openInApp" && Boolean(host.openRoute)));
    const learn = () => {
      usage = recordUsage(usage, match.item.id, action.id, query);
      saveUsage(usage);
    };
    try {
      if (closesFirst) {
        learn();
        await host.close(action);
      }
      const done = await execute(action.exec);
      if (closesFirst) return;
      learn();
      if (action.closes) {
        await host.close(action);
        return;
      }
      host.say(done, "ok", 2600);
      await host.refresh();
      if (native && ["openRemoteApp", "quitRemoteApp", "endMirror"].includes(action.exec.kind)) void desktop.refreshLauncher().catch(() => {});
    } catch (error) {
      if (error === "panelHiddenWhileSharing" && host.panelHidden) {
        host.panelHidden(() => void stopHiding(match, action));
      } else host.say(errorText(error, t, action.exec), "error", 4500);
    } finally {
      host.busy(false);
    }
  }

  /** Turns the hiding off, as its switch in Settings does, and runs the action that waited for it. */
  async function stopHiding(match: LauncherMatch, action: LauncherItemAction): Promise<void> {
    try {
      await desktop.saveHideWhileSharing(false);
    } catch (error) {
      host.say(errorText(error, t), "error", 4500);
      return;
    }
    await run(match, action);
  }

  function move(step: number): void {
    if (matches.length === 0) return;
    body.dataset.nav = "keyboard";
    tabChoice = undefined;
    selectedRow = (selectedRow + step + matches.length) % matches.length;
    selectedAction = pills(matches[selectedRow]).first;
    updateSelection(true);
  }

  return {
    render,
    /** The next words start from the first row. */
    reset(): void {
      tabChoice = undefined;
      selectedRow = 0;
      lastPointerX = -1;
      lastPointerY = -1;
      body.dataset.nav = "keyboard";
    },
    /** The person leaves the search, so nobody will cancel what waits: it runs. */
    leave(): void {
      void finishWaiting();
    },
    /** Moves through the rows and runs them: ↑↓, ⇥, ↵, ⌘↵ and ⌘1 to ⌘3. True when the key was for the rows. */
    key(event: KeyboardEvent): boolean {
      if (event.isComposing) return false;
      const match = matches[selectedRow];
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        move(event.key === "ArrowDown" ? 1 : -1);
        return true;
      }
      if (event.key === "Tab") {
        const { shown } = match ? pills(match) : { shown: [] };
        if (shown.length === 0 || (shown.length === 1 && selectedAction === 0)) return false;
        event.preventDefault();
        body.dataset.nav = "keyboard";
        // From "See in Lazy Worker", Tab goes to the first pill and Shift+Tab to the last.
        selectedAction = (Math.max(selectedAction, event.shiftKey ? 0 : -1) + (event.shiftKey ? -1 : 1) + shown.length) % shown.length;
        tabChoice = { item: match.item.id, action: shown[selectedAction].id };
        updateSelection(false);
        return true;
      }
      if (event.key === "Enter" && match) {
        const { shown, open } = pills(match);
        const action = commandDown(event) ? open : shown[selectedAction] ?? open;
        if (!action) return commandDown(event);
        event.preventDefault();
        press(match, action, event.repeat);
        return true;
      }
      // ⌘1, ⌘2 and ⌘3 (Ctrl on Windows) run the first, second and third pill of the selected row.
      if (commandDown(event) && !event.altKey && !(event.metaKey && event.ctrlKey) && !event.shiftKey && ["1", "2", "3"].includes(event.key) && match) {
        const action = pills(match).shown[Number(event.key) - 1];
        if (!action) return true;
        event.preventDefault();
        selectedAction = Number(event.key) - 1;
        updateSelection(false);
        press(match, action, event.repeat);
        return true;
      }
      return false;
    },
  };
}
