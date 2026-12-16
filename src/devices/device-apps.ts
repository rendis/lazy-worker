import { desktop, type AppMirror, type AppMirrorStatus, type RemoteDevice, type RemoteApp, type SmoothMirror } from "../bridge/desktop";
import { h, icon, setAttribute, collapse, setText, fill, setCollapse, note } from "../ui/dom";
import { fadeText, setHidden } from "../ui/motion";
import { actionButton, iconButton as iconButtonOf, infoTip, setOpening, setTone, settingRow as settingRowOf, switchControl } from "../ui/ui";
import { moreMenu } from "../ui/menus";
import { askPermission } from "../ui/permission";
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
  /** The applications that were asked to show in a window here and have not settled yet. */
  using: Set<string>;
  /** The code that ended the last try to use each application, until the next try. */
  failed: Map<string, string>;
  /** What the device said it lacks to share an application, read when a try fails for that. */
  mirror?: AppMirrorStatus;
  /** Whether the device prioritizes smoothness. */
  smooth?: SmoothMirror;
};

/** The parts of an application row that both lists share: its state and its actions, and the note of its last failure. */
type Controls = { nodes: HTMLElement[]; failure: ReturnType<typeof note>; update(app: RemoteApp): void };

type WindowRow = { root: HTMLElement; search: string; update(app: RemoteApp, pinned: boolean, full: boolean): void };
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
  /** The line "Prioritize smoothness", for the tab of a device (with the other device's answer) and for this device. */
  smoothRow: () => { root: HTMLElement; update(options: { shown: boolean; name?: string; remote?: SmoothMirror }): void };
  /** What this device has of what it needs to share an application, once it has answered. */
  localMirror: () => AppMirrorStatus | undefined;
  /** Explains first, then asks macOS for the first permission this device lacks. */
  requestMirrorAccess: (trigger: HTMLElement) => Promise<void>;
};

export function mountDeviceApps(ctx: DevicesContext): AppsApi {
  const { deviceList, isOpen, host, t, setTip, persist, oneLine, bind, live } = ctx;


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
      state = { opening: new Set(), using: new Set(), failed: new Map() };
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
        // The other device's own answer, so the line says when it must be turned on there too. A failed read keeps the last one.
        if (canUse(id)) state.smooth = await desktop.remoteSmoothMirror(id).catch(() => state.smooth);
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

  // What this device shows in windows of its own, what it marks for Quick start, and its own answers. They are
  // local, so a window that controls another device simply keeps them empty.
  let mirrors: AppMirror[] = [];
  let quick: AppMirror[] = [];
  let smooth: SmoothMirror | undefined;
  let changingSmooth = false;
  let localStatus: AppMirrorStatus | undefined;

  /** Whether the device let this one use its applications in a window here, from the session that was read last. */
  function canUse(id: string): boolean {
    return live.get(id)?.permissions?.capabilities?.includes("useApplications") === true;
  }
  const isInUse = (id: string, bundleId: string): boolean => mirrors.some(mirror => mirror.id === id && mirror.bundleId === bundleId);
  const isQuick = (id: string, bundleId: string): boolean => quick.some(mirror => mirror.id === id && mirror.bundleId === bundleId);
  const deviceName = (id: string): string => ctx.overview?.devices.find(device => device.id === id)?.name ?? "";

  async function readMirrors(): Promise<void> {
    try {
      mirrors = await desktop.getAppMirrors();
    } catch {
      // Nothing is shown here: the rows keep their last state.
    }
    ctx.render();
  }

  async function readQuick(): Promise<void> {
    try {
      quick = await desktop.getAppMirrorQuickStart();
    } catch {
      // The bolts keep their last state.
    }
    ctx.render();
  }

  /** Reads what this device has for sharing and whether it prioritizes smoothness. A failed read keeps the last answer. */
  async function readLocalMirror(): Promise<void> {
    try {
      localStatus = await desktop.getAppMirrorStatus();
    } catch {
      // The row says nothing before the first answer.
    }
    try {
      smooth = await desktop.getSmoothMirror();
    } catch {
      // The switch stays off until it is known.
    }
    ctx.render();
  }
  void readMirrors();
  void readQuick();
  void readLocalMirror();
  void desktop.onAppMirrorsChanged(() => void readMirrors());
  // The person allows a permission in System Settings, then comes back: the row says what is still missing.
  window.addEventListener("focus", () => void readLocalMirror());

  /** Explains first, then asks macOS for the first permission this device lacks. */
  async function requestMirrorAccess(trigger: HTMLElement): Promise<void> {
    if (!localStatus || !localStatus.supported) return;
    const permission = !localStatus.screenRecording ? "screenRecording" : !localStatus.accessibility ? "accessibility" : undefined;
    if (!permission) return;
    const screen = permission === "screenRecording";
    const go = await askPermission({
      from: trigger, glyph: screen ? "monitor" : "accessibility", title: t(screen ? "permMirrorScreenTitle" : "permMirrorAccessTitle"),
      why: t(screen ? "permMirrorScreenWhy" : "permMirrorAccessWhy"), next: t("permMirrorNext"), action: t("permissionRequest"),
    });
    if (!go) return;
    try {
      localStatus = await desktop.requestAppMirrorAccess(permission);
    } catch (error) {
      host.fail(error);
    }
    ctx.render();
  }

  /** The line "Prioritize smoothness": its switch is this device's own, and a second line says when the other device needs it on too. */
  function smoothRow() {
    const info = infoTip();
    const label = h("span", { class: "setting-label" }, bind(h("span"), "smoothMirror"), " ", info);
    const other = note(true);
    const input = switchControl({ attributes: { disabled: true } });
    const row = settingRowOf({
      icon: "gauge", label, plain: true, class: "device-access smooth-row",
      note: h("span", { class: "smooth-lines" }, bind(h("span", { class: "setting-note" }), "smoothMirrorNote"), other.root),
      control: input.root,
    });
    const box = collapse(row);
    input.input.addEventListener("change", () => void changeSmooth(input.input));
    return {
      root: box.root,
      update(options: { shown: boolean; name?: string; remote?: SmoothMirror }): void {
        box.set(options.shown);
        setTip(info, t("smoothMirrorHelp"));
        setAttribute(info, "aria-label", t("smoothMirrorHelp"));
        setAttribute(input.input, "aria-label", t("smoothMirror"));
        // The switch shows the choice while it is being made, and the device's answer otherwise.
        if (!changingSmooth && input.input.checked !== (smooth?.on === true)) input.input.checked = smooth?.on === true;
        if (input.input.disabled !== (smooth === undefined || changingSmooth)) input.input.disabled = smooth === undefined || changingSmooth;
        // Both devices need it on: this one says so while only this one is.
        other.set(options.remote && smooth?.on === true && !options.remote.on ? fill(t("smoothMirrorOther"), { name: options.name ?? "" }) : "");
      },
    };
  }

  /** Turns it on or off here. The first time on, the person is told first what macOS will ask. */
  async function changeSmooth(input: HTMLInputElement): Promise<void> {
    const on = input.checked;
    if (changingSmooth) return;
    if (on && smooth?.ready !== true) {
      const go = await askPermission({
        from: input, glyph: "gauge", title: t("smoothMirror"), why: t("smoothMirrorWhy"), next: t("permAdminNext"), action: t("permissionRequest"),
      });
      if (!go) {
        ctx.render();
        return;
      }
    }
    changingSmooth = true;
    ctx.render();
    try {
      smooth = await desktop.setSmoothMirror(on);
    } catch (error) {
      // A cancelled prompt is the person's own choice, so it shows nothing.
      if (error !== "adminCanceled") host.fail(error);
    }
    changingSmooth = false;
    await readLocalMirror();
  }

  /** What a failed try says, in plain words and by name. A device that lacks a permission is asked which one. */
  function failureText(deviceId: string, app: RemoteApp, code: string): string {
    const name = deviceName(deviceId);
    if (isLinkError(code)) return t("remoteLost");
    if (code === "useApplicationsNotAllowed" || code === "notPermitted") return fill(t("appUseNotAllowed"), { name });
    if (code === "appMirrorNeedsShell") return fill(t("appMirrorNeedsShell"), { app: app.name, name });
    if (code === "appMirrorUnsupported") return fill(t("appMirrorUnsupportedNote"), { name });
    // The device shows four applications to one device at a time, and one application opens once.
    if (code === "busy" || code === "streamsFull") return fill(t("appMirrorBusy"), { name });
    if (code === "appMirrorNotAllowed") {
      const status = appsOf(deviceId).mirror;
      const key = status && !status.screenRecording && !status.accessibility ? "appMirrorMissingBoth"
        : status && !status.screenRecording ? "appMirrorMissingScreen" : status && !status.accessibility ? "appMirrorMissingAccess" : undefined;
      if (key) return fill(t(key), { name });
    }
    return fill(t("appMirrorFailed"), { app: app.name });
  }

  /** Shows an application of the device in a window here, or brings its window to the front. A failure stays in its row until the next try. */
  async function useApp(deviceId: string, app: RemoteApp): Promise<void> {
    const state = appsOf(deviceId);
    if (state.using.has(app.bundleId)) return;
    state.using.add(app.bundleId);
    state.failed.delete(app.bundleId);
    ctx.render();
    try {
      await desktop.useApplication(deviceId, app.bundleId);
      rememberApp(deviceId, app.bundleId);
      await readMirrors();
    } catch (error) {
      const code = typeof error === "string" ? error : "appMirrorFailed";
      // The device says which permission it lacks, so the note can name it.
      if (code === "appMirrorNotAllowed") state.mirror = await desktop.remoteAppMirrorStatus(deviceId).catch(() => undefined);
      state.failed.set(app.bundleId, code);
    }
    state.using.delete(app.bundleId);
    ctx.render();
    void readApps(deviceId);
  }

  function closeApp(deviceId: string, bundleId: string): void {
    void desktop.endAppMirror(deviceId, bundleId).then(readMirrors).catch(error => host.fail(error));
  }

  /** Marks or unmarks an application for Quick start. The bolt changes at once, and a failed save puts it back. */
  function toggleQuick(deviceId: string, bundleId: string): void {
    const on = !isQuick(deviceId, bundleId);
    quick = on ? [...quick, { id: deviceId, bundleId }] : quick.filter(mirror => !(mirror.id === deviceId && mirror.bundleId === bundleId));
    ctx.render();
    void desktop.setAppMirrorQuickStart(deviceId, bundleId, on).catch(error => {
      host.fail(error);
      void readQuick();
    });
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

  /**
   * The state and the actions of an application row, the same in the tab and in the window of the whole list. A device that
   * lets this one use its applications gets fixed columns (state, Quick start bolt, one main action, More), so every row lines
   * up whatever its words; any other gets the one button that opens the application there.
   */
  function appControls(device: { id: string }, app: RemoteApp, use: boolean): Controls {
    const state = h("span", { class: "device-state" });
    const failure = note(true);
    let latest = app;
    if (!use) {
      const open = appOpenButton();
      open.button.addEventListener("click", () => void openApp(device.id, latest));
      return {
        nodes: [state, open.root], failure,
        update(current) {
          latest = current;
          paintApp(state, open, current, appsOf(device.id).opening.has(current.bundleId));
        },
      };
    }
    const bolt = iconButtonOf({ icon: "zap", label: "", class: "outlined quick-button" });
    const word = h("span", {}, t("appUseHere"));
    const main = actionButton({ icon: "app-window", label: [word], class: "app-use" });
    const more = moreMenu({
      label: "", class: "outlined", fail: error => host.fail(error), refreshIcons: () => host.refreshIcons(),
      choices: () => [
        { glyph: "monitor-up", label: t("appOpenThere"), run: () => openApp(device.id, latest) },
        ...isInUse(device.id, latest.bundleId) ? [{ glyph: "x", label: t("appCloseHere"), run: () => closeApp(device.id, latest.bundleId) }] : [],
      ],
    });
    main.addEventListener("click", () => void useApp(device.id, latest));
    bolt.button.addEventListener("click", () => toggleQuick(device.id, latest.bundleId));
    return {
      nodes: [state, bolt.root, main, more.root], failure,
      update(current) {
        latest = current;
        const progress = appsOf(device.id);
        const using = progress.using.has(current.bundleId);
        const inUse = isInUse(device.id, current.bundleId);
        const opening = using || progress.opening.has(current.bundleId);
        state.toggleAttribute("data-on", !opening && (inUse || current.open));
        fadeText(state, t(opening ? "appsOpening" : inUse ? "appInUse" : current.open ? "stateOpen" : "stateClosed"));
        fadeText(word, t(inUse ? "appView" : "appUseHere"));
        setAttribute(main, "aria-label", `${t(inUse ? "appView" : "appUseHere")} ${current.name}`);
        setTone(main, inUse ? "primary" : "secondary");
        // The icon follows the action: a window to open, an eye to look at the one that is open.
        const wanted = inUse ? "eye" : "app-window";
        // A drawn icon is an svg whose class names its glyph; one that waits to be drawn still carries `data-lucide`.
        const shown = main.querySelector(":scope > .lucide, :scope > [data-lucide]");
        if (shown && shown.getAttribute("data-lucide") !== wanted && !shown.classList.contains(`lucide-${wanted}`)) {
          shown.replaceWith(icon(wanted));
          host.refreshIcons();
        }
        setOpening(main, using);
        const marked = isQuick(device.id, current.bundleId);
        const quickText = marked ? t("appQuickMarked") : fill(t("appQuickMark"), { app: current.name });
        bolt.setLabel(quickText);
        setAttribute(bolt.button, "aria-pressed", String(marked));
        more.setLabel(fill(t("appMore"), { app: current.name }));
        const failed = progress.failed.get(current.bundleId);
        failure.set(failed ? failureText(device.id, current, failed) : "");
      },
    };
  }

  function appRow(device: { id: string }): (app: AppItem) => Row<AppItem> {
    return app => {
      const controls = appControls(device, app, app.use);
      const root = h("div", { class: "device-row", "data-use": app.use || undefined },
        appIcon(device.id, app), h("div", { class: "device-row-text" }, oneLine(h("strong", {}, app.name)), controls.failure.root), ...controls.nodes);
      return { root, update: current => controls.update(current) };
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
    const use = canUse(device.id);
    return [...pinned, ...recent, ...open].slice(0, appRows).map(app => ({ ...app, id: app.bundleId, use }));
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

  function windowRow(device: { id: string }, app: RemoteApp, use: boolean): WindowRow {
    const controls = appControls(device, app, use);
    const pinControl = iconButtonOf({ icon: "pin", label: "", class: "outlined pin-button" });
    const pin = pinControl.button;
    const pinTip = pinControl.root;
    // The pin comes before the actions, so the actions keep the end of the row, as in the tab.
    const [state, ...actions] = controls.nodes;
    const root = h("li", { class: "apps-row", "data-use": use || undefined },
      appIcon(device.id, app), h("div", { class: "device-row-text" }, oneLine(h("strong", {}, app.name)), controls.failure.root), state, pinTip, ...actions);
    pin.addEventListener("click", () => togglePin(device.id, app.bundleId));
    return {
      root,
      search: app.name.toLocaleLowerCase(),
      update(current, pinned, full) {
        controls.update(current);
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
    const use = canUse(device.id);
    const signature = JSON.stringify([host.language(), device.id, use, apps.map(app => [app.bundleId, app.name, app.version])]);
    if (signature !== appsSignature) {
      appsSignature = signature;
      appsRows = new Map(apps.map(app => [app.bundleId, windowRow(device, app, use)]));
      appsList.replaceChildren(...[...appsRows.values()].map(row => row.root), appsNote);
      host.refreshIcons();
    }
    const pinned = new Set(device.apps.pinned);
    for (const app of apps) {
      appsRows.get(app.bundleId)?.update(app, pinned.has(app.bundleId), pinned.size >= pinLimit);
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
  return {
    watchApps, appOpenButton, appsDialog, readApps, appRow, moreApps, openApps, appsOf, shownApps, renderAppsWindow,
    smoothRow, localMirror: () => localStatus, requestMirrorAccess,
  };
}
