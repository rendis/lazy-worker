import "./navigation.css";
import { listen } from "@tauri-apps/api/event";
import { desktop, type LauncherSnapshot } from "../bridge/desktop";
import { clearMeetingFavorites, meetingGeneration, meetingShortcuts, meetingTaskCount, onMeetingFavoritesChanged } from "../bridge/meeting-favorites";
import { meetingTitle } from "../bridge/meeting-title";
import { native } from "../bridge/preview/base";
import type { Message } from "../i18n/messages";
import { drawIcons, h, icon, setText } from "../ui/dom";
import { fadeThrough, hideNow, setHidden } from "../ui/motion";
import { commandKey } from "../ui/shortcut";
import { mountWindow } from "../ui/windows";
import { emptySnapshot, launcherHints, mountResults, ownMatch } from "./launcher-results";
import { findPlaces } from "./places";

type Host = {
  translate(key: Message): string;
  remote: boolean;
  openView(view: string): void;
  /** Opens a view by the name of its section in the page, a tool or not. */
  openPlace(view: string): void;
  /** Draws what a view only draws when it shows (the devices), so the search finds their places. */
  prepare(): Promise<void>;
  /** The articles of Help, which the search of another device's window finds by their words. Each opens itself. */
  guide(): { glyph: string; name: string; about: string; location: string; open(): void }[];
  /** Opens a place of the panel by its route, as the bell and the Quick launcher do. */
  openRoute(route: string): void;
  meetings: {
    open(id: string, line?: number, tab?: "summary" | "notes" | "transcript"): void;
    showLibrary(): void;
    showTasks(): void;
  };
};
type Result = { name: string; glyph: string; location?: string; open(): void };

const normalize = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** Shortcuts only carry identifiers. The library still owns the save, unlock and open flows. */
export function mountNavigation({ translate: t, remote, openView, openPlace, openRoute, prepare, guide, meetings }: Host) {
  const element = (id: string) => document.getElementById(id)!;
  const list = element("nav-favorites");
  const favoritesTitle = element("nav-favorites-title");
  const section = document.querySelector<HTMLElement>('[data-module-view="meetings"]')!;
  const library = section.querySelector<HTMLElement>(".lib")!;
  const actions = section.querySelector<HTMLElement>(".module-actions")!;
  const meetingsButton = document.querySelector<HTMLButtonElement>('.sidebar [data-view="meetings"]')!;
  const trigger = element("workspace-search");
  const input = element("jump-input") as HTMLInputElement;
  const results = element("jump-results");
  const status = element("jump-status");
  let serial = 0;
  let timer: number | undefined;

  for (const entry of document.querySelectorAll('[data-view="meetings"]:not([data-meetings-settings])')) {
    entry.addEventListener("click", () => meetings.showLibrary());
  }
  function openTasks(): void {
    openView("meetings");
    meetings.showTasks();
  }
  for (const entry of document.querySelectorAll("[data-home-tasks]")) entry.addEventListener("click", openTasks);
  element("appearance-button").addEventListener("click", () => {
    const theme = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
    document.querySelector<HTMLButtonElement>(`[data-theme-choice="${theme}"]`)?.click();
  });

  // The document has its own header.
  function location(): void {
    const page = actions.dataset.meetingPage;
    const inLibrary = page === "library";
    const inDocument = inLibrary && library.hasAttribute("data-doc");
    section.toggleAttribute("data-document", inDocument);
    const location = element("window-location");
    location.toggleAttribute("data-document", !section.hidden && inDocument);
    if (section.hidden || inDocument) {
      location.removeAttribute("data-back");
    } else {
      const word = location.querySelector<HTMLElement>("span");
      if (!word) return;
      const [key, glyph] = page === "notes" ? ["meetingPrepNotes", "notebook-pen"] as const
        : page === "recover-notes" ? ["meetingNotesRecover", "notebook-pen"] as const
        : page === "finish" ? ["meetingFinishBreadcrumb", "file-text"] as const
        : page === "settings" ? ["meetingsSettingsOpen", "sliders-horizontal"] as const
        : library.hasAttribute("data-live") ? ["liveNav", "mic"] as const
        : ["meetings", "audio-lines"] as const;
      const back = !remote && (!inLibrary || library.hasAttribute("data-live"));
      if (word.dataset.text !== key || location.hasAttribute("data-back") !== back) {
        word.dataset.text = key;
        // Swap the icon and the space for Back with the title, in step with the header controls.
        fadeThrough(location, () => {
          if (!word.isConnected || section.hidden || location.hasAttribute("data-document")) return;
          location.toggleAttribute("data-back", back);
          setText(word, t(key));
          word.previousElementSibling?.replaceWith(icon(glyph));
          drawIcons();
        });
      }
    }
  }
  const observer = new MutationObserver(location);
  observer.observe(library, { attributes: true, attributeFilter: ["data-doc", "data-live"] });
  observer.observe(actions, { attributes: true, attributeFilter: ["data-meeting-page"] });
  observer.observe(section, { attributes: true, attributeFilter: ["hidden"] });

  function shortcuts(): void {
    const favorites = meetingShortcuts();
    if (meetingTaskCount() === undefined) {
      hideNow(favoritesTitle, true);
      list.replaceChildren();
      if (jump.isOpen()) jump.close();
      return;
    }
    setHidden(favoritesTitle, favorites.length === 0);
    const entries = new Map([...list.querySelectorAll<HTMLButtonElement>("button")].map(node => [node.dataset.shortcut, node]));
    const active = document.activeElement;
    for (const { id, ...item } of favorites) {
      const title = meetingTitle(item, t);
      const button = entries.get(id) ?? h("button", { type: "button", class: "nav-button", "data-shortcut": id }, icon("file-text"), h("span"));
      if (!entries.has(id)) {
        button.addEventListener("click", () => { openView("meetings"); meetings.open(id); });
        list.append(button);
      }
      entries.delete(id);
      setText(button.lastElementChild as HTMLElement, title);
      button.dataset.tip = title;
    }
    for (const entry of entries.values()) {
      if (entry === active) meetingsButton.focus({ preventScroll: true });
      entry.remove();
    }
    drawIcons();
  }

  // Cmd+K is the Quick launcher's search inside the panel: the same engine ranks the same rows, which are run by the
  // same code (`launcher-results.ts`). Besides them it shows the places of the panel that it finds in the page.
  let snapshot: LauncherSnapshot = emptySnapshot();
  let places: Result[] = [];
  let meetingRows: Result[] = [];
  let baseStatus = "";
  let statusTimer: number | undefined;
  const hints = launcherHints(t);
  const foot = h("div", { class: "ln-foot" }, hints.root);
  status.after(foot);
  results.classList.add("ln-body");
  const lines = mountResults(results, input, {
    t,
    engine: !remote,
    snapshot: () => snapshot,
    extra: () => [
      ...places.map(place => ownMatch({ id: `place:${place.name}:${place.location ?? ""}`, section: "places", title: place.name, subtitle: place.location ?? "", glyph: place.glyph, label: t("open"), open: place.open })),
      ...meetingRows.map(place => ownMatch({ id: `meeting:${place.name}:${place.location ?? ""}`, section: "meetings", title: place.name, subtitle: place.location ?? "", glyph: place.glyph, label: t("open"), open: place.open })),
    ],
    openRoute,
    say(text, tone = "neutral", clearAfter = 0) {
      window.clearTimeout(statusTimer);
      status.textContent = text;
      if (tone === "neutral") status.removeAttribute("data-tone");
      else status.dataset.tone = tone;
      if (clearAfter > 0) statusTimer = window.setTimeout(() => { status.textContent = baseStatus; status.removeAttribute("data-tone"); }, clearAfter);
    },
    busy: on => results.setAttribute("aria-busy", String(on)),
    refresh: () => readSnapshot(),
    close: () => jump.close(false),
  });
  /** What the engine builds its rows from: this device as the app sees it now, which the Quick launcher reads too. */
  async function readSnapshot(): Promise<void> {
    if (remote) return;
    try {
      if (native) {
        snapshot = await desktop.getLauncherSnapshot();
      } else if (snapshot.refreshing) {
        snapshot = (await import("./launcher-preview")).previewSnapshot();
      }
      if (jump.isOpen()) lines.render();
    } catch {
      // The last snapshot stays.
    }
  }
  if (native && !remote) void listen("launcher-updated", () => { if (jump.isOpen()) void readSnapshot(); }).catch(() => {});

  function reset(): void {
    window.clearTimeout(timer);
    window.clearTimeout(statusTimer);
    serial++;
    places = [];
    meetingRows = [];
    baseStatus = "";
    lines.leave();
    input.value = "";
    lines.reset();
    results.replaceChildren();
    status.textContent = "";
    status.removeAttribute("data-tone");
  }
  const jump = mountWindow(element("jump-window"), element("jump-close"), { onClose: reset });
  function setStatus(message?: Message): void {
    baseStatus = message ? t(message) : "";
    status.textContent = baseStatus;
  }
  function filter(): void {
    window.clearTimeout(timer);
    const token = ++serial;
    const query = input.value.trim();
    const term = normalize(query);
    const pages: Result[] = [];
    for (const entry of document.querySelectorAll<HTMLButtonElement>('.sidebar [data-view]')) {
      if (entry.closest("[hidden], [inert]") || entry.disabled || (remote && entry.hasAttribute("data-local-only"))) continue;
      const key = entry.querySelector<HTMLElement>("[data-text]")?.dataset.text as Message | undefined;
      // Words that find a view by what people call it, besides its name: Awake is also "actividad" or "reposo".
      const words = key === "awake" ? ` ${t("awakeSearchWords")}` : "";
      if (!key || !normalize(`${t(key)}${words}`).includes(term)) continue;
      const glyph = entry.querySelector<HTMLElement>("[data-lucide]")?.dataset.lucide ?? "arrow-right";
      pages.push({ glyph, name: t(key), open: () => entry.click() });
    }
    if (desktop.system.can.meetings && normalize(t("libTasks")).includes(term)) {
      pages.push({ glyph: "list-checks", name: t("libTasks"), location: t("meetings"), open: openTasks });
    }
    if (term) {
      // Everything a view has, by the words it shows. Another device's window also finds the articles of Help here;
      // on this device the engine finds them.
      const known = new Set(pages.map(page => normalize(page.name)));
      for (const place of findPlaces(term, openPlace)) {
        if (!place.location.includes("›") && known.has(normalize(place.name))) continue;
        // The engine already lists the articles of Help on this device.
        if (!remote && place.location === t("help")) continue;
        pages.push(place);
      }
      if (remote) {
        for (const entry of guide()) {
          if (!normalize(`${entry.name} ${entry.about}`).includes(term)) continue;
          pages.push({ glyph: entry.glyph, name: entry.name, location: entry.location, open: entry.open });
        }
      }
    }
    places = pages;
    meetingRows = [];
    if (remote || !query || !desktop.system.can.meetings) {
      setStatus();
      return lines.render();
    }
    if (meetingTaskCount() === undefined) {
      setStatus("goSearchLocked");
      return lines.render();
    }
    setStatus("goSearchWait");
    lines.render();
    const readAt = meetingGeneration();
    const valid = () => token === serial && readAt === meetingGeneration() && jump.isOpen();
    timer = window.setTimeout(async () => {
      try {
        const { hits } = await desktop.searchMeetings(query);
        if (!valid()) return;
        const seen = new Set<string>();
        const rows: Result[] = [];
        for (const { item, segment, kind } of hits) {
          if (seen.has(item.id)) continue;
          seen.add(item.id);
          const tab = kind === "transcript" || kind === "notes" ? kind : "summary";
          const place = tab === "transcript" ? "docTranscript" : tab === "notes" ? "docNotes" : "meetings";
          const id = item.id;
          rows.push({
            glyph: "file-text", name: meetingTitle(item, t), location: t(place),
            open: () => { openView("meetings"); meetings.open(id, segment ?? undefined, tab); },
          });
          if (rows.length >= 12) break;
        }
        meetingRows = rows;
        setStatus();
        lines.render();
      } catch (error) {
        if (!valid()) return;
        if (error === "meetingsLocked" || error === "vaultKeyMissing") clearMeetingFavorites();
        else setStatus("goSearchUnavailable");
      }
    }, 160);
  }
  function open(from: HTMLElement): void {
    if (document.querySelector(".log-overlay[data-open]")) return;
    jump.open(from, input);
    filter();
    if (native && !remote) void desktop.refreshLauncher().catch(() => {});
    void readSnapshot();
    void prepare().then(() => { if (jump.isOpen() && input.value.trim()) filter(); }).catch(() => {});
  }
  setText(trigger.querySelector<HTMLElement>(".nav-shortcut")!, `${commandKey} K`);
  trigger.addEventListener("click", () => open(trigger));
  document.addEventListener("keydown", event => {
    if ((!event.metaKey && !event.ctrlKey) || event.key.toLowerCase() !== "k" || event.altKey || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    if (jump.isOpen()) jump.close();
    else open(document.activeElement instanceof HTMLElement ? document.activeElement : trigger);
  });
  input.addEventListener("input", () => {
    lines.reset();
    filter();
  });
  input.addEventListener("keydown", event => { lines.key(event); });
  onMeetingFavoritesChanged(shortcuts);
  location();
  return {
    retranslate() {
      input.placeholder = t("launcherPlaceholder");
      hints.retranslate();
      shortcuts();
      if (jump.isOpen()) filter();
    },
  };
}
