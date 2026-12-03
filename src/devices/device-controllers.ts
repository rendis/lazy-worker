import { type Controller, type AccessLevel, desktop, type DeclaredCapability, type ShellState, levelAllows, type ControllerPermission } from "../bridge/desktop";
import { levelChoice } from "./device-capabilities";
import { type FilesGrant } from "../bridge/files";
import { type Message } from "../i18n/messages";
import { fill, h, icon, setAttribute, setText } from "../ui/dom";
import { fadeText, only } from "../ui/motion";
import { tip } from "../ui/ui";
import { formatClock, formatMoment } from "../ui/time";
import type { DevicesContext } from "./device-context";
import { type Row, type WarningItem } from "./device-context";

/** The least width the name of a controller keeps before the row gives up words. */
const MIN_NAME_WIDTH = 100;
/** The width a name in a controller row keeps before the level and the chips give up their words, in pixels. */
/**
 * What the person here allows apart from the level: the screen, and what is granted for a time. `hint` says in one
 * sentence what it allows, as the tip of the chip.
 */
const permissions: { id: Exclude<ControllerPermission, "mailbox">; icon: string; label: Message; hint?: Message }[] = [
  { id: "screen", icon: "monitor", label: "permScreen", hint: "permScreenHint" },
  { id: "files", icon: "folder", label: "permFiles", hint: "permFilesHint" },
  { id: "shell", icon: "terminal", label: "permShell", hint: "permShellHint" },
];
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type ControllersApi = {
  setPermissions: (controller: Controller, level: AccessLevel, screen: boolean) => Promise<void>;
  controllerRow: (controller: Controller) => Row<Controller>;
  warningRow: (warning: WarningItem) => Row<WarningItem>;
  registry: () => DeclaredCapability[];
};

export function mountControllers(ctx: DevicesContext): ControllersApi {
  const { host, t, confirmAsk, mailboxOf, capabilityWindow, shells, fileGrants, mailboxButton, iconButton, oneLine, kindIcon, elapsed, setTip } = ctx;


  /** Saves the level and the screen of a device. A level without the mailbox drops what waits for that device. */
  async function setPermissions(controller: Controller, level: AccessLevel, screen: boolean): Promise<void> {
    try {
      await desktop.setPeerPermissions(controller.id, { level, screen });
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

  async function removeController(controller: Controller): Promise<void> {
    ctx.confirming = undefined;
    try {
      await desktop.removePeer(controller.id);
    } catch (error) {
      host.fail(error);
    }
    await ctx.refresh();
  }

  /** Ends the shell of a device now. */
  async function revokeShell(controller: Controller): Promise<void> {
    ctx.confirming = undefined;
    try {
      await desktop.revokeShell(controller.id);
    } catch (error) {
      host.fail(error);
    }
    await ctx.refresh();
  }

  /** Stops sharing files with a device now. Its transfers in progress end. */
  async function revokeFiles(controller: Controller): Promise<void> {
    ctx.confirming = undefined;
    try {
      await desktop.revokeFiles(controller.id);
    } catch (error) {
      host.fail(error);
    }
    await ctx.refresh();
  }

  /** `until 17:00` for files that have an end, and `until off` for those that do not. */
  function filesChipText(files: FilesGrant): string {
    return files.until === "untilOff" ? t("permFilesUntilOff")
      : fill(t("permFilesUntil"), { time: formatClock(files.until, host.language()) });
  }

  /** `until 17:00` for a shell that has an end, and `until off` for one that does not. */
  function shellChipText(shell: NonNullable<ShellState>): string {
    return shell.until === "untilOff" ? t("permShellUntilOff")
      : fill(t("permShellUntil"), { time: formatClock(shell.until, host.language()) });
  }

  function controllerRow(controller: Controller): Row<Controller> {
    let current = controller;
    const detail = h("span", { class: "setting-note" });
    const shellConfirm = confirmAsk(t("shellOffConfirm"), t("shellTurnOff"), () => { void revokeShell(current); }, () => {
      ctx.confirming = undefined;
      ctx.render();
      shellChip?.focus();
    });
    let shellChip: HTMLButtonElement | undefined;
    const filesConfirm = confirmAsk(t("filesOffConfirm"), t("filesTurnOff"), () => { void revokeFiles(current); }, () => {
      ctx.confirming = undefined;
      ctx.render();
      filesChip?.focus();
    });
    let filesChip: HTMLButtonElement | undefined;
    // A level without the mailbox deletes what waits for that device, so the row asks first when something does.
    let waiting: AccessLevel | undefined;
    const mailboxOffText = h("span");
    const mailboxConfirm = confirmAsk(mailboxOffText, t("mailboxTurnOff"), () => {
      ctx.confirming = undefined;
      const level = waiting;
      waiting = undefined;
      if (level) void setPermissions(current, level, current.permissions.screen).catch(() => undefined);
    }, () => {
      ctx.confirming = undefined;
      waiting = undefined;
      ctx.render();
      level.group.querySelector<HTMLButtonElement>("[aria-pressed=true]")?.focus();
    }, t("mailboxKeep"));
    /** Applies a level, or asks first when it ends a mailbox that holds something. */
    const apply = (next: AccessLevel): Promise<void> => {
      if (current.permissions.mailbox && !levelAllows(next, "mailbox") && (mailboxOf({ peer: current.id })?.pending ?? 0) > 0) {
        waiting = next;
        ctx.confirming = `mailbox:${current.id}`;
        ctx.render();
        mailboxConfirm.no.focus();
        return Promise.resolve();
      }
      return setPermissions(current, next, current.permissions.screen);
    };
    const level = levelChoice(t, (kind, from) => {
      if (kind !== "custom") {
        if (kind !== current.permissions.level.kind) void apply({ kind }).catch(() => undefined);
        return;
      }
      // Custom brings back its last list at once, and opens its window each time, so the person changes the list there.
      const list = current.permissions.level.kind === "custom" ? current.permissions.level.capabilities : current.permissions.custom;
      if (current.permissions.level.kind !== "custom") void apply({ kind: "custom", capabilities: list }).catch(() => undefined);
      capabilityWindow.open(current.name, registry(), list, from, capabilities => apply({ kind: "custom", capabilities }));
    });
    const chips = permissions.map(permission => {
      const label = h("span", { class: "chip-label" }, t(permission.label));
      // The time that a shell or files end at, as a short suffix. The label and the suffix stay on one line.
      const suffix = h("span", { class: "chip-suffix" });
      const chip = h("button", {
        type: "button", class: "permission-chip", "aria-pressed": "false", "aria-label": t(permission.label),
      }, icon(permission.icon), label, suffix);
      const wrapper = tip({}, chip);
      if (permission.id === "shell") shellChip = chip;
      if (permission.id === "files") filesChip = chip;
      chip.addEventListener("click", () => {
        const on = chip.getAttribute("aria-pressed") === "true";
        if (permission.id === "screen") {
          void setPermissions(current, current.permissions.level, !on).catch(() => undefined);
        } else if (on) {
          // Turning the shell or the files off asks first, in the row.
          ctx.confirming = `${permission.id}:${current.id}`;
          ctx.render();
          (permission.id === "shell" ? shellConfirm : filesConfirm).no.focus();
        } else if (permission.id === "shell") {
          shells.open({ id: current.id, name: current.name }, chip);
        } else {
          fileGrants.open({ id: current.id, name: current.name }, chip);
        }
      });
      return { permission, chip, suffix, wrapper };
    });
    // Each chip says what it allows, and with a short chip its name, in its tip. The shell has its own window, which says it.
    const chipBox = h("div", { class: "permission-chips" }, ...chips.map(({ wrapper }) => wrapper));
    const mailbox = mailboxButton();
    mailbox.button.addEventListener("click", () => host.openMailbox({ peer: current.id }, current.name, null, mailbox.button));
    const remove = iconButton(fill(t("removeController"), { device: controller.name }), "user-minus");
    const removeAsk = confirmAsk(t("removeConfirm"), t("removeAccess"), () => { void removeController(current); }, () => {
      ctx.confirming = undefined;
      ctx.render();
      remove.button.focus();
    });
    const confirm = removeAsk.root;
    const offConfirm = shellConfirm.root;
    const filesOffConfirm = filesConfirm.root;
    const mailboxOffConfirm = mailboxConfirm.root;
    remove.button.addEventListener("click", () => {
      ctx.confirming = current.id;
      ctx.render();
      removeAsk.no.focus();
    });
    const text = h("div", { class: "device-row-text" }, oneLine(h("strong", {}, controller.name)), detail);
    const root = h("div", { class: "device-row controller-row" },
      kindIcon(controller.kind),
      text,
      level.group, chipBox, mailbox.root, remove.root, confirm, offConfirm, filesOffConfirm, mailboxOffConfirm);
    /**
     * The row is one line, and it shows whole words or icons, never cut words. `need` holds the width that the row
     * without its name takes at each stage: all words, the level as icons (Custom keeps its
     * count), then the chips as icons too. A copy of the row measures it outside the layout, so the stage follows only the width of the row, and a
     * hover or a stage change can never measure again and flicker.
     */
    const stages = ["", "level", "all"] as const;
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
    return {
      root,
      update(next) {
        current = next;
        fadeText(detail, next.connected ? t("connectedNow")
          : next.lastAccess === null ? t("noAccessYet") : fill(t("lastAccess"), { age: elapsed(next.lastAccess) }));
        level.show(next.permissions.level, registry().length, next.permissions.custom);
        for (const { permission, chip, suffix, wrapper } of chips) {
          const on = next.permissions[permission.id] === true;
          setAttribute(chip, "aria-pressed", String(on));
          chip.toggleAttribute("data-on", on);
          const name = t(permission.label);
          const until = permission.id === "shell" ? next.shell?.until : permission.id === "files" ? next.files?.until : undefined;
          const full = until === undefined ? name
            : permission.id === "shell" ? shellChipText(next.shell!) : filesChipText(next.files!);
          const when = until === undefined ? "" : until === "untilOff" ? "∞" : formatClock(until, host.language());
          fadeText(suffix, when);
          // A date and a time (`11/25, 02:00`) take the room of the word, which the tip and the label of the button keep.
          chip.toggleAttribute("data-long", when.length > 5);
          setAttribute(chip, "aria-label", full);
          setTip(wrapper, permission.hint ? `${full}. ${t(permission.hint)}` : full);
        }
        const removing = ctx.confirming === next.id;
        const turningOff = ctx.confirming === `shell:${next.id}`;
        const turningFilesOff = ctx.confirming === `files:${next.id}`;
        const turningMailboxOff = ctx.confirming === `mailbox:${next.id}`;
        fadeText(mailboxOffText, fill(t("mailboxOffConfirm"), { n: mailboxOf({ peer: next.id })?.pending ?? 0 }));
        const normal = [level.group, chipBox, mailbox.root, remove.root];

        only([...normal, confirm, offConfirm, filesOffConfirm, mailboxOffConfirm],
          removing ? [confirm] : turningOff ? [offConfirm] : turningFilesOff ? [filesOffConfirm]
            : turningMailboxOff ? [mailboxOffConfirm] : normal);
        // The mailbox shows once the person here turned it on for that device. Its place stays, so the chips of every row line up.
        mailbox.root.toggleAttribute("data-absent", !next.permissions.mailbox);
        mailbox.button.inert = !next.permissions.mailbox;
        mailbox.set(mailboxOf({ peer: next.id })?.unread ?? 0);
        refit();
        // The times fade to their new text, so the row is measured once more after they did.
        window.setTimeout(refit, 400);
      },
    };
  }

  /** A change to the keys file that a shell may have made. It stays until the person dismisses it. */
  function warningRow(warning: WarningItem): Row<WarningItem> {
    let current = warning;
    const dismiss = iconButton(t("keysDismiss"), "x");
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
  return { setPermissions, controllerRow, warningRow, registry };
}
