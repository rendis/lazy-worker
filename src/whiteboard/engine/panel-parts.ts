/** The small pieces that the bars, the panels and the dialogs of the board are made of. */
import { createElement } from "lucide";
import type { LucideNode } from "./commands";

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  body?: Node | string | null,
  cls?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (body != null) node.append(body);
  return node;
}

export function makeIcon(iconDef: LucideNode): SVGElement {
  const node = createElement(iconDef);
  node.setAttribute("aria-hidden", "true");
  return node;
}

export function button(
  label: string,
  iconDef: LucideNode | null,
  fn: (b: HTMLButtonElement) => void,
  showLabel = false,
  key?: string,
): HTMLButtonElement {
  const b = el("button");
  b.type = "button";
  b.title = label + (key ? ` · ${key}` : "");
  b.setAttribute("aria-label", label);
  if (iconDef) b.append(makeIcon(iconDef));
  if (!iconDef || showLabel) b.append(label);
  if (key && showLabel) b.append(el("kbd", key));
  b.onclick = () => fn(b);
  return b;
}

export const divider = (): HTMLElement => el("i", null, "wb-divider");

export function openQuestionDialog(title: string, iconDef: LucideNode): HTMLDialogElement {
  const headingEl = el("h2", title);
  headingEl.prepend(makeIcon(iconDef));
  const d = el("dialog", headingEl, "question");
  d.setAttribute("aria-label", title);
  d.addEventListener("close", () => d.remove());
  d.addEventListener("keydown", ev => ev.stopPropagation());
  document.body.append(d);
  return d;
}
