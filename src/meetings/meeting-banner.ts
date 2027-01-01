import { desktop, type MeetingsSettings, type MeetingsState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { summariesChosen } from "../bridge/meeting-summaries";
import type { Message } from "../i18n/messages";
import { collapse, fill, h, icon, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, confirmCard, iconButton, notice, progressBar } from "../ui/ui";
import { canRecord, needs, progressOf } from "./meeting-readiness";
import { claudeAsk } from "./meeting-roles";

/** The person closed the line that says nobody writes the summaries: a dot on Meetings in the sidebar says it from then on. */
const ENGINE_NOTICE_CLOSED = "meetings.engineNoticeClosed";
export const engineNoticeClosed = () => localStorage.getItem(ENGINE_NOTICE_CLOSED) === "closed";

type Host = {
  translate(key: Message): string;
  language(): string;
  settings(): MeetingsSettings;
  state(): MeetingsState | undefined;
  /** What keeps the summaries from working now, apart from a model. */
  engineProblem(): Message | undefined;
  /** Installs or signs in to Claude Code, whose session ended. */
  connectClaude(from: HTMLElement): void;
  /** Whether the strip may show at all: this device supports Meetings, it is its own person at it, and the library is open. */
  shown(): boolean;
  /** Opens the list of who writes the summaries, the one place where that is chosen. */
  chooseSummaries(from: HTMLElement): void;
  /** Explains the microphone and asks for it, or opens System Settings when macOS no longer asks. */
  allowMicrophone(from: HTMLElement): void;
  /** The line about the summaries was closed: the rest of Meetings shows it another way. */
  closed(): void;
  /** Opens the table of everything Meetings does and with what. */
  openJobs(from: HTMLElement): void;
  /** Why the device that Meetings leaves through does not work now, in words that say what to do, or nothing. */
  exitProblem(): string | undefined;
  /** Meetings leaves through this device from now on. */
  useHere(): void;
  refresh(): Promise<void>;
  fail(error: unknown): void;
};

/**
 * What is still missing before Meetings is whole, in one compact strip at the top of the library: the models that
 * download (with how far they are), whether a recording already works, the microphone when it is not allowed yet (named,
 * with its Allow), and the one choice that waits for the person (who writes the summaries) with one button to make it.
 * It reads the same readiness as the status in the header (`meeting-readiness.ts`), shows every time the library opens
 * while anything is missing, and folds away by itself only once nothing is.
 */
export function mountBanner(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  const size = (bytes: number) => formatBytes(bytes, host.language());

  // The downloads, and whether a recording works already.
  const title = h("strong", { class: "meetings-prep-title" });
  const figure = h("span", { class: "meetings-prep-figure" });
  const bar = progressBar({ class: "meetings-prep-bar" });
  const barBox = collapse(bar.root);
  barBox.root.classList.add("meetings-prep-bar-box");
  const prepare = actionButton({ icon: "download", label: bind(h("span"), "statusPrepare"), class: "meetings-fade" });
  const readyIcon = icon("circle-check");
  const readyText = h("span");
  const ready = h("span", { class: "meetings-prep-ready" }, readyIcon, readyText);
  // The whole table of jobs (advanced downloads, the shared slides) stays one press away while the status of the header is folded.
  const details = actionButton({ icon: "list-checks", label: bind(h("span"), "prepDetails") });
  const first = notice({
    icon: "audio-lines", role: "status",
    text: h("span", { class: "meetings-prep-main" }, title, barBox.root, figure),
    action: h("span", { class: "meetings-prep-end" }, prepare, ready, details),
  });
  first.classList.add("meetings-prep-row");

  // The permission that a recording needs, named in words, with its one button.
  const micText = h("span");
  const micAllowWords = h("span");
  const micAllow = actionButton({ icon: "lock-keyhole-open", label: micAllowWords });
  const micRow = collapse(notice({ icon: "mic", role: "status", text: micText, action: micAllow }));
  micRow.root.classList.add("meetings-prep-mic");

  // The one choice that waits for the person.
  const summariesText = h("span");
  const choose = actionButton({ icon: "sparkles", label: bind(h("span"), "prepChoose") });
  const connectWords = h("span");
  const connect = actionButton({ icon: "log-in", label: connectWords, onClick: () => host.connectClaude(connect) });
  // Nobody writes the summaries yet: the line closes, and the sidebar keeps a quiet dot. A problem of the engine stays.
  const close = iconButton({ icon: "x", label: t("prepCloseEngine"), onClick: () => {
    localStorage.setItem(ENGINE_NOTICE_CLOSED, "closed");
    host.closed();
  } });
  const summariesEnd = h("span", { class: "meetings-prep-end" }, choose, close.root);
  const second = collapse(notice({ icon: "sparkles", role: "status", text: summariesText, action: summariesEnd }));
  second.root.classList.add("meetings-prep-summaries");

  // The device that Meetings leaves through is away: the work waits, and one button, asked at the button, leaves here instead.
  const exitText = h("span");
  const useHere = actionButton({ icon: "laptop", label: bind(h("span"), "meetingsExitUseHere") });
  const useHereAsk = confirmCard({
    question: bind(h("span"), "meetingsExitUseHereAsk"), detail: bind(h("span"), "meetingsExitUseHereDetail"),
    yes: bind(h("span"), "meetingsExitUseHere"), yesIcon: "laptop", tone: "warning",
    onYes: () => host.useHere(),
  });
  useHere.addEventListener("click", () => useHereAsk.open(useHere));
  const exitRow = collapse(notice({ icon: "wifi-off", role: "status", tone: "warning", text: exitText, action: useHere }));
  exitRow.root.classList.add("meetings-prep-exit");

  const strip = h("div", { class: "meetings-prep", "data-ui-strip": "" }, first, micRow.root, second.root, exitRow.root);
  const outer = collapse(strip);
  outer.root.classList.add("meetings-prep-box");

  prepare.addEventListener("click", () => {
    const missing = needs(host.settings(), host.state()?.models).filter(need => need.model.status === "missing" || need.model.status === "paused");
    void Promise.all(missing.map(need => desktop.downloadMeetingModel(need.kind))).then(() => host.refresh()).catch(host.fail);
  });
  choose.addEventListener("click", () => host.chooseSummaries(choose));
  micAllow.addEventListener("click", () => host.allowMicrophone(micAllow));
  details.addEventListener("click", () => host.openJobs(details));

  /**
   * Whether anything is missing and the strip shows for it. A vault that does not exist yet reads as locked, so only a
   * vault that exists and is locked keeps the strip away (its unlock screen takes the place).
   */
  function wanted(): boolean {
    const state = host.state();
    if (!state || !host.shown() || (state.vault.exists && state.vault.locked)) return false;
    const settings = host.settings();
    const progress = progressOf(needs(settings, state.models));
    const summaries = summariesWanted();
    return progress.open.length > 0 || summaries || state.microphone !== "allowed" || host.exitProblem() !== undefined;
  }

  /** The line about the summaries shows for a problem of the engine, or while nobody writes them and it was not closed. */
  function summariesWanted(): boolean {
    const settings = host.settings();
    return host.engineProblem() !== undefined || (settings.summariesEnabled && !summariesChosen(settings) && !engineNoticeClosed());
  }

  function render(): void {
    const state = host.state();
    const settings = host.settings();
    const all = needs(settings, state?.models);
    const progress = progressOf(all);
    const essentials = progressOf(all.filter(need => need.essential));
    const record = canRecord(all);
    const summaries = !!state && summariesWanted();
    const visible = wanted();
    outer.set(visible);
    if (!visible || !state) return;

    const percent = `${Math.floor(100 * progress.share)}%`;
    const downloading = progress.open.length > 0;
    setText(title, t(essentials.open.length > 0 ? "prepTitleSpeech" : downloading ? "prepTitleRest" : "prepTitleDone"));
    setText(figure, !downloading ? "" : progress.paused ? fill(t("prepPaused"), { percent })
      : progress.moving ? fill(t("prepLeft"), { percent, size: size(progress.left) }) : fill(t("prepWaiting"), { size: size(progress.left) }));
    barBox.set(progress.started);
    bar.set(progress.share);
    bar.paused(progress.paused);
    setHidden(prepare, progress.started || !downloading);
    const microphone = state.microphone;
    // The microphone, named, with the way to allow it: macOS asks once, then only System Settings can change it.
    micRow.set(microphone !== "allowed");
    setText(micText, t(microphone === "denied" ? "prepMicrophoneDenied" : "prepMicrophone"));
    setText(micAllowWords, t(microphone === "denied" ? "permissionOpenSettings" : "permissionAllow"));
    // Once the models are here, the microphone line says what still keeps a recording from starting, so this line stays quiet.
    setHidden(ready, record && microphone !== "allowed");
    const key: Message = record ? "prepRecordNow" : "prepRecordSoon";
    setText(readyText, t(key));
    ready.dataset.state = record ? "ready" : "waiting";

    const away = host.exitProblem();
    exitRow.set(away !== undefined);
    if (away !== undefined) setText(exitText, away);
    second.set(summaries);
    const problem = host.engineProblem();
    setText(summariesText, t(problem ?? "prepSummaries"));
    const claude = claudeAsk(problem);
    setText(connectWords, t(claude ?? "meetingsPlanSignIn"));
    // One button at a time: what the line asks for.
    const [shown, other] = claude ? [connect, choose] : [choose, connect];
    if (other.parentElement === summariesEnd) other.replaceWith(shown);
    setHidden(close.root, problem !== undefined);
  }

  return {
    root: outer.root, render, wanted, details,
    retranslate(): void { retranslate(); render(); },
  };
}
