// The sample mailbox: conversations with sample texts and files.
import { type MailboxCheck, type MailboxConversation, type MailboxItem, type MailboxParty, type MailboxPasted, type MailboxSummary } from "../desktop-types";
import { previewQuery } from "./base";

/** The mailbox of a preview: the frames of the design, with sample texts and files. */
const previewMailbox = new Map<string, MailboxItem[]>();
const mailboxListeners = new Set<(party: MailboxParty) => void>();
function mailboxKey(party: MailboxParty): string {
  return "device" in party ? `device:${party.device}` : `peer:${party.peer}`;
}
function previewMailboxItems(party: MailboxParty): MailboxItem[] {
  const key = mailboxKey(party);
  let items = previewMailbox.get(key);
  if (!items) {
    const now = Math.floor(Date.now() / 1000);
    const base = { text: null, name: null, size: 0, folder: false, error: null, read: true, done: 0, missing: false, place: null, secret: false, expiresAt: null };
    items = "device" in party
      ? [
        { ...base, id: "d1", at: now - 130, mine: true, text: "Here is the staging key note and the clips.", status: "delivered" },
        { ...base, id: "d2", at: now - 100, mine: true, name: "Clips.zip", size: 1_800_000_000, folder: true, status: "sending", done: 720_000_000 },
        { ...base, id: "d3", at: now - 90, mine: true, name: "report-q3.pdf", size: 4_200_000, status: "queued" },
        { ...base, id: "d4", at: now - 60, mine: false, text: "Got it, thanks", status: "received", read: false },
        { ...base, id: "d5", at: now - 10, mine: false, name: "screenshot.png", size: 320_000, status: "saved", read: false, place: "~/Downloads/Lazy Worker/iMac del estudio" },
        { ...base, id: "d6", at: now - 5, mine: true, text: "Are you there?", status: "failed", error: "mailboxOffline" },
      ]
      : [
        { ...base, id: "p1", at: now - 130, mine: false, text: "Here is the staging key note and the clips.", status: "received" },
        { ...base, id: "p2", at: now - 100, mine: false, name: "Clips.zip", size: 1_800_000_000, folder: true, status: "arriving", done: 720_000_000, read: false },
        { ...base, id: "p3", at: now - 90, mine: false, name: "report-q3.pdf", size: 4_200_000, status: "saved", read: false, place: "~/Downloads/Lazy Worker/MacBook Pro" },
        { ...base, id: "p4", at: now - 60, mine: true, text: "Got it, thanks", status: "delivered" },
        { ...base, id: "p5", at: now - 40, mine: true, name: "screenshot.png", size: 320_000, status: "waiting" },
        { ...base, id: "p6", at: now - 3 * 86400, mine: false, name: "old-notes.txt", size: 1_200, status: "saved", missing: true, place: "~/Downloads/Lazy Worker/MacBook Pro" },
        { ...base, id: "p7", at: now - 80, mine: false, secret: true, status: "received", read: false, expiresAt: now + 520 },
      ];
    if (previewQuery.has("mailbox-empty")) items = [];
    previewMailbox.set(key, items);
  }
  return items;
}
/** A preview shows a mailbox off there with `?mailbox-off`, and a device not reached with `?mailbox-away`. */
function previewMailboxCheck(party: MailboxParty): MailboxCheck | null {
  if (!("device" in party)) return null;
  const at = Math.floor(Date.now() / 1000) - 75;
  if (previewQuery.has("mailbox-off")) return { at, outcome: "off", reason: null };
  if (previewQuery.has("mailbox-away")) return { at, outcome: "unreachable", reason: "sshTimeout" };
  return { at, outcome: "allowed", reason: null };
}
function previewMailboxGranted(party: MailboxParty): boolean | null {
  return "device" in party ? previewMailboxCheck(party)?.outcome !== "off" : null;
}
function previewMailboxChanged(party: MailboxParty): void {
  for (const listener of mailboxListeners) listener(party);
}

export async function mailboxList(party: MailboxParty): Promise<MailboxConversation> {
  const items = previewMailboxItems(party).map(item => ({ ...item }));
  // The file that arrives grows in a preview, so its bar moves.
  for (const item of previewMailboxItems(party)) {
    if ((item.status === "sending" || item.status === "arriving") && item.done < item.size) item.done = Math.min(item.size, item.done + 9_000_000);
  }
  const folder = "device" in party ? "~/Downloads/Lazy Worker/iMac del estudio" : "~/Downloads/Lazy Worker/MacBook Pro";
  return { items, folder, granted: previewMailboxGranted(party), check: previewMailboxCheck(party) };
}

export async function mailboxSummary(): Promise<MailboxSummary[]> {
  return [{ device: "studio" }, { peer: "studio" }].map(party => ({
    party, unread: previewMailboxItems(party).filter(item => !item.read).length,
    pending: previewMailboxItems(party).filter(item => ["waiting", "compressing", "queued", "sending", "arriving", "pickingUp"].includes(item.status)).length,
    granted: previewMailboxGranted(party),
    check: previewMailboxCheck(party),
  }));
}

export async function mailboxSendText(party: MailboxParty, text: string, secret = false): Promise<void> {
  const trimmed = text.trim();
  if (!trimmed) throw "mailboxTextEmpty";
  previewMailboxItems(party).push({
    id: `t${Date.now()}`, at: Math.floor(Date.now() / 1000), mine: true, text: secret ? null : trimmed, name: null, size: 0, folder: false,
    status: "device" in party ? "delivered" : "waiting", error: null, read: true, done: 0, missing: false, place: null,
    secret, expiresAt: null,
  });
  previewMailboxChanged(party);
}

/** The preview reads no pasteboard, so a paste stays text. */
export async function mailboxPaste(): Promise<MailboxPasted> {
  return { sent: "none", count: 0 };
}

export async function mailboxSendPaths(party: MailboxParty, paths: string[]): Promise<void> {
  for (const path of paths) {
    const name = path.split("/").pop() || "file";
    previewMailboxItems(party).push({
      id: `f${Date.now()}${name}`, at: Math.floor(Date.now() / 1000), mine: true, text: null, name, size: 2_000_000, folder: false,
      status: "device" in party ? "sending" : "waiting", error: null, read: true, done: 0, missing: false, place: null,
      secret: false, expiresAt: null,
    });
  }
  previewMailboxChanged(party);
}

export async function mailboxCancel(party: MailboxParty, id: string): Promise<void> {
  const item = previewMailboxItems(party).find(entry => entry.id === id);
  if (item) item.status = "stopped";
  previewMailboxChanged(party);
}

export async function mailboxRetry(party: MailboxParty, id: string): Promise<void> {
  const item = previewMailboxItems(party).find(entry => entry.id === id);
  if (item) Object.assign(item, { status: item.mine ? "sending" : "arriving", error: null, done: 0 });
  previewMailboxChanged(party);
}

export async function mailboxRemove(party: MailboxParty, id: string): Promise<void> {
  previewMailbox.set(mailboxKey(party), previewMailboxItems(party).filter(entry => entry.id !== id));
  previewMailboxChanged(party);
}

export async function mailboxClear(party: MailboxParty): Promise<void> {
  previewMailbox.set(mailboxKey(party), []);
  previewMailboxChanged(party);
}

export async function mailboxMarkRead(party: MailboxParty): Promise<void> {
  for (const item of previewMailboxItems(party)) item.read = true;
  previewMailboxChanged(party);
}

export async function onMailboxChanged(changed: (party: MailboxParty) => void): Promise<void> {
  mailboxListeners.add(changed);
}
