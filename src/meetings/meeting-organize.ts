import "./meeting-organize.css";
import { desktop, type MeetingDocument, type MeetingFolder, type MeetingKind, type MeetingOrganization, type MeetingOrganized, type MeetingSuggested } from "../bridge/desktop";
import type { SummaryEvent } from "../bridge/meeting-types";
import type { Language, Message } from "../i18n/messages";
import { collapse, fill, h, icon, labels, setText } from "../ui/dom";
import { mountPopover } from "../ui/menus";
import { fadeThrough, hideNow, setHidden, still } from "../ui/motion";
import { actionButton, iconButton, notice, progressBar } from "../ui/ui";

/**
 * What the app does with a finished meeting, as the document shows it: the Type row, the tags that wait for a yes, and the
 * card under the title. The card says "Clasificando…" while the call runs, then where the meeting was saved with its type and
 * tags and one Undo, or, when the app does not organize by itself, the same as a proposal that one tap applies. Every name here
 * (a folder, a tag, a type) came from a meeting or from the person: it is shown as text only.
 */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  editable: boolean;
  folders(): MeetingFolder[];
  meeting(): MeetingDocument | null;
  /** The type that the person chose: saved with the rest of the meeting. */
  setKind(key: string): void;
  /** A tag that the person accepted. */
  addTag(tag: string): void;
  /** Reads the meeting again, and the library: a folder may have been made. */
  reload(): Promise<void>;
  /** Opens the window of types and tags. */
  manage(from: HTMLElement): void;
};

/** A classification that the app did this long ago no longer needs its card: the record stays for Undo in the vault. */
const RECENT_SECONDS = 600;
const UNDONE_MS = 3200;

/** The name of a type in the language of the page. */
export const kindName = (kind: MeetingKind, language: Language): string => (language === "es" ? kind.es : kind.en) || kind.en || kind.es;

export function mountDocumentOrganize(host: Host) {
  const t = host.translate;
  const { bind, track, retranslate } = labels(t);
  let organization: MeetingOrganization | undefined;
  /** The call runs now for the open meeting; it failed; the person just undid it. */
  let working = false;
  let failed = false;
  let undone = false;
  let undoneTimer = 0;
  /** The meeting whose classification this window saw finish, so its card stays after the first minutes too. */
  let seen: string | null = null;

  const named = (key: string | null | undefined): string | undefined => {
    const found = organization?.kinds.find(kind => kind.key === key) ?? organization?.suggestedKinds.find(kind => kind.key === key);
    return found ? kindName(found, host.language()) : undefined;
  };

  // --- The Type row ----------------------------------------------------------------------------------------------------

  const kindLabel = h("span", { class: "doc-folder-name" });
  const kindButton = h("button", { type: "button", class: "doc-folder-button doc-kind-button" }, kindLabel, icon("chevron-down"));
  const kindPanel = h("div", { class: "doc-folder-panel", role: "menu" });
  const kindPopover = mountPopover(kindButton, kindPanel);
  kindButton.disabled = !host.editable;
  const suggestedKind = h("button", { type: "button", class: "doc-suggested doc-suggested-kind" }, icon("sparkles"), h("span", { class: "doc-suggested-name" }), icon("check"));
  const kindBox = h("span", { class: "doc-kind-box" }, h("span", { class: "doc-folder-box" }, kindButton, kindPanel), suggestedKind);
  track(() => kindButton.setAttribute("aria-label", t("docKindPick")));

  function drawKind(): void {
    const meeting = host.meeting();
    const current = named(meeting?.kind);
    setText(kindLabel, current ?? t("docKindNone"));
    kindButton.toggleAttribute("data-empty", !current);
    kindPanel.replaceChildren(
      ...(organization?.kinds ?? []).map(kind => {
        const row = h("button", { type: "button", class: "menu-item", role: "menuitemradio", "aria-checked": String(kind.key === meeting?.kind) },
          icon("shapes"), h("span", { class: "menu-name" }, kindName(kind, host.language())), kind.key === meeting?.kind ? icon("check") : false);
        row.addEventListener("click", () => {
          kindPopover.close();
          host.setKind(kind.key);
        });
        return row;
      }),
      ...(host.editable ? [(() => {
        const manage = h("button", { type: "button", class: "menu-item doc-kind-manage", role: "menuitem" }, icon("settings-2"), h("span", { class: "menu-name" }, t("docKindManage")));
        manage.addEventListener("click", () => {
          kindPopover.close();
          host.manage(kindButton);
        });
        return manage;
      })()] : []),
    );
    const proposed = host.editable && !organization?.readOnly ? meeting?.suggested?.kind ?? null : null;
    const name = proposed ? named(proposed) : undefined;
    setHidden(suggestedKind, !name);
    if (name) {
      setText(suggestedKind.querySelector<HTMLElement>(".doc-suggested-name")!, name);
      suggestedKind.setAttribute("aria-label", fill(t("docKindSuggested"), { name }));
      suggestedKind.title = fill(t("docKindSuggested"), { name });
    }
    host.refreshIcons();
  }
  suggestedKind.addEventListener("click", () => {
    const meeting = host.meeting();
    if (!meeting) return;
    desktop.organizeMeetings({ op: "accept", id: meeting.id, part: "kind" }).then(() => host.reload()).catch(host.fail);
  });

  // --- The tags that wait for a yes -----------------------------------------------------------------------------------

  const pendingTags = h("span", { class: "doc-suggested-tags" });
  function drawTags(): void {
    const meeting = host.meeting();
    const waiting = host.editable ? (meeting?.suggested?.tags ?? []).filter(tag => !meeting!.tags.includes(tag)) : [];
    pendingTags.replaceChildren(...waiting.map(tag => {
      const chip = h("button", { type: "button", class: "doc-suggested", title: fill(t("docTagAccept"), { tag }), "aria-label": fill(t("docTagAccept"), { tag }) },
        icon("plus"), h("span", { class: "doc-suggested-name" }, `#${tag}`));
      chip.addEventListener("click", () => host.addTag(tag));
      return chip;
    }));
    host.refreshIcons();
  }

  // --- The card -------------------------------------------------------------------------------------------------------

  const glyph = h("span", { class: "doc-org-glyph", "aria-hidden": "true" });
  const text = h("span", { class: "doc-org-text" });
  const chips = h("span", { class: "doc-org-chips" });
  const bar = progressBar({ label: t("docOrgWorking"), class: "doc-org-bar" });
  bar.set(null);
  const undo = actionButton({ icon: "undo-2", label: bind(h("span"), "docOrgUndo"), class: "doc-org-undo" });
  const apply = actionButton({ icon: "check", tone: "primary", label: bind(h("span"), "docOrgApply"), class: "doc-org-apply" });
  const dismissControl = iconButton({ icon: "x", label: t("docOrgDismiss"), class: "doc-org-dismiss" });
  track(() => dismissControl.setLabel(t("docOrgDismiss")));
  // A newer release wrote the registry: the card still says what was done, and nothing offers to change it.
  const readOnlyNote = notice({ icon: "info", text: bind(h("span"), "meetingsOrganizationReadOnly"), class: "doc-org-read-only" });
  const body = h("div", { class: "doc-org-body" }, text, chips, bar.root, readOnlyNote);
  const card = h("div", { class: "doc-organize", role: "status" }, glyph, body, h("span", { class: "doc-org-actions" }, undo, apply, dismissControl.root));
  const cardBox = collapse(card);
  setHidden(cardBox.root, !host.editable);

  type Shown = { state: "working" | "failed" | "undone" | "done" | "suggest"; organized?: MeetingOrganized; suggested?: MeetingSuggested };
  /** What the card shows (`""` closed), `null` after a reset: the next draw always applies. */
  let drawn: string | null = null;
  /** The meeting the card speaks of: its buttons act on it, and only while it is still the open one. */
  let owner: string | null = null;

  function folderPath(id: string | null | undefined): string | undefined {
    if (!id) return undefined;
    const known = host.folders();
    const names: string[] = [];
    for (let at = known.find(folder => folder.id === id); at && names.length < 4; at = at.parent ? known.find(folder => folder.id === at!.parent) : undefined) names.unshift(at.name);
    return names.length ? names.join(" › ") : undefined;
  }

  function chipsOf(kind: string | null | undefined, tags: string[]): HTMLElement[] {
    const name = named(kind);
    return [
      ...(name ? [h("span", { class: "doc-org-chip" }, icon("shapes"), name)] : []),
      ...tags.map(tag => h("span", { class: "doc-org-chip" }, icon("tag"), tag)),
    ];
  }

  function shown(): Shown | undefined {
    const meeting = host.meeting();
    if (!meeting || !host.editable) return undefined;
    if (working) return { state: "working" };
    if (undone) return { state: "undone" };
    if (failed) return { state: "failed" };
    const suggested = meeting.suggested;
    if (suggested && (suggested.kind || suggested.tags.length > 0 || suggested.folder)) return { state: "suggest", suggested };
    const organized = meeting.organized;
    if (organized && (seen === meeting.id || Date.now() / 1000 - organized.at < RECENT_SECONDS)) return { state: "done", organized };
    return undefined;
  }

  function fillCard(now: Shown): void {
    // The card is closed, or its content has faded out: what the state does not use goes away at once.
    card.dataset.state = now.state;
    glyph.replaceChildren(icon(now.state === "working" ? "sparkles" : now.state === "failed" ? "info" : now.state === "suggest" ? "sparkles" : now.state === "undone" ? "undo-2" : "folder-check"));
    hideNow(bar.root, now.state !== "working");
    hideNow(undo, now.state !== "done");
    hideNow(apply, now.state !== "suggest");
    hideNow(dismissControl.root, now.state !== "suggest" && now.state !== "failed");
    const locked = !!organization?.readOnly && (now.state === "suggest" || now.state === "done");
    hideNow(readOnlyNote, !locked);
    apply.disabled = locked;
    undo.disabled = locked;
    dismissControl.button.disabled = locked;
    let words = "";
    let parts: HTMLElement[] = [];
    if (now.state === "working") words = t("docOrgWorking");
    else if (now.state === "failed") words = t("docOrgFailed");
    else if (now.state === "undone") words = t("docOrgDone");
    else if (now.state === "done" && now.organized) {
      const path = folderPath(now.organized.folder);
      words = path ? fill(t("docOrgSaved"), { folder: path }) : now.organized.kind ? fill(t("docOrgKind"), { kind: named(now.organized.kind) ?? "" }) : t("docOrgSaved").replace("{folder}", "");
      parts = chipsOf(path ? now.organized.kind : null, now.organized.tags);
    } else if (now.suggested) {
      const pick = now.suggested.folder;
      const path = pick ? (pick.id ? folderPath(pick.id) : pick.path.join(" › ")) : undefined;
      words = pick && path ? fill(t(pick.id ? "docOrgSuggestFolder" : "docOrgSuggestNew"), { folder: path }) : t("docOrgIntro");
      parts = chipsOf(now.suggested.kind, now.suggested.tags);
    }
    setText(text, words);
    chips.replaceChildren(...parts);
    host.refreshIcons();
  }

  /** Draws the card for what the meeting holds now: it opens, changes its words in place, or closes. */
  function drawCard(): void {
    const now = shown();
    const signature = now ? JSON.stringify([host.meeting()?.id, now, host.language(), organization?.kinds.length ?? -1, host.folders().length, organization?.readOnly]) : "";
    if (signature === drawn) return;
    const was = !!drawn;
    drawn = signature;
    owner = now ? host.meeting()?.id ?? null : null;
    if (!now) {
      cardBox.set(false);
      return;
    }
    if (!was || still(card)) {
      fillCard(now);
      cardBox.set(true);
    } else fadeThrough(card, () => fillCard(now));
    cardBox.set(true);
  }

  /** The open meeting, when the card was drawn for it. */
  const cardMeeting = (): MeetingDocument | null => {
    const meeting = host.meeting();
    return meeting && meeting.id === owner ? meeting : null;
  };

  apply.addEventListener("click", () => {
    const meeting = cardMeeting();
    if (!meeting) return;
    apply.disabled = true;
    desktop.organizeMeetings({ op: "accept", id: meeting.id, part: "all" }).then(() => host.reload()).catch(host.fail).finally(() => { apply.disabled = false; });
  });
  dismissControl.button.addEventListener("click", () => {
    const meeting = cardMeeting();
    if (!meeting) return;
    failed = false;
    if (!meeting.suggested) {
      drawCard();
      return;
    }
    desktop.organizeMeetings({ op: "dismiss", id: meeting.id }).then(() => host.reload()).catch(host.fail);
  });
  undo.addEventListener("click", () => {
    const meeting = cardMeeting();
    if (!meeting) return;
    undo.disabled = true;
    desktop.organizeMeetings({ op: "undo", id: meeting.id }).then(async () => {
      // Another meeting opened meanwhile: the undo is done, but its card is gone.
      if (host.meeting()?.id !== meeting.id) return;
      undone = true;
      window.clearTimeout(undoneTimer);
      undoneTimer = window.setTimeout(() => { undone = false; drawCard(); }, UNDONE_MS);
      await host.reload();
    }).catch(host.fail).finally(() => { undo.disabled = false; });
  });

  /** The kind of a meeting, and the words, everywhere they show. */
  function show(): void {
    drawKind();
    drawTags();
    drawCard();
  }

  return {
    kindRow: kindBox,
    pendingTags,
    card: cardBox.root,
    /** The types are read again (the list changed, or the document opened). */
    async load(): Promise<void> {
      try {
        organization = await desktop.getMeetingOrganization();
      } catch {
        organization ??= undefined;
      }
      show();
    },
    show,
    /** Another meeting opens: what was said of the last one no longer holds. */
    reset(): void {
      working = false;
      failed = false;
      undone = false;
      seen = null;
      drawn = null;
      owner = null;
      window.clearTimeout(undoneTimer);
      cardBox.set(false);
      kindPopover.close();
    },
    /** The pass of the classification, from `meeting-summary`. */
    event(event: SummaryEvent): void {
      const meeting = host.meeting();
      if (!meeting || event.meeting !== meeting.id) return;
      if (event.kind === "state" && event.pass === "classify") {
        working = event.state === "working";
        if (event.state === "failed") failed = true;
        else if (event.state === "working") failed = false;
        drawCard();
      } else if (event.kind === "classified") {
        seen = meeting.id;
        void host.reload().then(() => this.load());
      }
    },
    /** The sample device has no events: it shows the pass for a moment, then reads the meeting. */
    simulate(): void {
      working = true;
      failed = false;
      drawCard();
      window.setTimeout(() => {
        working = false;
        if (new URLSearchParams(location.search).get("classify") === "fail") {
          failed = true;
          drawCard();
          return;
        }
        seen = host.meeting()?.id ?? null;
        void host.reload().then(() => this.load());
      }, 1800);
    },
    retranslate(): void {
      retranslate();
      drawn = null;
      show();
    },
  };
}
