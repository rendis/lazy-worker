import { desktop, type MeetingEstimate, type MeetingFolder, type MeetingItem, type MeetingOrganization, type MeetingProposal } from "../bridge/desktop";
import type { Language, Message } from "../i18n/messages";
import { collapse, fill, h, icon } from "../ui/dom";
import { moreMenu } from "../ui/menus";
import { fadeText, fadeThrough, setHidden } from "../ui/motion";
import { actionButton, confirmInline, iconButton, notice, progressBar, textField } from "../ui/ui";
import { modelName } from "../ui/model-picker";
import { mountWindow } from "../ui/windows";
import { meetingTitle } from "./meeting-live";
import { kindName } from "./meeting-organize";

/**
 * "Reorganizar": the app proposes a tree of folders for the whole library by a policy, the base criteria (ours by default,
 * shown in the language of the app, folded to its first line until Edit opens it, editable and saved), plus optional
 * instructions for this run that win where the two conflict. Meetings with no type get one first, with tags. The person
 * sees what it would cost, can rename folders and move meetings in the proposal, skip a tag merge or a type, and applies it
 * as one step, which Undo takes back whole. It never changes a title. Titles, folders and tags here came from
 * meetings and from the person: they are shown as text only.
 */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  library(): { meetings: MeetingItem[]; folders: MeetingFolder[] };
  /** The library changed: it reads its lists again. */
  changed(): Promise<void> | void;
  /** The person's own base criteria (`null` is ours), and where they are saved. */
  criteria: { saved(): string | null; save(text: string | null): void };
};

/** How long the base criteria wait after the last key before they are saved, and the cost is measured again. */
const SAVE_DELAY = 700;

type Step = "ask" | "working" | "review" | "done";

export function mountReorganize(host: Host) {
  const t = host.translate;
  const shell = document.getElementById("meetings-reorganize-window")!;
  const body = document.getElementById("meetings-reorganize-body")!;
  let step: Step = "ask";
  /** The base criteria as the window shows them, and the instructions for this run. */
  let base = "";
  let extra = "";
  let estimate: MeetingEstimate | undefined;
  let proposal: MeetingProposal | undefined;
  let organization: MeetingOrganization | undefined;
  let moved = 0;
  /** What the last apply changed, in words, for the end of the flow. */
  let doneSummary = "";
  let canUndo = false;
  let epoch = 0;
  let saveTimer = 0;
  /** A save of the base criteria waits for its timer. */
  let saveWaiting = false;
  let measureTimer = 0;
  const skippedMerges = new Set<number>();
  /** Meetings whose type and tags the person left out of the proposal. */
  const skippedTypes = new Set<string>();
  /** The base criteria are open for editing (they show folded to their first line otherwise). */
  let editing = false;
  const dialog = mountWindow(shell, document.getElementById("meetings-reorganize-close") ?? undefined, { onClose: () => { flushSave(); epoch += 1; body.replaceChildren(); } });

  /** Our base criteria in the language of the app. */
  const ours = (): string => (estimate ? estimate.ours[host.language()] : "");
  const isOurs = (text: string): boolean => !!estimate && [estimate.ours.en, estimate.ours.es].some(own => own.trim() === text.trim());
  /** What the engine gets: `null` while the text is ours (in either language), so the app's own text is the one of its language. */
  const shownCriteria = (): string | null => (isOurs(base) || !base.trim() ? null : base.trim());

  /** Saves the base criteria now, when a save is waiting. Only a text that differs from ours is kept. */
  function flushSave(): void {
    if (!saveWaiting) return;
    window.clearTimeout(saveTimer);
    saveWaiting = false;
    const next = shownCriteria();
    if (next !== host.criteria.saved()) host.criteria.save(next);
  }

  function go(next: Step): void {
    step = next;
    if (!shell.hasAttribute("data-open") || !body.firstElementChild) {
      draw();
      return;
    }
    fadeThrough(body, draw);
  }

  // --- The trees ------------------------------------------------------------------------------------------------------

  function tree(folders: MeetingFolder[], place: (item: MeetingItem) => string | null, editable: boolean): HTMLElement {
    const { meetings } = host.library();
    const byName = (a: MeetingFolder, b: MeetingFolder) => a.name.localeCompare(b.name, host.language());
    const known = new Set(folders.map(folder => folder.id));
    const where = (item: MeetingItem) => { const id = place(item); return id && known.has(id) ? id : null; };
    const leaf = (item: MeetingItem): HTMLElement => {
      const here = where(item);
      const original = item.folder && host.library().folders.some(folder => folder.id === item.folder) ? item.folder : null;
      const row = h("div", { class: "org-leaf", ...(editable && here !== original ? { "data-moved": "" } : {}) }, icon("file-text"), h("span", { class: "org-leaf-name", title: meetingTitle(item, t) }, meetingTitle(item, t)));
      if (editable) {
        const menu = moreMenu({
          label: t("orgReorgMove"), icon: "folder-input", class: "org-leaf-move", fail: host.fail, refreshIcons: host.refreshIcons,
          choices: () => [
            { glyph: "inbox", label: t("orgReorgNoFolder"), run: () => moveTo(item, null) },
            ...ordered(folders).map(({ folder, depth }) => ({ glyph: "folder", label: `${"  ".repeat(depth)}${folder.name}`, run: () => moveTo(item, folder.id) })),
          ],
        });
        row.append(menu.root);
      }
      return row;
    };
    const node = (folder: MeetingFolder): HTMLElement => {
      const name = h("span", { class: "org-folder-name", title: folder.name }, folder.name);
      const head = h("div", { class: "org-folder" }, icon("folder"), name);
      if (editable) {
        const rename = iconButton({ icon: "pencil", label: t("orgReorgRenameFolder"), class: "org-folder-rename" });
        rename.button.addEventListener("click", () => {
          const input = h("input", { class: "org-input", type: "text", maxlength: "60", value: folder.name, "aria-label": t("orgReorgRenameFolder"), spellcheck: "false" });
          let done = false;
          const finish = (keep: boolean) => {
            if (done) return;
            done = true;
            const next = input.value.trim();
            if (keep && next && proposal) proposal.folders = proposal.folders.map(other => (other.id === folder.id ? { ...other, name: next } : other));
            draw();
          };
          input.addEventListener("keydown", event => {
            if (event.key === "Enter") finish(true);
            else if (event.key === "Escape") { event.stopPropagation(); finish(false); }
          });
          input.addEventListener("blur", () => finish(true));
          name.replaceWith(input);
          setHidden(rename.root, true);
          input.focus();
          input.select();
        });
        head.append(rename.root);
      }
      return h("div", { class: "org-node" }, head, h("div", { class: "org-children" },
        ...folders.filter(other => other.parent === folder.id).sort(byName).map(node), ...meetings.filter(item => where(item) === folder.id).map(leaf)));
    };
    const loose = meetings.filter(item => where(item) === null);
    return h("div", { class: "org-tree", role: "tree" },
      ...folders.filter(folder => folder.parent === null || !known.has(folder.parent)).sort(byName).map(node),
      ...(loose.length ? [h("div", { class: "org-node org-loose" }, h("div", { class: "org-folder" }, icon("inbox"), h("span", { class: "org-folder-name" }, t("orgReorgNoFolder"))), h("div", { class: "org-children" }, ...loose.map(leaf)))] : []));
  }

  function ordered(folders: MeetingFolder[]): { folder: MeetingFolder; depth: number }[] {
    const out: { folder: MeetingFolder; depth: number }[] = [];
    const walk = (parent: string | null, depth: number) => {
      for (const folder of folders.filter(other => other.parent === parent).sort((a, b) => a.name.localeCompare(b.name, host.language()))) {
        out.push({ folder, depth });
        walk(folder.id, depth + 1);
      }
    };
    walk(null, 0);
    return out;
  }

  function moveTo(item: MeetingItem, folder: string | null): void {
    if (!proposal) return;
    proposal.moves = { ...proposal.moves, [item.id]: folder };
    draw();
  }

  // --- The steps ------------------------------------------------------------------------------------------------------

  const count = (n: number, one: Message, many: Message): string => (n === 0 ? "" : n === 1 ? t(one) : fill(t(many), { n }));
  const summaryOf = (moved: number, folders: number, merges: number, typed: number): string => [count(typed, "orgReorgTypedOne", "orgReorgTyped"), count(moved, "orgReorgMovedOne", "orgReorgMoved"), count(folders, "orgReorgFoldersOne", "orgReorgFolders"), count(merges, "orgReorgMergesOne", "orgReorgMerges2")].filter(Boolean).join(" · ");

  const costWords = (): string => {
    if (!estimate) return "";
    const { quote, calls } = estimate;
    const plan = quote.engine === "copilot" ? t("meetingsEngineCopilot").split(" · ")[0] : quote.engine === "chatgpt" ? t("meetingsEngineChatgpt").split(" · ")[0] : quote.engine;
    const engine = quote.engine === "local" ? t("meetingsEngineLocal") : quote.model ? `${plan} · ${modelName(quote.model)}` : plan;
    const tokens = (quote.input + quote.output).toLocaleString(host.language());
    const cost = quote.credits === null ? fill(t("orgReorgCost"), { tokens, engine }) : fill(t("orgReorgCostCredits"), { tokens, engine, credits: quote.credits.toLocaleString(host.language(), { maximumFractionDigits: 2 }) });
    return calls > 1 ? `${cost} · ${fill(t("orgReorgCalls"), { n: calls })}` : cost;
  };

  function drawAsk(): HTMLElement[] {
    // A newer release wrote the registry: nothing here could be kept, so nothing is offered (and no paid proposal is made).
    const readOnly = !!organization?.readOnly;
    const criteria = textField({ rows: 5, class: "org-criteria", attributes: { maxlength: "2000", "aria-label": t("orgReorgBase"), id: "org-reorg-base" } }) as HTMLTextAreaElement;
    criteria.value = base;
    criteria.disabled = readOnly;
    const state = h("span", { class: "org-base-state", role: "status" }, icon("check"), h("span", {}));
    const stateText = state.lastElementChild as HTMLElement;
    const showState = () => {
      const own = isOurs(base);
      state.dataset.state = own ? "ours" : "saved";
      fadeText(stateText, t(own ? "orgReorgBaseOurs" : "orgReorgBaseSaved"));
    };
    const restore = actionButton({ icon: "rotate-ccw", label: t("orgReorgRestore"), class: "org-restore" });
    const ask = confirmInline({
      question: t("orgReorgRestoreAsk"), yes: t("orgReorgRestoreYes"), yesIcon: "rotate-ccw", tone: "primary", class: "org-ask",
      onYes: () => { closeAsk(); setBase(ours()); flushSave(); criteria.focus({ preventScroll: true }); },
      onNo: () => { closeAsk(); restore.focus({ preventScroll: true }); },
    });
    const asking = collapse(ask.root);
    const closeAsk = () => { asking.set(false); setHidden(restore, false); };
    restore.addEventListener("click", () => {
      setHidden(restore, true);
      asking.set(true);
      ask.no.focus({ preventScroll: true });
    });
    const syncRestore = () => { restore.disabled = readOnly || isOurs(base); };
    const setBase = (text: string) => {
      base = text;
      criteria.value = text;
      showState();
      syncRestore();
      syncFirst();
      queueSave();
    };
    const extraField = textField({ rows: 2, class: "org-criteria", attributes: { maxlength: "2000", "aria-label": t("orgReorgExtra"), placeholder: t("orgReorgPlaceholder"), id: "org-reorg-extra" } }) as HTMLTextAreaElement;
    extraField.value = extra;
    extraField.disabled = readOnly;
    const cost = h("p", { class: "setting-note org-cost" }, costWords());
    criteria.addEventListener("input", () => { base = criteria.value; syncRestore(); syncFirst(); queueSave(); });
    extraField.addEventListener("input", () => { extra = extraField.value; queueMeasure(cost); });
    // Saved a moment after the last key, then the cost is measured again for the new words.
    const queueSave = () => {
      window.clearTimeout(saveTimer);
      saveWaiting = true;
      saveTimer = window.setTimeout(() => { flushSave(); showState(); }, SAVE_DELAY);
      queueMeasure(cost);
    };
    showState();
    syncRestore();
    // Folded, the base criteria show their first line; Edit opens the whole text.
    const firstLine = h("p", { class: "org-base-first" });
    const syncFirst = () => { firstLine.textContent = base.split("\n").find(line => line.trim())?.trim() ?? ""; };
    syncFirst();
    const folded = collapse(firstLine);
    const editor = collapse(criteria, h("div", { class: "org-field-foot" }, h("p", { class: "setting-note" }, t("orgReorgBaseNote")), restore), asking.root);
    editor.root.id = "org-reorg-base-editor";
    const edit = actionButton({ icon: editing ? "check" : "pencil", label: t(editing ? "orgReorgEditDone" : "orgReorgEdit"), class: "org-edit" });
    edit.setAttribute("aria-controls", editor.root.id);
    edit.disabled = readOnly;
    const showEditing = (open: boolean, focus: boolean) => {
      editing = open;
      edit.setAttribute("aria-expanded", String(open));
      edit.firstElementChild?.replaceWith(icon(open ? "check" : "pencil"));
      fadeText(edit.querySelector<HTMLElement>("span") ?? edit, t(open ? "orgReorgEditDone" : "orgReorgEdit"));
      host.refreshIcons();
      folded.set(!open);
      editor.set(open);
      if (!open) { closeAsk(); flushSave(); }
      if (focus) (open ? criteria : edit).focus({ preventScroll: true });
    };
    edit.addEventListener("click", () => showEditing(!editing, true));
    folded.set(!editing);
    editor.set(editing);
    edit.setAttribute("aria-expanded", String(editing));
    // Both fields may stay as they are: the base criteria alone are enough for a proposal.
    const propose = actionButton({ icon: "sparkles", tone: "primary", label: t("orgReorgPropose") });
    propose.disabled = readOnly;
    propose.addEventListener("click", () => void proposeNow());
    const last = canUndo && !readOnly ? [h("div", { class: "org-last" }, icon("history"), h("span", {}, t("orgReorgLast")), (() => {
      const undo = actionButton({ icon: "undo-2", label: t("orgReorgUndo") });
      undo.addEventListener("click", () => void undoLast());
      return undo;
    })())] : [];
    return [
      ...(readOnly ? [notice({ icon: "info", text: t("meetingsOrganizationReadOnly") })] : []),
      h("p", { class: "setting-note org-intro" }, t("orgReorgIntro")),
      h("section", { class: "org-field" },
        h("label", { class: "org-label", for: "org-reorg-extra" }, t("orgReorgExtra")),
        extraField,
        h("p", { class: "setting-note" }, t("orgReorgExtraNote"))),
      h("section", { class: "org-field org-base" },
        h("div", { class: "org-field-head" }, h("label", { class: "org-label", for: "org-reorg-base" }, t("orgReorgBase")), h("span", { class: "org-base-tools" }, state, edit)),
        folded.root,
        editor.root),
      cost,
      h("div", { class: "org-footer" }, propose),
      ...last,
    ];
  }

  /** Measures the cost again for the words now in the fields, a moment after the last key. */
  function queueMeasure(cost: HTMLElement): void {
    window.clearTimeout(measureTimer);
    const mine = epoch;
    measureTimer = window.setTimeout(() => {
      void desktop.estimateReorganization(shownCriteria(), extra.trim()).then(next => {
        if (mine !== epoch || step !== "ask") return;
        estimate = next;
        fadeText(cost, costWords());
      }).catch(() => undefined);
    }, SAVE_DELAY);
  }

  function drawWorking(): HTMLElement[] {
    const bar = progressBar({ label: t("orgReorgWorking") });
    bar.set(null);
    return [h("div", { class: "org-working", role: "status" }, icon("sparkles"), h("span", {}, t("orgReorgWorking")), bar.root)];
  }

  /** What the proposal changes, as the app would apply it now: only the moves that differ, the merges and types not skipped. */
  function effective(): MeetingProposal {
    const current = new Map(host.library().meetings.map(item => [item.id, item.folder]));
    const offer = proposal!;
    return {
      folders: offer.folders,
      moves: Object.fromEntries(Object.entries(offer.moves).filter(([id, folder]) => (current.get(id) ?? null) !== folder)),
      merges: offer.merges.filter((_, at) => !skippedMerges.has(at)),
      classified: Object.fromEntries(Object.entries(offer.classified ?? {}).filter(([id]) => !skippedTypes.has(id))),
      base: offer.base,
      leftOut: offer.leftOut,
    };
  }

  function drawReview(): HTMLElement[] {
    const offer = proposal!;
    const { folders } = host.library();
    const plan = effective();
    const known = new Set(folders.map(folder => folder.id));
    const fresh = offer.folders.filter(folder => !known.has(folder.id)).length;
    const renamed = offer.folders.filter(folder => known.has(folder.id) && folders.find(other => other.id === folder.id)?.name !== folder.name).length;
    const gone = folders.filter(folder => !offer.folders.some(other => other.id === folder.id)).length;
    const typed = Object.keys(plan.classified).length;
    const changes = Object.keys(plan.moves).length + fresh + renamed + gone + plan.merges.length + typed;
    const current = tree(folders, item => item.folder, false);
    const proposed = tree(offer.folders, item => (item.id in offer.moves ? offer.moves[item.id] : item.folder), true);
    const skip = <T,>(key: T, skipped: Set<T>, mark: string): HTMLElement => {
      const off = skipped.has(key);
      const button = iconButton({ icon: off ? "rotate-ccw" : "x", label: t("orgReorgSkip"), class: "org-skip" });
      button.button.addEventListener("click", () => { if (off) skipped.delete(key); else skipped.add(key); draw(); });
      button.root.dataset.key = mark;
      return button.root;
    };
    const titles = new Map(host.library().meetings.map(item => [item.id, meetingTitle(item, t)]));
    const kindOf = (key: string): string => { const known = organization?.kinds.find(kind => kind.key === key); return known ? kindName(known, host.language()) : key; };
    const typeRows = Object.entries(offer.classified ?? {});
    const types = typeRows.length === 0 ? [] : [h("section", { class: "org-section" }, h("h3", { class: "org-head" }, icon("shapes"), t("orgReorgTypes")),
      ...typeRows.map(([id, given]) => h("div", { class: "org-change", ...(skippedTypes.has(id) ? { "data-skipped": "" } : {}) },
        h("span", { class: "org-change-text" }, h("span", { class: "org-change-title" }, titles.get(id) ?? id), ": ", [given.kind ? kindOf(given.kind) : "", ...given.tags.map(tag => `#${tag}`)].filter(Boolean).join(" · ")),
        skip(id, skippedTypes, `k${id}`))))];
    const merges = offer.merges.length === 0 ? [] : [h("section", { class: "org-section" }, h("h3", { class: "org-head" }, icon("git-merge"), t("orgReorgMerges")),
      ...offer.merges.map((merge, at) => h("div", { class: "org-change", ...(skippedMerges.has(at) ? { "data-skipped": "" } : {}) }, h("span", { class: "org-change-text" }, `#${merge.from} → #${merge.into}`), skip(at, skippedMerges, `m${at}`))))];
    const left = offer.leftOut > 0 ? [h("p", { class: "setting-note org-left" }, offer.leftOut === 1 ? t("orgReorgLeftOutOne") : fill(t("orgReorgLeftOut"), { n: offer.leftOut }))] : [];
    const apply = actionButton({ icon: "check", tone: "primary", label: t("orgReorgApply") });
    const back = actionButton({ icon: "arrow-left", label: t("orgReorgBack") });
    const ask = confirmInline({ question: t("orgReorgApplyAsk"), yes: t("orgReorgApply"), yesIcon: "check", tone: "primary", class: "org-ask", onYes: () => void applyIt(), onNo: () => { asking.set(false); setHidden(apply, false); apply.focus({ preventScroll: true }); } });
    const asking = collapse(ask.root);
    // An organized library: nothing to approve.
    apply.disabled = changes === 0;
    apply.addEventListener("click", () => {
      setHidden(apply, true);
      asking.set(true);
      ask.no.focus({ preventScroll: true });
    });
    back.addEventListener("click", () => go("ask"));
    const summary = changes === 0
      ? h("p", { class: "org-summary", role: "status", "data-unchanged": "" }, icon("circle-check"), h("span", {}, t("orgReorgNothing")))
      : h("p", { class: "org-summary" }, summaryOf(Object.keys(plan.moves).length, fresh, plan.merges.length, typed));
    return [
      summary,
      h("div", { class: "org-columns" },
        h("div", { class: "org-pane" }, h("h3", { class: "org-head" }, icon("history"), t("orgReorgCurrent")), current),
        h("div", { class: "org-pane" }, h("h3", { class: "org-head" }, icon("wand-sparkles"), t("orgReorgProposed")), proposed)),
      h("div", { class: "org-extras" }, ...types, ...merges, ...left),
      h("div", { class: "org-bar" }, h("div", { class: "org-footer" }, back, apply), asking.root),
    ];
  }

  function drawDone(): HTMLElement[] {
    const undo = actionButton({ icon: "undo-2", label: t("orgReorgUndo") });
    undo.addEventListener("click", () => void undoLast());
    const close = actionButton({ icon: "check", tone: "primary", label: t("orgReorgClose") });
    close.addEventListener("click", () => dialog.close());
    // What changed, then the tree as it is now, so the end of the flow shows its result instead of an empty window.
    const offer = proposal;
    const result = offer ? tree(offer.folders, item => (item.id in offer.moves ? offer.moves[item.id] : item.folder), false) : false;
    const nodes: HTMLElement[] = [h("p", { class: "org-done", role: "status" }, icon("circle-check"), h("span", {}, t("orgReorgDoneTitle"), doneSummary ? h("span", { class: "org-done-detail" }, doneSummary) : false))];
    if (result) nodes.push(h("div", { class: "org-pane org-result" }, h("h3", { class: "org-head" }, icon("folder-check"), t("orgReorgResult")), result));
    nodes.push(h("div", { class: "org-bar" }, h("div", { class: "org-footer" }, undo, close)));
    return nodes;
  }

  function draw(): void {
    const parts = step === "ask" ? drawAsk() : step === "working" ? drawWorking() : step === "review" ? drawReview() : drawDone();
    body.dataset.step = step;
    body.replaceChildren(...parts);
    host.refreshIcons();
  }

  // --- The calls ------------------------------------------------------------------------------------------------------

  async function proposeNow(): Promise<void> {
    flushSave();
    window.clearTimeout(measureTimer);
    const mine = ++epoch;
    go("working");
    try {
      const next = await desktop.proposeReorganization(shownCriteria(), extra.trim());
      if (mine !== epoch) return;
      proposal = next;
      skippedMerges.clear();
      skippedTypes.clear();
      go("review");
    } catch (error) {
      if (mine !== epoch) return;
      host.fail(error);
      go("ask");
    }
  }

  /** Reads the library again after a change that is already made: a failure is reported and changes nothing here. */
  async function refresh(): Promise<void> {
    try {
      await host.changed();
    } catch (error) {
      host.fail(error);
    }
  }

  /** One apply at a time: a second press of Yes, or Enter twice, sends nothing more. */
  let applying = false;

  async function applyIt(): Promise<void> {
    if (!proposal || applying) return;
    applying = true;
    const mine = epoch;
    const plan = effective();
    moved = Object.keys(plan.moves).length;
    {
      const known = new Set(host.library().folders.map(folder => folder.id));
      doneSummary = summaryOf(moved, plan.folders.filter(folder => !known.has(folder.id)).length, plan.merges.length, Object.keys(plan.classified).length);
    }
    try {
      await desktop.applyReorganization(plan);
    } catch (error) {
      host.fail(error);
      if (mine === epoch) go("review");
      applying = false;
      return;
    }
    // Applied: the view never goes back to a plan it could apply twice, even if the refresh below fails. A window
    // closed meanwhile has nothing to draw into.
    canUndo = true;
    if (mine === epoch) go("done");
    applying = false;
    await refresh();
  }

  /** One undo at a time: a second press while the first runs sends nothing more. */
  let undoing = false;

  async function undoLast(): Promise<void> {
    if (undoing) return;
    undoing = true;
    const mine = epoch;
    try {
      await desktop.undoReorganization();
    } catch (error) {
      host.fail(error);
      undoing = false;
      return;
    }
    canUndo = false;
    if (mine === epoch) go("ask");
    undoing = false;
    await refresh();
  }

  return {
    async open(from?: HTMLElement): Promise<void> {
      epoch += 1;
      step = "ask";
      proposal = undefined;
      editing = false;
      const saved = host.criteria.saved();
      try {
        [organization, estimate] = await Promise.all([desktop.getMeetingOrganization(), desktop.estimateReorganization(saved, extra.trim())]);
        canUndo = organization.canUndo;
      } catch (error) {
        host.fail(error);
        return;
      }
      base = saved ?? ours();
      draw();
      dialog.open(from);
    },
    retranslate(): void {
      if (!dialog.isOpen()) return;
      // Ours follows the language of the app; the person's own version stays as they wrote it.
      if (step === "ask" && host.criteria.saved() === null && !saveWaiting) base = ours();
      draw();
    },
  };
}
