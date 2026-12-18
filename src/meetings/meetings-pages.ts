import { desktop, type MeetingsState } from "../bridge/desktop";
import { meetingTitle } from "../bridge/meeting-title";
import type { Language, Message } from "../i18n/messages";
import { collapse, h, icon, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, notice, settingRow } from "../ui/ui";
import { listen } from "@tauri-apps/api/event";
import { isTauri } from "@tauri-apps/api/core";
import type { SummaryEvent } from "../bridge/meeting-types";
import { mountLiveOrganize } from "./meeting-live-organize";
import { later, stepOf } from "./summary-steps";
import { failureKey } from "./summary-words";
import { mountSteps } from "./summary-steps-view";
import type { mountLiveView } from "./meeting-view";

type Live = ReturnType<typeof mountLiveView>;
type Bind = <T extends HTMLElement>(node: T, key: Message, attribute?: "aria-label" | "placeholder") => T;

/** How often the page reads a meeting that ends, for how long, and then how often it goes on reading while its summary still runs. */
const FAST_MS = 120_000;
const FAST_POLL_MS = 2200;
const SLOW_POLL_MS = 10_000;

export type MeetingPagesHost = {
  translate(key: Message): string;
  bind: Bind;
  live: Live;
  fail(error: unknown): void;
  language(): Language;
  refreshIcons(): void;
  selectedTab(): string;
  selectTab(id: "library" | "settings" | "finish" | "notes" | "recover-notes"): void;
  focusPage(element: HTMLElement, page: string): void;
  openMeeting(id: string, tab: "summary" | "notes"): void;
  showLibrary(): void;
  lockNow(discardDrafts: boolean): Promise<void>;
};

/** Post-recording finish screen, encrypted notes-only scratchpad, and unsaved-notes recovery page. */
export function mountMeetingPages(host: MeetingPagesHost) {
  const { translate: t, bind, live } = host;

  const finishHeading = bind(h("h2", { class: "meeting-page-title", tabindex: "-1" }), "meetingFinishTitle");
  const finishName = h("h3");
  const finishNotes = actionButton({ label: bind(h("span"), "meetingFinishNotesAction"), onClick: () => openFinished("notes") });
  const finishOpen = actionButton({ label: bind(h("span"), "meetingFinishOpen"), tone: "primary", onClick: () => openFinished("summary") });
  // The summary of this meeting failed: the page says why and offers to write it again from here.
  const finishRetry = actionButton({ icon: "rotate-ccw", label: bind(h("span"), "liveRetry"), attributes: { hidden: true } });
  const finishRecover = actionButton({
    label: bind(h("span"), "meetingNotesRecover"),
    attributes: { hidden: true },
    onClick: () => openRecovery(finished?.id),
  });
  const finishText: Record<string, HTMLElement> = {};
  function finishCheck(glyph: string, title: Message, key: string): HTMLElement {
    const value = h("span", { class: "meeting-check", role: "status" });
    finishText[key] = value;
    return settingRow({ icon: glyph, label: bind(h("span"), title), control: value, class: "meetings-row" });
  }
  const organize = mountLiveOrganize({ translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: host.fail });
  // The steps of the summary and classification of the meeting that just ended, from its events, until Listo.
  const finishSteps = mountSteps(t);
  const finishProgress = collapse(h("div", { class: "live-progress meeting-finish-steps" }, finishSteps.root));
  let finishDone = 0;
  function finishStep(step: ReturnType<typeof stepOf>, of: { part: number | null; of: number | null } | null = null): void {
    const next = later(finishSteps.step, step);
    if (next === null || next === finishSteps.step && !of) return;
    finishSteps.set(next, of);
    finishProgress.set(true);
    if (next !== "done") return;
    window.clearTimeout(finishDone);
    finishDone = window.setTimeout(() => finishProgress.set(false), 1600);
  }
  function onFinishEvent(event: SummaryEvent): void {
    if (!finished || event.meeting !== finished.id) return;
    if (event.kind === "state" && event.state === "failed" && (event.pass === "final" || event.pass === "classify")) {
      if (event.pass === "final") {
        finishFailed = event.code ?? "meetingsSummaryFailed";
        void updateFinish();
      }
      return finishProgress.set(false);
    }
    // Any work of the pass that follows says that the summary is on its way again.
    if (event.kind !== "summary" && event.kind !== "classified" && (event.kind === "stage" || event.state === "working" || event.state === "queued") && finishFailed !== undefined) {
      finishFailed = undefined;
      void updateFinish();
    }
    finishStep(stepOf(event, true), event.kind === "stage" ? event : null);
  }
  if (isTauri()) void listen<SummaryEvent>("meeting-summary", payload => onFinishEvent(payload.payload));
  const finishPanel = h("div", { class: "meeting-paper-scroll" },
    h("div", { class: "meeting-paper meeting-finish" }, icon("check"), finishHeading,
      bind(h("p", { class: "meeting-page-intro" }), "meetingFinishIntro"),
      h("section", { class: "meeting-page-section" }, finishName,
        finishCheck("notebook-pen", "meetingFinishNotes", "notes"),
        finishCheck("audio-lines", "meetingPrepLocalTranscription", "transcript"),
        finishCheck("users", "meetingFinishVoiceReview", "voices"),
        finishCheck("file-text", "liveSummary", "summary"), finishProgress.root, organize.card),
      h("div", { class: "meeting-paper-actions" }, finishNotes, finishRecover, finishRetry, h("span", { class: "meeting-paper-spacer" }), finishOpen)));
  let finished: NonNullable<MeetingsState["recording"]> | undefined;
  let finishPoll = 0;
  /** Until when the page reads the meeting every couple of seconds; after it, a slower read keeps following the same run. */
  let finishWatchUntil = 0;
  /** The code of the failure of the final summary of this meeting, while it stands. */
  let finishFailed: string | undefined;
  finishRetry.addEventListener("click", () => {
    const item = finished;
    if (!item || !finishFailed) return;
    finishFailed = undefined;
    finishWatchUntil = Date.now() + FAST_MS;
    void updateFinish();
    desktop.regenerateMeetingSummary(item.id).catch((error: unknown) => {
      if (finished !== item) return;
      finishFailed = typeof error === "string" ? error : "meetingsSummaryFailed";
      void updateFinish();
    });
  });

  function openFinished(tab: "summary" | "notes"): void {
    if (finished) host.openMeeting(finished.id, tab);
  }

  async function updateFinish(): Promise<void> {
    window.clearTimeout(finishPoll);
    const item = finished;
    if (!item || host.selectedTab() !== "finish") return;
    const doc = await desktop.getMeeting(item.id).catch(() => undefined);
    if (finished !== item || host.selectedTab() !== "finish") return;
    setText(finishName, doc ? meetingTitle(doc, t) : item.title ?? t("meetings"));
    const pending = t("meetingFinishPending");
    const ready = t("meetingPrepReady");
    const notesPending = live.pendingNotes(item.id);
    const canRecover = live.noteDrafts().some(draft => draft.id === item.id);
    const notesSaved = !!doc?.notes.trim() && !notesPending;
    finishText.notes.dataset.ready = String(notesSaved);
    setText(finishText.notes, canRecover ? t("meetingNotesUnsaved") : !doc || notesPending ? pending
      : notesSaved ? t("meetingFinishNotesSaved") : t("meetingFinishNoNotes"));
    setHidden(finishRecover, !canRecover);
    // The app's rule decides once the document is read (`lossNote`): a tiny gap or the end of the call is no loss.
    const partial = doc ? !!doc.lossNote : item.partial;
    const hasText = !!doc?.segments.length;
    finishText.transcript.dataset.ready = String(!partial && !!doc && !doc.transcribing && hasText);
    // The end-of-meeting pass reads the meeting again: said while it runs, and said when the live text had to stay.
    const improving = !!doc?.improving;
    setText(finishText.transcript, partial ? t("meetingFinishPartial") : improving ? t("meetingFinishImproving") : doc?.transcribing ? pending
      : hasText ? (doc?.improveFailed ? t("meetingFinishNotImproved") : ready) : t("meetingFinishNoText"));
    finishText.voices.dataset.ready = String(!!doc && !doc.transcribing && !doc.unnamed && hasText);
    setText(finishText.voices, !doc || doc.transcribing ? pending : doc.unnamed ? t("meetingFinishReviewPending") : hasText ? ready : t("meetingFinishNoText"));
    const summaryReady = !!doc?.summary && !doc.summary.live;
    // A failure is said until the summary is written again: the page never keeps saying "no summary yet" over it.
    const summaryFailed = finishFailed !== undefined && !summaryReady;
    finishText.summary.dataset.ready = String(summaryReady);
    setText(finishText.summary, summaryReady ? t("meetingFinishSummaryReady") : summaryFailed ? t(failureKey(finishFailed))
      : !doc || doc.transcribing ? pending : hasText ? t("meetingFinishSummaryPending") : t("meetingFinishNoText"));
    setHidden(finishRetry, !summaryFailed);
    finishNotes.disabled = !doc;
    finishOpen.disabled = !doc;
    // A long meeting takes minutes to read again: the page waits for the pass, then for the summary that follows it. It reads
    // every couple of seconds for the first two minutes and then more slowly, until the run is over or fails, so it never goes stale.
    if (improving) finishWatchUntil = Math.max(finishWatchUntil, Date.now() + FAST_MS);
    if (!doc || (notesPending && !canRecover) || doc.transcribing || improving || (!partial && hasText && !summaryReady && !summaryFailed)) {
      finishPoll = window.setTimeout(() => void updateFinish(), Date.now() < finishWatchUntil ? FAST_POLL_MS : SLOW_POLL_MS);
    }
  }

  const notesHeading = bind(h("h2", { class: "meeting-page-title", tabindex: "-1" }), "meetingNotesTitle");
  const notesInput = bind(h("textarea", { class: "meeting-notes-only", spellcheck: "true", rows: "8" }), "liveNotesPlaceholder", "placeholder");
  bind(notesInput, "meetingNotesTitle", "aria-label");
  const notesSaved = h("span", { class: "setting-note", role: "status" });
  const notesBack = actionButton({ label: bind(h("span"), "meetingNotesBack"), onClick: () => {
    void saveScratch();
    host.selectTab("library");
  } });
  const notesPanel = h("div", { class: "meeting-paper-scroll" },
    h("div", { class: "meeting-paper meeting-finish" }, icon("notebook-pen"), notesHeading,
      bind(h("p", { class: "meeting-page-intro" }), "meetingNotesIntro"), notesInput,
      h("div", { class: "meeting-paper-actions" }, notesBack, h("span", { class: "meeting-paper-spacer" }), notesSaved)));
  let notesId: string | undefined;
  let notesBase = "";
  let notesTimer = 0;

  async function saveScratch(): Promise<void> {
    window.clearTimeout(notesTimer);
    const id = notesId;
    if (!id) return;
    const saved = await live.writeDraft(id);
    if (notesId !== id) return;
    if (saved) notesBase = notesInput.value;
    setText(notesSaved, t(saved ? "liveNotesSaved" : "meetingNotesUnsaved"));
  }

  function clearScratch(): void {
    window.clearTimeout(notesTimer);
    notesId = undefined;
    notesBase = "";
    notesInput.value = "";
    setText(notesSaved, "");
  }

  notesInput.addEventListener("input", () => {
    if (!notesId) return;
    live.stageNotes(notesId, notesBase, notesInput.value, t("meetingNotesTitle"));
    setText(notesSaved, "");
    window.clearTimeout(notesTimer);
    notesTimer = window.setTimeout(() => void saveScratch(), 1200);
  });
  notesInput.addEventListener("blur", () => void saveScratch());

  let recoveryId: string | undefined;
  let recoveryWriting: string | undefined;
  const recoveryHeading = bind(h("h2", { class: "meeting-page-title", tabindex: "-1" }), "meetingNotesRecover");
  const recoveryStatus = h("p", { class: "setting-note", role: "status" });
  const recoveryChoice = bind(h("select"), "meetingNotesRecover", "aria-label");
  const recoveryText = bind(h("textarea", { class: "meeting-notes-only", rows: "8", readonly: true }), "liveNotes", "aria-label");
  const recoveryRetry = actionButton({ label: bind(h("span"), "liveRetry"), tone: "primary" });
  const recoveryCopy = actionButton({ label: bind(h("span"), "copy") });
  const recoveryOpen = actionButton({ label: bind(h("span"), "meetingFinishNotesAction") });
  const recoveryBack = actionButton({ label: bind(h("span"), "meetingsSettingsBack"), onClick: () => host.showLibrary() });
  const discard = actionButton({ label: bind(h("span"), "meetingNotesLockAnyway"), tone: "danger", onClick: () => {
    void host.lockNow(true).catch(host.fail);
  } });
  const lockWarning = collapse(notice({
    icon: "triangle-alert", tone: "warning", role: "alert",
    text: bind(h("span"), "meetingNotesLockWarning"), action: discard,
  }));
  const recoveryPanel = h("div", { class: "meeting-paper-scroll" },
    h("div", { class: "meeting-paper meeting-finish" }, recoveryHeading, recoveryStatus, recoveryChoice, recoveryText,
      h("div", { class: "meeting-paper-actions" }, recoveryBack, recoveryOpen, recoveryCopy, recoveryRetry), lockWarning.root));
  const recoverNotes = actionButton({ label: bind(h("span"), "meetingNotesRecover"), onClick: () => openRecovery() });
  const recoveryNotice = collapse(notice({ icon: "triangle-alert", text: bind(h("span"), "meetingNotesUnsaved"), action: recoverNotes }));

  function drawRecovery(): void {
    const pending = live.noteDrafts();
    const selected = pending.find(draft => draft.id === recoveryId);
    recoveryNotice.set(pending.length > 0);
    recoveryChoice.replaceChildren(...pending.map(draft => h("option", { value: draft.id }, draft.label)));
    recoveryChoice.value = selected?.id ?? "";
    setHidden(recoveryChoice, pending.length < 2);
    recoveryText.value = selected ? live.noteDraft(selected.id) ?? "" : "";
    setText(recoveryStatus, selected ? t(selected.error === "conflict" ? "meetingNotesConflict" : "meetingNotesUnsaved") : "");
    const writing = !!selected && recoveryWriting === selected.id;
    recoveryRetry.disabled = !selected || writing;
    recoveryCopy.disabled = !selected;
    recoveryOpen.disabled = !selected || writing;
  }

  function openRecovery(id?: string): void {
    const pending = live.noteDrafts();
    recoveryId = pending.find(draft => draft.id === id)?.id ?? pending[0]?.id;
    if (!recoveryId) return;
    drawRecovery();
    host.selectTab("recover-notes");
    host.focusPage(recoveryHeading, "recover-notes");
  }

  async function prepareNotesForLock(): Promise<boolean> {
    window.clearTimeout(notesTimer);
    const saved = await live.saveAllNotes();
    if (!saved) {
      openRecovery();
      lockWarning.set(true);
    }
    return saved;
  }

  function clearPrivatePages(): void {
    if (notesId) clearScratch();
    recoveryId = recoveryWriting = undefined;
    recoveryText.value = "";
    recoveryChoice.replaceChildren();
    live.forgetNotes();
    if (finished) {
      finished = undefined;
      setText(finishName, "");
      for (const value of Object.values(finishText)) setText(value, "");
    }
    finishFailed = undefined;
    if (["notes", "finish", "recover-notes"].includes(host.selectedTab())) host.showLibrary();
  }

  recoveryChoice.addEventListener("change", () => {
    recoveryId = recoveryChoice.value;
    drawRecovery();
  });
  recoveryRetry.addEventListener("click", () => {
    const id = recoveryId;
    if (!id || recoveryRetry.disabled) return;
    recoveryWriting = id;
    drawRecovery();
    void live.writeDraft(id).then(saved => {
      if (recoveryWriting === id) recoveryWriting = undefined;
      if (recoveryId !== id || host.selectedTab() !== "recover-notes") return;
      if (saved) host.openMeeting(id, "notes");
      else drawRecovery();
    });
  });
  recoveryCopy.addEventListener("click", () => {
    const id = recoveryId;
    const draft = id ? live.noteDraft(id) : undefined;
    if (id && draft !== undefined) {
      void desktop.copyMeetingText(draft).then(() => live.copiedDraft(id, draft)).catch(host.fail);
    }
  });
  recoveryOpen.addEventListener("click", () => {
    if (recoveryId) host.openMeeting(recoveryId, "notes");
  });

  function showFinish(item: NonNullable<MeetingsState["recording"]>): void {
    finished = item;
    finishFailed = undefined;
    finishSteps.set(null);
    finishProgress.set(false);
    // The sample device has no events: it plays the steps of the pass.
    if (!isTauri()) {
      const play = [["sent", 600], ["thinking", 1600], ["writing", 4200], ["classifying", 6000], ["done", 8000]] as const;
      // `?finish=fails` plays a summary that fails, to see how the page says it.
      if (new URLSearchParams(location.search).get("finish") === "fails") {
        window.setTimeout(() => { if (finished === item) onFinishEvent({ kind: "state", meeting: item.id, pass: "final", state: "failed", code: "meetingsSummaryFailed" }); }, 2500);
      } else for (const [step, at] of play) window.setTimeout(() => { if (finished === item) finishStep(step); }, at);
    }
    organize.follow(item.id).catch(() => {});
    finishWatchUntil = Date.now() + FAST_MS;
    host.selectTab("finish");
    host.focusPage(finishHeading, "finish");
    void updateFinish();
  }

  async function openNotes(): Promise<void> {
    if (!notesId) {
      notesId = await desktop.createMeetingNotes();
    }
    host.selectTab("notes");
    host.focusPage(notesHeading, "notes");
  }

  function flushNotes(): void {
    void saveScratch();
    clearScratch();
  }

  function onTabSelect(id: string): void {
    if (id !== "finish") window.clearTimeout(finishPoll);
    if (id !== "notes" && notesId) flushNotes();
    if (id !== "recover-notes") {
      lockWarning.set(false);
      recoveryId = undefined;
      recoveryText.value = "";
    }
  }

  return {
    retranslateOrganize: () => {
      organize.retranslate();
      finishSteps.retranslate();
    },
    finishPanel,
    notesPanel,
    recoveryPanel,
    recoveryNotice,
    showFinish,
    updateFinish,
    openNotes,
    flushNotes,
    drawRecovery,
    openRecovery,
    prepareNotesForLock,
    clearPrivatePages,
    onTabSelect,
  };
}
