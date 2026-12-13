import { desktop, type ProxyLogEntry } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { messages, type Message } from "../i18n/messages";
import { fadeText, setHidden } from "../ui/motion";
import { formatMoment } from "../ui/time";
import { actionButton, copyButton, setTip, settingRow, switchControl, textLink, tip } from "../ui/ui";
import { setCollapse, h, icon, setText } from "../ui/dom";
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
  const manageLabel = h("span");
  const manage = actionButton({ label: manageLabel, trailing: "chevron-right", onClick: () => {
    showProviders();
    if (!ctx.providers.servers().length) ctx.providers.openPicker(providerAdd);
    else element("proxy-role-host").querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  } });
  element("proxy-manage-providers").append(manage);
  const recent = element("proxy-recent-activity");
  const history = element<HTMLButtonElement>("proxy-history");
  const activity = new Map<string, HTMLElement>();
  const noActivity = h("li", { class: "setting-note" });
  let selectedService: string | undefined;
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
  const logItems = new Map<string, HTMLElement>();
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
  const serviceKey = (row: LogRow) => row.kind === "proxy" ? "proxy" : "provider:" + row.entry.server;
  function serviceName(key: string): string {
    return key === "proxy" ? ctx.host.translate("proxyPassThrough")
      : ctx.providers.servers().find(server => "provider:" + server.id === key)?.name ?? ctx.host.translate("aiProvidersTab");
  }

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
    return logRows().filter(matchesService).map(row => {
      const when = new Date(row.entry.time * 1000).toISOString();
      if (row.kind === "provider") {
        const { entry } = row;
        return [when, entry.server, `${entry.bytesIn + entry.bytesOut} B`, String(entry.status)].join("\t");
      }
      const { entry } = row;
      return [when, entry.peer, entry.target || "-", entry.outcome, entry.reason ?? ""].join("\t").trimEnd();
    }).join("\n");
  }

  function matchesService(row: LogRow): boolean {
    return selectedService === undefined || serviceKey(row) === selectedService;
  }

  /** Keep a service in its original position even when another request arrives. */
  function renderActivity(rows: LogRow[]): void {
    const t = ctx.host.translate;
    const groups = new Map<string, { total: number; issues: number }>();
    for (const row of rows) {
      const key = serviceKey(row);
      const group = groups.get(key) ?? { total: 0, issues: 0 };
      group.total++;
      if (row.kind === "proxy" ? row.entry.outcome !== "ok" : row.entry.status <= 0 || row.entry.status >= 400) group.issues++;
      groups.set(key, group);
    }
    for (const [key, item] of activity) {
      if (groups.has(key)) continue;
      if (item.contains(document.activeElement)) history.focus({ preventScroll: true });
      item.remove();
      activity.delete(key);
    }
    if (!groups.size) {
      setText(noActivity, t(serving() ? "aiNoActivity" : "proxyLogOff"));
      if (!noActivity.isConnected) recent.append(noActivity);
      return;
    }
    noActivity.remove();
    for (const [key, { total, issues }] of groups) {
      let item = activity.get(key);
      if (!item) {
        const button = settingRow({
          as: "button", icon: key === "proxy" ? "globe" : "server",
          label: h("strong", { class: "proxy-log-target" }), note: h("span", { class: "setting-note" }),
          control: [h("span", { class: "activity-result" }), icon("chevron-right")],
          attributes: { "aria-haspopup": "dialog", "aria-controls": "proxy-log-window" },
        });
        button.addEventListener("click", () => setLogOpen(true, button, key));
        item = h("li", {}, button);
        activity.set(key, item);
        recent.append(item);
        ctx.host.refreshIcons();
      }
      const label = item.querySelector("strong")!;
      setText(label, serviceName(key));
      label.title = label.textContent;
      setText(item.querySelector(".setting-note")!, t(total === 1 ? "aiRequestOne" : "aiRequests").replace("{count}", String(total)));
      const result = item.querySelector<HTMLElement>(".activity-result")!;
      result.toggleAttribute("data-warning", issues > 0);
      setText(result, t(!issues ? "aiNoIssues" : issues === 1 ? "aiIssueOne" : "aiIssues").replace("{count}", String(issues)));
    }
  }

  function renderWindow(): void {
    const all = logRows();
    const t = ctx.host.translate;
    const count = (n: number) => t(n === 1 ? "proxyLogCountOne" : "proxyLogCount").replace("{count}", String(n));
    const words = t("proxyLogShow");
    logTip.dataset.tip = s.locked ?? (serving() ? `${words} · ${count(all.length)}` : words);
    logToggle.disabled = s.locked !== undefined;
    if (s.locked === undefined && !desktop.remote) renderActivity(all);
    else {
      activity.clear();
      recent.replaceChildren();
    }
    if (!s.logOpen) return;
    if (s.locked !== undefined) {
      setLogOpen(false);
      return;
    }
    const rows = all.filter(matchesService);
    setText(windowTitle, selectedService === undefined ? t("proxyLog") : serviceName(selectedService));
    setText(logWindowCount, count(rows.length));
    logCopyMade.setLabel(ctx.host.translate("proxyLogCopy"));
    logCopy.disabled = rows.length === 0;
    setText(windowNote, t("proxyLogNote"));
    setHidden(windowNote, false);
    setHidden(logHead, rows.length === 0);
    sync(ctx, "window", [serving(), rows, t("logOk"), ctx.providers.servers().map(server => server.name)], () => {
      logList.dataset.mode = "log";
      if (rows.length === 0) {
        logItems.clear();
        logList.replaceChildren(h("li", { class: "setting-note" }, ctx.host.translate(serving() ? "proxyLogEmpty" : "proxyLogOff")));
        return;
      }
      // Reuse existing entries. Keep the first visible request still while reading older ones.
      if (!logItems.size) logList.replaceChildren();
      const top = logList.getBoundingClientRect().top;
      const anchor = logList.scrollTop > 0
        ? Array.from(logList.children).find(item => item.getBoundingClientRect().bottom > top) : undefined;
      const offset = anchor?.getBoundingClientRect().top;
      const keep = new Set<string>();
      rows.forEach((row, index) => {
        const key = JSON.stringify([t("logOk"), row.kind === "provider" && serviceName(serviceKey(row)), row]);
        keep.add(key);
        const item = logItems.get(key) ?? logItem(row);
        logItems.set(key, item);
        const at = logList.children[index];
        if (at !== item) logList.insertBefore(item, at ?? null);
      });
      for (const [key, item] of logItems) {
        if (keep.has(key)) continue;
        item.remove();
        logItems.delete(key);
      }
      if (anchor?.isConnected && offset !== undefined) logList.scrollTop += anchor.getBoundingClientRect().top - offset;
    });
  }

  // Keep the switches in place during status updates, including while a request is pending.
  function renderProviders(): void {
    const t = ctx.host.translate;
    const servers = ctx.providers.servers();
    setText(manageLabel, t(servers.length ? "aiManageProviders" : "providerAddButton"));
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
        const row = settingRow({
          as: "button", icon: device.kind === "desktop" ? "monitor" : "laptop", label,
          note: h("span", { class: "setting-note" }),
          control: h("span", { class: "device-permissions" }, icon("shield"), t("tabWho"), icon("chevron-right")),
        }) as HTMLButtonElement;
        row.addEventListener("click", () => ctx.host.openDeviceShare(device.id));
        return row;
      }));
      if (!devices.length) deviceRows.append(h("p", { class: "setting-note" }, t(s.devicesLoaded ? "aiNoDevices" : "deviceChecking")));
    });
    devices.forEach((device, index) => {
      const row = deviceRows.children[index] as HTMLButtonElement;
      const count = s.running ? s.linkStreams.devices[device.id] ?? 0 : 0;
      const online = count > 0 || (s.deviceOnline.get(device.id) ?? device.online);
      const note = row.querySelector<HTMLElement>(".setting-note")!;
      note.toggleAttribute("data-online", online === true);
      const status = t(online == null ? "deviceChecking" : online ? "deviceOnline" : "deviceOffline");
      setText(note, count ? status + " · " + countText(ctx, "proxyInUse", count) : status);
      row.disabled = !online;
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

  function setLogOpen(open: boolean, trigger: HTMLElement = logToggle, service?: string): void {
    if (s.logOpen === open) return;
    const previous = s.windowTrigger;
    if (open && s.locked !== undefined) return;
    s.logOpen = open;
    selectedService = service;
    s.windowTrigger = open ? trigger : undefined;
    if (open) logDialog.open();
    else {
      logDialog.close(false);
      logItems.clear();
      delete s.signatures.window;
    }
    logToggle.setAttribute("aria-expanded", String(open));
    ctx.calls.render();
    if (open) {
      logList.scrollTop = 0;
      logClose.focus();
    } else if (!ctx.view.hidden) (previous?.isConnected ? previous : overview.hidden ? logToggle : history).focus();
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
  history.addEventListener("click", () => setLogOpen(true, history));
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
