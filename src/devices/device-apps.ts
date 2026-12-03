import { desktop, type RemoteDevice, type RemoteApp } from "../bridge/desktop";
import { h, icon, setAttribute, collapse, setText, fill, setCollapse } from "../ui/dom";
import { fadeText, setHidden } from "../ui/motion";
import { iconButton as iconButtonOf } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { isLinkError } from "../bridge/remote";
import type { AppWindow } from "../ui/windows";
import type { DevicesContext } from "./device-context";
import { type AppItem, type Row } from "./device-context";

/** How long a change of tab takes: the panels crossfade while the height moves. */
/** How many applications a device can have pinned, and so how many rows its section shows. */
const pinLimit = 3;
/** The applications that the tab of a device lists before the rest go behind the count: the pinned ones, then the latest used. */
const appRows = 5;
/** How many applications each device remembers a time of use for. */
const recentLimit = 24;
/** How often the applications of an open device are read, in milliseconds. */
const appPoll = 5000;
/** How long an application gets to show as open after the device accepted the request. */
const openSettle = 1000;
type AppsState = {
  /** What the device itself said about the Applications permission, once it has answered. */
  permitted?: boolean;
  apps?: RemoteApp[];
  /** The code that ended the last read. */
  error?: string;
  /** The applications that were asked to open and have not settled yet. */
  opening: Set<string>;
};

type WindowRow = { root: HTMLElement; search: string; update(app: RemoteApp, pinned: boolean, full: boolean, busy: boolean): void };
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type AppsApi = {
  watchApps: (now?: boolean) => void;
  appOpenButton: () => { root: HTMLElement; button: HTMLButtonElement; set(label: string, tip: string, busy: boolean): void; };
  appsDialog: AppWindow;
  readApps: (id: string) => Promise<void>;
  appRow: (device: { id: string; }) => (app: AppItem) => Row<AppItem>;
  moreApps: (onClick: (button: HTMLElement) => void) => { root: HTMLDivElement; update(count: number): void; };
  openApps: (device: RemoteDevice, trigger: HTMLElement) => void;
  appsOf: (id: string) => AppsState;
  shownApps: (device: RemoteDevice, listed: readonly RemoteApp[]) => AppItem[];
  renderAppsWindow: () => void;
};

export function mountDeviceApps(ctx: DevicesContext): AppsApi {
  const { deviceList, isOpen, host, t, setTip, persist, oneLine, bind } = ctx;


  const appsWindow = document.getElementById("device-apps-window")!;
  const appsList = document.getElementById("device-apps-list")!;
  const appsCount = document.getElementById("device-apps-count")!;
  const appsClose = document.getElementById("device-apps-close") as HTMLButtonElement;
  const appsSearch = document.getElementById("device-apps-search") as HTMLInputElement;
  const appsStates = new Map<string, AppsState>();
  const readingApps = new Set<string>();
  let appTicker: number | undefined;
  let appsDevice: string | undefined;
  let appsSignature = "";
  let appsRows = new Map<string, WindowRow>();
  const appsNote = h("li", { class: "setting-note", hidden: true });

  function appsOf(id: string): AppsState {
    let state = appsStates.get(id);
    if (!state) {
      state = { opening: new Set() };
      appsStates.set(id, state);
    }
    return state;
  }

  /** Reads the applications of one device. A device that has a read in progress is skipped. */
  async function readApps(id: string): Promise<void> {
    if (readingApps.has(id)) return;
    readingApps.add(id);
    const state = appsOf(id);
    try {
      // The device's own answer says whether it allowed applications, so a refused request is not sent again and again.
      if (state.permitted !== true) state.permitted = (await desktop.remoteSession(id)).permissions.applications === true;
      if (state.permitted) {
        state.apps = await desktop.remoteApplications(id);
        state.error = undefined;
      } else {
        state.apps = undefined;
        state.error = undefined;
      }
    } catch (error) {
      if (error === "notPermitted") {
        state.permitted = false;
        state.apps = undefined;
        state.error = undefined;
      } else {
        state.error = typeof error === "string" ? error : "remoteFailed";
      }
    } finally {
      readingApps.delete(id);
    }
    ctx.render();
  }

  /** The devices whose applications the user can see now: the device is open, or the window of the list is. */
  function watchedAppDevices(): RemoteDevice[] {
    if (!ctx.overview) return [];
    const viewing = !deviceList.closest("[hidden]");
    return ctx.overview.devices.filter(device => device.online !== false && (device.id === appsDevice
      || (viewing && isOpen(`r:${device.id}`))));
  }

  /** Starts or stops the reading of applications. It reads at once when it starts, and when `now` says so. */
  function watchApps(now = false): void {
    const wanted = watchedAppDevices();
    if (wanted.length === 0) {
      if (appTicker !== undefined) window.clearInterval(appTicker);
      appTicker = undefined;
      return;
    }
    const starting = appTicker === undefined;
    appTicker ??= window.setInterval(() => {
      const current = watchedAppDevices();
      if (current.length === 0) watchApps();
      else for (const device of current) void readApps(device.id);
    }, appPoll);
    if (starting || now) for (const device of wanted) void readApps(device.id);
  }

  /** The icons that were found, by device, application, and version. They are addresses in the asset protocol. */
  const iconSources = new Map<string, string>();
  const iconJobs: (() => Promise<void>)[] = [];
  const iconLoaders = new WeakMap<Element, () => void>();
  let iconsLoading = 0;
  // An icon is asked for only when its row shows, so a list of hundreds loads a screenful.
  const iconWatcher = new IntersectionObserver(entries => {
    for (const entry of entries) {
      const load = iconLoaders.get(entry.target);
      if (!load || !entry.isIntersecting || entry.intersectionRect.height === 0) continue;
      iconLoaders.delete(entry.target);
      iconWatcher.unobserve(entry.target);
      load();
    }
  }, { rootMargin: "60px 0px" });

  function pumpIcons(): void {
    while (iconsLoading < 2 && iconJobs.length > 0) {
      iconsLoading++;
      void iconJobs.shift()!().finally(() => {
        iconsLoading--;
        pumpIcons();
      });
    }
  }

  /** The icon of an application. The generic icon stays while the real one loads, and when it cannot. */
  function appIcon(deviceId: string, app: RemoteApp): HTMLElement {
    const root = h("span", { class: "app-icon", "data-loading": true }, icon("app-window"));
    const key = `${deviceId}/${app.bundleId}/${app.version}`;
    const show = (src: string): void => {
      const image = h("img", { src, alt: "", width: "26", height: "26", draggable: "false" });
      image.addEventListener("error", () => {
        iconSources.delete(key);
        root.replaceChildren(icon("app-window"));
        host.refreshIcons();
      });
      root.replaceChildren(image);
    };
    iconLoaders.set(root, () => {
      const known = iconSources.get(key);
      if (known) {
        root.removeAttribute("data-loading");
        show(known);
        return;
      }
      iconJobs.push(async () => {
        try {
          const src = await desktop.remoteAppIcon(deviceId, app.bundleId, app.version);
          if (src) {
            iconSources.set(key, src);
            show(src);
          }
        } catch {
          // The generic icon stays.
        } finally {
          root.removeAttribute("data-loading");
        }
      });
      pumpIcons();
    });
    iconWatcher.observe(root);
    return root;
  }

  /** The round button that opens an application. It turns into a spinner while the device opens it. */
  function appOpenButton() {
    const { button, root } = iconButtonOf({ icon: h("span", { class: "play-icons" }, icon("play"), icon("refresh-cw")), label: t("open"), class: "outlined play-button" });
    return {
      root,
      button,
      set(label: string, tip: string, busy: boolean): void {
        setAttribute(button, "aria-label", label);
        setTip(root, tip);
        setAttribute(button, "aria-busy", String(busy));
      },
    };
  }

  function paintApp(state: HTMLElement, open: ReturnType<typeof appOpenButton>, app: RemoteApp, busy: boolean): void {
    state.toggleAttribute("data-on", app.open);
    fadeText(state, t(app.open ? "stateOpen" : "stateClosed"));
    open.set(`${t("open")} ${app.name}`, busy ? t("appsOpening") : t("open"), busy);
  }

  /** Notes the time an application was opened from here, so the tab lists the ones used last. Only the newest few are kept. */
  function rememberApp(deviceId: string, bundleId: string): void {
    const kept = Object.entries({ ...ctx.recentApps[deviceId], [bundleId]: Date.now() })
      .sort(([, a], [, b]) => b - a).slice(0, recentLimit);
    ctx.recentApps = { ...ctx.recentApps, [deviceId]: Object.fromEntries(kept) };
    persist();
  }

  /** Asks the device to open an application, shows progress on its button, and reads the list again a moment later. */
  async function openApp(deviceId: string, app: RemoteApp): Promise<void> {
    const state = appsOf(deviceId);
    if (state.opening.has(app.bundleId)) return;
    state.opening.add(app.bundleId);
    ctx.render();
    try {
      await desktop.remoteOpenApplication(deviceId, app.bundleId);
      rememberApp(deviceId, app.bundleId);
      await new Promise(resolve => window.setTimeout(resolve, openSettle));
    } catch (error) {
      if (error === "notPermitted") {
        state.permitted = false;
        state.apps = undefined;
      } else {
        host.fail(error);
      }
    } finally {
      state.opening.delete(app.bundleId);
    }
    ctx.render();
    void readApps(deviceId);
  }

  function appRow(device: { id: string }): (app: AppItem) => Row<AppItem> {
    return app => {
      const state = h("span", { class: "device-state" });
      const open = appOpenButton();
      const root = h("div", { class: "device-row" },
        appIcon(device.id, app), h("div", { class: "device-row-text" }, oneLine(h("strong", {}, app.name))), state, open.root);
      let latest = app;
      open.button.addEventListener("click", () => void openApp(device.id, latest));
      return {
        root,
        update(current) {
          latest = current;
          paintApp(state, open, current, appsOf(device.id).opening.has(current.bundleId));
        },
      };
    };
  }

  /** The rows of the Applications tab: the pinned applications, then the ones used or opened last, up to the row limit. */
  function shownApps(device: RemoteDevice, listed: readonly RemoteApp[]): AppItem[] {
    const used = ctx.recentApps[device.id] ?? {};
    const byId = new Map(listed.map(app => [app.bundleId, app]));
    const pinned = device.apps.pinned.flatMap(id => byId.has(id) ? [byId.get(id)!] : []);
    const taken = new Set(pinned.map(app => app.bundleId));
    // Opened from here comes first, newest first. The apps that the device says are open follow in its own order.
    // The id comes from the other device, so only an own key counts.
    const recent = listed.filter(app => !taken.has(app.bundleId) && Object.prototype.hasOwnProperty.call(used, app.bundleId))
      .sort((a, b) => used[b.bundleId] - used[a.bundleId]);
    for (const app of recent) taken.add(app.bundleId);
    const open = listed.filter(app => !taken.has(app.bundleId) && app.open);
    return [...pinned, ...recent, ...open].slice(0, appRows).map(app => ({ ...app, id: app.bundleId }));
  }

  function moreApps(onClick: (button: HTMLElement) => void) {
    const label = h("span", {});
    const button = h("button", { type: "button", class: "device-more", "aria-haspopup": "dialog" }, label, icon("chevron-right"));
    button.addEventListener("click", () => onClick(button));
    const root = collapse(button).root;
    return {
      root,
      update(count: number): void {
        setText(label, fill(t("moreApps"), { count }));
        setCollapse(root, count > 0);
      },
    };
  }

  /** Saves the pins at once in the view, and on disk after. A failed save shows its notice and reads the device list again. */
  function togglePin(id: string, bundleId: string): void {
    const device = ctx.overview?.devices.find(item => item.id === id);
    if (!device) return;
    const current = device.apps.pinned;
    const next = current.includes(bundleId) ? current.filter(item => item !== bundleId) : [...current, bundleId];
    if (next.length > pinLimit) return;
    device.apps.pinned = next;
    ctx.render();
    void desktop.setPinnedApps(id, next).catch(error => {
      host.fail(error);
      void ctx.refresh();
    });
  }

  function windowRow(device: { id: string }, app: RemoteApp): WindowRow {
    const state = h("span", { class: "device-state" });
    const open = appOpenButton();
    const pinControl = iconButtonOf({ icon: "pin", label: "", class: "outlined pin-button" });
    const pin = pinControl.button;
    const pinTip = pinControl.root;
    const root = h("li", { class: "apps-row" },
      appIcon(device.id, app), h("div", { class: "device-row-text" }, oneLine(h("strong", {}, app.name))), state, pinTip, open.root);
    let latest = app;
    open.button.addEventListener("click", () => void openApp(device.id, latest));
    pin.addEventListener("click", () => togglePin(device.id, app.bundleId));
    return {
      root,
      search: app.name.toLocaleLowerCase(),
      update(current, pinned, full, busy) {
        latest = current;
        paintApp(state, open, current, busy);
        const blocked = full && !pinned;
        const label = fill(t(pinned ? "unpinApp" : "pinApp"), { app: current.name });
        setAttribute(pin, "aria-pressed", String(pinned));
        setAttribute(pin, "aria-label", label);
        setTip(pinTip, blocked ? t("pinFull") : label);
        if (pin.disabled !== blocked) pin.disabled = blocked;
      },
    };
  }

  /** Shows the rows that match what is typed, and says why there are none when there are none. */
  function filterApps(name: string): void {
    const query = appsSearch.value.trim().toLocaleLowerCase();
    const state = appsDevice ? appsOf(appsDevice) : undefined;
    let shown = 0;
    for (const row of appsRows.values()) {
      const match = query === "" || row.search.includes(query);
      setHidden(row.root, !match);
      if (match) shown++;
    }
    setText(appsCount, fill(t("appsCount"), { count: shown }));
    let message = "";
    if (state?.permitted === false) message = fill(t("appsNotAllowed"), { name });
    else if (appsRows.size === 0) message = state?.error ? t(isLinkError(state.error) ? "remoteLost" : "appsUnavailable") : t("appsLoading");
    else if (shown === 0) message = t("appsEmpty");
    if (message) fadeText(appsNote, message);
    setHidden(appsNote, message === "");
  }

  /** The window of every application of a device. Its rows are kept and updated in place, and rebuilt only when the list or the language changes. */
  function renderAppsWindow(): void {
    if (!appsDialog.isOpen() || !appsDevice || !ctx.overview) return;
    const device = ctx.overview.devices.find(item => item.id === appsDevice);
    if (!device) {
      appsDialog.close(false);
      return;
    }
    const state = appsOf(device.id);
    const apps = state.apps ?? [];
    const signature = JSON.stringify([host.language(), device.id, apps.map(app => [app.bundleId, app.name, app.version])]);
    if (signature !== appsSignature) {
      appsSignature = signature;
      appsRows = new Map(apps.map(app => [app.bundleId, windowRow(device, app)]));
      appsList.replaceChildren(...[...appsRows.values()].map(row => row.root), appsNote);
      host.refreshIcons();
    }
    const pinned = new Set(device.apps.pinned);
    for (const app of apps) {
      appsRows.get(app.bundleId)?.update(app, pinned.has(app.bundleId), pinned.size >= pinLimit, state.opening.has(app.bundleId));
    }
    filterApps(device.name);
  }

  const appsDialog = mountWindow(appsWindow, appsClose, { onClose: () => {
    appsDevice = undefined;
    watchApps();
  } });
  function openApps(device: RemoteDevice, trigger: HTMLElement): void {
    appsDevice = device.id;
    appsSearch.value = "";
    appsSignature = "";
    appsDialog.open(trigger);
    renderAppsWindow();
    watchApps(true);
    appsSearch.focus();
  }
  appsSearch.addEventListener("input", () => {
    const device = ctx.overview?.devices.find(item => item.id === appsDevice);
    if (device) filterApps(device.name);
  });
  bind(appsSearch, "appsSearch", "placeholder");
  bind(appsSearch, "appsSearch", "aria-label");
  return { watchApps, appOpenButton, appsDialog, readApps, appRow, moreApps, openApps, appsOf, shownApps, renderAppsWindow };
}
