import type { SummaryEvent, SummaryStage } from "../bridge/meeting-types";

/**
 * The steps of a summary pass as the engine says them (`meeting-summary` events): the request goes out (Enviado), the model
 * reads and thinks (Pensando), its answer arrives and is checked (Escribiendo), the classification runs (Clasificando), and
 * it is over (Listo). No engine streams its tokens to the app, so between two steps nothing is measured: the bar under them
 * shimmers instead of claiming a share. A long meeting says its parts, which are real counts.
 */
export type Step = "sent" | "thinking" | "writing" | "classifying" | "done";

export const STEPS: readonly Step[] = ["sent", "thinking", "writing", "classifying", "done"];

/** The step of a stage of the summary call. */
export function stepOfStage(stage: SummaryStage["stage"]): Step {
  return stage === "sending" ? "sent" : stage === "waiting" || stage === "part" ? "thinking" : "writing";
}

/**
 * The step that an event moves a pass to, or null when it says nothing about the steps (another pass, the text being
 * formatted, a failure: the page says those). `classify` is whether this pass classifies after the summary.
 */
export function stepOf(event: SummaryEvent, classify: boolean): Step | null {
  if (event.kind === "classified") return "done";
  if (event.kind === "stage") return event.pass === "final" || event.pass === "running" ? stepOfStage(event.stage) : null;
  if (event.kind !== "state") return null;
  if (event.pass === "classify") return event.state === "working" ? "classifying" : event.state === "done" ? "done" : null;
  if (event.pass !== "final" && event.pass !== "running") return null;
  if (event.state === "working") return "sent";
  if (event.state === "done" || event.state === "current") return classify ? "classifying" : "done";
  return null;
}

/** Steps only move forward: a late event of an earlier step does not take the line back. */
export function later(now: Step | null, next: Step | null): Step | null {
  if (next === null) return now;
  if (now === null) return next;
  return STEPS.indexOf(next) >= STEPS.indexOf(now) ? next : now;
}
