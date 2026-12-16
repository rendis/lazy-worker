/**
 * What the floating panel says about the summary work, decided apart from the page so it can be tested. The bar shows
 * one indicator for every size, and the summary button has five states.
 */

/** The work that the bar can report, from the most to the least urgent. */
export type Indicator = "failed" | "working" | "fixing" | "queued";

export type Work = {
  /** The last summary pass failed, or the live text correction does not work. */
  failed: boolean;
  /** A summary pass runs (the running one or the final one). */
  summarizing: boolean;
  /** The live text correction runs. */
  correcting: boolean;
  /** A press waits for its pass to start. */
  queued: boolean;
};

/** One indicator, never two: a failure first, then the summary, then the correction of the text, then the wait. */
export function indicatorOf(work: Work): Indicator | null {
  if (work.failed) return "failed";
  if (work.summarizing) return "working";
  if (work.correcting) return "fixing";
  return work.queued ? "queued" : null;
}

export type SummaryButton = "idle" | "queued" | "working" | "current" | "failed";

/** The state of the button that writes the summary now. A pass that works wins over a wait, a wait over a failure. */
export function summaryButtonOf(state: { summarizing: boolean; queued: boolean; failed: boolean; current: boolean }): SummaryButton {
  if (state.summarizing) return "working";
  if (state.queued) return "queued";
  if (state.failed) return "failed";
  return state.current ? "current" : "idle";
}
