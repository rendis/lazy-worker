import { type SavedAction, type ActionSchedule, desktop, type RemoteDevice } from "../bridge/desktop";
import { type Target } from "./device-actions";
import { type Message } from "../i18n/messages";
import { fill, h, icon } from "../ui/dom";
import { setHidden, fadeText } from "../ui/motion";
import { moreMenu } from "../ui/menus";
import { formatClock } from "../ui/time";
import type { DevicesContext } from "./device-context";
import { type Row } from "./device-context";

/** How long the confirmation of a copied command shows, in milliseconds. */
/** How often the actions of an open device are read, in milliseconds. */
const actionPoll = 5000;
type ActionsState = {
  /** What the device itself said about the Actions permission, once it has answered. */
  permitted?: boolean;
  actions?: SavedAction[];
  /** The code that ended the last read. */
  error?: string;
};
/** What this part gives the others (the type is written out so the parts do not depend on each other's inferred types). */
export type ActionRowsApi = {
  watchActions: (now?: boolean) => void;
  refreshActions: () => Promise<void>;
  actionSignature: (action: SavedAction) => string;
  actionRow: (device: { id: string; name: string; } | undefined) => (action: SavedAction) => Row<SavedAction>;
  filterActions: (actions: readonly SavedAction[], query: string) => SavedAction[];
  actionCount: (list: readonly SavedAction[]) => string;
  readActions: (id: string) => Promise<void>;
  actionsOf: (id: string) => ActionsState;
  readLocalActions: () => Promise<void>;
};

export function mountActionRows(ctx: DevicesContext): ActionRowsApi {
  const { t, host, elapsed, windows, iconButton, oneLine, watchedSessionDevices, deviceList, isOpen } = ctx;

  const actionStates = new Map<string, ActionsState>();
  const readingActions = new Set<string>();
  let actionTicker: number | undefined;

  /** The actions whose name has `query` in it. The query is already lowercase. */
  function filterActions(actions: readonly SavedAction[], query: string): SavedAction[] {
    return query === "" ? [...actions] : actions.filter(action =>
      action.name.toLocaleLowerCase().includes(query) || (action.description ?? "").toLocaleLowerCase().includes(query));
  }

  /** `2 actions · next 02:00`, `1 action`, or `No actions`. */
  function actionCount(list: readonly SavedAction[]): string {
    const base = list.length === 0 ? t("actionCountNone")
      : list.length === 1 ? t("actionCountOne") : fill(t("actionCountMany"), { count: list.length });
    const next = list.flatMap(action => action.nextRun === null ? [] : [action.nextRun]);
    return next.length ? `${base} · ${fill(t("actionsNextSummary"), { time: formatClock(Math.min(...next), host.language()) })}` : base;
  }

  function weekday(day: number): string {
    const index = Number.isFinite(day) ? ((Math.trunc(day) % 7) + 7) % 7 : 0;
    // 7 January 2024 is a Sunday.
    return new Date(2024, 0, 7 + index).toLocaleDateString(host.language(), { weekday: "long" });
  }

  function scheduleText(schedule: ActionSchedule | null): string {
    if (schedule === null) return t("actionManual");
    if (schedule.kind === "daily") return fill(t("actionDaily"), { time: schedule.time });
    if (schedule.kind === "weekly") return fill(t("actionWeekly"), { day: weekday(schedule.day), time: schedule.time });
    return fill(t("actionOnce"), { time: formatClock(schedule.at, host.language()) });
  }

  /** The schedule, who set it when this is the device itself, and how the last run went. */
  function actionText(action: SavedAction, own: boolean): string {
    const parts = [scheduleText(action.schedule)];
    if (own && action.schedule && action.scheduledBy) {
      parts.push(action.scheduledBy === "local" ? t("actionSetHere")
        : action.scheduledByName ? fill(t("actionSetBy"), { name: action.scheduledByName }) : t("actionSetByOther"));
    }
    const last = action.lastRun;
    if (last) {
      const key: Message = last.ok ? "actionLastOk" : last.timedOut ? "actionLastTimedOut" : "actionLastFailed";
      parts.push(fill(t(key), { age: elapsed(last.end) }));
    }
    return parts.join(" · ");
  }

  /** Runs an action and opens the window of its result. A device that refuses, or an action that is busy, says so as a notice. */
  async function startRun(target: Target, action: SavedAction, trigger: HTMLElement): Promise<void> {
    try {
      const { runId } = await desktop.runAction(target.id, action.id);
      windows.openRun(target, action, runId, trigger);
    } catch (error) {
      if (error === "notPermitted" && target.id !== null) actionsOf(target.id).permitted = false;
      else host.fail(error);
    }
    void refreshActions();
  }

  async function deleteAction(action: SavedAction): Promise<void> {
    ctx.confirming = undefined;
    try {
      await desktop.deleteAction(action.id);
    } catch (error) {
      host.fail(error);
    }
    await readLocalActions();
  }

  /** The row of an action. Its own device also edits and deletes it. Another device only runs and schedules it. */
  function actionRow(device: { id: string; name: string } | undefined): (action: SavedAction) => Row<SavedAction> {
    const target = (): Target => device ?? { id: null, name: "" };
    return action => {
      let latest = action;
      const name = h("strong", {}, action.name);
      const description = h("span", { class: "setting-note action-description" });
      const summary = h("span", { class: "setting-note" });
      const schedule = iconButton(fill(t("scheduleAction"), { action: action.name }), "calendar-clock", "outlined schedule-action");
      schedule.button.setAttribute("aria-haspopup", "dialog");
      const run = ctx.appOpenButton();
      // A row shows its two main actions, Schedule and Run. Its own device also edits and deletes it, from the one More menu.
      const more: ReturnType<typeof moreMenu> | false = !device && moreMenu({
        label: fill(t("actionMore"), { action: action.name }),
        class: "outlined",
        fail: error => host.fail(error),
        choices: () => [
          { glyph: "pencil", label: t("edit"), run: (): void => windows.openForm(latest, more ? more.button : run.button) },
          { glyph: "trash-2", label: t("deleteActionAccept"), question: t("deleteActionConfirm"), danger: true, run: () => deleteAction(latest) },
        ],
      });
      const controls = h("div", { class: "device-end" }, schedule.root, run.root, more && more.root);
      const root = h("div", { class: "device-row", "data-action-id": action.id },
        h("span", { class: "action-icon" }, icon("square-terminal")),
        h("div", { class: "device-row-text" }, oneLine(name), description, summary), controls);
      schedule.button.addEventListener("click", () => windows.openSchedule(target(), latest, schedule.button));
      run.button.addEventListener("click", () => void startRun(target(), latest, run.button));
      return {
        root,
        update(current) {
          latest = current;
          const about = current.description ?? "";
          setHidden(description, about === "");
          if (about !== "") fadeText(description, about);
          fadeText(summary, actionText(current, device === undefined));
          root.toggleAttribute("data-failed", current.notifyOnFailure && current.lastRun !== null && !current.lastRun.ok);
          const label = fill(t("runAction"), { action: current.name });
          run.set(label, current.busy ? t("runRunning") : t("runNow"), current.busy);
          if (run.button.disabled !== current.busy) run.button.disabled = current.busy;
        },
      };
    };
  }

  const actionSignature = (action: SavedAction): string => JSON.stringify([host.language(), action.name]);

  function actionsOf(id: string): ActionsState {
    let state = actionStates.get(id);
    if (!state) {
      state = {};
      actionStates.set(id, state);
    }
    return state;
  }

  /** Reads the actions of this device. */
  async function readLocalActions(): Promise<void> {
    try {
      ctx.localActions = await desktop.listActions();
      ctx.localActionsError = undefined;
    } catch (error) {
      ctx.localActionsError = typeof error === "string" ? error : "actionsUnavailable";
    }
    ctx.render();
  }

  /** Reads the actions of one device. A device that has a read in progress is skipped. */
  async function readActions(id: string): Promise<void> {
    if (readingActions.has(id)) return;
    readingActions.add(id);
    const state = actionsOf(id);
    try {
      // The device's own answer says whether it allowed actions, so a refused request is not sent again and again.
      if (state.permitted !== true) state.permitted = (await desktop.remoteSession(id)).permissions.actions === true;
      if (state.permitted) {
        state.actions = await desktop.remoteListActions(id);
        state.error = undefined;
      } else {
        state.actions = undefined;
        state.error = undefined;
      }
    } catch (error) {
      if (error === "notPermitted") {
        state.permitted = false;
        state.actions = undefined;
        state.error = undefined;
      } else {
        state.error = typeof error === "string" ? error : "remoteFailed";
      }
    } finally {
      readingActions.delete(id);
    }
    ctx.render();
  }

  /** The devices whose actions the user can see now: the view and the device row are open. */
  function watchedActionDevices(): RemoteDevice[] {
    return watchedSessionDevices();
  }

  /** Starts or stops the reading of actions. It reads at once when it starts, and when `now` says so. */
  function watchActions(now = false): void {
    const viewing = !deviceList.closest("[hidden]") && ctx.overview !== undefined;
    const own = viewing && isOpen("this");
    const wanted = watchedActionDevices();
    if (!own && wanted.length === 0) {
      if (actionTicker !== undefined) window.clearInterval(actionTicker);
      actionTicker = undefined;
      return;
    }
    const read = (): void => {
      if (!deviceList.closest("[hidden]") && isOpen("this")) void readLocalActions();
      for (const device of watchedActionDevices()) void readActions(device.id);
    };
    const starting = actionTicker === undefined;
    actionTicker ??= window.setInterval(() => {
      if (deviceList.closest("[hidden]")) watchActions();
      else read();
    }, actionPoll);
    if (starting || now) read();
  }

  /** Reads again what a change may have touched: this device, and the devices whose actions are shown. */
  async function refreshActions(): Promise<void> {
    await Promise.all([readLocalActions(), ...watchedActionDevices().map(device => readActions(device.id))]);
  }
  return { watchActions, refreshActions, actionSignature, actionRow, filterActions, actionCount, readActions, actionsOf, readLocalActions };
}
