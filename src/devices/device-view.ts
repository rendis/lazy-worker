import { desktop, type ProviderTemplate } from "../bridge/desktop";
import { type Language } from "../i18n/messages";
import { setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import type { DevicesContext } from "./device-context";

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type ViewApi = {
  refresh: () => Promise<void>;
  render: () => void;
  readMailboxes: () => Promise<void>;
  reset: () => void;
};

export function mountDevicesView(ctx: DevicesContext): ViewApi {
  const { words, renderFound, renderAddress, renderPairForm, renderPairWindow, windows, capabilityWindow, fileGrants, explorer, searches, guide, addOverlay, pairOverlay, syncTicker, watchTools, watchApps, watchActions, watchSessions, watchLog, watchReach, watchShares, selfList, groupTitle, t, groupCount, groupEmpty, groupHost, devices, ensureSelected, renderHeaderActions, host, readLocalActions, readLocalScreen, addButton } = ctx;

  let requested = 0;
  let shownLanguage: Language | undefined;

  // A window, a search or an inline confirmation consumes Escape before it returns to the list.
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
    if (ctx.confirming) {
      ctx.confirming = undefined;
      render();
    } else if (event.target instanceof Element && ctx.detailHost.contains(event.target)
      && !event.target.closest("input, textarea, select, [aria-expanded=true], [role=menu]")) {
      event.preventDefault();
      ctx.closeDetail();
    }
  });

  /** Puts the words of the windows in the language of the interface. */
  function retranslate(): void {
    words.retranslate();
    renderFound();
    renderAddress();
    renderPairForm();
    renderPairWindow();
    windows.retranslate();
    capabilityWindow.retranslate();
    fileGrants.retranslate();
    explorer.retranslate();
  }

  /** Leaving the view drops what waits for a second click, closes the windows, and drops what was typed in them. */
  function reset(): void {
    const cleared = [...searches].map(clear => clear()).includes(true);
    ctx.offerScreen = false;
    const wasConfirming = ctx.confirming !== undefined;
    guide.close(false);
    addOverlay.close(false);
    pairOverlay.close(false);
    windows.closeAll();
    capabilityWindow.closeAll();
    fileGrants.closeAll();

    explorer.closeAll();
    syncTicker();
    watchTools();
    watchApps();
    watchActions();
    watchSessions();
    watchLog();
    watchReach();
    watchShares();
    ctx.confirming = undefined;
    if (cleared || wasConfirming) render();
  }

  function render(): void {
    if (!ctx.overview) return;
    const { thisDevice } = ctx.overview;
    if (ctx.confirming?.startsWith("drop:") && !ctx.overview.leaving.some(({ id }) => `drop:${id}` === ctx.confirming)) ctx.confirming = undefined;
    // A forgotten device takes a row of its own, so its row closes and the pending one opens in its place.
    const leavingIds = new Set(ctx.overview.leaving.map(({ id }) => id));
    selfList.sync([{ id: "this", self: true, name: thisDevice.name, kind: thisDevice.kind, data: thisDevice }]);
    const controlled = ctx.overview.devices.length + ctx.overview.leaving.filter(entry => !ctx.overview!.devices.some(({ id }) => id === entry.id)).length;
    setText(groupTitle, t("controlledHeading"));
    setText(groupCount, controlled ? String(controlled) : "");
    setText(groupEmpty, t("controlledNone"));
    setHidden(groupEmpty, controlled > 0);
    groupHost.toggleAttribute("data-empty", controlled === 0);
    devices.sync([
      ...ctx.overview.devices.filter(device => !leavingIds.has(device.id)).map(device => ({
        id: `r:${device.id}`, self: false, name: device.name, kind: device.kind, data: device,
      })),
      ...ctx.overview.leaving.map(entry => ({
        id: `l:${entry.id}`, self: false, leaving: true as const, name: entry.name, kind: entry.kind, data: entry,
      })),
    ]);
    ensureSelected();
    renderHeaderActions();
    ctx.renderUpdates();
    if (shownLanguage !== host.language()) {
      shownLanguage = host.language();
      retranslate();
    } else {
      renderPairWindow();
    }
    syncTicker();
    watchTools();
    watchApps();
    watchActions();
    watchSessions();
    watchLog();
    watchReach();
    watchShares();
    if (ctx.built) {
      ctx.built = false;
      host.refreshIcons();
    }
  }

  async function refresh(): Promise<void> {
    const current = ++requested;
    try {
      const [next, servers, templates] = await Promise.all([
        desktop.getDevices(),
        desktop.getProviderServers().catch(() => undefined),
        desktop.getProviderTemplates().catch(() => [] as ProviderTemplate[]),
      ]);
      if (current !== requested) return;
      ctx.overview = next;
      ctx.trackGrants(next.thisDevice.controllers);
      if (servers) {
        ctx.providerNames = new Map(servers.map(server => [server.id, server.name]));
        ctx.providerServers = servers.map(({ id, name, icon, on, template }) => ({ id, name, icon, on, keyless: templates.find(item => item.id === template)?.needsKey === false }));
      }
    } catch {
      // Keep the last list. A first failure still shows this device, without its details.
      ctx.overview ??= {
        thisDevice: {
          name: "", kind: "desktop",
          remoteAccess: { remoteLogin: "off", passwordLogin: "unknown", userAllowed: null, managedFile: false, managedCurrent: false, sshProtected: false, macosMajor: null },
          sshClient: true,
          pairing: { open: false, expires: null, attemptsLeft: 0 }, account: null, home: null, controllers: [],
          capabilities: [], pairingLevel: { kind: "paired" }, recommendedLevel: { kind: "paired" },
          socket: { listening: true, error: null }, warnings: [],
        },
        devices: [],
        leaving: [],
        shared: { passThrough: 0, providers: {} },
      };
    }
    host.updateDevices(ctx.overview);
    render();
    void readLocalActions();
    void readLocalScreen();
    void readMailboxes();
  }

  /** Reads the mailbox summary and shows its counts. */
  async function readMailboxes(): Promise<void> {
    try {
      ctx.mailboxes = await desktop.mailboxSummary();
      render();
    } catch {
      // The buttons keep what they showed.
    }
  }
  addButton.disabled = false;
  host.refreshIcons();

  // A device that controlled this one may end its own access from there.
  void desktop.onPeersChanged(() => void refresh());
  return { refresh, render, readMailboxes, reset };
}
