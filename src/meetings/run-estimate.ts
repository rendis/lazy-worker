import type { MeetingModel } from "../bridge/desktop";

/**
 * What one run of "Procesar de nuevo" is likely to spend, from the steps that stay ticked: the summary is one call over the
 * whole transcript, the classification one call over the summary. An estimate, said as one: the service bills what it bills.
 */
export type RunSpend =
  | { kind: "free" }
  | { kind: "included" }
  | { kind: "uses"; uses: number }
  | { kind: "dollars"; dollars: number }
  | { kind: "calls"; calls: number }
  | { kind: "none" };

/** About what a summary writes, and what the classification reads and writes besides the transcript, in tokens. */
const SUMMARY_OUT = 2000;
const CLASSIFY_IN = 3000;
const CLASSIFY_OUT = 300;
const PROMPT = 1500;

/** Tokens in and out of the ticked steps, with about 4 characters a token. */
export function runTokens(chars: number, redo: { summary: boolean; classify: boolean }): { input: number; output: number } {
  const transcript = Math.ceil(chars / 4);
  const input = (redo.summary ? transcript + PROMPT : 0) + (redo.classify ? CLASSIFY_IN + PROMPT : 0);
  const output = (redo.summary ? SUMMARY_OUT : 0) + (redo.classify ? CLASSIFY_OUT : 0);
  return { input, output };
}

export function runSpend(engine: "unset" | "plan" | "provider", model: MeetingModel | undefined, chars: number, redo: { summary: boolean; classify: boolean }): RunSpend {
  const calls = Number(redo.summary) + Number(redo.classify);
  if (calls === 0 || engine === "unset") return { kind: "none" };
  const cost = model?.cost;
  // A plan bills its own usage (a multiplier of uses, or nothing), never dollars, whatever token prices the list also carries.
  if (engine === "plan") return cost?.multiplier === 0 ? { kind: "included" } : { kind: "uses", uses: calls * (cost?.multiplier ?? 1) };
  if (cost && (cost.input !== null || cost.output !== null)) {
    if (!cost.input && !cost.output) return { kind: "free" };
    const { input, output } = runTokens(chars, redo);
    return { kind: "dollars", dollars: (input * (cost.input ?? 0) + output * (cost.output ?? 0)) / 1_000_000 };
  }
  return { kind: "calls", calls };
}
