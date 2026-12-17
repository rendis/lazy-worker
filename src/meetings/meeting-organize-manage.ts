import { desktop, type MeetingKind, type MeetingOrganization, type MeetingOrganizeOp, type MeetingTag } from "../bridge/desktop";
import type { Language, Message } from "../i18n/messages";
import { collapse, fill, h, icon } from "../ui/dom";
import { actionButton, confirmInline, countBadge, iconButton, notice, selectField, tip } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { kindName } from "./meeting-organize";

/**
 * "Tipos y etiquetas": the one list of types and the registry of tags. The person adds, renames and removes types, accepts or
 * dismisses the ones that the app suggests, and renames, merges or removes tags. The app never makes a type by itself: it
 * only suggests. A name came from the person or from a meeting, so it is shown as text only. Every question asks in place.
 */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  /** Something changed: the library and the document read their lists again. */
  changed(): void;
};

export function mountOrganizeManage(host: Host) {
  const t = host.translate;
  const shell = document.getElementById("meetings-organize-window")!;
  const body = document.getElementById("meetings-organize-body")!;
  const dialog = mountWindow(shell, document.getElementById("meetings-organize-close") ?? undefined, { onClose: () => body.replaceChildren() });
  let organization: MeetingOrganization | undefined;

  async function load(): Promise<void> {
    organization = await desktop.getMeetingOrganization();
    draw();
  }

  async function run(op: MeetingOrganizeOp): Promise<void> {
    try {
      await desktop.organizeMeetings(op);
      await load();
      host.changed();
    } catch (error) {
      host.fail(error);
    }
  }

  /** A name that the person edits in place: Enter saves, Escape leaves it. */
  function renamer(current: string, save: (name: string) => void, label: string): HTMLInputElement {
    const input = h("input", { class: "org-input", type: "text", maxlength: "60", value: current, "aria-label": label, spellcheck: "false" });
    let done = false;
    const finish = (keep: boolean) => {
      if (done) return;
      done = true;
      const next = input.value.trim();
      if (keep && next && next !== current) save(next);
      else draw();
    };
    input.addEventListener("keydown", event => {
      if (event.key === "Enter") finish(true);
      else if (event.key === "Escape") {
        event.stopPropagation();
        finish(false);
      }
    });
    input.addEventListener("blur", () => finish(true));
    return input;
  }

  /**
   * A line of the list: a glyph, the name, what it counts, and its actions. The question of an action opens under the line, so
   * the line keeps its place and its words.
   */
  function line(options: { glyph: string; name: HTMLElement; extra?: HTMLElement[]; actions: HTMLElement[]; ask?: HTMLElement; lead?: HTMLElement }): HTMLElement {
    return h("div", { class: "org-line" }, h("div", { class: "org-row" }, options.lead ?? icon(options.glyph), options.name, ...(options.extra ?? []), h("span", { class: "org-actions" }, ...options.actions)), options.ask);
  }

  function kindLine(kind: MeetingKind): HTMLElement {
    const language = host.language();
    const name = h("span", { class: "org-name", title: kindName(kind, language) }, kindName(kind, language));
    const rename = iconButton({ icon: "pencil", label: t("orgKindRename") });
    const remove = iconButton({ icon: "trash-2", label: t("orgKindRemove") });
    const ask = confirmInline({ question: t("orgKindRemoveAsk"), detail: t("orgKindRemoveDetail"), yes: t("orgKindRemove"), class: "org-ask", onYes: () => void run({ op: "removeKind", key: kind.key }), onNo: () => asking.set(false) });
    const asking = collapse(ask.root);
    const row = line({ glyph: "shapes", name, actions: [rename.root, remove.root], ask: asking.root });
    rename.button.addEventListener("click", () => {
      const input = renamer(kindName(kind, language), next => void run({ op: "renameKind", key: kind.key, name: next, language }), t("orgKindRename"));
      name.replaceWith(input);
      input.focus();
      input.select();
    });
    remove.button.addEventListener("click", () => {
      asking.set(true);
      ask.no.focus({ preventScroll: true });
    });
    return row;
  }

  function suggestedLine(kind: MeetingKind): HTMLElement {
    const accept = actionButton({ icon: "plus", label: t("orgKindAccept"), class: "org-accept" });
    const dismiss = iconButton({ icon: "x", label: t("orgKindDismiss") });
    accept.addEventListener("click", () => void run({ op: "acceptKind", key: kind.key }));
    dismiss.button.addEventListener("click", () => void run({ op: "dismissKind", key: kind.key }));
    return line({ glyph: "sparkles", name: h("span", { class: "org-name", title: kindName(kind, host.language()) }, kindName(kind, host.language())), actions: [accept, dismiss.root] });
  }

  function tagLine(tag: MeetingTag, others: MeetingTag[]): HTMLElement {
    const name = h("span", { class: "org-name", title: tag.name }, `#${tag.name}`);
    const rename = iconButton({ icon: "pencil", label: t("orgTagRename") });
    const merge = iconButton({ icon: "git-merge", label: t("orgTagMerge") });
    const remove = iconButton({ icon: "trash-2", label: t("orgTagRemove") });
    const lead = tag.origin === "system" ? tip({ text: t("orgTagMadeByApp"), class: "org-origin" }, icon("sparkles")) : icon("tag");
    const pick = selectField({ class: "org-select", attributes: { "aria-label": fill(t("orgTagMergeInto"), { tag: tag.name }) } });
    for (const other of others) pick.append(h("option", { value: other.name }, `#${other.name}`));
    const mergeAsk = confirmInline({
      question: h("span", { class: "org-merge-question" }, fill(t("orgTagMergeInto"), { tag: `#${tag.name}` }), pick), yes: t("orgTagMergeYes"), yesIcon: "git-merge", tone: "primary", class: "org-ask",
      onYes: () => void run({ op: "mergeTags", from: tag.name, into: pick.value }), onNo: () => asking.set(false),
    });
    const removeAsk = confirmInline({ question: t("orgTagRemoveAsk"), yes: t("orgTagRemove"), class: "org-ask", onYes: () => void run({ op: "removeTag", name: tag.name }), onNo: () => asking.set(false) });
    const mergeBox = collapse(mergeAsk.root);
    const removeBox = collapse(removeAsk.root);
    const asking = { root: h("div", {}, mergeBox.root, removeBox.root), set: (on: boolean) => { mergeBox.set(on); removeBox.set(on); } };
    const ask = (which: "merge" | "remove") => {
      mergeBox.set(which === "merge");
      removeBox.set(which === "remove");
      (which === "merge" ? mergeAsk : removeAsk).no.focus({ preventScroll: true });
    };
    merge.button.disabled = others.length === 0;
    merge.button.addEventListener("click", () => ask("merge"));
    remove.button.addEventListener("click", () => ask("remove"));
    rename.button.addEventListener("click", () => {
      const input = renamer(tag.name, next => void run({ op: "renameTag", from: tag.name, to: next.replace(/^#/, "").replace(/\s+/g, "-") }), t("orgTagRename"));
      name.replaceWith(input);
      input.focus();
      input.select();
    });
    return line({ glyph: "tag", lead, name, extra: [countBadge(String(tag.count))], actions: [rename.root, merge.root, remove.root], ask: asking.root });
  }

  function draw(): void {
    if (!organization) return;
    const add = h("input", { class: "org-input org-add-input", type: "text", maxlength: "60", placeholder: t("orgKindAdd"), "aria-label": t("orgKindAdd"), spellcheck: "false" });
    const addButton = actionButton({ icon: "plus", label: t("orgKindAddButton") });
    const submit = () => {
      const name = add.value.trim();
      if (!name) return;
      add.value = "";
      void run({ op: "addKind", name, language: host.language() });
    };
    addButton.addEventListener("click", submit);
    add.addEventListener("keydown", event => {
      if (event.key === "Enter") {
        event.preventDefault();
        submit();
      }
    });
    const suggested = organization.suggestedKinds;
    body.replaceChildren(
      ...(organization.readOnly ? [notice({ icon: "info", text: t("meetingsOrganizationReadOnly") })] : []),
      h("p", { class: "setting-note" }, t("orgManageNote")),
      h("section", { class: "org-section" }, h("h3", { class: "org-head" }, icon("shapes"), t("orgKinds")),
        h("div", { class: "org-list" }, ...organization.kinds.map(kindLine)), h("div", { class: "org-add" }, add, addButton)),
      ...(suggested.length > 0 ? [h("section", { class: "org-section" }, h("h3", { class: "org-head" }, icon("sparkles"), t("orgKindSuggested")), h("div", { class: "org-list" }, ...suggested.map(suggestedLine)))] : []),
      h("section", { class: "org-section" }, h("h3", { class: "org-head" }, icon("tag"), t("orgTags")),
        organization.tags.length === 0
          ? h("p", { class: "setting-note" }, t("orgTagsEmpty"))
          : h("div", { class: "org-list" }, ...organization.tags.map(tag => tagLine(tag, organization!.tags.filter(other => other.name !== tag.name))))),
    );
    // A newer release wrote the registry: it reads here, and nothing offers a change that could not be kept.
    if (organization.readOnly) for (const control of body.querySelectorAll<HTMLButtonElement | HTMLInputElement | HTMLSelectElement>("button, input, select")) control.disabled = true;
    host.refreshIcons();
  }

  return {
    async open(from?: HTMLElement): Promise<void> {
      try {
        await load();
      } catch (error) {
        host.fail(error);
        return;
      }
      dialog.open(from);
    },
    retranslate(): void {
      if (dialog.isOpen()) draw();
    },
  };
}
