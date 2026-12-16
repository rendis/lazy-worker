import { listen } from "@tauri-apps/api/event";
import { isTauri } from "@tauri-apps/api/core";
import { desktop, type MeetingDocument, type MeetingFolder } from "../bridge/desktop";
import type { SummaryEvent } from "../bridge/meeting-types";
import type { Language, Message } from "../i18n/messages";
import { mountDocumentOrganize } from "./meeting-organize";

/**
 * The closing card of the finish page: after Stop, while the meeting is finalized, it says "Clasificando…" and then where the
 * meeting was saved, with Undo. It is the document's card, fed by the same `meeting-summary` events, for the meeting that ended.
 */
export function mountLiveOrganize(host: { translate(key: Message): string; language(): Language; refreshIcons(): void; fail(error: unknown): void }) {
  let meeting: MeetingDocument | null = null;
  /** The meeting that just ended: only its classification feeds the card. */
  let followed: string | null = null;
  let folders: MeetingFolder[] = [];
  /** Reads a meeting into the card. A read that comes back after another meeting ended is dropped: it says false. */
  const read = async (id: string): Promise<boolean> => {
    const [document, library] = await Promise.all([desktop.getMeeting(id), desktop.listMeetings()]);
    if (id !== followed) return false;
    meeting = document;
    folders = library.folders;
    return true;
  };
  const organize = mountDocumentOrganize({
    ...host, editable: true, folders: () => folders, meeting: () => meeting,
    setKind: () => {}, addTag: () => {}, manage: () => {},
    reload: async () => { if (meeting) await read(meeting.id); },
  });
  async function event(next: SummaryEvent): Promise<void> {
    const classify = next.kind === "classified" || (next.kind === "state" && next.pass === "classify");
    if (!classify || next.meeting !== followed) return;
    if (meeting?.id !== next.meeting) {
      if (!(await read(next.meeting))) return;
      await organize.load();
      if (next.meeting !== followed) return;
    }
    organize.event(next);
  }
  if (isTauri()) void listen<SummaryEvent>("meeting-summary", payload => void event(payload.payload).catch(host.fail));
  return {
    card: organize.card,
    /** A meeting just ended: its card follows it. The sample device has no events, so it plays the pass. */
    async follow(id: string): Promise<void> {
      if (meeting?.id === id) return;
      followed = id;
      organize.reset();
      meeting = null;
      if (!(await read(id))) return;
      await organize.load();
      if (id !== followed) return;
      if (!isTauri()) organize.simulate();
    },
    retranslate: organize.retranslate,
  };
}
