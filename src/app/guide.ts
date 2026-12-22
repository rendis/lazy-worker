import "./guide.css";
import caffeinateClip from "../assets/clips/caffeinate-loop.mp4";
import caffeinatePoster from "../assets/clips/caffeinate-poster.jpg";
import devicesClip from "../assets/clips/devices-loop.mp4";
import devicesPoster from "../assets/clips/devices-poster.jpg";
import launcherClip from "../assets/clips/launcher-loop.mp4";
import launcherPoster from "../assets/clips/launcher-poster.jpg";
import whiteboardClip from "../assets/clips/whiteboard-loop.mp4";
import whiteboardPoster from "../assets/clips/whiteboard-poster.jpg";
import { messages, type Message } from "../i18n/messages";
import { h } from "../ui/dom";
import { fadeText, reducedMotion, setHidden, spotlight, swap } from "../ui/motion";
import { tabset } from "../ui/tabs";
import { actionButton, iconButton, textLink } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { tools } from "./modules";

/**
 * One first step of a tool: its words, and the place it leads to. `route` is a route of the bell (`openRoute`); else the
 * view opens, `press` is pressed there when given, and `spot` is lit so the eye finds it.
 */
export type GuideStep = { text: Message; view: string; route?: string; press?: string; spot?: string };

/** One thing a tool can do: its icon, its name, one line, and the article of Help that tells it step by step. */
type Can = { icon: string; title: Message; text: Message; article: string };

type Entry = {
  id: string; title: Message; icon: string; headline: Message; line: Message;
  clip?: { video: string; poster: string; label: Message };
  can: readonly [Can, Can, Can];
  steps: GuideStep[];
};

/** The person reached the end of the tour once on this device, so the first steps of Inicio check it. */
const TOUR_SEEN = "lazy-worker-tour";

/**
 * The short visit: for each tool, three things it does, each in one line and each with the article of Help that tells
 * it step by step (src/help/articles.ts). The README holds the full list, and Help every step.
 */
const can: Record<string, readonly [Can, Can, Can]> = {
  meetings: [
    { icon: "mic", title: "guideMeetingsCardRecord", text: "guideMeetingsCardRecordText", article: "record" },
    { icon: "users", title: "guideMeetingsCardVoices", text: "guideMeetingsCardVoicesText", article: "speakers" },
    { icon: "sparkles", title: "guideMeetingsCardSummary", text: "guideMeetingsCardSummaryText", article: "summary" },
  ],
  awake: [
    { icon: "coffee", title: "guideAwakeCardAwake", text: "guideAwakeCardAwakeText", article: "keep-awake" },
    { icon: "mouse-pointer-2", title: "guideAwakeCardActive", text: "guideAwakeCardActiveText", article: "appear-active" },
    { icon: "zap", title: "guideAwakeCardBolt", text: "guideAwakeCardBoltText", article: "what-is" },
  ],
  proxy: [
    { icon: "app-window", title: "guideAiCardOpen", text: "guideAiCardOpenText", article: "ai-open" },
    { icon: "key-round", title: "guideAiCardProviders", text: "guideAiCardProvidersText", article: "providers" },
    { icon: "share-2", title: "guideAiCardShare", text: "guideAiCardShareText", article: "share" },
  ],
  devices: [
    { icon: "link", title: "guideDevicesCardPair", text: "guideDevicesCardPairText", article: "pair" },
    { icon: "monitor", title: "guideDevicesCardControl", text: "guideDevicesCardControlText", article: "control" },
    { icon: "app-window", title: "guideDevicesCardApps", text: "guideDevicesCardAppsText", article: "apps" },
  ],
  launcher: [
    { icon: "search", title: "guideLauncherCardAnywhere", text: "guideLauncherCardAnywhereText", article: "launcher" },
    { icon: "sparkles", title: "guideLauncherCardVerbs", text: "guideLauncherCardVerbsText", article: "launcher" },
    { icon: "keyboard", title: "guideLauncherCardShortcut", text: "guideLauncherCardShortcutText", article: "menu-bar" },
  ],
  whiteboard: [
    { icon: "pen-tool", title: "guideWhiteboardCardBoard", text: "guideWhiteboardCardBoardText", article: "whiteboard" },
    { icon: "monitor", title: "guideWhiteboardCardScreen", text: "guideWhiteboardCardScreenText", article: "whiteboard" },
    { icon: "clapperboard", title: "guideWhiteboardCardNarration", text: "guideWhiteboardCardNarrationText", article: "whiteboard" },
  ],
};

/** The first step of each tool, which leads to its place. A button is named by its exact label. */
const steps: Record<string, GuideStep[]> = {
  meetings: [{ text: "guideMeetingsRecord", view: "meetings", spot: ".lib-record, [data-meetings-record]" }],
  awake: [{ text: "guideCaffeinateOn", view: "caffeinate", spot: '[data-tool-card="caffeinate"]' }],
  proxy: [{ text: "guideProxyOpen", view: "proxy", press: "#proxy-role-tab-client", spot: "#proxy-client" }],
  devices: [{ text: "guideDevicesConnect", view: "devices", spot: "#add-device" }],
  launcher: [{ text: "guideLauncherTry", view: "settings", route: "launcher" }],
  whiteboard: [{ text: "guideWhiteboardStep", view: "whiteboard", route: "tool:whiteboard" }],
};

/** What the guide shows: Meetings, Awake, AI apps, Devices, Quick launcher, then Boards. */
function entries(): Entry[] {
  const tool = (id: string) => tools.find(entry => entry.id === id)!;
  return [
    { id: "meetings", title: "meetings", icon: tool("meetings").icon, headline: "guideMeetingsHeadline", line: "guideMeetingsText", clip: tool("meetings").help.clip, can: can.meetings, steps: steps.meetings },
    {
      id: "awake", title: "awake", icon: "activity", headline: "guideAwakeHeadline", line: "guideAwakeText",
      clip: { video: caffeinateClip, poster: caffeinatePoster, label: "caffeinateClip" }, can: can.awake, steps: steps.awake,
    },
    { id: "proxy", title: "ai", icon: tool("proxy").icon, headline: "guideAiHeadline", line: "guideAiText", clip: tool("proxy").help.clip, can: can.proxy, steps: steps.proxy },
    {
      id: "devices", title: "devices", icon: "monitor-smartphone", headline: "guideDevicesHeadline", line: "guideDevicesText",
      clip: { video: devicesClip, poster: devicesPoster, label: "devicesClip" }, can: can.devices, steps: steps.devices,
    },
    {
      id: "launcher", title: "launcherTitle", icon: "search", headline: "guideLauncherHeadline", line: "guideLauncherText",
      clip: { video: launcherClip, poster: launcherPoster, label: "launcherClip" }, can: can.launcher, steps: steps.launcher,
    },
    {
      id: "whiteboard", title: "whiteboard", icon: "pen-tool", headline: "guideWhiteboardHeadline", line: "guideWhiteboardText",
      clip: { video: whiteboardClip, poster: whiteboardPoster, label: "whiteboardClip" }, can: can.whiteboard, steps: steps.whiteboard,
    },
  ];
}

/** The tab of the guide that holds a tool: Keep awake and Appear active share one. */
const entryOf = (id: string): string => id === "caffeinate" || id === "activity" ? "awake" : id === "ai" ? "proxy" : id;

/**
 * The guide: a button in the title bar that opens, at any time, a short visit of the toolbox. One tab per tool, its clip
 * playing, one sentence of what it is for, its first step, and three cards of what it does, each leading to its article
 * of Help. A window that controls another device has none, as it has no bell.
 */
export function mountGuide({ translate, refreshIcons, follow, read }: {
  translate: (message: Message) => string;
  refreshIcons: () => void;
  /** Opens the place of a step and lights it. */
  follow: (step: GuideStep) => void;
  /** Opens Help, at an article when given. */
  read: (article?: string) => void;
}) {
  const tip = document.querySelector<HTMLElement>(".tour-tip")!;
  const button = document.getElementById("guide-button") as HTMLButtonElement;
  const overlay = document.getElementById("guide-window")!;
  const body = document.getElementById("guide-body")!;
  const close = document.getElementById("guide-close") as HTMLButtonElement;
  const english = (key: Message): string => messages.en[key];
  const videos = new Map<string, HTMLVideoElement>();

  const list = entries();
  /** The first step of each tab, which a device that cannot run its tool replaces with the reason. */
  const firstSteps = new Map<string, { steps: HTMLElement; reason: HTMLElement }>();
  /** Leaves the guide for Help. A tour that is still on ends without its last page, as a step does. */
  function leaveFor(article?: string): void {
    dialog.close(false);
    read(article);
  }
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
    const first = entry.steps.map(step => textLink({
      label: h("span", { "data-text": step.text }, english(step.text)),
      class: "tour-first",
      onClick: () => {
        // A step leads away, so it ends the tour too, without its last page.
        dialog.close(false);
        follow(step);
      },
    }));
    const stepsBox = h("p", { class: "tour-first-line" },
      h("span", { class: "tour-first-label", "data-text": "guideFirstStep" }, english("guideFirstStep")), ...first);
    const reason = h("p", { class: "tour-reason", hidden: true });
    firstSteps.set(entry.id, { steps: stepsBox, reason });
    const cards = entry.can.map(item => h("li", { class: "tour-card" },
      h("strong", {}, h("i", { "data-lucide": item.icon }), h("span", { "data-text": item.title }, english(item.title))),
      h("p", { "data-text": item.text }, english(item.text)),
      textLink({
        label: [h("span", { "data-text": "helpReadMore" }, english("helpReadMore")), h("i", { "data-lucide": "arrow-right" })],
        class: "tour-read", onClick: () => leaveFor(item.article),
      })));
    return h("div", { class: "tour-panel" },
      h("div", { class: "tour-top" }, stage,
        h("div", { class: "tour-words" },
          h("h2", { class: "tour-headline", "data-text": entry.headline }, english(entry.headline)),
          h("p", { class: "tour-line", "data-text": entry.line }, english(entry.line)),
          stepsBox, reason)),
      h("ul", { class: "tour-cards" }, ...cards));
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
      reveal(id);
      if (dialog.isOpen()) play(id);
      if (touring && !ending) renderTour();
    },
  });

  // The guided tour: the same tabs, one after another, with how far it is, and Back and Next in the footer. It always
  // ends on a page that says where the guide and Help are, so a person who skips it still learns where to find them.
  const end = h("div", { class: "tour-end", hidden: true },
    h("span", { class: "tour-end-key", "aria-hidden": "true" }, h("i", { "data-lucide": "circle-play" })),
    h("h2", { "data-text": "guideTourEndTitle" }, english("guideTourEndTitle")),
    h("p", { "data-text": "guideTourEndText" }, english("guideTourEndText")));
  // More tabs than the window holds: the bar scrolls, its ends fade, and an arrow at each end shows there is more.
  const scrollBefore = iconButton({ icon: "chevron-left", label: translate("guideTabsBefore"), class: "tour-tabs-more", attributes: { "data-label": "guideTabsBefore" } });
  const scrollAfter = iconButton({ icon: "chevron-right", label: translate("guideTabsAfter"), class: "tour-tabs-more", attributes: { "data-label": "guideTabsAfter" } });
  scrollBefore.root.dataset.side = "before";
  scrollAfter.root.dataset.side = "after";
  const head = h("div", { class: "tour-tabs-head" }, tabs.bar, scrollBefore.root, scrollAfter.root);
  function markEnds(): void {
    const room = tabs.bar.scrollWidth - tabs.bar.clientWidth;
    head.toggleAttribute("data-before", tabs.bar.scrollLeft > 2);
    head.toggleAttribute("data-after", tabs.bar.scrollLeft < room - 2);
  }
  /** Brings the tab in view, with a little room beside it. */
  function reveal(id: string): void {
    const tab = tabs.bar.querySelector<HTMLElement>(`[data-tab="${id}"]`);
    if (!tab) return;
    const left = tab.offsetLeft - 36;
    const right = tab.offsetLeft + tab.offsetWidth + 36;
    const view = tabs.bar.clientWidth;
    if (left < tabs.bar.scrollLeft) tabs.bar.scrollTo({ left, behavior: reducedMotion.matches ? "auto" : "smooth" });
    else if (right > tabs.bar.scrollLeft + view) tabs.bar.scrollTo({ left: right - view, behavior: reducedMotion.matches ? "auto" : "smooth" });
  }
  for (const [button, direction] of [[scrollBefore.button, -1], [scrollAfter.button, 1]] as const) {
    button.addEventListener("click", () => tabs.bar.scrollBy({ left: direction * tabs.bar.clientWidth * 0.6, behavior: reducedMotion.matches ? "auto" : "smooth" }));
  }
  tabs.bar.addEventListener("scroll", markEnds, { passive: true });
  new ResizeObserver(markEnds).observe(tabs.bar);
  // How far the tour is: "2 of 5" and one bar for each tool.
  const countWords = h("span", { class: "tour-count-words" });
  const bars = h("span", { class: "tour-count-bars", "aria-hidden": "true" }, ...list.map(() => h("span")));
  const count = h("div", { class: "tour-count", role: "status" }, countWords, bars);
  body.append(head, tabs.panels, end);
  const startTour = actionButton({
    icon: "play", tone: "secondary", class: "tour-start",
    label: h("span", { "data-text": "guideTour" }, english("guideTour")), onClick: () => tour(),
  });
  overlay.querySelector("header")!.insertBefore(startTour, close);
  const backLabel = h("span", {});
  const nextLabel = h("span", {});
  const seeAll = textLink({
    label: [h("i", { "data-lucide": "book-open" }), h("span", { "data-text": "helpSeeAll" }, english("helpSeeAll"))],
    class: "tour-see-all", onClick: () => leaveFor(),
  });
  const back = actionButton({ icon: "arrow-left", tone: "secondary", label: backLabel, onClick: () => step(-1) });
  const skip = textLink({ label: h("span", { "data-text": "guideTourSkip" }, english("guideTourSkip")), onClick: () => finishTour() });
  const next = actionButton({ trailing: "arrow-right", tone: "primary", label: nextLabel, onClick: () => ending ? dialog.close() : step(1) });
  const tourControls = h("div", { class: "tour-controls", hidden: true }, back, skip, next);
  const footer = h("footer", { class: "tour-footer" }, seeAll, h("span", { class: "tour-gap" }), tourControls);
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
    fadeText(countWords, translate("guideTourCount").replace("{n}", String(Math.min(at + 1, list.length))).replace("{total}", String(list.length)));
    [...bars.children].forEach((bar, index) => bar.toggleAttribute("data-done", index <= at));
    // The count sits under the words of the tool in view.
    if (!ending) panels[at]?.querySelector(".tour-words")?.append(count);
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
      swap([head, tabs.panels], [end]);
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
    swap([end], [head, tabs.panels]);
    renderTour();
    next.focus({ preventScroll: true });
  }

  function tour(): void {
    touring = true;
    ending = false;
    overlay.toggleAttribute("data-tour", true);
    setHidden(startTour, true);
    setHidden(tourControls, false);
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
      setHidden(tourControls, true);
      count.remove();
      swap([head, tabs.panels], [end]);
      // The tour ended on its last page: the button it spoke of lights up.
      if (shown) window.setTimeout(() => spotlight(button), 200);
    },
  });

  function open(id?: string): void {
    const wanted = id && entryOf(id);
    if (wanted && list.some(entry => entry.id === wanted)) tabs.select(wanted);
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
    /** The guided tour, from its first tab. It starts only from the guide, never by itself. */
    tour,
    /**
     * A tool this device cannot run keeps its tab, which says what the toolbox has, and shows why in place of its
     * first step, which would lead nowhere.
     */
    unsupported(id: string, reason: Message | undefined): void {
      const place = firstSteps.get(entryOf(id));
      if (!place) return;
      setHidden(place.steps, reason !== undefined);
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
      scrollBefore.setLabel(translate("guideTabsBefore"));
      scrollAfter.setLabel(translate("guideTabsAfter"));
      if (touring) renderTour();
    },
  };
}
