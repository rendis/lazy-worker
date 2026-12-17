import { type HubShare, type RemoteDevice, desktop } from "../bridge/desktop";
import { anyIcon } from "../ui/cards";
import { h, icon, fill, setText } from "../ui/dom";
import { setHidden, fadeText } from "../ui/motion";
import { actionButton, emptyState, infoTip, switchControl, textLink } from "../ui/ui";
import type { DevicesContext } from "./device-context";

/** How often what is shared with an open device is read again, in milliseconds. It tells whether its connections are ready. */
const sharePoll = 3000;
/** How long after a change of what is shared it is read again, so the connections that opened show as ready. */
const shareSettle = 1600;
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type ShareApi = {
  watchShares: () => void;
  shareTab: (device: RemoteDevice) => { panel: HTMLElement; update(current: RemoteDevice): { ready: boolean; shared: boolean; }; };
};

export function mountDeviceShare(ctx: DevicesContext): ShareApi {
  const { host, deviceList, showsTab, bind, list, t, tabBody, tabColumn } = ctx;

  /** The devices whose change of what is shared is on its way, with how many. */
  const savingShares = new Map<string, number>();
  let shareTicker: number | undefined;

  /** What is kept back, with nothing said for what is shared, so an equal choice compares equal. */
  function cleanShare(share: HubShare): HubShare {
    const clean: HubShare = {};
    if (share.noPassThrough) clean.noPassThrough = true;
    if (share.noProviders?.length) clean.noProviders = [...share.noProviders];
    if (share.noBridged?.length) clean.noBridged = [...share.noBridged];
    return clean;
  }

  /**
   * Saves what this Mac keeps back from a device. The row shows the change at once, and a failure puts it back and says
   * why. Keeping something back ends its connections there at once.
   */
  async function saveShare(id: string, next: HubShare): Promise<void> {
    const device = ctx.overview?.devices.find(item => item.id === id);
    if (!device) return;
    const share = cleanShare(next);
    if (JSON.stringify(cleanShare(device.share)) === JSON.stringify(share)) {
      ctx.render();
      return;
    }
    const before = device.share;
    device.share = share;
    savingShares.set(id, (savingShares.get(id) ?? 0) + 1);
    ctx.render();
    try {
      await desktop.setHubShare(id, share);
    } catch (error) {
      const current = ctx.overview?.devices.find(item => item.id === id);
      if (current) current.share = before;
      host.fail(error);
    }
    const left = (savingShares.get(id) ?? 1) - 1;
    if (left > 0) savingShares.set(id, left);
    else savingShares.delete(id);
    ctx.render();
    void readShares();
    window.setTimeout(() => void readShares(), shareSettle);
  }

  /** Reads what is kept back from each device again, and how many connections wait there. A device that saves now keeps its choice. */
  async function readShares(): Promise<void> {
    if (!ctx.overview) return;
    void readPassThrough();
    try {
      const next = await desktop.getDevices();
      for (const device of ctx.overview.devices) {
        const fresh = next.devices.find(item => item.id === device.id);
        if (!fresh || savingShares.has(device.id)) continue;
        device.share = fresh.share;
        device.shareChannels = fresh.shareChannels;
        device.shareServices = fresh.shareServices;
      }
      ctx.render();
    } catch {
      // The tab keeps what it showed.
    }
  }

  /** Whether Pass-through is on here. Until it is read, it counts as on, so the row does not flash as off. */
  let passOn: boolean | undefined;
  async function readPassThrough(): Promise<void> {
    try {
      const on = (await desktop.getStatuses()).proxy.mode !== "off";
      if (on === passOn) return;
      passOn = on;
      ctx.render();
    } catch {
      // The row keeps what it showed.
    }
  }

  function watchingShares(): boolean {
    return !deviceList.closest("[hidden]") && (ctx.overview?.devices ?? []).some(device => showsTab(`r:${device.id}`, "share", "tools"));
  }

  /** Reads the shares while a device shows its Share tab. */
  function watchShares(): void {
    if (!watchingShares()) {
      if (shareTicker !== undefined) window.clearInterval(shareTicker);
      shareTicker = undefined;
      return;
    }
    if (passOn === undefined) void readPassThrough();
    shareTicker ??= window.setInterval(() => {
      if (watchingShares()) void readShares();
      else watchShares();
    }, sharePoll);
  }

  /** One thing this Mac can lend: Pass-through, a provider, or a service bridged from another device. */
  type Lent = { id: string; kind: "pass" | "provider" | "bridged"; name: string; icon: string; device?: string; keyless?: boolean; /** On here, so it can be lent. */ here: boolean; /** Lent to this device (not kept back). */ lent: boolean };

  /**
   * What this Mac lends to a device it controls: one row per thing it can lend, each with its own switch. A switch on
   * means the device may use it, off keeps it from this device only. What is off on this Mac cannot be lent: its row
   * says so and leads to AI apps. The device never connects here. This Mac opens the connections, so the device only
   * needs to wait for them.
   */
  function shareTab(device: RemoteDevice) {
    let latest = device;

    function keep(key: "noProviders" | "noBridged", value: string, lent: boolean): void {
      const kept = (latest.share[key] ?? []).filter(item => item !== value);
      if (!lent) kept.push(value);
      void saveShare(latest.id, { ...latest.share, [key]: kept });
    }

    const rows = h("div", {});
    const lentList = list<Lent>(rows, item => JSON.stringify([host.language(), item.kind, item.name, item.icon, item.device, item.keyless]), item => {
      const title = item.kind === "pass" ? t("hubSharePassThrough") : item.name;
      const toggle = switchControl({ attributes: { "aria-label": title } });
      const input = toggle.input;
      input.addEventListener("change", () => {
        if (item.kind === "pass") void saveShare(latest.id, { ...latest.share, noPassThrough: !input.checked });
        else keep(item.kind === "provider" ? "noProviders" : "noBridged", item.id, input.checked);
      });
      const note = item.kind === "pass" ? t("hubSharePassThroughNote") : item.kind === "provider" ? t(item.keyless ? "hubShareProviderLocalNote" : "hubShareProviderNote") : fill(t("hubShareFromDevice"), { device: item.device ?? "" });
      const turnOn = textLink({ label: t("hubShareTurnOn"), onClick: () => host.openRoute(item.kind === "provider" ? `provider:${item.id}` : "tool:proxy") });
      const off = h("span", { class: "share-off" }, h("span", { class: "setting-note" }, t("hubShareOffHere")), turnOn);
      const root = h("label", { class: "device-row share-row" },
        h("span", { class: "action-icon" }, item.kind === "pass" ? icon("globe") : anyIcon(item.icon)),
        h("div", { class: "device-row-text" }, h("strong", {}, title), h("span", { class: "setting-note" }, note)),
        h("div", { class: "device-end" }, toggle.root, off));
      return {
        root,
        update(current: Lent): void {
          input.checked = current.lent;
          root.toggleAttribute("data-off", !current.here);
          setHidden(toggle.root, !current.here);
          setHidden(off, current.here);
        },
      };
    });
    const empty = emptyState({
      icon: "share-2", title: t("hubShareEmpty"), text: t("hubShareEmptyNote"),
      action: actionButton({ icon: "bot", label: t("hubShareOpenAi"), onClick: () => host.openRoute("tool:proxy") }),
    });
    const lead = bind(h("p", { class: "setting-note share-lead" }), "hubShareLead");

    const status = h("span", { class: "device-state share-status", role: "status" });
    const tip = bind(bind(infoTip(), "hubShareTip", "data-tip"), "hubShareTip", "aria-label");
    const title = h("span", { class: "setting-label" });
    const head = h("div", { class: "tab-head" }, h("span", { class: "share-title" }, title, tip), status);
    const body = tabBody(h("div", { class: "device-rows" }, lead, rows, empty));

    return {
      panel: tabColumn(body, head),
      update(current: RemoteDevice): { ready: boolean; shared: boolean } {
        latest = current;
        setText(title, fill(t("hubShareTitle"), { device: current.name }));
        const share = current.share;
        const passHere = passOn !== false;
        const items: Lent[] = [
          { id: "pass", kind: "pass", name: "", icon: "globe", here: passHere, lent: !share.noPassThrough },
          ...ctx.providerServers.map(server => ({ ...server, kind: "provider" as const, here: server.on, lent: !share.noProviders?.includes(server.id) })),
          ...(current.shareBridged ?? []).map(choice => ({
            id: choice.name, kind: "bridged" as const, name: choice.title ?? t("hubSharePassThrough"), icon: choice.icon, device: choice.device, here: true, lent: !share.noBridged?.includes(choice.name),
          })),
        ];
        const nothing = !passHere && items.length === 1;
        lentList.sync(nothing ? [] : items);
        setHidden(rows, nothing);
        setHidden(empty, !nothing);
        const shared = current.shareServices > 0;
        const ready = shared && current.online === true && current.shareChannels > 0;
        // Nothing lent means nothing to connect, so the state stays quiet.
        setHidden(status, nothing || (current.online !== false && !shared));
        status.toggleAttribute("data-on", ready);
        status.toggleAttribute("data-warning", !ready && shared && current.online === true);
        fadeText(status, current.online === false ? t("hubShareOffline") : ready ? t("hubShareConnected") : t("hubShareConnecting"));
        return { ready, shared };
      },
    };
  }
  return { watchShares, shareTab };
}
