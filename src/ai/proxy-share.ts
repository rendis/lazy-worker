import { desktop, type ProxyLogEntry } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { messages, type Message } from "../i18n/messages";
import { fadeText, setHidden } from "../ui/motion";
import { formatMoment } from "../ui/time";
import { actionButton, copyButton, setTip, settingRow, switchControl, textLink, tip } from "../ui/ui";
import { setCollapse, h, setText } from "../ui/dom";
import { anyIcon } from "../ui/cards";
import { errorKey } from "../ui/model-picker";
import { mountWindow } from "../ui/windows";
import { sync, type ProxyContext } from "./proxy-context";
import { element, reasonWords, type LogRow } from "./proxy-model";
import { deviceName, sharedText, shareWithAll } from "./proxy-devices";
import { countText, nearShare } from "./proxy-rules";

// Share owns Shared internet, device shortcuts, links and requests. Providers keeps its rows in `providers.ts`.

const logOutcomes: Record<ProxyLogEntry["outcome"], Message> = {
  ok: "logOk", blocked: "logBlocked", unreachable: "logUnreachable", invalid: "logInvalid",
};

/** The header and the rows of Share, and the two windows over them. */
export function mountShare(ctx: ProxyContext, showProviders: () => void) {
  const s = ctx.state;
  const view = ctx.view;
  // Requests cover all services. Add a provider belongs to the Providers panel.
  const providerAdd = actionButton({
    tone: "primary", icon: "plus", label: messages.en.providerAddButton, class: "provider-add",
    attributes: { id: "provider-add", "aria-haspopup": "dialog", "aria-controls": "provider-add-window" },
  });
  const providerAddTip = tip({}, providerAdd);
  element("proxy-provider-actions").append(providerAddTip);
  const deviceRows = element("proxy-shared-devices");
  const overview = element("proxy-share-overview");
  const providerSummary = element("proxy-provider-summary");
  const providerRows = element("proxy-provider-switches");
  const manage = textLink({ label: "", onClick: () => {
    showProviders();
    if (!ctx.providers.servers().length) ctx.providers.openPicker(providerAdd);
    else element("proxy-role-host").querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  } });
  element("proxy-manage-providers").append(manage);
  const recent = element("proxy-recent-activity");
  {
    const actions = view.querySelector<HTMLElement>(".module-actions")!;
    const logTipNode = element("proxy-log-tip");
    logTipNode.classList.add("proxy-header-share");
    actions.replaceChildren(logTipNode);
  }
  const logToggle = element<HTMLButtonElement>("proxy-log-toggle");
  const logPanel = element("proxy-log-window");
  const logTip = element("proxy-log-tip");
  const logWindowCount = element("proxy-log-window-count");
  const logClose = element<HTMLButtonElement>("proxy-log-close");
  // The app writes it to the pasteboard itself: the web clipboard drops a click that waited.
  const logCopyMade = copyButton({
    label: messages.en.proxyLogCopy, class: "", attributes: { id: "proxy-log-copy" }, copied: messages.en.proxyLogCopied,
    copy: () => desktop.copyText(logText()),
  });
  const logCopy = logCopyMade.button;
  const logCopyTip = logCopyMade.root;
  logCopyTip.classList.add("log-copy-tip");
  logCopyTip.id = "proxy-log-copy-tip";
  element("proxy-log-copy-tip").replaceWith(logCopyTip);
  const windowTitle = element("proxy-log-title");
  const windowNote = element("proxy-window-note");
  const logList = element("proxy-log");
  const logHead = element("proxy-log-head");
  const passthroughUse = element("proxy-passthrough-use");
  const streamsWrap = element("proxy-streams");
  const streamsInfo = element("proxy-streams-info");
  const streamsNote = element("proxy-streams-note");
  const streamsMore = textLink({ label: h("span"), class: "proxy-streams-more", attributes: { id: "proxy-streams-more", "aria-haspopup": "dialog", hidden: true } });
  element("proxy-streams-more").replaceWith(streamsMore);
  const linksList = element("proxy-links");
  const linksNote = element("proxy-links-note");
  const streamsTotal = element("proxy-streams-total");
  const logDialog = mountWindow(logPanel, logClose, { dismiss: () => setLogOpen(false) });
  const linksDialog = mountWindow(element("proxy-links-window"), element("proxy-links-close"));
  const internet = element<HTMLInputElement>("proxy-internet");
  const internetNote = element("proxy-internet-note");
  const internetTip = element("proxy-internet-tip");
  const remotePower = element<HTMLInputElement>("proxy-remote-power");
  const remotePowerNote = element("proxy-remote-power-note");
  const remotePowerTip = element("proxy-remote-power-tip");
  const passthroughShared = element("proxy-passthrough-shared");
  const emptyBanner = element("proxy-empty");
  /** The name of a device whose link this Mac holds, as the paired list or the Pass-through knows it. */
  function linkName(id: string): string {
    if (s.pairedDevices.some(device => device.id === id)) return deviceName(ctx, id);
    return s.peers.find(peer => peer.address === id)?.name ?? deviceName(ctx, id);
  }

  /** The connection count stays visible. Its tip names the busiest link when near its limit. */
  function renderConnected(): void {
    const count = s.running ? s.peers.filter(peer => peer.device && peer.connections > 0).length : 0;
    const links = s.running ? Object.entries(s.linkStreams.devices).sort((a, b) => b[1] - a[1]) : [];
    const total = links.reduce((sum, [, streams]) => sum + streams, 0);
    const connected = count > 0 ? ctx.host.translate("proxyConnectedShort").replace("{count}", String(count)) : "";
    const inUse = total > 0 ? countText(ctx, "proxyInUse", total) : "";
    setText(passthroughUse, String(total));
    const [busiest] = links;
    const near = busiest !== undefined && busiest[1] >= s.linkStreams.limit * nearShare;
    passthroughUse.toggleAttribute("data-warning", near);
    const tip = [[connected, inUse].filter(Boolean).join(" · "), near ? countText(ctx, busiest[1] >= s.linkStreams.limit ? "proxyFullTip" : "proxyInUseTip", busiest[1], linkName(busiest[0])) : ""]
      .filter(Boolean).join(". ");
    setTip(passthroughUse, tip !== "");
    if (tip) {
      passthroughUse.dataset.tip = tip;
      passthroughUse.tabIndex = 0;
    } else {
      delete passthroughUse.dataset.tip;
      passthroughUse.removeAttribute("tabindex");
    }
    setCollapse(streamsWrap, s.running);
    // Three devices fit in the row. The rest are behind a count that opens every device in its own window.
    const shown = links.slice(0, 3).map(([id, streams]) => `${linkName(id)}: ${streams}`);
    const rest = links.length - shown.length;
    const note = links.length === 0 ? ctx.host.translate("linkStreamsNone") : shown.join(" · ");
    if (streamsNote.textContent !== note) streamsNote.textContent = note;
    streamsNote.toggleAttribute("data-warning", near);
    setHidden(streamsMore, rest <= 0);
    if (rest > 0) streamsMore.textContent = countText(ctx, "linkStreamsMore", rest);
    const everyLink = links.map(([id, streams]) => [linkName(id), streams] as const);
    const key = JSON.stringify(everyLink);
    if (linksList.dataset.key !== key) {
      linksList.dataset.key = key;
      linksList.replaceChildren(...everyLink.map(([name, streams]) =>
        h("li", { class: "proxy-log-entry" }, h("span", { class: "proxy-log-target" }, name), h("span", {}, String(streams)))));
    }
    linksNote.textContent = countText(ctx, "linkStreamsTip", total);
    if (rest <= 0) linksDialog.close(false);
    const value = String(total);
    if (streamsTotal.textContent !== value) streamsTotal.textContent = value;
    streamsInfo.dataset.tip = countText(ctx, "linkStreamsTip", total);
    streamsInfo.setAttribute("aria-label", streamsInfo.dataset.tip);
  }

  function logItem(row: LogRow): HTMLElement {
    const language = document.documentElement.lang;
    if (row.kind === "provider") {
      // A provider request shows where it went and how big it was, never what it said.
      const { entry } = row;
      const ok = entry.status > 0 && entry.status < 400;
      const server = ctx.providers.servers().find(candidate => candidate.id === entry.server)?.name ?? entry.server;
      return h("li", { class: "proxy-log-entry", "data-outcome": ok ? "ok" : "error" },
        h("time", {}, formatMoment(entry.time, language)),
        h("span", { class: "proxy-log-target" }, server),
        h("span", { class: "proxy-log-target" }, formatBytes(entry.bytesIn + entry.bytesOut, language)),
        h("span", { class: "proxy-log-outcome" },
          ok ? ctx.host.translate("logAnswered") : ctx.host.translate("logStatus").replace("{status}", String(entry.status))));
    }
    const { entry } = row;
    // A connection that could not get through another device says why, in plain words and its code.
    const why = entry.reason ? `${ctx.host.translate(reasonWords(entry.reason))} (${entry.reason})` : undefined;
    return h("li", { class: "proxy-log-entry", "data-outcome": entry.outcome },
      h("time", {}, formatMoment(entry.time, language)),
      h("span", {}, entry.peer),
      h("span", { class: "proxy-log-target" }, entry.target || "—"),
      why
        ? tip({ class: "proxy-log-outcome", text: why, attributes: { tabindex: "0", "aria-label": `${ctx.host.translate(logOutcomes[entry.outcome])}. ${why}` } }, ctx.host.translate(logOutcomes[entry.outcome]))
        : h("span", { class: "proxy-log-outcome" }, ctx.host.translate(logOutcomes[entry.outcome])));
  }

  /** The requests of the Pass-through and of the provider servers, newest first. */
  function logRows(): LogRow[] {
    return [
      ...s.log.map((entry): LogRow => ({ kind: "proxy", entry })),
      ...ctx.providers.log().map((entry): LogRow => ({ kind: "provider", entry })),
    ].sort((a, b) => b.entry.time - a.entry.time);
  }

  /** The Pass-through, a provider server, or the proxy of a desktop app's launch runs, so requests can arrive. */
  function serving(): boolean {
    return s.running || ctx.providers.anyOn() || s.log.length > 0;
  }

  /**
   * The list of the window as plain text, one request to a line: when, who, where, and how it ended. It holds what the
   * window shows and nothing else, for pasting somewhere to look at it.
   */
  function logText(): string {
    return logRows().map(row => {
      const when = new Date(row.entry.time * 1000).toISOString();
      if (row.kind === "provider") {
        const { entry } = row;
        return [when, entry.server, `${entry.bytesIn + entry.bytesOut} B`, String(entry.status)].join("\t");
      }
      const { entry } = row;
      return [when, entry.peer, entry.target || "-", entry.outcome, entry.reason ?? ""].join("\t").trimEnd();
    }).join("\n");
  }

  /** The window over the view lists the requests, which a row cannot hold. */
  function renderWindow(): void {
    const rows = logRows();
    const count = !serving() ? "" : ctx.host.translate(rows.length === 1 ? "proxyLogCountOne" : "proxyLogCount").replace("{count}", String(rows.length));
    // The button names the requests; its tip adds how many there are.
    const words = ctx.host.translate("proxyLogShow");
    logTip.dataset.tip = s.locked ?? (count ? `${words} · ${count}` : words);
    logToggle.disabled = s.locked !== undefined;
    // Keep request targets and peers inside the explicit log window. The summary only shows service and outcome.
    if (s.locked === undefined && !desktop.remote) {
      const t = ctx.host.translate;
      const latest = rows.slice(0, 3).map(({ kind, entry }) => {
        const service = kind === "provider"
          ? ctx.providers.servers().find(server => server.id === entry.server)?.name ?? t("aiProvidersTab")
          : t("proxyPassThrough");
        const outcome = kind === "proxy" ? t(logOutcomes[entry.outcome])
          : entry.status > 0 && entry.status < 400 ? t("logAnswered") : t("logStatus").replace("{status}", String(entry.status));
        return [formatMoment(entry.time, document.documentElement.lang), service, outcome];
      });
      const empty = t(serving() ? "aiNoActivity" : "proxyLogOff");
      sync(ctx, "recent-activity", [latest, empty], () => {
        recent.replaceChildren(...latest.map(([when, service, outcome]) =>
          h("li", {}, h("time", {}, when), h("span", { class: "proxy-log-target", title: service }, service), h("span", {}, outcome))));
        if (!latest.length) recent.append(h("li", { class: "setting-note" }, empty));
      });
    } else recent.replaceChildren();
    if (!s.logOpen) return;
    windowTitle.textContent = ctx.host.translate("proxyLog");
    logWindowCount.textContent = count;
    logCopyMade.setLabel(ctx.host.translate("proxyLogCopy"));
    logCopy.disabled = rows.length === 0;
    windowNote.textContent = ctx.host.translate("proxyLogNote");
    setHidden(windowNote, false);
    setHidden(logHead, rows.length === 0);
    sync(ctx, "window", [serving(), rows, ctx.host.translate("logOk")], () => {
      logList.dataset.mode = "log";
      if (rows.length === 0) {
        logList.replaceChildren(h("li", { class: "setting-note" }, ctx.host.translate(serving() ? "proxyLogEmpty" : "proxyLogOff")));
        return;
      }
      logList.replaceChildren(...rows.map(logItem));
    });
  }

  // Keep the switches in place during status updates, including while a request is pending.
  function renderProviders(): void {
    const t = ctx.host.translate;
    const servers = ctx.providers.servers();
    setText(manage, t(servers.length ? "aiManageProviders" : "providerAddButton"));
    manage.disabled = !s.enabled || !!ctx.host.providerLockTip?.();
    sync(ctx, "provider-switches", [servers.map(({ id, name, icon }) => [id, name, icon]), t("aiNoProviders")], () => {
      providerRows.replaceChildren(...servers.map(({ id, name, icon }) => {
        const toggle = switchControl({ attributes: { "aria-label": name } });
        toggle.input.addEventListener("change", () => ctx.providers.toggle(id));
        return settingRow({ icon: anyIcon(icon), label: tip({ class: "name-tip", text: name }, h("strong", {}, name)),
          control: [h("span", { class: "setting-note" }), toggle.root] });
      }));
      if (!servers.length) providerRows.append(h("p", { class: "setting-note" }, t("aiNoProviders")));
    });
    servers.forEach((server, index) => {
      const row = providerRows.children[index];
      const input = row.querySelector("input")!;
      const reason = ctx.providers.powerBlocked(server);
      const error = server.error ? errorKey(server.error, "providerStartFailed") : reason;
      const note = row.querySelector<HTMLElement>(".setting-note")!;
      note.toggleAttribute("data-warning", !!error);
      fadeText(note, error ? t(error) : server.on ? sharedText(ctx, s.shareCounts.providers[server.id] ?? s.pairedDevices.length) || t("providerOn") : t("off"));
      input.checked = server.on;
      input.disabled = !s.enabled || !!ctx.host.providerLockTip?.() || ctx.providers.busy(server.id) || !!reason;
    });
  }

  function renderDevices(): void {
    const t = ctx.host.translate;
    const devices = s.pairedDevices.filter(device => device.refusal == null);
    sync(ctx, "sharing-devices", [devices.map(({ id, kind, name }) => [id, kind, name]), s.devicesLoaded, t("tabWho")], () => {
      deviceRows.replaceChildren(...devices.map(device => {
        const label = tip({ class: "name-tip", text: device.name }, h("strong", {}, device.name));
        const link = textLink({
          label: t("tabWho"),
          attributes: { "aria-label": t("tabWho") + " · " + device.name },
          onClick: () => ctx.host.openDeviceShare(device.id),
        });
        return settingRow({
          icon: device.kind === "desktop" ? "monitor" : "laptop", label,
          note: h("span", { class: "setting-note" }), control: link,
        });
      }));
      if (!devices.length) deviceRows.append(h("p", { class: "setting-note" }, t(s.devicesLoaded ? "aiNoDevices" : "deviceChecking")));
    });
    devices.forEach((device, index) => {
      const row = deviceRows.children[index];
      const count = s.running ? s.linkStreams.devices[device.id] ?? 0 : 0;
      const online = count > 0 || (s.deviceOnline.get(device.id) ?? device.online);
      const note = row.querySelector<HTMLElement>(".setting-note")!;
      note.toggleAttribute("data-online", online === true);
      const status = t(online == null ? "deviceChecking" : online ? "deviceOnline" : "deviceOffline");
      fadeText(note, count ? status + " · " + countText(ctx, "proxyInUse", count) : status);
      setHidden(row.querySelector("button")!, !online);
    });
  }

  /** The rows of the Pass-through that say what it shares, and the card that sums them up. */
  function renderServer(): void {
    const t = ctx.host.translate;
    const none = s.devicesLoaded && s.pairedDevices.length === 0;
    // Sharing is on by default, so with no device yet the switch shows on and waits for one.
    internet.checked = s.internetPending ?? (none || s.shareCounts.passThrough > 0);
    internet.disabled = s.locked !== undefined || !s.devicesLoaded || none;
    internetNote.textContent = t(none ? "internetAccessNoMac" : "internetAccessNote");
    if (s.locked) internetTip.dataset.tip = s.locked;
    else delete internetTip.dataset.tip;
    remotePower.checked = s.settings!.remotePower;
    remotePower.disabled = s.locked !== undefined;
    remotePowerNote.textContent = t(s.settings!.remotePower ? "remotePowerAllowed" : "remotePowerKept");
    if (s.locked) remotePowerTip.dataset.tip = s.locked;
    else delete remotePowerTip.dataset.tip;
    const shared = sharedText(ctx, s.shareCounts.passThrough);
    if (passthroughShared.textContent !== shared) passthroughShared.textContent = shared;
    const local = s.locked === undefined && !desktop.remote;
    setHidden(overview, !local);
    setHidden(providerSummary, !local);
    if (local) {
      renderProviders();
      renderDevices();
    }
    // With no server anywhere, the Client view says how to get one.
    const empty = s.locked === undefined && s.devicesLoaded && s.hubsLoaded && ctx.providers.loaded() && ctx.providers.servers().length === 0
      && s.pairedDevices.length === 0
      && !s.hubShares.some(hub => hub.shares.passThrough || hub.shares.providers.length > 0);
    setCollapse(emptyBanner, empty);
  }

  function setLogOpen(open: boolean): void {
    if (s.logOpen === open) return;
    const previous = s.windowTrigger;
    s.logOpen = open;
    s.windowTrigger = open ? logToggle : undefined;
    if (open) logDialog.open();
    else logDialog.close(false);
    logToggle.setAttribute("aria-expanded", String(open));
    ctx.calls.render();
    if (open) logClose.focus();
    else if (!ctx.view.hidden && previous?.isConnected) previous.focus();
  }

  internet.addEventListener("change", () => {
    // The switch keeps the choice while each device saves it, so a render in between does not undo it.
    const on = internet.checked;
    s.internetPending = on;
    void shareWithAll(ctx, share => ({ ...share, noPassThrough: !on })).then(() => {
      s.internetPending = undefined;
      ctx.calls.render();
    });
  });
  remotePower.addEventListener("change", () => ctx.host.update(current => ({ ...current, remotePower: remotePower.checked })));
  // The banner opens the same picker as Add a provider.
  element("proxy-empty-add").addEventListener("click", () => {
    showProviders();
    ctx.providers.openPicker(providerAdd);
  });
  providerAdd.addEventListener("click", () => ctx.providers.openPicker(providerAdd));
  // Pairing starts in Devices, in its Add device window.
  element("proxy-empty-pair").addEventListener("click", () => {
    document.querySelector<HTMLButtonElement>('[data-view="devices"]')?.click();
    requestAnimationFrame(() => document.getElementById("add-device")?.click());
  });
  logToggle.addEventListener("click", () => setLogOpen(true));
  streamsMore.addEventListener("click", () => linksDialog.open(streamsMore, element("proxy-links-close")));

  return {
    providerAdd,
    providerAddTip,
    setLogOpen,
    /** The rows of Share, the connections of the Pass-through, and the requests window, for the state that shows now. */
    render(): void {
      renderServer();
      renderConnected();
      renderWindow();
    },
  };
}
