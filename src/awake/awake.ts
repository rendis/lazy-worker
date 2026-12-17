import "./awake.css";
import { tabset } from "../ui/tabs";
import { mountCaffeinateForm } from "./caffeinate-form";
import { incompleteRunFor, mountRunFor, type RunForControl } from "../ui/run-for";
import {
  desktop, type CaffeinateSettings, type LidMode, type LidStatus, type Preferences, type RunFor, type Statuses,
} from "../bridge/desktop";
import { messages, type Message } from "../i18n/messages";
import { setAttribute, setCollapse, setDisabled, setText } from "../ui/dom";
import { copyButton } from "../ui/ui";
import type { ToolId } from "../bridge/tools";
import { askPermission } from "../ui/permission";

/** The places of a view that a notice can name, as far as Awake uses them. */
type AwakeTarget = "activity" | "caffeinate";
/** The settings of Awake that the frame saves, with the pending changes of the view. */
type AwakeKey = "activityRun" | "schedule" | "activityAwake";

/** What the frame gives Awake: the words, the settings, the status, the save queue, and the notice of a view. */
export type AwakeHost = {
  translate(key: Message): string;
  /** The settings as shown, with the changes that wait to be saved. */
  preferences(): Preferences;
  /** The settings as the device keeps them. */
  saved(): Preferences;
  /** Records what the device already holds, in the saved settings and, with `shown`, in the shown ones. */
  remember(patch: Partial<Preferences>, shown?: boolean): void;
  statuses(): Statuses;
  setStatuses(current: Statuses): void;
  /** Drops a status read that is still on its way, so it cannot overwrite a newer answer. */
  invalidateStatus(): void;
  ready(): boolean;
  loaded(): boolean;
  /** The end of the save queue, for what must wait for the saves before it. */
  queue(): Promise<void>;
  enqueue(task: () => Promise<void>): void;
  /** Saves a setting through the frame, as a change of the Activity view. */
  change(key: AwakeKey, apply: (current: Preferences) => Preferences): void;
  clearFeedback(target: AwakeTarget): void;
  setFeedback(target: AwakeTarget, message: Message): void;
  /** Lets a notice that the person dismissed show again. */
  reopenFeedback(target: AwakeTarget): void;
  dropFailures(tool: ToolId): void;
  errorMessage(error: unknown, fallback: Message): Message;
  runProgress(steps: { label: () => string; run: () => Promise<void> }[]): Promise<void>;
  renderFeedback(): void;
  renderStatus(): void;
  renderPendingPreferences(): void;
};

function element<T extends HTMLElement = HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

/**
 * Awake: Keep awake (Caffeinate) and Appear active (Activity). Each keeps its own form, its own saves, and its own
 * Run for. The frame owns the settings, the status, and the notices, and this module reaches them through `host`.
 */
export function mountAwake(host: AwakeHost) {
  const caffeinate = mountCaffeinateForm();
  const body = document.querySelector<HTMLElement>(".module-body.awake")!;
  const tools = ["caffeinate", "activity"] as const;
  // The frame has mounted each tool's controls (`toolPills`) at the head of its card.
  const tabs = tabset({
    id: "awake", natural: true, summaries: true, label: messages.en.awake,
    // Preferences load after this view mounts. The page translates the tab titles along with its other data-text.
    translate: key => messages.en[key],
    tabs: tools.map(id => {
      const panel = body.querySelector<HTMLElement>(`[data-tool-card="${id}"]`)!;
      return { id, title: id, panel };
    }),
  });
  tabs.bar.toggleAttribute("data-fit", true);
  body.append(tabs.bar, tabs.panels);
  // The sidebar returns to the current tab. An explicit tool link in Home opens that tool.
  for (const link of document.querySelectorAll<HTMLElement>("main [data-view]")) {
    const id = link.dataset.view;
    if (id === "caffeinate" || id === "activity") link.addEventListener("click", () => tabs.select(id));
  }
  const scheduleForm = element<HTMLFormElement>("schedule-form");
  const activityRun = mountRunFor({
    host: element("activity-run-for"), id: "activity", offers: ["untilStopped", "timer", "process", "schedule"], schedule: scheduleForm,
    onChange: () => queueActivityRun(activityRun),
  });
  // Let each duration take the space its translated name needs within the session column.
  for (const modes of body.querySelectorAll(".run-for-modes")) modes.toggleAttribute("data-fit", true);
  // The setup guide offers every choice of the view, for both tools, and saves through the same settings.
  const onboardingStart = element<HTMLInputElement>("onboarding-start");
  const onboardingEnd = element<HTMLInputElement>("onboarding-end");
  const onboardingRun = mountRunFor({
    host: element("onboarding-run-for"), id: "onboarding", offers: ["untilStopped", "timer", "process", "schedule"],
    schedule: element<HTMLFormElement>("onboarding-schedule-form"), label: "onboardingDuration",
    onChange: () => queueActivityRun(onboardingRun),
  });
  const onboardingCaffeinate = mountRunFor({
    host: element("onboarding-caffeinate-run-for"), id: "onboarding-caffeinate", offers: ["untilStopped", "timer", "process"],
    label: "onboardingCaffeinateDuration",
    onChange: () => caffeinate.setRun(onboardingCaffeinate.read() as Pick<CaffeinateSettings, "mode" | "seconds" | "pid">),
  });
  const activityAwake = element("activity-awake");
  const activityAwakeChoices = activityAwake.querySelectorAll<HTMLInputElement>("input");
  const activityPower = element<HTMLButtonElement>("power");
  const scheduleState = element("schedule-state");
  const start = element<HTMLInputElement>("start");
  const end = element<HTMLInputElement>("end");

  const caffeinateCopy = copyButton({
    label: messages.en.copyCommand, attributes: { "data-label": "copyCommand", id: "caffeinate-copy" },
    copy: () => desktop.copyText(element("caffeinate-preview").textContent ?? ""),
  });
  caffeinateCopy.root.dataset.tipText = "copyCommand";
  element("caffeinate-copy").replaceWith(caffeinateCopy.root);

  const lidModes = element("caffeinate-lid");
  const lidChoices = [...lidModes.querySelectorAll<HTMLInputElement>("input")];
  const lidCollapse = element("caffeinate-lid-collapse");
  const lidNote = element("lid-note");
  const lidNotes: Record<Exclude<LidMode, "sleep">, Message> = { charger: "caffeinateLidChargerNote", always: "caffeinateLidAlwaysNote" };
  let lidStatus: LidStatus | undefined;
  let lidPending: LidMode | undefined;
  let caffeinateSaveDelay: number | undefined;
  let caffeinateEditRevision = 0;
  let caffeinateSaving = false;
  let activityRunDelay: number | undefined;

  function renderLid(): void {
    // A Mac that already stays awake shows that choice, whatever is saved.
    // While macOS asks for the password, the row shows the requested choice.
    const shown = lidPending ?? (lidStatus?.external ? "always" : host.preferences().lidAwake);
    for (const choice of lidChoices) {
      choice.checked = choice.value === shown;
      setDisabled(choice, !host.loaded() || lidPending !== undefined || !lidStatus?.supported);
    }
    lidModes.dataset.selection = shown;
    // The note keeps its last text while it closes.
    if (shown !== "sleep") setText(lidNote, host.translate(lidStatus?.external && !lidPending ? "caffeinateLidExternalNote" : lidNotes[shown]));
    element("lid-note-box").toggleAttribute("data-warning", shown === "always");
    lidCollapse.toggleAttribute("data-open", shown !== "sleep");
    lidCollapse.inert = shown === "sleep";
  }

  async function refreshLid(): Promise<void> {
    if (lidPending) return;
    lidStatus = await desktop.getLidStatus().catch(() => lidStatus);
    renderLid();
  }

  async function chooseLid(mode: LidMode): Promise<void> {
    // The first choice that changes the system asks an administrator once; what it asks is explained first.
    if (lidStatus && !lidStatus.authorized && (mode !== "sleep" || lidStatus.external)) {
      const go = await askPermission({
        glyph: "laptop", title: host.translate("permLidTitle"), why: host.translate("permLidWhy"), next: host.translate("permAdminNext"),
        action: host.translate("permissionRequest"),
      });
      if (!go) {
        renderLid();
        return;
      }
    }
    lidPending = mode;
    host.clearFeedback("caffeinate");
    renderLid();
    try {
      lidStatus = await desktop.setLidMode(mode);
      host.remember({ lidAwake: mode }, true);
    } catch (error) {
      // A canceled password prompt leaves the choice as it was, with no error.
      if (error !== "lidAuthorizationCanceled") host.setFeedback("caffeinate", host.errorMessage(error, "lidAuthorizationFailed"));
    } finally {
      lidPending = undefined;
      renderLid();
      host.renderFeedback();
    }
  }

  lidModes.addEventListener("input", event => {
    event.stopPropagation();
    void chooseLid((event.target as HTMLInputElement).value as LidMode);
  });

  /** Saves the start and end of the schedule as they change. Two equal times say so under Activity and wait. */
  function saveSchedule(event?: Event): void {
    // The setup guide edits the same schedule: its fields and the view's show one value.
    const pairs: [HTMLInputElement, HTMLInputElement][] = [[start, onboardingStart], [end, onboardingEnd]];
    for (const [view, guide] of pairs) {
      if (event?.target === guide) view.value = guide.value;
      else if (event?.target === view) guide.value = view.value;
    }
    if (!start.value || !end.value) return;
    host.clearFeedback("activity");
    if (start.value === end.value) {
      host.setFeedback("activity", "invalidSchedule");
      host.reopenFeedback("activity");
      host.renderFeedback();
      return;
    }
    const times = { start: start.value, end: end.value };
    host.change("schedule", current => ({ ...current, schedule: { ...current.schedule, ...times } }));
  }

  /** Saves Run for of Activity shortly after an edit, so typing a duration sends one change. A field still empty waits. */
  function queueActivityRun(control: RunForControl): void {
    window.clearTimeout(activityRunDelay);
    activityRunDelay = window.setTimeout(() => {
      let run: RunFor;
      try {
        run = control.forSave(host.saved().activityRun);
      } catch (error) {
        if (!incompleteRunFor(error)) {
          host.setFeedback("activity", host.errorMessage(error, "saveFailed"));
          host.renderFeedback();
        }
        return;
      }
      if (JSON.stringify(run) === JSON.stringify(host.preferences().activityRun)) return;
      host.change("activityRun", current => ({ ...current, activityRun: run }));
    }, control.read().mode === host.preferences().activityRun.mode ? 600 : 0);
  }

  function cancelCaffeinateAutosave(): void {
    ++caffeinateEditRevision;
    window.clearTimeout(caffeinateSaveDelay);
    caffeinateSaveDelay = undefined;
  }

  async function applyCaffeinateSettings(settings: CaffeinateSettings): Promise<void> {
    if (JSON.stringify(settings) === JSON.stringify(host.saved().caffeinate) &&
      host.statuses().caffeinate.error !== "runForSwitchFailed") return;
    caffeinateSaving = true;
    host.invalidateStatus();
    try {
      host.setStatuses(await desktop.saveCaffeinateSettings(settings));
      host.remember({ caffeinate: settings });
      host.dropFailures("caffeinate");
    } finally {
      caffeinateSaving = false;
    }
  }

  function queueCaffeinateAutosave(): void {
    if (!host.ready() || !host.loaded()) return;
    cancelCaffeinateAutosave();
    caffeinateSaveDelay = window.setTimeout(flush, 700);
  }

  function flush(): void {
    if (caffeinateSaveDelay === undefined) return;
    window.clearTimeout(caffeinateSaveDelay);
    caffeinateSaveDelay = undefined;
    const edit = caffeinateEditRevision;
    host.enqueue(async () => {
      if (edit !== caffeinateEditRevision) return;
      host.clearFeedback("caffeinate");
      host.reopenFeedback("caffeinate");
      try {
        const settings = caffeinate.settingsForSave(host.saved().caffeinate);
        // A saved setting is silent. The notice shows only while a running session takes the change.
        if (host.statuses().caffeinate.mode === "off") await applyCaffeinateSettings(settings);
        else {
          await host.runProgress([{
            label: () => host.translate("applyingChanges"),
            run: () => applyCaffeinateSettings(settings),
          }]);
        }
      } catch (error) {
        if (edit === caffeinateEditRevision && !incompleteRunFor(error)) {
          host.setFeedback("caffeinate", host.errorMessage(error, "saveFailed"));
        }
      } finally {
        host.renderPendingPreferences();
        host.renderStatus();
      }
    });
  }

  /**
   * Says what the timer of a tool's pill means: when it turns off by itself, or that it does not. It shows only while
   * the tool runs by hand; a schedule says its own times.
   */
  function renderEnd(id: (typeof tools)[number]): void {
    const status = host.statuses()[id];
    const preferences = host.preferences();
    const mode = id === "caffeinate" ? preferences.caffeinate.mode : preferences.activityRun.mode;
    const collapse = element(`${id}-ends-collapse`);
    const note = element(`${id}-ends`);
    const open = status.mode === "manual";
    if (open) {
      let text: string;
      if (status.secondsLeft !== null) {
        const at = new Date(Date.now() + status.secondsLeft * 1000)
          .toLocaleTimeString(document.documentElement.lang || undefined, { hour: "numeric", minute: "2-digit" });
        text = host.translate("awakeEndsAt").replace("{time}", at);
      } else text = host.translate(mode === "process" ? "awakeEndsProcess" : "awakeEndsNever");
      setText(note, text);
    }
    setCollapse(collapse, open);
  }

  for (const field of [start, end, onboardingStart, onboardingEnd]) field.addEventListener("change", saveSchedule);
  for (const form of [scheduleForm, element<HTMLFormElement>("onboarding-schedule-form")]) {
    form.addEventListener("submit", event => event.preventDefault());
  }
  caffeinate.onChange(queueCaffeinateAutosave);
  activityAwake.addEventListener("input", event => {
    const value = (event.target as HTMLInputElement).value as Preferences["activityAwake"];
    activityAwake.dataset.selection = value;
    if (host.preferences().activityAwake !== value) host.change("activityAwake", current => ({ ...current, activityAwake: value }));
  });

  return {
    /** Shows the settings of the device in the forms, once they are read. */
    load(preferences: Preferences): void {
      if (preferences.activityRun) {
        activityRun.set(preferences.activityRun);
        onboardingRun.set(preferences.activityRun);
      }
      caffeinate.set(preferences.caffeinate);
      onboardingCaffeinate.set(preferences.caffeinate);
    },
    /** Shows the shown settings in the forms, unless the person is editing a field. `previous` is what was shown before. */
    renderPreferences(previous?: Preferences): void {
      const preferences = host.preferences();
      setCollapse(element("onboarding-activity-options"), preferences.quickStart.activity);
      setCollapse(element("onboarding-caffeinate-options"), preferences.quickStart.caffeinate);
      if (previous?.activityAwake !== preferences.activityAwake) {
        activityAwake.dataset.selection = preferences.activityAwake;
        for (const option of activityAwakeChoices) option.checked = option.value === preferences.activityAwake;
      }
      // A control shows the saved choice unless the person is editing it. A device on an older version sends none.
      for (const control of preferences.activityRun ? [activityRun, onboardingRun] : []) {
        const shown = control.read();
        const editing = control.root.contains(document.activeElement);
        if (!editing && JSON.stringify({ ...shown, ...preferences.activityRun }) !== JSON.stringify(shown)) control.set(preferences.activityRun);
      }
      for (const field of [start, onboardingStart]) if (document.activeElement !== field) field.value = preferences.schedule.start;
      for (const field of [end, onboardingEnd]) if (document.activeElement !== field) field.value = preferences.schedule.end;
      // The guide's choice for Keep awake shows the saved one unless the person is editing it.
      const shownCaffeinate = onboardingCaffeinate.read();
      const saved = { mode: preferences.caffeinate.mode, seconds: preferences.caffeinate.seconds, pid: preferences.caffeinate.pid };
      if (!onboardingCaffeinate.root.contains(document.activeElement) && JSON.stringify({ ...shownCaffeinate, ...saved }) !== JSON.stringify(shownCaffeinate)) {
        onboardingCaffeinate.set(preferences.caffeinate);
      }
    },
    /** Turns the forms on or off with the state of the tools. */
    renderControls(unavailable: boolean): void {
      const statuses = host.statuses();
      for (const id of tools) {
        const { mode } = statuses[id];
        tabs.summary(id, mode === "off" ? "" : host.translate(mode), mode !== "off");
        renderEnd(id);
      }
      const disabled = unavailable || !statuses.activity.supported;
      activityRun.setDisabled(disabled);
      onboardingRun.setDisabled(disabled);
      for (const field of [start, end, onboardingStart, onboardingEnd]) setDisabled(field, disabled);
      onboardingCaffeinate.setDisabled(unavailable || !statuses.caffeinate.supported);
      const schedule = host.preferences().activityRun.mode === "schedule";
      if (schedule) setAttribute(activityPower, "aria-describedby", "schedule-description");
      else activityPower.removeAttribute("aria-describedby");
      setText(scheduleState, host.translate(statuses.activity.mode === "off" ? "scheduleWaiting" : "scheduleOn"));
      caffeinate.setDisabled(unavailable || !statuses.caffeinate.supported);
    },
    /** Sets the words that the forms keep outside the page's `data-text` keys. */
    retranslate(): void {
      setAttribute(tabs.bar, "aria-label", host.translate("awake"));
      activityPower.removeAttribute("aria-labelledby");
      setAttribute(activityPower, "aria-label", host.translate("activitySession"));
      renderLid();
    },
    refreshLid,
    /** True while a change of Keep awake waits to be saved, or is being saved. */
    editing: () => caffeinateSaveDelay !== undefined,
    saving: () => caffeinateSaving,
    /** Saves a change of Keep awake that still waits. */
    flush,
    /** Saves what the form holds before Keep awake starts, so the session starts with it. */
    async prepareStart(): Promise<void> {
      cancelCaffeinateAutosave();
      await applyCaffeinateSettings(caffeinate.settingsForSave(host.saved().caffeinate));
    },
  };
}

export type Awake = ReturnType<typeof mountAwake>;
