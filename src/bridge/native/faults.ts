import { invoke } from "@tauri-apps/api/core";
import { native } from "../preview/base";

const types: Record<string, string> = { TypeError: "type", ReferenceError: "reference", RangeError: "range", SyntaxError: "syntax" };

/**
 * Tells the journal (`src-tauri/src/journal/page.rs`) about an error that no code of this page caught: the type and the
 * place in our own scripts, never the message, which may hold what the person wrote. A code that Rust answered is there already.
 */
export function followFaults(): void {
  if (!native) return;
  const tell = (error: unknown, place?: { script: string; line: number; column: number }): void => {
    if (!(error instanceof Error)) return;
    const frame = /([^/\s(@]+\/[^/\s:]+\.js)(?:\?[^:]*)?:(\d+):(\d+)/.exec(error.stack ?? "");
    const at = place ?? { script: frame?.[1] ?? "", line: Number(frame?.[2] ?? 0), column: Number(frame?.[3] ?? 0) };
    void invoke("dispatch", { request: { command: "recordPageFault", args: { error: types[error.name] ?? "other", ...at } } }).catch(() => {});
  };
  window.addEventListener("error", event => {
    if (event.error) tell(event.error, { script: event.filename.replace(/^\w+:\/\/[^/]*\//, "").replace(/\?.*$/, ""), line: event.lineno, column: event.colno });
  });
  window.addEventListener("unhandledrejection", event => tell(event.reason));
}
