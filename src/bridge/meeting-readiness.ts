import type { MeetingModelKind, MeetingsModelState, MeetingsSettings, MeetingsState } from "./desktop-types";
import type { Message } from "../i18n/messages";

/**
 * What Meetings needs on this device for what the person chose, and how far it is. This is the one place that says it:
 * the status in the header of the library, the page before a recording, and the table of jobs all read it.
 */
export type Need = { kind: MeetingModelKind; job: Message; model: MeetingsModelState; essential: boolean };

/**
 * Speech and Voices are required to record. Shared screens and search can finish downloading later.
 */
export function needs(settings: MeetingsSettings, models: MeetingsState["models"] | undefined): Need[] {
  if (!models) return [];
  const list: [MeetingModelKind, Message, boolean][] = [
    ["transcription", "needSpeech", true],
    ["voices", "needVoices", true],
    ...(settings.sharedScreens ? [["screens", "needScreens", false] as [MeetingModelKind, Message, boolean]] : []),
    ["embedding", "needSearch", false],
  ];
  return list.map(([kind, job, essential]) => ({ kind, job, essential, model: models[kind] }));
}

/** How far a set of models is: what is left, the share done, and whether a download runs or waits paused. */
export function progressOf(list: Need[]) {
  const open = list.filter(need => need.model.status !== "ready");
  const all = open.reduce((sum, need) => sum + need.model.bytes, 0);
  const left = open.reduce((sum, need) => sum + need.model.bytes - need.model.done, 0);
  const moving = open.some(need => need.model.status === "downloading");
  const paused = !moving && open.some(need => need.model.status === "paused");
  return { open, all, left, share: all ? 1 - left / all : 1, moving, paused, started: moving || paused };
}

/** Whether a recording can start: the speech model and Voices are here. */
export const canRecord = (list: Need[]) => list.filter(need => need.essential).every(need => need.model.status === "ready");
