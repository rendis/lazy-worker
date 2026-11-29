/**
 * The end of a flow that worked, as one reusable panel: a picture of what happened, one line that says it, and the
 * actions. A panel that closes by itself shows a countdown bar under them that empties at one pace.
 *
 * `connectVisual` is the picture of two devices that connect: they move toward each other, the link between them
 * fills, and a check appears. It plays each time `play` is called. Reduced motion shows its end at once.
 */
import { h, icon, setText, type Child } from "./dom";
import { reducedMotion } from "./motion";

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
 * A bar that empties over `ms` and then calls `end`. It runs without a pause, so it always moves at one pace. The
 * timer decides the end, so it also ends with reduced motion.
 */
export function countdown(ms: number, end: () => void) {
  const fill = h("span", { class: "countdown-fill" });
  const root = h("div", { class: "countdown", "aria-hidden": "true" }, fill);
  root.style.setProperty("--countdown", `${ms}ms`);
  let timer: number | undefined;
  return {
    root,
    start(): void {
      window.clearTimeout(timer);
      root.removeAttribute("data-run");
      void root.offsetWidth;
      root.setAttribute("data-run", "");
      timer = window.setTimeout(() => {
        timer = undefined;
        end();
      }, ms);
    },
    stop(): void {
      window.clearTimeout(timer);
      timer = undefined;
      root.removeAttribute("data-run");
    },
  };
}

/**
 * A result: its picture, one line, the actions, and a countdown when it closes by itself. `show` sets the line and
 * starts the picture and the countdown; `close` is called when the time is up.
 */
export function resultPanel(options: { visual?: ReturnType<typeof connectVisual>; actions: Child[]; closeAfter?: number; close?: () => void }) {
  const text = h("p", { class: "result-text", role: "status" });
  const actions = h("div", { class: "guide-actions" }, ...options.actions);
  const root = h("div", { class: "result-panel" }, options.visual?.root, text, actions);
  const timer = options.closeAfter && options.close ? countdown(options.closeAfter, options.close) : undefined;
  if (timer) root.append(timer.root);
  return {
    root,
    /** Shows `line`. With `success`, the picture plays and the countdown starts; otherwise both stay still. */
    show(line: string, success: boolean): void {
      setText(text, line);
      root.toggleAttribute("data-success", success);
      if (success) {
        options.visual?.play();
        timer?.start();
      } else {
        options.visual?.reset();
        timer?.stop();
      }
    },
    stop(): void {
      timer?.stop();
    },
  };
}
