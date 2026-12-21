import { desktop, type MeetingsSettings, type SharedProviders } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill, h, icon, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, choiceCard, powerButton } from "../ui/ui";
import { mountWindow } from "../ui/windows";

/**
 * Where everything that Meetings sends to the internet leaves (Ajustes > IA > Conexión): this device's own network, or the
 * Shared internet of a paired device over SSH. One button names it, and opens one window with this device and each
 * paired device, the state of its Shared internet, a power button where this device may turn it on there, and what to
 * do where it may not. A device that is away never sends the traffic out of this device in its place: the work waits.
 */
export type ExitDevice = { id: string; name: string; online: boolean | null };
type Output = MeetingsSettings["output"];

type Host = {
  translate(key: Message): string;
  settings(): MeetingsSettings;
  devices(): ExitDevice[];
  /** Whether the list of devices was read at least once. */
  devicesKnown(): boolean;
  choose(output: Output): void;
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

  const chosen = (): string | undefined => {
    const output = host.settings().output;
    return output.kind === "device" ? output.device : undefined;
  };
  const deviceOf = (id: string) => host.devices().find(device => device.id === id);
  const nameOf = (id: string) => deviceOf(id)?.name ?? t("meetingsExitAnother");
  const sharedOf = (id: string) => {
    const known = shared.get(id)?.read;
    return known && known !== "failed" ? known : undefined;
  };

  /** Reads what `id` shares now, unless a read is fresh. A device that is away is not asked. */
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
    const id = chosen();
    if (id === undefined) return undefined;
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

  // This device: its own network.
  const here = choiceCard({ icon: "laptop", title: bind(h("span"), "meetingsExitHere"), note: bind(h("span"), "meetingsExitHereNote") });
  here.root.addEventListener("click", () => {
    host.choose({ kind: "direct" });
    render();
  });
  const cards = new Map<string, { card: ReturnType<typeof choiceCard>; title: HTMLElement; note: HTMLElement; power: HTMLButtonElement; hint: HTMLElement }>();

  function cardOf(id: string) {
    const known = cards.get(id);
    if (known) return known;
    const title = h("span");
    const note = h("span");
    const hint = h("span", { class: "meetings-exit-hint" });
    const power = powerButton({ size: "route", onClick: () => void turnOn(id) });
    const card = choiceCard({ icon: "monitor", title, note, foot: h("span", { class: "meetings-exit-foot" }, power, hint) });
    card.root.addEventListener("click", () => {
      if (card.root.getAttribute("aria-disabled") === "true") return;
      host.choose({ kind: "device", device: id });
      render();
    });
    const made = { card, title, note, power, hint };
    cards.set(id, made);
    return made;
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

  function render(): void {
    const devices = host.devices();
    const id = chosen();
    here.select(id === undefined);
    const rows: HTMLElement[] = [here.root];
    for (const device of devices) {
      const { card, title, note, power, hint } = cardOf(device.id);
      const there = sharedOf(device.id);
      const failed = shared.get(device.id)?.read === "failed";
      const on = there?.passThrough === true && there.control;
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
      card.select(id === device.id);
      card.root.setAttribute("aria-disabled", String(!on && id !== device.id));
      rows.push(card.root);
    }
    for (const [known] of cards) if (!devices.some(device => device.id === known)) cards.delete(known);
    list.replaceChildren(...rows);
    setHidden(none, devices.length > 0);
  }

  return {
    problem,
    /** The words of the button: where Meetings leaves now. */
    where(): string {
      const id = chosen();
      return fill(t("meetingsExitChip"), { where: id === undefined ? t("meetingsExitHere") : nameOf(id) });
    },
    /** The device that Meetings leaves through, by name, or nothing for this device. */
    via(): string | undefined {
      const id = chosen();
      return id === undefined ? undefined : nameOf(id);
    },
    /** Reads what the chosen device shares, at most once each `READ_AGAIN_MS`. */
    refresh(): void {
      const id = chosen();
      if (id !== undefined) void read(id);
    },
    open(from?: HTMLElement): void {
      render();
      dialog.open(from);
      for (const device of host.devices()) void read(device.id, true);
    },
    retranslate(): void {
      retranslate();
      render();
    },
  };
}

/** The button of the setting: where Meetings leaves now, and a mark when that way does not work. */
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
