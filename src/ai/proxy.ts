import { mountDisclosure, icon, h } from "../ui/dom";
import { desktop, noClientModels, type ProxySettings } from "../bridge/desktop";
import { messages } from "../i18n/messages";
import { mountStatus } from "../app/modules";
import { only, setHidden } from "../ui/motion";
import { tabset } from "../ui/tabs";
import { infoTip, toolPills } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { anyIcon, card } from "../ui/cards";
import { mountProviders } from "./providers";
import { createState, lock, sync, type ProxyContext } from "./proxy-context";
import { mountAddForm } from "./proxy-add";
import { mountClients } from "./proxy-client";
import { readHubs, refreshDevices, sharedText } from "./proxy-devices";
import { appIcon, element, type Host, type Subject } from "./proxy-model";
import { readCopies, refreshEnvironment, refreshInstalls, refreshPeers, watchDevices } from "./proxy-reads";
import { installed, isApp, providerOff } from "./proxy-rules";
import { mountShare } from "./proxy-share";
import "./proxy.css";

// The page of AI: Open my apps, Share and Providers, and the windows over them. This file builds the page and keeps the app window
// and the route window; each other part of the view mounts through the context it gets from `mountProxy`.

/** How often the open view asks which desktop apps run, so Open follows an app that quits. */
const APP_CHECK_MS = 2000;

/**
 * The card of the Pass-through among the servers of AI. Its switch, power, and status are the proxy tool's own, so it
 * is built before the app binds the controls of every tool, and its words are translated with the rest of the markup.
 */
export function mountPassThroughCard(): void {
  const metric = (key: "linkStreams", glyph: string) =>
    h("span", { class: "proxy-metric", "data-metric": key }, icon(glyph), h("span", { "data-text": key }, messages.en[key]));
  // Its switch, status, time on and Quick start are the controls of every tool (`toolPills`).
  const controls = toolPills({ id: "proxy", tool: "proxy", icon: "globe", name: "proxyShareInternet", tip: "homeNoteProxy" });
  const passThrough = card({
    id: "proxy-passthrough",
    className: "proxy-card",
    link: { id: "proxy-passthrough-open", "aria-haspopup": "dialog", "aria-expanded": "false", "aria-controls": "proxy-modal" },
    icon: icon("server"),
    name: messages.en.proxyPassThrough,
    afterName: infoTip({ textKey: "proxyPassThroughBuiltIn", glyph: "lock-keyhole", class: "proxy-built-in" }),
    middle: [
      // What it is for, in plain words, before its switch: a person who never heard of it can tell what it lends.
      h("p", { class: "setting-note proxy-card-what", "data-text": "proxyPassThroughWhat" }, messages.en.proxyPassThroughWhat),
      controls.root,
      h("span", { class: "proxy-card-line" }, h("span", { class: "provider-card-note", id: "proxy-passthrough-shared" })),
      metric("linkStreams", "users"),
      h("span", { class: "proxy-card-port", id: "proxy-passthrough-use" }),
    ],
  });
  passThrough.root.id = "proxy-passthrough-card";
  passThrough.name.dataset.text = "proxyPassThrough";
  document.getElementById("proxy-server-cards")!.append(passThrough.root);
}

export function mountProxy(host: Host) {
  const view = document.querySelector<HTMLElement>('[data-module-view="proxy"]')!;
  const state = createState();
  const ctx: ProxyContext = {
    host,
    view,
    state,
    calls: {
      render: () => renderLists(),
      setModal: (next, trigger) => setModal(next, trigger),
      setPicker: (id, focusChip) => setPicker(id, focusChip),
    },
    providers: mountProviders({
      translate: host.translate,
      quickStartHint: host.quickStartHint,
      refreshIcons: host.refreshIcons,
      fail: host.fail,
      lockTip: () => host.providerLockTip?.(),
      openModal: trigger => setModal({ kind: "provider" }, trigger),
      closeModal: () => {
        if (state.subject?.kind === "provider") setModal(undefined);
      },
      proxyPort: () => state.settings?.port ?? 0,
      changed: () => renderLists(),
      sharedNote: id => sharedText(ctx, state.shareCounts.providers[id] ?? state.pairedDevices.length),
      // The next step of a new provider: apps in the terminal that can use it, and one press to open one with it.
      useApps: server => (state.settings?.apps ?? [])
        .filter(app => !isApp(app) && installed(ctx, app) && providerOff(ctx, app, server) === undefined)
        .map(app => ({ id: app.id, name: app.name })),
      useWith: async (id, server) => {
        const app = state.settings?.apps.find(entry => entry.id === id);
        if (!app || state.locked) return;
        const using = { ...app, route: { kind: "provider" as const, server: server.id }, models: noClientModels };
        ctx.host.update(current => ({ ...current, apps: current.apps.map(entry => entry.id === id ? using : entry) }));
        // Its card shows the new connection while the app opens.
        setModal(undefined);
        roles.select("client");
        // The app opens through the saved route, so the saving finishes first.
        await ctx.host.saved();
        await clients.launch(using);
      },
    }),
  };
  const s = state;
  const roleHost = element("proxy-role-host");
  const serverPanel = element("proxy-server");
  const serverSettings = element("proxy-server-settings");
  const clientPanel = element("proxy-client");
  const providerPanel = element("proxy-providers");
  // Remote windows cannot change the saved role. Keep the providers visible within Share in that case.
  if (desktop.remote) serverPanel.append(providerPanel);
  // Share and Providers are two views of the same saved role. Never send a third role to a paired device.
  const roles = tabset({
    id: "proxy-role", label: ctx.host.translate("proxyRole"), labelKey: "proxyRole", translate: ctx.host.translate, natural: true,
    summaries: true,
    tabs: [
      { id: "client", title: "roleClient", panel: clientPanel },
      { id: "server", title: "aiTabShare", panel: serverPanel },
      ...(desktop.remote ? [] : [{ id: "providers", title: "aiProvidersTab" as const, panel: providerPanel }]),
    ],
    onSelect: tab => {
      const role = tab === "client" ? "client" : "server";
      if (role !== s.settings?.role) ctx.host.update(current => ({ ...current, role }));
    },
  });
  roles.bar.toggleAttribute("data-fit", true);
  roleHost.append(roles.bar);
  roleHost.after(roles.panels);
  const share = mountShare(ctx, () => roles.select("providers"));
  const port = element<HTMLInputElement>("proxy-port");
  // The port is a technical choice, so it waits under Advanced. A window opened again starts folded.
  const advanced = mountDisclosure(element<HTMLButtonElement>("proxy-advanced-toggle"), element("proxy-advanced"));
  const add = mountAddForm(ctx);
  // One window shows the route list of the card that opened it. Each card keeps its list and moves it in.
  const routePanel = element("proxy-route-window");
  const routeNote = element("proxy-route-note");
  const routeBody = element("proxy-route-body");
  const routeClose = element<HTMLButtonElement>("proxy-route-close");
  const apps = element("proxy-apps");
  const passthroughOpen = element<HTMLButtonElement>("proxy-passthrough-open");
  const modal = element("proxy-modal");
  const modalIcon = element("proxy-modal-icon");
  const modalTitle = element("proxy-modal-title");
  const modalLock = element("proxy-modal-lock");
  const modalNote = element("proxy-modal-note");
  const modalClose = element<HTMLButtonElement>("proxy-modal-close");
  // Each window is part of this view's state, so closing one goes through the function that changes that state.
  const routeDialog = mountWindow(routePanel, routeClose, { dismiss: () => setPicker(undefined, true) });
  const modalDialog = mountWindow(modal, modalClose, {
    dismiss: () => setModal(undefined),
    // The icon picker inside the modal closes first.
    escape: () => add.escape(),
  });
  mountStatus(element("proxy-passthrough-card").querySelector<HTMLElement>("[data-tool-status]")!, "proxy");
  // The proxy's own row heads the group. Its arrow takes the place of the row's arrow to the module.
  const serverCard = document.querySelector<HTMLElement>('#home-tools [data-tool-power="proxy"]')!.closest<HTMLElement>(".home-tool")!;
  const clients = mountClients(ctx);

  // While the view shows, a desktop app that quits or opens outside the app turns its Open back within a moment.
  window.setInterval(() => {
    if (!view.hidden && !document.hidden) refreshInstalls(ctx);
  }, APP_CHECK_MS);

  // A hub tells this Mac what it shares when its link comes up and on each change, so its group shows with no refresh.
  void desktop.onHubSharesChanged(() => void readHubs(ctx));
  // Background auto-reopen or deferred Quick start refreshes desktop app status immediately.
  void desktop.onProxyInstallsChanged(() => void refreshInstalls(ctx));

  /** Fills the modal's head for its subject, and shows that subject's panel. */
  function renderModal(): void {
    if (s.subject?.kind === "app" && !s.settings!.apps.some(app => app.id === (s.subject as { id: string }).id)) {
      // A deleted tool takes its modal with it.
      s.subject = undefined;
      setModal(undefined);
      return;
    }
    passthroughOpen.setAttribute("aria-expanded", String(s.modalOpen && s.subject?.kind === "server"));
    if (!s.subject) setHidden(ctx.providers.panel, true);
    add.button.setAttribute("aria-expanded", String(s.modalOpen && s.subject?.kind === "add"));
    if (!s.subject) return;
    // One body at a time: the old one fades out before the new one comes in.
    only([ctx.providers.panel, serverSettings, add.form],
      s.subject.kind === "provider" ? [ctx.providers.panel] : s.subject.kind === "server" ? [serverSettings] : s.subject.kind === "add" ? [add.form] : []);
    if (s.subject.kind === "provider") {
      const heading = ctx.providers.heading();
      modalTitle.textContent = heading?.title ?? "";
      modalNote.textContent = heading?.note ?? "";
      setHidden(modalNote, !heading?.note);
      setHidden(modalLock, true);
      sync(ctx, "modal", [s.subject, heading?.icon], () => modalIcon.replaceChildren(anyIcon(heading?.icon ?? "server")));
      return;
    }
    const app = s.subject.kind === "app" ? s.settings!.apps.find(entry => entry.id === (s.subject as { id: string }).id) : undefined;
    // The Pass-through is built in, so it keeps its lock. A client's card says where it goes, so its modal says nothing more.
    const server = s.subject.kind === "server";
    modalTitle.textContent = app?.name ?? ctx.host.translate(server ? "proxyPassThrough" : "proxyAddCommand");
    modalNote.textContent = server ? ctx.host.translate("passThroughModalNote") : "";
    setHidden(modalNote, !server);
    setHidden(modalLock, !server);
    sync(ctx, "modal", [s.subject, app?.icon], () => {
      modalIcon.replaceChildren(app ? appIcon(app) : icon(s.subject!.kind === "server" ? "server" : "plus"));
    });
  }

  /** Opens the modal for one card, or closes it. Focus goes back to the card that opened it. */
  function setModal(next: Subject | undefined, trigger?: HTMLElement): void {
    const previous = s.modalTrigger;
    if (next) {
      s.subject = next;
      s.modalTrigger = trigger;
    }
    s.modalOpen = next !== undefined;
    // The provider form keeps nothing typed in it once it closes or shows something else.
    if (next?.kind !== "provider") ctx.providers.discard();
    if (next?.kind === "server") advanced.set(false);
    s.editingApp = undefined;
    s.reopening = undefined;
    add.closeIcons();
    if (s.modalOpen) modalDialog.open();
    else modalDialog.close(false);
    // A client tool's route lists the providers of other devices: read them again each time it opens.
    const showsRoute = s.modalOpen && s.subject?.kind === "app";
    if (showsRoute && next) {
      s.remoteNotes.clear();
      for (const [key, list] of s.remoteModels) if (list !== "loading") s.remoteModels.delete(key);
      void refreshDevices(ctx, true);
      // A line asked before may have changed with what another device shares, and a copied line may have ended.
      s.commandLines.clear();
      void readCopies(ctx);
    }
    watchDevices(ctx, (showsRoute || s.pickerApp !== undefined) && s.locked === undefined);
    if (next?.kind === "add") add.reset();
    renderLists();
    if (next?.kind === "provider") ctx.providers.focus();
    else if (next) (next.kind === "add" ? add.name : modalClose).focus();
    else if (!view.hidden) {
      const back = previous?.isConnected && !previous.closest("[data-leaving]") ? previous
        : !add.button.disabled && !clientPanel.hidden ? add.button : view.querySelector<HTMLElement>("h1");
      back?.focus({ preventScroll: true });
    }
  }

  /**
   * Shows the route list of one client under its chip, or closes it. While it shows, the devices are read again and
   * checked, so one that comes online offers its servers.
   */
  function setPicker(id: string | undefined, focusChip: boolean): void {
    const previous = s.pickerApp;
    if (previous === id) return;
    s.pickerApp = id;
    if (id) {
      s.remoteNotes.clear();
      void refreshDevices(ctx, true);
    }
    watchDevices(ctx, (id !== undefined || (s.modalOpen && s.subject?.kind === "app")) && s.locked === undefined);
    routeNote.textContent = ctx.host.translate("routeWindowNote");
    renderLists();
    if (id) routeDialog.open();
    else routeDialog.close(false);
    if (id) (routeBody.querySelector<HTMLElement>("input:checked:enabled") ?? routeClose).focus();
    else if (focusChip && previous) apps.querySelector<HTMLElement>(`[data-action="pick"][data-app="${previous}"]`)?.focus();
  }

  function renderLists(): void {
    if (!s.settings) return;
    const serving = ctx.providers.anyOn();
    const sharing = s.running || serving;
    roles.summary("server", sharing ? ctx.host.translate("somethingOn") : "", sharing, sharing ? ctx.host.translate("somethingOn") : "");
    roles.summary("providers", serving ? ctx.host.translate("somethingOn") : "", serving, serving ? ctx.host.translate("somethingOn") : "");
    share.render();
    clients.render();
    renderModal();
  }

  port.addEventListener("change", () => {
    const value = port.valueAsNumber;
    if (Number.isInteger(value) && value >= 1024 && value <= 65535) ctx.host.update(current => ({ ...current, port: value }));
    else port.value = String(s.settings?.port ?? "");
  });
  // Pairings may have changed in Devices since the last visit to Share.
  const visibility = new MutationObserver(() => {
    if (!view.hidden) {
      if (!desktop.remote && !serverPanel.hidden && s.devicesAsked) void refreshDevices(ctx, false);
      return;
    }
    // Leaving the view discards unsaved input, so it does not reappear later.
    share.setLogOpen(false);
    setPicker(undefined, false);
    setModal(undefined);
  });
  for (const panel of [view, serverPanel]) visibility.observe(panel, { attributes: true, attributeFilter: ["hidden"] });
  passthroughOpen.addEventListener("click", () => setModal({ kind: "server" }, passthroughOpen));
  // The server's row in Inicio leads to the server, whatever role was showing last.
  serverCard.addEventListener("click", event => {
    if (!(event.target as Element).closest(".home-tool-link") || s.locked) return;
    roles.select("server");
  });
  refreshEnvironment(ctx);

  return {
    refresh: () => refreshEnvironment(ctx),
    render(current: ProxySettings, active: boolean, isEnabled: boolean): void {
      s.settings = current;
      s.running = active;
      s.enabled = isEnabled;
      s.locked = ctx.host.lockTip?.();
      view.dataset.role = current.role;
      if (current.role === "client" || roles.selected() !== "providers") roles.select(current.role);
      roles.disable(!s.enabled || s.locked !== undefined);
      roles.retranslate();
      share.providerAdd.lastElementChild!.textContent = ctx.host.translate("providerAddButton");
      roles.bar.setAttribute("aria-label", ctx.host.translate("proxyRole"));
      lock(ctx, roles.bar);
      lock(ctx, port.closest<HTMLElement>(".setting-row")!);
      lock(ctx, add.button);
      lock(ctx, share.providerAddTip);
      share.providerAdd.disabled = !s.enabled || s.locked !== undefined;
      serverSettings.toggleAttribute("data-locked", s.locked !== undefined);
      add.name.placeholder = ctx.host.translate("proxyName");
      add.command.placeholder = ctx.host.translate("proxyCommand");
      for (const field of [port, add.button]) field.disabled = !s.enabled || s.locked !== undefined;
      if (document.activeElement !== port) port.value = String(current.port);
      refreshPeers(ctx);
      ctx.providers.render(ctx.host.providerLockTip?.());
      if (!s.devicesAsked && s.locked === undefined) void refreshDevices(ctx, true);
      renderLists();
    },
    hasQuickStart(): boolean {
      return Boolean(s.settings?.apps.some(app => app.quickStart && installed(ctx, app)));
    },
    async launchQuickStart(): Promise<void> {
      for (const app of s.settings?.apps ?? []) {
        if (app.quickStart) await clients.launch(app);
      }
    },
  };
}
