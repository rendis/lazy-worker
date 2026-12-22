import { desktop, type HubShareList, type MeetingsOutput, type MeetingsSettings, type SharedProviders } from "../bridge/desktop";
import { findHubPassThrough, hubPassThroughItems, hubPassThroughState, sameMeetingsOutput, type HubPassThroughItem } from "../bridge/hub-pass-through";
import type { Message } from "../i18n/messages";
import { drawIcons, fill, h, icon, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, choiceCard, powerButton, tip } from "../ui/ui";
import { mountWindow } from "../ui/windows";

/**
 * Where everything that Meetings sends to the internet leaves (Ajustes > IA > Conexión, and the connection pill beside
 * Record in Meetings): this device's own network, the Shared internet of a paired device this Mac controls, or the Shared
 * internet received from a Hub (directly or bridged via another device). A chosen exit that is away, off, or revoked
 * never falls back to this device's internet: the work waits.
 */
export type ExitDevice = { id: string; name: string; online: boolean | null };
export type ExitController = { id: string; name: string };
export type ExitIndicatorState = {
  state: "direct" | "ready" | "checking" | "offline";
  label: string;
  /** Optional non-truncating status suffix (e.g. ` · Offline`) so long device names truncate before the status. */
  suffix?: string;
  tip: string;
};

type Host = {
  translate(key: Message): string;
  settings(): MeetingsSettings;
  devices(): ExitDevice[];
  /** Whether the list of devices was read at least once. */
  devicesKnown(): boolean;
  /** Paired controllers (Hubs) on this device, so a saved Hub keeps its name even when it stops announcing. */
  controllers(): ExitController[];
  /** What hubs currently share with this device (`desktop.getHubShares`). */
  hubs(): HubShareList[];
  /** Whether hub shares were read at least once. */
  hubsKnown(): boolean;
  /** Refreshes hub shares from the backend. */
  refreshHubs(): Promise<void>;
  choose(output: MeetingsOutput): void;
  openDevices(): void;
  /** Something about the way out changed: the views that show it draw again. */
  changed(): void;
  fail(error: unknown): void;
};

/** A read of what a device shares is asked again after this, while its window is closed. */
const READ_AGAIN_MS = 30_000;

export function mountExit(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  const shared = new Map<string, { at: number; read: SharedProviders | "failed" }>();
  const busy = new Set<string>();

  const shell = document.getElementById("meetings-exit-window")!;
  const list = document.getElementById("meetings-exit-list")!;
  const none = document.getElementById("meetings-exit-none")!;
  const pair = document.getElementById("meetings-exit-pair")!;
  shell.querySelector(".meetings-exit-privacy")?.prepend(icon("lock"));
  const dialog = mountWindow(shell, document.getElementById("meetings-exit-close") ?? undefined, { onClose: () => host.changed() });
  pair.addEventListener("click", () => {
    dialog.close();
    host.openDevices();
  });

  const currentOutput = (): MeetingsOutput => host.settings().output;
  const deviceOf = (id: string) => host.devices().find(device => device.id === id);
  const controllerOf = (id: string) => host.controllers().find(controller => controller.id === id);
  const sharedOf = (id: string) => {
    const known = shared.get(id)?.read;
    return known && known !== "failed" ? known : undefined;
  };
  const deviceNameOf = (id: string) => deviceOf(id)?.name ?? t("meetingsExitAnother");
  const hubNameOf = (id: string) => host.hubs().find(entry => entry.hub === id)?.name ?? controllerOf(id)?.name ?? t("meetingsExitAnother");
  const viaNameOf = (hub: string, via: string) => findHubPassThrough(host.hubs(), hub, via)?.viaName ?? deviceOf(via)?.name ?? t("meetingsExitAnother");

  /** Full route name (including intermediary Hub when bridged): shown in settings, notes, banners, and tooltips. */
  function placeOf(output: MeetingsOutput): string {
    if (output.kind === "direct") return t("meetingsExitHere");
    if (output.kind === "device") return deviceNameOf(output.device);
    if (output.via !== undefined) {
      return fill(t("routeViaHub"), { device: viaNameOf(output.hub, output.via), hub: hubNameOf(output.hub) });
    }
    return hubNameOf(output.hub);
  }

  /** Real destination name (without intermediary suffix): shown on the compact header indicator. */
  function destinationOf(output: MeetingsOutput): string {
    if (output.kind === "direct") return t("meetingsExitHere");
    if (output.kind === "device") return deviceNameOf(output.device);
    return output.via !== undefined ? viaNameOf(output.hub, output.via) : hubNameOf(output.hub);
  }

  /** Reads what controlled device `id` shares now, unless a read is fresh. A device that is away is not asked. */
  async function read(id: string, fresh = false): Promise<void> {
    const known = shared.get(id);
    if (deviceOf(id)?.online === false || (!fresh && known && Date.now() - known.at < READ_AGAIN_MS)) return;
    const next = await desktop.remoteSharedProviders(id).then(value => value as SharedProviders | "failed", () => "failed" as const);
    shared.set(id, { at: Date.now(), read: next });
    render();
    host.changed();
  }

  /** Why the way out that is chosen does not work now, in words that say what to do, or nothing. */
  function problem(): string | undefined {
    const output = currentOutput();
    if (output.kind === "direct") return undefined;
    if (output.kind === "device") {
      const id = output.device;
      const device = deviceOf(id);
      // Only a list that was read says a device is gone: before it, nothing is said.
      if (!device) return host.devicesKnown() ? t("meetingsExitAwayGone") : undefined;
      const named = (key: Message) => fill(t(key), { device: device.name });
      if (device.online === false) return named("meetingsExitAwayOffline");
      // A device that did not say what it shares may not let Meetings through: the work may wait, so it is said.
      if (shared.get(id)?.read === "failed") return named("meetingsExitAwayUnknown");
      const there = sharedOf(id);
      if (!there) return undefined;
      if (!there.control) return named("meetingsExitAwayControl");
      if (!there.passThrough) return named(there.remotePower === false ? "meetingsExitAwayOffThere" : "meetingsExitAwayOff");
      return undefined;
    }
    const state = hubPassThroughState(host.hubs(), host.hubsKnown(), output.hub, output.via);
    if (state === "checking" || state === "available") return undefined;
    const place = placeOf(output);
    if (state === "off") return fill(t("meetingsExitAwayHubOff"), { device: hubNameOf(output.hub) });
    if (state === "offline") return fill(t("meetingsExitAwayHubOffline"), { device: place });
    return fill(t("meetingsExitAwayHubGone"), { device: place });
  }

  /** Joins tooltip segments cleanly without trailing periods before middle dots. */
  const joinTip = (...parts: string[]) => parts.map(part => part.trim().replace(/\.$/, "")).filter(Boolean).join(" · ");

  /** Status of the header connection indicator: never reports green until the chosen route is verified available. */
  function indicator(): ExitIndicatorState {
    const output = currentOutput();
    const changeWord = t("meetingsExitChange");
    if (output.kind === "direct") {
      return {
        state: "direct",
        label: t("meetingsExitHere"),
        tip: joinTip(t("meetingsExitHere"), t("meetingsExitHereNote"), changeWord),
      };
    }
    const dest = destinationOf(output);
    const place = placeOf(output);
    const offlineSuffix = `· ${t("meetingsExitOfflineShort")}`;
    if (output.kind === "device") {
      if (!host.devicesKnown()) {
        return { state: "checking", label: t("meetingsExitConnecting"), tip: joinTip(place, t("meetingsExitConnecting"), changeWord) };
      }
      const device = deviceOf(output.device);
      if (!device) {
        return { state: "offline", label: dest, suffix: offlineSuffix, tip: joinTip(place, t("meetingsExitAwayGone"), changeWord) };
      }
      if (device.online === false) {
        return { state: "offline", label: dest, suffix: offlineSuffix, tip: joinTip(place, t("meetingsExitDeviceOffline"), changeWord) };
      }
      const failed = shared.get(output.device)?.read === "failed";
      if (failed) {
        return { state: "offline", label: dest, suffix: offlineSuffix, tip: joinTip(place, t("meetingsExitUnknown"), changeWord) };
      }
      const there = sharedOf(output.device);
      if (!there) {
        return { state: "checking", label: t("meetingsExitConnecting"), tip: joinTip(place, t("meetingsExitChecking"), changeWord) };
      }
      if (!there.control) {
        return { state: "offline", label: dest, suffix: offlineSuffix, tip: joinTip(place, t("meetingsExitNeedsControl"), changeWord) };
      }
      if (!there.passThrough) {
        return { state: "offline", label: dest, suffix: offlineSuffix, tip: joinTip(place, t("meetingsExitOff"), changeWord) };
      }
      return {
        state: "ready",
        label: fill(t("meetingsExitVia"), { device: dest }),
        tip: joinTip(place, t("meetingsExitAvailableShort"), changeWord),
      };
    }
    const state = hubPassThroughState(host.hubs(), host.hubsKnown(), output.hub, output.via);
    if (state === "checking") {
      return { state: "checking", label: t("meetingsExitConnecting"), tip: joinTip(place, t("meetingsExitConnecting"), changeWord) };
    }
    if (state === "available") {
      return {
        state: "ready",
        label: fill(t("meetingsExitVia"), { device: dest }),
        tip: joinTip(place, t("meetingsExitAvailableShort"), changeWord),
      };
    }
    const reason = state === "off" ? t("meetingsExitOff")
      : state === "offline" ? t("meetingsExitDeviceOffline")
      : t("meetingsExitHubUnavailable");
    return { state: "offline", label: dest, suffix: offlineSuffix, tip: joinTip(place, reason, changeWord) };
  }

  // This device: its own network.
  const here = choiceCard({ icon: "laptop", title: bind(h("span"), "meetingsExitHere"), note: bind(h("span"), "meetingsExitHereNote") });
  here.root.addEventListener("click", () => {
    host.choose({ kind: "direct" });
    render();
  });
  const deviceCards = new Map<string, { card: ReturnType<typeof choiceCard>; title: HTMLElement; note: HTMLElement; power: HTMLButtonElement; hint: HTMLElement }>();
  const hubCards = new Map<string, { card: ReturnType<typeof choiceCard>; title: HTMLElement; note: HTMLElement; hint: HTMLElement; output: MeetingsOutput }>();

  function deviceCardOf(id: string) {
    const known = deviceCards.get(id);
    if (known) return known;
    const title = h("span");
    const note = h("span");
    const hint = h("span", { class: "meetings-exit-hint" });
    const power = powerButton({ size: "route", onClick: () => void turnOn(id) });
    const card = choiceCard({ icon: "monitor", title, note, foot: h("span", { class: "meetings-exit-foot" }, power, hint) });
    card.root.dataset.exitKind = "device";
    card.root.dataset.exitKey = `device:${id}`;
    card.root.addEventListener("click", () => {
      if (card.root.getAttribute("aria-disabled") === "true") return;
      host.choose({ kind: "device", device: id });
      render();
    });
    const made = { card, title, note, power, hint };
    deviceCards.set(id, made);
    return made;
  }

  function hubCardOf(key: string, output: MeetingsOutput) {
    const known = hubCards.get(key);
    if (known) {
      known.output = output;
      return known;
    }
    const title = h("span");
    const note = h("span");
    const hint = h("span", { class: "meetings-exit-hint" });
    // A receiver never gets power/control over the Hub: no power button here.
    const card = choiceCard({ icon: "share-2", title, note, foot: h("span", { class: "meetings-exit-foot" }, hint) });
    card.root.dataset.exitKind = "hub";
    card.root.dataset.exitKey = key;
    const entry = { card, title, note, hint, output };
    card.root.addEventListener("click", () => {
      if (card.root.getAttribute("aria-disabled") === "true") return;
      host.choose(entry.output);
      render();
    });
    hubCards.set(key, entry);
    return entry;
  }

  async function turnOn(id: string): Promise<void> {
    busy.add(id);
    render();
    try {
      await desktop.remoteSetToolActive(id, "proxy", true);
      await read(id, true);
    } catch (error) {
      host.fail(error);
    } finally {
      busy.delete(id);
      render();
    }
  }

  function hubCardNote(item: HubPassThroughItem): string {
    if (item.via !== undefined) {
      return fill(t(item.available ? "meetingsExitHubViaAvailable" : "meetingsExitHubViaOffline"), { hub: item.hubName });
    }
    if (item.available) return t("meetingsExitHubAvailable");
    return t(item.on ? "meetingsExitHubOffline" : "meetingsExitHubOff");
  }

  function render(): void {
    const devices = host.devices();
    const hubItems = hubPassThroughItems(host.hubs());
    const output = currentOutput();
    const beforeCards = deviceCards.size + hubCards.size;
    here.select(output.kind === "direct");
    const rows: HTMLElement[] = [here.root];
    for (const device of devices) {
      const { card, title, note, power, hint } = deviceCardOf(device.id);
      const there = sharedOf(device.id);
      const failed = shared.get(device.id)?.read === "failed";
      const on = device.online !== false && there?.passThrough === true && there.control;
      const named = (key: Message) => fill(t(key), { device: device.name });
      setText(title, device.name);
      setText(note, device.online === false ? t("meetingsExitDeviceOffline")
        : failed ? t("meetingsExitUnknown")
        : !there ? t("meetingsExitChecking")
        : !there.control ? t("meetingsExitNeedsControl")
        : there.passThrough ? t("meetingsExitOn") : t("meetingsExitOff"));
      // A Shared internet that is off says how to turn it on: here, when that device lets this one, or there.
      const canPower = device.online !== false && there?.control === true && !there.passThrough && there.remotePower !== false;
      setHidden(power, !canPower && !busy.has(device.id));
      power.disabled = busy.has(device.id);
      power.setAttribute("aria-label", named("passThroughPowerOn"));
      const tipKey: Message | undefined = device.online === false ? undefined
        : there && !there.control ? "meetingsExitControlHint"
        : there && !there.passThrough ? (canPower ? "meetingsExitTurnOnHint" : "meetingsExitTurnOnThere")
        : undefined;
      setText(hint, tipKey ? named(tipKey) : "");
      const selected = output.kind === "device" && output.device === device.id;
      card.select(selected);
      card.root.setAttribute("aria-disabled", String(!on && !selected));
      rows.push(card.root);
    }
    for (const [known] of deviceCards) if (!devices.some(device => device.id === known)) deviceCards.delete(known);

    const seenHubKeys = new Set<string>();
    for (const item of hubItems) {
      const itemOutput: MeetingsOutput = item.via !== undefined ? { kind: "hub", hub: item.hub, via: item.via } : { kind: "hub", hub: item.hub };
      const { card, title, note, hint } = hubCardOf(item.key, itemOutput);
      seenHubKeys.add(item.key);
      setText(title, item.viaName ?? item.hubName);
      setText(note, hubCardNote(item));
      setText(hint, !item.via && !item.on ? fill(t("meetingsExitTurnOnThere"), { device: item.hubName }) : "");
      const selected = sameMeetingsOutput(output, itemOutput);
      card.select(selected);
      card.root.setAttribute("aria-disabled", String(!item.available && !selected));
      rows.push(card.root);
    }
    // Keep a saved Hub choice visible (selected and disabled) if the Hub stopped announcing or went away.
    if (output.kind === "hub") {
      const savedKey = output.via !== undefined ? `hub:${output.hub}:via:${output.via}` : `hub:${output.hub}`;
      if (!seenHubKeys.has(savedKey)) {
        const { card, title, note, hint } = hubCardOf(savedKey, output);
        seenHubKeys.add(savedKey);
        setText(title, destinationOf(output));
        setText(note, !host.hubsKnown() ? t("meetingsExitConnecting")
          : output.via !== undefined ? fill(t("meetingsExitHubViaUnavailable"), { hub: hubNameOf(output.hub) })
          : t("meetingsExitHubUnavailable"));
        setText(hint, "");
        card.select(true);
        card.root.setAttribute("aria-disabled", "true");
        rows.push(card.root);
      }
    }
    for (const [known] of hubCards) if (!seenHubKeys.has(known)) hubCards.delete(known);

    list.replaceChildren(...rows);
    setHidden(none, devices.length > 0 || hubItems.length > 0);
    if (deviceCards.size + hubCards.size > beforeCards) drawIcons();
  }

  return {
    problem,
    indicator,
    /** True when the chosen exit is currently usable (`direct` or verified `ready`). */
    usable(): boolean {
      const state = indicator().state;
      return state === "direct" || state === "ready";
    },
    /** The words of the Settings button: where Meetings leaves now. */
    where(): string {
      return fill(t("meetingsExitChip"), { where: placeOf(currentOutput()) });
    },
    /** The device or Hub route that Meetings leaves through, by name, or nothing for this device. */
    via(): string | undefined {
      const output = currentOutput();
      return output.kind === "direct" ? undefined : placeOf(output);
    },
    /** Single-line route label under AI jobs (avoids repeating "Via … via …" for bridged Hub routes). */
    viaLine(): string | undefined {
      const output = currentOutput();
      if (output.kind === "direct") return undefined;
      if (output.kind === "hub" && output.via !== undefined) return placeOf(output);
      return fill(t("meetingsExitVia"), { device: placeOf(output) });
    },
    /** Reads what the chosen device shares, at most once each `READ_AGAIN_MS` unless `fresh`, and redraws the modal. */
    refresh(fresh = false): void {
      const output = currentOutput();
      if (output.kind === "device") void read(output.device, fresh);
      render();
    },
    open(from?: HTMLElement): void {
      render();
      dialog.open(from);
      for (const device of host.devices()) void read(device.id, true);
      void host.refreshHubs().then(() => render());
    },
    retranslate(): void {
      retranslate();
      render();
    },
  };
}

/** The button of the Settings row: where Meetings leaves now, and a mark when that way does not work. */
export function exitButton(onClick: (from: HTMLButtonElement) => void): { button: HTMLButtonElement; set(words: string, warning: boolean): void } {
  const words = h("span");
  const button: HTMLButtonElement = actionButton({ icon: "globe", label: words, onClick: () => onClick(button) });
  button.classList.add("meetings-exit-button");
  button.append(icon("chevron-down"));
  return {
    button,
    set(text: string, warning: boolean): void {
      setText(words, text);
      button.toggleAttribute("data-warning", warning);
    },
  };
}

/**
 * The compact connection indicator placed directly to the left of Record in the Meetings header.
 * Opens the exact same "Meetings connection" modal as Settings › AI › Connection › Way out.
 */
export function exitIndicator(onClick: (from: HTMLButtonElement) => void): {
  root: HTMLElement;
  button: HTMLButtonElement;
  set(state: ExitIndicatorState): void;
} {
  const label = h("span", { class: "meetings-exit-label" });
  const suffix = h("span", { class: "meetings-exit-suffix" });
  const dot = h("span", { class: "meetings-exit-dot", "aria-hidden": "true" });
  const chevron = icon("chevron-down");
  const button: HTMLButtonElement = actionButton({
    icon: "globe",
    label: h("span", { class: "meetings-exit-text" }, label, suffix),
    class: "meetings-exit-indicator",
    onClick: () => onClick(button),
  });
  button.append(dot, chevron);
  const root = tip({ class: "meetings-exit-tip" }, button);
  return {
    root,
    button,
    set(next: ExitIndicatorState): void {
      setText(label, next.label);
      setText(suffix, next.suffix ?? "");
      const fullLabel = `${next.label}${next.suffix ?? ""}`;
      button.dataset.state = next.state;
      root.dataset.tip = next.tip;
      button.setAttribute("aria-label", `${fullLabel} — ${next.tip}`);
    },
  };
}
