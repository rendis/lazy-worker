import { type Controller, type AccessLevel, type CapabilityId, desktop, type DeclaredCapability, levelAllows } from "../bridge/desktop";
import type { FilesUntil } from "../bridge/files";
import { type PermissionsTarget } from "./device-capabilities";
import { levelOf, levelWord, levels } from "./level-words";
import { fill, h, icon, setAttribute, setText } from "../ui/dom";
import { moreMenu } from "../ui/menus";
import { fadeText } from "../ui/motion";
import { actionButton, chip, tip } from "../ui/ui";
import { formatClock, formatMoment, isToday } from "../ui/time";
import type { DevicesContext } from "./device-context";
import { type Row, type WarningItem } from "./device-context";
import {
  type DurationKind, type FilesConfig, type SensitiveId, type SensitiveRow, type SensitiveState, minutesFor, sensitiveGroup,
  sensitiveIcon, sensitiveIds, sensitiveLabel, sensitiveRow, sensitiveStore, type SensitiveStore, untilText,
} from "./device-sensitive";

/** The least width the name of a controller keeps before the row gives up words. */
const MIN_NAME_WIDTH = 100;
/** How long after its end a grant counts as ended by itself: the app ends it on its next tick. */
const END_GRACE = 90;
/** How long the line of an ended grant stays, in seconds. */
const ENDED_KEEP = 7 * 86400;
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type ControllersApi = {
  setPermissions: (controller: Controller, level: AccessLevel) => Promise<void>;
  controllerRow: (controller: Controller) => Row<Controller>;
  warningRow: (warning: WarningItem) => Row<WarningItem>;
  registry: () => DeclaredCapability[];
  /** Notes the grants the app holds now, tells once in the bell that one ended by itself, and reads again at the next end. */
  trackGrants: (controllers: Controller[]) => void;
  /** Opens the permissions window of a device that controls this one, lit at `focus` when given. */
  openPermissions: (peer: string, focus?: SensitiveId, from?: HTMLElement) => void;
  sensitive: SensitiveStore;
};

/** What Files of a controller reaches now, as the app keeps it. */
function filesOf(controller: Controller): FilesConfig | undefined {
  const files = controller.files;
  return files ? { scope: files.scope, folders: files.scope === "folders" ? files.folders : [], mode: files.mode } : undefined;
}

export function mountControllers(ctx: DevicesContext): ControllersApi {
  const { host, t, mailboxOf, capabilityWindow, fileGrants, mailboxButton, oneLine, kindIcon, elapsed, setTip } = ctx;
  const store = sensitiveStore();
  /** A change of a sensitive permission on its way, shown before the app answers, by `<device>:<permission>`. */
  const optimistic = new Map<string, SensitiveState>();
  /** The level button of each row, which a window opened from a mark or the bell gives the focus back to. */
  const levelButtons = new Map<string, HTMLButtonElement>();
  let nextEnd: number | undefined;

  /** Saves the level of a device, Screen included. A level without the mailbox drops what waits for that device. */
  async function setPermissions(controller: Controller, level: AccessLevel): Promise<void> {
    try {
      await desktop.setPeerPermissions(controller.id, { level });
    } catch (error) {
      host.fail(error);
      throw error;
    } finally {
      await ctx.refresh();
    }
  }

  /** The capabilities that a level can grant, as the app lists them. */
  function registry(): DeclaredCapability[] {
    return ctx.overview?.thisDevice.capabilities ?? [];
  }

  const controllerOf = (id: string): Controller | undefined => ctx.overview?.thisDevice.controllers.find(item => item.id === id);

  async function removeController(controller: Controller): Promise<void> {
    try {
      await desktop.removePeer(controller.id);
      store.forget(controller.id);
    } catch (error) {
      host.fail(error);
    }
    await ctx.refresh();
  }

  // ---- Files and Terminal ----

  /** What the row of a sensitive permission shows for a device: the app's grant, a change on its way, or that it ended. */
  function sensitiveState(controller: Controller, id: SensitiveId): SensitiveState {
    const waiting = optimistic.get(`${controller.id}:${id}`);
    if (waiting) return waiting;
    const until = id === "shell" ? controller.shell?.until : controller.files?.until;
    const record = store.record(controller.id, id);
    if (until !== undefined) {
      return { on: true, until, kind: record?.end === until ? record.kind : undefined, files: filesOf(controller) };
    }
    const ended = record && typeof record.end === "number" && record.end <= Date.now() / 1000 + END_GRACE ? record.end : undefined;
    return { on: false, expiredAt: ended };
  }

  /** Gives a sensitive permission for `kind`, or a new end to one that is on. Files without a place opens its window first. */
  async function grant(controller: Controller, id: SensitiveId, kind: DurationKind, from: HTMLElement, again: boolean): Promise<void> {
    const minutes = minutesFor(kind);
    if (minutes === undefined) return;
    const key = `${controller.id}:${id}`;
    if (id === "files") {
      const config = filesOf(controller) ?? store.lastFiles();
      if (!config) {
        optimistic.set(key, { on: true, kind, busy: true });
        renderAll();
        chooseFiles(controller, from, kind, minutes, undefined, false);
        return;
      }
      optimistic.set(key, { on: true, kind, files: config, busy: true });
      renderAll();
      try {
        const granted = await desktop.grantFiles(controller.id, config.scope, config.folders, config.mode, minutes);
        store.granted(controller.id, id, granted.until, kind, again);
        store.setLastFiles(config);
        store.setLastKind(id, kind);
      } catch (error) {
        host.fail(error);
      }
    } else {
      optimistic.set(key, { on: true, kind, busy: true });
      renderAll();
      try {
        const granted = await desktop.grantShell(controller.id, minutes);
        if (granted) store.granted(controller.id, id, granted.until, kind, again);
        store.setLastKind(id, kind);
      } catch (error) {
        host.fail(error);
      }
    }
    optimistic.delete(key);
    await ctx.refresh();
  }

  /** Opens the window of Files to choose where, then grants for `minutes`. Closing it without a choice keeps Files as it was. */
  function chooseFiles(controller: Controller, from: HTMLElement, kind: DurationKind | undefined, minutes: number | null,
    initial: FilesConfig | undefined, again: boolean): void {
    const key = `${controller.id}:files`;
    fileGrants.open({ id: controller.id, name: controller.name }, from, {
      minutes, initial,
      onDone: config => {
        optimistic.delete(key);
        store.setLastFiles(config);
        if (kind) store.setLastKind("files", kind);
        store.granted(controller.id, "files", minutes === null ? "untilOff" : Math.floor(Date.now() / 1000) + minutes * 60, kind, again);
      },
      onCancel: () => {
        optimistic.delete(key);
        renderAll();
      },
    });
  }

  /** Takes a sensitive permission back now. Its sessions and transfers end. */
  async function revoke(controller: Controller, id: SensitiveId): Promise<void> {
    const key = `${controller.id}:${id}`;
    optimistic.set(key, { on: false, busy: true });
    renderAll();
    try {
      if (id === "shell") await desktop.revokeShell(controller.id);
      else await desktop.revokeFiles(controller.id);
      store.forget(controller.id, id);
    } catch (error) {
      host.fail(error);
    }
    optimistic.delete(key);
    await ctx.refresh();
  }

  // The rows of the permissions window, which serve the device whose window is open.
  let windowPeer: string | undefined;
  const windowRows = Object.fromEntries(sensitiveIds.map(id => [id, sensitiveRow(host, id, {
    onSwitch: (on, input) => {
      const controller = windowPeer ? controllerOf(windowPeer) : undefined;
      if (!controller) return;
      if (on) void grant(controller, id, store.lastKind(id), input, false);
      else void revoke(controller, id);
    },
    onDuration: (kind, from) => {
      const controller = windowPeer ? controllerOf(windowPeer) : undefined;
      if (controller) void grant(controller, id, kind, from, true);
    },
    onFolders: id === "files" ? from => {
      const controller = windowPeer ? controllerOf(windowPeer) : undefined;
      const until = controller?.files?.until;
      if (!controller || until === undefined) return;
      // New folders keep the end that Files has now.
      const minutes = until === "untilOff" ? null : Math.max(1, Math.ceil((until - Date.now() / 1000) / 60));
      chooseFiles(controller, from, undefined, minutes, filesOf(controller), true);
    } : undefined,
  })])) as Record<SensitiveId, SensitiveRow>;
  const windowGroup = sensitiveGroup(t, sensitiveIds.map(id => windowRows[id]));
  ctx.track(() => {
    windowGroup.retranslate();
    for (const id of sensitiveIds) windowRows[id].retranslate();
  }, false);

  /** The list that the app recommends for a device of the person's own, for the name of a level that equals it. */
  function recommendedList(): CapabilityId[] | undefined {
    const level = ctx.overview?.thisDevice.recommendedLevel;
    return level?.kind === "custom" ? level.capabilities : undefined;
  }

  function permissionsTarget(controller: Controller): PermissionsTarget {
    const overview = ctx.overview?.thisDevice;
    return {
      key: controller.id, name: controller.name, registry: registry(), level: controller.permissions.level, custom: controller.permissions.custom,
      owner: overview ? { recommended: overview.recommendedLevel, other: overview.pairingLevel } : undefined,
    };
  }

  function renderWindow(): void {
    const controller = windowPeer ? controllerOf(windowPeer) : undefined;
    if (!controller || capabilityWindow.openFor() !== controller.id) return;
    capabilityWindow.update(permissionsTarget(controller));
    for (const id of sensitiveIds) windowRows[id].set(sensitiveState(controller, id));
  }

  /** The rows of the list draw again with what is on its way, without waiting for the app. */
  const rowRenders = new Map<string, () => void>();
  function renderAll(): void {
    for (const render of rowRenders.values()) render();
    renderWindow();
  }

  function openPermissions(peer: string, focus?: SensitiveId, from?: HTMLElement): void {
    const controller = controllerOf(peer);
    if (!controller) return;
    windowPeer = controller.id;
    for (const id of sensitiveIds) windowRows[id].set(sensitiveState(controller, id));
    capabilityWindow.open(permissionsTarget(controller), from ?? levelButtons.get(peer) ?? ctx.allowButton, {
      onChange: level => setPermissions(controller, level).catch(() => undefined),
      // A level without the mailbox deletes what waits for that device, so the window asks first when something does.
      question: level => {
        const current = controllerOf(peer);
        const pending = mailboxOf({ peer })?.pending ?? 0;
        return current?.permissions.mailbox && !levelAllows(level, "mailbox") && pending > 0
          ? { question: t("mailboxOffConfirm"), detail: fill(t("mailboxOffDetail"), { n: pending }) } : undefined;
      },
      sensitive: windowGroup.root,
      focus: focus ? () => windowRows[focus].highlight() : undefined,
    });
    host.refreshIcons();
  }

  /** The end of a mark in a row, as it follows the name: `no limit`, `until 18:00`. */
  function markWhen(until: FilesUntil): string {
    const when = untilText(t, host.language(), until);
    return when.charAt(0).toLocaleLowerCase(host.language()) + when.slice(1);
  }

  /** The tip of a mark: what it is, and since when this device gave it, when it knows. */
  function markTip(controller: Controller, id: SensitiveId, words: string): string {
    const since = store.record(controller.id, id)?.since;
    if (since === undefined) return words;
    const time = formatClock(since, host.language());
    return `${words}. ${fill(t(isToday(since) ? "sensSinceToday" : "sensSinceDay"), { time })}`;
  }

  function controllerRow(controller: Controller): Row<Controller> {
    let current = controller;
    const detail = h("span", { class: "setting-note" });
    // The level is one button that names it and opens the window where everything changes.
    const levelIcons = h("span", { class: "level-icons", "aria-hidden": "true" }, ...levels.map(item => icon(item.icon)));
    const levelWords = h("span", { class: "level-word" });
    const levelShort = h("span", { class: "level-short" });
    const levelButton = actionButton({
      label: [levelIcons, levelWords, levelShort], trailing: "chevron-down", class: "level-button",
      attributes: { "aria-haspopup": "dialog" },
      onClick: () => openPermissions(current.id, undefined, levelButton),
    });
    const levelTip = tip({}, levelButton);
    levelButtons.set(controller.id, levelButton);
    // One amber mark for each sensitive permission that is on, with its own end. It opens the window at its row.
    const marks = sensitiveIds.map(id => {
      // The name goes first when the row is short of room (`data-compact="marks"`); the icon still says which one it is.
      const name = h("span", { class: "mark-name" });
      const when = h("span", { class: "mark-when" });
      const words = h("span", { class: "mark-words" }, name, when);
      const mark = chip({ label: words, icon: sensitiveIcon(id), class: "sensitive-mark", attributes: { "data-sensitive": id } });
      mark.addEventListener("click", () => openPermissions(current.id, id, mark));
      const wrapper = tip({}, mark);
      const slide = h("span", { class: "sensitive-slide", inert: true }, h("span", {}, wrapper));
      return { id, name, when, mark, wrapper, slide };
    });
    const markBox = h("div", { class: "sensitive-marks" }, ...marks.map(({ slide }) => slide));
    const mailbox = mailboxButton();
    mailbox.button.addEventListener("click", () => host.openMailbox({ peer: current.id }, current.name, null, mailbox.button));
    const more = moreMenu({
      label: t("deviceMore"), class: "outlined", fail: error => host.fail(error), refreshIcons: () => host.refreshIcons(),
      choices: () => [{
        glyph: "user-minus", label: t("removeAccess"), danger: true, question: t("removeConfirm"), run: () => removeController(current),
      }],
    });
    const text = h("div", { class: "device-row-text" }, oneLine(h("strong", {}, controller.name)), detail);
    const root = h("div", { class: "device-row controller-row" },
      kindIcon(controller.kind), text, levelTip, markBox, mailbox.root, more.root);
    /**
     * The row is one line, and it shows whole words or icons, never cut words. `need` holds the width that the row
     * without its name takes at each stage: all words, the marks without their names, the level as its icon too
     * (Custom keeps its count), then the marks as icons. A copy of the row measures it outside the layout, so the stage follows only the width of the row, and
     * a hover or a stage change can never measure again and flicker.
     */
    const stages = ["", "marks", "level", "all"] as const;
    let need: number[] = [];
    const measure = (): void => {
      if (!root.isConnected || !root.parentElement) return;
      const probe = root.cloneNode(true) as HTMLElement;
      probe.querySelector(".device-row-text")?.remove();
      probe.classList.add("row-probe");
      probe.setAttribute("aria-hidden", "true");
      root.parentElement.append(probe);
      need = stages.map(stage => {
        if (stage) probe.setAttribute("data-compact", stage); else probe.removeAttribute("data-compact");
        return probe.getBoundingClientRect().width;
      });
      probe.remove();
    };
    const fit = (): void => {
      if (root.clientWidth === 0) return;
      if (need.length === 0) measure();
      if (need.length === 0) return;
      const gap = parseFloat(getComputedStyle(root).columnGap) || 0;
      const room = root.clientWidth - MIN_NAME_WIDTH - gap;
      const at = need.findIndex(width => width <= room);
      const stage = stages[at === -1 ? stages.length - 1 : at];
      if ((root.getAttribute("data-compact") ?? "") === stage) return;
      if (stage) root.setAttribute("data-compact", stage); else root.removeAttribute("data-compact");
    };
    const refit = (): void => { need = []; fit(); };
    new ResizeObserver(fit).observe(root);

    function render(): void {
      const next = current;
      const level = next.permissions.level;
      const total = registry().length;
      root.setAttribute("data-level", level.kind);
      fadeText(levelWords, levelWord(t, level, level.kind, total, next.permissions.custom, recommendedList()));
      setText(levelShort, level.kind === "custom" ? fill(t("levelCustomShort"), { n: level.capabilities.length, m: total }) : "");
      const levelName = levelWord(t, level, level.kind, total, next.permissions.custom, recommendedList());
      const levelTipText = `${levelName}. ${fill(t("levelChange"), { name: next.name })}`;
      setAttribute(levelButton, "aria-label", levelTipText);
      setTip(levelTip, `${t(levelOf(level.kind).hint)}`);
      for (const { id, name, when, mark, wrapper, slide } of marks) {
        const state = sensitiveState(next, id);
        const on = state.on && state.until !== undefined;
        slide.toggleAttribute("data-open", on);
        slide.inert = !on;
        if (!on) continue;
        setText(name, `${t(sensitiveLabel(id))} · `);
        fadeText(when, markWhen(state.until!));
        const label = `${t(sensitiveLabel(id))} · ${markWhen(state.until!)}`;
        setAttribute(mark, "aria-label", label);
        setTip(wrapper, markTip(next, id, label));
      }
      refit();
      // The words fade to their new text, so the row is measured once more after they did.
      window.setTimeout(refit, 400);
    }
    rowRenders.set(controller.id, render);

    return {
      root,
      update(next) {
        current = next;
        levelButtons.set(next.id, levelButton);
        rowRenders.set(next.id, render);
        fadeText(detail, next.connected ? t("connectedNow")
          : next.lastAccess === null ? t("noAccessYet") : fill(t("lastAccess"), { age: elapsed(next.lastAccess) }));
        more.setLabel(t("deviceMore"));
        // The mailbox shows once the person here turned it on for that device. Its place stays, so the rows line up.
        mailbox.root.toggleAttribute("data-absent", !next.permissions.mailbox);
        mailbox.button.inert = !next.permissions.mailbox;
        mailbox.set(mailboxOf({ peer: next.id })?.unread ?? 0);
        render();
        if (windowPeer === next.id) renderWindow();
      },
      dispose() {
        rowRenders.delete(current.id);
        levelButtons.delete(current.id);
      },
    };
  }

  /**
   * Notes the grants the app holds now. A grant that is gone after its end ended by itself: the bell tells it once,
   * and its row says so until it is given again. A grant that went before its end was taken back, so it is forgotten.
   */
  function trackGrants(controllers: Controller[]): void {
    const now = Date.now() / 1000;
    const known = new Set(controllers.map(({ id }) => id));
    for (const peer of store.peers()) if (!known.has(peer)) store.forget(peer);
    let soonest: number | undefined;
    for (const controller of controllers) {
      for (const id of sensitiveIds) {
        const until = id === "shell" ? controller.shell?.until : controller.files?.until;
        if (until !== undefined) {
          store.seen(controller.id, id, until);
          if (typeof until === "number" && until > now) soonest = Math.min(soonest ?? until, until);
          continue;
        }
        const record = store.record(controller.id, id);
        if (!record) continue;
        if (typeof record.end !== "number" || record.end > now + END_GRACE || now - record.end > ENDED_KEEP) {
          store.forget(controller.id, id);
          continue;
        }
        if (record.told || optimistic.has(`${controller.id}:${id}`)) continue;
        store.told(controller.id, id);
        void desktop.recordNotification("info", id === "shell" ? "shellExpiredNotice" : "filesExpiredNotice", {
          device: controller.name, time: formatClock(record.end, host.language()),
          detail: id === "shell" ? "shellExpiredDetail" : "filesExpiredDetail",
        }, `permissions:${controller.id}:${id}`).catch(() => undefined);
      }
    }
    // The list reads again a moment after the next end, so a grant that ends goes off while the view shows it.
    if (soonest !== nextEnd) {
      nextEnd = soonest;
      window.clearTimeout(endTimer);
      if (soonest !== undefined) {
        endTimer = window.setTimeout(() => {
          nextEnd = undefined;
          void ctx.refresh();
        }, Math.min(2 ** 31 - 1, (soonest - now) * 1000 + 3000));
      }
    }
  }
  let endTimer: number | undefined;

  /** A change to the keys file that a shell may have made. It stays until the person dismisses it. */
  function warningRow(warning: WarningItem): Row<WarningItem> {
    let current = warning;
    const dismiss = ctx.iconButton(t("keysDismiss"), "x");
    dismiss.button.addEventListener("click", () => {
      void desktop.dismissKeysWarning(Number(current.id)).catch(error => host.fail(error)).then(() => ctx.refresh());
    });
    const text = h("span", { class: "setting-note" });
    return {
      root: h("div", { class: "device-row keys-warning", role: "alert" },
        icon("triangle-alert"), h("div", { class: "device-row-text" }, text), dismiss.root),
      update(next) {
        current = next;
        setText(text, `${fill(t("keysChanged"), { name: next.name })} · ${formatMoment(next.time, host.language())}`);
      },
    };
  }
  return { setPermissions, controllerRow, warningRow, registry, trackGrants, openPermissions, sensitive: store };
}
