import "./navigation.css";
import { desktop } from "../bridge/desktop";
import { clearMeetingFavorites, meetingGeneration, meetingShortcuts, meetingTaskCount, onMeetingFavoritesChanged } from "../bridge/meeting-favorites";
import { meetingTitle } from "../bridge/meeting-title";
import type { Message } from "../i18n/messages";
import { drawIcons, h, icon, setText } from "../ui/dom";
import { fadeThrough, hideNow, setHidden, spotlight } from "../ui/motion";
import { mountWindow } from "../ui/windows";
import { findPlaces } from "./places";

type Host = {
  translate(key: Message): string;
  remote: boolean;
  openView(view: string): void;
  /** Opens a view by the name of its section in the page, a tool or not. */
  openPlace(view: string): void;
  /** What the guide says each tool can do, which the search also finds by its words. */
  /** Draws what a view only draws when it shows (the devices), so the search finds their places. */
  prepare(): Promise<void>;
  guide(): { view: string; glyph: string; name: string; about: string; location: string }[];
  meetings: {
    open(id: string, line?: number, tab?: "summary" | "notes" | "transcript"): void;
    showLibrary(): void;
    showTasks(): void;
  };
};
type Result = { name: string; glyph: string; location?: string; open(): void };

const normalize = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** Shortcuts only carry identifiers. The library still owns the save, unlock and open flows. */
export function mountNavigation({ translate: t, remote, openView, openPlace, prepare, guide, meetings }: Host) {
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
  let selected = 0;
  let matches: Result[] = [];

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

  function reset(): void {
    window.clearTimeout(timer);
    serial++;
    matches = [];
    input.value = "";
    input.removeAttribute("aria-activedescendant");
    results.replaceChildren();
    status.textContent = "";
  }
  const jump = mountWindow(element("jump-window"), element("jump-close"), { onClose: reset });
  function activate(index: number): void {
    const rows = results.children;
    rows[selected]?.setAttribute("aria-selected", "false");
    selected = index;
    const active = rows[selected];
    if (!active) {
      input.removeAttribute("aria-activedescendant");
      return;
    }
    active.setAttribute("aria-selected", "true");
    input.setAttribute("aria-activedescendant", active.id);
    active.scrollIntoView({ block: "nearest" });
  }
  function choose(index: number): void {
    const item = matches[index];
    if (!item) return;
    jump.close(false);
    item.open();
  }
  function show(items: Result[], message?: Message): void {
    matches = items;
    results.replaceChildren(...items.map(({ glyph, name, location }, index) => {
      const row = h("div", { id: `jump-${index}`, role: "option", "aria-selected": "false" },
        icon(glyph), h("span", {}, name), location ? h("small", {}, location) : undefined);
      row.addEventListener("pointermove", () => { if (selected !== index) activate(index); });
      row.addEventListener("mousedown", event => event.preventDefault());
      row.addEventListener("click", () => choose(index));
      return row;
    }));
    status.textContent = message ? t(message) : items.length ? "" : t("goSearchNone");
    drawIcons();
    activate(0);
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
      if (!key || !normalize(t(key)).includes(term)) continue;
      const glyph = entry.querySelector<HTMLElement>("[data-lucide]")?.dataset.lucide ?? "arrow-right";
      pages.push({ glyph, name: t(key), open: () => entry.click() });
    }
    if (normalize(t("libTasks")).includes(term)) {
      pages.push({ glyph: "list-checks", name: t("libTasks"), location: t("meetings"), open: openTasks });
    }
    if (term) {
      // Everything a view has, by the words it shows, then what the guide says each tool can do.
      const known = new Set(pages.map(page => normalize(page.name)));
      for (const place of findPlaces(term, openPlace)) {
        if (!place.location.includes("›") && known.has(normalize(place.name))) continue;
        pages.push(place);
      }
      for (const entry of guide()) {
        if (!normalize(`${entry.name} ${entry.about}`).includes(term)) continue;
        pages.push({ glyph: entry.glyph, name: entry.name, location: entry.location, open: () => {
          openPlace(entry.view);
          // The guide names what a tool can do, not a row: its view opens and its title is lit.
          window.setTimeout(() => {
            const title = document.querySelector<HTMLElement>(`[data-module-view="${entry.view}"] .module-heading h1`);
            if (title) spotlight(title);
          }, 420);
        } });
      }
    }
    if (remote || !query) return show(pages);
    if (meetingTaskCount() === undefined) return show(pages, "goSearchLocked");
    show(pages, "goSearchWait");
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
        show([...pages, ...rows]);
      } catch (error) {
        if (!valid()) return;
        if (error === "meetingsLocked" || error === "vaultKeyMissing") clearMeetingFavorites();
        else show(pages, "goSearchUnavailable");
      }
    }, 160);
  }
  function open(from: HTMLElement): void {
    if (document.querySelector(".log-overlay[data-open]")) return;
    jump.open(from, input);
    filter();
    void prepare().then(() => { if (jump.isOpen() && input.value.trim()) filter(); }).catch(() => {});
  }
  trigger.addEventListener("click", () => open(trigger));
  document.addEventListener("keydown", event => {
    if ((!event.metaKey && !event.ctrlKey) || event.key.toLowerCase() !== "k" || event.altKey || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    if (jump.isOpen()) jump.close();
    else open(document.activeElement instanceof HTMLElement ? document.activeElement : trigger);
  });
  input.addEventListener("input", filter);
  input.addEventListener("keydown", event => {
    if (event.isComposing || !matches.length) return;
    if (event.key === "Enter") choose(selected);
    else if (event.key === "ArrowDown") activate((selected + 1) % matches.length);
    else if (event.key === "ArrowUp") activate((selected + matches.length - 1) % matches.length);
    else return;
    event.preventDefault();
  });
  onMeetingFavoritesChanged(shortcuts);
  location();
  return {
    retranslate() {
      input.placeholder = t("goSearchField");
      shortcuts();
      if (jump.isOpen()) filter();
    },
  };
}
