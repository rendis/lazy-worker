import { fill, h, icon } from "../ui/dom";
import type { MeetingTask } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { mountPopover } from "../ui/menus";
import type { People } from "./speaker-chips";

/**
 * The tasks of a meeting (storytelling section 7): rows with an owner and a date, as structured data and not as rich text,
 * because the dashboard lists the open ones of every meeting and checks them from there. This module makes the rows and
 * keeps the data; the page puts each row in the card of its owner (`summary-page.ts`, `place`). Each row has the circle of
 * its sources. The text of a task came from a meeting or from the person, so it is only set as a field value.
 *
 * The button at the end of a row opens a list of who can do it: the people of the meeting first, then the people the person
 * knows (the voices they saved and the names already used as owners in other meetings), and a name can be typed; the task
 * can be removed there too. A task of a person of the meeting stores the name (`owner`), which the last stable release
 * shows, and the voice beside it (`ownerVoice`). A task without an owner shows a dashed Assign; an empty date shows only
 * when the pointer or the keyboard is on its row.
 */
export type TaskRow = { task: MeetingTask; element: HTMLElement };

type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  /** False in a window that reads the meeting of another device. */
  editable: boolean;
  /** Runs after each change, with the items that have text. The document saves them a moment later. */
  changed(tasks: MeetingTask[]): void;
  /** Puts the rows in their cards: after the items are set, one is added or removed, or one changes its owner (`moved`). */
  place(rows: readonly TaskRow[], moved?: TaskRow): void;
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
export const foldName = (name: string) => name.normalize("NFD").replace(/\p{M}/gu, "").trim().toLowerCase();

/**
 * A field that shows all of its text: it takes as many lines as the text needs, with no measure in code. The box holds a
 * hidden copy of the text, which gives the size, and the field lies over it. `after` follows the last word.
 */
function field(options: { class: string; value: string; max: number; label: string; placeholder: string; after?: HTMLElement }): { box: HTMLElement; input: HTMLTextAreaElement } {
  const input = h("textarea", { rows: "1", maxlength: String(options.max), placeholder: options.placeholder, "aria-label": options.label, spellcheck: "true" });
  input.value = options.value;
  const copy = h("span", { class: "doc-task-copy", "aria-hidden": "true" });
  const box = h("span", { class: `doc-task-field ${options.class}` }, input, h("span", { class: "doc-task-lines" }, copy, options.after));
  // The space keeps the last line when the text ends in one.
  const size = () => { copy.textContent = `${input.value || options.placeholder}\u200b`; };
  // One line of words: a pasted break is a space, and Enter leaves the field.
  input.addEventListener("input", () => {
    if (/[\r\n]/.test(input.value)) input.value = input.value.replace(/\s*[\r\n]+\s*/g, " ");
    size();
  });
  input.addEventListener("keydown", event => {
    if (event.key !== "Enter" || event.isComposing) return;
    event.preventDefault();
    input.blur();
  });
  size();
  return { box, input };
}

export function mountTasks(host: Host) {
  const t = host.translate;
  let tasks: MeetingTask[] = [];
  let directory: string[] | undefined;
  let rows: TaskRow[] = [];

  const publish = () => host.changed(tasks.filter(task => task.text.trim() !== "").map(task => ({ ...task, text: task.text.trim() })));

  /** The button of the owner: the card already says who, so it is three dots; without an owner it asks for one. */
  function ownerFace(task: MeetingTask): HTMLElement[] {
    if (task.ownerVoice || task.owner) return [icon("ellipsis")];
    return [icon("user-round-plus"), h("span", { class: "doc-task-owner-add" }, t("docOwnerAdd"))];
  }

  function ownerPicker(task: MeetingTask, set: (owner: { name: string | null; voice: string | null }) => void, remove: () => void) {
    const label = () => (task.owner || task.ownerVoice ? t("docTaskMore") : t("docTaskOwner"));
    const button = h("button", { type: "button", class: "doc-task-owner", "aria-label": label(), title: label(), "data-empty": task.owner || task.ownerVoice ? undefined : "" }, ...ownerFace(task));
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
      button.toggleAttribute("data-empty", !owner.name && !owner.voice);
      button.setAttribute("aria-label", label());
      button.title = label();
      host.refreshIcons();
      button.focus({ preventScroll: true });
    };

    function build(): void {
      const query = foldName(input.value);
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
      const people = here.filter(voice => !query || foldName(host.people.name(voice)).includes(query) || (voice === "you" && foldName(t("liveYou")).includes(query)));
      if (people.length > 0) {
        heading("docOwnerMeeting");
        for (const voice of people) {
          row(host.people.chip(voice, true), () => choose({ name: host.stored(voice), voice }), task.ownerVoice === voice);
        }
      }
      for (const voice of here) used.add(foldName(voice === "you" ? host.stored(voice) : host.people.name(voice)));
      const known = (directory ?? []).filter(name => !used.has(foldName(name)) && (!query || foldName(name).includes(query)));
      if (known.length > 0) {
        heading("docOwnerDirectory");
        for (const name of known) row(name, () => choose({ name, voice: null }), !task.ownerVoice && !!task.owner && foldName(task.owner) === foldName(name), "user-round");
      }
      const typed = input.value.trim();
      if (typed && ![...used, ...(directory ?? []).map(foldName)].includes(foldName(typed))) row(fill(t("docOwnerNew"), { name: typed }), () => choose({ name: typed, voice: null }), false, "plus");
      if (task.owner || task.ownerVoice) row(t("docOwnerNone"), () => choose({ name: null, voice: null }), false, "user-minus");
      if (!query) row(t("docTaskRemove"), () => {
        popover.close();
        remove();
      }, false, "x");
      results.replaceChildren(...rows);
      host.refreshIcons();
    }
    return { box, button };
  }

  function row(task: MeetingTask): HTMLElement {
    const check = h("input", { type: "checkbox", class: "doc-task-check", "aria-label": t("docTaskDone") });
    check.checked = task.done;
    const words = field({ class: "doc-task-text", value: task.text, max: 600, label: t("docTaskText"), placeholder: t("docTaskPlaceholder"), after: host.source?.(task.sources, task.unsourced) });
    const day = field({ class: "doc-task-due", value: task.due ?? "", max: 100, label: t("docTaskDue"), placeholder: t("docDueAdd") });
    const [text, due] = [words.input, day.input];
    day.box.toggleAttribute("data-empty", !task.due);
    const picker = ownerPicker(task, ({ name, voice }) => {
      task.owner = name;
      task.ownerVoice = voice;
      publish();
      host.place(rows, rows.find(one => one.task === task));
    }, () => remove());
    const item = h("li", { class: "doc-task", "data-done": String(task.done) },
      check, words.box, h("span", { class: "doc-task-end" }, day.box, picker.box));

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
      day.box.toggleAttribute("data-empty", !task.due && document.activeElement !== due);
      publish();
    });
    due.addEventListener("focus", () => day.box.removeAttribute("data-empty"));
    due.addEventListener("blur", () => day.box.toggleAttribute("data-empty", !due.value.trim()));
    // A row that stays empty goes when the person leaves it.
    item.addEventListener("focusout", event => {
      if (task.text.trim() === "" && due.value === "" && !item.contains(event.relatedTarget as Node | null)) drop();
    });
    /** Takes the row away, and answers the one that took its place. */
    function drop(): HTMLElement | null {
      const now = tasks.indexOf(task);
      if (now < 0) return null;
      const next = (item.nextElementSibling ?? item.previousElementSibling)?.querySelector<HTMLElement>("textarea") ?? null;
      tasks.splice(now, 1);
      rows = rows.filter(one => one.task !== task);
      item.remove();
      host.place(rows);
      return next;
    }
    function remove(): void {
      drop()?.focus({ preventScroll: true });
      publish();
    }
    for (const control of [check, picker.button]) control.disabled = !host.editable;
    for (const control of [text, due]) control.readOnly = !host.editable;
    return item;
  }

  function draw(): void {
    rows = tasks.map(task => ({ task, element: row(task) }));
    host.place(rows);
    host.refreshIcons();
  }

  /** One more task, in its card, ready to write. */
  function append(task: MeetingTask): HTMLElement {
    const next = { task, element: row(task) };
    tasks.push(task);
    rows = [...rows, next];
    host.place(rows, next);
    host.refreshIcons();
    return next.element;
  }

  return {
    /** The rows as they are now, for a page that arranges its cards again. */
    get rows(): readonly TaskRow[] {
      return rows;
    },
    /** A task of the person at the device, to write. */
    add(): void {
      append({ ...empty(), owner: host.stored("you"), ownerVoice: "you" }).querySelector<HTMLElement>(".doc-task-text textarea")?.focus();
    },
    /** Shows these items. The person's typing is not touched while they edit, because the document sets items only when it opens. */
    set(next: readonly MeetingTask[]): void {
      tasks = next.map(task => ({ ...task, sources: [...task.sources] }));
      directory = undefined;
      draw();
    },
    /** An agreement that nobody does yet becomes a task: it is added with its words and sources, and its owner opens to choose. */
    assign(text: string, sources: readonly number[]): void {
      const element = append({ ...empty(), text, sources: [...sources], unsourced: sources.length === 0 });
      publish();
      element.scrollIntoView({ block: "center", behavior: "smooth" });
      element.querySelector<HTMLButtonElement>(".doc-task-owner")?.click();
    },
    /** Whether there is something to show: a task, or a way to add one. */
    get count(): number {
      return tasks.length;
    },
    retranslate(): void {
      draw();
    },
  };
}
