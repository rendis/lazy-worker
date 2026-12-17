import {
  type ClientRoute, type DeviceKind, type ProviderServerState, type ProxyApp, type SharedProviderServer,
} from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { flowText, setHidden } from "../ui/motion";
import { iconButton, powerButton, tip } from "../ui/ui";
import { anyIcon, enter, leave } from "../ui/cards";
import { collapse, h, icon, setCollapse } from "../ui/dom";
import type { ProxyContext } from "./proxy-context";
import { appIcon, routeKey } from "./proxy-model";
import { checkTls, deviceName, dropTls, hubPlace, onlineOf, passThroughKey, setRemotePassThrough, setRemotePower, sharedOf, tlsView } from "./proxy-devices";
import { providerOff, sharedOff } from "./proxy-rules";

// The route list of a client tool: one radio for each place its requests can leave from, grouped by the computer that
// serves it. A card keeps its list and the shared route window takes it in while that card picks.

/** The short words a route option shows for why a provider cannot answer a tool. */
const providerOffHints: Partial<Record<Message, Message>> = {
  providerNeedsCode: "providerOnlyCode", providerNoClaudeCode: "routeNoClaude", providerNoCodex: "routeNoCodex",
  openNeedsKey: "routeNoKey",
};
/** The short word for why a provider cannot answer an app. A desktop app that needs a provider's command-line tool names its own: Claude Code or Codex Code. */
function reasonHint(app: ProxyApp, reason: Message): Message {
  return reason === "providerNeedsCode" ? (app.id.startsWith("codex") ? "providerOnlyCodexCode" : "providerOnlyCode") : providerOffHints[reason] ?? reason;
}
const deviceIcons: Record<DeviceKind, string> = { laptop: "laptop", desktop: "monitor" };

function withClass(node: HTMLElement, name: string): HTMLElement {
  node.classList.add(name);
  return node;
}

/**
 * The options of one computer under a heading with its icon and an online dot. Paired devices will use it too:
 * an offline group dims its options and says they are not available.
 */
function routeGroup(ctx: ProxyContext, iconName: string, place: string) {
  const s = ctx.state;
  const name = h("span", { class: "route-name", id: `proxy-route-group-${place}-${++s.routeGroups}` });
  const dot = h("span", { class: "route-dot", "aria-hidden": "true" });
  const options = h("div", { class: "route-options" });
  const heading = tip({ as: "div", class: "route-heading" }, icon(iconName), dot, name);
  // A long device name ends in an ellipsis, and the tip then shows the whole heading.
  heading.addEventListener("pointerenter", () => {
    if (name.scrollWidth > name.clientWidth) heading.dataset.tip = name.textContent ?? "";
    else delete heading.dataset.tip;
  });
  const root = h("div", { class: "route-group", role: "group", "data-place": place, "aria-labelledby": name.id },
    heading, options);
  return {
    root,
    options,
    /**
     * `online` is unknown while a check runs, and `sayOnline: false` keeps it to the dot, as for this Mac.
     * `available: false` turns the options off, as for an offline device.
     */
    set({ title, online, sayOnline = true, available = true }: {
      title: string; online?: boolean; sayOnline?: boolean; available?: boolean;
    }): void {
      name.textContent = online === undefined || !sayOnline ? title
        : `${title} · ${ctx.host.translate(online ? "routeOnline" : "routeOffline")}`;
      if (online === undefined) delete dot.dataset.online;
      else dot.dataset.online = String(online);
      root.toggleAttribute("data-unavailable", !available);
    },
  };
}

/** One radio of the route list: its mark, a bold title, and a gray hint at the end. */
function routeOption(app: ProxyApp, key: string, mark: HTMLElement, power?: HTMLElement): RouteRow {
  const input = h("input", { type: "radio", name: `proxy-route-${app.id}`, value: key, "data-action": "route", "data-app": app.id });
  const title = h("strong", { class: "route-title" });
  const hint = h("span", { class: "setting-note route-hint" });
  const label = h("label", { class: "route-option" }, input, withClass(mark, "route-mark"), title, hint);
  const rowNote = h("p", { class: "setting-note route-row-note", role: "status" });
  const rowNoteWrap = collapse(rowNote).root;
  const root = h("div", { class: "route-item" }, h("div", { class: "route-line" }, label, power), rowNoteWrap);
  return {
    root,
    update({ title: text, hint: note, checked, disabled, tip, warning = false, note: rowText }) {
      title.textContent = text;
      flowText(hint, note);
      hint.toggleAttribute("data-warning", warning);
      input.checked = checked;
      input.disabled = disabled;
      input.setAttribute("aria-description", note);
      label.toggleAttribute("data-disabled", disabled && !checked);
      label.classList.toggle("reason", tip !== undefined);
      if (tip) label.dataset.tip = tip;
      else delete label.dataset.tip;
      // The line keeps its last text while it closes.
      if (rowText) rowNote.textContent = rowText;
      setCollapse(rowNoteWrap, rowText !== undefined);
    },
  };
}

/** The power button of a provider server in the route list. The wrapper holds its tip, which says why it is off. */
function routePower() {
  // While a change runs, a spinner takes the place of the power mark.
  const button = powerButton({ size: "route", busy: true });
  const root = tip({ class: "route-power-tip" }, button);
  return {
    root,
    button,
    set({ on, busy, disabled, label, tip }: { on: boolean; busy: boolean; disabled: boolean; label: string; tip?: string }): void {
      button.setAttribute("aria-checked", String(on));
      button.setAttribute("aria-busy", String(busy));
      button.disabled = disabled;
      button.setAttribute("aria-label", label);
      root.dataset.tip = tip ?? label;
    },
  };
}

/** `note` is a line under the option, such as a wait for another device. */
type RouteState = {
  title: string; hint: string; checked: boolean; disabled: boolean; tip?: string; warning?: boolean; note?: string;
};
type RouteRow = { root: HTMLElement; update(state: RouteState): void };

/** The route list of one client tool, with the way to bring it up to date for the route that is chosen. */
export function createRouteList(ctx: ProxyContext, app: ProxyApp) {
  const s = ctx.state;
  const t = ctx.host.translate;
  const planRow = routeOption(app, "plan", appIcon(app));
  const here = routeGroup(ctx, "laptop", "here");
  const hereWrap = collapse(here.root).root;
  const providerRows = new Map<string, { signature: string; row: PowerRow }>();
  // Each device this Mac controls heads its own group: its Pass-through, then its provider servers.
  const deviceBox = h("div", { class: "route-devices" });
  type DeviceGroup = {
    signature: string; group: ReturnType<typeof routeGroup>; none: HTMLElement; noneWrap: HTMLElement;
    plan: PassThroughRow; rows: Map<string, { signature: string; row: PowerRow }>;
  };
  const deviceGroups = new Map<string, DeviceGroup>();
  // Each hub that shares with this Mac heads a group of its own, under the devices. It has no power button: only the hub changes it.
  const hubBox = h("div", { class: "route-devices" });
  type HubGroup = {
    group: ReturnType<typeof routeGroup>; plan?: PassThroughRow; rows: Map<string, { signature: string; row: RouteRow }>;
    none: HTMLElement; noneWrap: HTMLElement;
  };
  const hubGroups = new Map<string, HubGroup>();
  const routeList = h("div", { class: "route-list", role: "radiogroup", "aria-label": app.name },
    planRow.root, hereWrap, deviceBox, hubBox);

  type PowerRow = RouteRow & { power: ReturnType<typeof routePower> };
  type PassThroughRow = PowerRow & { setTls(view: ReturnType<typeof tlsView>): void };

  /** A provider server of this Mac, with the power of its gateway. */
  function providerRow(server: ProviderServerState): PowerRow {
    const power = routePower();
    power.button.addEventListener("click", () => ctx.providers.toggle(server.id));
    return { ...routeOption(app, routeKey({ kind: "provider", server: server.id }), anyIcon(server.icon), power.root), power };
  }

  /** A provider server of another device, with the power of its gateway there. Its key stays there. */
  function sharedRow(device: string, server: SharedProviderServer): PowerRow {
    const route: ClientRoute = { kind: "deviceProvider", device, server: server.id };
    const power = routePower();
    power.button.addEventListener("click", () => {
      const latest = sharedOf(ctx, route);
      if (latest) void setRemotePower(ctx, device, latest);
    });
    return { ...routeOption(app, routeKey(route), anyIcon(server.icon), power.root), power };
  }

  /** The Pass-through of another device, with the power of that Pass-through there. */
  function passThroughRow(device: string, hub = false): PassThroughRow {
    const power = routePower();
    power.button.addEventListener("click", () => {
      const shared = s.sharedCache.get(device);
      if (shared && shared !== "failed") void setRemotePassThrough(ctx, device, shared.passThrough);
    });
    // The check of a hub's Pass-through is kept under `hub:<id>`.
    const checkKey = hub ? `hub:${device}` : device;
    // Whether the network there inspects encrypted traffic: a quiet mark, and Test again when it does or is unknown.
    const tls = tip({ class: "route-tls", attributes: { role: "img", "data-state": "none" } }, icon("loader-circle"), icon("shield-check"), icon("triangle-alert"), icon("circle-help"));
    const againControl = iconButton({ icon: "rotate-ccw", label: t("tlsTestAgain"), class: "route-tls-again" });
    againControl.root.classList.add("route-tls-again-tip");
    againControl.button.addEventListener("click", () => void checkTls(ctx, checkKey, true));
    // Only the hub turns what it shares on or off, so its option has no power button.
    const end = h("span", { class: "route-end" }, tls, againControl.root, ...hub ? [] : [power.root]);
    // The mark of the Pass-through server, as its card shows it, not the mark of the tool.
    const row = routeOption(app, routeKey(hub ? { kind: "hubPassThrough", hub: device } : { kind: "devicePlan", device }), icon("server"), end);
    return {
      ...row, power,
      setTls({ state, text }: ReturnType<typeof tlsView>): void {
        tls.dataset.state = state;
        end.dataset.tls = state;
        if (text) {
          tls.dataset.tip = text;
          tls.setAttribute("aria-label", text);
          tls.tabIndex = 0;
        } else {
          delete tls.dataset.tip;
          tls.removeAttribute("aria-label");
          tls.tabIndex = -1;
        }
        tls.setAttribute("aria-hidden", String(!text));
        const offered = state === "inspected" || state === "unchecked";
        againControl.button.disabled = !offered;
        againControl.button.tabIndex = offered ? 0 : -1;
      },
    };
  }

  /** The words of a power button: what a press does, with the name of the server. */
  function powerLabel(on: boolean, name: string): string {
    return t(on ? "routePowerOff" : "routePowerOn").replace("{name}", () => name);
  }

  /** Keeps each device group and each of its options in place, so a new one opens and a removed one closes. */
  function renderDeviceGroups(current: ProxyApp, selected: string, off: boolean): void {
    const list = s.locked === undefined ? s.pairedDevices : [];
    const first = deviceGroups.size === 0;
    let built = false;
    for (const device of list) {
      const signature = JSON.stringify([device.kind]);
      let entry = deviceGroups.get(device.id);
      if (entry?.signature !== signature) {
        const group = routeGroup(ctx, deviceIcons[device.kind] ?? "monitor", "device");
        const none = h("p", { class: "setting-note route-empty" });
        const noneWrap = collapse(none).root;
        const plan = passThroughRow(device.id);
        group.options.append(plan.root, noneWrap);
        if (entry) entry.group.root.replaceWith(group.root);
        else if (!first) enter(group.root);
        entry = { signature, group, none, noneWrap, plan, rows: new Map() };
        deviceGroups.set(device.id, entry);
        built = true;
      }
      const online = onlineOf(ctx, device.id);
      const cached = s.sharedCache.get(device.id);
      const servers = cached && cached !== "failed" ? cached.servers : [];
      // Choosing an option here sends the traffic out from that Mac, over SSH that this Mac opens.
      entry.group.set({ title: t("routeDeviceGroup").replace("{device}", () => device.name), online, available: online !== false });
      for (const server of servers) {
        const rowSignature = JSON.stringify([server.name, server.icon]);
        const known = entry.rows.get(server.id);
        if (known?.signature === rowSignature) continue;
        const row = sharedRow(device.id, server);
        if (known) known.row.root.replaceWith(row.root);
        else if (entry.rows.size > 0 || !first) enter(row.root);
        entry.rows.set(server.id, { signature: rowSignature, row });
        built = true;
      }
      for (const [id, known] of entry.rows) {
        if (servers.some(server => server.id === id)) continue;
        leave(known.row.root);
        entry.rows.delete(id);
      }
      // The Pass-through comes first, then the servers in their order.
      let previous: Element = entry.plan.root;
      for (const server of servers) {
        const root = entry.rows.get(server.id)!.row.root;
        if (previous.nextElementSibling !== root) previous.after(root);
        previous = root;
      }
      // Control on that device lets this Mac use its Pass-through and its servers. Without it they show, dimmed.
      const control = cached && cached !== "failed" ? cached.control : false;
      // The person there may keep turning them on and off to themselves. Then no power button shows here.
      const remotePower = cached && cached !== "failed" ? cached.remotePower !== false : false;
      const needsControl = t("routeNeedsControl").replace("{device}", () => device.name);
      const offThere = (key: Message) => t(key).replace("{device}", () => device.name);
      const offHint = remotePower ? t("routeOffTurnOn") : offThere("routeOffThere");
      {
        const known = cached !== undefined && cached !== "failed";
        const on = known && cached.passThrough;
        const checked = selected === routeKey({ kind: "devicePlan", device: device.id });
        const usable = online !== false && known && control;
        const pending = `${device.id} ${passThroughKey}`;
        // The check runs while the Pass-through there is on and usable here, and again after it was not.
        if (!usable || !on) dropTls(ctx, device.id);
        else if (!off && !s.tlsChecks.has(device.id)) void checkTls(ctx, device.id, false);
        const tls = tlsView(ctx, device.id);
        const inspected = tls.state === "inspected";
        entry.plan.setTls(tls);
        entry.plan.update({
          title: t("routeChipPassThrough"),
          hint: online === false ? t("routeOfflineShort") : !known ? t("routeChecking") : !control ? t("routeNeedsControlShort")
            : on ? "" : offHint,
          checked,
          disabled: off || !usable || !on,
          tip: off ? undefined : online === false ? t("deviceOfflineTip") : known && !control ? needsControl
            : known && !on ? offThere("passThroughOffOn") : undefined,
          warning: checked && (!usable || !on || inspected),
          // The row stays a choice, and while it is the chosen one it says what that network does.
          note: s.remoteNotes.get(pending) ?? (checked && inspected ? tls.text : undefined),
        });
        const busy = s.remotePending.has(pending);
        // A power button shows beside a Pass-through that is off, where the person there allows it.
        setHidden(entry.plan.power.root, !busy && (on || !usable || !remotePower));
        entry.plan.power.set({
          on, busy,
          disabled: off || busy,
          label: t(on ? "passThroughPowerOff" : "passThroughPowerOn").replace("{device}", () => device.name),
          tip: off ? s.locked : undefined,
        });
      }
      for (const server of servers) {
        const route: ClientRoute = { kind: "deviceProvider", device: device.id, server: server.id };
        const reason = online === false || !control ? undefined : sharedOff(ctx, current, server);
        const checked = selected === routeKey(route);
        const pending = `${device.id} ${server.id}`;
        const { row } = entry.rows.get(server.id)!;
        const usable = online !== false && control && reason === undefined;
        const powered = server.on;
        row.update({
          title: server.name,
          hint: online === false ? t("routeOfflineShort") : !control ? t("routeNeedsControlShort")
            : reason ? t(reasonHint(current, reason)) : powered ? "" : offHint,
          checked,
          disabled: off || !usable || !powered,
          tip: off ? undefined : online === false ? t("deviceOfflineTip") : !control ? needsControl
            : reason ? t(reasonHint(current, reason)) : powered ? undefined : offThere("providerOffOn"),
          warning: checked && (!usable || !powered),
          note: s.remoteNotes.get(pending),
        });
        const busy = s.remotePending.has(pending);
        setHidden(row.power.root, !busy && (powered || online === false || !control || !remotePower));
        row.power.set({
          on: server.on, busy,
          disabled: off || busy,
          label: powerLabel(server.on, server.name),
          tip: off ? s.locked : undefined,
        });
      }
      // A gray line says why a device offers nothing. It keeps its last text while it closes.
      const empty: Message | undefined = cached === "failed" ? "routeSharedFailed"
        : !cached && online === false ? "routeNotAvailable" : undefined;
      if (empty) entry.none.textContent = t(empty);
      setCollapse(entry.noneWrap, empty !== undefined);
    }
    for (const [id, entry] of deviceGroups) {
      if (list.some(device => device.id === id)) continue;
      leave(entry.group.root);
      deviceGroups.delete(id);
    }
    let previous: Element | undefined;
    for (const device of list) {
      const root = deviceGroups.get(device.id)!.group.root;
      if (previous ? previous.nextElementSibling !== root : deviceBox.firstElementChild !== root) {
        if (previous) previous.after(root);
        else deviceBox.prepend(root);
      }
      previous = root;
    }
    if (built) ctx.host.refreshIcons();
  }

  /**
   * Keeps each hub's group and its options in place. A hub chooses what it shares, so an option is only a choice:
   * it shows dimmed, with its reason, while the hub has it off or no free connection waits for this Mac.
   */
  function renderHubGroups(current: ProxyApp, selected: string, off: boolean): void {
    const list = s.locked === undefined ? s.hubShares : [];
    const first = hubGroups.size === 0;
    let built = false;
    for (const hub of list) {
      const sharesAny = hub.shares.passThrough || hub.shares.providers.length > 0 || (hub.shares.bridged?.length ?? 0) > 0;
      // A hub that shares nothing shows no group, unless the saved route still names it.
      const route = current.route;
      const keep = sharesAny || (route.kind === "hubPassThrough" || route.kind === "hubProvider") && route.hub === hub.hub;
      let entry = hubGroups.get(hub.hub);
      if (!keep) {
        if (entry) {
          leave(entry.group.root);
          hubGroups.delete(hub.hub);
        }
        continue;
      }
      if (!entry) {
        const group = routeGroup(ctx, "share-2", "hub");
        const none = h("p", { class: "setting-note route-empty" });
        const noneWrap = collapse(none).root;
        group.options.append(noneWrap);
        entry = { group, rows: new Map(), none, noneWrap };
        if (!first) enter(entry.group.root);
        hubGroups.set(hub.hub, entry);
        built = true;
      }
      // The dot says whether a link of the hub is up now, as the dot of a paired device says it is online. A link
      // that is down still lets the person choose: the hub opens it again, and a connection waits for it.
      const linked = Object.values(hub.ready).some(Boolean);
      entry.group.set({ title: t("routeHubGroup").replace("{hub}", () => hub.name), online: linked, sayOnline: false });
      const offHub = (key: Message) => t(key).replace("{device}", () => hub.name);
      // The Pass-through that the hub shares comes first.
      if (hub.shares.passThrough && !entry.plan) {
        entry.plan = passThroughRow(hub.hub, true);
        entry.group.options.prepend(entry.plan.root);
        if (!first) enter(entry.plan.root);
        built = true;
      } else if (!hub.shares.passThrough && entry.plan) {
        leave(entry.plan.root);
        entry.plan = undefined;
      }
      if (entry.plan) {
        const key = `hub:${hub.hub}`;
        const checked = selected === routeKey({ kind: "hubPassThrough", hub: hub.hub });
        // Whether a channel waits at this moment never blocks it: a desktop app uses them all at once, the hub opens
        // a new one for each one used, and a connection waits a moment for the next.
        const on = hub.shares.passThroughOn;
        const usable = on;
        // The check runs while the Pass-through there is on, and again after it was not.
        if (!usable) dropTls(ctx, key);
        else if (!off && !s.tlsChecks.has(key)) void checkTls(ctx, key, false);
        const tls = tlsView(ctx, key);
        const inspected = tls.state === "inspected";
        entry.plan.setTls(tls);
        entry.plan.update({
          title: t("routeChipPassThrough"),
          hint: !on ? offHub("routeOffThere") : "",
          checked,
          disabled: off || !usable,
          tip: off ? undefined : !on ? offHub("passThroughOffOn") : undefined,
          warning: checked && (!usable || inspected),
          note: checked && inspected ? tls.text : undefined,
        });
      }
      // The hub's own servers, then what it bridges from the other devices it controls, each with that device's name.
      type Item = { route: ClientRoute; title: string; icon: string; server?: SharedProviderServer; device?: string };
      const items: Item[] = [
        ...hub.shares.providers.map(server => ({ route: { kind: "hubProvider", hub: hub.hub, server: server.id } as ClientRoute, title: server.name, icon: server.icon, server })),
        ...(hub.shares.bridged ?? []).flatMap(device => [
          ...device.passThrough ? [{ route: { kind: "hubPassThrough", hub: hub.hub, via: device.device } as ClientRoute, title: t("routeChipPassThrough"), icon: "server", device: device.name }] : [],
          ...device.providers.map(server => ({
            route: { kind: "hubProvider", hub: hub.hub, server: server.id, via: device.device } as ClientRoute, title: server.name, icon: server.icon, server, device: device.name,
          })),
        ]),
      ];
      const keyOf = (item: Item) => routeKey(item.route);
      for (const item of items) {
        const rowSignature = JSON.stringify([item.title, item.icon, item.device]);
        const known = entry.rows.get(keyOf(item));
        if (known?.signature === rowSignature) continue;
        // Its models and its key stay on the hub, or on the device it bridges. The names it sent are set as text.
        const row = routeOption(app, keyOf(item), anyIcon(item.icon));
        if (known) known.row.root.replaceWith(row.root);
        else if (entry.rows.size > 0 || entry.plan || !first) enter(row.root);
        entry.group.options.insertBefore(row.root, entry.noneWrap);
        entry.rows.set(keyOf(item), { signature: rowSignature, row });
        built = true;
      }
      for (const [key, known] of entry.rows) {
        if (items.some(item => keyOf(item) === key)) continue;
        leave(known.row.root);
        entry.rows.delete(key);
      }
      let previous: Element | undefined = entry.plan?.root;
      for (const item of items) {
        const root = entry.rows.get(keyOf(item))!.row.root;
        if (previous ? previous.nextElementSibling !== root : entry.group.options.firstElementChild !== root) {
          if (previous) previous.after(root);
          else entry.group.options.prepend(root);
        }
        previous = root;
      }
      for (const item of items) {
        const { server } = item;
        const reason = server ? sharedOff(ctx, current, server) : undefined;
        const checked = selected === keyOf(item);
        const on = server?.on ?? true;
        const usable = reason === undefined && on;
        const via = item.device === undefined ? "" : t("routeViaHub").replace("{device}", () => item.device!).replace("{hub}", () => hub.name);
        entry.rows.get(keyOf(item))!.row.update({
          title: item.title,
          hint: reason ? t(reasonHint(current, reason)) : !on ? offHub("routeOffThere") : via,
          checked,
          disabled: off || !usable,
          tip: off ? undefined : reason ? t(reasonHint(current, reason))
            : !on ? offHub("providerOffOn") : undefined,
          warning: checked && !usable,
        });
      }
      // A gray line says why a hub offers nothing now. It keeps its last text while it closes.
      const nothing = !entry.plan && items.length === 0;
      if (nothing) entry.none.textContent = t("routeHubNone");
      setCollapse(entry.noneWrap, nothing);
    }
    for (const [id, entry] of hubGroups) {
      if (list.some(hub => hub.hub === id)) continue;
      leave(entry.group.root);
      hubGroups.delete(id);
    }
    let previous: Element | undefined;
    for (const hub of list) {
      const root = hubGroups.get(hub.hub)?.group.root;
      if (!root) continue;
      if (previous ? previous.nextElementSibling !== root : hubBox.firstElementChild !== root) {
        if (previous) previous.after(root);
        else hubBox.prepend(root);
      }
      previous = root;
    }
    if (built) ctx.host.refreshIcons();
  }

  /** Keeps each provider option's element, so a new one opens and a removed one closes in place. */
  function renderProviderRows(): void {
    const list = ctx.providers.servers();
    const first = providerRows.size === 0;
    let built = false;
    for (const server of list) {
      const signature = JSON.stringify([server.name, server.icon]);
      const entry = providerRows.get(server.id);
      if (entry?.signature === signature) continue;
      const row = providerRow(server);
      if (entry) entry.row.root.replaceWith(row.root);
      else if (!first) enter(row.root);
      here.options.append(row.root);
      providerRows.set(server.id, { signature, row });
      built = true;
    }
    for (const [id, entry] of providerRows) {
      if (list.some(server => server.id === id)) continue;
      leave(entry.row.root);
      providerRows.delete(id);
    }
    // The servers in their order. A leaving option keeps its place.
    let previous: Element | undefined;
    for (const server of list) {
      const root = providerRows.get(server.id)!.row.root;
      if (previous ? previous.nextElementSibling !== root : here.options.firstElementChild !== root) {
        if (previous) previous.after(root);
        else here.options.prepend(root);
      }
      previous = root;
    }
    if (built) ctx.host.refreshIcons();
  }

  return {
    root: routeList,
    /** Brings every option up to date for the client's saved route. `off` turns them all off, as when another device is controlled. */
    update(current: ProxyApp, selected: string, off: boolean): void {
        here.set({ title: t("providerThisMacGroup"), online: true, sayOnline: false });
        planRow.update({ title: t("routeNormal"), hint: "", checked: selected === "plan", disabled: off });
        renderProviderRows();
        renderDeviceGroups(current, selected, off);
        renderHubGroups(current, selected, off);
        const servers = ctx.providers.servers();
        setCollapse(hereWrap, servers.length > 0);
        for (const entry of servers) {
          const why = providerOff(ctx, current, entry);
          const checked = selected === routeKey({ kind: "provider", server: entry.id });
          const { row } = providerRows.get(entry.id)!;
          // A server that is off is used by nobody. Its power button shows until it is on.
          row.update({
            title: entry.name,
            hint: why ? t(reasonHint(current, why)) : entry.on ? "" : t("routeOffTurnOn"),
            checked,
            disabled: off || why !== undefined || !entry.on,
            tip: off ? undefined : why ? t(reasonHint(current, why))
              : entry.on ? undefined : t("providerOff"),
            warning: checked && (why !== undefined || !entry.on),
          });
          // The gateway of this Mac: a server that needs a key it does not have cannot start.
          const busy = ctx.providers.busy(entry.id);
          const powerOff = entry.on ? undefined : ctx.providers.powerBlocked(entry);
          setHidden(row.power.root, entry.on && !busy);
          row.power.set({
            on: entry.on, busy,
            disabled: off || busy || powerOff !== undefined,
            label: powerLabel(entry.on, entry.name),
            tip: off ? s.locked : powerOff ? t(powerOff) : undefined,
          });
        }
    },
  };
}

/** What the chip says: the computer the requests leave from, and the server there. */
export function chipLabel(ctx: ProxyContext, route: ClientRoute): string {
  const t = ctx.host.translate;
  const pair = (place: string, what: string | undefined) => what ? `${place} · ${what}` : place;
  switch (route.kind) {
    case "plan": return t("routeNormal");
    case "provider": return pair(t("providerThisMacGroup"), ctx.providers.servers().find(server => server.id === route.server)?.name);
    case "devicePlan": return pair(deviceName(ctx, route.device), t("routeChipPassThrough"));
    case "deviceProvider": return pair(deviceName(ctx, route.device), sharedOf(ctx, route)?.name);
    case "hubPassThrough": return pair(hubPlace(ctx, route), t("routeChipPassThrough"));
    case "hubProvider": return pair(hubPlace(ctx, route), sharedOf(ctx, route)?.name);
  }
}
