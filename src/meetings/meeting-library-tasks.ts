import type { MeetingItem, MeetingTask } from "../bridge/desktop";
import { saveMeetingTask } from "../bridge/meeting-task";
import { meetingTitle } from "../bridge/meeting-title";
import type { Language, Message } from "../i18n/messages";
import { collapse, h, icon, mountDisclosure, type labels } from "../ui/dom";
import { hideNow, setHidden } from "../ui/motion";
import { formatDay, formatRecent } from "../ui/time";
import { actionButton, emptyState, iconButton, searchField, segments, selectField, textField, tip } from "../ui/ui";
import { stored, store } from "./library-store";

const STORE = { person: "lazy-worker-meetings-task-person", group: "lazy-worker-meetings-task-group" };
/** A named person stays chosen while the app is open; web storage keeps only "me" or "all", never a name from a meeting. */
let chosenPerson: string | undefined;
function keepPerson(who: string): void {
  chosenPerson = who;
  store(STORE.person, who === "me" || who === "all" ? who : "me");
}
type Status = "open" | "done" | "all";
type Grouping = "meeting" | "person";
/** Who owns a task: the person at this device (`me`), a named person, or nobody. */
type Owner = { key: string; name: string; mine: boolean };

const fold = (value: string) => value.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
/** The first name, except a numbered voice label ("Persona 4") that only means something whole. */
const firstName = (name: string) => (/\s\d+$/.test(name.trim()) ? name.trim() : name.trim().split(/\s+/)[0] ?? name);
const SLOTS = 8;
/** A person keeps one color from their name, in every meeting. */
function ownerColor(owner: Owner): string {
  if (owner.mine) return "var(--speaker-you)";
  let hash = 0;
  for (const char of owner.key) hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  return `var(--speaker-${(hash % SLOTS) + 1})`;
}

export type LibraryTasksHost = {
  editable: boolean;
  content: HTMLElement;
  heading: HTMLElement;
  words: Pick<ReturnType<typeof labels>, "bind" | "track">;
  translate(key: Message): string;
  language(): Language;
  /** The name that the person gave in "Tu voz", when they gave one. */
  ownerName(): string | null;
  meetings(): MeetingItem[];
  vaultEpoch(): number;
  inTasksView(): boolean;
  reload(): Promise<void>;
  render(): void;
  /** The filters changed: the list fades and draws again. */
  refresh(): void;
  openMeeting(id: string): void;
  reportFailure(error: unknown): void;
};

/** Cross-meeting task list with inline editing, conflict checks, and search/status filters. */
export function mountLibraryTasks(host: LibraryTasksHost) {
  const t = host.translate;
  const taskDrafts = new Map<string, { edit: HTMLButtonElement; slot: HTMLElement; form: HTMLElement }>();
  let taskWrites = Promise.resolve();

  async function updateTask(
    item: MeetingItem, task: MeetingTask, index: number, patch: Partial<MeetingTask>, focus: "check" | "edit",
  ): Promise<void> {
    const epoch = host.vaultEpoch();
    const result = await saveMeetingTask(item.id, index, task, patch, () => epoch === host.vaultEpoch());
    if (epoch !== host.vaultEpoch()) return;
    if (result === "conflict") {
      await host.reload();
      throw "libTaskConflict";
    }
    const key = `${item.id}:${index}`;
    if (focus === "edit") taskDrafts.delete(key);
    await host.reload();
    if (epoch !== host.vaultEpoch() || !host.inTasksView()) return;
    (host.content.querySelector<HTMLElement>(`[data-task-${focus}="${CSS.escape(key)}"]`) ?? host.heading).focus({ preventScroll: true });
  }

  function editTask(item: MeetingItem, task: MeetingTask, index: number, key: string) {
    // The pencil has a column of its own, so it stands in one place on every row; it shows under the pointer or the focus.
    const pencil = iconButton({
      icon: "pencil", label: `${t("libTaskEdit")} \u00b7 ${task.text}`, class: "lib-task-edit", attributes: { "data-task-edit": key },
    });
    const edit = pencil.button;
    const slot = h("span", { class: "lib-task-edit-slot" }, pencil.root);
    const name = textField({ attributes: { type: "text", value: task.text, maxlength: "600", required: true } });
    const owner = textField({ attributes: { type: "text", value: task.owner ?? "", maxlength: "100" } });
    const due = textField({ attributes: { type: "text", value: task.due ?? "", maxlength: "100" } });
    const field = (label: Message, input: HTMLElement) => h("label", { class: "lib-task-field" }, t(label), input);
    const save = actionButton({ icon: "check", label: t("save"), tone: "primary" });
    save.type = "submit";
    const cancel = actionButton({ icon: "x", label: t("cancel") });
    const fields = h("div", { class: "lib-task-edit-fields" }, field("docTaskText", name), field("docTaskOwner", owner), field("docTaskDue", due));
    const form = h("form", { class: "lib-task-form" }, fields, h("div", { class: "lib-task-edit-actions" }, cancel, save));
    const box = collapse(form);
    box.root.classList.add("lib-task-edit-box");
    const disclosure = mountDisclosure(edit, box.root, open => {
      if (open) name.focus({ preventScroll: true });
    });
    const editor = { edit, slot, form: box.root };
    form.addEventListener("input", () => taskDrafts.set(key, editor));
    const close = () => {
      taskDrafts.delete(key);
      disclosure.set(false);
      if (!edit.isConnected) return;
      host.render();
      host.content.querySelector<HTMLElement>(`[data-task-edit="${CSS.escape(key)}"]`)?.focus({ preventScroll: true });
    };
    cancel.addEventListener("click", close);
    form.addEventListener("keydown", event => {
      if (event.key !== "Escape" || save.disabled) return;
      event.stopPropagation();
      close();
    });
    form.addEventListener("submit", event => {
      event.preventDefault();
      const value = name.value.trim();
      if (!value || save.disabled) return;
      fields.inert = true;
      save.disabled = true;
      cancel.disabled = true;
      const patch = { text: value, owner: owner.value.trim() || null, due: due.value.trim() || null };
      const epoch = host.vaultEpoch();
      taskWrites = taskWrites.then(async () => {
        if (epoch !== host.vaultEpoch()) return;
        try {
          await updateTask(item, task, index, patch, "edit");
          if (epoch === host.vaultEpoch() && edit.isConnected) close();
        } catch (error) {
          host.reportFailure(error);
        } finally {
          fields.inert = false;
          save.disabled = false;
          cancel.disabled = false;
        }
      });
    });
    return editor;
  }


  // --- The filters: search, person, status and grouping --------------------------------------------------------------

  const { bind, track } = host.words;
  const search = searchField({ placeholder: t("libTaskSearch"), clearLabel: t("libClearQuery"), class: "lib-task-search" });
  track(() => search.setWords(t("libTaskSearch"), t("libClearQuery")));
  const person = bind(selectField({}), "libFilterPerson", "aria-label");
  const personBox = h("span", { class: "group-by-control lib-task-person" }, icon("user-round"), person, icon("chevron-down"));
  const statusGroup = segments({
    name: "task-status", icons: true, fit: true, class: "lib-task-status",
    choices: [
      { value: "open", icon: "circle", label: bind(h("span"), "libToDo") },
      { value: "done", icon: "circle-check", label: bind(h("span"), "libTaskDone") },
      { value: "all", icon: "list", label: bind(h("span"), "libTaskAll") },
    ],
  });
  const groupGroup = segments({
    name: "task-group", icons: true, fit: true, class: "lib-task-grouping",
    choices: [
      { value: "meeting", icon: "audio-lines", label: bind(h("span"), "libTaskByMeeting") },
      { value: "person", icon: "user-round", label: bind(h("span"), "libTaskByPerson") },
    ],
  });
  track(() => {
    statusGroup.setAttribute("aria-label", t("libTaskStatus"));
    groupGroup.setAttribute("aria-label", t("libTaskGroupBy"));
  });
  const filters = collapse(h("div", { class: "lib-task-filters" },
    h("div", { class: "lib-task-line" }, search.root, personBox),
    h("div", { class: "lib-task-line" }, statusGroup, h("span", { class: "lib-task-spacer" }), groupGroup)));

  let status: Status = "open";
  let grouping: Grouping = stored<Grouping>(STORE.group, "meeting") === "person" ? "person" : "meeting";
  let who = chosenPerson ?? (stored<string>(STORE.person, "me") === "all" ? "all" : "me");

  const press = (group: HTMLElement, attribute: string, value: string) => {
    for (const button of group.querySelectorAll<HTMLButtonElement>(`[${attribute}]`)) {
      button.setAttribute("aria-pressed", String(button.getAttribute(attribute) === value));
    }
  };
  press(statusGroup, "data-task-status", status);
  press(groupGroup, "data-task-group", grouping);
  statusGroup.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLButtonElement>("[data-task-status]");
    if (!button || button.dataset.taskStatus === status) return;
    status = button.dataset.taskStatus as Status;
    press(statusGroup, "data-task-status", status);
    host.refresh();
  });
  groupGroup.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLButtonElement>("[data-task-group]");
    if (!button || button.dataset.taskGroup === grouping) return;
    grouping = button.dataset.taskGroup as Grouping;
    store(STORE.group, grouping);
    press(groupGroup, "data-task-group", grouping);
    host.refresh();
  });
  person.addEventListener("change", () => {
    if (!person.value) return;
    who = person.value;
    keepPerson(who);
    host.refresh();
  });
  search.input.addEventListener("input", () => {
    setHidden(search.clear, !search.input.value);
    host.refresh();
  });
  function clearSearch(): void {
    search.input.value = "";
    setHidden(search.clear, true);
    search.input.focus();
    host.refresh();
  }
  search.clearButton.addEventListener("click", clearSearch);
  search.input.addEventListener("keydown", event => {
    if (event.key === "Escape" && search.input.value) {
      event.stopPropagation();
      clearSearch();
    }
  });

  /** The search and the status start again each time the tasks open; the person and the grouping are remembered. */
  function resetTaskFilters(): void {
    search.input.value = "";
    hideNow(search.clear, true);
    status = "open";
    press(statusGroup, "data-task-status", status);
  }

  // --- The list ------------------------------------------------------------------------------------------------------

  function ownerOf(task: MeetingTask): Owner | null {
    const own = host.ownerName()?.trim();
    const name = task.owner?.trim();
    const mine = new Set([own, t("docOwnerSelf"), "Tú", "Yo", "You"].filter(Boolean).map(value => fold(value!)));
    if (task.ownerVoice === "you" || (name && mine.has(fold(name)))) return { key: "me", name: own || t("docOwnerSelf"), mine: true };
    return name ? { key: `p:${fold(name)}`, name, mine: false } : null;
  }

  function avatar(owner: Owner): HTMLElement {
    const mark = h("span", { class: "lib-avatar", "aria-hidden": "true" }, (owner.name.match(/[\p{L}\p{N}]/u)?.[0] ?? "?").toUpperCase());
    mark.style.setProperty("--speaker", ownerColor(owner));
    return mark;
  }

  /** The person as a chip: their avatar and first name, with the whole name as a tip. */
  function ownerChip(owner: Owner): HTMLElement {
    return tip({ text: owner.name, class: "lib-owner" }, avatar(owner), h("span", { class: "lib-owner-name" }, firstName(owner.name)));
  }

  /** The picker lists the person at this device first, then everyone who owns a task, then everyone. */
  function drawPeople(owners: Owner[]): void {
    const people = [...new Map(owners.filter(owner => !owner.mine).map(owner => [owner.key, owner])).values()]
      .sort((a, b) => a.name.localeCompare(b.name, host.language()));
    const options: [string, string][] = [
      ["me", host.ownerName()?.trim() || t("docOwnerSelf")], ...people.map(owner => [owner.key, owner.name] as [string, string]), ["all", t("libTaskAllPeople")],
    ];
    if (!options.some(([value]) => value === who)) who = "me";
    person.replaceChildren(...options.map(([value, name]) => h("option", { value }, name)));
    person.value = who;
  }

  function taskList(): HTMLElement[] {
    const term = fold(search.input.value.trim());
    const meetings = [...host.meetings()].sort((a, b) => b.startedAt - a.startedAt);
    drawPeople(meetings.flatMap(item => item.tasks.flatMap(task => ownerOf(task) ?? [])));
    const language = host.language();
    type Row = { item: MeetingItem; label: string; task: MeetingTask; index: number; owner: Owner | null };
    const rows: Row[] = meetings.flatMap(item => {
      const label = meetingTitle(item, t);
      const byMeeting = !term || fold(label).includes(term);
      return item.tasks.map((task, index) => ({ item, label, task, index, owner: ownerOf(task) })).filter(({ task, owner }) =>
        (status === "all" || task.done === (status === "done")) &&
        (who === "all" || owner?.key === who) &&
        (byMeeting || fold(task.text).includes(term) || fold(task.owner ?? "").includes(term)));
    });

    function line({ item, label, task, index, owner }: Row): HTMLElement {
      const key = `${item.id}:${index}`;
      const check = h("input", { type: "checkbox", "aria-label": task.text, "data-task-check": key });
      check.checked = task.done;
      check.disabled = !host.editable;
      check.addEventListener("change", () => {
        check.disabled = true;
        const done = check.checked;
        const epoch = host.vaultEpoch();
        taskWrites = taskWrites.then(async () => {
          if (epoch !== host.vaultEpoch()) return;
          try {
            await updateTask(item, task, index, { done }, "check");
          } catch (error) {
            check.checked = task.done;
            host.reportFailure(error);
          } finally {
            check.disabled = !host.editable;
          }
        });
      });
      const cleaned = task.due?.trim() ?? "";
      const due = /^\d{4}-\d{2}-\d{2}$/.test(cleaned) ? formatDay(cleaned, language) : cleaned;
      const editor = host.editable ? taskDrafts.get(key) ?? editTask(item, task, index, key) : undefined;
      // Grouped by person the owner heads the group, so this column names the meeting instead.
      const source = h("button", { type: "button", class: "lib-task-source", "data-meeting-row": item.id, title: label }, label);
      source.addEventListener("click", () => host.openMeeting(item.id));
      const cell = grouping === "person" ? source : owner ? ownerChip(owner) : h("span");
      return h("div", { class: "lib-task", "data-done": String(task.done) }, check,
        h("span", { class: "lib-task-title" }, task.text), h("span", { class: "lib-task-who" }, cell),
        due ? tip({ text: due, class: "lib-task-due-tip" }, h("span", { class: "lib-task-due" }, due)) : h("span"),
        editor?.slot ?? h("span"), editor?.form);
    }
    const open = (a: Row, b: Row) => Number(a.task.done) - Number(b.task.done);

    const groups: HTMLElement[] = [];
    if (grouping === "meeting") {
      for (const item of meetings) {
        const mine = rows.filter(row => row.item === item).sort(open);
        if (!mine.length) continue;
        const date = formatRecent(item.startedAt, language, { today: t("homeToday"), yesterday: t("homeYesterday") });
        const label = mine[0].label;
        const link = h("button", { type: "button", class: "lib-task-meeting", "data-meeting-row": item.id, title: label },
          h("span", { class: "lib-name" }, label), icon("arrow-up-right"));
        link.addEventListener("click", () => host.openMeeting(item.id));
        groups.push(h("section", { class: "lib-task-group" }, h("h3", {}, link, h("span", {}, date)), ...mine.map(line)));
      }
    } else {
      const people = new Map<string, { owner: Owner | null; rows: Row[] }>();
      for (const row of rows) {
        const key = row.owner?.key ?? "none";
        people.set(key, people.get(key) ?? { owner: row.owner, rows: [] });
        people.get(key)!.rows.push(row);
      }
      const rank = (entry: { owner: Owner | null }) => (entry.owner?.mine ? 0 : entry.owner ? 1 : 2);
      const sorted = [...people.values()].sort((a, b) => rank(a) - rank(b) || (a.owner?.name ?? "").localeCompare(b.owner?.name ?? "", language));
      for (const entry of sorted) {
        const heading = h("h3", {}, entry.owner ? avatar(entry.owner) : icon("circle-minus"),
          h("span", { class: "lib-name" }, entry.owner?.name ?? t("libTaskNoOwner")), h("span", {}, String(entry.rows.length)));
        groups.push(h("section", { class: "lib-task-group lib-task-by-person" }, heading, ...entry.rows.sort(open).map(line)));
      }
    }
    if (groups.length) return groups;
    const elsewhere = meetings.some(item => item.tasks.some(task => task.done === false));
    if (who === "me" && !term && status === "open" && elsewhere) {
      // Nothing is left for the person at this device: the way on is everyone's tasks.
      const everyone = actionButton({ icon: "users", label: t("libTaskShowAll") });
      everyone.addEventListener("click", () => {
        who = "all";
        keepPerson(who);
        host.refresh();
      });
      return [emptyState({ icon: "circle-check", title: t("libNoTasksMine"), action: everyone, class: "lib-task-empty" })];
    }
    const none = term || status === "done" || who !== "all" ? "libNoResults" : "libNoPending";
    return [h("p", { class: "lib-hint lib-table-empty", role: "status" }, t(none))];
  }

  return {
    filters,
    resetTaskFilters,
    taskList,
    flushWrites(): Promise<void> { return taskWrites; },
    clearDrafts(): void { taskDrafts.clear(); },
  };
}
