import { fill, h, icon } from "../ui/dom";
import { iconButton } from "../ui/ui";
import type { MeetingTask } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { mountPopover } from "../ui/menus";
import { setHidden } from "../ui/motion";
import type { People } from "./speaker-chips";

/**
 * The tasks of a meeting (storytelling section 7): a list with an owner and a date, as structured data and not as rich
 * text, because the dashboard lists the open ones of every meeting and checks them from there. Each item has the circle of
 * its sources. The text of a task came from a meeting or from the person, so it is only set as a field value.
 *
 * The owner is a person: a press on it opens a list of the people of the meeting first, then the people the person knows
 * (the voices they saved and the names already used as owners in other meetings), and a name can be typed. A person of the
 * meeting shows as a chip with the name that voice has now; a task stores that name too (`owner`), which the last stable
 * release shows, and the voice beside it (`ownerVoice`). A task without an owner shows a dashed Assign; an empty date shows
 * only when the pointer or the keyboard is on its row.
 */
type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  /** False in a window that reads the meeting of another device. */
  editable: boolean;
  /** Runs after each change, with the items that have text. The document saves them a moment later. */
  changed(tasks: MeetingTask[]): void;
  /** The evidence: the circle of the sources that the task cites. */
  source?(ids: number[], unsourced: boolean): HTMLElement | undefined;
  people: People;
  /** The voices of this meeting that can own a task, the person at the device first. */
  participants(): string[];
  /** The names that the person knows: saved voices, and owners of tasks in other meetings. */
  directory(): Promise<string[]>;
  /** What a task stores for the person at the device and for a voice: a name that the last stable release can show. */
  stored(voice: string): string;
};

const empty = (): MeetingTask => ({ text: "", owner: null, due: null, done: false, sources: [], unsourced: false });

/** A name as a key: the same person with another case or accent is the same name. */
const fold = (name: string) => name.normalize("NFD").replace(/\p{M}/gu, "").trim().toLowerCase();

export function mountTasks(host: Host) {
  const t = host.translate;
  let tasks: MeetingTask[] = [];
  let directory: string[] | undefined;
  const list = h("ul", { class: "doc-tasks" });
  const add = iconButton({ icon: "plus", label: t("docAddTask"), class: "doc-add-task" });
  add.button.addEventListener("click", () => {
    tasks.push(empty());
    draw(tasks.length - 1);
  });
  const root = h("div", { class: "doc-tasks-box" }, list);

  const publish = () => host.changed(tasks.filter(task => task.text.trim() !== "").map(task => ({ ...task, text: task.text.trim() })));

  /** The words of the owner button: the chip of a person of the meeting, the name that was typed, or the call to add one. */
  function ownerFace(task: MeetingTask): HTMLElement[] {
    if (task.ownerVoice) return [host.people.chip(task.ownerVoice, true, true)];
    if (task.owner) return [h("span", { class: "doc-task-owner-name", title: task.owner }, task.owner.trim().split(/\s+/)[0] ?? task.owner)];
    return [icon("user-round"), h("span", { class: "doc-task-owner-add" }, t("docOwnerAdd"))];
  }

  function ownerPicker(task: MeetingTask, set: (owner: { name: string | null; voice: string | null }) => void) {
    const button = h("button", { type: "button", class: "doc-task-owner", "aria-label": t("docTaskOwner"), "data-empty": task.owner || task.ownerVoice ? undefined : "" }, ...ownerFace(task));
    const panel = h("div", { class: "doc-owner-panel", role: "dialog", "aria-label": t("docTaskOwner") });
    const box = h("span", { class: "doc-task-owner-box" }, button, panel);
    const popover = mountPopover(button, panel, {
      onOpen: () => {
        // The panel opens on the side of the owner that has more room, and takes what it has.
        const rect = button.getBoundingClientRect();
        const below = window.innerHeight - rect.bottom - 12;
        const up = below < 300 && rect.top > below;
        box.toggleAttribute("data-up", up);
        panel.style.setProperty("--owner-room", `${Math.max(160, Math.min(320, Math.round(up ? rect.top - 12 : below)))}px`);
        build();
        void (directory ? Promise.resolve(directory) : host.directory().then(names => (directory = names))).then(() => { if (popover.isOpen()) build(); }).catch(() => {});
      },
    });
    const input = h("input", { class: "doc-owner-search", type: "text", maxlength: "100", placeholder: t("docOwnerSearch"), "aria-label": t("docOwnerSearch"), autocomplete: "off", spellcheck: "false" });
    const results = h("div", { class: "doc-owner-results" });
    panel.append(input, results);
    input.addEventListener("input", () => build());
    panel.addEventListener("keydown", event => {
      if (event.key === "Enter" && !event.isComposing && event.target === input) {
        event.preventDefault();
        const first = results.querySelector<HTMLElement>("button");
        first?.click();
      }
    });
    const choose = (owner: { name: string | null; voice: string | null }) => {
      popover.close();
      set(owner);
      button.replaceChildren(...ownerFace(task));
      if (owner.name || owner.voice) button.removeAttribute("data-empty");
      else button.setAttribute("data-empty", "");
      host.refreshIcons();
      button.focus({ preventScroll: true });
    };

    function build(): void {
      const query = fold(input.value);
      const rows: HTMLElement[] = [];
      const row = (face: HTMLElement | string, pick: () => void, current: boolean, glyph?: string) => {
        const element = h("button", { type: "button", class: "menu-item", role: "menuitemradio", "aria-checked": String(current) },
          glyph ? icon(glyph) : false, typeof face === "string" ? h("span", { class: "menu-name" }, face) : face, current ? icon("check") : false);
        element.addEventListener("click", pick);
        rows.push(element);
      };
      const heading = (key: Message) => rows.push(h("div", { class: "doc-owner-heading" }, t(key)));
      const here = host.participants();
      const used = new Set<string>();
      const people = here.filter(voice => !query || fold(host.people.name(voice)).includes(query) || (voice === "you" && fold(t("liveYou")).includes(query)));
      if (people.length > 0) {
        heading("docOwnerMeeting");
        for (const voice of people) {
          row(host.people.chip(voice, true), () => choose({ name: host.stored(voice), voice }), task.ownerVoice === voice);
        }
      }
      for (const voice of here) used.add(fold(voice === "you" ? host.stored(voice) : host.people.name(voice)));
      const known = (directory ?? []).filter(name => !used.has(fold(name)) && (!query || fold(name).includes(query)));
      if (known.length > 0) {
        heading("docOwnerDirectory");
        for (const name of known) row(name, () => choose({ name, voice: null }), !task.ownerVoice && !!task.owner && fold(task.owner) === fold(name), "user-round");
      }
      const typed = input.value.trim();
      if (typed && ![...used, ...(directory ?? []).map(fold)].includes(fold(typed))) row(fill(t("docOwnerNew"), { name: typed }), () => choose({ name: typed, voice: null }), false, "plus");
      if (task.owner || task.ownerVoice) row(t("docOwnerNone"), () => choose({ name: null, voice: null }), false, "user-minus");
      results.replaceChildren(...rows);
      host.refreshIcons();
    }
    return { box, button };
  }

  function row(task: MeetingTask): HTMLElement {
    const check = h("input", { type: "checkbox", class: "doc-task-check", "aria-label": t("docTaskDone") });
    check.checked = task.done;
    const text = h("input", { class: "doc-task-text", type: "text", maxlength: "600", value: task.text, placeholder: t("docTaskPlaceholder"), "aria-label": t("docTaskText") });
    const picker = ownerPicker(task, ({ name, voice }) => {
      task.owner = name;
      task.ownerVoice = voice;
      publish();
    });
    const due = h("input", { class: "doc-task-by doc-task-due", type: "text", maxlength: "100", value: task.due ?? "", placeholder: t("docDueAdd"), "aria-label": t("docTaskDue"), "data-empty": task.due ? undefined : "" });
    const removeControl = iconButton({ icon: "x", label: t("docTaskRemove"), class: "doc-task-remove" });
    const remove = removeControl.button;
    const source = host.source?.(task.sources, task.unsourced);
    const item = h("li", { class: "doc-task", "data-done": String(task.done) },
      check, text, h("span", { class: "doc-task-source" }, source), picker.box, due, removeControl.root);

    check.addEventListener("change", () => {
      task.done = check.checked;
      item.dataset.done = String(task.done);
      publish();
    });
    text.addEventListener("input", () => {
      task.text = text.value;
      publish();
    });
    due.addEventListener("input", () => {
      task.due = due.value.trim() || null;
      due.toggleAttribute("data-empty", !task.due && document.activeElement !== due);
      publish();
    });
    due.addEventListener("focus", () => due.removeAttribute("data-empty"));
    due.addEventListener("blur", () => due.toggleAttribute("data-empty", !due.value.trim()));
    // A row that stays empty goes when the person leaves it.
    item.addEventListener("focusout", event => {
      if (task.text.trim() === "" && !task.owner && due.value === "" && !item.contains(event.relatedTarget as Node | null)) {
        const now = tasks.indexOf(task);
        if (now >= 0) {
          tasks.splice(now, 1);
          item.remove();
        }
      }
    });
    remove.addEventListener("click", () => {
      const next = item.nextElementSibling?.querySelector<HTMLInputElement>(".doc-task-text")
        ?? item.previousElementSibling?.querySelector<HTMLInputElement>(".doc-task-text");
      tasks.splice(tasks.indexOf(task), 1);
      item.remove();
      (next ?? add.button).focus({ preventScroll: true });
      publish();
    });
    for (const control of [check, text, picker.button, due, remove]) control.disabled = !host.editable;
    return item;
  }

  function draw(focus = -1): void {
    list.replaceChildren(...tasks.map(row));
    list.parentElement?.toggleAttribute("data-empty", tasks.length === 0);
    setHidden(add.root, !host.editable);
    host.refreshIcons();
    if (focus >= 0) list.querySelectorAll<HTMLInputElement>(".doc-task-text")[focus]?.focus();
  }

  return {
    root, add: add.root,
    /** Shows these items. The person's typing is not touched while they edit, because the document sets items only when it opens. */
    set(next: readonly MeetingTask[]): void {
      tasks = next.map(task => ({ ...task, sources: [...task.sources] }));
      directory = undefined;
      draw();
    },
    /** An agreement that nobody does yet becomes a task: it is added with its words and sources, and its owner opens to choose. */
    assign(text: string, sources: readonly number[]): void {
      tasks.push({ ...empty(), text, sources: [...sources], unsourced: sources.length === 0 });
      publish();
      draw();
      const row = list.lastElementChild;
      row?.scrollIntoView({ block: "center", behavior: "smooth" });
      row?.querySelector<HTMLButtonElement>(".doc-task-owner")?.click();
    },
    /** Whether there is something to show: a task, or a way to add one. */
    get count(): number {
      return tasks.length;
    },
    retranslate(): void {
      add.setLabel(t("docAddTask"));
      draw();
    },
  };
}
