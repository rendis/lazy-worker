import type { Message } from "../i18n/messages";
import { drawIcons, fill, h, icon, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { STEPS, type Step } from "./summary-steps";

const WORDS: Record<Step, Message> = { sent: "stepSent", thinking: "stepThinking", writing: "stepWriting", classifying: "stepClassifying", done: "stepDone" };

/**
 * The steps of a pass in a line (Enviado → Pensando → Escribiendo → Clasificando → Listo) over a bar that shimmers while the
 * model works: it never shows a share that nobody measured. `classify` false leaves out Clasificando.
 */
export function mountSteps(translate: (key: Message) => string, classify = true) {
  const items = new Map<Step, { item: HTMLElement; words: HTMLElement }>();
  const list = h("ol", { class: "summary-steps-list" }, ...STEPS.map(step => {
    const words = h("span", { class: "summary-step-words" }, translate(WORDS[step]));
    const item = h("li", { class: "summary-step", "data-step": step, "data-state": "next" }, h("span", { class: "summary-step-mark", "aria-hidden": "true" }, icon("check")), words);
    items.set(step, { item, words });
    return item;
  }));
  const part = h("span", { class: "summary-steps-part" });
  const fillBar = h("span", { class: "live-progress-fill" });
  // No `aria-valuenow`: an indeterminate bar, read by its label.
  const bar = h("span", { class: "live-progress-bar summary-steps-bar", role: "progressbar", "data-indeterminate": "" }, fillBar);
  const status = h("span", { class: "summary-steps-status", role: "status" });
  const root = h("div", { class: "summary-steps" }, list, part, bar, status);
  let current: Step | null = null;
  let parts: { part: number; of: number } | null = null;
  setHidden(items.get("classifying")!.item, !classify);
  queueMicrotask(drawIcons);
  function draw(): void {
    const at = current === null ? -1 : STEPS.indexOf(current);
    STEPS.forEach((step, index) => {
      items.get(step)!.item.dataset.state = step === "done" && current === "done" ? "done" : index < at ? "done" : index === at ? "now" : "next";
    });
    const words = current ? translate(WORDS[current]) : "";
    const partWords = parts && (current === "thinking" || current === "writing") ? fill(translate("liveStagePart"), { part: parts.part, of: parts.of }).replace(/…$/, "") : "";
    setText(part, partWords);
    bar.toggleAttribute("data-indeterminate", current !== "done");
    bar.setAttribute("aria-label", [words, partWords].filter(Boolean).join(" · "));
    // The step said once to a screen reader, as it changes.
    setText(status, [words, partWords].filter(Boolean).join(" · "));
  }
  return {
    root,
    get step(): Step | null {
      return current;
    },
    /** Moves to a step; `of` is the part of a long meeting when the engine says one. */
    set(step: Step | null, of: { part: number | null; of: number | null } | null = null): void {
      current = step;
      parts = of && of.part !== null && of.of !== null ? { part: of.part, of: of.of } : null;
      draw();
    },
    /** Whether this pass classifies: Clasificando shows only then. */
    classify(on: boolean): void {
      setHidden(items.get("classifying")!.item, !on);
    },
    retranslate(): void {
      for (const step of STEPS) setText(items.get(step)!.words, translate(WORDS[step]));
      draw();
    },
  };
}
