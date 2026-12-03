/**
 * How long something has run, or how long it has left: a module header, a server card. The text comes from
 * `formatSession`, its box keeps the width of the longest text (`--session-width`), and it fades in and out without
 * moving anything around it.
 */
import { h } from "./dom";
import type { Message } from "../i18n/messages";
import { formatSession } from "./time";

/** What a timer shows: the time left when it has one, the time elapsed otherwise, and nothing when both are `null`. */
export type SessionTime = { elapsed: number | null; left?: number | null };

/** A new timer element, hidden until it gets a time. */
export function sessionTimer(): HTMLElement {
  return h("span", { class: "session-timer", role: "timer", "aria-hidden": "true" });
}

/** Shows a time on a timer element, or fades it out. Its label says which time it is, in the current language. */
export function setSessionTimer(timer: HTMLElement, { elapsed, left = null }: SessionTime, translate: (key: Message) => string): void {
  const seconds = left ?? elapsed;
  if (seconds !== null) {
    const text = formatSession(seconds);
    const label = translate(left === null ? "elapsedTime" : "remainingTime");
    if (timer.textContent !== text) timer.textContent = text;
    timer.setAttribute("aria-label", `${label} ${text}`);
    timer.title = label;
  }
  timer.toggleAttribute("data-visible", seconds !== null);
  timer.setAttribute("aria-hidden", String(seconds === null));
}
