import { desktop, type MeetingEstimate, type MeetingFolder, type MeetingItem, type MeetingKind, type MeetingOrganization, type MeetingProposal } from "../bridge/desktop";
import type { Language, Message } from "../i18n/messages";
import { collapse, fill, h, icon } from "../ui/dom";
import { moreMenu } from "../ui/menus";
import { fadeThrough, setHidden } from "../ui/motion";
import { actionButton, confirmInline, iconButton, notice, progressBar, textField } from "../ui/ui";
import { modelName } from "../ui/model-picker";
import { mountWindow } from "../ui/windows";
import { meetingTitle } from "./meeting-live";
import { kindName } from "./meeting-organize";

/**
 * "Reorganizar": the person writes how they want their meetings organized, sees what it would cost, and the engine proposes a
 * tree of folders beside the current one. The person can rename folders and move meetings in the proposal, skip a tag merge
 * or a type, and applies it as one step, which Undo takes back whole. It never changes a title. Titles, folders and tags here
 * came from meetings and from the person: they are shown as text only.
 */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  library(): { meetings: MeetingItem[]; folders: MeetingFolder[] };
  /** The library changed: it reads its lists again. */
  changed(): Promise<void> | void;
};

type Step = "ask" | "working" | "review" | "done";

export function mountReorganize(host: Host) {
  const t = host.translate;
  const shell = document.getElementById("meetings-reorganize-window")!;
  const body = document.getElementById("meetings-reorganize-body")!;
  let step: Step = "ask";
  let criteria = "";
  let estimate: MeetingEstimate | undefined;
  let proposal: MeetingProposal | undefined;
  let organization: MeetingOrganization | undefined;
  let moved = 0;
  let canUndo = false;
  let epoch = 0;
  const skippedMerges = new Set<number>();
  const skippedKinds = new Set<string>();
  const dialog = mountWindow(shell, document.getElementById("meetings-reorganize-close") ?? undefined, { onClose: () => { epoch += 1; body.replaceChildren(); } });

  const kindOf = (key: string): string => {
    const known: MeetingKind | undefined = organization?.kinds.find(kind => kind.key === key) ?? proposal?.newKinds.find(kind => kind.key === key);
    return known ? kindName(known, host.language()) : key;
  };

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
  const summaryOf = (moved: number, folders: number, merges: number): string => [count(moved, "orgReorgMovedOne", "orgReorgMoved"), count(folders, "orgReorgFoldersOne", "orgReorgFolders"), count(merges, "orgReorgMergesOne", "orgReorgMerges2")].filter(Boolean).join(" · ");

  const costWords = (): string => {
    if (!estimate) return "";
    const { quote } = estimate;
    const plan = quote.engine === "copilot" ? t("meetingsEngineCopilot").split(" · ")[0] : quote.engine === "chatgpt" ? t("meetingsEngineChatgpt").split(" · ")[0] : quote.engine;
    const engine = quote.engine === "local" ? t("meetingsEngineLocal") : quote.model ? `${plan} · ${modelName(quote.model)}` : plan;
    const tokens = (quote.input + quote.output).toLocaleString(host.language());
    return quote.credits === null ? fill(t("orgReorgCost"), { tokens, engine }) : fill(t("orgReorgCostCredits"), { tokens, engine, credits: quote.credits.toLocaleString(host.language(), { maximumFractionDigits: 2 }) });
  };

  function drawAsk(): HTMLElement[] {
    const input = textField({ rows: 4, class: "org-criteria", attributes: { maxlength: "2000", "aria-label": t("orgReorgCriteria"), placeholder: t("orgReorgPlaceholder") } }) as HTMLTextAreaElement;
    input.value = criteria;
    // A newer release wrote the registry: nothing here could be kept, so nothing is offered (and no paid proposal is made).
    const readOnly = !!organization?.readOnly;
    input.disabled = readOnly;
    const propose = actionButton({ icon: "sparkles", tone: "primary", label: t("orgReorgPropose") });
    const cost = h("p", { class: "setting-note org-cost" }, costWords());
    const left = estimate && estimate.leftOut > 0 ? [h("p", { class: "setting-note org-left" }, (estimate.leftOut === 1 ? t("orgReorgLeftOutOne") : fill(t("orgReorgLeftOut"), { n: estimate.leftOut })))] : [];
    input.addEventListener("input", () => { criteria = input.value; propose.disabled = readOnly || !criteria.trim(); });
    propose.disabled = readOnly || !criteria.trim();
    propose.addEventListener("click", () => void proposeNow());
    const last = canUndo && !readOnly ? [h("div", { class: "org-last" }, icon("history"), h("span", {}, t("orgReorgLast")), (() => {
      const undo = actionButton({ icon: "undo-2", label: t("orgReorgUndo") });
      undo.addEventListener("click", () => void undoLast());
      return undo;
    })())] : [];
    return [...(readOnly ? [notice({ icon: "info", text: t("meetingsOrganizationReadOnly") })] : []), h("p", { class: "setting-note org-intro" }, t("orgReorgIntro")), h("label", { class: "org-label" }, t("orgReorgCriteria")), input, cost, ...left, h("div", { class: "org-footer" }, propose), ...last];
  }

  function drawWorking(): HTMLElement[] {
    const bar = progressBar({ label: t("orgReorgWorking") });
    bar.set(null);
    return [h("div", { class: "org-working", role: "status" }, icon("sparkles"), h("span", {}, t("orgReorgWorking")), bar.root)];
  }

  /** What the proposal changes, as the app would apply it now: only the moves that differ, the merges and types not skipped. */
  function effective(): MeetingProposal {
    const current = new Map(host.library().meetings.map(item => [item.id, item.folder]));
    const base = proposal!;
    return {
      folders: base.folders,
      moves: Object.fromEntries(Object.entries(base.moves).filter(([id, folder]) => (current.get(id) ?? null) !== folder)),
      merges: base.merges.filter((_, at) => !skippedMerges.has(at)),
      kinds: Object.fromEntries(Object.entries(base.kinds).filter(([id]) => !skippedKinds.has(id))),
      newKinds: base.newKinds.filter(kind => Object.entries(base.kinds).some(([id, key]) => key === kind.key && !skippedKinds.has(id))),
      base: base.base,
    };
  }

  function drawReview(): HTMLElement[] {
    const base = proposal!;
    const { meetings, folders } = host.library();
    const plan = effective();
    const known = new Set(folders.map(folder => folder.id));
    const fresh = base.folders.filter(folder => !known.has(folder.id)).length;
    const changes = Object.keys(plan.moves).length + fresh + plan.merges.length + Object.keys(plan.kinds).length + base.folders.filter(folder => known.has(folder.id) && folders.find(other => other.id === folder.id)?.name !== folder.name).length + folders.filter(folder => !base.folders.some(other => other.id === folder.id)).length;
    const titles = new Map(meetings.map(item => [item.id, meetingTitle(item, t)]));
    const current = tree(folders, item => item.folder, false);
    const proposed = tree(base.folders, item => (item.id in base.moves ? base.moves[item.id] : item.folder), true);
    const skip = (key: string, set: Set<string> | Set<number>, id: string | number): HTMLElement => {
      const off = (set as Set<string | number>).has(id);
      const button = iconButton({ icon: off ? "rotate-ccw" : "x", label: t("orgReorgSkip"), class: "org-skip" });
      button.button.addEventListener("click", () => { if (off) (set as Set<string | number>).delete(id); else (set as Set<string | number>).add(id); draw(); });
      button.root.dataset.key = key;
      return button.root;
    };
    const merges = base.merges.length === 0 ? [] : [h("section", { class: "org-section" }, h("h3", { class: "org-head" }, icon("git-merge"), t("orgReorgMerges")),
      ...base.merges.map((merge, at) => h("div", { class: "org-change", ...(skippedMerges.has(at) ? { "data-skipped": "" } : {}) }, h("span", { class: "org-change-text" }, `#${merge.from} → #${merge.into}`), skip(`m${at}`, skippedMerges, at))))];
    const kindRows = Object.entries(base.kinds);
    const kinds = kindRows.length === 0 ? [] : [h("section", { class: "org-section" }, h("h3", { class: "org-head" }, icon("shapes"), t("orgReorgKinds")),
      ...kindRows.map(([id, key]) => h("div", { class: "org-change", ...(skippedKinds.has(id) ? { "data-skipped": "" } : {}) },
        h("span", { class: "org-change-text" }, `${titles.get(id) ?? id}: ${kindOf(key)}${base.newKinds.some(kind => kind.key === key) ? ` (${t("orgReorgNewKind")})` : ""}`), skip(`k${id}`, skippedKinds, id))))];
    const apply = actionButton({ icon: "check", tone: "primary", label: t("orgReorgApply") });
    const back = actionButton({ icon: "arrow-left", label: t("orgReorgBack") });
    const ask = confirmInline({ question: t("orgReorgApplyAsk"), yes: t("orgReorgApply"), yesIcon: "check", tone: "primary", class: "org-ask", onYes: () => void applyIt(), onNo: () => { asking.set(false); setHidden(apply, false); apply.focus({ preventScroll: true }); } });
    const asking = collapse(ask.root);
    apply.disabled = changes === 0;
    apply.addEventListener("click", () => {
      setHidden(apply, true);
      asking.set(true);
      ask.no.focus({ preventScroll: true });
    });
    back.addEventListener("click", () => go("ask"));
    return [
      h("p", { class: "org-summary" }, changes === 0 ? t("orgReorgNothing") : summaryOf(Object.keys(plan.moves).length, fresh, plan.merges.length)),
      h("div", { class: "org-columns" },
        h("div", { class: "org-pane" }, h("h3", { class: "org-head" }, icon("history"), t("orgReorgCurrent")), current),
        h("div", { class: "org-pane" }, h("h3", { class: "org-head" }, icon("wand-sparkles"), t("orgReorgProposed")), proposed)),
      h("div", { class: "org-extras" }, ...merges, ...kinds),
      h("div", { class: "org-bar" }, h("div", { class: "org-footer" }, back, apply), asking.root),
    ];
  }

  function drawDone(): HTMLElement[] {
    const undo = actionButton({ icon: "undo-2", label: t("orgReorgUndo") });
    undo.addEventListener("click", () => void undoLast());
    return [h("p", { class: "org-done", role: "status" }, icon("circle-check"), (moved === 1 ? t("orgReorgDoneOne") : fill(t("orgReorgDone"), { moved }))), h("div", { class: "org-footer" }, undo)];
  }

  function draw(): void {
    const parts = step === "ask" ? drawAsk() : step === "working" ? drawWorking() : step === "review" ? drawReview() : drawDone();
    body.dataset.step = step;
    body.replaceChildren(...parts);
    host.refreshIcons();
  }

  // --- The calls ------------------------------------------------------------------------------------------------------

  async function proposeNow(): Promise<void> {
    const mine = ++epoch;
    go("working");
    try {
      const next = await desktop.proposeReorganization(criteria.trim());
      if (mine !== epoch) return;
      proposal = next;
      skippedMerges.clear();
      skippedKinds.clear();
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
      try {
        [organization, estimate] = await Promise.all([desktop.getMeetingOrganization(), desktop.estimateReorganization(criteria.trim())]);
        canUndo = organization.canUndo;
      } catch (error) {
        host.fail(error);
        return;
      }
      draw();
      dialog.open(from);
    },
    retranslate(): void {
      if (dialog.isOpen()) draw();
    },
  };
}
