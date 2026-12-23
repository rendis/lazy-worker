import "./meeting-parts.css";
import { desktop, type MeetingDocument, type MeetingItem } from "../bridge/desktop";
import type { Language, Message } from "../i18n/messages";
import { collapse, fill, h, icon, setText } from "../ui/dom";
import { fadeThrough } from "../ui/motion";
import { formatMeetingLength, formatRecent } from "../ui/time";
import { actionButton, confirmCard, emptyState, iconButton } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { meetingTitle } from "./meeting-live";

type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  library(): MeetingItem[];
  /** Saves what the person wrote. Says whether the document can change now. */
  leave(): Promise<boolean>;
  /** The meeting has other lines now. */
  changed(): Promise<void>;
  open(id: string): void;
};

/** The meetings that can be joined with one: the closest in time first, since two halves of a call follow each other. */
export function neighbours(meeting: Pick<MeetingItem, "id" | "startedAt">, all: readonly MeetingItem[]): MeetingItem[] {
  return all.filter(other => other.id !== meeting.id)
    .sort((a, b) => Math.abs(a.startedAt - meeting.startedAt) - Math.abs(b.startedAt - meeting.startedAt)).slice(0, 30);
}

/**
 * Puts right a recording that took two calls as one, or one call as two. "Separar en dos" shows a cut between the
 * paragraphs of the transcript, and the one that the person presses starts a meeting of its own. "Unir con otra" lists the
 * meetings that are close in time. Each one undoes the other, and both ask at their button.
 */
export function meetingParts(host: Host) {
  const t = host.translate;
  /** The meeting whose cuts show. */
  let choosing: string | null = null;
  let busy = false;
  let drawAgain: (() => void) | undefined;

  const guideText = h("span", {});
  const guideClose = iconButton({ icon: "x", label: t("cancel"), onClick: () => stop() });
  const guide = collapse(h("div", { class: "doc-parts-bar", role: "status" }, icon("split"), guideText, guideClose.root));

  let made: string | null = null;
  const noteText = h("span", {});
  const noteOpen = actionButton({ icon: "arrow-right", label: "", class: "doc-parts-open", onClick: () => { if (made) host.open(made); } });
  const noteClose = iconButton({ icon: "x", label: t("close"), onClick: () => note.set(false) });
  const note = collapse(h("div", { class: "doc-parts-bar", role: "status" }, icon("check"), noteText, noteOpen, noteClose.root));

  function words(): void {
    setText(guideText, t("docSplitGuide"));
    setText(noteText, t("docSplitDone"));
    setText(noteOpen.querySelector<HTMLElement>("span")!, t("docSplitOpen"));
    guideClose.setLabel(t("cancel"));
    noteClose.setLabel(t("close"));
  }

  function stop(): void {
    choosing = null;
    guide.set(false);
    drawAgain?.();
  }

  async function run(work: () => Promise<void>): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      if (await host.leave()) await work();
    } catch (error) {
      host.fail(error);
    } finally {
      busy = false;
    }
  }

  /** The cut before a paragraph, while the person chooses where the second meeting starts. */
  function cut(meeting: string, segment: number): HTMLElement {
    const confirm = confirmCard({
      question: t("docSplitAsk"), detail: t("docSplitDetail"), yes: t("docSplitHere"), yesIcon: "split", tone: "primary",
      onYes: () => void run(async () => {
        made = await desktop.splitMeeting(meeting, segment);
        stop();
        await host.changed();
        note.set(true);
      }),
    });
    const button = actionButton({ icon: "split", label: t("docSplitHere"), class: "doc-cut-button", onClick: () => confirm.open(button) });
    return h("div", { class: "doc-cut" }, button);
  }

  // --- Unir con otra ---------------------------------------------------------------------------------------------------

  const shell = document.getElementById("meetings-join-window")!;
  const body = document.getElementById("meetings-join-body")!;
  const dialog = mountWindow(shell, document.getElementById("meetings-join-close") ?? undefined, { onClose: () => body.replaceChildren() });

  function join(meeting: MeetingDocument, from: HTMLElement): void {
    const near = neighbours(meeting, host.library());
    const locale = host.language();
    body.replaceChildren(...(near.length === 0 ? [emptyState({ icon: "merge", title: t("docJoinNone") })] : near.map(other => {
      const title = meetingTitle(other, t);
      const confirm = confirmCard({
        question: fill(t("docJoinAsk"), { title }), detail: t("docJoinDetail"), yes: t("docJoinYes"), yesIcon: "merge", tone: "warning",
        onYes: () => void run(async () => {
          await desktop.joinMeetings(meeting.id, other.id);
          dialog.close();
          note.set(false);
          await host.changed();
        }),
      });
      const row = h("button", { type: "button", class: "doc-join-row" }, icon("file-text"),
        h("span", { class: "doc-join-words" }, h("strong", { title }, title),
          h("span", {}, `${formatRecent(other.startedAt, locale, { today: t("homeToday"), yesterday: t("homeYesterday") })} · ${formatMeetingLength(other.seconds)}`)),
        icon("merge"));
      row.addEventListener("click", () => confirm.open(row));
      return row;
    })));
    host.refreshIcons();
    dialog.open(from, body.querySelector<HTMLElement>("button") ?? undefined);
  }

  return {
    guide,
    note,
    join,
    /** Shows the cuts in the transcript of a meeting. */
    choose(meeting: string): void {
      choosing = meeting;
      words();
      note.set(false);
      guide.set(true);
    },
    /** Puts the cuts between the paragraphs that show, or takes them away. */
    draw(list: HTMLElement, meeting: string, turns: readonly { key: number }[]): void {
      drawAgain = () => fadeThrough(list, () => this.draw(list, meeting, turns));
      list.querySelectorAll(".doc-cut").forEach(old => old.remove());
      if (choosing !== meeting) {
        if (choosing !== null) {
          choosing = null;
          guide.set(false);
        }
        return;
      }
      for (const turn of turns.slice(1)) list.querySelector(`[data-turn="${turn.key}"]`)?.prepend(cut(meeting, turn.key));
      host.refreshIcons();
    },
    /** Another meeting shows: what was said about the last one goes. */
    clear(): void {
      choosing = null;
      made = null;
      guide.set(false);
      note.set(false);
    },
    retranslate: words,
  };
}
