import { h, icon, setAttribute, tipped } from "../ui/dom";
import { iconButton } from "../ui/ui";
import type { MeetingTask } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { setHidden } from "../ui/motion";

/**
 * The pending items of a meeting (storytelling section 7): a task list with an owner and a date, as structured data and not
 * as rich text, because the dashboard lists the open ones of every meeting and checks them from there. Each item has the
 * marker of its sources. The text of a task came from a meeting or from the person, so it is only set as a field value.
 */
type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  /** False in a window that reads the meeting of another device. */
  editable: boolean;
  /** Runs after each change, with the items that have text. The document saves them a moment later. */
  changed(tasks: MeetingTask[]): void;
  /** The thumbnails of the screens shared at the moments that an item cites, shown under it. */
  strip?(ids: number[]): HTMLElement | undefined;
};

const empty = (): MeetingTask => ({ text: "", owner: null, due: null, done: false, sources: [], unsourced: false });

export function mountTasks(host: Host) {
  const t = host.translate;
  let tasks: MeetingTask[] = [];
  const list = h("ul", { class: "doc-tasks" });
  const add = h("button", { type: "button", class: "doc-add-task" }, icon("plus"), h("span", { "data-text": "docAddTask" }, t("docAddTask")));
  add.addEventListener("click", () => {
    tasks.push(empty());
    draw(tasks.length - 1);
  });
  const root = h("div", { class: "doc-tasks-box" }, list, add);

  const publish = () => host.changed(tasks.filter(task => task.text.trim() !== "").map(task => ({ ...task, text: task.text.trim() })));

  function row(task: MeetingTask): HTMLElement {
    const check = h("button", { type: "button", class: "doc-check", role: "checkbox", "aria-checked": String(task.done), "aria-label": t("docTaskDone") }, icon(task.done ? "circle-check" : "circle"));
    const text = h("input", { class: "doc-task-text", type: "text", maxlength: "600", value: task.text, placeholder: t("docTaskPlaceholder"), "aria-label": t("docTaskText") });
    const owner = h("input", { class: "doc-task-by", type: "text", maxlength: "100", value: task.owner ?? "", placeholder: t("docTaskOwner"), "aria-label": t("docTaskOwner") });
    const due = h("input", { class: "doc-task-by doc-task-due", type: "text", maxlength: "100", value: task.due ?? "", placeholder: t("docTaskDue"), "aria-label": t("docTaskDue") });
    const removeControl = iconButton({ icon: "x", label: t("docTaskRemove"), class: "doc-task-remove" });
    const remove = removeControl.button;
    const marker = task.sources.length > 0 || task.unsourced
      ? h("sup", { class: "source-marker", "data-sources": task.sources.join(","), ...(task.sources.length === 0 ? { "data-unsourced": "" } : {}) }, task.sources.length > 0 ? String(task.sources.length) : "?")
      : false;
    const item = h("li", { class: "doc-task", "data-done": String(task.done) }, tipped(check, t("docTaskDone")), text, owner, due, marker || undefined, removeControl.root, (task.sources.length > 0 ? host.strip?.(task.sources) : undefined) ?? undefined);

    check.addEventListener("click", () => {
      task.done = !task.done;
      item.dataset.done = String(task.done);
      setAttribute(check, "aria-checked", String(task.done));
      check.replaceChildren(icon(task.done ? "circle-check" : "circle"));
      host.refreshIcons();
      publish();
    });
    text.addEventListener("input", () => {
      task.text = text.value;
      publish();
    });
    owner.addEventListener("input", () => {
      task.owner = owner.value.trim() || null;
      publish();
    });
    due.addEventListener("input", () => {
      task.due = due.value.trim() || null;
      publish();
    });
    // A row that stays empty goes when the person leaves it.
    text.addEventListener("blur", () => {
      if (task.text.trim() === "" && owner.value === "" && due.value === "") {
        const now = tasks.indexOf(task);
        if (now >= 0) {
          tasks.splice(now, 1);
          item.remove();
        }
      }
    });
    remove.addEventListener("click", () => {
      tasks.splice(tasks.indexOf(task), 1);
      item.remove();
      publish();
    });
    for (const control of [check, text, owner, due, remove]) control.disabled = !host.editable;
    return item;
  }

  function draw(focus = -1): void {
    list.replaceChildren(...tasks.map(row));
    list.parentElement?.toggleAttribute("data-empty", tasks.length === 0);
    setHidden(add, !host.editable);
    host.refreshIcons();
    if (focus >= 0) list.querySelectorAll<HTMLInputElement>(".doc-task-text")[focus]?.focus();
  }

  return {
    root,
    /** Shows these items. The person's typing is not touched while they edit, because the document sets items only when it opens. */
    set(next: readonly MeetingTask[]): void {
      tasks = next.map(task => ({ ...task, sources: [...task.sources] }));
      draw();
    },
    retranslate(): void {
      add.querySelector("span")!.textContent = t("docAddTask");
      draw();
    },
  };
}
