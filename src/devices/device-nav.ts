import { h } from "../ui/dom";
import { type TabSpec, tabset } from "../ui/tabs";
import type { DevicesContext } from "./device-context";
import { openKey } from "./device-context";

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type NavApi = {
  persist: () => void;
  deviceTabs: (key: string, label: string, specs: readonly TabSpec[], summaries: boolean, onSelect: (id: string) => void) => { root: HTMLDivElement; selected: () => string; select: (id: string, focus?: boolean) => void; summary: (id: string, text: string, dot?: boolean | "pending") => void; };
  showsTab: (key: string, id: string, first: string) => boolean;
  setOpen: (key: string, open: boolean, animate?: boolean) => void;
  isOpen: (key: string, fallback?: boolean) => boolean;
  deviceSelect: (key: string, head: HTMLElement, label: HTMLElement, pane: HTMLElement) => HTMLButtonElement;
  ensureSelected: () => void;
  select: (key: string, animate?: boolean) => void;
};

export function mountDeviceNav(ctx: DevicesContext): NavApi {
  const { deviceList, storedState, disclosures, reaching, t } = ctx;

  const view = deviceList.closest<HTMLElement>("[data-module-view]")!;
  /** Which device is open. Every device starts closed, also this one, and all close when the person leaves the view. */
  let opened: Record<string, boolean> = { this: false };
  /** The last tab of each device, by key. */
  let tabChoices = storedState.tabs;
  let sequence = 0;

  function isOpen(key: string, fallback = false): boolean {
    return opened[key] ?? fallback;
  }

  // Leaving the view closes every device, so it opens again with all of them closed. The view is hidden then, so
  // nothing animates.
  new MutationObserver(() => {
    if (!view.hidden) {
      ensureSelected();
      return;
    }
    for (const key of new Set([...Object.keys(opened), ...disclosures.keys(), "this"])) {
      if (!isOpen(key)) continue;
      remember(key, false);
      disclosures.get(key)?.(false, false);
    }
    // A closed device stops its reading.
    ctx.watchTools(true);
    ctx.watchApps(true);
    ctx.watchActions(true);
    ctx.watchSessions(true);
    ctx.watchLog(true);
  }).observe(view, { attributes: true, attributeFilter: ["hidden"] });

  function persist(): void {
    try {
      localStorage.setItem(openKey, JSON.stringify({ tabs: tabChoices, recent: ctx.recentApps }));
    } catch {
      // Without storage the rows still open and close, and each device starts at its first tab.
    }
  }

  function remember(key: string, open: boolean): void {
    // The key moves to the end, so the order of the keys is the order in which they were last changed.
    const { [key]: _previous, ...rest } = opened;
    opened = { ...rest, [key]: open };
    persist();
  }

  /** Opens or closes one device. Opening it closes the other open one, and both move over a short time. */
  function setOpen(key: string, open: boolean, animate = true): void {
    remember(key, open);
    if (open) {
      for (const other of new Set([...Object.keys(opened), ...disclosures.keys(), "this"])) {
        if (other === key || !isOpen(other, other === "this")) continue;
        remember(other, false);
        disclosures.get(other)?.(false, animate);
      }
    }
    disclosures.get(key)?.(open, animate);
  }

  /** Selects a device: its pane shows beside the list, and it reads itself now. The other devices stop reading. */
  function select(key: string, animate = true): void {
    const was = isOpen(key);
    if (!was) setOpen(key, true, animate);
    ctx.watchTools(true);
    ctx.watchApps(true);
    ctx.watchActions(true);
    ctx.watchSessions(true);
    ctx.watchLog(true);
    const id = key.startsWith("r:") ? key.slice(2) : undefined;
    if (id !== undefined && !was && !reaching.has(id)) void ctx.checkReach(id);
  }

  /** The devices whose pane can show: this one, and each paired device that lets this one in. */
  function selectable(): string[] {
    const leaving = new Set((ctx.overview?.leaving ?? []).map(({ id }) => id));
    return ["this", ...(ctx.overview?.devices ?? [])
      .filter(device => !leaving.has(device.id) && device.refusal == null)
      .map(device => `r:${device.id}`)];
  }

  /** One device is always selected while the view shows: the first paired one, or this one when there is none. */
  function ensureSelected(): void {
    if (!ctx.overview || view.hidden) return;
    const keys = selectable();
    if (keys.some(key => isOpen(key))) return;
    select(keys.find(key => key !== "this") ?? "this", false);
  }

  /** The tab that shows in a device now: the last one chosen, or the first when that one is not a tab of the device. */
  function tabOf(key: string, ids: readonly string[]): string {
    const chosen = tabChoices[key];
    return chosen !== undefined && ids.includes(chosen) ? chosen : ids[0];
  }

  /** True when the device is open and shows this tab. A device that has no stored choice shows its first tab. */
  function showsTab(key: string, id: string, first: string): boolean {
    return isOpen(key, key === "this") && (tabChoices[key] ?? first) === id;
  }

  /**
   * The card of a device, which selects it. Its `pane` stands in the detail pane beside the list, which shows the selected
   * one only. A button over the whole card keeps the card's own buttons clickable.
   */
  function deviceSelect(key: string, head: HTMLElement, label: HTMLElement, pane: HTMLElement): HTMLButtonElement {
    const id = `device-panel-${++sequence}`;
    label.id = `${id}-label`;
    pane.id = id;
    pane.setAttribute("aria-labelledby", label.id);
    const toggle = h("button", {
      type: "button", class: "device-toggle", "aria-labelledby": label.id, "aria-controls": id, "aria-pressed": "false",
    });
    const apply = (open: boolean): void => {
      head.toggleAttribute("data-open", open);
      pane.toggleAttribute("data-open", open);
      pane.inert = !open;
      toggle.setAttribute("aria-pressed", String(open));
    };
    disclosures.set(key, apply);
    apply(isOpen(key));
    toggle.addEventListener("click", () => select(key));
    head.prepend(toggle);
    ctx.detailHost.append(pane);
    return toggle;
  }

  /** The tabs of a device. The choice is kept for the device. */
  function deviceTabs(key: string, label: string, specs: readonly TabSpec[], summaries: boolean, onSelect: (id: string) => void) {
    const tabs = tabset({
      id: `device-tabs-${++sequence}`, label, translate: t, tabs: specs, summaries,
      initial: tabOf(key, specs.map(spec => spec.id)),
      onSelect: id => {
        tabChoices = { ...tabChoices, [key]: id };
        persist();
        onSelect(id);
      },
    });
    // Each tab is as wide as its icon, words, and badge, so a long one such as Tools 1/3 is never cut.
    tabs.bar.setAttribute("data-fit", "");
    return {
      root: h("div", { class: "device-tabs", "data-device": key === "this" ? "this" : "other" }, tabs.bar, tabs.panels),
      selected: tabs.selected,
      select: tabs.select,
      summary: tabs.summary,
    };
  }
  return { persist, deviceTabs, showsTab, setOpen, isOpen, deviceSelect, ensureSelected, select };
}
