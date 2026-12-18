import { collapse, h, setText } from "../ui/dom";
import { actionButton, countBadge, emptyState, searchField, segments } from "../ui/ui";
import { glide, places } from "../ui/cards";
import { setHidden } from "../ui/motion";
import type { Message } from "../i18n/messages";

type Filter = "all" | "on" | "quick";

/** How long the list waits after a bolt changes before the row moves to its group, so a person who marks several in a row never has one slide away from under the pointer. */
const REGROUP_AFTER = 900;

/**
 * The tools pane of Inicio: a search, a choice of All, On or Quick start with their counts, and the rows that
 * `mountTool` built (it keeps them up to date). Marked tools come first under "Quick start", the others under "Other
 * tools"; a row that changes group glides there a moment after its bolt changes, never under the pointer. On never
 * reorders the list: a tool turns on and off by itself (timers, schedules, other devices), and a row that moves by itself
 * is a jump. A filter or a search shows a flat list in the fixed order.
 */
export function mountHomeTools(options: { translate: () => ((message: Message) => string) | undefined; refreshIcons: () => void; revealOptions: () => void }) {
  const t = (message: Message) => options.translate()?.(message) ?? message;
  const list = document.getElementById("home-tools")!;
  const active = document.getElementById("home-active-value")!;
  const view = list.closest<HTMLElement>("[data-module-view]")!;

  // Each row sits in a fold of its own, so a filter opens and closes it in place.
  const slots = [...list.querySelectorAll<HTMLElement>(":scope > .home-tool")].map(row => {
    const box = collapse(row);
    box.root.classList.add("home-tool-slot");
    list.append(box.root);
    // Detect meetings has no bolt: it is never in Quick start.
    const quickInput = row.querySelector<HTMLInputElement | HTMLButtonElement>("[data-tool-include]");
    return {
      row,
      box,
      quick: () => (quickInput instanceof HTMLButtonElement ? quickInput.getAttribute("aria-pressed") === "true" : quickInput?.checked ?? false),
      on: () => (row.querySelector<HTMLElement>(".status")?.dataset.mode ?? "off") !== "off",
      words: () => (row.querySelector(".home-tool-name")?.textContent ?? "").normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase(),
    };
  });

  const groupLabel = (key: Message) => {
    const name = h("span", { "data-text": key }, t(key));
    const count = countBadge("", { class: "home-group-count" });
    const box = collapse(h("p", { class: "home-group-label" }, name, count));
    box.root.classList.add("home-group");
    return { box, name, count };
  };
  const quickLabel = groupLabel("homeGroupQuick");
  const othersLabel = groupLabel("homeGroupOthers");

  // What a filter or a search that matches nothing says, with the one way back.
  const emptyTitle = h("h2");
  const emptyText = h("p", { class: "setting-note" });
  const showAll = actionButton({ icon: "list", label: h("span", { "data-text": "homeShowAll" }, t("homeShowAll")), tone: "secondary" });
  const empty = emptyState({ icon: "search", title: emptyTitle, text: emptyText, action: showAll, class: "home-tools-empty" });
  setHidden(empty, true);
  list.after(empty);

  // The search, in the head of the pane.
  const search = searchField({ placeholder: t("homeSearchTools"), clearLabel: t("homeClearSearch"), class: "home-search" });
  document.getElementById("home-tools-search")!.replaceWith(search.root);

  // The filter, under the head: each choice with its icon, its word and its count.
  const counts = { all: countBadge(), on: countBadge(), quick: countBadge() };
  const choice = (value: Filter, glyph: string, key: Message) => ({
    value, icon: glyph, tip: true, attributes: { "data-tip": t(key), "aria-label": t(key) }, label: [h("span", { "data-text": key }, t(key)), counts[value]],
  });
  const filterGroup = segments({
    name: "home-filter", icons: true, fit: true, class: "home-filter", label: t("homeTools"),
    choices: [choice("all", "layout-grid", "homeFilterAll"), choice("on", "power", "homeFilterOn"), choice("quick", "zap", "homeFilterQuick")],
  });
  document.getElementById("home-tools-filter")!.replaceWith(filterGroup);

  let filter: Filter = "all";
  let query = "";
  let regroupTimer = 0;
  /** The marks the order was last made from, so a change of a bolt is noticed whichever control made it. */
  let grouped = "";

  const marks = () => slots.map(slot => (slot.quick() ? "1" : "0")).join("");

  function setFilter(next: Filter): void {
    filter = next;
    for (const button of filterGroup.querySelectorAll<HTMLButtonElement>("[data-home-filter]")) {
      button.setAttribute("aria-pressed", String(button.dataset.homeFilter === next));
    }
    apply(false);
  }
  filterGroup.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLButtonElement>("[data-home-filter]");
    if (button) setFilter(button.dataset.homeFilter as Filter);
  });
  search.input.addEventListener("input", () => {
    query = search.input.value.trim().normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
    setHidden(search.clear, search.input.value === "");
    apply(false);
  });
  const clearSearch = () => {
    search.input.value = "";
    query = "";
    setHidden(search.clear, true);
    apply(false);
  };
  search.clearButton.addEventListener("click", () => {
    clearSearch();
    search.input.focus();
  });
  search.input.addEventListener("keydown", event => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    if (search.input.value) clearSearch();
    else search.input.blur();
  });
  showAll.addEventListener("click", () => {
    clearSearch();
    setFilter("all");
  });
  // "/" goes to the search while Inicio shows and no field has the focus. The options that hold it open first.
  document.addEventListener("keydown", event => {
    if (event.key !== "/" || view.hidden || event.metaKey || event.ctrlKey || event.altKey) return;
    if ((event.target as Element | null)?.closest("input, textarea, select, [contenteditable]")) return;
    event.preventDefault();
    options.revealOptions();
    search.input.focus();
  });
  // A bolt moves its row to its group a moment later.
  list.addEventListener("click", event => {
    if ((event.target as Element).closest("[data-tool-include]")) schedule();
  });
  list.addEventListener("change", event => {
    if ((event.target as Element).matches("[data-tool-include]")) schedule();
  });

  function schedule(): void {
    window.clearTimeout(regroupTimer);
    regroupTimer = window.setTimeout(() => {
      regroupTimer = 0;
      apply(true);
    }, REGROUP_AFTER);
  }

  /** Shows what matches, in its order. `regroup` lets a row change group now; otherwise the groups stay as they were. */
  function apply(regroup: boolean): void {
    const now = marks();
    if (grouped === "") grouped = now;
    if (now !== grouped && !regroup && regroupTimer === 0) schedule();
    if (regroup) grouped = now;
    const inQuick = (index: number) => grouped[index] === "1";
    const flat = filter !== "all" || query !== "";
    const matches = slots.map(slot => (filter === "all" || (filter === "on" ? slot.on() : slot.quick()))
      && (query === "" || slot.words().includes(query)));

    // The order: grouped (Quick start first) for All with no search, the fixed order otherwise.
    const quick = slots.filter((_, index) => inQuick(index));
    const others = slots.filter((_, index) => !inQuick(index));
    const grouping = !flat && quick.length > 0 && others.length > 0;
    const wanted: HTMLElement[] = grouping
      ? [quickLabel.box.root, ...quick.map(slot => slot.box.root), othersLabel.box.root, ...others.map(slot => slot.box.root)]
      : [quickLabel.box.root, othersLabel.box.root, ...slots.map(slot => slot.box.root)];
    const current = [...list.children];
    if (wanted.some((node, index) => current[index] !== node)) {
      const before = places(list);
      list.append(...wanted);
      glide(before);
    }
    quickLabel.box.set(grouping);
    othersLabel.box.set(grouping);
    setText(quickLabel.count, String(quick.length));
    setText(othersLabel.count, String(others.length));
    slots.forEach((slot, index) => slot.box.set(matches[index]));

    // The counts say what each choice would show, whatever the search.
    setText(counts.all, String(slots.length));
    const running = String(slots.filter(slot => slot.on()).length);
    setText(counts.on, running);
    setText(active, running);
    setText(counts.quick, String(slots.filter(slot => slot.quick()).length));

    // Nothing matches: say why, with the one way back.
    const none = !matches.some(Boolean);
    if (none) {
      setText(emptyTitle, query !== "" ? t("homeNoToolsMatch").replace("{text}", search.input.value.trim())
        : filter === "on" ? t("homeNoToolsOn") : t("homeNoToolsMarked"));
      setText(emptyText, query !== "" ? "" : filter === "on" ? t("homeNoToolsOnHint") : t("homeNoToolsMarkedHint"));
      setHidden(emptyText, query !== "");
    }
    setHidden(empty, !none);
    options.refreshIcons();
  }

  setFilter("all");
  return {
    /** The statuses and the bolts changed: the counts and the filter follow at once, the order a moment later. */
    refresh: () => apply(false),
    showActive(): void {
      clearSearch();
      setFilter("on");
      filterGroup.querySelector<HTMLButtonElement>('[data-home-filter="on"]')?.focus();
    },
    retranslate(): void {
      search.setWords(t("homeSearchTools"), t("homeClearSearch"));
      filterGroup.setAttribute("aria-label", t("homeTools"));
      for (const button of filterGroup.querySelectorAll<HTMLElement>("[data-home-filter]")) {
        const words = t(button.querySelector<HTMLElement>("[data-text]")!.dataset.text as Message);
        button.dataset.tip = words;
        button.setAttribute("aria-label", words);
      }
      for (const node of view.querySelectorAll<HTMLElement>(".home-tools-pane [data-text]")) setText(node, t(node.dataset.text as Message));
      apply(false);
    },
    /** Leaving Inicio drops the search and the filter, as every view drops unsaved input. */
    reset(): void {
      clearSearch();
      setFilter("all");
    },
  };
}
