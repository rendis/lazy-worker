import { setHidden, swap } from "../ui/motion";
import { h } from "../ui/dom";
import { type TabSpec, tabset } from "../ui/tabs";
import type { DevicesContext } from "./device-context";
import { openKey } from "./device-context";

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type NavApi = {
  persist: () => void;
  deviceTabs: (key: string, label: string, specs: readonly TabSpec[], summaries: boolean, onSelect: (id: string) => void) => { root: HTMLDivElement; selected: () => string; select: (id: string, focus?: boolean) => void; summary: (id: string, text: string, dot?: boolean | "pending", tip?: string) => void; };
  showsTab: (key: string, id: string, first: string) => boolean;
  setOpen: (key: string, open: boolean) => void;
  isOpen: (key: string) => boolean;
  deviceSelect: (key: string, head: HTMLElement, label: HTMLElement, pane: HTMLElement) => HTMLButtonElement;
  ensureSelected: () => void;
  closeDetail: () => void;
  select: (key: string) => void;
};

export function mountDeviceNav(ctx: DevicesContext): NavApi {
  const { deviceList, storedState, disclosures, reaching, t } = ctx;

  const view = deviceList.closest<HTMLElement>("[data-module-view]")!;
  const header = view.querySelector<HTMLElement>(".devices-header")!;
  /** The selected device is cleared on exit. Narrow views start on the list. */
  let split = false;
  let opened: string | undefined;
  /** The last tab of each device, by key. */
  let tabChoices = storedState.tabs;
  let sequence = 0;

  function isOpen(key: string): boolean {
    return opened === key;
  }

  // Measure available content after sidebar and page gutters, including a change of sidebar width.
  function layout(): void {
    if (view.hidden) return;
    const wide = deviceList.clientWidth >= 860;
    if (wide === split) return;
    split = wide;
    deviceList.toggleAttribute("data-split", wide);
    if (opened) showDetail(true, false);
    else ensureSelected();
  }
  new ResizeObserver(layout).observe(deviceList);

  // Stop watching the selection when the view closes.
  new MutationObserver(() => {
    if (!view.hidden) {
      layout();
      ensureSelected();
      if (opened && !split) ctx.detailHost.querySelector<HTMLElement>(".device-pane[data-open] h1")?.focus({ preventScroll: true });
      return;
    }
    if (opened) setOpen(opened, false);
    ctx.pairAfterAccess = false;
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

  /** One device can be open. Only its tab persists after leaving the view. */
  function setOpen(key: string, open: boolean): void {
    if (open === isOpen(key)) return;
    if (opened) disclosures.get(opened)?.(false);
    opened = open ? key : undefined;
    if (opened) disclosures.get(opened)?.(true);
    showDetail(open);
  }

  /** Show just the selected pane. Return to the same row by keyboard after the fade. */
  let returnTo: HTMLButtonElement | undefined;
  function showDetail(open: boolean, focus = true): void {
    const { listHost, detailHost } = ctx;
    const index = [header, listHost];
    for (const node of index) node.inert = open && !split;
    detailHost.inert = !open;
    const show = open ? (split ? [...index, detailHost] : [detailHost]) : index;
    const hide = open ? (split ? [] : index) : [detailHost];
    swap(show, hide, () => {
      if (!focus || view.hidden || split || open !== !!opened) return;
      // Pairing can select a device while its confirmation still holds the focus.
      if (ctx.addOverlay.isOpen() || ctx.pairOverlay.isOpen()) return;
      const target = open ? detailHost.querySelector<HTMLElement>(".device-pane[data-open] h1")
        : returnTo?.isConnected && !returnTo.disabled ? returnTo : ctx.addButton;
      target?.focus();
    });
  }

  function closeDetail(): void {
    if (!opened) return;
    if (split) { returnTo?.focus(); return; }
    ctx.confirming = undefined;
    ctx.pairAfterAccess = false;
    setOpen(opened, false);
    ctx.render();
  }

  /** Read just the selected device. The other devices stop reading. */
  function select(key: string): void {
    const was = isOpen(key);
    if (!was) setOpen(key, true);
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
    return [...(ctx.overview?.devices ?? [])
      .filter(device => !leaving.has(device.id) && device.refusal == null)
      .map(device => `r:${device.id}`), "this"];
  }

  /** A forgotten or newly unavailable device must not leave an empty detail pane behind. */
  function ensureSelected(): void {
    if (!ctx.overview || view.hidden) return;
    const choices = selectable();
    if (opened && !choices.includes(opened)) setOpen(opened, false);
    if (!opened && split) select(choices[0]);
  }

  /** The tab that shows in a device now: the last one chosen, or the first when that one is not a tab of the device. */
  function tabOf(key: string, ids: readonly string[]): string {
    const chosen = tabChoices[key];
    return chosen !== undefined && ids.includes(chosen) ? chosen : ids[0];
  }

  /** True when the device is open and shows this tab. A device that has no stored choice shows its first tab. */
  function showsTab(key: string, id: string, first: string): boolean {
    return isOpen(key) && (tabChoices[key] ?? first) === id;
  }

  /**
   * The row of a device, which opens its detail pane. A button over the whole card keeps the card's own buttons clickable.
   */
  function deviceSelect(key: string, head: HTMLElement, label: HTMLElement, pane: HTMLElement): HTMLButtonElement {
    const id = `device-panel-${++sequence}`;
    label.id = `${id}-label`;
    pane.id = id;
    const title = pane.querySelector("h1")!;
    title.id = `${id}-title`;
    pane.setAttribute("aria-labelledby", title.id);
    const toggle = h("button", {
      type: "button", class: "device-toggle", "aria-labelledby": label.id, "aria-controls": id, "aria-pressed": "false",
    });
    const apply = (open: boolean): void => {
      if (open) returnTo = toggle;
      setHidden(pane, !open);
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
  return { persist, deviceTabs, showsTab, setOpen, isOpen, deviceSelect, ensureSelected, closeDetail, select };
}
