import { listen } from "@tauri-apps/api/event";
import type { MailboxConversation, MailboxParty, MailboxPasted, MailboxSummary } from "../desktop-types";
import * as preview from "../preview";
import { native } from "../preview/base";
import { call } from "./call";

export const mailboxBridge = {
  /** One conversation of the mailbox, newest last. */
  async mailboxList(party: MailboxParty): Promise<MailboxConversation> {
    if (native) return call("mailboxList", { party });
    return preview.mailbox.mailboxList(party);
  },
  /** The unread count of every conversation, and whether each device allows the mailbox. */
  async mailboxSummary(): Promise<MailboxSummary[]> {
    if (native) return call("mailboxSummary");
    return preview.mailbox.mailboxSummary();
  },
  /** Asks a device that this one controls for what waits for this one, now. */
  async mailboxCheck(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxCheck", { party });
  },
  /** With `secret`, the text stays in memory only on both devices, and expires after 10 minutes. */
  async mailboxSendText(party: MailboxParty, text: string, secret = false): Promise<void> {
    if (native) return call("mailboxSendText", { party, text, secret });
    return preview.mailbox.mailboxSendText(party, text, secret);
  },
  /** Sends files and folders that the person chose. A folder is compressed first. */
  async mailboxSendPaths(party: MailboxParty, paths: string[]): Promise<void> {
    if (native) return call("mailboxSendPaths", { party, paths });
    return preview.mailbox.mailboxSendPaths(party, paths);
  },
  /**
   * Sends the files and folders, or else the picture, that the person pasted. The app reads its own pasteboard, never
   * what the webview saw. `none` means it held neither, so the text of the paste can go into the field.
   */
  async mailboxPaste(party: MailboxParty): Promise<MailboxPasted> {
    if (native) return call("mailboxPaste", { party });
    return preview.mailbox.mailboxPaste();
  },
  async mailboxCancel(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxCancel", { party, id });
    return preview.mailbox.mailboxCancel(party, id);
  },
  async mailboxRetry(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxRetry", { party, id });
    return preview.mailbox.mailboxRetry(party, id);
  },
  async mailboxRemove(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxRemove", { party, id });
    return preview.mailbox.mailboxRemove(party, id);
  },
  async mailboxClear(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxClear", { party });
    return preview.mailbox.mailboxClear(party);
  },
  async mailboxMarkRead(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxMarkRead", { party });
    return preview.mailbox.mailboxMarkRead(party);
  },
  /** Puts a secret that arrived on the pasteboard. The app reads it from memory, so it never passes through here. */
  async mailboxCopySecret(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxCopySecret", { party, id });
  },
  /** Shows a file that arrived in Finder. A preview has no Finder. */
  async mailboxReveal(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxReveal", { party, id });
  },
  async mailboxOpen(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxOpen", { party, id });
  },
  /** Where files that arrive are saved. `null` goes back to Downloads. */
  async mailboxSetFolder(folder: string | null): Promise<void> {
    if (native) return call("mailboxSetFolder", { folder });
  },
  /** Calls `changed` with the conversation that changed. */
  async onMailboxChanged(changed: (party: MailboxParty) => void): Promise<void> {
    if (native) await listen<MailboxParty>("mailbox-changed", event => changed(event.payload));
    else preview.mailbox.onMailboxChanged(changed);
  },
};
