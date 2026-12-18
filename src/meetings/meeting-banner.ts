import { desktop, type MeetingsSettings, type MeetingsState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import { summariesChosen } from "../bridge/meeting-summaries";
import type { Message } from "../i18n/messages";
import { collapse, fill, h, icon, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, notice, progressBar } from "../ui/ui";
import { canRecord, needs, progressOf } from "./meeting-readiness";

type Host = {
  translate(key: Message): string;
  language(): string;
  settings(): MeetingsSettings;
  state(): MeetingsState | undefined;
  /** What keeps the summaries from working now, apart from a model. */
  engineProblem(): Message | undefined;
  /** Whether the strip may show at all: this device supports Meetings, it is its own person at it, and the library is open. */
  shown(): boolean;
  /** Opens the list of who writes the summaries, the one place where that is chosen. */
  chooseSummaries(from: HTMLElement): void;
  refresh(): Promise<void>;
  fail(error: unknown): void;
};

/**
 * What is still missing before Meetings is whole, in one compact strip at the top of the library: the models that
 * download (with how far they are), whether a recording already works, and the one choice that waits for the person (who
 * writes the summaries) with one button to make it. It reads the same readiness as the status in the header
 * (`meeting-readiness.ts`) and folds away by itself once nothing is missing.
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
  const first = notice({
    icon: "audio-lines", role: "status",
    text: h("span", { class: "meetings-prep-main" }, title, barBox.root, figure),
    action: h("span", { class: "meetings-prep-end" }, prepare, ready),
  });
  first.classList.add("meetings-prep-row");

  // The one choice that waits for the person.
  const summariesText = h("span");
  const choose = actionButton({ icon: "sparkles", label: bind(h("span"), "prepChoose") });
  const second = collapse(notice({ icon: "sparkles", role: "status", text: summariesText, action: choose }));
  second.root.classList.add("meetings-prep-summaries");

  const strip = h("div", { class: "meetings-prep", "data-ui-strip": "" }, first, second.root);
  const outer = collapse(strip);
  outer.root.classList.add("meetings-prep-box");

  prepare.addEventListener("click", () => {
    const missing = needs(host.settings(), host.state()?.models).filter(need => need.model.status === "missing" || need.model.status === "paused");
    void Promise.all(missing.map(need => desktop.downloadMeetingModel(need.kind))).then(() => host.refresh()).catch(host.fail);
  });
  choose.addEventListener("click", () => host.chooseSummaries(choose));

  function render(): void {
    const state = host.state();
    const settings = host.settings();
    const all = needs(settings, state?.models);
    const progress = progressOf(all);
    const essentials = progressOf(all.filter(need => need.essential));
    const record = canRecord(all);
    const summaries = !!state && (!summariesChosen(settings, state.models) || host.engineProblem() !== undefined);
    const visible = !!state && host.shown() && !state.vault.locked && (progress.open.length > 0 || summaries);
    outer.set(visible);
    if (!visible) return;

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
    const key: Message = !record ? "prepRecordSoon" : microphone === "notAsked" || microphone === "denied" ? "prepRecordMic" : "prepRecordNow";
    setText(readyText, t(key));
    ready.dataset.state = record && key === "prepRecordNow" ? "ready" : "waiting";

    second.set(summaries);
    const problem = host.engineProblem();
    setText(summariesText, t(problem ?? "prepSummaries"));
  }

  return { root: outer.root, render, retranslate(): void { retranslate(); render(); } };
}
