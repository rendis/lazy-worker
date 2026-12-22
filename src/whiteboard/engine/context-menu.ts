/**
 * Contextual right-click menu action planning and localized rendering.
 */
import { groupCommand } from "./selection";
import type { Message } from "../../i18n/messages";
import { fill } from "../../ui/fill";
import { tr } from "../words";
import type { BoardObject, InkObject } from "./types";

export function objectTitle(type: BoardObject["type"]): string {
  const titles: Record<BoardObject["type"], Message> = {
    pen: "wbToolPen",
    pencil: "wbToolPencil",
    highlight: "wbToolHighlighter",
    tape: "wbToolTape",
    shape: "wbShape",
    arrow: "wbToolArrow",
    text: "wbToolText",
    note: "wbToolNote",
    image: "wbImage",
    emoji: "wbEmoji",
  };
  return tr(titles[type]);
}

const editable = new Set<BoardObject["type"]>(["shape", "text", "note"]);

export function hasHandwritingInk(items: BoardObject[]): items is InkObject[] {
  return items.length > 0 && items.every(o => (o.type === "pen" || o.type === "pencil") && o.points.length > 0 && !o.locked);
}

export function contextActions(items: BoardObject[], handwritingAvailable = false): string[][] {
  if (!items.length) return [["paste"]];
  const single = items.length === 1 ? items[0] : null;
  const locked = items.some(o => o.locked);
  if (locked) return [["lock"], ["copy", "duplicate", "paste"], ["capture", "create"]];

  const primary: string[] = [];
  if (handwritingAvailable && hasHandwritingInk(items)) primary.push("transcribe");
  if (single && editable.has(single.type)) primary.push("label");
  if (single?.type === "tape") primary.push("reveal");
  const styled = items.some(o => o.type !== "image" && o.type !== "emoji");
  if (styled) primary.push("style");
  const grouping = groupCommand(items);
  if (grouping) primary.push(grouping);
  primary.push("position");
  if (
    single &&
    (single.type === "pen" ||
      single.type === "pencil" ||
      single.type === "note" ||
      (single.type === "shape" && Boolean(single.rawPoints?.length)))
  ) {
    primary.push("convert");
  }

  const clipboard = ["cut", "copy", "duplicate", "paste"];
  if (styled) clipboard.push("apply");
  return [primary, clipboard, ["front", "backward", "back", "lock"], ["capture", "create"], ["delete"]];
}

function navigate(event: KeyboardEvent): void {
  const container = event.currentTarget as HTMLElement;
  const buttons = [...container.querySelectorAll<HTMLButtonElement>("button:enabled")];
  const index = buttons.indexOf(event.target as HTMLButtonElement);
  const last = buttons.length - 1;
  const next: Record<string, number> = {
    ArrowDown: index === last ? 0 : index + 1,
    ArrowUp: index <= 0 ? last : index - 1,
    Home: 0,
    End: last,
  };
  if (!(event.key in next)) return;
  event.preventDefault();
  event.stopPropagation();
  buttons[next[event.key]]?.focus();
}

export function renderContextMenu(
  menu: HTMLElement,
  items: BoardObject[],
  btn: (id: string, withLabel: boolean) => HTMLButtonElement,
  perform: (id: string) => void,
  handwritingAvailable = false,
): void {
  const first = items[0];
  const title = !items.length
    ? tr("wbSurfaceBoard")
    : items.length === 1
      ? objectTitle(first.type)
      : fill(tr("wbSelectionCount"), { count: items.length });
  const labels: Record<string, string> = {
    reveal: first?.type === "tape" && first.revealed ? tr("wbTapeCover") : tr("wbTapeReveal"),
    label: first?.type === "shape" && !first.text ? tr("wbAddText") : tr("wbEditText"),
    style:
      items.length > 1
        ? tr("wbRecolor")
        : first?.type === "shape"
          ? tr("wbEditShape")
          : first?.type === "arrow"
            ? tr("wbEditArrow")
            : tr("wbStyle"),
    convert:
      first?.type === "note"
        ? tr("wbConvertToText")
        : first?.type === "shape"
          ? tr("wbConvertToStroke")
          : tr("wbConvertToShape"),
  };
  const aliases: Record<string, string> = { reveal: "tape" };
  const list = document.createElement("div");
  list.className = "wb-object-menu";
  list.setAttribute("role", "group");
  list.setAttribute("aria-label", title);
  list.onkeydown = navigate;
  const heading = document.createElement("h3");
  heading.textContent = title;
  list.append(heading);
  for (const [index, group] of contextActions(items, handwritingAvailable).entries()) {
    if (index) list.append(document.createElement("hr"));
    for (const id of group) {
      const button = btn(aliases[id] || id, true);
      if (aliases[id]) {
        button.dataset.command = id;
        button.onclick = () => perform(id);
        button.querySelector("kbd")?.remove();
      }
      if (labels[id]) {
        button.setAttribute("aria-label", labels[id]);
        button.title = labels[id];
        for (const child of button.childNodes) {
          if (child.nodeType === Node.TEXT_NODE) child.textContent = labels[id];
        }
      }
      list.append(button);
    }
  }
  menu.append(list);
  menu.scrollTop = 0;
  list.querySelector<HTMLButtonElement>("button:enabled")?.focus({ preventScroll: true });
}
