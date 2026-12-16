import type { MeetingItem, MeetingTask } from "../bridge/desktop";
import { saveMeetingTask } from "../bridge/meeting-task";
import { meetingTitle } from "../bridge/meeting-title";
import type { Language, Message } from "../i18n/messages";
import { collapse, h, icon, mountDisclosure } from "../ui/dom";
import { hideNow } from "../ui/motion";
import { formatDay, formatRecent } from "../ui/time";
import { actionButton, textField } from "../ui/ui";

export type LibraryTasksHost = {
  editable: boolean;
  content: HTMLElement;
  heading: HTMLElement;
  taskSearch: { input: HTMLInputElement; clear: HTMLElement };
  taskStatus: HTMLSelectElement;
  translate(key: Message): string;
  language(): Language;
  meetings(): MeetingItem[];
  vaultEpoch(): number;
  inTasksView(): boolean;
  reload(): Promise<void>;
  render(): void;
  openMeeting(id: string): void;
  reportFailure(error: unknown): void;
};

/** Cross-meeting task list with inline editing, conflict checks, and search/status filters. */
export function mountLibraryTasks(host: LibraryTasksHost) {
  const t = host.translate;
  const taskDrafts = new Map<string, { edit: HTMLButtonElement; form: HTMLElement }>();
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
    const edit = h("button", {
      type: "button", class: "lib-task-title lib-task-edit", "data-task-edit": key,
      "aria-label": `${t("libTaskEdit")} · ${task.text}`,
    }, h("span", {}, task.text), icon("pencil"));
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
    const editor = { edit, form: box.root };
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

  function resetTaskFilters(): void {
    host.taskSearch.input.value = "";
    hideNow(host.taskSearch.clear, true);
    host.taskStatus.value = "open";
  }

  function taskList(): HTMLElement[] {
    const fold = (value: string) => value.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
    const term = fold(host.taskSearch.input.value.trim());
    const status = host.taskStatus.value;
    const groups = [...host.meetings()].sort((a, b) => b.startedAt - a.startedAt).flatMap(item => {
      const label = meetingTitle(item, t);
      const byMeeting = !term || fold(label).includes(term);
      const rows = item.tasks.map((task, index) => ({ task, index })).filter(({ task }) =>
        (status === "all" || task.done === (status === "done")) &&
        (byMeeting || fold(task.text).includes(term) || fold(task.owner ?? "").includes(term))
      ).sort((a, b) => Number(a.task.done) - Number(b.task.done)).map(({ task, index }) => {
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
        const due = /^\d{4}-\d{2}-\d{2}$/.test(cleaned) ? formatDay(cleaned, host.language()) : cleaned;
        const editor = host.editable ? taskDrafts.get(key) ?? editTask(item, task, index, key) : undefined;
        return h("div", { class: "lib-task", "data-done": String(task.done) }, check,
          editor?.edit ?? h("span", { class: "lib-task-title" }, task.text),
          h("span", { class: "lib-task-owner", title: task.owner ?? "" }, task.owner ?? ""),
          h("span", { class: "lib-task-due", title: due }, due), editor?.form);
      });
      if (!rows.length) return [];
      const date = formatRecent(item.startedAt, host.language(), { today: t("homeToday"), yesterday: t("homeYesterday") });
      const link = h("button", { type: "button", class: "lib-task-meeting", "data-meeting-row": item.id, title: label },
        h("span", { class: "lib-name" }, label), icon("arrow-up-right"));
      link.addEventListener("click", () => host.openMeeting(item.id));
      return [h("section", { class: "lib-task-group" }, h("h3", {}, link, h("span", {}, date)), ...rows)];
    });
    const empty = term || status === "done" ? "libNoResults" : "libNoPending";
    return groups.length ? groups : [h("p", { class: "lib-hint lib-table-empty", role: "status" }, t(empty))];
  }

  return {
    resetTaskFilters,
    taskList,
    flushWrites(): Promise<void> { return taskWrites; },
    clearDrafts(): void { taskDrafts.clear(); },
  };
}
