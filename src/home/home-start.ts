import "./home-start.css";
import { messages, type Message } from "../i18n/messages";
import { collapse, h, icon } from "../ui/dom";
import { iconButton, textLink } from "../ui/ui";

/** A first step of Inicio. Each one is done by a real state of the app, never by a press here. */
export type StartStep = "tour" | "summaries" | "record" | "quick" | "accessibility" | "pair";
export type StartItem = { id: StartStep; done: boolean };

const words: Record<StartStep, { icon: string; text: Message }> = {
  tour: { icon: "circle-play", text: "homeStartTour" },
  summaries: { icon: "sparkles", text: "homeStartSummaries" },
  record: { icon: "mic", text: "homeStartRecord" },
  quick: { icon: "zap", text: "homeStartQuick" },
  accessibility: { icon: "mouse-pointer-2", text: "homeStartAccessibility" },
  pair: { icon: "link", text: "homeStartPair" },
};

/** The person hid the first steps on this device. It is a choice of this viewer, as the glass is. */
const HIDDEN = "lazy-worker-first-steps";
/** The steps that the person marked as not for them, one by one. The pane counts only the others. */
const SKIPPED = "lazy-worker-first-steps-skipped";
const skippedSteps = (): string[] => {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(SKIPPED) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id): id is string => typeof id === "string") : [];
  } catch {
    return [];
  }
};

/**
 * The first steps on Inicio: what a new person does first, each leading to its place. A step is checked when the app
 * sees it done, the pane folds away once all are, and the person may hide it before that, or skip a step that is not
 * for them (a device to pair is no step for someone with one device).
 */
export function mountHomeStart({ place, follow, refreshIcons }: {
  /** Where the pane goes: it comes before this element. */
  place: HTMLElement;
  follow: (step: StartStep) => void;
  refreshIcons: () => void;
}) {
  const english = (key: Message): string => messages.en[key];
  const count = h("span", { class: "home-start-count" });
  const hide = iconButton({
    icon: "x", label: english("homeStartHide"), attributes: { "data-label": "homeStartHide" },
    onClick: () => {
      localStorage.setItem(HIDDEN, "hidden");
      // The pane goes inert as it folds, so the focus moves on to what follows it.
      place.querySelector<HTMLElement>("button, [tabindex]")?.focus({ preventScroll: true });
      fold.set(false);
    },
  });
  const list = h("ol", { class: "home-start-steps" });
  const pane = h("section", { class: "home-pane home-start", "aria-labelledby": "home-start-title" },
    h("div", { class: "home-pane-head" },
      h("h2", { class: "home-pane-title", id: "home-start-title", "data-text": "guideFirstSteps" }, english("guideFirstSteps")),
      h("span", { class: "home-start-end" }, count, hide.root)),
    list);
  const fold = collapse(pane);
  fold.root.classList.add("home-start-fold");
  fold.root.setAttribute("data-local-only", "");
  place.before(fold.root);
  let shown = "";
  let last: { items: StartItem[] | undefined; translate: (message: Message) => string } | undefined;

  list.addEventListener("click", event => {
    const target = event.target as Element;
    const skip = target.closest<HTMLElement>("[data-skip]");
    if (skip) {
      localStorage.setItem(SKIPPED, JSON.stringify([...new Set([...skippedSteps(), skip.dataset.skip!])]));
      if (last) update(last.items, last.translate);
      return;
    }
    const row = target.closest<HTMLElement>("[data-start]");
    if (row) follow(row.dataset.start as StartStep);
  });

  /** The rows stay and change in place; only a new set of steps or a new language builds them again. */
  function update(all: StartItem[] | undefined, translate: (message: Message) => string): void {
    last = { items: all, translate };
    const skipped = skippedSteps();
    const items = all?.filter(item => !skipped.includes(item.id));
    const done = items?.filter(item => item.done).length ?? 0;
    const open = Boolean(items?.length) && done < items!.length && localStorage.getItem(HIDDEN) !== "hidden";
    fold.set(open);
    if (!items?.length) return;
    const signature = JSON.stringify([items.map(item => item.id), translate("homeStartRecord"), translate("homeStartSkip")]);
    if (signature !== shown) {
      shown = signature;
      list.replaceChildren(...items.map(item => h("li", {},
        h("button", { type: "button", class: "home-start-step", "data-start": item.id },
          h("span", { class: "home-start-mark", "aria-hidden": "true" }, icon(words[item.id].icon), icon("check")),
          h("span", { class: "home-start-text", "data-text": words[item.id].text }, translate(words[item.id].text)),
          icon("chevron-right")),
        textLink({
          label: [icon("skip-forward"), h("span", { "data-text": "homeStartSkip" }, translate("homeStartSkip"))],
          class: "home-start-skip", attributes: { "data-skip": item.id },
        }))));
      refreshIcons();
    }
    for (const item of items) {
      const row = list.querySelector<HTMLElement>(`[data-start="${item.id}"]`)!;
      row.toggleAttribute("data-done", item.done);
      row.setAttribute("aria-label", `${translate(words[item.id].text)}, ${translate(item.done ? "homeStartDone" : "homeStartToDo")}`);
      row.nextElementSibling!.setAttribute("aria-label", translate("homeStartSkipStep").replace("{step}", translate(words[item.id].text)));
    }
    count.textContent = translate("homeStartCount").replace("{done}", String(done)).replace("{all}", String(items.length));
    hide.setLabel(translate("homeStartHide"));
  }

  return { update };
}
