import { Monitor, Trash2, X, createElement } from "lucide";
import { tr } from "./words";

type LucideNode = Parameters<typeof createElement>[0];

function svgIcon(def: LucideNode): SVGElement {
  const el = createElement(def);
  el.setAttribute("aria-hidden", "true");
  return el;
}

/**
 * The one question before the marks on the screen are dropped: the annotation bar asks it beside its X, and a board
 * beside its Back. The caller places the two parts, named by `heading.id`.
 */
export function discardQuestion(options: { onDiscard: () => void; onCancel: () => void; onScreen?: () => void }): { heading: HTMLElement; actions: HTMLElement } {
  const heading = document.createElement("p");
  heading.className = "wb-sub-heading";
  heading.id = "wb-finish-question";
  heading.textContent = tr("wbDiscardQuestion");

  const pill = (icon: LucideNode, onClick: () => void, words?: string, name?: string): HTMLButtonElement => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "wb-sub-pill";
    button.append(svgIcon(icon), words ?? "");
    if (name) {
      button.setAttribute("aria-label", name);
      button.title = name;
    }
    button.onclick = onClick;
    return button;
  };
  const discard = pill(Trash2, options.onDiscard, tr("wbDiscard"));
  discard.classList.add("wb-sub-pill-danger");
  const actions = document.createElement("div");
  actions.className = "wb-sub-actions";
  actions.append(discard, ...(options.onScreen ? [pill(Monitor, options.onScreen, tr("wbGoToScreen"))] : []), pill(X, options.onCancel, undefined, tr("cancel")));
  return { heading, actions };
}
