import "./tabs.css";
import { h, setAttribute } from "./dom";
import type { Message } from "./messages";
import { durations, fadeText, inTiming, outTiming, reducedMotion } from "./motion";

export type Tabs = {
  selected(): string;
  select(id: string, focus?: boolean): void;
  /** The small badge after the name of a tab. An empty text hides it. A dot shows before the text: `true` for a state that is on, `"pending"` for one that waits for the person. */
  summary(id: string, text: string, dot?: boolean | "pending"): void;
};

export type TabSpec = { id: string; title: Message; panel: HTMLElement };

/**
 * Builds a tab bar and its panels: one `.segments.tab-segments` tablist, a tab for each panel with its title and its
 * summary badge, and the `.tab-panels` box that holds the panels. A panel that is `hidden` when this runs, such as a
 * local-only one in a window that controls another device, gets no tab. `id` names the tabs `<id>-tab-<tab>` and the
 * panels `<id>-panel-<tab>`. The titles come from `translate` now, and their `data-text` lets a page that translates
 * its markup set them again. `label` names the bar for assistive technology.
 */
export function tabset(options: {
  id: string;
  label: string;
  translate: (key: Message) => string;
  tabs: readonly TabSpec[];
  /** Whether the tabs show their summary badge. */
  summaries?: boolean;
  initial?: string;
  onSelect?: (id: string) => void;
}): Tabs & { bar: HTMLElement; panels: HTMLElement } {
  const { id: base, translate } = options;
  const shown = options.tabs.filter(spec => !spec.panel.hidden);
  const bar = h("div", {
    class: "segments tab-segments", role: "tablist", "aria-label": options.label,
    "data-summaries": options.summaries ?? false,
  });
  const panels = h("div", { class: "tab-panels" });
  for (const spec of shown) {
    const tab = `${base}-tab-${spec.id}`;
    spec.panel.classList.add("tab-panel");
    spec.panel.setAttribute("role", "tabpanel");
    spec.panel.id = `${base}-panel-${spec.id}`;
    spec.panel.setAttribute("aria-labelledby", tab);
    panels.append(spec.panel);
    bar.append(h("button", {
      type: "button", role: "tab", id: tab, "aria-controls": spec.panel.id, "data-tab": spec.id,
      "aria-selected": "false", tabindex: "-1",
    }, h("span", { class: "tab-title", "data-text": spec.title }, translate(spec.title)), h("span", { class: "tab-summary" })));
  }
  bar.append(h("span", { class: "segment-indicator", "aria-hidden": "true" }));
  const tabs = mountTabs(bar, shown.map(spec => spec.panel), options);
  return { ...tabs, bar, panels };
}

/**
 * Gives a tab bar its behavior. Every panel has the same height, so a change of tab only fades the panels over each
 * other. The panels keep their elements, so a row in a hidden panel keeps updating.
 */
function mountTabs(
  bar: HTMLElement, panels: readonly HTMLElement[], options: { initial?: string; onSelect?: (id: string) => void } = {},
): Tabs {
  const entries = [...bar.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    .map(button => ({
      id: button.dataset.tab!,
      button,
      panel: panels.find(panel => panel.id === button.getAttribute("aria-controls"))!,
      summary: button.querySelector<HTMLElement>(".tab-summary"),
    }));
  const ids = entries.map(entry => entry.id);
  let current = options.initial !== undefined && ids.includes(options.initial) ? options.initial : ids[0];
  let token = 0;

  const paint = (id: string): void => {
    entries.forEach(({ id: entryId, button }) => {
      const selected = entryId === id;
      setAttribute(button, "aria-selected", String(selected));
      setAttribute(button, "tabindex", selected ? "0" : "-1");
    });
    bar.dataset.selection = id;
  };

  /** Shows `to` and hides `from`. The panels have one height, so they only fade over each other. */
  const swap = (from: HTMLElement, to: HTMLElement): void => {
    const mine = ++token;
    const container = to.parentElement!;
    const animate = !reducedMotion.matches && typeof to.animate === "function" && container.isConnected
      && container.offsetHeight > 0 && !container.closest("[hidden]");
    for (const { panel } of entries) {
      for (const animation of panel.getAnimations()) animation.cancel();
      panel.classList.remove("tab-leaving");
      if (panel !== from && panel !== to) panel.hidden = true;
    }
    if (!animate) {
      from.hidden = true;
      to.hidden = false;
      return;
    }
    from.classList.add("tab-leaving");
    to.hidden = false;
    const out = from.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" });
    to.animate([{ opacity: 0 }, { opacity: 1 }], { ...inTiming, delay: durations.fadeOut / 2, fill: "backwards" });
    const end = (): void => {
      if (mine !== token) return;
      from.hidden = true;
      from.classList.remove("tab-leaving");
      out.cancel();
    };
    // A timer also ends it, because a hidden window can pause animations.
    void out.finished.then(end, end);
    window.setTimeout(end, durations.fadeOut + durations.fadeIn);
  };

  const select = (id: string, focus = false): void => {
    const entry = entries.find(item => item.id === id);
    if (!entry) return;
    if (id !== current) {
      const from = entries.find(item => item.id === current)!.panel;
      current = id;
      paint(id);
      swap(from, entry.panel);
      options.onSelect?.(id);
    }
    if (focus) entry.button.focus();
  };

  paint(current);
  for (const { id, panel } of entries) panel.hidden = id !== current;
  for (const { id, button } of entries) button.addEventListener("click", () => select(id));
  bar.addEventListener("keydown", event => {
    const index = ids.indexOf(current);
    const target = event.key === "ArrowRight" ? (index + 1) % ids.length
      : event.key === "ArrowLeft" ? (index - 1 + ids.length) % ids.length
      : event.key === "Home" ? 0 : event.key === "End" ? ids.length - 1 : -1;
    if (target < 0) return;
    event.preventDefault();
    select(ids[target], true);
  });

  return {
    selected: () => current,
    select,
    summary(id: string, text: string, dot: boolean | "pending" = false): void {
      const summary = entries.find(item => item.id === id)?.summary;
      if (!summary) return;
      summary.toggleAttribute("data-dot", dot !== false);
      summary.toggleAttribute("data-pending", dot === "pending");
      fadeText(summary, text);
    },
  };
}
