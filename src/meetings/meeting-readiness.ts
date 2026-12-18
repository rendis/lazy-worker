import type { MeetingsSettings, MeetingsState } from "../bridge/desktop";
import { canRecord, needs, progressOf, type Need } from "../bridge/meeting-readiness";
import { summariesChosen } from "../bridge/meeting-summaries";
import type { Message } from "../i18n/messages";
import { fill, h, labels, setAttribute, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";

export { canRecord, needs, progressOf, type Need };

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
  /** The service that writes the summaries, by its name; none when this device writes them. */
  summariesBy(): string | undefined;
  /** Opens the table of what Meetings does and with what, the one place where it is set. */
  open(from: HTMLElement): void;
  /** Whether the strip at the top of the library says what is missing now: the status then folds away, so nothing shows twice. */
  stripShown(): boolean;
};

/**
 * The status of Meetings in the header of the library, always there so the person knows how it stands: green once it
 * is ready, with who writes the summaries; amber while it prepares (its percent), waits for a download or for the
 * person; plain while it is ready and nobody writes the summaries yet. A press opens the table of jobs. While the strip
 * of the library (`meeting-banner.ts`) shows what is missing, the status folds away: that line says it in full.
 */
export function mountStatus(host: Host) {
  const t = host.translate;
  const { retranslate } = labels(t);
  const dot = h("span", { class: "meetings-status-dot", "aria-hidden": "true" });
  const words = h("span");
  const chip = h("button", { type: "button", class: "meetings-status-chip" }, dot, words);
  chip.addEventListener("click", () => host.open(chip));
  const root = h("span", { class: "meetings-status" }, chip);

  /** What is missing, in words: the one model by its job, or how many when there are several. */
  const MISSING: Partial<Record<Message, Message>> = {
    needSpeech: "statusMissingSpeech", needVoices: "statusMissingVoices", needLocal: "statusMissingLocal", needScreens: "statusMissingScreens", needSearch: "statusMissingSearch",
  };
  function missingWords(open: Need[]): string {
    const jobs = [...new Set(open.map(need => need.job))];
    const only = jobs.length === 1 ? MISSING[jobs[0]] : undefined;
    return only ? t(only) : jobs.length > 1 ? fill(t("statusMissingMany"), { count: String(jobs.length) }) : t("statusMissing");
  }

  function render(): void {
    const progress = progressOf(needs(host.settings(), host.state()?.models));
    const now = progress.moving ? "moving" : progress.paused ? "paused" : progress.open.length ? "missing"
      : host.engineProblem() ? "attention" : host.state() && !summariesChosen(host.settings(), host.state()?.models) ? "unset" : "ready";
    const percent = `${Math.floor(100 * progress.share)}%`;
    chip.dataset.state = now;
    setText(words, now === "moving" ? fill(t("statusPreparing"), { percent }) : now === "paused" ? fill(t("statusPaused"), { percent })
      : now === "missing" ? missingWords(progress.open) : now === "attention" ? t("statusAttention") : now === "unset" ? t("statusNoSummaries")
      : host.summariesBy() ? fill(t("statusReadyWith"), { who: host.summariesBy()! }) : t("statusReadyLocal"));
    // What is missing is said in full by the strip of the library, so the status shows only when that is not there.
    setHidden(root, !host.state() || host.stripShown());
    setAttribute(chip, "data-tip", fill(t("statusChipTip"), { status: words.textContent ?? "" }));
  }

  return { root, chip, render, retranslate(): void { retranslate(); render(); } };
}
