import "../ui/palette.css";
import "./launcher.css";
import { convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AppWindow,
  ArrowUpRight,
  BookOpen,
  Check,
  Coffee,
  Copy,
  ExternalLink,
  FileText,
  Globe,
  Laptop,
  LoaderCircle,
  Mic,
  Monitor,
  MousePointer2,
  PanelTop,
  Pause,
  Play,
  Power,
  Radio,
  RefreshCw,
  Search,
  Server,
  Sparkles,
  Square,
  Terminal,
  TriangleAlert,
  X,
  Zap,
  createIcons,
} from "lucide";
import claudeBrand from "../assets/brands/claude.svg";
import openaiBrand from "../assets/brands/openai.svg";
import lazyWorkerLogo from "../assets/logo.png";
import { desktop, type LauncherSnapshot } from "../bridge/desktop";
import { meetingTitle } from "../bridge/meeting-title";
import { native } from "../bridge/preview/base";
import { messages, type Language, type Message } from "../i18n/messages";
import { h, icon, setIconRenderer } from "../ui/dom";
import { hideNow } from "../ui/motion";
import {
  buildItems,
  emptyUsage,
  filterItems,
  groupBySection,
  recordUsage,
  type LauncherExec,
  type LauncherItemAction,
  type LauncherMatch,
  type LauncherSection,
  type LauncherUsage,
  type LauncherWords,
  type HelpHit,
  type MeetingHit,
} from "./launcher-engine";
import { articles } from "../help/articles";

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

const ICONS = {
  AppWindow,
  ArrowUpRight,
  BookOpen,
  Check,
  Coffee,
  Copy,
  ExternalLink,
  FileText,
  Globe,
  Laptop,
  LoaderCircle,
  Mic,
  Monitor,
  MousePointer2,
  PanelTop,
  Pause,
  Play,
  Power,
  Radio,
  RefreshCw,
  Search,
  Server,
  Sparkles,
  Square,
  Terminal,
  TriangleAlert,
  X,
  Zap,
};
const ICON_ATTRS = { "aria-hidden": "true", "stroke-width": 1.75 };
const BRANDS: Record<string, string> = { claude: claudeBrand, openai: openaiBrand };

function drawIcons(): void {
  createIcons({ icons: ICONS, attrs: ICON_ATTRS });
  for (const drawn of document.querySelectorAll("svg[data-lucide]")) drawn.removeAttribute("data-lucide");
}
setIconRenderer(drawIcons);

const SECTION_KEYS: Record<LauncherSection, Message> = {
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
};

function samplePreviewSnapshot(): LauncherSnapshot {
  return {
    look: "glass",
    refreshing: false,
    statuses: {
      caffeinate: { mode: "manual", supported: true, secondsLeft: null, elapsedSeconds: 940, error: null },
      activity: { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null },
      proxy: { mode: "off", supported: true, secondsLeft: null, elapsedSeconds: null, error: null },
      meetings: { mode: "manual", supported: true, secondsLeft: null, elapsedSeconds: 300, error: null },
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
      { id: "claude-code", name: "Claude Code", icon: "sparkles", custom: false, quickStart: true, route: { kind: "provider", server: "p-anthropic" } },
      { id: "codex-app", name: "Codex App", icon: "terminal", custom: false, quickStart: false, route: { kind: "plan" } },
      { id: "codex-code", name: "Codex Code", icon: "terminal", custom: false, quickStart: false, route: { kind: "plan" } },
    ],
    proxyInstalls: {
      claudeCode: true,
      claudeApp: true,
      codexCode: true,
      codexApp: true,
      claudeAppRunning: false,
      codexAppRunning: false,
    },
    providers: [
      { id: "p-anthropic", name: "Anthropic", template: "anthropic", icon: "claude", on: true, hasKey: true },
      { id: "p-openrouter", name: "OpenRouter", template: "openrouter", icon: "openrouter", on: false, hasKey: true },
    ],
    localActions: [
      { id: "a-docker", name: "Clean Docker", description: "Prune stopped containers" },
    ],
    devices: [
      {
        id: "mac-mini",
        name: "Mac Mini",
        kind: "desktop",
        online: true,
        pinnedApps: ["com.microsoft.teams2", "com.tinyspeck.slackmacgap"],
        loading: false,
        capabilities: ["applications", "useApplications", "actions", "screen", "passThrough", "providers"],
        shellActive: true,
        apps: [
          { bundleId: "com.microsoft.teams2", name: "Microsoft Teams", version: "24.1", open: true, badge: "3" },
          { bundleId: "com.tinyspeck.slackmacgap", name: "Slack", version: "4.38", open: true },
          { bundleId: "com.apple.Safari", name: "Safari", version: "18.0", open: false },
          { bundleId: "com.anthropic.claudefordesktop", name: "Claude", version: "1.2", open: false },
        ],
        actions: [{ id: "ra-staging", name: "Restart Staging", description: "Docker compose up -d" }],
        passThroughOn: true,
        remotePower: true,
        providers: [],
      },
      {
        id: "macbook-work",
        name: "MacBook Trabajo",
        kind: "laptop",
        online: true,
        pinnedApps: ["com.microsoft.teams2"],
        loading: false,
        capabilities: ["applications", "useApplications", "screen"],
        shellActive: false,
        apps: [
          { bundleId: "com.microsoft.teams2", name: "Microsoft Teams", version: "24.1", open: false },
          { bundleId: "com.linear", name: "Linear", version: "1.26", open: true },
        ],
        actions: [],
        remotePower: false,
        providers: [],
      },
    ],
    mirrors: [],
  };
}

function resolveTheme(theme: "system" | "light" | "dark"): "light" | "dark" {
  if (theme === "light" || theme === "dark") return theme;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function applyTheme(theme: "system" | "light" | "dark"): void {
  const resolved = resolveTheme(theme);
  document.documentElement.dataset.theme = resolved;
  try {
    const savedGlass = localStorage.getItem("lazy-worker-glass");
    if (savedGlass) {
      const value = Number(savedGlass);
      if (Number.isFinite(value) && value >= 15 && value <= 98) {
        document.documentElement.style.setProperty("--glass-alpha", String(value / 100));
      }
    }
  } catch {
    // Keep default palette opacity.
  }
}

async function resolveLanguage(language: Language | "system"): Promise<Language> {
  if (language === "en" || language === "es") return language;
  return desktop.getSystemLanguage();
}

function launcherWords(t: (key: Message) => string): LauncherWords {
  return {
    useHere: t("launcherUseHere"),
    closeMirror: t("launcherCloseMirror"),
    openHere: t("launcherOpenHere"),
    openThere: t("launcherOpenThere"),
    openOn: device => t("launcherOpenOn").replace("{device}", device),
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
    appearActive: t("activity"),
    sharedInternet: t("proxy"),
    detectMeetings: t("meetingsDetection"),
    quickStart: t("quickStart"),
    recordMeeting: t("homeRecord"),
    recordingLive: t("meetingLiveRecording"),
    recordingPaused: t("homeRecordingPaused"),
    thisDevice: t("thisDevice"),
    providerServer: t("launcherProvider"),
    aiProvider: t("launcherAiProvider"),
    actionLocal: t("thisDevice"),
    read: t("helpLauncherRead"),
    help: t("help"),
  };
}

/** The articles of Help, in the language of the launcher, for its search. */
function helpHits(t: (key: Message) => string): HelpHit[] {
  return articles.map(article => ({
    id: article.id,
    title: t(article.title),
    subtitle: t(article.summary),
    keywords: article.steps.map(step => t(step.title)),
  }));
}

function errorText(error: unknown, t: (key: Message) => string): string {
  if (typeof error === "string" && error in messages.en) {
    return t(error as Message);
  }
  return t("launcherActionFailed");
}

export async function mountLauncher(root: HTMLElement): Promise<void> {
  const isPreview = !native;
  if (isPreview) document.documentElement.toggleAttribute("data-preview", true);

  let language: Language = "en";
  let themePref: "system" | "light" | "dark" = "system";
  const t = (key: Message): string => messages[language][key] ?? messages.en[key];

  async function syncViewer(): Promise<void> {
    try {
      const viewer = await desktop.getViewer();
      themePref = viewer.theme;
      applyTheme(themePref);
      language = await resolveLanguage(viewer.language);
      document.documentElement.lang = language;
    } catch {
      applyTheme("system");
    }
  }

  await syncViewer();

  const mediaDark = window.matchMedia("(prefers-color-scheme: dark)");
  mediaDark.addEventListener("change", () => applyTheme(themePref));

  let snapshot: LauncherSnapshot = isPreview
    ? samplePreviewSnapshot()
    : {
        look: null,
        refreshing: true,
        statuses: {
          caffeinate: { mode: "off", supported: false, secondsLeft: null, elapsedSeconds: null, error: null },
          activity: { mode: "off", supported: false, secondsLeft: null, elapsedSeconds: null, error: null },
          proxy: { mode: "off", supported: false, secondsLeft: null, elapsedSeconds: null, error: null },
          meetings: { mode: "off", supported: false, secondsLeft: null, elapsedSeconds: null, error: null },
        },
        quickStart: { activity: false, caffeinate: false, proxy: false, canStartSelected: false, canStopSelected: false },
        meetings: { supported: false, floatingHidden: false, vaultUnlocked: false },
        proxyApps: [],
        proxyInstalls: { claudeCode: false, claudeApp: false, codexCode: false, codexApp: false, claudeAppRunning: false, codexAppRunning: false },
        providers: [],
        localActions: [],
        devices: [],
        mirrors: [],
      };

  let usage: LauncherUsage = loadUsage();
  let matches: LauncherMatch[] = [];
  let selectedRow = 0;
  let selectedAction = 0;
  let lastPointerX = -1;
  let lastPointerY = -1;
  let keyboardNav = true;
  let meetingHits: MeetingHit[] = [];
  let meetingSerial = 0;
  let meetingTimer: number | undefined;
  let feedbackTimer: number | undefined;
  let busy = false;
  const resolvedIcons = new Map<string, string>();
  const fetchingIcons = new Set<string>();

  // --- Build DOM ---------------------------------------------------------------------------------------------------

  const input = h("input", {
    type: "text",
    class: "ln-input",
    autocomplete: "off",
    autocorrect: "off",
    autocapitalize: "off",
    spellcheck: "false",
    role: "combobox",
    "aria-autocomplete": "list",
    "aria-expanded": "true",
    "aria-controls": "ln-results",
  }) as HTMLInputElement;

  const searchIcon = h("span", { class: "ln-search-icon", "aria-hidden": "true" }, icon("search"));
  const syncBadge = h("span", { class: "ln-sync", "data-busy": "false", "aria-hidden": "true" }, icon("loader-circle"));
  const clearBtn = h("button", { type: "button", class: "ln-clear", tabindex: "-1" }, icon("x")) as HTMLButtonElement;
  hideNow(clearBtn, true);
  const escBtn = h("button", { type: "button", class: "ln-esc", tabindex: "-1" }, "Esc") as HTMLButtonElement;

  const head = h(
    "div",
    { class: "ln-head" },
    searchIcon,
    input,
    syncBadge,
    clearBtn,
    escBtn,
  );

  const body = h("div", { class: "ln-body", id: "ln-results", role: "listbox" });
  const brand = h(
    "div",
    { class: "ln-brand", "data-tauri-drag-region": "" },
    h("img", { class: "ln-logo", src: lazyWorkerLogo, alt: "" }),
    h("span", { class: "ln-brand-name" }, "Lazy Worker"),
  );
  const feedback = h("span", { class: "ln-feedback", role: "status", "aria-live": "polite" });
  const footLeft = h("div", { class: "ln-foot-left", "data-tauri-drag-region": "" }, brand, feedback);
  const hintRun = h("span", { class: "ln-hint" }, h("span", { class: "ln-key" }, "↵"), h("span"));
  const hintSwitch = h("span", { class: "ln-hint" }, h("span", { class: "ln-key" }, "⇥"), h("span"));
  const hintNav = h("span", { class: "ln-hint" }, h("span", { class: "ln-key" }, "↑↓"));
  const foot = h("div", { class: "ln-foot", "data-tauri-drag-region": "" }, footLeft, h("div", { class: "ln-hints" }, hintRun, hintSwitch, hintNav));

  root.replaceChildren(head, body, foot);
  drawIcons();

  function focusInput(): void {
    window.focus();
    input.focus({ preventScroll: true });
  }

  function updateChromeText(): void {
    input.placeholder = t("launcherPlaceholder");
    input.setAttribute("aria-label", t("launcherPlaceholder"));
    clearBtn.setAttribute("aria-label", t("notificationsClearYes"));
    escBtn.setAttribute("aria-label", t("close"));
    hintRun.lastElementChild!.textContent = t("launcherHintRun");
    hintSwitch.lastElementChild!.textContent = t("launcherHintSwitch");
  }
  updateChromeText();

  function setFeedback(text: string, tone: "neutral" | "ok" | "error" = "neutral", autoClearMs = 0): void {
    window.clearTimeout(feedbackTimer);
    // A result carries a mark: a check once it is done, a warning when it failed.
    const mark = tone === "ok" ? "check" : tone === "error" ? "triangle-alert" : undefined;
    feedback.replaceChildren(...(text && mark ? [icon(mark)] : []), ...(text ? [h("span", {}, text)] : []));
    if (text && mark) drawIcons();
    hideNow(brand, text.length > 0);
    if (tone === "neutral") feedback.removeAttribute("data-tone");
    else feedback.dataset.tone = tone;
    if (autoClearMs > 0) {
      feedbackTimer = window.setTimeout(() => {
        feedback.replaceChildren();
        feedback.removeAttribute("data-tone");
        hideNow(brand, false);
      }, autoClearMs);
    }
  }

  const MAX_BODY_HEIGHT = 408;
  function measureHeight(): number {
    const headHeight = head.offsetHeight || 58;
    const footHeight = foot.offsetHeight || 38;
    const bodyHeight = Math.min(body.scrollHeight, MAX_BODY_HEIGHT);
    return Math.ceil(headHeight + bodyHeight + footHeight + 2);
  }

  let resizeFrame: number | undefined;
  function scheduleResize(): void {
    if (!native) return;
    if (resizeFrame !== undefined) window.cancelAnimationFrame(resizeFrame);
    resizeFrame = window.requestAnimationFrame(() => {
      resizeFrame = undefined;
      const measured = measureHeight();
      if (measured > 0) void desktop.resizeLauncher(measured).catch(() => {});
    });
  }

  function iconKey(ref: { deviceId: string; bundleId: string; version: string }): string {
    return `${ref.deviceId}:${ref.bundleId}:${ref.version}`;
  }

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
          if (img) {
            img.src = src;
          } else {
            renderList();
          }
        })
        .catch(() => {})
        .finally(() => fetchingIcons.delete(key));
      if (queued >= 8) break;
    }
  }

  function renderIcon(match: LauncherMatch): HTMLElement {
    const { item } = match;
    const cachedSrc = item.iconPath && native
      ? convertFileSrc(item.iconPath)
      : item.iconRef
        ? resolvedIcons.get(iconKey(item.iconRef))
        : undefined;
    const box = h("span", { class: "ln-ico", "aria-hidden": "true" });

    if (cachedSrc) {
      box.dataset.hasImg = "true";
      box.append(h("img", {
        class: "ln-app-img",
        src: cachedSrc,
        alt: "",
        ...(item.iconRef ? { "data-icon-key": iconKey(item.iconRef) } : {}),
      }));
    } else if (item.brand && BRANDS[item.brand]) {
      box.append(h("img", {
        class: "ln-brand-img",
        src: BRANDS[item.brand],
        alt: "",
        "data-brand": item.brand,
      }));
    } else {
      box.append(icon(item.glyph));
    }

    if (item.badge) {
      box.append(h("span", { class: "ln-badge" }, item.badge));
    } else if (item.statusDot) {
      box.append(h("span", { class: "ln-dot", "data-state": item.statusDot }));
    }
    return box;
  }

  function updateSelectionDom(scrollIntoView: boolean): void {
    const rows = body.querySelectorAll<HTMLElement>(".ln-row");
    rows.forEach((row, index) => {
      const isSelected = index === selectedRow;
      row.setAttribute("aria-selected", String(isSelected));
      const buttons = row.querySelectorAll<HTMLButtonElement>(".ln-act");
      buttons.forEach((btn, actIndex) => {
        const isActive = isSelected && actIndex === selectedAction;
        if (isActive) {
          btn.dataset.active = "true";
          btn.setAttribute("aria-current", "true");
        } else {
          delete btn.dataset.active;
          btn.removeAttribute("aria-current");
        }
      });
      if (isSelected) {
        input.setAttribute("aria-activedescendant", row.id);
        if (scrollIntoView) {
          if (index === 0) {
            body.scrollTop = 0;
          } else {
            const prev = row.previousElementSibling;
            if (prev?.classList.contains("ln-section-label")) {
              prev.scrollIntoView({ block: "nearest" });
            }
            row.scrollIntoView({ block: "nearest" });
          }
        }
      }
    });
    if (rows.length === 0) input.removeAttribute("aria-activedescendant");
  }

  function renderList(): void {
    const query = input.value;
    const hasQuery = query.length > 0;
    hideNow(clearBtn, !hasQuery);
    searchIcon.dataset.active = String(hasQuery);
    syncBadge.dataset.busy = String(snapshot.refreshing || busy);

    const items = buildItems(snapshot, launcherWords(t), meetingHits, helpHits(t));
    matches = filterItems(items, query, 40, usage);
    // A heading shows once: the matches of a section sit together.
    if (query.trim().length === 0 || matches.length > 4) matches = groupBySection(matches);

    if (selectedRow >= matches.length) selectedRow = 0;
    const currentMatch = matches[selectedRow];
    if (currentMatch) {
      selectedAction = currentMatch.defaultActionIndex;
    } else {
      selectedAction = 0;
    }

    if (matches.length === 0) {
      body.replaceChildren(h("div", { class: "ln-empty" }, t("launcherNoResults")));
      input.removeAttribute("aria-activedescendant");
      scheduleResize();
      return;
    }

    const fragment = document.createDocumentFragment();
    let lastSection: LauncherSection | null = null;
    const showSections = query.trim().length === 0 || matches.length > 4;

    matches.forEach((match, rowIndex) => {
      if (showSections && match.item.section !== lastSection) {
        lastSection = match.item.section;
        fragment.append(h("p", { class: "ln-section-label", role: "presentation" }, t(SECTION_KEYS[lastSection])));
      }

      const actionsBox = h(
        "div",
        { class: "ln-actions" },
        ...match.actions.map((action, actIndex) => {
          const btn = h(
            "button",
            {
              type: "button",
              class: "ln-act",
              tabindex: "-1",
              ...(actIndex === match.defaultActionIndex ? { "data-primary": "true" } : {}),
              ...(action.tone ? { "data-tone": action.tone } : {}),
            },
            icon(action.glyph),
            h("span", {}, action.label),
          ) as HTMLButtonElement;
          btn.addEventListener("mousedown", event => event.preventDefault());
          btn.addEventListener("click", event => {
            event.stopPropagation();
            selectedRow = rowIndex;
            selectedAction = actIndex;
            updateSelectionDom(false);
            void runAction(match.item.id, action);
          });
          return btn;
        }),
      );

      const showOriginChip = match.item.section !== "devices";
      const subLine = h(
        "div",
        { class: "ln-sub-line" },
        showOriginChip
          ? h(
            "span",
            { class: "ln-origin", "data-kind": match.item.origin.kind },
            match.item.origin.kind === "remote" ? icon("laptop") : undefined,
            h("span", {}, match.item.origin.label),
          )
          : undefined,
        match.item.subtitle ? h("span", { class: "ln-sub" }, match.item.subtitle) : undefined,
      );

      const row = h(
        "div",
        {
          id: `ln-row-${rowIndex}`,
          class: "ln-row",
          role: "option",
          "aria-selected": String(rowIndex === selectedRow),
        },
        renderIcon(match),
        h(
          "div",
          { class: "ln-meta" },
          h("span", { class: "ln-title" }, match.item.title),
          subLine,
        ),
        actionsBox,
      );

      row.addEventListener("pointermove", event => {
        // Ignore synthetic pointermove fired by WebKit when keyboard scroll slides a new row under a stationary cursor.
        if (lastPointerX === -1 && lastPointerY === -1) {
          lastPointerX = event.clientX;
          lastPointerY = event.clientY;
          return;
        }
        const moved = Math.hypot(event.clientX - lastPointerX, event.clientY - lastPointerY);
        if (moved < 2) return;
        lastPointerX = event.clientX;
        lastPointerY = event.clientY;
        if (keyboardNav) {
          keyboardNav = false;
          delete body.dataset.nav;
        }
        if (selectedRow !== rowIndex) {
          selectedRow = rowIndex;
          selectedAction = match.defaultActionIndex;
          updateSelectionDom(false);
        }
      });
      row.addEventListener("mousedown", event => event.preventDefault());
      row.addEventListener("click", () => {
        selectedRow = rowIndex;
        const action = match.actions[selectedAction] ?? match.actions[match.defaultActionIndex];
        if (action) void runAction(match.item.id, action);
      });

      fragment.append(row);
    });

    body.replaceChildren(fragment);
    drawIcons();
    updateSelectionDom(false);
    hydrateIcons(matches.slice(0, 12));
    scheduleResize();
  }

  function scheduleMeetingSearch(): void {
    window.clearTimeout(meetingTimer);
    const token = ++meetingSerial;
    const query = input.value.trim();
    if (!query || query.length < 2 || !snapshot.meetings.vaultUnlocked) {
      if (meetingHits.length > 0) {
        meetingHits = [];
        renderList();
      }
      return;
    }
    meetingTimer = window.setTimeout(async () => {
      try {
        if (isPreview) return;
        const { hits } = await desktop.searchMeetings(query);
        if (token !== meetingSerial) return;
        const seen = new Set<string>();
        const next: MeetingHit[] = [];
        for (const { item, kind } of hits) {
          if (seen.has(item.id)) continue;
          seen.add(item.id);
          const place = kind === "transcript" ? t("docTranscript") : kind === "notes" ? t("docNotes") : t("meetings");
          next.push({ id: item.id, title: meetingTitle(item, t), subtitle: place });
          if (next.length >= 6) break;
        }
        meetingHits = next;
        renderList();
      } catch {
        // Vault may have locked in the meantime; ignore silently.
      }
    }, 150);
  }

  async function refreshSnapshot(): Promise<void> {
    if (isPreview) {
      renderList();
      return;
    }
    try {
      snapshot = await desktop.getLauncherSnapshot();
      if (snapshot.look) document.documentElement.dataset.look = snapshot.look;
      renderList();
    } catch {
      // Keep last known snapshot.
    }
  }

  async function executePreview(exec: LauncherExec): Promise<string> {
    switch (exec.kind) {
      case "setTool": {
        const s = snapshot.statuses[exec.tool];
        s.mode = exec.active ? "manual" : "off";
        return `${exec.name}: ${exec.active ? t("manual") : t("off")}`;
      }
      case "startSelected":
        snapshot.statuses.caffeinate.mode = "manual";
        snapshot.statuses.activity.mode = "manual";
        snapshot.quickStart.canStartSelected = false;
        snapshot.quickStart.canStopSelected = true;
        return t("launcherDone");
      case "stopSelected":
        snapshot.statuses.caffeinate.mode = "off";
        snapshot.statuses.activity.mode = "off";
        snapshot.quickStart.canStartSelected = true;
        snapshot.quickStart.canStopSelected = false;
        return t("launcherDone");
      case "setProvider": {
        const p = snapshot.providers.find(item => item.id === exec.id);
        if (p) p.on = exec.active;
        return `${exec.name}: ${exec.active ? t("manual") : t("off")}`;
      }
      case "setRemotePassThrough": {
        const d = snapshot.devices.find(item => item.id === exec.deviceId);
        if (d) d.passThroughOn = exec.active;
        return `${exec.deviceName}: ${exec.active ? t("manual") : t("off")}`;
      }
      case "copyAiCommand":
        return t("launcherCopied").replace("{name}", exec.name);
      case "useApp":
        snapshot.mirrors.push({ deviceId: exec.deviceId, bundleId: exec.bundleId });
        return t("launcherOpeningOn").replace("{app}", exec.appName).replace("{device}", exec.deviceName);
      case "endMirror":
        snapshot.mirrors = snapshot.mirrors.filter(m => !(m.deviceId === exec.deviceId && m.bundleId === exec.bundleId));
        return t("launcherClosedMirror").replace("{app}", exec.appName);
      case "openRemoteApp":
        return t("launcherOpeningOn").replace("{app}", exec.appName).replace("{device}", exec.deviceName);
      case "quitRemoteApp": {
        const dev = snapshot.devices.find(d => d.id === exec.deviceId);
        const app = dev?.apps.find(a => a.bundleId === exec.bundleId);
        if (app) app.open = false;
        return t("launcherQuitSent").replace("{app}", exec.appName);
      }
      case "launchAiApp":
        return t("launcherOpening").replace("{name}", exec.name);
      case "runAction":
        return t("launcherRunningAction").replace("{name}", exec.name);
      default:
        return t("launcherDone");
    }
  }

  async function executeNative(exec: LauncherExec): Promise<string> {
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
      case "stopRecording":
        await desktop.stopMeetingRecording();
        return t("launcherDone");
      case "showMeetingWindow":
        await desktop.showMeetingWindow();
        return t("launcherDone");
      case "openMeeting":
        await desktop.openMeetingInApp(exec.id);
        return t("launcherDone");
      case "openInApp":
        await desktop.openInApp(exec.route);
        return t("launcherDone");
    }
  }

  async function runAction(itemId: string, action: LauncherItemAction): Promise<void> {
    if (busy) return;
    busy = true;
    syncBadge.dataset.busy = "true";
    setFeedback(`${action.label}…`);

    try {
      const doneText = isPreview ? await executePreview(action.exec) : await executeNative(action.exec);
      usage = recordUsage(usage, itemId, action.id, input.value);
      saveUsage(usage);
      if (action.closes && native) {
        // `openInApp` already hides the launcher before raising the main panel; other closing actions hide here.
        if (action.exec.kind !== "openInApp") {
          await desktop.hideLauncher(action.restoresFocus);
        }
        return;
      }
      setFeedback(doneText, "ok", 2600);
      await refreshSnapshot();
      if (native && (action.exec.kind === "quitRemoteApp" || action.exec.kind === "endMirror")) {
        void desktop.refreshLauncher().catch(() => {});
      }
    } catch (error) {
      setFeedback(errorText(error, t), "error", 4500);
    } finally {
      busy = false;
      syncBadge.dataset.busy = String(snapshot.refreshing);
    }
  }

  // --- Events ------------------------------------------------------------------------------------------------------

  input.addEventListener("input", () => {
    selectedRow = 0;
    setFeedback("");
    renderList();
    scheduleMeetingSearch();
  });

  clearBtn.addEventListener("click", () => {
    input.value = "";
    meetingHits = [];
    selectedRow = 0;
    setFeedback("");
    renderList();
    focusInput();
  });

  escBtn.addEventListener("click", () => {
    if (native) void desktop.hideLauncher(true).catch(() => {});
    else {
      input.value = "";
      renderList();
    }
  });

  head.addEventListener("mousedown", event => {
    const target = event.target as HTMLElement | null;
    if (target?.closest("button")) return;
    focusInput();
  });

  window.addEventListener("focus", () => {
    focusInput();
  });

  document.addEventListener("keydown", event => {
    if (event.isComposing) return;

    if (event.key === "Escape") {
      event.preventDefault();
      if (native) void desktop.hideLauncher(true).catch(() => {});
      else {
        input.value = "";
        renderList();
      }
      return;
    }

    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "r") {
      event.preventDefault();
      if (native) {
        setFeedback(t("launcherRefreshing"), "neutral", 1500);
        void desktop.refreshLauncher().catch(() => {});
      }
      return;
    }

    // Cmd+1 / Cmd+2 / Cmd+3 run action 1 / 2 / 3 on the selected row directly.
    if (event.metaKey && !event.altKey && !event.ctrlKey && !event.shiftKey && ["1", "2", "3"].includes(event.key)) {
      const match = matches[selectedRow];
      const idx = Number(event.key) - 1;
      if (match && match.actions[idx]) {
        event.preventDefault();
        selectedAction = idx;
        updateSelectionDom(false);
        void runAction(match.item.id, match.actions[idx]);
      }
      return;
    }

    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (matches.length === 0) return;
      keyboardNav = true;
      body.dataset.nav = "keyboard";
      selectedRow = (selectedRow + 1) % matches.length;
      selectedAction = matches[selectedRow].defaultActionIndex;
      updateSelectionDom(true);
      return;
    }

    if (event.key === "ArrowUp") {
      event.preventDefault();
      if (matches.length === 0) return;
      keyboardNav = true;
      body.dataset.nav = "keyboard";
      selectedRow = (selectedRow - 1 + matches.length) % matches.length;
      selectedAction = matches[selectedRow].defaultActionIndex;
      updateSelectionDom(true);
      return;
    }

    if (event.key === "Tab") {
      const match = matches[selectedRow];
      if (!match || match.actions.length <= 1) return;
      event.preventDefault();
      const step = event.shiftKey ? -1 : 1;
      selectedAction = (selectedAction + step + match.actions.length) % match.actions.length;
      updateSelectionDom(false);
      return;
    }

    if (event.key === "Enter") {
      const match = matches[selectedRow];
      const action = match?.actions[selectedAction] ?? match?.actions[0];
      if (!action) return;
      event.preventDefault();
      void runAction(match.item.id, action);
    }
  });

  if (native) {
    try {
      await listen<{ look?: "glass" | "blur" | "plain" }>("launcher-look", event => {
        if (event.payload?.look) document.documentElement.dataset.look = event.payload.look;
      });
      await listen("launcher-opened", () => {
        input.value = "";
        meetingHits = [];
        selectedRow = 0;
        lastPointerX = -1;
        lastPointerY = -1;
        keyboardNav = true;
        body.dataset.nav = "keyboard";
        setFeedback("");
        focusInput();
        window.requestAnimationFrame(() => focusInput());
        window.setTimeout(() => focusInput(), 40);
        void syncViewer().then(() => {
          updateChromeText();
          return refreshSnapshot();
        });
      });
      await listen("launcher-closed", () => {
        input.value = "";
        meetingHits = [];
        setFeedback("");
      });
      await listen("launcher-updated", () => {
        void refreshSnapshot();
      });
    } catch {
      // Never block initial render or dismissal if event subscriptions fail.
    }
  }

  await refreshSnapshot();
  if (native) {
    await desktop.resizeLauncher(measureHeight()).catch(() => {});
  }
  focusInput();
  if (native) await desktop.windowReady().catch(() => {});
}

const root = document.getElementById("launcher");
if (root) void mountLauncher(root);
