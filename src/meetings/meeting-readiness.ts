import { desktop, type MeetingModelKind, type MeetingsModelState, type MeetingsSettings, type MeetingsState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { speechModels } from "../bridge/meeting-asr";
import type { Message } from "../i18n/messages";
import { fill, h, labels, setText } from "../ui/dom";
import { mountPopover } from "../ui/menus";
import { setHidden } from "../ui/motion";
import { actionButton, confirmInline, iconButton, progressBar } from "../ui/ui";
import { setSlot } from "./meetings-models";

/**
 * What Meetings needs on this device for what the person chose, and how far it is. This is the one place that says it:
 * the status in the header of the library, the page before a recording, and the settings all read it.
 */
export type Need = { kind: MeetingModelKind; job: Message; model: MeetingsModelState; essential: boolean };

/**
 * The models of what is chosen, each with its job: the speech models and the voices always (a recording waits for them),
 * the model of this device while a summary job uses it, the screens while shared screens are on, and the search model
 * once the person asked for it.
 */
export function needs(settings: MeetingsSettings, models: MeetingsState["models"] | undefined): Need[] {
  if (!models) return [];
  const local = settings.summary.engine.kind === "local" || settings.format.engine.kind === "local";
  const list: [MeetingModelKind, Message, boolean][] = [
    ...speechModels(settings).map(kind => [kind, "needSpeech", true] as [MeetingModelKind, Message, boolean]),
    ["voices", "needVoices", true],
    ...(local ? [["local", "needLocal", false] as [MeetingModelKind, Message, boolean]] : []),
    ...(settings.sharedScreens ? [["screens", "needScreens", false] as [MeetingModelKind, Message, boolean]] : []),
    ...(models.embedding.status !== "missing" ? [["embedding", "needSearch", false] as [MeetingModelKind, Message, boolean]] : []),
  ];
  return list.map(([kind, job, essential]) => ({ kind, job, essential, model: models[kind] }));
}

/** How far a set of models is: what is left, the share done, and whether a download runs or waits paused. */
export function progressOf(list: Need[]) {
  const open = list.filter(need => need.model.status !== "ready");
  const all = open.reduce((sum, need) => sum + need.model.bytes, 0);
  const left = open.reduce((sum, need) => sum + need.model.bytes - need.model.done, 0);
  const moving = open.some(need => need.model.status === "downloading");
  const paused = !moving && open.some(need => need.model.status === "paused");
  return { open, all, left, share: all ? 1 - left / all : 1, moving, paused, started: moving || paused };
}

/** Where the meetings are processed, in the words of the person: by who writes the summaries. */
export type Profile = "local" | "chatgpt" | "key";
export function profileOf(settings: MeetingsSettings): Profile {
  const engine = settings.summary.engine;
  return engine.kind === "local" ? "local" : engine.kind === "plan" ? "chatgpt" : "key";
}

/** Whether a recording can start: the speech models and the voices are here. */
export const canRecord = (list: Need[]) => list.filter(need => need.essential).every(need => need.model.status === "ready");

type Host = {
  translate(key: Message): string;
  language(): string;
  settings(): MeetingsSettings;
  state(): MeetingsState | undefined;
  /** What keeps the summaries from working now, apart from a model: a plan that is signed out, a provider that is gone. */
  engineProblem(): Message | undefined;
  /** Opens the choice of where the meetings are processed. */
  choose(from: HTMLElement): void;
  refresh(): Promise<void>;
  refreshIcons(): void;
  fail(error: unknown): void;
};

/**
 * The status of Meetings in the header of the library: hidden while everything is ready, amber while it prepares (its
 * percent) or waits for something, green for a moment once it is done. A press opens its panel: each model of what is
 * chosen with its job, its name and size and how far it is, the summaries when they wait for a sign-in, and one place to
 * prepare, pause, resume or cancel them all. It is the only place of the downloads.
 */
export function mountStatus(host: Host) {
  const t = host.translate;
  const { retranslate } = labels(t);
  const size = (bytes: number) => formatBytes(bytes, host.language());
  const dot = h("span", { class: "meetings-status-dot", "aria-hidden": "true" });
  const chipWords = h("span");
  const chip = h("button", { type: "button", class: "meetings-status-chip" }, dot, chipWords);
  const title = h("strong", { class: "meetings-status-title" });
  const lead = h("span", { class: "setting-note" });
  const figure = h("span", { class: "meetings-status-figure" });

  const list = () => needs(host.settings(), host.state()?.models);
  const send = (kinds: MeetingModelKind[], act: (kind: MeetingModelKind) => Promise<void>) =>
    void Promise.all(kinds.map(act)).then(() => host.refresh()).catch(host.fail);
  const withStatus = (...statuses: string[]) => list().filter(need => statuses.includes(need.model.status)).map(need => need.kind);

  const prepareWords = h("span");
  const prepare = actionButton({ icon: "download", label: prepareWords, tone: "primary", class: "meetings-fade" });
  prepare.addEventListener("click", () => send(withStatus("missing", "paused"), desktop.downloadMeetingModel));
  const pause = iconButton({ icon: "pause", label: t("setupPauseAll"), onClick: () => send(withStatus("downloading"), desktop.pauseMeetingModel) });
  const resume = iconButton({ icon: "play", label: t("setupResumeAll"), onClick: () => send(withStatus("paused"), desktop.downloadMeetingModel) });
  for (const control of [pause.root, resume.root]) control.classList.add("meetings-fade");
  const askWords = h("span");
  const yesWords = h("span");
  const ask = confirmInline({
    question: askWords, yes: yesWords, yesIcon: "circle-x", class: "meetings-row-ask meetings-fade",
    onYes: () => { setSlot(ask.root, false); send(withStatus("downloading", "paused"), desktop.cancelMeetingModel); },
    onNo: () => { setSlot(ask.root, false); chip.focus({ preventScroll: true }); },
  });
  setSlot(ask.root, false);
  const cancel = iconButton({ icon: "x", label: t("setupCancelAll"), onClick: () => {
    const done = list().filter(need => need.model.status === "downloading" || need.model.status === "paused").reduce((sum, need) => sum + need.model.done, 0);
    setText(askWords, fill(t("setupCancelAllAsk"), { size: size(done) }));
    setText(yesWords, t("setupCancelAllYes"));
    setSlot(ask.root, true);
    ask.no.focus();
  } });
  const running = h("span", { class: "meetings-fade meetings-setup-running" }, h("span", { class: "meetings-stack" }, pause.root, resume.root), cancel.root);
  const head = h("div", { class: "meetings-status-head" },
    h("span", { class: "meetings-status-text" }, h("span", { class: "meetings-status-line" }, title, figure), lead),
    h("span", { class: "meetings-stack" }, prepare, running), ask.root);
  const bar = progressBar({ class: "meetings-status-bar" });
  const rows = h("div", { class: "meetings-status-rows" });
  const rowOf = new Map<MeetingModelKind, { root: HTMLElement; job: HTMLElement; model: HTMLElement; state: HTMLElement }>();
  const engineWords = h("span", { class: "meetings-status-job" });
  const engineChoose = actionButton({ icon: "arrow-right", label: h("span") });
  engineChoose.addEventListener("click", () => { popover.close(); host.choose(chip); });
  const engineRow = h("div", { class: "meetings-status-row", "data-warn": "" },
    h("span", { class: "meetings-status-names" }, engineWords, h("span", { class: "setting-note" })), engineChoose);
  const foot = h("p", { class: "setting-note meetings-status-foot" });
  const panel = h("div", { class: "meetings-status-panel", role: "dialog" }, head, bar.root, rows, engineRow, foot);
  const root = h("span", { class: "meetings-status" }, chip, panel);
  const popover = mountPopover(chip, panel);
  chip.setAttribute("aria-haspopup", "dialog");

  /** The state of the last render: a status that turns ready shows "Ready" for a moment, then goes. */
  let was = "";
  let readyUntil = 0;
  let readyTimer = 0;

  function row(need: Need) {
    let entry = rowOf.get(need.kind);
    if (!entry) {
      const job = h("span", { class: "meetings-status-job" });
      const model = h("span", { class: "setting-note" });
      const state = h("span", { class: "meetings-status-state" });
      entry = { root: h("div", { class: "meetings-status-row" }, h("span", { class: "meetings-status-names" }, job, model), state), job, model, state };
      rowOf.set(need.kind, entry);
    }
    setText(entry.job, t(need.job));
    setText(entry.model, `${need.model.name} · ${size(need.model.bytes)}`);
    const status = need.model.status;
    const percent = Math.floor(100 * need.model.done / Math.max(1, need.model.bytes));
    setText(entry.state, status === "ready" ? t("meetingPrepReady") : status === "downloading" ? `${percent}%`
      : status === "paused" ? fill(t("needPaused"), { percent }) : t("needMissing"));
    entry.root.dataset.status = status;
    return entry.root;
  }

  function render(): void {
    const all = list();
    const progress = progressOf(all);
    const problem = host.engineProblem();
    const missingIdle = progress.open.length > 0 && !progress.started;
    const now = progress.moving ? "moving" : progress.paused ? "paused" : missingIdle || problem ? "missing" : "ready";
    if (was && was !== "ready" && now === "ready") {
      readyUntil = Date.now() + 4000;
      window.clearTimeout(readyTimer);
      readyTimer = window.setTimeout(render, 4100);
    }
    was = now;
    const showReady = now === "ready" && Date.now() < readyUntil;
    const percent = `${Math.floor(100 * progress.share)}%`;
    chip.dataset.state = now;
    setText(chipWords, now === "moving" ? fill(t("statusPreparing"), { percent }) : now === "paused" ? fill(t("statusPaused"), { percent })
      : now === "missing" ? t("statusMissing") : t("statusReady"));
    setHidden(root, now === "ready" && !showReady);
    if (now === "ready" && !showReady) popover.close();

    setText(title, t(now === "ready" ? "statusAllReady" : now === "missing" && !progress.open.length ? "statusSummariesWait" : missingIdle ? "statusMissingTitle" : now === "paused" ? "statusPausedTitle" : "statusPreparingTitle"));
    setText(figure, progress.started ? percent : "");
    setText(lead, progress.open.length === 0 ? t("statusAllReadyNote")
      : progress.started ? fill(t("statusLeftNote"), { size: size(progress.left) })
      : fill(t("statusMissingNote"), { size: size(progress.left) }));
    setText(prepareWords, t("statusPrepare"));
    setSlot(prepare, missingIdle);
    setSlot(running, progress.started);
    setSlot(pause.root, progress.moving);
    setSlot(resume.root, progress.paused);
    pause.setLabel(t("setupPauseAll"));
    resume.setLabel(t("setupResumeAll"));
    cancel.setLabel(t("setupCancelAll"));
    if (!progress.started) setSlot(ask.root, false);
    bar.set(progress.share);
    bar.paused(progress.paused);
    setHidden(bar.root, !progress.open.length);

    const shown = all.map(row);
    if (rows.children.length !== shown.length || shown.some((node, at) => rows.children[at] !== node)) rows.replaceChildren(...shown);
    setHidden(engineRow, !problem);
    if (problem) {
      setText(engineWords, t("needSummaries"));
      setText(engineRow.querySelector(".setting-note") as HTMLElement, t(problem));
      setText(engineChoose.querySelector("span:last-child") as HTMLElement, t("statusChoose"));
    }
    const essentials = all.filter(need => need.essential && need.model.status !== "ready");
    setText(foot, essentials.length ? t("statusRecordWhen") : progress.open.length ? t("statusRecordNow") : "");
    setHidden(foot, !essentials.length && !progress.open.length);
    host.refreshIcons();
  }

  return {
    root,
    render,
    /** Opens the panel, from a notification or a link that leads to the downloads. */
    open(): void {
      if (!root.hidden) popover.open();
    },
    retranslate(): void { retranslate(); render(); },
  };
}
