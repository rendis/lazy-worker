import type { LiveSummary } from "../bridge/meeting-types";

/** Whether a summary has the shape of version 2: an overview or topics. Older summaries have the four sections only. */
export const isVersionTwo = (summary: LiveSummary | null): boolean =>
  !!summary && ((summary.version ?? 0) >= 2 || (summary.topics?.length ?? 0) > 0 || !!summary.overview);
