import { type HubShare, type RemoteDevice, desktop, type BridgeChoice } from "../bridge/desktop";
import { anyIcon } from "../ui/cards";
import { h, icon, fill, disclosure, setText } from "../ui/dom";
import { setHidden, fadeText } from "../ui/motion";
import { switchControl, infoTip } from "../ui/ui";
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

  /** How many choices are kept back from a device. A server that is gone, here or on the device it is bridged from, counts no more. */
  function keptBack(device: RemoteDevice): number {
    const { share } = device;
    const servers = (share.noProviders ?? []).filter(id => ctx.providerServers.some(server => server.id === id)).length;
    const bridged = (share.noBridged ?? []).filter(name => device.shareBridged?.some(choice => choice.name === name)).length;
    return (share.noPassThrough ? 1 : 0) + servers + bridged;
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
    shareTicker ??= window.setInterval(() => {
      if (watchingShares()) void readShares();
      else watchShares();
    }, sharePoll);
  }

  /**
   * What this Mac shares with a device it controls. Everything that is on here goes to every device it controls, so
   * the tab says so on one line. Customize opens the choices to keep something back from this device. The device never
   * connects here. This Mac opens the connections, so the device only needs to wait for them.
   */
  function shareTab(device: RemoteDevice) {
    let latest = device;

    const summary = h("strong");
    const summaryRow = h("div", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("layers")),
      h("div", { class: "device-row-text" }, summary, bind(h("span", { class: "setting-note" }), "hubShareEverythingNote")));


    const passSwitch = switchControl();
    const passInput = passSwitch.input;
    bind(passInput, "hubSharePassThrough", "aria-label");
    passInput.addEventListener("change", () => void saveShare(latest.id, { ...latest.share, noPassThrough: !passInput.checked }));
    const passRow = h("label", { class: "device-row" },
      h("span", { class: "action-icon" }, icon("server")),
      h("div", { class: "device-row-text" }, bind(h("strong"), "hubSharePassThrough"), bind(h("span", { class: "setting-note" }), "hubSharePassThroughNote")),
      h("div", { class: "device-end" }, passSwitch.root));

    type ServerItem = { id: string; name: string; icon: string };
    const serverHost = h("div", {});
    const serverList = list<ServerItem>(serverHost, server => JSON.stringify([server.name, server.icon]), server => {
      const toggle = switchControl({ attributes: { "aria-label": server.name } });
      const input = toggle.input;
      input.addEventListener("change", () => {
        const kept = (latest.share.noProviders ?? []).filter(id => id !== server.id);
        if (!input.checked) kept.push(server.id);
        void saveShare(latest.id, { ...latest.share, noProviders: kept });
      });
      return {
        root: h("label", { class: "device-row share-server-row" },
          h("span", { class: "action-icon" }, anyIcon(server.icon)),
          h("div", { class: "device-row-text" }, h("strong", {}, server.name)),
          h("div", { class: "device-end" }, toggle.root)),
        update(): void {
          input.checked = !latest.share.noProviders?.includes(server.id);
        },
      };
    });
    const noServers = bind(h("p", { class: "setting-note share-none" }), "hubShareNoServers");
    // What this Mac bridges from the other devices it controls, each with the name of the device that serves it, as text.
    const bridgedHost = h("div", {});
    const bridgedList = list<BridgeChoice & { id: string }>(bridgedHost, choice => JSON.stringify([host.language(), choice.name, choice.device, choice.title, choice.icon]), choice => {
      const title = choice.title ?? t("hubSharePassThrough");
      const toggle = switchControl({ attributes: { "aria-label": title } });
      const input = toggle.input;
      input.addEventListener("change", () => {
        const kept = (latest.share.noBridged ?? []).filter(name => name !== choice.name);
        if (!input.checked) kept.push(choice.name);
        void saveShare(latest.id, { ...latest.share, noBridged: kept });
      });
      return {
        root: h("label", { class: "device-row share-server-row" },
          h("span", { class: "action-icon" }, anyIcon(choice.icon)),
          h("div", { class: "device-row-text" }, h("strong", {}, title), h("span", { class: "setting-note" }, fill(t("hubShareFromDevice"), { device: choice.device }))),
          h("div", { class: "device-end" }, toggle.root)),
        update(): void {
          input.checked = !latest.share.noBridged?.includes(choice.name);
        },
      };
    });
    // Customize opens the choices to keep something back. Each device keeps its own while the view stays.
    const customize = disclosure({
      label: [bind(h("span", { class: "setting-label" }), "hubShareCustomize"), bind(h("span", { class: "setting-note" }), "hubShareCustomizeNote")],
    }, passRow, serverHost, noServers, bridgedHost);

    const status = h("span", { class: "section-summary share-status", role: "status" });
    const tip = bind(bind(infoTip(), "hubShareTip", "data-tip"), "hubShareTip", "aria-label");
    const head = h("div", { class: "tab-head" }, h("span", { class: "share-title" }, bind(h("span", { class: "setting-label" }), "hubShareTitle"), tip), status);
    const body = tabBody(h("div", { class: "device-rows" }, summaryRow, customize.trigger, customize.root));

    return {
      panel: tabColumn(body, head),
      update(current: RemoteDevice): { ready: boolean; shared: boolean } {
        latest = current;
        const kept = keptBack(current);
        setText(summary, kept === 0 ? t("hubShareEverything") : kept === 1 ? t("hubShareExceptOne") : fill(t("hubShareExcept"), { count: kept }));
        passInput.checked = !current.share.noPassThrough;
        serverList.sync(ctx.providerServers);
        bridgedList.sync((current.shareBridged ?? []).map(choice => ({ ...choice, id: choice.name })));
        setHidden(noServers, ctx.providerServers.length > 0 || (current.shareBridged?.length ?? 0) > 0);
        const shared = current.shareServices > 0;
        const ready = shared && current.online === true && current.shareChannels > 0;
        fadeText(status, current.online === false ? t("routeNotAvailable") : !shared ? t("hubShareNothingOn") : ready ? t("hubShareReady") : t("hubShareConnecting"));
        return { ready, shared };
      },
    };
  }
  return { watchShares, shareTab };
}
