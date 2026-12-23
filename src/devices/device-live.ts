import { type CapabilityId, type Statuses, type RemoteTool, desktop, type RemoteDevice } from "../bridge/desktop";
import { tools } from "../app/modules";
import { fill, h, icon, setAttribute } from "../ui/dom";
import { fadeText } from "../ui/motion";
import { statusLabel, powerButton, tip } from "../ui/ui";
import { refusal, isRefusal, isLinkError } from "../bridge/remote";
import type { DevicesContext } from "./device-context";
import { type LiveDevice, type Row } from "./device-context";

/** How often the app checks whether each paired device answers, while the view shows, in milliseconds. */
const reachPoll = 5000;
/** How often the tools of an open device are read, in milliseconds. */
const toolPoll = 2000;
/** How often the session of an open device is read again, in milliseconds. It tells what the device allows and whether its shell is on. */
const sessionPoll = 5000;
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type LiveApi = {
  watchTools: (now?: boolean) => void;
  watchSessions: (now?: boolean) => void;
  checkReach: (id: string) => Promise<boolean | undefined>;
  watchReach: (now?: boolean) => void;
  watchedSessionDevices: () => RemoteDevice[];
  readSession: (id: string) => Promise<void>;
  readTools: (id: string) => Promise<void>;
  toolRow: (device: { id: string; name: string; }, tool: RemoteTool) => Row<RemoteTool>;
};

/** The ways into a device that its system has. A device that has not answered yet, or an older one, has them all. */
export function offered(entry: LiveDevice | undefined): { screen: boolean; files: boolean; applications: boolean } {
  const offers = entry?.offers;
  const has = (capability: CapabilityId): boolean => offers === undefined || offers.capabilities.includes(capability);
  return { screen: has("screen"), files: offers?.files ?? true, applications: has("applications") };
}

export function mountDeviceLive(ctx: DevicesContext): LiveApi {
  const { live, deviceList, isOpen, host, t, setTip, reaching } = ctx;

  const polling = new Set<string>();
  let toolTicker: number | undefined;
  const readingSessions = new Set<string>();
  const readingScreens = new Set<string>();
  const readingFiles = new Set<string>();
  let sessionTicker: number | undefined;
  let reachTicker: number | undefined;

  /** The tools of a device as the Devices view lists them, from the statuses that it sent. Tools it cannot run are left out. */
  function listTools(statuses: Statuses): RemoteTool[] {
    return tools.filter(({ id }) => statuses[id]?.supported).map(({ id }) => ({ id, running: statuses[id].mode !== "off" }));
  }

  /** Reads the tools of one device. A device that has a read in progress is skipped, so a slow link never piles requests up. */
  async function readTools(id: string): Promise<void> {
    if (polling.has(id)) return;
    polling.add(id);
    try {
      const entry = live.get(id);
      const found = listTools(await desktop.remoteStatuses(id));
      live.set(id, { ...entry, tools: found, error: undefined });
    } catch (error) {
      live.set(id, { ...live.get(id), error: typeof error === "string" ? error : "remoteFailed" });
    } finally {
      polling.delete(id);
    }
    ctx.render();
  }

  /** Reads what a device allows and whether its shell is on. A device that has a read in progress is skipped. */
  async function readSession(id: string): Promise<void> {
    if (readingSessions.has(id)) return;
    readingSessions.add(id);
    try {
      const session = await desktop.remoteSession(id);
      live.set(id, { ...live.get(id), permissions: session.permissions, offers: session.offers, shell: session.shell, version: session.version, update: session.update });
    } catch {
      // The tools and the tabs say that the link failed. The last answer stays.
    } finally {
      readingSessions.delete(id);
    }
    ctx.render();
  }

  /** Reads whether Screen Sharing is on at a device. A device that did not allow Control is not asked. */
  async function readScreen(id: string): Promise<void> {
    if (readingScreens.has(id) || !offered(live.get(id)).screen) return;
    const denied = refusal("getScreenSharing", undefined, live.get(id)?.permissions);
    if (denied) {
      if (live.get(id)?.screenError !== denied) live.set(id, { ...live.get(id), screen: undefined, screenError: denied });
      ctx.render();
      return;
    }
    readingScreens.add(id);
    try {
      live.set(id, { ...live.get(id), screen: await desktop.remoteScreenSharing(id), screenError: undefined });
    } catch (error) {
      live.set(id, { ...live.get(id), screenError: typeof error === "string" ? error : "remoteFailed" });
    } finally {
      readingScreens.delete(id);
    }
    ctx.render();
  }

  /** Reads what a device shares with this one. Any paired device may ask. */
  async function readFiles(id: string): Promise<void> {
    if (readingFiles.has(id) || !offered(live.get(id)).files) return;
    readingFiles.add(id);
    try {
      live.set(id, { ...live.get(id), files: await desktop.remoteFileShare(id), filesError: undefined });
    } catch (error) {
      live.set(id, { ...live.get(id), filesError: typeof error === "string" ? error : "remoteFailed" });
    } finally {
      readingFiles.delete(id);
    }
    ctx.render();
  }

  /**
   * The devices whose session, screen, and files are read while the view shows: every one that answers, open or closed,
   * because the Screen and Files buttons of each row show whether they open.
   */
  function watchedSessionDevices(): RemoteDevice[] {
    if (deviceList.closest("[hidden]") || !ctx.overview) return [];
    return ctx.overview.devices.filter(device => device.online !== false);
  }

  /** Starts or stops the reading of sessions. It reads at once when it starts, and when `now` says so. */
  function watchSessions(now = false): void {
    const wanted = watchedSessionDevices();
    if (wanted.length === 0) {
      if (sessionTicker !== undefined) window.clearInterval(sessionTicker);
      sessionTicker = undefined;
      return;
    }
    const starting = sessionTicker === undefined;
    sessionTicker ??= window.setInterval(() => {
      const current = watchedSessionDevices();
      if (current.length === 0) watchSessions();
      else for (const device of current) void readSession(device.id).then(() => readScreen(device.id)).then(() => readFiles(device.id));
    }, sessionPoll);
    if (starting || now) for (const device of wanted) void readSession(device.id).then(() => readScreen(device.id)).then(() => readFiles(device.id));
  }

  /** The devices whose tools the tab bar shows now: the view and the device row are open. Every tab says something in its title. */
  function watchedDevices(): RemoteDevice[] {
    return watchedSessionDevices().filter(device => isOpen(`r:${device.id}`));
  }

  /** Starts or stops the reading of tools. It reads at once when it starts, and when `now` says so. */
  function watchTools(now = false): void {
    const wanted = watchedDevices();
    if (wanted.length === 0) {
      if (toolTicker !== undefined) window.clearInterval(toolTicker);
      toolTicker = undefined;
      return;
    }
    const starting = toolTicker === undefined;
    toolTicker ??= window.setInterval(() => {
      const current = watchedDevices();
      if (current.length === 0) watchTools();
      else for (const device of current) void readTools(device.id);
    }, toolPoll);
    if (starting || now) for (const device of wanted) void readTools(device.id);
  }

  /** Turns a tool of another device on or off. The device decides, and a refusal is shown in the section. */
  async function changeTool(device: { id: string }, tool: RemoteTool): Promise<void> {
    try {
      const found = listTools(await desktop.remoteSetToolActive(device.id, tool.id, !tool.running));
      live.set(device.id, { ...live.get(device.id), tools: found, error: undefined });
    } catch (error) {
      if (isRefusal(error) || isLinkError(error)) live.set(device.id, { ...live.get(device.id), error });
      else host.fail(error);
    }
    ctx.render();
  }

  /** Why a tool of another device cannot be turned on or off from here, in the words of the interface. */
  function toolReason(tool: RemoteTool, name: string, entry: ReturnType<typeof live.get>): string | undefined {
    if (entry?.error && isLinkError(entry.error)) return t("remoteLost");
    const reason = refusal("setToolActive", { tool: tool.id, active: !tool.running }, entry?.permissions);
    return reason && fill(t(reason), { name });
  }

  function toolRow(device: { id: string; name: string }, tool: RemoteTool): Row<RemoteTool> {
    const definition = tools.find(({ id }) => id === tool.id)!;
    const name = t(definition.title);
    const status = statusLabel();
    const power = powerButton({ label: name });
    const powerTip = tip({ class: "device-tool-power" }, power);
    const root = h("div", { class: "device-row device-tool" },
      h("span", { class: "tool-name" }, icon(definition.icon),
        h("span", { class: "device-row-text" }, h("strong", {}, name), h("span", { class: "setting-note" }, t(definition.note)))),
      status, powerTip);
    root.querySelector(".tool-name > i")!.classList.add("tool-icon");
    let latest = tool;
    power.addEventListener("click", () => void changeTool(device, latest));
    return {
      root,
      update(current) {
        latest = current;
        status.dataset.mode = current.running ? "manual" : "off";
        fadeText(status, t(current.running ? "manual" : "off"));
        setAttribute(power, "aria-checked", String(current.running));
        const reason = toolReason(current, device.name, live.get(device.id));
        if (power.disabled !== (reason !== undefined)) power.disabled = reason !== undefined;
        setTip(powerTip, reason ?? fill(t(current.running ? "toolPowerOff" : "toolPowerOn"), { tool: name }));
      },
    };
  }

  /** Asks the app whether a device answers right now, and shows the answer. A check that fails leaves the last answer. */
  async function checkReach(id: string): Promise<boolean | undefined> {
    reaching.add(id);
    try {
      // The answer says whether the device can be used: it answers, and it lets this Mac in. A change reads the list
      // again, which says why, so a device that removed this Mac or turned its remote access off says so at once.
      const online = await desktop.checkDevice(id);
      const device = ctx.overview?.devices.find(item => item.id === id);
      if (device && (device.online === true && !device.refusal) !== online) void ctx.refresh();
      return online;
    } catch {
      return undefined;
    } finally {
      reaching.delete(id);
    }
  }

  function watchingReach(): boolean {
    return !deviceList.closest("[hidden]") && (ctx.overview?.devices.length ?? 0) > 0;
  }

  /** Checks every paired device that has no check in progress, so a slow one never piles checks up. */
  function checkAll(): void {
    if (!watchingReach()) return;
    for (const device of ctx.overview!.devices) if (!reaching.has(device.id)) void checkReach(device.id);
  }

  /** Starts or stops the checks of reachability. They run while the view shows, and at once when it starts or `now` says so. */
  function watchReach(now = false): void {
    if (!watchingReach()) {
      if (reachTicker !== undefined) window.clearInterval(reachTicker);
      reachTicker = undefined;
      return;
    }
    const starting = reachTicker === undefined;
    reachTicker ??= window.setInterval(() => {
      if (watchingReach()) checkAll();
      else watchReach();
    }, reachPoll);
    if (starting || now) checkAll();
  }

  window.addEventListener("focus", () => watchReach(true));
  return { watchTools, watchSessions, checkReach, watchReach, watchedSessionDevices, readSession, readTools, toolRow };
}
