import { desktop, type AppMirror, type AppMirrorStatus, type MirrorAutoClose, type RemoteDevice, type RemoteApp, type SmoothMirror } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { h, icon, setAttribute, collapse, fill, note } from "../ui/dom";
import { fadeText, setHidden, spotlight } from "../ui/motion";
import { actionButton, countBadge, tip as tipOf, iconButton as iconButtonOf, infoTip, segments, setOpening, setTone, settingRow as settingRowOf, switchControl, textLink, withReason } from "../ui/ui";
import { moreMenu } from "../ui/menus";
import { askPermission } from "../ui/permission";
import { isLinkError } from "../bridge/remote";
import type { DevicesContext } from "./device-context";
import { type AppItem, type Row } from "./device-context";

/** How many applications a device can have pinned at the top of its list. The app keeps the same limit. */
const pinLimit = 24;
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
  /** The applications that were asked to quit there and have not settled yet. */
  quitting: Set<string>;
  /** The code that ended the last try to use each application, until the next try. */
  failed: Map<string, string>;
  /** What the device said it lacks to share an application, read when a try fails for that. */
  mirror?: AppMirrorStatus;
  /** Whether the device prioritizes smoothness. */
  smooth?: SmoothMirror;
  /** The other device has no such setting, so it is not asked again. */
  smoothUnsupported?: boolean;
};

/** The parts of an application row that both lists share: its state and its actions, and the note of its last failure. */
type Controls = { nodes: HTMLElement[]; failure: ReturnType<typeof note>; help?: HTMLElement; update(app: AppItem): void };

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type AppsApi = {
  watchApps: (now?: boolean) => void;
  appOpenButton: () => { root: HTMLElement; button: HTMLButtonElement; set(label: string, tip: string, busy: boolean): void; };
  readApps: (id: string) => Promise<void>;
  appRow: (device: { id: string; }) => (app: AppItem) => Row<AppItem>;
  appsOf: (id: string) => AppsState;
  /** Every application of the device that matches what was typed: the pinned ones first, then the ones used from here and the open ones. */
  shownApps: (device: RemoteDevice, listed: readonly RemoteApp[], query: string, shellOn: boolean) => AppItem[];
  /** The line "Prioritize smoothness", for the tab of a device (with the other device's answer) and for this device. */
  smoothRow: () => { root: HTMLElement; update(options: { shown: boolean; name?: string; remote?: SmoothMirror }): void };
  /** The line "Close unused app windows", for the Applications tab of a controlled device. */
  autoCloseRow: () => { root: HTMLElement; update(options: { shown: boolean }): void };
  /** What this device has of what it needs to share an application, once it has answered. */
  localMirror: () => AppMirrorStatus | undefined;
  /** Explains first, then asks macOS for the first permission this device lacks. */
  requestMirrorAccess: (trigger: HTMLElement) => Promise<void>;
};

export function mountDeviceApps(ctx: DevicesContext): AppsApi {
  const { deviceList, isOpen, host, t, setTip, persist, oneLine, bind, live } = ctx;


  const appsStates = new Map<string, AppsState>();
  const readingApps = new Set<string>();
  let appTicker: number | undefined;

  function appsOf(id: string): AppsState {
    let state = appsStates.get(id);
    if (!state) {
      state = { opening: new Set(), using: new Set(), quitting: new Set(), failed: new Map() };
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
        // Asked only where this device can do its part, and no more once the other says that it cannot.
        if (canUse(id) && desktop.system.can.linkPriority && !state.smoothUnsupported) {
          state.smooth = await desktop.remoteSmoothMirror(id).catch((error: unknown) => {
            state.smoothUnsupported = error === "unsupported";
            return state.smooth;
          });
        }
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

  /** The devices whose applications the user can see now: the open ones. */
  function watchedAppDevices(): RemoteDevice[] {
    if (!ctx.overview) return [];
    const viewing = !deviceList.closest("[hidden]");
    return ctx.overview.devices.filter(device => device.online !== false && viewing && isOpen(`r:${device.id}`));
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
  let autoClose: MirrorAutoClose = "never";
  let autoCloseLoaded = false;
  let changingAutoClose = false;
  let localStatus: AppMirrorStatus | undefined;

  /** Whether the device let this one use its applications in a window here, from the session that was read last. */
  function canUse(id: string): boolean {
    return desktop.system.can.deviceWindows && live.get(id)?.permissions?.capabilities?.includes("useApplications") === true;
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

  /** Reads what this device has for sharing and its local mirror settings. A failed read keeps the last answer. */
  async function readLocalMirror(): Promise<void> {
    if (desktop.remote) return;
    try {
      localStatus = await desktop.getAppMirrorStatus();
    } catch {
      // The row says nothing before the first answer.
    }
    try {
      if (desktop.system.can.linkPriority) smooth = await desktop.getSmoothMirror();
    } catch {
      // The switch stays off until it is known.
    }
    try {
      const saved = (await desktop.getPreferences()).mirrorAutoClose ?? "never";
      if (!changingAutoClose) autoClose = saved;
      autoCloseLoaded = true;
    } catch {
      // Keeps its last known value until read.
    }
    ctx.render();
  }
  if (!desktop.remote) {
    void readMirrors();
    void readQuick();
    void readLocalMirror();
    void desktop.onAppMirrorsChanged(() => void readMirrors());
    // The person allows a permission in System Settings, then comes back: the row says what is still missing.
    window.addEventListener("focus", () => void readLocalMirror());
  }

  /** Explains first, then asks macOS for the first permission this device lacks. */
  async function requestMirrorAccess(trigger: HTMLElement): Promise<void> {
    if (!localStatus || !localStatus.supported || localStatus.signOut) return;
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
        box.set(options.shown && desktop.system.can.linkPriority);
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

  const autoCloseChoices: readonly { id: MirrorAutoClose; label: Message }[] = [
    { id: "never", label: "mirrorAutoCloseNever" },
    { id: "after10m", label: "mirrorAutoClose10m" },
    { id: "after30m", label: "mirrorAutoClose30m" },
    { id: "after1h", label: "mirrorAutoClose1h" },
  ];

  /** The line "Close unused app windows": chooses when idle or minimized remote app windows close on this device. */
  function autoCloseRow() {
    const info = infoTip();
    const label = h("span", { class: "setting-label" }, bind(h("span"), "mirrorAutoClose"), " ", info);
    const group = segments({
      name: "mirror-auto-close", fit: true, class: "mirror-auto-close",
      choices: autoCloseChoices.map(({ id, label: key }) => ({ value: id, label: bind(h("span"), key) })),
    });
    const buttons = autoCloseChoices.map(({ id }, index) => {
      const button = group.querySelectorAll<HTMLButtonElement>("button")[index];
      button.addEventListener("click", () => { void changeAutoClose(id); });
      return { id, button };
    });
    const row = settingRowOf({
      icon: "clock", label, plain: true, class: "device-access mirror-auto-close-row",
      note: bind(h("span", { class: "setting-note" }), "mirrorAutoCloseNote"),
      control: group,
    });
    const box = collapse(row);
    return {
      root: box.root,
      update(options: { shown: boolean }): void {
        box.set(options.shown);
        setTip(info, t("mirrorAutoCloseHelp"));
        setAttribute(info, "aria-label", t("mirrorAutoCloseHelp"));
        setAttribute(group, "aria-label", t("mirrorAutoClose"));
        const off = !autoCloseLoaded || changingAutoClose;
        for (const { id, button } of buttons) {
          button.setAttribute("aria-pressed", String(autoClose === id));
          if (button.disabled !== off) button.disabled = off;
        }
      },
    };
  }

  async function changeAutoClose(mode: MirrorAutoClose): Promise<void> {
    if (changingAutoClose || mode === autoClose) return;
    const previous = autoClose;
    autoClose = mode;
    changingAutoClose = true;
    ctx.render();
    try {
      await desktop.saveMirrorAutoClose(mode);
    } catch (error) {
      autoClose = previous;
      host.fail(error);
    }
    changingAutoClose = false;
    ctx.render();
  }

  /** What a failed try says, in plain words and by name. A device that lacks a permission is asked which one. */
  function failureText(deviceId: string, app: RemoteApp, code: string): string {
    const name = deviceName(deviceId);
    if (isLinkError(code)) return t("remoteLost");
    if (code === "useApplicationsNotAllowed" || code === "notPermitted") return fill(t("appUseNotAllowed"), { name });
    if (code === "appMirrorNeedsShell") return fill(t("appMirrorNeedsShell"), { app: app.name, name });
    // The desktop app of an AI client opens there by its saved route, as Open of Open my apps there does.
    if (code === "appRouteOff" || code === "appRouteFailed") {
      const through = app.route?.through || t("appRouteSomeDevice");
      return fill(t(code), { app: app.name, name, through });
    }
    if (code === "appQuitSelf" || code === "appNotOpen" || code === "appQuitFailed") return t(code);
    if (code === "appMirrorUnsupported") return fill(t("appMirrorUnsupportedNote"), { name });
    // The device shows four applications to one device at a time, and one application opens once.
    if (code === "busy" || code === "streamsFull") return fill(t("appMirrorBusy"), { name });
    if (code === "appMirrorNotAllowed") return fill(t(appsOf(deviceId).mirror?.signOut ? "appMirrorSignOut" : "appMirrorMissing"), { name });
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

  function paintApp(state: HTMLElement, open: ReturnType<typeof appOpenButton>, app: RemoteApp, busy: boolean, quitting: boolean): void {
    state.toggleAttribute("data-on", app.open && !quitting);
    fadeText(state, t(quitting ? "appQuitting" : app.open ? "stateOpen" : "stateClosed"));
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
    state.failed.delete(app.bundleId);
    ctx.render();
    try {
      await desktop.remoteOpenApplication(deviceId, app.bundleId);
      rememberApp(deviceId, app.bundleId);
      await new Promise(resolve => window.setTimeout(resolve, openSettle));
    } catch (error) {
      if (error === "notPermitted") {
        state.permitted = false;
        state.apps = undefined;
      } else if (error === "appRouteOff" || error === "appRouteFailed") {
        // Its row says why, with the names of the devices.
        state.failed.set(app.bundleId, error);
      } else {
        host.fail(error);
      }
    } finally {
      state.opening.delete(app.bundleId);
    }
    ctx.render();
    void readApps(deviceId);
  }

  /** Asks the device to quit an open application, as its own Quit command does there, then reads the list again. */
  async function quitApp(deviceId: string, app: RemoteApp): Promise<void> {
    const state = appsOf(deviceId);
    if (state.quitting.has(app.bundleId)) return;
    state.quitting.add(app.bundleId);
    state.failed.delete(app.bundleId);
    ctx.render();
    try {
      await desktop.remoteQuitApplication(deviceId, app.bundleId);
      await new Promise(resolve => window.setTimeout(resolve, openSettle));
    } catch (error) {
      if (error === "notPermitted") {
        state.permitted = false;
        state.apps = undefined;
      } else {
        // Its row says why, as a failed open does.
        state.failed.set(app.bundleId, typeof error === "string" ? error : "appQuitFailed");
      }
    } finally {
      state.quitting.delete(app.bundleId);
    }
    ctx.render();
    void readApps(deviceId);
  }

  /**
   * The state and the actions of an application row, the same in the tab and in the window of the whole list. A device that
   * lets this one use its applications gets fixed columns (state, Quick start bolt, one main action, More), so every row lines
   * up whatever its words; any other gets the one button that opens the application there.
   */
  function appControls(device: { id: string }, app: AppItem, use: boolean): Controls {
    const state = h("span", { class: "device-state" });
    const failure = note(true);
    let latest = app;
    // The pin keeps an application at the top of the list. It comes before the actions, which keep the end of the row.
    const pin = iconButtonOf({ icon: "pin", label: "", class: "outlined pin-button" });
    pin.button.addEventListener("click", () => togglePin(device.id, latest.bundleId));
    const paintPin = (current: AppItem): void => {
      const blocked = current.full && !current.pinned;
      const label = fill(t(current.pinned ? "unpinApp" : "pinApp"), { app: current.name });
      setAttribute(pin.button, "aria-pressed", String(current.pinned));
      setAttribute(pin.button, "aria-label", label);
      setTip(pin.root, blocked ? t("pinFull") : label);
      if (pin.button.disabled !== blocked) pin.button.disabled = blocked;
    };
    if (!use) {
      const open = appOpenButton();
      open.button.addEventListener("click", () => void openApp(device.id, latest));
      return {
        nodes: [state, pin.root, open.root], failure,
        update(current) {
          latest = current;
          paintPin(current);
          paintApp(state, open, current, appsOf(device.id).opening.has(current.bundleId), appsOf(device.id).quitting.has(current.bundleId));
          const failed = appsOf(device.id).failed.get(current.bundleId);
          failure.set(failed ? failureText(device.id, current, failed) : "");
        },
      };
    }
    const bolt = iconButtonOf({ icon: "zap", label: "", class: "outlined quick-button" });
    const word = h("span", {}, t("appUseHere"));
    const main = actionButton({ icon: "app-window", label: [word], class: "app-use" });
    // A terminal is off while the shell of that device is off, and its tip says what turns it on.
    const explained = withReason(main, t("appUseHere"));
    // What to do at the other device, and the way to its screen, where the person can do it from here.
    const shellInfo = infoTip();
    const toScreen = textLink({ label: [h("span", {}, t("appNeedsShellGo"))], onClick: () => {
      ctx.detailHost.querySelector<HTMLElement>('.device-pane[data-open] [data-tab="tools"]')?.click();
      window.setTimeout(() => spotlight(...ctx.detailHost.querySelectorAll<HTMLElement>(".device-pane[data-open] [data-connect-screen]")), 340);
    } });
    const help = h("span", { class: "app-shell-help" }, shellInfo, toScreen);
    setHidden(help, true);
    const more = moreMenu({
      label: "", class: "outlined", fail: error => host.fail(error), refreshIcons: () => host.refreshIcons(),
      choices: () => [
        { glyph: "monitor-up", label: t("appOpenThere"), run: () => openApp(device.id, latest) },
        ...isInUse(device.id, latest.bundleId) ? [{ glyph: "x", label: t("appCloseHere"), run: () => closeApp(device.id, latest.bundleId) }] : [],
        // It asks in its row, as a safe question: the application itself asks there about unsaved work. Lazy Worker itself
        // carries this link, so it is never offered.
        ...latest.open && latest.bundleId !== "com.rendis.lazyworker" ? [{
          glyph: "power", label: t("appQuitThere"), rule: true,
          question: fill(t("appQuitThereQuestion"), { app: latest.name }),
          run: () => quitApp(device.id, latest),
        }] : [],
      ],
    });
    main.addEventListener("click", () => void useApp(device.id, latest));
    bolt.button.addEventListener("click", () => toggleQuick(device.id, latest.bundleId));
    return {
      nodes: [state, pin.root, bolt.root, explained.root, more.root], failure, help,
      update(current) {
        latest = current;
        paintPin(current);
        const progress = appsOf(device.id);
        const using = progress.using.has(current.bundleId);
        const inUse = isInUse(device.id, current.bundleId);
        const opening = using || progress.opening.has(current.bundleId);
        const quitting = progress.quitting.has(current.bundleId);
        state.toggleAttribute("data-on", !opening && !quitting && (inUse || current.open));
        fadeText(state, t(quitting ? "appQuitting" : opening ? "appsOpening" : inUse ? "appInUse" : current.open ? "stateOpen" : "stateClosed"));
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
        const blocked = current.needsShell && !inUse && !using;
        const name = deviceName(device.id);
        explained.disable(blocked ? fill(t("appNeedsShellTip"), { name }) : undefined, `${t(inUse ? "appView" : "appUseHere")} ${current.name}`);
        const marked = isQuick(device.id, current.bundleId);
        const quickText = fill(t(marked ? "appQuickMarked" : "appQuickMark"), { app: current.name });
        bolt.setLabel(quickText);
        setAttribute(bolt.button, "aria-pressed", String(marked));
        more.setLabel(fill(t("appMore"), { app: current.name }));
        const failed = progress.failed.get(current.bundleId);
        const steps = fill(t("appNeedsShellHow"), { name });
        setTip(shellInfo, steps);
        setAttribute(shellInfo, "aria-label", steps);
        setHidden(help, !blocked);
        failure.set(blocked ? fill(t("appNeedsShell"), { name }) : failed ? failureText(device.id, current, failed) : "");
      },
    };
  }

  /**
   * The line of the desktop app of an AI client: it opens there as Open of Open my apps there does, by its saved route,
   * and its tip says so. A copy that was already open is shown as it is, with whatever connection it was opened with,
   * and the line says that and how to open it with the route: Lazy Worker knows only the launches it made itself.
   */
  function routeLine(deviceId: string) {
    const words = h("span", {});
    const info = infoTip();
    const root = h("span", { class: "app-route" }, icon("globe"), words, info);
    setHidden(root, true);
    return {
      root,
      update(app: RemoteApp): void {
        const route = app.route;
        setHidden(root, !route);
        if (!route) return;
        const name = deviceName(deviceId);
        const through = route.through || t("appRouteSomeDevice");
        const straight = app.open && !route.routed;
        root.toggleAttribute("data-straight", straight);
        fadeText(words, fill(t(straight ? "appRouteStraight" : "appRouteNote"), { name, through }));
        const explained = fill(t(straight ? "appRouteStraightTip" : "appRouteTip"), { app: app.name, name, through });
        setTip(info, explained);
        setAttribute(info, "aria-label", explained);
      },
    };
  }

  function appRow(device: { id: string }): (app: AppItem) => Row<AppItem> {
    return app => {
      const controls = appControls(device, app, app.use);
      const route = routeLine(device.id);
      // What waits in the application there, as its icon in the Dock of that device says.
      const waiting = countBadge("", { class: "app-waiting" });
      const tipped = tipOf({ text: "", class: "app-waiting-tip" }, waiting);
      setHidden(tipped, true);
      const root = h("div", { class: "device-row app-row", "data-use": app.use || undefined, "data-bundle-id": app.bundleId },
        appIcon(device.id, app), h("div", { class: "device-row-text" }, oneLine(h("strong", {}, app.name)), controls.failure.root, controls.help), tipped, ...controls.nodes,
        // The route takes a line of its own under the row: the controls never leave its words one a line.
        route.root);
      return {
        root,
        update(current) {
          controls.update(current);
          route.update(current);
          const badge = current.badge ?? "";
          if (badge) {
            waiting.textContent = badge;
            const words = fill(t("appWaiting"), { app: current.name, count: badge });
            setTip(tipped, words);
            setAttribute(tipped, "aria-label", words);
          }
          setHidden(tipped, badge === "");
        },
      };
    };
  }

  /**
   * The rows of the Applications tab: every application whose name has what was typed. The pinned ones come first in the
   * order they were pinned, then the ones opened from here (newest first), then the open ones, then the rest by name.
   */
  function shownApps(device: RemoteDevice, listed: readonly RemoteApp[], query: string, shellOn: boolean): AppItem[] {
    const used = ctx.recentApps[device.id] ?? {};
    const byId = new Map(listed.map(app => [app.bundleId, app]));
    const pinnedIds = new Set(device.apps.pinned);
    const pinned = device.apps.pinned.flatMap(id => byId.has(id) ? [byId.get(id)!] : []);
    const taken = new Set(pinned.map(app => app.bundleId));
    // The id comes from the other device, so only an own key counts.
    const recent = listed.filter(app => !taken.has(app.bundleId) && Object.prototype.hasOwnProperty.call(used, app.bundleId))
      .sort((a, b) => used[b.bundleId] - used[a.bundleId]);
    for (const app of recent) taken.add(app.bundleId);
    const byName = (a: RemoteApp, b: RemoteApp): number => a.name.localeCompare(b.name);
    const open = listed.filter(app => !taken.has(app.bundleId) && app.open).sort(byName);
    const rest = listed.filter(app => !taken.has(app.bundleId) && !app.open).sort(byName);
    const use = canUse(device.id);
    const wanted = query.trim().toLocaleLowerCase();
    const full = pinnedIds.size >= pinLimit;
    return [...pinned, ...recent, ...open, ...rest]
      .filter(app => wanted === "" || app.name.toLocaleLowerCase().includes(wanted))
      .map(app => ({ ...app, id: app.bundleId, use, pinned: pinnedIds.has(app.bundleId), full, needsShell: use && app.terminal === true && !shellOn }));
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

  return {
    watchApps, appOpenButton, readApps, appRow, appsOf, shownApps,
    smoothRow, autoCloseRow, localMirror: () => localStatus, requestMirrorAccess,
  };
}
