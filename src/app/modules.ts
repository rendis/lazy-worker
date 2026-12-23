import "./tool-motion.css";
import activityClip from "../assets/clips/activity-loop.mp4";
import activityPoster from "../assets/clips/activity-poster.jpg";
import caffeinateClip from "../assets/clips/caffeinate-loop.mp4";
import caffeinatePoster from "../assets/clips/caffeinate-poster.jpg";
import meetingsClip from "../assets/clips/meetings-loop.mp4";
import meetingsPoster from "../assets/clips/meetings-poster.jpg";
import proxyClip from "../assets/clips/proxy-loop.mp4";
import proxyPoster from "../assets/clips/proxy-poster.jpg";
import type { Status } from "../bridge/desktop";
import type { ToolId } from "../bridge/tools";
import { h, icon } from "../ui/dom";
import { boltToggle, chip, iconButton, permissionMissing, powerButton, recordButton as recordButtonOf, statusLabel, tip, toolPills } from "../ui/ui";
import { messages, type Message } from "../i18n/messages";
import { closeWindows } from "../ui/windows";
import { sessionTimer } from "../ui/session-timer";
import { durations, hideNow, inTiming, moveTiming, outTiming, reducedMotion } from "../ui/motion";

export type { ToolId };

type Tool = {
  id: ToolId;
  title: Message;
  description: Message;
  /** One short line of what it does, under its name in Inicio while it is off. */
  note: Message;
  icon: string;
  /** The article of Help that the "?" of its header opens (src/help/articles.ts), and its clip for the guide. */
  help: { article: string; clip?: { video: string; poster: string; label: Message } };
  /**
   * Sidebar entry, when the module sits under a broader section. The modules of one section share one sidebar
   * entry, and a tab bar above each of them leads to the others.
   */
  section?: { id: string; title: Message; /** Its sidebar icon, apart from the icons of its modules. */ icon: string };
  /** The name of its row in Inicio, when it differs from the title of its view. */
  row?: { title: Message };
  /** Each server of the module shows its own time on its card, so its header shows none. */
  serverTimers?: true;
  /** Its header shows no timer: Meetings shows the time of a recording in the library, and how long detection runs in Inicio. */
  noHeaderTimer?: true;
  /**
   * The view that holds it, when it shares one with the other modules of its section. Its controls then sit in its card
   * (`[data-tool-card]`) of that view, and the view has one header with the name of the section.
   */
  view?: ToolId;
};

const awakeSection = { id: "awake", title: "awake", icon: "activity" } as const;

export const tools: readonly Tool[] = [
  {
    id: "meetings", title: "meetings", description: "meetingsDescription", note: "homeNoteMeetings", icon: "audio-lines",
    help: { article: "record", clip: { video: meetingsClip, poster: meetingsPoster, label: "meetingsClip" } },
    noHeaderTimer: true,
  },
  {
    id: "caffeinate", title: "caffeinate", description: "caffeinateDescription", note: "homeNoteCaffeinate", icon: "coffee",
    help: { article: "keep-awake", clip: { video: caffeinateClip, poster: caffeinatePoster, label: "caffeinateClip" } },
    section: awakeSection,
    view: "activity",
  },
  {
    id: "activity", title: "activity", description: "activityDescription", note: "homeNoteActivity", icon: "mouse-pointer-2",
    help: { article: "appear-active", clip: { video: activityClip, poster: activityPoster, label: "activityClip" } },
    section: awakeSection,
    view: "activity",
  },
  {
    id: "proxy", title: "proxy", description: "proxyDescription", note: "homeNoteProxy", icon: "bot-message-square",
    help: { article: "ai-open", clip: { video: proxyClip, poster: proxyPoster, label: "proxyClip" } },
    section: { id: "ai", title: "ai", icon: "bot-message-square" },
    row: { title: "ai" },
    serverTimers: true,
  },
];

const statusModes = ["off", "manual", "scheduled"] as const satisfies readonly Status["mode"][];
const statusAnimations = new WeakMap<HTMLElement, Animation[]>();

function instantiate(id: string): HTMLElement {
  const template = document.getElementById(id) as HTMLTemplateElement;
  return template.content.firstElementChild!.cloneNode(true) as HTMLElement;
}

function label(node: HTMLElement, message: Message): void {
  node.dataset.text = message;
  node.textContent = messages.en[message];
}

export function mountStatus(status: HTMLElement, id: ToolId): void {
  status.dataset.toolStatus = id;
  const content = document.createElement("span");
  content.className = "tool-status-content";
  const current = document.createElement("span");
  current.className = "tool-status-current";
  current.textContent = status.textContent;
  const previous = document.createElement("span");
  previous.className = "tool-status-previous";
  previous.setAttribute("aria-hidden", "true");
  content.append(current, previous);

  // Reserve the widest localized status before changing the live label.
  for (const translations of Object.values(messages)) {
    for (const mode of statusModes) {
      const reserve = document.createElement("span");
      reserve.className = "tool-status-reserve";
      reserve.setAttribute("aria-hidden", "true");
      reserve.textContent = translations[mode];
      content.append(reserve);
    }
  }
  status.replaceChildren(content);
}

export function updateToolStatus(status: HTMLElement, mode: Status["mode"], text: string): void {
  const current = status.querySelector<HTMLElement>(".tool-status-current")!;
  const oldText = current.textContent;
  const modeChanged = status.dataset.mode !== mode;
  if (oldText !== text) current.textContent = text;
  if (!modeChanged) return;

  status.dataset.mode = mode;
  const previous = status.querySelector<HTMLElement>(".tool-status-previous")!;
  for (const animation of statusAnimations.get(status) ?? []) animation.cancel();
  previous.textContent = "";
  if (reducedMotion.matches || !current.animate || status.closest("[hidden]")) return;

  previous.textContent = oldText;
  const timing = inTiming;
  const entering = current.animate([
    { opacity: 0, transform: "translateY(3px) scale(.96)" },
    { opacity: 1, transform: "translateY(0) scale(1)" },
  ], timing);
  const exiting = previous.animate([
    { opacity: 1, visibility: "visible", transform: "translateY(0) scale(1)" },
    { opacity: 0, visibility: "visible", transform: "translateY(-3px) scale(.96)" },
  ], timing);
  const animations = [entering, exiting];
  statusAnimations.set(status, animations);
  exiting.onfinish = () => {
    if (statusAnimations.get(status) !== animations) return;
    previous.textContent = "";
    statusAnimations.delete(status);
  };
}

/** The tab a section entry opened last, kept in this browser only. */
function lastTab(section: string): string | undefined {
  try {
    return localStorage.getItem(`section-tab:${section}`) ?? undefined;
  } catch {
    return undefined;
  }
}

function rememberTab(section: string, view: string): void {
  try {
    localStorage.setItem(`section-tab:${section}`, view);
  } catch {
    // The entry then opens its first tab.
  }
}

/**
 * The tab bar above each module of a section, one tab for each of its modules. A tab opens its module through the
 * shared `data-view` buttons, and its dot shows while that module runs.
 */
function mountSectionTabs(): void {
  const sections = new Map<string, { title: Message; tools: Tool[] }>();
  for (const tool of tools) {
    if (!tool.section) continue;
    const entry = sections.get(tool.section.id) ?? { title: tool.section.title, tools: [] };
    entry.tools.push(tool);
    sections.set(tool.section.id, entry);
  }
  for (const { title, tools: members } of sections.values()) {
    // One module alone needs no tab to lead to itself, and modules that share one view show together.
    if (members.length < 2 || members.every(member => member.view && member.view === members[0].view)) continue;
    for (const owner of members) {
      const bar = document.createElement("div");
      bar.className = "section-tabs";
      bar.setAttribute("role", "group");
      bar.dataset.label = title;
      bar.setAttribute("aria-label", messages.en[title]);
      for (const member of members) {
        const tab = document.createElement("button");
        tab.type = "button";
        tab.className = "section-tab";
        tab.dataset.view = member.id;
        tab.dataset.sectionTab = member.id;
        if (member === owner) tab.setAttribute("aria-current", "true");
        const word = document.createElement("span");
        label(word, member.title);
        const dot = document.createElement("span");
        dot.className = "section-tab-dot";
        dot.setAttribute("aria-hidden", "true");
        const line = document.createElement("span");
        line.className = "section-tab-line";
        line.setAttribute("aria-hidden", "true");
        tab.append(word, dot, line);
        bar.append(tab);
      }
      document.querySelector(`[data-module-view="${owner.id}"]`)!.prepend(bar);
    }
  }
}

/** What the switch of each tool does, named on its pill (`toolPills`), with a plain line for its tip. */
const pill: Record<Exclude<ToolId, "proxy">, { icon: string; name: Message; tip: Message }> = {
  meetings: { icon: "radio", name: "meetingsDetection", tip: "meetingsDetectionTip" },
  caffeinate: { icon: "coffee", name: "awakePreventSleep", tip: "homeNoteCaffeinate" },
  activity: { icon: "mouse-pointer-2", name: "activity", tip: "homeNoteActivity" },
};

function mountTool(tool: Tool, navigation: HTMLElement, list: HTMLElement): void {
  // The modules of one section share one sidebar entry. It opens the tab that was open last.
  const shared = tool.section && navigation.querySelector<HTMLElement>(`[data-section="${tool.section.id}"]`);
  if (shared) {
    shared.dataset.sectionTools = `${shared.dataset.sectionTools} ${tool.id}`;
    if (lastTab(tool.section!.id) === tool.id) shared.dataset.view = tool.id;
  } else {
    const link = instantiate("tool-nav-template");
    link.dataset.view = tool.id;
    link.dataset.sectionTools = tool.id;
    if (tool.section) link.dataset.section = tool.section.id;
    // A section has its own icon, so the sidebar never repeats the icon of a card under it; a module keeps
    // `Tool.icon` everywhere else.
    link.querySelector("i")!.dataset.lucide = tool.section?.icon ?? tool.icon;
    label(link.querySelector("span")!, tool.section?.title ?? tool.title);
    // Where the system cannot record, the entry says it before it is opened.
    if (tool.id === "meetings") link.append(h("span", { class: "nav-count", "data-lacks": "meetings" }, h("span", { "data-text": "meetingsOnMac" }, messages.en.meetingsOnMac)));
    navigation.append(link);
  }

  // Its row in Inicio: its name and status, how long it has run, Quick start and power. The row opens its module.
  const nameId = `${tool.id}-row-name`;
  const quickId = `${tool.id}-row-quick`;
  const name = h("strong", { id: nameId });
  const rowStatus = statusLabel();
  const rowTimer = sessionTimer();
  rowTimer.dataset.toolTimer = tool.id;
  const row = h("div", { class: "home-tool" },
    h("button", { type: "button", class: "home-tool-link", "data-view": tool.id, "aria-labelledby": nameId }),
    h("span", { class: "home-badge", "data-tone": tool.id }, icon(tool.icon)),
    // Off, the row says what the tool does; on, its status. Both keep one line, so the row never changes height.
    h("span", { class: "home-tool-name" },
      tool.id === "activity" ? h("span", { class: "home-tool-title" }, name, permissionMissing({ feature: tool.id, label: "permRowAccessibility", detailsTip: "homeAccessibilityTip" }).root) : name,
      h("span", { class: "home-tool-line" }, rowStatus, h("span", { class: "home-tool-note", "data-text": tool.note }, messages.en[tool.note]))),
    rowTimer,
    // Detect meetings stays as the person left it, so its row has no switch "At open".
    tool.id === "meetings" ? undefined
      : boltToggle({ labelledBy: `${quickId} ${nameId}`, attributes: { "data-tool-include": tool.id } }).root,
    tool.id === "meetings" ? undefined : h("span", { class: "visually-hidden", id: quickId, "data-text": "quickStart" }, messages.en.quickStart),
    powerButton({ labelledBy: nameId, attributes: { "data-tool-power": tool.id, disabled: true } }));
  // Keep awake turns on for 30 min or 1 h in one press, in the place of its timer while it is off (main.ts runs them).
  if (tool.id === "caffeinate") {
    row.append(h("span", { class: "home-awake-for" },
      ...([["30 min", 1800, "homeKeepAwakeFor30m", "runForPreset30m"], ["1 h", 3600, "homeKeepAwakeFor1h", "runForPreset1h"]] as const).map(([text, seconds, tipKey, wordsKey]) =>
        chip({ label: h("span", { "data-text": wordsKey }, text), icon: "timer", attributes: { "data-awake-for": String(seconds), "data-label": tipKey, "aria-label": messages.en[tipKey], disabled: true } }))));
  }
  mountStatus(rowStatus, tool.id);
  label(name, tool.row?.title ?? tool.title);
  row.dataset.homeTool = tool.id;
  if (tool.id === "proxy" || tool.id === "meetings") {
    const running = tool.id === "proxy" ? "homeSharing" : "homeDetecting";
    row.append(h("span", { class: "home-tool-state" },
      tool.id === "meetings" ? h("span", {},
        h("span", { "data-text": "open", "data-needs": "meetings" }, messages.en.open),
        h("span", { "data-text": "meetingsOnMac", "data-lacks": "meetings" }, messages.en.meetingsOnMac)) : h("span", { "data-text": "open" }, messages.en.open),
      h("span", { "data-text": running }, messages.en[running]), icon("chevron-right")));
  }
  list.append(row);

  // Its controls (`toolPills`): what it does, its status in words, how long it runs, its switch, and Quick start. In
  // the head of its card in a shared view, under the header of its own view, or, for the Pass-through, in its card.
  const card = tool.view && document.querySelector<HTMLElement>(`[data-tool-card="${tool.id}"]`);
  const alone = tool.section && tools.filter(other => other.section?.id === tool.section!.id).length === 1;
  const header = card ? undefined : mountViewHeader(tool.id, {
    title: alone ? tool.section!.title : tool.title, description: tool.description, help: tool.help.article,
    // Recording works with detection off, so Record keeps its place on the title line.
    actions: h("div", {}, tool.id === "meetings" ? recordButton() : undefined),
  });
  if (tool.id === "proxy") return;
  const pills = toolPills({
    id: tool.id, tool: tool.id, icon: pill[tool.id].icon, name: pill[tool.id].name, tip: pill[tool.id].tip,
    timer: !(tool.serverTimers || tool.noHeaderTimer),
    extra: tool.id === "activity" ? permissionMissing({ feature: "activity" }).root : undefined,
    quick: tool.id !== "meetings",
  });
  if (card) card.querySelector(".awake-card-head")!.replaceWith(pills.root);
  else header!.append(pills.root);
  mountStatus(pills.status, tool.id);
  if (tool.id === "activity") {
    pills.power.id = "power";
    pills.status.id = "status";
  }
}

/** The Record button of the Meetings header. `mountMeetings` gives it its action. */
function recordButton(): HTMLElement {
  const button = recordButtonOf({
    label: h("span", { "data-text": "meetingsRecord" }, messages.en.meetingsRecord), attributes: { "data-meetings-record": "" },
  });
  return tip({ textKey: "meetingsRecordTip" }, button);
}

type ViewHeader = {
  title: Message;
  description?: Message;
  /** The article of Help that the "?" beside the title opens (`[data-help-article]`, src/help/help.ts). */
  help?: string;
  /** What sits at the end of the title line: an element of the view, or "tool" for the status, Quick start, and power of a tool. */
  actions?: HTMLElement | "tool";
};

/**
 * The header of a view: its title, its help, the actions on its title line, and its description, from
 * `#view-header-template`. Every view has one, placed before its `.module-body`, so each title has one size and each
 * view one gap under its header. Section tabs go above it.
 */
export function mountViewHeader(id: string, options: ViewHeader): HTMLElement {
  const header = instantiate("view-header-template");
  const heading = header.querySelector("h1")!;
  heading.id = `${id}-heading`;
  label(heading, options.title);
  const description = header.querySelector<HTMLElement>(".module-description")!;
  if (options.description) label(description, options.description);
  else description.remove();
  const actions = header.querySelector<HTMLElement>(".module-actions")!;
  if (options.actions instanceof HTMLElement) actions.replaceChildren(options.actions);
  else if (!options.actions) actions.remove();
  const help = header.querySelector<HTMLElement>(".module-help")!;
  if (options.help) {
    const open = iconButton({
      icon: "circle-help", label: messages.en.helpOpenView,
      attributes: { "data-label": "helpOpenView", "data-help-article": options.help },
    });
    open.root.dataset.tipText = "helpOpenView";
    help.replaceChildren(open.root);
  } else help.remove();
  document.querySelector(`[data-module-view="${id}"] > .module-body`)!.before(header);
  return header;
}

export function updateQuickStartMode(mode: "start" | "stop" | "mixed"): void {
  const actions = document.getElementById("quick-start-actions")!;
  if (actions.dataset.mode === mode) return;

  const start = actions.querySelector<HTMLButtonElement>("#start-selected")!;
  const stop = actions.querySelector<HTMLButtonElement>("#stop-selected")!;
  const outgoing = mode === "start" ? stop : mode === "stop" ? start : undefined;
  for (const button of [start, stop]) {
    if (button === outgoing) continue;
    button.removeAttribute("aria-hidden");
    button.removeAttribute("tabindex");
  }
  actions.dataset.mode = mode;

  if (outgoing) {
    if (document.activeElement === outgoing) {
      const incoming = outgoing === start ? stop : start;
      (incoming.disabled ? actions.closest("[data-module-view]")?.querySelector("h1") : incoming)
        ?.focus({ preventScroll: true });
    }
    outgoing.setAttribute("aria-hidden", "true");
    outgoing.tabIndex = -1;
  }
}


/** Mounts every tool: its sidebar entry, its row in Inicio, and its view header. */
export function mountTools(remote: boolean): (view: string) => void {
  const navigation = document.getElementById("tool-navigation")!;
  const list = document.getElementById("home-tools")!;
  for (const tool of tools) mountTool(tool, navigation, list);
  // Boards is a local library, not a service with a power switch or an At open preference.
  if (!remote) {
    list.append(h("div", { class: "home-tool", "data-home-tool": "whiteboard" },
      h("button", { type: "button", class: "home-tool-link", "data-view": "whiteboard", "aria-labelledby": "home-whiteboard-name" }),
      h("span", { class: "home-badge" }, icon("pen-tool")),
      h("span", { class: "home-tool-name" }, h("strong", { id: "home-whiteboard-name", "data-text": "whiteboard" }, messages.en.whiteboard)),
      h("span", { class: "home-tool-state" }, h("span", { "data-text": "wbLibrary" }, messages.en.wbLibrary), icon("chevron-right"))));
  }
  // A view shared by the modules of a section has one header: the name of the section, what it is for, and its help.
  mountViewHeader("activity", { title: "awake", description: "awakeDescription", help: "keep-awake" });
  // The entry of a recording sits under Meetings.
  navigation.querySelector('[data-view="meetings"]')?.after(document.getElementById("live-nav")!);
  mountSectionTabs();
  const homeHeader = mountViewHeader("tools", { title: "home", actions: document.getElementById("home-actions")! });
  const greeting = homeHeader.querySelector("h1")!;
  delete greeting.dataset.text;
  greeting.before(h("span", { class: "home-date" }, icon("calendar-days"), h("span", { id: "home-day" })));
  document.getElementById("home-record")!.prepend(icon("mic"));
  mountViewHeader("devices", { title: "devices", description: "devicesDescription", help: "pair", actions: document.getElementById("devices-actions")! })
    .classList.add("devices-header");
  mountViewHeader("settings", { title: "settings", description: "settingsDescription" });

  const views = document.querySelectorAll<HTMLElement>("[data-module-view]");
  const links = document.querySelectorAll<HTMLButtonElement>(".sidebar [data-view]");
  const helpButtons = document.querySelectorAll<HTMLButtonElement>("[data-help-button]");
  let openHelp: HTMLButtonElement | undefined;

  function showHelp(button: HTMLButtonElement, visible: boolean): void {
    const panel = document.getElementById(button.getAttribute("aria-controls")!)!;
    panel.toggleAttribute("data-open", visible);
    panel.toggleAttribute("inert", !visible);
    panel.setAttribute("aria-hidden", String(!visible));
    button.setAttribute("aria-expanded", String(visible));
    openHelp = visible ? button : undefined;
    const clip = panel.querySelector("video");
    if (!clip) return;
    if (visible && !reducedMotion.matches) void clip.play().catch(() => {});
    else clip.pause();
    if (!visible) enlargeClip(panel, false);
  }

  function enlargeClip(panel: HTMLElement, enlarged: boolean): void {
    panel.toggleAttribute("data-enlarged", enlarged);
    panel.querySelector(".help-clip")?.setAttribute("aria-pressed", String(enlarged));
  }

  for (const clip of document.querySelectorAll<HTMLButtonElement>(".help-clip")) {
    clip.addEventListener("click", () => {
      const panel = clip.closest<HTMLElement>(".help-panel")!;
      enlargeClip(panel, !panel.hasAttribute("data-enlarged"));
      if (reducedMotion.matches) {
        const video = clip.querySelector("video")!;
        if (video.paused) void video.play().catch(() => {});
        else video.pause();
      }
    });
  }

  for (const button of helpButtons) {
    button.addEventListener("click", () => showHelp(button, openHelp !== button));
  }
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape" || !openHelp) return;
    const button = openHelp;
    showHelp(button, false);
    button.focus();
  });
  function dismissHelpOutside(event: Event): void {
    if (openHelp && !openHelp.parentElement!.contains(event.target as Node)) showHelp(openHelp, false);
  }
  document.addEventListener("pointerdown", dismissHelpOutside);
  document.addEventListener("focusin", dismissHelpOutside);

  let shown = "tools";
  /** Whether two views are tabs of one section, so a change between them keeps the tab bar still. */
  function sameSection(a: string, b: string): boolean {
    const section = (id: string) => tools.find(tool => tool.id === id)?.section?.id;
    return a !== b && section(a) !== undefined && section(a) === section(b);
  }

  let leaving: Animation[] = [];
  let opening = 0;

  function open(wanted: string, focus: boolean): void {
    // A module whose controls sit in a shared view opens that view.
    const view = tools.find(tool => tool.id === wanted)?.view ?? wanted;
    if (openHelp) showHelp(openHelp, false);
    // The new view then takes the focus, so it is never left on a hidden element.
    closeWindows();
    const mine = ++opening;
    for (const animation of leaving) animation.cancel();
    leaving = [];
    const tabSwitch = sameSection(shown, view) && !reducedMotion.matches;
    // The old view fades out first and the new one fades in, so a change of view reads as one motion. Between tabs of
    // one section only what is under the tab bar fades, and the tab bar stays where it is.
    const old = shown !== view && !reducedMotion.matches
      ? document.querySelector<HTMLElement>(`[data-module-view="${shown}"]:not([hidden])`) : null;
    const parts = !old ? [] : tabSwitch ? [...old.children].filter(child => !child.classList.contains("section-tabs")) : [old];
    if (parts.length > 0 && parts.every(part => typeof part.animate === "function")) {
      leaving = parts.map(part => part.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" }));
      const finish = (): void => {
        if (mine !== opening) return;
        opening++;
        // A window opened during the fade (e.g. Cmd+K) already owns keyboard input.
        show(view, focus && !document.activeElement?.closest("[data-open]"), tabSwitch);
        for (const animation of leaving) animation.cancel();
        leaving = [];
      };
      void Promise.all(leaving.map(animation => animation.finished)).then(finish, () => {});
      // A timer also ends it, because a hidden window can pause animations.
      window.setTimeout(finish, durations.fadeOut + 50);
      return;
    }
    show(view, focus, tabSwitch);
  }

  function show(view: string, focus: boolean, tabSwitch: boolean): void {
    const from = tabSwitch
      ? document.querySelector(`[data-module-view="${shown}"] .section-tab[aria-current="true"]`)?.getBoundingClientRect()
      : undefined;
    const changed = shown !== view;
    shown = view;
    if (changed) {
      const main = document.querySelector("main")!;
      main.scrollTop = 0;
    }
    const location = document.getElementById("window-location")!;
    const title = view === "tools" ? "home" : view === "activity" ? "awake" : view === "proxy" ? "ai" : view as Message;
    const word = h("span");
    label(word, title);
    word.textContent = messages[document.documentElement.lang === "es" ? "es" : "en"][title];
    const symbol = view === "tools" ? "house" : view === "settings" ? "settings" : view === "help" ? "book-open" : view === "devices" ? "monitor-smartphone"
      : view === "activity" ? awakeSection.icon : view === "proxy" ? "bot-message-square" : view === "whiteboard" ? "pen-tool" : "audio-lines";
    location.replaceChildren(icon(symbol), word);
    const entering = changed && !tabSwitch && !reducedMotion.matches
      ? document.querySelector<HTMLElement>(`[data-module-view="${view}"]`) : null;
    entering?.toggleAttribute("data-entering", true);
    // Wait one smooth frame for layout (Meetings reads its library). Bound the wait on a busy machine.
    if (entering) {
      const start = performance.now();
      let last = start;
      const wait = (now: number): void => {
        const smooth = now - last < 34;
        last = now;
        if (smooth || now - start > durations.fadeOut) entering.removeAttribute("data-entering");
        else requestAnimationFrame(wait);
      };
      requestAnimationFrame(wait);
    }
    for (const section of views) {
      // The old view already faded out above and the new one comes in with `data-entering`, so this applies at once.
      hideNow(section, section.dataset.moduleView !== view);
      // Between tabs of one section only the content fades. The tab bar stays where it is.
      section.toggleAttribute("data-tab-switch", tabSwitch && section.dataset.moduleView === view);
      if (focus && !section.hidden) section.querySelector("h1")?.focus({ preventScroll: true });
    }
    // The underline slides from the tab that was open to the new one.
    const tab = document.querySelector<HTMLElement>(`[data-module-view="${view}"] .section-tab[aria-current="true"]`);
    const line = tab?.querySelector<HTMLElement>(".section-tab-line");
    if (from && tab && line?.animate) {
      const to = tab.getBoundingClientRect();
      line.animate([
        { transform: `translateX(${from.left - to.left}px) scaleX(${from.width / Math.max(to.width, 1)})` },
        { transform: "none" },
      ], moveTiming);
    }
    for (const link of links) {
      const members = link.dataset.sectionTools?.split(" ") ?? [link.dataset.view];
      if (members.includes(view)) {
        // A section entry opens this tab next time.
        if (link.dataset.section && link.dataset.view !== view) {
          link.dataset.view = view;
          rememberTab(link.dataset.section, view);
        }
        link.setAttribute("aria-current", "page");
      } else link.removeAttribute("aria-current");
    }
  }
  for (const button of document.querySelectorAll<HTMLButtonElement>("[data-view]")) {
    button.addEventListener("click", () => open(button.dataset.view!, true));
  }
  open("tools", false);
  return view => open(view, true);
}
