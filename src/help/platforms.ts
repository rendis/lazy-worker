import type { SystemCapability, SystemFacts } from "../bridge/system";
import type { Message } from "../i18n/messages";
import type { HelpTopic } from "./articles";

// Every feature of Lazy Worker and where it works: the one list behind the table of Help and `docs/platforms.md`
// (`npm run docs:platforms`). A change that adds a feature, or takes it to another system, changes its row here.
// `src/help/platforms.test.ts` compares the rows with what each system declares in `src-tauri/src/platform/`.

/** `part`: with a limit that `note` says. `todo`: it can be done and nobody has yet. `no`: the system does not allow it, or does not need it. */
export type Support = "yes" | "part" | "todo" | "no";
export type PlatformName = "macos" | "windows" | "linux";

/** The systems, in the order of the columns. `dials`: it accepts no connection, so it opens the one to the device that controls it. */
export const platforms: readonly { id: PlatformName; label: string; dials?: true }[] = [
  { id: "macos", label: "Mac" },
  { id: "windows", label: "Windows", dials: true },
  { id: "linux", label: "Ubuntu" },
];

/** How much work a pending part is. `low`: one piece that the system already offers. `medium`: several. `high`: a whole part to build and try on real devices. */
export type Effort = "low" | "medium" | "high";
export const efforts: Record<Effort, Message> = { low: "platformEffortLow", medium: "platformEffortMedium", high: "platformEffortHigh" };

/** What is still to do: each part, how much work it is and what it takes. The easiest goes first. */
export const missing = {
  handwriting: { effort: "low", name: "platformHandwritingRow", takes: "platformHandwritingTakes" },
  lid: { effort: "low", name: "platformLidRow", takes: "platformLidTakes" },
  glass: { effort: "low", name: "platformGlassRow", takes: "platformGlassTakes" },
  files: { effort: "low", name: "platformFilesRow", takes: "platformFilesTakes" },
  recording: { effort: "medium", name: "platformRecordingName", takes: "platformRecordingTakes" },
  overlap: { effort: "medium", name: "platformOverlapRow", takes: "platformOverlapTakes" },
  callWindow: { effort: "medium", name: "platformCallWindowName", takes: "platformCallWindowTakes" },
  applications: { effort: "medium", name: "platformOfferAppsName", takes: "platformOfferAppsTakes" },
  link: { effort: "medium", name: "platformLinkName", takes: "platformLinkTakes" },
  speech: { effort: "high", name: "platformSpeechName", takes: "platformSpeechTakes" },
  display: { effort: "high", name: "platformDisplayName", takes: "platformDisplayTakes" },
} as const satisfies Record<string, { effort: Effort; name: Message; takes: Message }>;
export type Missing = keyof typeof missing;

/** What a pending feature waits for: its own work, or only another part that brings it along. */
export type Wait = Effort | Extract<Missing, "link" | "recording" | "speech" | "callWindow">;
export const waits: Record<Wait, Message> = {
  ...efforts, link: "platformWithLink", recording: "platformWithRecording", speech: "platformWithSpeech", callWindow: "platformWithCallWindow",
};

type Everywhere = Record<PlatformName, Support>;
/** What two devices do together, by the side that each one takes: `controls` uses it on the other, `controlled` offers it. */
export type Sides = { controls: Everywhere; controlled: Everywhere };

export type Feature = Everywhere & {
  topic: HelpTopic;
  name: Message;
  /** What the system must declare for it: a capability, or an option of Keep awake as `awake.disk`. */
  needs?: SystemCapability | `awake.${keyof SystemFacts["awake"]}`;
  note?: Message;
  sides?: Sides;
  /** The part of `missing` that brings it to the system where it is pending. */
  pending?: Missing;
  /** Set when that part is the work of another feature and this one only comes with it. */
  follows?: Exclude<Wait, Effort>;
};

/** A feature between two devices. A system that does only one of the sides has it in part. */
function between(name: Message, windows: Partial<Record<keyof Sides, Support>> = {}, more: Pick<Feature, "needs" | "note" | "pending"> & { topic?: HelpTopic } = {}): Feature {
  const { controls = "yes", controlled = "yes" } = windows;
  return {
    topic: "devices", name, macos: "yes", windows: controls === controlled ? controls : "part", linux: "yes", ...more,
    sides: { controls: { macos: "yes", windows: controls, linux: "yes" }, controlled: { macos: "yes", windows: controlled, linux: "yes" } },
  };
}
const neither = { controls: "todo", controlled: "todo" } as const;

export const features: readonly Feature[] = [
  { topic: "start", name: "platformTrayRow", macos: "yes", windows: "yes", linux: "yes" },
  { topic: "start", name: "platformLoginRow", macos: "yes", windows: "yes", linux: "yes", needs: "loginItem" },
  { topic: "start", name: "platformAtOpenRow", macos: "yes", windows: "yes", linux: "yes" },
  { topic: "start", name: "platformSearchRow", macos: "yes", windows: "yes", linux: "yes", needs: "launcher" },
  { topic: "start", name: "platformNoticesRow", macos: "yes", windows: "yes", linux: "yes", needs: "notifications" },
  { topic: "start", name: "platformUpdatesRow", macos: "yes", windows: "yes", linux: "yes" },
  { topic: "start", name: "platformReportRow", macos: "yes", windows: "part", linux: "part", note: "platformReportNote" },
  { topic: "start", name: "platformGlassRow", macos: "yes", windows: "todo", linux: "no", needs: "glass", note: "platformGlassNote", pending: "glass" },
  { topic: "start", name: "platformSharingRow", macos: "yes", windows: "part", linux: "part", note: "platformSharingNote" },
  { topic: "meetings", name: "platformRecordRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", note: "platformRecordNote", pending: "recording" },
  { topic: "meetings", name: "platformDetectRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "recording" },
  { topic: "meetings", name: "platformAutoRecordRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "recording" },
  { topic: "meetings", name: "platformCallsRow", macos: "yes", windows: "todo", linux: "part", needs: "meetings", note: "platformCallsNote", follows: "recording" },
  { topic: "meetings", name: "platformTranscriptRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", note: "platformTranscriptNote", pending: "speech" },
  { topic: "meetings", name: "platformVoicesRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "speech" },
  { topic: "meetings", name: "platformOverlapRow", macos: "yes", windows: "todo", linux: "todo", pending: "overlap" },
  { topic: "meetings", name: "platformNamesRow", macos: "yes", windows: "todo", linux: "part", needs: "meetings", note: "platformNamesNote", pending: "callWindow" },
  { topic: "meetings", name: "platformSlidesRow", macos: "yes", windows: "todo", linux: "part", needs: "meetings", note: "platformSlidesNote", follows: "callWindow" },
  { topic: "meetings", name: "platformFloatingRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "recording" },
  { topic: "meetings", name: "platformSummaryRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "speech" },
  { topic: "meetings", name: "platformClaudeRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "speech" },
  { topic: "meetings", name: "platformLocalSummaryRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "speech" },
  { topic: "meetings", name: "platformLibraryRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "recording" },
  { topic: "meetings", name: "platformUnlockRow", macos: "yes", windows: "todo", linux: "yes", needs: "meetings", follows: "recording" },
  { topic: "whiteboard", name: "platformBoardsRow", macos: "yes", windows: "yes", linux: "yes", needs: "whiteboard" },
  { topic: "whiteboard", name: "platformReplayRow", macos: "yes", windows: "yes", linux: "yes", needs: "whiteboard" },
  { topic: "whiteboard", name: "platformDrawRow", macos: "yes", windows: "yes", linux: "yes", needs: "whiteboard" },
  { topic: "whiteboard", name: "platformCaptureRow", macos: "yes", windows: "yes", linux: "yes", needs: "whiteboard" },
  { topic: "whiteboard", name: "platformHandwritingRow", macos: "yes", windows: "todo", linux: "yes", needs: "handwriting", note: "platformHandwritingNote", pending: "handwriting" },
  { topic: "devices", name: "platformPairRow", macos: "yes", windows: "part", linux: "yes", needs: "discovery", note: "platformPairNote", pending: "link" },
  { topic: "devices", name: "platformControlledRow", macos: "yes", windows: "part", linux: "yes", needs: "controlled", note: "platformControlledNote" },
  between("platformToolsRow", {}, { needs: "controlled" }),
  between("platformActionsRow", {}, { needs: "jobs" }),
  between("platformTerminalRow", {}, { needs: "terminal" }),
  between("platformMailboxRow"),
  between("platformOpenAppsRow", { controlled: "todo" }, { needs: "applications", note: "platformOpenAppsNote", pending: "applications" }),
  between("platformFilesRow", neither, { needs: "remoteFiles", pending: "files" }),
  between("platformScreenRow", neither, { needs: "screenSharing", pending: "display" }),
  between("platformWindowsRow", neither, { needs: "deviceWindows", pending: "display" }),
  { topic: "devices", name: "platformSmoothRow", macos: "yes", windows: "no", linux: "no", note: "platformSmoothNote" },
  { topic: "ai", name: "platformDesktopAppsRow", macos: "yes", windows: "yes", linux: "yes" },
  { topic: "ai", name: "platformTerminalAppsRow", macos: "yes", windows: "yes", linux: "yes", needs: "terminal" },
  { topic: "ai", name: "platformProvidersRow", macos: "yes", windows: "yes", linux: "yes", needs: "secrets" },
  between("platformInternetRow", {}, { topic: "ai" }),
  between("platformHubRow", {}, { topic: "ai" }),
  { topic: "awake", name: "platformAwakeRow", macos: "yes", windows: "yes", linux: "yes", needs: "keepAwake" },
  { topic: "awake", name: "platformLidRow", macos: "yes", windows: "todo", linux: "yes", needs: "lidSleep", note: "platformLidNote", pending: "lid" },
  { topic: "awake", name: "platformDiskRow", macos: "yes", windows: "no", linux: "no", needs: "awake.disk", note: "platformDiskNote" },
  { topic: "awake", name: "platformWakeScreenRow", macos: "yes", windows: "no", linux: "no", needs: "awake.userActive", note: "platformDiskNote" },
  { topic: "awake", name: "platformActiveRow", macos: "yes", windows: "yes", linux: "yes", note: "platformActiveNote" },
  { topic: "awake", name: "platformTimersRow", macos: "yes", windows: "yes", linux: "yes" },
];

/** What each cell of the table says, and its sign. */
export const cells: Record<Support, { label: Message; icon: string; sign: string }> = {
  yes: { label: "platformYes", icon: "check", sign: "✅" },
  part: { label: "platformPart", icon: "circle-dot", sign: "🟡" },
  todo: { label: "platformTodo", icon: "clock", sign: "⏳" },
  no: { label: "platformNo", icon: "circle-off", sign: "—" },
};

/** Whether a system has the feature, also with a limit. */
export const works = (support: Support): boolean => support === "yes" || support === "part";

/** What two devices do together, and whether a device of `from` can do it on one of `to`. */
export const shared = features.filter((feature): feature is Feature & { sides: Sides } => feature.sides !== undefined);
const dials = (id: PlatformName): boolean => platforms.find(platform => platform.id === id)?.dials === true;
/** Neither of the two takes the connection of the other. */
const apart = (from: PlatformName, to: PlatformName): boolean => dials(from) && dials(to);
export function onDevice(feature: Feature & { sides: Sides }, from: PlatformName, to: PlatformName): Support {
  if (apart(from, to)) return "todo";
  const order: readonly Support[] = ["yes", "part", "todo", "no"];
  return order[Math.max(order.indexOf(feature.sides.controls[from]), order.indexOf(feature.sides.controlled[to]))];
}

/** What a pending feature waits for on its own system. */
export const waitOf = ({ pending, follows }: Feature): Wait | undefined => follows ?? (pending && missing[pending].effort);

/** What the feature waits for between these two, when it is pending. */
export function waitBetween(feature: Feature & { sides: Sides }, from: PlatformName, to: PlatformName): Wait | undefined {
  if (onDevice(feature, from, to) !== "todo") return undefined;
  return waitOf(feature) ?? "link";
}
