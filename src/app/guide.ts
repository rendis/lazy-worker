import "./guide.css";
import devicesClip from "../assets/clips/devices-loop.mp4";
import devicesPoster from "../assets/clips/devices-poster.jpg";
import { messages, type Message } from "../i18n/messages";
import { h } from "../ui/dom";
import { fadeText, reducedMotion, setHidden, spotlight, swap } from "../ui/motion";
import { tabset } from "../ui/tabs";
import { actionButton, textLink } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { tools } from "./modules";

/**
 * One first step of a tool: its words, and the place it leads to. `route` is a route of the bell (`openRoute`); else the
 * view opens, `press` is pressed there when given, and `spot` is lit so the eye finds it.
 */
export type GuideStep = { text: Message; view: string; route?: string; press?: string; spot?: string };

type Entry = {
  id: string; title: Message; icon: string; line: Message;
  clip?: { video: string; poster: string; label: Message };
  can: Can[];
  steps: GuideStep[];
};

/** The person reached the end of the tour once on this device, so the first steps of Inicio check it. */
const TOUR_SEEN = "lazy-worker-tour";

/** One thing a tool can do: its icon, its name, and one line that says it in plain words. */
type Can = { icon: string; title: Message; text: Message };

/** What each tool can do, the things a person would look for first. The README holds the full list. */
const can: Record<string, Can[]> = {
  meetings: [
    { icon: "mic", title: "guideMeetingsCanRecord", text: "guideMeetingsCanRecordText" },
    { icon: "users", title: "guideMeetingsCanVoices", text: "guideMeetingsCanVoicesText" },
    { icon: "sparkles", title: "guideMeetingsCanSummary", text: "guideMeetingsCanSummaryText" },
    { icon: "user-round", title: "guideMeetingsCanChips", text: "guideMeetingsCanChipsText" },
    { icon: "quote", title: "guideMeetingsCanSources", text: "guideMeetingsCanSourcesText" },
    { icon: "refresh-cw", title: "guideMeetingsCanRegen", text: "guideMeetingsCanRegenText" },
    { icon: "picture-in-picture-2", title: "guideMeetingsCanFloating", text: "guideMeetingsCanFloatingText" },
    { icon: "shapes", title: "guideMeetingsCanOrganize", text: "guideMeetingsCanOrganizeText" },
    { icon: "search", title: "guideMeetingsCanLibrary", text: "guideMeetingsCanLibraryText" },
    { icon: "triangle-alert", title: "guideMeetingsCanGaps", text: "guideMeetingsCanGapsText" },
    { icon: "lock", title: "guideMeetingsCanPrivate", text: "guideMeetingsCanPrivateText" },
  ],
  caffeinate: [
    { icon: "zap", title: "guideCaffeinateCanCharger", text: "guideCaffeinateCanChargerText" },
    { icon: "monitor", title: "guideCaffeinateCanScreen", text: "guideCaffeinateCanScreenText" },
    { icon: "laptop", title: "guideCaffeinateCanLid", text: "guideCaffeinateCanLidText" },
    { icon: "timer", title: "guideCaffeinateCanTime", text: "guideCaffeinateCanTimeText" },
  ],
  activity: [
    { icon: "mouse-pointer-2", title: "guideActivityCanPointer", text: "guideActivityCanPointerText" },
    { icon: "timer", title: "guideActivityCanTime", text: "guideActivityCanTimeText" },
    { icon: "calendar-clock", title: "guideActivityCanSchedule", text: "guideActivityCanScheduleText" },
    { icon: "shield-check", title: "guideActivityCanSafe", text: "guideActivityCanSafeText" },
  ],
  proxy: [
    { icon: "app-window", title: "guideProxyCanOpen", text: "guideProxyCanOpenText" },
    { icon: "route", title: "guideProxyCanThrough", text: "guideProxyCanThroughText" },
    { icon: "share-2", title: "guideProxyCanShare", text: "guideProxyCanShareText" },
    { icon: "key-round", title: "guideProxyCanProviders", text: "guideProxyCanProvidersText" },
    { icon: "terminal", title: "guideProxyCanOther", text: "guideProxyCanOtherText" },
  ],
  devices: [
    { icon: "link", title: "guideDevicesCanPair", text: "guideDevicesCanPairText" },
    { icon: "power", title: "guideDevicesCanTools", text: "guideDevicesCanToolsText" },
    { icon: "monitor", title: "guideDevicesCanScreen", text: "guideDevicesCanScreenText" },
    { icon: "folder-open", title: "guideDevicesCanFiles", text: "guideDevicesCanFilesText" },
    { icon: "mail", title: "guideDevicesCanMailbox", text: "guideDevicesCanMailboxText" },
    { icon: "app-window", title: "guideDevicesCanApps", text: "guideDevicesCanAppsText" },
    { icon: "play", title: "guideDevicesCanActions", text: "guideDevicesCanActionsText" },
    { icon: "shield", title: "guideDevicesCanControl", text: "guideDevicesCanControlText" },
    { icon: "refresh-cw", title: "guideDevicesCanUpdate", text: "guideDevicesCanUpdateText" },
  ],
  launcher: [
    { icon: "search", title: "guideLauncherCanEverywhere", text: "guideLauncherCanEverywhereText" },
    { icon: "app-window", title: "guideLauncherCanRemote", text: "guideLauncherCanRemoteText" },
    { icon: "sparkles", title: "guideLauncherCanVerbs", text: "guideLauncherCanVerbsText" },
    { icon: "zap", title: "guideLauncherCanActions", text: "guideLauncherCanActionsText" },
  ],
};

/** The first steps of each tool, in the order a person takes them. A button is named by its exact label. */
const steps: Record<string, GuideStep[]> = {
  meetings: [
    { text: "guideMeetingsChoose", view: "meetings", route: "meetings:downloads" },
    { text: "guideMeetingsRecord", view: "meetings", spot: '[data-module-view="meetings"] .record-button' },
  ],
  caffeinate: [
    { text: "guideCaffeinateOn", view: "caffeinate", spot: '[data-tool-card="caffeinate"]' },
    { text: "guideCaffeinateQuick", view: "caffeinate", spot: '[data-tool-card="caffeinate"]' },
  ],
  activity: [
    { text: "guideActivityPermission", view: "settings", press: "#settings-tab-privacy", spot: ".settings-permissions" },
    { text: "guideActivityOn", view: "activity", spot: '[data-tool-card="activity"]' },
  ],
  proxy: [
    { text: "guideProxyOpen", view: "proxy", press: "#proxy-role-tab-client", spot: "#proxy-client" },
    { text: "guideProxyShare", view: "proxy", press: "#proxy-role-tab-server", spot: "#proxy-server" },
  ],
  devices: [
    { text: "guideDevicesAllow", view: "devices", spot: "#allow-control" },
    { text: "guideDevicesConnect", view: "devices", spot: "#add-device" },
    { text: "guideDevicesUpdate", view: "settings", press: "#settings-tab-about", spot: "#auto-update-row" },
  ],
  launcher: [
    { text: "guideLauncherTry", view: "settings", route: "launcher" },
    { text: "guideLauncherShortcut", view: "settings", press: "#settings-tab-general", spot: "#launcher-shortcut-setting" },
  ],
};

/** What each tool can do, for the search: the words of the guide and the view they lead to. */
export function guidePlaces(translate: (message: Message) => string) {
  return entries().flatMap(entry => entry.can.map(item => ({
    view: entry.id === "launcher" ? "settings" : tools.find(tool => tool.id === entry.id)?.view ?? entry.id, glyph: item.icon,
    name: translate(item.title), about: translate(item.text), location: translate(entry.title),
  })));
}

/** What the guide shows: every tool of the registry, then Devices, then Quick launcher. */
function entries(): Entry[] {
  const fromTools: Entry[] = tools.map(tool => ({
    id: tool.id, title: tool.title, icon: tool.icon, line: tool.description, clip: tool.help.clip,
    can: can[tool.id] ?? [], steps: steps[tool.id] ?? [],
  }));
  return [
    ...fromTools,
    {
      id: "devices", title: "devices", icon: "monitor-smartphone", line: "guideDevicesLine",
      clip: { video: devicesClip, poster: devicesPoster, label: "devicesClip" }, can: can.devices, steps: steps.devices,
    },
    {
      id: "launcher", title: "launcherTitle", icon: "search", line: "guideLauncherLine",
      can: can.launcher, steps: steps.launcher,
    },
  ];
}

/**
 * The guide: a button in the title bar that opens, at any time, what the toolbox has. One tab per tool, its clip
 * playing, what it is for, its first steps, each of which leads to its place, and what it can do. A window that controls another device has
 * none, as it has no bell.
 */
export function mountGuide({ translate, refreshIcons, follow }: {
  translate: (message: Message) => string;
  refreshIcons: () => void;
  /** Opens the place of a step and lights it. */
  follow: (step: GuideStep) => void;
}) {
  const tip = document.querySelector<HTMLElement>(".tour-tip")!;
  const button = document.getElementById("guide-button") as HTMLButtonElement;
  const overlay = document.getElementById("guide-window")!;
  const body = document.getElementById("guide-body")!;
  const close = document.getElementById("guide-close") as HTMLButtonElement;
  const english = (key: Message): string => messages.en[key];
  const videos = new Map<string, HTMLVideoElement>();

  const list = entries();
  /** The first steps of each tab, which a device that cannot run its tool replaces with the reason. */
  const firstSteps = new Map<string, { steps: HTMLElement[]; reason: HTMLElement }>();
  const panels = list.map(entry => {
    let stage: HTMLElement;
    if (entry.clip) {
      const video = h("video", {
        muted: true, loop: true, playsinline: true, preload: "none", tabindex: "-1", poster: entry.clip.poster,
        "data-label": entry.clip.label, "aria-label": english(entry.clip.label),
      });
      video.src = entry.clip.video;
      videos.set(entry.id, video);
      stage = h("div", { class: "tour-stage" }, video);
    } else {
      stage = h("div", { class: "tour-stage", "data-still": true, "aria-hidden": "true" }, h("i", { "data-lucide": entry.icon }));
    }
    const rows = entry.steps.map((step, index) => {
      const row = h("button", { type: "button", class: "tour-step" },
        h("span", { class: "tour-step-number", "aria-hidden": "true" }, String(index + 1)),
        h("span", { "data-text": step.text }, english(step.text)),
        h("i", { "data-lucide": "chevron-right" }));
      row.addEventListener("click", () => {
        // A step leads away, so it ends the tour too, without its last page.
        dialog.close(false);
        follow(step);
      });
      return h("li", {}, row);
    });
    const abilities = entry.can.map(item => h("li", { class: "tour-can-item" },
      h("i", { "data-lucide": item.icon }),
      h("div", {},
        h("strong", { "data-text": item.title }, english(item.title)),
        h("p", { "data-text": item.text }, english(item.text)))));
    const stepsHead = h("h3", { "data-text": "guideFirstSteps" }, english("guideFirstSteps"));
    const stepsList = h("ol", { class: "tour-steps" }, ...rows);
    const reason = h("p", { class: "tour-reason", hidden: true });
    firstSteps.set(entry.id, { steps: [stepsHead, stepsList], reason });
    return h("div", { class: "tour-panel" },
      h("div", { class: "tour-top" }, stage,
        h("div", { class: "tour-words" },
          h("p", { class: "tour-line", "data-text": entry.line }, english(entry.line)),
          stepsHead, stepsList, reason)),
      h("h3", { "data-text": "guideCan" }, english("guideCan")),
      h("ul", { class: "tour-can" }, ...abilities));
  });

  /** Only the clip of the tab in view plays, and only while the window shows. */
  function play(id?: string): void {
    for (const [owner, video] of videos) {
      if (owner === id && !reducedMotion.matches) void video.play().catch(() => {});
      else video.pause();
    }
  }

  const tabs = tabset({
    id: "guide", label: translate("guide"), labelKey: "guide", translate, className: "tour-tabs",
    tabs: list.map((entry, index) => ({ id: entry.id, title: entry.title, icon: entry.icon, panel: panels[index] })),
    onSelect: id => {
      if (dialog.isOpen()) play(id);
      if (touring && !ending) renderTour();
    },
  });

  // The guided tour: the same tabs, one after another, with Back and Next in a footer. It always ends on a page that
  // says where the guide is, so a person who skips it still learns where to find it again.
  const end = h("div", { class: "tour-end", hidden: true },
    h("span", { class: "tour-end-key", "aria-hidden": "true" }, h("i", { "data-lucide": "circle-play" })),
    h("h2", { "data-text": "guideTourEndTitle" }, english("guideTourEndTitle")),
    h("p", { "data-text": "guideTourEndText" }, english("guideTourEndText")));
  body.append(tabs.bar, tabs.panels, end);
  const startTour = actionButton({
    icon: "play", tone: "secondary", class: "tour-start",
    label: h("span", { "data-text": "guideTour" }, english("guideTour")), onClick: () => tour(),
  });
  overlay.querySelector("header")!.insertBefore(startTour, close);
  const backLabel = h("span", {});
  const nextLabel = h("span", {});
  const back = actionButton({ icon: "arrow-left", tone: "secondary", label: backLabel, onClick: () => step(-1) });
  const skip = textLink({ label: h("span", { "data-text": "guideTourSkip" }, english("guideTourSkip")), onClick: () => finishTour() });
  const next = actionButton({ trailing: "arrow-right", tone: "primary", label: nextLabel, onClick: () => ending ? dialog.close() : step(1) });
  const footer = h("footer", { class: "tour-footer", hidden: true }, back, h("span", { class: "tour-gap" }), skip, next);
  overlay.querySelector(".log-window")!.append(footer);
  refreshIcons();
  let touring = false;
  let ending = false;
  let nextGlyph = "arrow-right";

  const position = (): number => list.findIndex(entry => entry.id === tabs.selected());

  /** The words of the footer follow the step: Back and Next name the step they lead to. */
  function renderTour(): void {
    const at = ending ? list.length : position();
    back.toggleAttribute("data-gone", at === 0);
    back.inert = at === 0;
    skip.toggleAttribute("data-gone", ending);
    skip.inert = ending;
    if (at > 0) fadeText(backLabel, translate(list[at - 1].title));
    fadeText(nextLabel, translate(ending ? "guideTourDone" : at === list.length - 1 ? "guideTourEndStep" : list[at + 1].title));
    // A drawn icon drops its name, so the glyph shown is kept here and drawn again only when it changes.
    const wanted = ending ? "check" : "arrow-right";
    const glyph = next.querySelector<SVGElement>("svg, i");
    if (glyph && nextGlyph !== wanted) {
      nextGlyph = wanted;
      glyph.setAttribute("data-lucide", wanted);
      refreshIcons();
    }
  }

  function step(by: number): void {
    if (ending) {
      ending = false;
      swap([tabs.bar, tabs.panels], [end]);
      play(tabs.selected());
      renderTour();
      return;
    }
    const at = position() + by;
    if (at >= list.length) return finishTour();
    tabs.select(list[at].id);
    renderTour();
  }

  /** The last page: where the guide is. Skip and every way out of the tour lead here first. */
  function finishTour(): void {
    ending = true;
    localStorage.setItem(TOUR_SEEN, "seen");
    play();
    swap([end], [tabs.bar, tabs.panels]);
    renderTour();
    next.focus({ preventScroll: true });
  }

  function tour(): void {
    touring = true;
    ending = false;
    overlay.toggleAttribute("data-tour", true);
    setHidden(startTour, true);
    setHidden(footer, false);
    tabs.select(list[0].id);
    if (!dialog.isOpen()) open();
    else play(tabs.selected());
    renderTour();
  }

  const dialog = mountWindow(overlay, close, {
    // A tour that closes before its last page shows that page first.
    dismiss: () => touring && !ending ? finishTour() : dialog.close(),
    // Something else took the person to another view: the window goes, the tour with it.
    leave: () => dialog.close(false),
    onClose: () => {
      button.setAttribute("aria-expanded", "false");
      play();
      if (!touring) return;
      const shown = ending;
      touring = false;
      ending = false;
      overlay.removeAttribute("data-tour");
      setHidden(startTour, false);
      setHidden(footer, true);
      swap([tabs.bar, tabs.panels], [end]);
      // The tour ended on its last page: the button it spoke of lights up.
      if (shown) window.setTimeout(() => spotlight(button), 200);
    },
  });

  function open(id?: string): void {
    if (id && list.some(entry => entry.id === id)) tabs.select(id);
    if (dialog.isOpen()) return;
    button.setAttribute("aria-expanded", "true");
    dialog.open(button, close);
    play(tabs.selected());
  }

  button.addEventListener("click", () => {
    // The button closes its own window too, and a tour first shows its last page, as every way out does.
    if (dialog.isOpen()) return touring && !ending ? finishTour() : dialog.close();
    open();
  });
  setHidden(tip, false);

  return {
    open,
    /** The guided tour, from its first tab. A new installation opens it once the setup guide closes. */
    tour,
    /**
     * A tool this device cannot run keeps its tab, which says what the toolbox has, and shows why in place of its
     * first steps, which would lead nowhere.
     */
    unsupported(id: string, reason: Message | undefined): void {
      const place = firstSteps.get(id);
      if (!place) return;
      for (const node of place.steps) setHidden(node, reason !== undefined);
      if (reason) {
        place.reason.setAttribute("data-text", reason);
        place.reason.textContent = translate(reason);
      }
      setHidden(place.reason, reason === undefined);
    },
    /** Whether the tour was taken to its end on this device. */
    seen: () => localStorage.getItem(TOUR_SEEN) === "seen",
    retranslate: () => {
      tabs.retranslate();
      if (touring) renderTour();
    },
  };
}
