import { desktop, type RemoteDevice } from "../bridge/desktop";
import { isLinkError } from "../bridge/remote";
import { messages, type Message } from "../i18n/messages";
import { collapse, fill, h, setAttribute, setText } from "../ui/dom";
import { enterNode, fadeText, moveTiming, setHidden, still, swap } from "../ui/motion";
import { actionButton, confirmCard, notice, statusLabel } from "../ui/ui";
import type { DevicesContext } from "./device-context";
import { compareVersions } from "./versions";

/** How often a device that restarts to update is asked for its version, in milliseconds. */
const backPoll = 3000;
/** How long a device has to come back with a new version before its update counts as failed, in milliseconds. */
const backWait = 5 * 60 * 1000;

/** Where one device is in Update all. */
type Phase = "updating" | "restarting" | "updated" | "failed" | "offline";
/** `from` is the version the device ran when its update started, so a device that updates by itself still counts as updated. */
type Run = { phase: Phase; version?: string; reason?: string; from?: string };

/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type UpdatesApi = {
  renderUpdates: () => void;
  versionOf: (device: RemoteDevice) => DeviceVersion;
  updateDevice: (device: RemoteDevice) => void;
  /** How far the update of one device is, from Update all or from its own header. Nothing when none runs or ran. */
  runOf: (id: string) => { phase: Exclude<Phase, "offline">; reason?: string } | undefined;
};
/** The Lazy Worker version the Devices view shows for a device: `seen` says it is the last one it reported, and `older` that it is behind this device. */
export type DeviceVersion = { version?: string; seen: boolean; older: boolean };

/**
 * Update all: when a paired device that answers runs an older Lazy Worker than this one, or has an update waiting, the
 * list of devices offers to update them all at once. It asks first in place, because each app restarts. Each device then
 * updates as the banner of its window would (`checkForUpdate`, then `restartToUpdate`), in parallel, and its row says
 * how far it is, until it answers with its new version.
 */
export function mountDeviceUpdates(ctx: DevicesContext): UpdatesApi {
  const { t, live, groupHost, kindIcon, oneLine } = ctx;
  let localVersion: string | undefined;
  void desktop.getVersion().then(version => {
    localVersion = version;
    renderUpdates();
  }).catch(() => {});
  const runs = new Map<string, Run>();

  const askText = h("span");
  const askWords = h("span");
  const askButton = actionButton({ tone: "secondary", icon: "refresh-cw", label: askWords, attributes: { id: "update-all" } });
  askButton.addEventListener("click", () => {
    ctx.confirming = "update-all";
    confirm.open(askButton);
    ctx.render();
  });
  const ask = notice({ text: askText, icon: "refresh-cw", action: askButton, class: "device-updates-ask" });
  const question = h("span");
  const questionDetail = h("span");
  const yesWords = h("span");
  const confirm = confirmCard({
    question, detail: questionDetail, yes: yesWords, yesIcon: "refresh-cw", tone: "primary",
    onYes: () => {
      ctx.confirming = undefined;
      start();
    },
    onNo: () => {
      // Another question that opened took `confirming` already.
      if (ctx.confirming !== "update-all") return;
      ctx.confirming = undefined;
      ctx.render();
    },
  });
  const list = h("div", { class: "device-updates-list", role: "list" });
  const content = h("div", { class: "device-updates" }, ask, list);
  const frame = h("div", { class: "device-updates-frame" }, content);
  const box = collapse(frame);
  groupHost.before(box.root);

  // Whatever changes the height of the banner (a question for the words, a row, a reason) glides there: the frame
  // animates from the height it shows now (also in the middle of an earlier glide, so a change that is interrupted
  // reverses smoothly) to the new height of the content, which keeps its own size.
  let lastHeight: number | undefined;
  let glide: Animation | undefined;
  /** Until when the banner opens: its own opening already reveals the content, so the frame does not glide too. */
  let opening = 0;
  new ResizeObserver(() => {
    const next = content.getBoundingClientRect().height;
    const previous = lastHeight;
    lastHeight = next;
    if (previous === undefined || !box.root.hasAttribute("data-open") || performance.now() < opening || still(frame)) return;
    const from = glide?.playState === "running" ? frame.getBoundingClientRect().height : previous;
    glide?.cancel();
    glide = undefined;
    if (Math.abs(from - next) < 0.5) return;
    glide = frame.animate(
      [{ height: `${from}px`, overflow: "hidden" }, { height: `${next}px`, overflow: "hidden" }],
      moveTiming,
    );
  }).observe(content);

  const rows = new Map<string, { root: HTMLElement; update(device: RemoteDevice, run: Run): void }>();

  /** True when the device answers and runs an older version than this one, or has an update waiting. */
  function behind(device: RemoteDevice): boolean {
    const entry = live.get(device.id);
    if (device.online !== true || device.refusal || !entry?.version || !localVersion) return false;
    return compareVersions(entry.version, localVersion) < 0 || !!entry.update?.version;
  }

  /** The version of a device: the one it reports while it answers, or the last one it reported. Older only while it answers. */
  function versionOf(device: RemoteDevice): DeviceVersion {
    const answers = device.online === true && !device.refusal;
    const version = (answers ? live.get(device.id)?.version : undefined) ?? device.lastVersion ?? undefined;
    const older = answers && !!version && !!localVersion && compareVersions(version, localVersion) < 0;
    return { version, seen: !answers, older };
  }

  function runOf(id: string): ReturnType<UpdatesApi["runOf"]> {
    const run = runs.get(id);
    return run && run.phase !== "offline" ? { phase: run.phase, reason: run.reason } : undefined;
  }

  function busy(run: Run | undefined): boolean {
    return run?.phase === "updating" || run?.phase === "restarting";
  }

  /** Why a device did not update, in the words of the interface. */
  function reason(error: unknown, name: string): string {
    const code = typeof error === "string" && error in messages.en ? error as Message : "updateFailed";
    return fill(t(code), { name });
  }

  function set(id: string, run: Run): void {
    runs.set(id, run);
    ctx.render();
  }

  /** Waits until the device answers with another version than `from`, after its app restarted. */
  async function back(id: string, from: string | undefined): Promise<string | undefined> {
    const until = Date.now() + backWait;
    while (Date.now() < until) {
      await new Promise(resolve => window.setTimeout(resolve, backPoll));
      if (!ctx.overview?.devices.some(device => device.id === id)) return undefined;
      try {
        const session = await desktop.remoteSession(id);
        live.set(id, { ...live.get(id), version: session.version, update: session.update });
        if (session.version !== from) return session.version;
      } catch {
        // The app restarts there, so the device does not answer for a moment.
      }
    }
    return undefined;
  }

  /** Updates one device as the banner of its window does, and follows it until it answers with its new version. */
  async function update(device: RemoteDevice): Promise<void> {
    const from = live.get(device.id)?.version;
    set(device.id, { phase: "updating", from });
    try {
      const status = await desktop.remoteCheckForUpdate(device.id);
      if (status.version === null) {
        // Nothing newer there: a device that already runs this version or a newer one is up to date, not failed.
        const now = live.get(device.id)?.version;
        const current = !!now && !!localVersion && compareVersions(now, localVersion) >= 0;
        set(device.id, current ? { phase: "updated", version: now, from } : { phase: "failed", reason: t("updateAllNoUpdate"), from });
        return;
      }
      try {
        await desktop.remoteRestartToUpdate(device.id);
      } catch (error) {
        // The answer may never come: the app there restarts, or the download outlasts the wait of the link. A device
        // that is already installing the update (its automatic update got there first) restarts by itself as well.
        if (!isLinkError(error) && error !== "updateAlreadyInstalling") throw error;
      }
      set(device.id, { phase: "restarting", from });
      const version = await back(device.id, from);
      set(device.id, version ? { phase: "updated", version, from } : { phase: "failed", reason: t("updateAllNoReturn"), from });
    } catch (error) {
      set(device.id, { phase: "failed", reason: reason(error, device.name), from });
    }
  }

  /** Starts every device that is behind at once. A paired device that does not answer is listed as offline. */
  function start(): void {
    const devices = ctx.overview?.devices ?? [];
    runs.clear();
    for (const device of devices) {
      if (device.online === false && !device.refusal) runs.set(device.id, { phase: "offline" });
    }
    for (const device of devices.filter(behind)) void update(device);
    ctx.render();
  }

  function row() {
    const glyph = h("span", { class: "device-updates-kind" });
    const name = h("strong");
    const why = h("span", { class: "setting-note device-updates-why", "data-warning": true });
    const state = statusLabel({ class: "device-updates-state" });
    const retryWords = h("span");
    let latest: RemoteDevice | undefined;
    const retry = actionButton({
      tone: "secondary", icon: "rotate-ccw", label: retryWords, class: "device-updates-retry",
      onClick: () => { if (latest) void update(latest); },
    });
    const root = h("div", { class: "device-updates-row", role: "listitem" },
      glyph, h("span", { class: "device-updates-text" }, oneLine(name), why), h("span", { class: "device-updates-end" }, state, retry));
    let kind: string | undefined;
    return {
      root,
      update(device: RemoteDevice, run: Run): void {
        latest = device;
        if (kind !== device.kind) {
          kind = device.kind;
          glyph.replaceChildren(kindIcon(device.kind));
          ctx.built = true;
        }
        setText(name, device.name);
        // A device that failed says why under its name, and Try again takes the place of its state.
        const failed = run.phase === "failed";
        const words: Record<Exclude<Phase, "failed">, string> = {
          updating: t("updateAllUpdating"), restarting: t("updateAllRestarting"),
          updated: fill(t("updateAllUpdated"), { version: run.version ?? "" }), offline: t("deviceOffline"),
        };
        if (!failed) fadeText(state, words[run.phase as Exclude<Phase, "failed">]);
        state.dataset.mode = run.phase === "offline" ? "off" : "manual";
        setAttribute(state, "aria-busy", String(busy(run)));
        if (failed) setText(why, run.reason ?? "");
        setHidden(why, !failed);
        setText(retryWords, t("updateAllTryAgain"));
        if (failed) swap([retry], [state]);
        else swap([state], [retry]);
      },
    };
  }

  function renderUpdates(): void {
    const devices = ctx.overview?.devices ?? [];
    // A device that is no longer paired leaves the list.
    for (const id of [...runs.keys()]) if (!devices.some(device => device.id === id)) runs.delete(id);
    // A device that failed but now answers with a newer version than it ran (it updated by itself) is updated.
    for (const [id, run] of runs) {
      const now = live.get(id)?.version;
      if (run.phase === "failed" && run.from && now && compareVersions(now, run.from) > 0) runs.set(id, { phase: "updated", version: now, from: run.from });
    }
    const behindNow = devices.filter(device => behind(device) && !busy(runs.get(device.id)));
    const listing = runs.size > 0;
    const confirming = ctx.confirming === "update-all" && behindNow.length > 0 && !listing;
    if (ctx.confirming === "update-all" && !confirming) ctx.confirming = undefined;
    if ((listing || behindNow.length > 0) && !box.root.hasAttribute("data-open")) opening = performance.now() + 400;
    box.set(listing || behindNow.length > 0);

    // While the banner closes it keeps its last words.
    if (behindNow.length > 0) {
      fadeText(askText, behindNow.length === 1
        ? fill(t("updateAllOne"), { name: behindNow[0].name })
        : fill(t("updateAllMany"), { count: behindNow.length }));
    }
    // With one device behind there is no "all": the button and its question speak of that device.
    const one = behindNow.length === 1;
    if (behindNow.length > 0) {
      setText(askWords, t(one ? "deviceUpdate" : "updateAll"));
      setText(questionDetail, t(one ? "updateAllDetailOne" : "updateAllDetail"));
      setText(yesWords, t(one ? "deviceUpdate" : "updateAll"));
    }
    setText(question, t("updateAllConfirm"));
    if (!confirming) confirm.close();
    setHidden(ask, listing || behindNow.length === 0);

    // The rows keep their place and change in place, so each state crossfades.
    const shown = devices.filter(device => runs.has(device.id));
    // Rows that go leave with the banner, once it has closed, so they do not vanish while it still shows them.
    if (runs.size === 0) dropRowsSoon();
    for (const device of shown) {
      let entry = rows.get(device.id);
      const fresh = !entry;
      if (!entry) {
        entry = row();
        rows.set(device.id, entry);
      }
      entry.update(device, runs.get(device.id)!);
      if (fresh || entry.root.parentElement !== list) {
        list.append(entry.root);
        const added = entry.root;
        window.requestAnimationFrame(() => enterNode(added));
      }
    }
    // Once every device is done, the list empties itself the next time nothing is left to update.
    if (listing && ![...runs.values()].some(busy) && behindNow.length === 0 && [...runs.values()].every(run => run.phase !== "failed")) {
      clearSoon();
    }
  }

  let dropping: number | undefined;
  function dropRowsSoon(): void {
    if (dropping !== undefined || rows.size === 0) return;
    dropping = window.setTimeout(() => {
      dropping = undefined;
      if (runs.size > 0) return;
      for (const entry of rows.values()) entry.root.remove();
      rows.clear();
    }, 500);
  }

  let clearing: number | undefined;
  /** A finished list stays a while, so the person reads it, then goes. */
  function clearSoon(): void {
    if (clearing !== undefined) return;
    clearing = window.setTimeout(() => {
      clearing = undefined;
      if ([...runs.values()].some(run => busy(run) || run.phase === "failed")) return;
      runs.clear();
      ctx.render();
    }, 5_000);
  }

  return { renderUpdates, versionOf, updateDevice: device => { if (!busy(runs.get(device.id))) void update(device); }, runOf };
}
