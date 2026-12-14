import type { MeetingModelKind, MeetingsModelState, MeetingsSettings, MeetingsState } from "../bridge/desktop";
import { speechModels } from "../bridge/meeting-asr";
import type { Message } from "../i18n/messages";
import { fill, h, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";

/**
 * What Meetings needs on this device for what the person chose, and how far it is. This is the one place that says it:
 * the status in the header of the library, the page before a recording, and the table of jobs all read it.
 */
export type Need = { kind: MeetingModelKind; job: Message; model: MeetingsModelState; essential: boolean };

/**
 * Whether the person chose who writes the summaries. This device is the engine a new installation starts with, and it
 * counts as chosen only once its model is here or on its way: nobody downloads 8 GB without having asked for it.
 */
export function summariesChosen(settings: MeetingsSettings, models: MeetingsState["models"] | undefined): boolean {
  return settings.summary.engine.kind !== "local" || (models?.local.status ?? "missing") !== "missing";
}

/**
 * The models of what is chosen, each with its job: the speech models and the voices always (a recording waits for them),
 * the model of this device once the person chose it for the summaries, the screens while shared screens are on, and the
 * search model once the person asked for it.
 */
export function needs(settings: MeetingsSettings, models: MeetingsState["models"] | undefined): Need[] {
  if (!models) return [];
  const local = (settings.summary.engine.kind === "local" || settings.format.engine.kind === "local") && models.local.status !== "missing";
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

/** Whether a recording can start: the speech models and the voices are here. */
export const canRecord = (list: Need[]) => list.filter(need => need.essential).every(need => need.model.status === "ready");

/** Shows or hides a control that shares a line with others, over a short time and without moving what stays. */
export function setSlot(node: HTMLElement, on: boolean): void {
  node.toggleAttribute("data-hidden", !on);
  node.inert = !on;
}

type Host = {
  translate(key: Message): string;
  settings(): MeetingsSettings;
  state(): MeetingsState | undefined;
  /** What keeps the summaries from working now, apart from a model: a plan that is signed out, a provider that is gone. */
  engineProblem(): Message | undefined;
  /** Opens the table of what Meetings does and with what, the one place where it is set. */
  open(from: HTMLElement): void;
};

/**
 * The status of Meetings in the header of the library: hidden while everything is ready, amber while it prepares (its
 * percent), waits for a download or for the person, plain while nobody writes the summaries yet, green for a moment
 * once it is done. A press opens the table of jobs.
 */
export function mountStatus(host: Host) {
  const t = host.translate;
  const { retranslate } = labels(t);
  const dot = h("span", { class: "meetings-status-dot", "aria-hidden": "true" });
  const words = h("span");
  const chip = h("button", { type: "button", class: "meetings-status-chip" }, dot, words);
  chip.addEventListener("click", () => host.open(chip));
  const root = h("span", { class: "meetings-status" }, chip);

  /** The state of the last render: a status that turns ready shows "Ready" for a moment, then goes. */
  let was = "";
  let readyUntil = 0;
  let readyTimer = 0;

  function render(): void {
    const progress = progressOf(needs(host.settings(), host.state()?.models));
    const now = progress.moving ? "moving" : progress.paused ? "paused" : progress.open.length ? "missing"
      : host.engineProblem() ? "attention" : host.state() && !summariesChosen(host.settings(), host.state()?.models) ? "unset" : "ready";
    if (was && was !== "ready" && now === "ready") {
      readyUntil = Date.now() + 4000;
      window.clearTimeout(readyTimer);
      readyTimer = window.setTimeout(render, 4100);
    }
    was = now;
    const percent = `${Math.floor(100 * progress.share)}%`;
    chip.dataset.state = now;
    setText(words, now === "moving" ? fill(t("statusPreparing"), { percent }) : now === "paused" ? fill(t("statusPaused"), { percent })
      : now === "missing" ? t("statusMissing") : now === "attention" ? t("statusAttention") : now === "unset" ? t("statusNoSummaries") : t("statusReady"));
    setHidden(root, now === "ready" && Date.now() >= readyUntil);
  }

  return { root, chip, render, retranslate(): void { retranslate(); render(); } };
}
