import type { TimeRange } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { collapse, drawIcons, h, setDisabled, setText } from "../ui/dom";
import { enterNode } from "../ui/motion";
import { actionButton, iconButton, settingRow, textField } from "../ui/ui";

/** How many ranges a day holds, as the device accepts them (`Schedule::MAX_RANGES`). */
const MAX_RANGES = 6;
const DAY = 24 * 60;
/** A shorter free part of the day, in minutes, takes no new range. */
const SMALLEST_ROOM = 30;

const minutes = (time: string): number => {
  const [hours, rest] = time.split(":").map(Number);
  return hours * 60 + rest;
};
const clock = (total: number): string => {
  const at = ((total % DAY) + DAY) % DAY;
  return `${String(Math.floor(at / 60)).padStart(2, "0")}:${String(at % 60).padStart(2, "0")}`;
};

const inOrder = (ranges: readonly TimeRange[]): TimeRange[] =>
  ranges.map(({ start, end }) => ({ start, end })).sort((a, b) => a.start.localeCompare(b.start));

/**
 * The range that Add offers, or nothing when the day is full. It goes between the last range and the first one of the
 * next day: an hour after the last, which leaves a break, and as long as it, up to four hours. A small room shrinks both.
 */
function nextRange(ranges: readonly TimeRange[]): TimeRange | undefined {
  if (ranges.length >= MAX_RANGES || ranges.some(range => !range.start || !range.end || range.start === range.end)) return undefined;
  const ordered = inOrder(ranges);
  const last = ordered[ordered.length - 1];
  const length = (minutes(last.end) - minutes(last.start) + DAY) % DAY;
  const room = minutes(ordered[0].start) + DAY - (minutes(last.start) + length);
  if (room < SMALLEST_ROOM) return undefined;
  const pause = Math.min(60, Math.floor(room / 3));
  const start = minutes(last.end) + pause;
  return { start: clock(start), end: clock(start + Math.min(length, 240, room - 2 * pause)) };
}

type Row = {
  root: HTMLElement;
  start: HTMLInputElement;
  end: HTMLInputElement;
  remove: ReturnType<typeof iconButton>;
  /** The rest between this range and the next one. */
  pause: ReturnType<typeof collapse>;
  pauseTimes: HTMLElement;
};

/**
 * The times of the day when Appear active runs: one row for each range, the breaks between them, and a button for one
 * more. `onChange` follows every edit of the person; `read` may then hold an empty or an equal pair of times.
 */
export function mountScheduleRanges({ host, translate, onChange }: {
  host: HTMLElement;
  translate(key: Message): string;
  onChange: () => void;
}) {
  let rows: Row[] = [];
  let disabled = false;
  const list = h("div");
  const add = actionButton({
    icon: "plus", tone: "secondary", label: h("span", { "data-text": "scheduleRangeAdd" }), attributes: { id: "schedule-range-add" }, onClick: addRange,
  });
  host.append(list, h("div", { class: "schedule-range-add" }, add));

  const read = (): TimeRange[] => rows.map(row => ({ start: row.start.value, end: row.end.value }));

  /** A time as the fields beside it write it, which follow the device and not the language of the app. */
  function spoken(time: string): string {
    return new Date(2000, 0, 1, 0, minutes(time)).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

  function build(range: TimeRange): Row {
    const time = (value: string, label: Message) => {
      const input = textField({ attributes: { type: "time", value, required: true, "data-label": label, "aria-label": translate(label) } }) as HTMLInputElement;
      input.addEventListener("change", edited);
      return input;
    };
    const start = time(range.start, "start");
    const end = time(range.end, "end");
    const remove = iconButton({ icon: "x", label: translate("scheduleRangeRemove"), onClick: () => removeRange(row) });
    const pauseTimes = h("span", { class: "setting-note" });
    const pause = collapse(settingRow({ icon: "coffee", label: h("span", { "data-text": "scheduleRangeBreak" }), control: pauseTimes, class: "schedule-break" }));
    const root = h("div", { class: "schedule-range" },
      settingRow({
        icon: "clock", label: h("span", { "data-text": "scheduleRangeActive" }),
        control: h("div", { class: "schedule-range-times" }, start, h("span", { "aria-hidden": "true" }, "–"), end, remove.root),
      }), pause.root);
    const row: Row = { root, start, end, remove, pause, pauseTimes };
    return row;
  }

  function render(): void {
    rows.forEach((row, index) => {
      const next = rows[index + 1]?.start.value;
      const [start, end] = [row.start.value, row.end.value];
      // A range past midnight, or two that touch or overlap, leave no break to show.
      const rests = Boolean(start && end && next) && start < end && end < next;
      if (rests) setText(row.pauseTimes, `${spoken(end)} – ${spoken(next)}`);
      row.pause.set(rests);
      for (const field of [row.start, row.end]) setDisabled(field, disabled);
      setDisabled(row.remove.button, disabled || rows.length === 1);
    });
    setDisabled(add, disabled || !nextRange(read()));
  }

  function edited(): void {
    render();
    onChange();
  }

  function draw(ranges: readonly TimeRange[]): void {
    rows = inOrder(ranges).map(build);
    list.replaceChildren(...rows.map(row => row.root));
    drawIcons();
    render();
  }

  function addRange(): void {
    const range = nextRange(read());
    if (!range) return;
    draw([...read(), range]);
    const row = rows.find(({ start }) => start.value === range.start)!;
    enterNode(row.root);
    edited();
    row.start.focus();
  }

  function removeRange(row: Row): void {
    if (rows.length === 1) return;
    const index = rows.indexOf(row);
    rows = rows.filter(other => other !== row);
    row.root.remove();
    edited();
    rows[Math.min(index, rows.length - 1)].start.focus();
  }

  return {
    read,
    /** Shows the saved ranges in the order of the day, unless the person is editing a time. */
    show(ranges: readonly TimeRange[]): void {
      if (document.activeElement instanceof HTMLInputElement && list.contains(document.activeElement)) return;
      if (JSON.stringify(inOrder(ranges)) !== JSON.stringify(read())) draw(ranges);
    },
    setDisabled(value: boolean): void {
      if (disabled === value) return;
      disabled = value;
      render();
    },
    /** Sets the words that a row keeps outside the page's `data-text` keys. */
    retranslate(): void {
      for (const row of rows) row.remove.setLabel(translate("scheduleRangeRemove"));
      render();
    },
  };
}
