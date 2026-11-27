import "./tool-motion.css";
import activityClip from "./assets/clips/activity-loop.mp4";
import activityPoster from "./assets/clips/activity-poster.jpg";
import caffeinateClip from "./assets/clips/caffeinate-loop.mp4";
import caffeinatePoster from "./assets/clips/caffeinate-poster.jpg";
import proxyClip from "./assets/clips/proxy-loop.mp4";
import proxyPoster from "./assets/clips/proxy-poster.jpg";
import type { Preferences, Status } from "./desktop";
import { card } from "./cards";
import { h, icon } from "./dom";
import { messages, type Message } from "./messages";
import { closeWindows } from "./windows";
import { durations, easing, inTiming, moveTiming, outTiming, reducedMotion } from "./motion";

export type ToolId = "activity" | "caffeinate" | "proxy";

type Tool = {
  id: ToolId;
  title: Message;
  description: Message;
  icon: string;
  help: { text: Message; clip?: { video: string; poster: string; label: Message } };
  /**
   * Sidebar entry, when the module sits under a broader section. The modules of one section share one sidebar
   * entry, and a tab bar above each of them leads to the others.
   */
  section?: { id: string; title: Message; icon: string };
  /** Tools row, when the module belongs to a group there. */
  row?: { title: Message; group?: string };
};

export const tools: readonly Tool[] = [
  {
    id: "activity", title: "activity", description: "activityDescription", icon: "activity",
    help: { text: "activityExplanation", clip: { video: activityClip, poster: activityPoster, label: "activityClip" } },
    section: { id: "awake", title: "awake", icon: "sun" },
  },
  {
    id: "caffeinate", title: "caffeinate", description: "caffeinateDescription", icon: "coffee",
    help: { text: "caffeinateExplanation", clip: { video: caffeinateClip, poster: caffeinatePoster, label: "caffeinateClip" } },
    section: { id: "awake", title: "awake", icon: "sun" },
  },
  {
    id: "proxy", title: "proxy", description: "proxyDescription", icon: "server",
    help: { text: "proxyExplanation", clip: { video: proxyClip, poster: proxyPoster, label: "proxyClip" } },
    section: { id: "ai", title: "ai", icon: "sparkles" },
    row: { title: "aiProxy" },
  },
];

const statusModes = ["off", "manual", "scheduled"] as const satisfies readonly Status["mode"][];
const rowAnimations = new WeakMap<HTMLElement, Animation>();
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
  // A header shows the dot only, beside the Quick start switch, and its word as a tip.
  if (status.classList.contains("status-dot") && status.dataset.tip !== text) status.dataset.tip = text;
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

function mountTool(tool: Tool, navigation: HTMLElement, catalog: HTMLElement): HTMLElement {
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
    link.querySelector("i")!.dataset.lucide = tool.section?.icon ?? tool.icon;
    label(link.querySelector("span")!, tool.section?.title ?? tool.title);
    navigation.append(link);
  }

  // The category of a tool is the sidebar section it sits under.
  const category = tool.section && h("span", { class: "tool-category" });
  const pin = h("button", { class: "tool-pin", type: "button", "aria-pressed": "false", "data-tool-pin": tool.id }, icon("pin"));
  const rowCard = card({
    id: `${tool.id}-row`,
    link: { "data-view": tool.id },
    icon: h("i", { class: "tool-icon", "data-lucide": tool.icon }),
    name: "",
    afterName: category,
    middle: [h("span", { class: "status", "data-mode": "off", role: "status" }, "Off")],
    quick: {
      input: h("input", { type: "checkbox", role: "switch", "data-tool-include": tool.id, disabled: true }),
      hint: "",
      label: messages.en.quickStart,
    },
    end: [
      h("button", {
        class: "power catalog-power", type: "button", role: "switch", "aria-checked": "false", "data-tool-power": tool.id,
        "aria-labelledby": `${tool.id}-row-name`, disabled: true,
      }, icon("power")),
      h("i", { class: "tool-arrow", "data-lucide": "chevron-right" }),
      h("span", { class: "tip tool-pin-tip" }, pin),
    ],
  });
  const row = rowCard.root;
  pin.setAttribute("aria-labelledby", rowCard.name.id);
  mountStatus(row.querySelector<HTMLElement>(".status")!, tool.id);
  label(rowCard.name, tool.row?.title ?? tool.title);
  if (category) label(category, tool.section!.title);
  (tool.row?.group ? document.getElementById(tool.row.group)! : catalog).append(row);

  const header = mountViewHeader(tool.id, { title: tool.title, description: tool.description, help: tool.help, actions: "tool" });
  const heading = header.querySelector("h1")!;
  const power = header.querySelector<HTMLButtonElement>("[data-tool-power]")!;
  const status = header.querySelector<HTMLElement>("[data-tool-status]")!;
  const timer = header.querySelector<HTMLElement>("[data-tool-timer]")!;
  const headerSwitchLabel = header.querySelector<HTMLElement>(".quick-switch-label")!;
  const headerSwitch = header.querySelector("input")!;
  headerSwitchLabel.id = `${tool.id}-header-quick-start`;
  headerSwitch.dataset.toolInclude = tool.id;
  headerSwitch.setAttribute("aria-labelledby", `${headerSwitchLabel.id} ${heading.id}`);
  power.dataset.toolPower = tool.id;
  power.setAttribute("aria-labelledby", heading.id);
  mountStatus(status, tool.id);
  timer.dataset.toolTimer = tool.id;
  if (tool.id === "activity") {
    power.id = "power";
    status.id = "status";
  } else {
    header.querySelector("[data-permission-warning]")?.remove();
  }
  return row;
}

type ViewHeader = {
  title: Message;
  description?: Message;
  /** The help popover beside the title: one plain paragraph and the tool's clip. */
  help?: Tool["help"];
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
    const button = help.querySelector<HTMLButtonElement>("[data-help-button]")!;
    const panel = help.querySelector<HTMLElement>(".help-panel")!;
    const clip = panel.querySelector("video")!;
    panel.id = `${id}-help`;
    button.setAttribute("aria-controls", panel.id);
    label(panel.querySelector("p")!, options.help.text);
    if (options.help.clip) {
      clip.src = options.help.clip.video;
      clip.poster = options.help.clip.poster;
      clip.dataset.label = options.help.clip.label;
    } else {
      clip.parentElement!.remove();
      panel.toggleAttribute("data-text-only", true);
    }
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


export type GroupBy = "category" | "state" | "lastUsed" | "none";
/** What Tools groups and filters by: whether each tool is on, and when it was last turned on. */
export type ToolState = { on: Record<ToolId, boolean>; lastUsed: Record<ToolId, number | null> };
/** `state` is undefined until the statuses are known. Tools then shows every tool and filters nothing. */
type ToolOrder = (translate: (message: Message) => string, pinned: readonly ToolId[], state: ToolState | undefined) => void;

const groupChoices: readonly GroupBy[] = ["category", "state", "lastUsed", "none"];

/** The Group by choice and the Only on switch, kept in this browser only, as a convenience. */
function catalogView(): { groupBy: GroupBy; onlyOn: boolean } {
  try {
    const groupBy = localStorage.getItem("tools-group-by") as GroupBy | null;
    return {
      groupBy: groupBy && groupChoices.includes(groupBy) ? groupBy : "category",
      onlyOn: localStorage.getItem("tools-only-on") === "true",
    };
  } catch {
    return { groupBy: "category", onlyOn: false };
  }
}

function rememberCatalogView(groupBy: GroupBy, onlyOn: boolean): void {
  try {
    localStorage.setItem("tools-group-by", groupBy);
    localStorage.setItem("tools-only-on", String(onlyOn));
  } catch {
    // Tools then opens grouped by category, with every tool.
  }
}

/** Mounts every tool. `onPin` saves the pins; the returned function applies saved pins and the language. */
export function mountTools(onPin: (pinned: ToolId[]) => void): ToolOrder {
  const navigation = document.getElementById("tool-navigation")!;
  const catalog = document.getElementById("tool-catalog")!;
  const rows = tools.map(tool => ({ tool, id: tool.id, row: mountTool(tool, navigation, catalog) }))
    .filter(({ tool }) => !tool.row?.group);
  mountSectionTabs();
  mountViewHeader("tools", { title: "tools", actions: document.getElementById("quick-start-actions")! });
  mountViewHeader("devices", { title: "devices", description: "devicesDescription", actions: document.getElementById("add-device-tip")! })
    .classList.add("devices-header");
  mountViewHeader("settings", { title: "settings" });
  const groupSelect = document.getElementById("tool-group-by") as HTMLSelectElement;
  const onlyOnSwitch = document.getElementById("tool-only-on") as HTMLInputElement;
  let { groupBy, onlyOn } = catalogView();
  groupSelect.value = groupBy;
  onlyOnSwitch.checked = onlyOn;
  let pins: ToolId[] = [];
  let state: ToolState | undefined;
  let translate: ((message: Message) => string) | undefined;
  let rendered = "";
  /** The group headings on screen, by key, so a heading that stays glides instead of being made again. */
  const headings = new Map<string, HTMLElement>();
  const empty = document.createElement("p");
  empty.className = "catalog-empty";
  empty.dataset.text = "noToolOn";
  empty.hidden = true;
  catalog.append(empty);

  function renderPins(): void {
    for (const { id, row } of rows) {
      const pinned = pins.includes(id);
      const button = row.querySelector<HTMLButtonElement>(".tool-pin")!;
      button.setAttribute("aria-pressed", String(pinned));
      row.toggleAttribute("data-pinned", pinned);
      if (translate) {
        const tip = translate(pinned ? "unpinTool" : "pinTool");
        button.parentElement!.dataset.tip = tip;
        button.setAttribute("aria-label", tip);
      }
    }
  }

  for (const { id, row } of rows) {
    row.querySelector(".tool-pin")!.addEventListener("click", () => {
      // The card moves at once. The preference follows.
      pins = pins.includes(id) ? pins.filter(pinned => pinned !== id) : [...pins, id];
      renderPins();
      reorder();
      onPin(pins);
    });
  }
  groupSelect.addEventListener("change", () => {
    groupBy = groupSelect.value as GroupBy;
    rememberCatalogView(groupBy, onlyOn);
    reorder();
  });
  onlyOnSwitch.addEventListener("change", () => {
    onlyOn = onlyOnSwitch.checked;
    rememberCatalogView(groupBy, onlyOn);
    reorder();
  });

  type Entry = (typeof rows)[number];
  type Group = { key: string; title?: Message; entries: Entry[] };

  /**
   * The groups to show, in order. Pinned tools come first inside each group, in the order they were pinned. With
   * Only on, an off pinned tool still shows, in a group of its own.
   */
  function layout(): Group[] {
    const on = (id: ToolId) => state?.on[id] ?? false;
    const pinRank = (id: ToolId) => { const at = pins.indexOf(id); return at < 0 ? Infinity : at; };
    const byPin = (a: Entry, b: Entry) => pinRank(a.id) - pinRank(b.id) || rows.indexOf(a) - rows.indexOf(b);
    const filter = onlyOn && state !== undefined;
    const shown = rows.filter(entry => !filter || on(entry.id));
    const kept = filter ? rows.filter(entry => !on(entry.id) && pins.includes(entry.id)).sort(byPin) : [];
    let groups: Group[];
    if (groupBy === "category") {
      const byKey = new Map<string, Group>();
      for (const entry of shown) {
        const section = entry.tool.section;
        const key = section ? `category:${section.id}` : "other";
        const group = byKey.get(key) ?? { key, title: section?.title, entries: [] };
        group.entries.push(entry);
        byKey.set(key, group);
      }
      const other = byKey.get("other");
      byKey.delete("other");
      groups = [...byKey.values()];
      // A tool without a category goes last, under its own heading when there are categories above it.
      if (other) groups.push({ ...other, title: groups.length ? "groupOther" : undefined });
    } else if (groupBy === "state") {
      groups = [
        { key: "state:on", title: "groupOn", entries: shown.filter(entry => on(entry.id)) },
        { key: "state:off", title: "groupOff", entries: shown.filter(entry => !on(entry.id)) },
      ];
    } else {
      groups = [{ key: "all", entries: [...shown] }];
    }
    for (const group of groups) {
      group.entries.sort(groupBy === "lastUsed"
        // Most recent first. A tool never turned on goes last, in its usual order.
        ? (a, b) => pinRank(a.id) - pinRank(b.id) || (state?.lastUsed[b.id] ?? -1) - (state?.lastUsed[a.id] ?? -1)
          || rows.indexOf(a) - rows.indexOf(b)
        : byPin);
    }
    if (kept.length) groups.push({ key: "pinned", title: "groupPinned", entries: kept });
    return groups.filter(group => group.entries.length);
  }

  function heading(key: string, title: Message): HTMLElement {
    let node = headings.get(key);
    if (!node) {
      node = document.createElement("h3");
      node.className = "catalog-group";
      headings.set(key, node);
    }
    node.dataset.text = title;
    const text = translate ? translate(title) : messages.en[title];
    if (node.textContent !== text) node.textContent = text;
    return node;
  }

  /** A copy of a leaving element fades where it was, out of the flow, so nothing under it jumps. */
  function fadeOut(node: HTMLElement, from: DOMRect, origin: DOMRect): void {
    const ghost = node.cloneNode(true) as HTMLElement;
    for (const named of [ghost, ...ghost.querySelectorAll<HTMLElement>("[id]")]) named.removeAttribute("id");
    ghost.removeAttribute("hidden");
    ghost.setAttribute("aria-hidden", "true");
    ghost.inert = true;
    ghost.classList.add("catalog-leaving");
    Object.assign(ghost.style, {
      left: `${from.left - origin.left}px`, top: `${from.top - origin.top}px`, width: `${from.width}px`, height: `${from.height}px`,
    });
    catalog.append(ghost);
    const fade = ghost.animate([
      { opacity: 1, transform: "scale(1)" },
      { opacity: 0, transform: "scale(.96)" },
    ], { ...outTiming, duration: durations.fadeIn });
    fade.onfinish = fade.oncancel = () => ghost.remove();
  }

  function reorder(still = false): void {
    const groups = layout();
    const signature = [groupBy, ...groups.map(group => `${group.key}:${group.entries.map(entry => entry.id).join(",")}`)]
      .join("|") + (translate?.("groupOn") ?? "");
    if (signature === rendered) return;
    const first = !rendered;
    rendered = signature;

    const animate = !first && !still && !reducedMotion.matches && !catalog.closest("[hidden]") && !!catalog.animate;
    const titled = (group: Group) => groupBy !== "none" && groupBy !== "lastUsed" || group.key === "pinned";
    const items: HTMLElement[] = [];
    for (const group of groups) {
      if (group.title && titled(group)) items.push(heading(group.key, group.title));
      items.push(...group.entries.map(entry => entry.row));
    }
    const wanted = new Set(items);
    const tracked = [...rows.map(entry => entry.row), ...headings.values()];
    // Use the current on-screen positions when reversing a move in progress.
    const origin = catalog.getBoundingClientRect();
    const starting = new Map(animate
      ? tracked.filter(node => node.isConnected && !node.hidden).map(node => [node, node.getBoundingClientRect()] as const)
      : []);
    const focused = document.activeElement;

    for (const [key, node] of headings) {
      if (wanted.has(node)) continue;
      const from = starting.get(node);
      if (from) fadeOut(node, from, origin);
      node.remove();
      headings.delete(key);
    }
    for (const { row } of rows) {
      const shown = wanted.has(row);
      if (!shown && !row.hidden) {
        const from = starting.get(row);
        if (from) fadeOut(row, from, origin);
      }
      row.hidden = !shown;
    }
    let previous = catalog.firstElementChild!;
    for (const node of items) {
      rowAnimations.get(node)?.cancel();
      if (previous.nextElementSibling !== node) previous.after(node);
      previous = node;
    }
    empty.hidden = items.length > 0;
    if (translate) empty.textContent = translate("noToolOn");
    if (focused instanceof HTMLElement && catalog.contains(focused) && document.activeElement !== focused && !focused.closest("[hidden]")) {
      focused.focus({ preventScroll: true });
    }

    if (!animate) return;
    // Each card and heading glides from its old place to its new one, across rows, columns, and groups.
    for (const node of items) {
      const from = starting.get(node);
      if (!from) {
        // A card or heading that was not there grows in where it lands.
        rowAnimations.set(node, node.animate([
          { opacity: 0, transform: "scale(.96)" },
          { opacity: 1, transform: "scale(1)" },
        ], { ...moveTiming, delay: 80, fill: "backwards" }));
        continue;
      }
      const now = node.getBoundingClientRect();
      const x = from.left - now.left;
      const y = from.top - now.top;
      if (!x && !y) continue;
      rowAnimations.set(node, node.animate([
        { transform: `translate(${x}px, ${y}px)` },
        { transform: "translate(0, 0)" },
      ], { duration: durations.glide, easing }));
    }
  }

  function updateToolOrder(next: (message: Message) => string, pinned: readonly ToolId[], current: ToolState | undefined): void {
    // The first known statuses place the cards at once, so the panel never opens on moving cards.
    const still = state === undefined && current !== undefined;
    translate = next;
    state = current;
    pins = pinned.filter(id => rows.some(row => row.id === id));
    renderPins();
    reorder(still);
  }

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

  function open(view: string, focus: boolean): void {
    if (openHelp) showHelp(openHelp, false);
    // The new view then takes the focus, so it is never left on a hidden element.
    closeWindows();
    const mine = ++opening;
    for (const animation of leaving) animation.cancel();
    leaving = [];
    const tabSwitch = sameSection(shown, view) && !reducedMotion.matches;
    // Between tabs of one section, what is under the tab bar fades out first and the new tab fades in, so the change
    // reads as one motion. The tab bar stays where it is.
    const old = tabSwitch ? document.querySelector<HTMLElement>(`[data-module-view="${shown}"]`) : null;
    const parts = old ? [...old.children].filter(child => !child.classList.contains("section-tabs")) : [];
    if (parts.length > 0 && parts.every(part => typeof part.animate === "function")) {
      leaving = parts.map(part => part.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" }));
      const finish = (): void => {
        if (mine !== opening) return;
        opening++;
        show(view, focus, tabSwitch);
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
    shown = view;
    for (const section of views) {
      section.toggleAttribute("hidden", section.dataset.moduleView !== view);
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
  return updateToolOrder;
}
