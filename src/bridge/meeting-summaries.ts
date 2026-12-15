import type { MeetingsSettings, MeetingsState } from "./desktop";

/**
 * Whether the person chose who writes the summaries. This device is the engine a new installation starts with, and it
 * counts as chosen only once its model is here or on its way: nobody downloads 8 GB without having asked for it.
 */
export function summariesChosen(settings: MeetingsSettings, models: MeetingsState["models"] | undefined): boolean {
  return settings.summary.engine.kind !== "local" || (models?.local.status ?? "missing") !== "missing";
}
