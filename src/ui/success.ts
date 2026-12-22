/**
 * The end of a flow that worked, as one reusable panel: a picture of what happened, one line that says it, and the
 * actions. It stays until the person chooses one: nothing closes it by itself.
 *
 * `connectVisual` is the picture of two devices that connect: they move toward each other, the link between them
 * fills, and a check appears. It plays each time `play` is called. Reduced motion shows its end at once.
 */
import { h, icon, setText, type Child } from "./dom";

/** Two devices and the link between them. `play` runs the motion again from its start. */
export function connectVisual(left = "laptop", right = "monitor") {
  const root = h("div", { class: "connect-visual", "aria-hidden": "true" },
    h("span", { class: "connect-device connect-left" }, icon(left)),
    h("span", { class: "connect-link" }, h("i"), h("i"), h("i")),
    h("span", { class: "connect-device connect-right" }, icon(right)),
    h("span", { class: "connect-check" }, icon("check")));
  return {
    root,
    play(): void {
      root.removeAttribute("data-play");
      // A layout between the two restarts the CSS animations.
      void root.offsetWidth;
      root.setAttribute("data-play", "");
    },
    reset(): void {
      root.removeAttribute("data-play");
    },
  };
}

/**
 * A result: its picture, one line, and the actions. `show` sets the line and starts the picture. `next` is an optional
 * step that is not part of what ended: a row of its own under the actions, with its words beside the button they explain.
 */
export function resultPanel(options: { visual?: ReturnType<typeof connectVisual>; actions: Child[]; next?: { icon: string; title: HTMLElement; text: HTMLElement; action: HTMLElement } }) {
  const text = h("p", { class: "result-text", role: "status" });
  const actions = h("div", { class: "guide-actions" }, ...options.actions);
  const next = options.next && h("div", { class: "result-next" }, icon(options.next.icon),
    h("div", { class: "result-next-words" }, options.next.title, options.next.text), options.next.action);
  const root = h("div", { class: "result-panel" }, options.visual?.root, text, actions, next);
  return {
    root,
    next,
    /** Shows `line`. With `success`, the picture plays; otherwise it stays still. */
    show(line: string, success: boolean): void {
      setText(text, line);
      root.toggleAttribute("data-success", success);
      if (success) {
        options.visual?.play();
      } else {
        options.visual?.reset();
      }
    },
  };
}
