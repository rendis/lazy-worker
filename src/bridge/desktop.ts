import { getVersion } from "@tauri-apps/api/app";
import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { version as previewVersion } from "../../src-tauri/tauri.conf.json";
import type { Language } from "../i18n/messages";
import type { ToolId } from "./tools";
import {
  previewAddFile, previewClearTransfers, previewDelete, previewFileSize, previewList, previewMakeFolder, previewQueue, previewRename,
  previewShareRoots, previewStopTransfer, previewTransfers,
  type FileListing, type FilesGrant, type FilesGranted, type PrivacyCheck, type FilesMode, type FilesScope, type FileShare, type Transfer,
} from "./files";
import { isLinkError, PROTOCOL, refusal, type Session, type Viewer } from "./remote";
import type { LiveItem, LiveSegment, LiveSummary } from "./meeting-types";
import { PreviewLibrary, previewPicture, sampleKnownVoices } from "./meeting-library-sample";
import claudeIcon from "../assets/apps/claude.svg";
import notesIcon from "../assets/apps/notes.svg";
import safariIcon from "../assets/apps/safari.svg";

export type Theme = "system" | "light" | "dark";
/** How long a tool runs (`RunFor` in `src-tauri/src/run_for.rs`). `seconds` and `pid` stay while another mode is chosen. */
export type RunMode = "untilStopped" | "timer" | "process" | "schedule";
export type RunFor = { mode: RunMode; seconds: number; pid: number | null };
export type CaffeinateFlag = "i" | "d" | "m" | "s" | "u";
export type CaffeinateSettings = RunFor & {
  mode: Exclude<RunMode, "schedule">;
  flags: Record<CaffeinateFlag, boolean>;
};
export type ProxyApp = {
  id: string;
  name: string;
  icon: string;
  /** `null` keeps the built-in command. A Pass-through reaches it through `HTTPS_PROXY`. */
  command: string | null;
  /** True when the app has its own command. A remote device gets `command: null` and only this flag. */
  custom?: boolean;
  quickStart: boolean;
  /** Who answers and where the requests leave from. Only the person at this device changes it. */
  route: ClientRoute;
  /** The models the tool asks the provider for. An empty name keeps the one the server sets. */
  models: ClientModels;
};
/**
 * Where a client's requests go, as `Route` in `src-tauri/src/proxy.rs` keeps it. `devicePlan` leaves through the
 * Pass-through of a paired device, over SSH. `hubPassThrough` and `hubProvider` leave through what a hub shares with this
 * Mac: the hub controls this Mac, and its connections wait here. With `via`, the hub bridges that service from another
 * device it controls.
 */
export type ClientRoute =
  | { kind: "plan" }
  | { kind: "provider"; server: string }
  | { kind: "devicePlan"; device: string }
  | { kind: "deviceProvider"; device: string; server: string }
  | { kind: "hubPassThrough"; hub: string; via?: string }
  | { kind: "hubProvider"; hub: string; server: string; via?: string };
/** The line of a client's route. `keyed` says that a copy of it holds a key of its own. */
export type CommandLine = { line: string; keyed: boolean };
/** A line copied with a key of its own: the line with its key masked, and the session that Revoke ends. */
export type CopiedLine = { line: string; session: string | null };
/** A copied line whose key lives now, with its key masked. `at` is in seconds since the Unix epoch. */
export type ProxyCopy = { id: string; app: string; at: number; line: string };
/** A client whose launch from before a restart of the app lost its way out. `reopen` marks a desktop app that Reopen moves to a new port. */
export type LostLaunch = { client: string; reason: string; reopen: boolean };
/** The connections that the Pass-through links carry now, by device id: on a hub for each device, on a device for each hub. */
export type LinkStreams = { limit: number; devices: Record<string, number>; hubs: Record<string, number> };
export type ClientModels = { opus: string; sonnet: string; haiku: string; model: string };
export const noClientModels: ClientModels = { opus: "", sonnet: "", haiku: "", model: "" };
/**
 * The built-in tools, in the order the Client view shows them. Each form is a client of its own. Keep the ids, names,
 * and commands equal to `BuiltIn` in `src-tauri/src/proxy/apps.rs`.
 */
export const builtInClients = [
  { id: "claude-app", name: "Claude App", icon: "sparkles", tool: "claude", app: true, command: "open -a Claude" },
  { id: "claude-code", name: "Claude Code", icon: "sparkles", tool: "claude", app: false, command: "claude" },
  { id: "codex-app", name: "Codex App", icon: "terminal", tool: "codex", app: true, command: "open -b com.openai.codex" },
  { id: "codex-code", name: "Codex Code", icon: "terminal", tool: "codex", app: false, command: "codex" },
] as const;
export type BuiltInClient = (typeof builtInClients)[number];
export function builtInClient(id: string): BuiltInClient | undefined {
  return builtInClients.find(client => client.id === id);
}
export type ProxySettings = {
  role: "server" | "client";
  /** The loopback port of this Mac's Pass-through. */
  port: number;
  apps: ProxyApp[];
  /** Whether a device with Control over this Mac may turn its Pass-through and provider servers on or off. */
  remotePower: boolean;
};
export type ProxyNetwork = { hostname: string | null; addresses: string[] };
/** A computer that used the Pass-through: a paired device by its id and name, or this Mac as `127.0.0.1`. */
export type ProxyPeer = { address: string; name: string | null; device: boolean; connections: number; idleSeconds: number };
export type ProxyLogEntry = {
  id: number;
  /** Seconds since the Unix epoch. */
  time: number;
  peer: string;
  target: string;
  outcome: "ok" | "blocked" | "unreachable" | "invalid";
  /** Why this Mac could not open the way to another device's Pass-through, as a code. */
  reason?: string;
};
export type LidMode = "sleep" | "charger" | "always";
export type ActivityAwake = "charger" | "always";
/** `external` means the Mac already stays awake with its lid closed, and the app did not set that. */
export type LidStatus = { supported: boolean; external: boolean };
/** `checked` is the time of the last check that got an answer, in seconds since the Unix epoch. */
export type UpdateStatus = { version: string | null; checked: number | null };
/** Which built-in tools are on this Mac, and which desktop apps run now. */
export type ProxyInstalls = {
  claudeCode: boolean; claudeApp: boolean; codexCode: boolean; codexApp: boolean;
  claudeAppRunning: boolean; codexAppRunning: boolean;
};
/** How the gateway hands the key to the Anthropic side of a provider. The Responses side always uses Bearer. */
export type ProviderKeyHeader = "bearer" | "xApiKey";
export type ProviderModels = {
  opus: string;
  sonnet: string;
  haiku: string;
  codex: string;
  /** `null` uses the Codex model. */
  codexReview: string | null;
  codexSubagent: string | null;
};
/** A provider server as the preferences keep it. It never holds a key: the key is in the Keychain. */
export type ProviderServer = {
  /** Empty in a new server. The app gives it an id when it saves it. */
  id: string;
  template: string;
  name: string;
  icon: string;
  anthropicUrl: string | null;
  responsesUrl: string | null;
  models: ProviderModels;
  port: number;
  quickStart: boolean;
  keyHeader: ProviderKeyHeader;
  extraHeaders: { name: string; value: string }[];
  extraEnv: { name: string; value: string }[];
};
/** A provider server and its state. A remote device gets only `PublicProviderServer`. */
/** `elapsedSeconds` is how long its gateway has been on, while it is on. */
export type ProviderServerState = ProviderServer & { on: boolean; hasKey: boolean; sessions: number; error: string | null; elapsedSeconds: number | null };
export type PublicProviderServer = Pick<ProviderServer, "id" | "name" | "template" | "icon" | "port"> & { on: boolean; hasKey: boolean };
/** A provider the app knows. `{workspace}` in an address stands for the workspace id the user types. */
export type ProviderTemplate = {
  id: string;
  name: string;
  icon: string;
  anthropicUrl: string | null;
  responsesUrl: string | null;
  models: { opus: string; sonnet: string; haiku: string; codex: string };
  modelList: string[];
  needsKey: boolean;
  workspace: boolean;
  keyHeader: ProviderKeyHeader;
  extraEnv: [string, string][];
  /** The chip that groups this template with others of the same provider, such as "Qwen", or nothing. */
  family: string | null;
  /** The name of this template within its family, such as "Coding Plan". */
  plan: string | null;
};
export type ProviderStatus = { id: string; on: boolean; port: number | null; sessions: number; error: string | null; elapsedSeconds: number | null };
/**
 * What a Test found, with one list per side: Claude Code takes the Anthropic ids, Codex the Responses ids.
 * A side without an address has an empty list. A side that gave no list, or a failed Test, has the template's list.
 */
export type ProviderTest = {
  ok: boolean;
  anthropicModels: string[];
  responsesModels: string[];
  error: "providerKeyRejected" | "providerUnreachable" | "providerTimeout" | "providerNoList" | null;
};
/** One request through a gateway. It never holds a header or a body. */
export type ProviderLogEntry = {
  id: number;
  /** Seconds since the Unix epoch. */
  time: number;
  server: string;
  launch: string | null;
  /** The paired device whose stream sent it, or the device a launch here relayed it to. */
  device?: string;
  method: string;
  path: string;
  status: number;
  bytesIn: number;
  bytesOut: number;
};
/**
 * A provider server of a paired device. `anthropic` serves Claude Code and `responses` serves Codex. `models` is `null`
 * unless this Mac has Control there, which lets it use the server. It never holds an address, a header, a variable, or a key.
 */
export type SharedProviderServer = {
  id: string;
  name: string;
  template: string;
  icon: string;
  on: boolean;
  hasKey: boolean;
  anthropic: boolean;
  responses: boolean;
  models: ProviderModels | null;
};
/**
 * Every provider server of a paired device, whether its Pass-through runs, and whether this Mac has Control there,
 * which lets it use those servers and turn them on or off.
 */
export type SharedProviders = {
  servers: SharedProviderServer[]; passThrough: boolean; control: boolean;
  /** Whether the person there lets a device with Control turn its servers on or off. Missing from an older device: allowed. */
  remotePower?: boolean;
};
/** Who signed the certificate that a host presented. Both come from the network of another device, so they are text only. */
export type TlsIssuer = { commonName: string | null; organization: string | null };
/** What one host answered to a TLS handshake through the Pass-through of a device, as the trust store of this Mac sees it. */
export type TlsHostCheck = { host: string } & (
  | { state: "verified"; issuer: TlsIssuer }
  | { state: "untrustedIssuer"; issuer: TlsIssuer }
  | { state: "unreachable"; code: string });
export type PassThroughCheck = { hosts: TlsHostCheck[]; checkedAt: number };
/** What a hub shares with this Mac. The names come from another device, so they are only ever set as text. */
export type HubShareList = {
  hub: string;
  name: string;
  shares: { passThrough: boolean; passThroughOn: boolean; providers: SharedProviderServer[]; bridged?: BridgedShare[] };
  /** Keys `passthrough`, `provider:<id>`, and `via:<device>:` before either: whether a standby connection waits now. */
  ready: Record<string, boolean>;
};
/** What a hub bridges from another device it controls: only what is on there. The name comes from that device, so it is text only. */
export type BridgedShare = { device: string; name: string; passThrough: boolean; providers: SharedProviderServer[] };
/** The models a provider server of a paired device lists with its own key there, for each side. Names only. */
export type ProviderModelList = { anthropic: string[]; responses: string[] };
export type NotificationMode = "off" | "app" | "system";
export type SoundName = "tink" | "pop" | "glass";
export type NotificationSettings = { mode: NotificationMode; sound: boolean; soundName: SoundName };
/** Whether macOS lets the app show banners. `unknown` when macOS does not answer. */
export type NotificationPermission = "notDetermined" | "denied" | "authorized" | "unknown";
/** One notification of the bell: something still new. `key` and `params.detail` are message keys. Other params fill them and are text only. */
export type AppNotification = {
  id: string;
  /** Seconds since the Unix epoch. */
  at: number;
  kind: "message" | "error" | "update" | "info";
  key: string;
  params: Record<string, string>;
  route: string | null;
  /** True while it states something still true, such as an update that waits. It goes when that ends, not when seen. */
  live?: boolean;
};
export type Preferences = {
  language: Language | "system";
  theme: Theme;
  /** How long Activity runs. In Schedule mode `schedule.enabled` is on. */
  activityRun: RunFor;
  schedule: { enabled: boolean; start: string; end: string };
  quickStart: Record<ToolId, boolean>;
  startToolsOnLaunch: boolean;
  caffeinate: CaffeinateSettings;
  hideWhileSharing: boolean;
  proxy: ProxySettings;
  meetings: MeetingsSettings;
  /** What the Mac does with its lid closed while Caffeinate is on. */
  lidAwake: LidMode;
  /** When Activity also keeps the Mac awake while it runs. */
  activityAwake: ActivityAwake;
  /** The tools pinned to the front of Tools, in the order they were pinned. */
  pinned: ToolId[];
  /** When each tool was last turned on, in milliseconds since the Unix epoch. The app records it when a tool starts. */
  lastUsed: Record<ToolId, number | null>;
  /** The version whose changes the user has seen. `null` until the setup or What’s new closes. */
  seenVersion: string | null;
  /** The provider servers of this Mac. A remote device gets only their id, name, template, icon, and port. */
  providers: ProviderServer[];
  /** Where the app tells the person about something new. */
  notifications: NotificationSettings;
};
export type Status = {
  mode: "off" | "manual" | "scheduled";
  supported: boolean;
  secondsLeft: number | null;
  elapsedSeconds: number | null;
  error: string | null;
};
export type Statuses = Record<ToolId, Status>;

/** The settings of Meetings, as `meetings::Settings` keeps them in the preferences. Only the person at the device changes them. */
export type MeetingPlan = "chatgpt" | "copilot";
/** `model` of a plan is left out for the suggested one of the job. */
export type MeetingEngine = { kind: "local" } | { kind: "plan"; plan: MeetingPlan; model?: string } | { kind: "provider"; server: string; model: string };
export type MeetingEffort = "low" | "medium" | "high";
/** An engine and how much it thinks (`null`: the model's own). The two jobs each have one: `format` (live formatting) and `summary`. */
export type MeetingProfile = { engine: MeetingEngine; effort: MeetingEffort | null };
export type MeetingRole = "format" | "summary";
/** A model that a plan or a server lists. `efforts` is empty for a model that does not reason, and the effort control hides. */
export type MeetingModel = { id: string; name: string; efforts: MeetingEffort[] };
export type MeetingsSettings = {
  onStart: "ask" | "record";
  floatingMode: "text" | "summary" | "both";
  /** Seconds between the updates of the running summary, from 30; 0 is off. */
  liveSummarySeconds: number;
  sharedScreens: boolean;
  proposeNames: boolean;
  summaryLanguage: "asSpoken" | "es" | "en";
  /** The person's own instructions for the summary; `null` is the original text (`MeetingsState.summaryInstructions`). */
  summaryInstructions: string | null;
  /** What people speak in the meetings: the transcription writes only in these languages. `auto` is Spanish and English. */
  spokenLanguage: "auto" | "es" | "en" | "pair";
  /** The two languages of `pair` (Whisper codes). */
  spokenPair: [string, string];
  /** Live formatting of the transcript. */
  format: MeetingProfile;
  /** The running summary, the final summary and the title. An older file called it `engine`. */
  summary: MeetingProfile;
  fallbackLocal: boolean;
  output: { kind: "direct" } | { kind: "device"; device: string };
  hideOnCapture: boolean;
  requireTouchId: boolean;
  relock: "screenLock" | "idle10";
  keepTranscripts: "always" | "days30" | "days7";
  /** The first-use steps are done, or were set aside with Listo. Until then Grabar opens them. */
  firstUseDone: boolean;
};
/** `bytes` is the size of the download and `done` how much has arrived. `disk` is what its files take now, an unfinished one included. `error` is the message key of the last download that failed. */
export type MeetingsModelState = { name: string; status: "missing" | "downloading" | "paused" | "ready"; bytes: number; done: number; disk: number; error: string | null };
export type MeetingModelKind = "transcription" | "voices" | "local" | "embedding" | "screens";
/** The sign-in that waits for the person: the code they type at `url`. `failed` is the message key of why it ended. */
export type MeetingPlanFlow = { plan: MeetingPlan; userCode: string; url: string; failed: string | null; secondsLeft: number };
/** The plans that sign in inside the app. `needsSetup` is true until the owner registers the GitHub app of Lazy Worker. No token reaches the view. */
export type MeetingsPlans = { chatgpt: { signedIn: boolean; needsSetup: boolean }; copilot: { signedIn: boolean; needsSetup: boolean }; flow: MeetingPlanFlow | null };
/** What the Meetings view reads about this device (`meetings::State`). `reason` says why a device cannot follow meetings. */
export type MeetingsState = {
  supported: boolean;
  reason: "processor" | "systemVersion" | "system" | null;
  detecting: boolean;
  recording: { id: string; seconds: number; paused: boolean; warning: string | null; app?: string | null; browser?: boolean } | null;
  models: { transcription: MeetingsModelState; voices: MeetingsModelState; local: MeetingsModelState; embedding: MeetingsModelState; screens: MeetingsModelState };
  plans: MeetingsPlans;
  /** The vault: `exists` once the first meeting is made, `locked` until the person proves themselves, `recovery` once a phrase exists, `damaged` when the file is damaged in the middle and opens read-only. */
  vault: { exists: boolean; locked: boolean; recovery: boolean; damaged: boolean; /** The system offers Touch ID now. */ biometrics: boolean };
  /** The original text of the summary instructions. */
  summaryInstructions: string;
  /** The model that each plan suggests for each job. */
  suggested: { format: Record<MeetingPlan, string>; summary: Record<MeetingPlan, string> };
  /** Whether the system lets Lazy Worker use the microphone. */
  microphone: "allowed" | "notAsked" | "denied";
};
/** A pending item of a meeting. `sources` are the ids of the lines of the transcript that it comes from. */
export type MeetingTask = { text: string; owner: string | null; due: string | null; done: boolean; sources: number[]; unsourced: boolean };
/** A meeting as a line of the library (`meetings::model::Item`). Its text came from a meeting, so the view shows it as text only. */
export type MeetingItem = {
  id: string; title: string; startedAt: number; seconds: number; app: string | null; folder: string | null; tags: string[]; people: string[];
  /** Something waits for the person, such as voices without a name. */
  waiting: boolean;
  /** How many voices with something to say have no name yet. */
  unnamed: number;
  tasks: MeetingTask[];
  /** A title that the summary made from the content. It waits for a yes while the title is the automatic one. */
  suggestedTitle?: string | null;
  /** The title is still the recorder's (program and time): a view names it with `meetingTitle` instead. */
  titleAuto?: boolean;
};
export type MeetingFolder = { id: string; name: string; parent: string | null };
export type MeetingLibrary = { meetings: MeetingItem[]; folders: MeetingFolder[]; tags: string[] };
/** The filters behind the funnel icon. Times are seconds since the Unix epoch. */
export type MeetingFilter = { folder?: string; tag?: string; person?: string; from?: number; to?: number };
/** A change to a meeting. A field that is left out stays. An empty `folder` takes the meeting out of its folder. */
export type MeetingChange = {
  title?: string; folder?: string; tags?: string[]; people?: string[]; notes?: string;
  /** The summary as the person edited it (Tiptap JSON). Empty goes back to the summary of the model. */
  summaryDoc?: string; tasks?: MeetingTask[];
  /** The edits go, and the items come from the summary of the model again. */
  resetSummary?: boolean;
};
/** A picture of shared content: when it was shown (milliseconds on the meeting clock) and its size. The page loads it with `meetingPictureUrl`. */
export type MeetingPicture = { id: number; atMs: number; mime: string; width: number; height: number };
/** The names of the voices of a meeting (`meetings::vault::VoicesView`). A name came from the person, or from a known voice (`known`). */
export type MeetingVoices = { names: Record<string, string>; known: string[]; proposals: Record<string, { name: string; votes: number; of: number; program: string }> };
/** A meeting with everything the document shows (`meetings::vault::Meeting`). */
export type MeetingDocument = MeetingItem & {
  /** Only the summary is kept: the transcript and the pictures are gone. */
  summaryOnly: boolean;
  segments: LiveSegment[];
  summary: LiveSummary | null;
  summaryDoc: string | null;
  /** The person edited the summary or its items. */
  edited: boolean;
  notes: string;
  pictures: MeetingPicture[];
  marks: number[];
  voices: MeetingVoices;
};
export type SearchHit = { item: MeetingItem; kind: "title" | "properties" | "summary" | "notes" | "transcript"; snippet: string; segment: number | null; meaning: boolean };
/** `meaning` says the query was also read by meaning, and `pending` how many meetings wait for the index. */
export type SearchAnswer = { hits: SearchHit[]; meaning: boolean; pending: number };
export type { LiveItem, LiveSegment, LiveSummary };
/** A voice that this device knows. Its name came from the person or from a meeting, so it is shown as text only. */
export type MeetingVoice = { id: string; name: string };
/** The reading of the person's own voice ("Tu voz"): where it is, how loud they are, and why it failed (a message key). */
/** The input that can record: a stable id (what the person's choice is kept by) and its name. */
export type VoiceInput = { id: string; name: string };
/**
 * How the window of "Tu voz" stands. `ready`: the input is open and its level shows, nothing is kept. A reading that ends
 * without a voiceprint goes back to `ready` with its `error`. `failed`: the microphone cannot be used.
 */
export type VoiceReading = {
  state: "idle" | "asking" | "ready" | "recording" | "working" | "done" | "failed";
  level: number;
  /** Seconds recorded, and how many hold speech. */
  seconds: number;
  speech: number;
  total: number;
  /** The seconds of speech that a reading needs. */
  enough: number;
  error: string | null;
  inputs: VoiceInput[];
  /** The input in use (`null`: none chosen, nothing open). */
  device: string | null;
  /** The input that the person chose is gone, so nothing is open until they choose another. */
  gone: boolean;
};
export type ActivityAccessibility = "granted" | "required" | "unsupported" | "unavailable";

export type DeviceKind = "laptop" | "desktop";
/** The other side of a mailbox conversation: a device that this one controls, or one that controls this one. */
export type MailboxParty = { device: string } | { peer: string };
export type MailboxStatus = "compressing" | "queued" | "sending" | "delivered" | "waiting" | "pickingUp" | "arriving"
  | "saved" | "received" | "expired" | "failed" | "stopped";
/** One message. Its text and name came from a device and are shown as text only. */
export type MailboxItem = {
  id: string;
  at: number;
  mine: boolean;
  text: string | null;
  name: string | null;
  size: number;
  folder: boolean;
  status: MailboxStatus;
  error: string | null;
  read: boolean;
  done: number;
  missing: boolean;
  place: string | null;
  /** A secret, such as a key. Its text never reaches the webview: `text` is `null`, and Copy puts it on the pasteboard natively. */
  secret: boolean;
  /** When a secret that is still here expires, in seconds since the Unix epoch. */
  expiresAt: number | null;
};
/** The last mailbox check of a device that this one controls: when, and what came back. */
export type MailboxCheck = { at: number; outcome: "allowed" | "off" | "unreachable"; reason: string | null };
export type MailboxConversation = { items: MailboxItem[]; folder: string; granted: boolean | null; check: MailboxCheck | null };
export type MailboxSummary = { party: MailboxParty; unread: number; pending: number; granted: boolean | null; check: MailboxCheck | null };

/** What a module lets another device do here. Keep it equal to `Capability` in `capabilities.rs`. */
export type CapabilityId = "tools" | "awake" | "passThrough" | "providers" | "hub" | "applications" | "actions" | "mailbox" | "meetings";
/** The module that declares a capability, under which the capability window lists it. */
export type CapabilityModule = "tools" | "awake" | "ai" | "applications" | "actions" | "mailbox" | "meetings";
export type DeclaredCapability = { id: CapabilityId; module: CapabilityModule };
/**
 * What a device that controls this one may do here. Full control grants everything, also what a later version adds. Custom
 * grants its list only. Paired only grants the mailbox.
 */
export type AccessLevel = { kind: "full" } | { kind: "custom"; capabilities: CapabilityId[] } | { kind: "paired" };
/** Whether a level grants a capability, as `Level::allows` decides it. */
export function levelAllows(level: AccessLevel, capability: CapabilityId): boolean {
  return level.kind === "full" || (level.kind === "paired" ? capability === "mailbox" : level.capabilities.includes(capability));
}
/** What the person here allows apart from the level, and whether the level grants the mailbox. */
export type ControllerPermission = "screen" | "mailbox" | "shell" | "files";
/** When a full shell ends: seconds since the Unix epoch, or `"untilOff"` while it lasts until the person turns it off. */
export type ShellUntil = number | "untilOff";
/** A full shell that a device granted, or `null` while it is off. */
export type ShellState = { until: ShellUntil } | null;
/** A device that may control this one. `lastAccess` is in seconds since the Unix epoch. */
export type Controller = {
  id: string;
  name: string;
  kind: DeviceKind;
  lastAccess: number | null;
  /** True while the device has an open connection. */
  connected: boolean;
  /** `custom` is the list that choosing Custom brings back: the last one, or the one a pairing offers. */
  permissions: Record<ControllerPermission, boolean> & { level: AccessLevel; custom: CapabilityId[] };
  /** The shell that this device granted it. Only the person at this device turns it on. */
  shell: ShellState;
  /** The files that this device shared with it, or `null` while they are off. Only the person at this device turns them on. */
  files: FilesGrant | null;
};
/** `~/.ssh/authorized_keys` changed while a device had a shell on this one. It stays until dismissed. */
export type KeysWarning = { id: number; peer: string; name: string; time: number };
/** One request or event in the log of remote access. `request` is a command name, never its arguments. */
export type RemoteLogEntry = {
  time: number;
  peer: string | null;
  name: string | null;
  request: string;
  /** `ok` or an error code. */
  outcome: string;
  /** How many times the same request was refused in the minute that began at `time`. Missing for one. */
  count?: number;
  /** For a file event: the path inside the shared folder, never the contents. */
  detail?: string;
  /** For a file event: the size in bytes. */
  size?: number;
};
/** `day` counts from 0 on Sunday. `time` is a time of day as `HH:MM` on the clock of the device that runs the action. `at` is in seconds since the Unix epoch. */
export type ActionSchedule =
  | { kind: "once"; at: number }
  | { kind: "daily"; time: string }
  | { kind: "weekly"; day: number; time: string };
/** A command saved on a device. Times are in seconds since the Unix epoch. */
export type SavedAction = {
  id: string;
  name: string;
  /** A line for people under the name. A remote device reads it too, because it is not the command. */
  description?: string | null;
  /** Only the device that holds the action gets its command. */
  command?: string;
  timeoutSeconds: number;
  schedule: ActionSchedule | null;
  notifyOnFailure: boolean;
  /** On the device itself: `local` or the id of a device that set the schedule. On another device: `local`, `you` or `other`. */
  scheduledBy: string | null;
  /** The name of the device that set the schedule, known on the device itself. */
  scheduledByName: string | null;
  lastRun: { start: number; end: number; exitCode: number | null; timedOut: boolean; ok: boolean } | null;
  nextRun: number | null;
  /** True while a run of this action is going. */
  busy: boolean;
};
export type ActionRunState = "running" | "finished" | "stopped" | "timedOut" | "failed";
export type ActionRun = { state: ActionRunState; exitCode: number | null; seconds: number; output: string; truncated: boolean };
export type ActionDraft = { name: string; description: string; command: string; timeoutSeconds: number };
export type RemoteTool = { id: ToolId; running: boolean };
/** An application of another device. `bundleId` names it, and `version` is part of the name of its cached icon. */
export type RemoteApp = { bundleId: string; name: string; version: string; open: boolean };
export type RemoteDevice = {
  id: string;
  name: string;
  kind: DeviceKind;
  /** The address that pairing found. The account is the one the other device named. */
  user: string;
  host: string;
  port: number;
  /** Unix seconds when the pairing ended. */
  added: number;
  /** `null` until the first reachability check ends. */
  online: boolean | null;
  /** Why a device that is there does not let this Mac in: it removed this Mac, or its remote access is off. */
  refusal?: "denied" | "remoteOff" | null;
  tools: RemoteTool[];
  /** The bundle identifiers of the apps the user chose to see first. The view reads the list itself. */
  apps: { pinned: string[] };
  /** What this Mac keeps back from the device as its hub. It shares the rest of what is on. */
  share: HubShare;
  /** Idle standby connections that wait on the device now. More than zero means the device can use what is shared. */
  shareChannels: number;
  /** The services shared with the device now: what is on here, less what is kept back. Zero when nothing is on. */
  shareServices: number;
  /** What this Mac can bridge to the device from the other devices it controls, kept back or not. */
  shareBridged?: BridgeChoice[];
};
/**
 * A service that this Mac, as the hub, can bridge from another device it controls: its name (`via:<device>:<service>`),
 * that device's name, and the server's name, or none for its Pass-through. Names come from that device, so they are text.
 */
export type BridgeChoice = { name: string; device: string; title: string | null; icon: string };
/**
 * What the hub keeps back from a controlled device. Everything that is on at the hub goes to every device it controls,
 * except these. An empty object keeps nothing back. A provider server added later is shared. `noBridged` holds the names
 * of services it bridges from other devices it controls.
 */
export type HubShare = { noPassThrough?: boolean; noProviders?: string[]; noBridged?: string[] };
/** How this device lets others in over SSH. `macosMajor` is the major version of macOS. */
export type RemoteAccess = {
  remoteLogin: "off" | "on";
  passwordLogin: "blocked" | "allowed" | "unknown";
  /** `null` when the system gave no answer. */
  userAllowed: boolean | null;
  managedFile: boolean;
  /** True while that file holds the text of this version. An older text is updated with the same prompt. */
  managedCurrent: boolean;
  /** True when every check passed: passwords off, our file current and valid, and the pinned algorithms available. */
  sshProtected: boolean;
  macosMajor: number | null;
};
/** The state of Screen Sharing on a device. `userAllowed` is `null` when the system gave no answer. */
export type ScreenSharing = { on: boolean; userAllowed: boolean | null };
/** Whether this device lets another one pair with it. `expires` is Unix seconds. */
export type PairingState = { open: boolean; expires: number | null; attemptsLeft: number };
/** What this device shows while it waits for another one to pair. `account` is the name the other device types. */
export type OpenedPairing = { code: string; account: string; expires: number };
/** A device that announced an SSH server on this network. */
export type DiscoveredDevice = {
  name: string; host: string; port: number;
  /** What its open pairing window announced on this network. It is a hint: the code is still needed to pair. */
  pairing: { account: string; id: string } | null;
};
export type PairingPermissions = { level: AccessLevel; screen: boolean };
export type ShareCounts = { passThrough: number; providers: Record<string, number> };
export type DevicesOverview = {
  thisDevice: {
    /** Empty when the system gives no name. */
    name: string;
    kind: DeviceKind;
    remoteAccess: RemoteAccess;
    pairing: PairingState;
    /** The user name on this device, as a first guess for the account on another one. */
    account: string | null;
    /** The home folder of this user, shown where the person shares it. */
    home: string | null;
    controllers: Controller[];
    /** What a level can grant, in the order and the modules of the capability window. */
    capabilities: DeclaredCapability[];
    /** The level a pairing window offers first. */
    pairingLevel: AccessLevel;
    /** Whether this device can receive requests, and an error code when it cannot. */
    socket: { listening: boolean; error: string | null };
    warnings: KeysWarning[];
  };
  devices: RemoteDevice[];
  /** The devices forgotten while out of reach, which this Mac still asks to take its key out. */
  leaving: { id: string; name: string; kind: DeviceKind }[];
  /** How many of `devices` get each service of this Mac while it is on: those that do not keep it back. */
  shared: ShareCounts;
};

export const defaults: Preferences = {
  language: "system",
  theme: "system",
  activityRun: { mode: "timer", seconds: 900, pid: null },
  schedule: { enabled: false, start: "09:00", end: "17:00" },
  quickStart: { activity: false, caffeinate: false, proxy: false, meetings: false },
  startToolsOnLaunch: false,
  hideWhileSharing: true,
  lidAwake: "sleep",
  activityAwake: "charger",
  pinned: [],
  lastUsed: { activity: null, caffeinate: null, proxy: null, meetings: null },
  seenVersion: null,
  providers: [],
  notifications: { mode: "system", sound: true, soundName: "pop" },
  caffeinate: {
    mode: "untilStopped",
    flags: { i: false, d: false, m: false, s: true, u: false },
    seconds: 1800,
    pid: null,
  },
  meetings: {
    onStart: "ask",
    floatingMode: "both",
    liveSummarySeconds: 600,
    sharedScreens: true,
    proposeNames: true,
    summaryLanguage: "asSpoken",
    summaryInstructions: null,
    spokenLanguage: "auto",
    spokenPair: ["es", "en"],
    format: { engine: { kind: "local" }, effort: null },
    summary: { engine: { kind: "local" }, effort: null },
    fallbackLocal: false,
    output: { kind: "direct" },
    hideOnCapture: true,
    requireTouchId: true,
    relock: "idle10",
    keepTranscripts: "always",
    // The browser preview records at once; `?first-use` shows the first-use steps.
    firstUseDone: !new URLSearchParams(location.search).has("first-use"),
  },
  proxy: {
    role: "client",
    port: 8899,
    remotePower: true,
    apps: builtInClients.map(({ id, name, icon }) => ({
      id, name, icon, command: null, quickStart: false, route: { kind: "plan" }, models: noClientModels,
    })),
  },
};

export const offStatus: Status = {
  mode: "off",
  supported: false,
  secondsLeft: null,
  elapsedSeconds: null,
  error: null,
};

export type RunningProcess = { pid: number; name: string };

type PreviewSession = {
  started: number;
  duration: number | null;
  caffeinate?: CaffeinateSettings;
};
const native = isTauri();
const previewQuery = new URLSearchParams(location.search);
/** The sample device has not been asked for the microphone with `?first-use`. */
let previewMicrophone: MeetingsState["microphone"] = previewQuery.has("first-use") ? "notAsked" : "allowed";
/** The launches a preview shows as lost after a restart, until Reopen. */
let previewLost: LostLaunch[] = previewQuery.get("lost") === "port"
  ? [{ client: "claude-app", reason: "restartPortTaken", reopen: true }]
  : previewQuery.get("lost") === "key" ? [{ client: "claude-code", reason: "restartKeyEnded", reopen: false }] : [];
let previewUpdate: UpdateStatus = { version: null, checked: null };
const macApp = native && navigator.userAgent.includes("Macintosh");
const previewKey = "lazy-worker-preview-preferences";
const previewSessions = new Map<ToolId, PreviewSession>();
const previewErrors = new Map<ToolId, string>();

function loadPreviewPreferences(): Preferences {
  const stored = localStorage.getItem(previewKey);
  if (!stored) return defaults;
  const saved = JSON.parse(stored) as Omit<Partial<Preferences>, "caffeinate"> & {
    duration?: "minutes15" | "minutes30" | "hour" | "untilStopped";
    caffeinate?: Omit<Partial<CaffeinateSettings>, "mode"> & { mode?: CaffeinateSettings["mode"] | "command" };
  };
  const { mode, flags, seconds, pid } = saved.caffeinate ?? {};
  // A preview saved before the route keeps what it chose, as the native migration does. The typed Pass-through
  // address is gone, so a route through it leaves from this Mac.
  type OldApp = Omit<ProxyApp, "route"> & {
    route?: ClientRoute | { kind: "passThrough" }; connection?: "direct" | "proxy"; provider?: string | null; variant?: "app" | "code";
  };
  const routeOf = ({ route, provider }: OldApp): ClientRoute => route && route.kind !== "passThrough" ? route
    : provider && !route ? { kind: "provider", server: provider } : { kind: "plan" };
  // The address list and the typed server address of before are gone.
  const { allowed: _allowed, server: _server, ...savedProxy } = (saved.proxy ?? {}) as Partial<ProxySettings> & { allowed?: unknown; server?: unknown };
  // A preview saved before Run for moves its duration and schedule as the native migration does.
  const { duration, ...current } = saved;
  const oldSeconds = { minutes15: 900, minutes30: 1800, hour: 3600, untilStopped: 900 };
  const activityRun: RunFor = saved.activityRun ?? (duration
    ? { mode: duration === "untilStopped" ? "untilStopped" : "timer", seconds: oldSeconds[duration], pid: null }
    : defaults.activityRun);
  if (!saved.activityRun && saved.schedule?.enabled) activityRun.mode = "schedule";
  return {
    ...defaults,
    ...current,
    activityRun,
    quickStart: { ...defaults.quickStart, ...saved.quickStart },
    lastUsed: { ...defaults.lastUsed, ...saved.lastUsed },
    notifications: { ...defaults.notifications, ...saved.notifications },
    meetings: { ...defaults.meetings, ...saved.meetings },
    proxy: {
      ...defaults.proxy,
      ...savedProxy,
      // A built-in Claude or Codex becomes the client of its saved form, as the native migration does, and the other
      // form starts from its defaults.
      apps: arrangeClients(((saved.proxy?.apps ?? defaults.proxy.apps) as OldApp[]).map((old: OldApp): ProxyApp => {
        const { connection, provider, variant, ...app } = old;
        const id = app.id === "claude" || app.id === "codex" ? `${app.id}-${variant ?? "app"}` : app.id;
        return { ...app, id, route: routeOf(old), models: { ...noClientModels, ...app.models } };
      })),
    },
    caffeinate: {
      mode: !mode || mode === "command" ? defaults.caffeinate.mode : mode,
      flags: { ...defaults.caffeinate.flags, ...flags },
      seconds: seconds ?? defaults.caffeinate.seconds,
      pid: pid ?? null,
    },
  };
}

/** The built-in tools first, in their order, then the tools of the user's own, as `arrange_built_ins` keeps them. */
function arrangeClients(apps: ProxyApp[]): ProxyApp[] {
  const own = builtInClients.map(({ id, name, icon }) => {
    const saved = apps.find(app => app.id === id);
    return saved ? { ...saved, name, icon } : { ...defaults.proxy.apps.find(app => app.id === id)! };
  });
  return [...own, ...apps.filter(app => !builtInClient(app.id))];
}

function savePreviewPreferences(preferences: Preferences): void {
  localStorage.setItem(previewKey, JSON.stringify(preferences));
}

/** Every native call goes through the one `dispatch` command, which decides the access in Rust. */
/** The arguments of `call` for a request about the actions of this device (`target` is `null`) or of another one. */
function actionRequest(target: string | null, command: string, args: object): [string, object] {
  return target === null ? [command, args] : ["remoteCall", { id: target, request: { command, args } }];
}

function call<T>(command: string, args?: object): Promise<T> {
  return invoke<T>("dispatch", { request: { command, args } }).then(
    value => {
      if (remoteId !== null) reportLink(undefined);
      return value;
    },
    (error: unknown) => {
      // In a window that controls a device, a failed link is a state of the window and not of the request.
      if (remoteId !== null && isLinkError(error)) reportLink(error);
      throw error;
    },
  );
}

/** The templates of `src-tauri/src/providers/templates.rs`, for the browser preview. */
/** A long list in the shape OpenRouter answers on each side, to try the model search in a preview. */
function previewOpenRouter(): { anthropic: string[]; responses: string[] } {
  const makers = ["anthropic", "openai", "google", "meta-llama", "mistralai", "qwen", "deepseek", "x-ai", "upstage", "xiaomi", "moonshotai", "z-ai"];
  const kinds = ["mini", "flash", "pro", "max", "turbo", "coder", "vision", "instruct", "chat", "reasoner"];
  const responses: string[] = [];
  for (const maker of makers) for (const [index, kind] of kinds.entries()) {
    for (const version of ["3", "4.5"]) responses.push(`${maker}/${maker.split("-")[0]}-${version}-${kind}${index % 3 === 0 ? "-preview" : ""}`);
  }
  return { anthropic: responses.map((id, index) => `anthropic/${id}${index % 4 === 0 ? "[1m]" : ""}`), responses };
}
const previewTemplates: ProviderTemplate[] = (() => {
  const none = { opus: "", sonnet: "", haiku: "", codex: "" };
  const entry = (
    id: string, name: string, icon: string, anthropicUrl: string | null, responsesUrl: string | null,
    rest: Partial<ProviderTemplate> = {},
  ): ProviderTemplate => ({
    id, name, icon, anthropicUrl, responsesUrl, models: none, modelList: [], needsKey: true, workspace: false, keyHeader: "bearer",
    extraEnv: [], family: null, plan: null, ...rest,
  });
  const aliyun = "ap-southeast-1.maas.aliyuncs.com";
  return [
    entry("gemini", "Gemini", "googlegemini", null, "https://generativelanguage.googleapis.com/v1beta/openai", {
      modelList: ["gemini-3.8-flash", "gemini-3.6-flash", "gemini-3.5-flash-lite", "gemini-3.1-pro-preview"],
    }),
    entry("anthropic", "Anthropic", "claude", "https://api.anthropic.com", null, {
      models: { opus: "claude-opus-5-5", sonnet: "claude-sonnet-5-5", haiku: "claude-haiku-5-5", codex: "" },
      modelList: ["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"], keyHeader: "xApiKey",
    }),
    entry("openai", "OpenAI", "openai", null, "https://api.openai.com/v1", {
      models: { ...none, codex: "gpt-6.2-sol" }, modelList: ["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"],
    }),
    entry("kimi", "Kimi", "kimi", "https://api.moonshot.ai/anthropic", "https://api.moonshot.ai/v1", {
      models: { opus: "kimi-k3[1m]", sonnet: "kimi-k3[1m]", haiku: "kimi-k3[1m]", codex: "kimi-k3.1-pro" },
      modelList: ["kimi-k3", "kimi-k3.1-pro", "kimi-k3.1-pro-highspeed"],
      extraEnv: [
        ["ANTHROPIC_DEFAULT_FABLE_MODEL", "kimi-k3[1m]"], ["CLAUDE_CODE_SUBAGENT_MODEL", "kimi-k3[1m]"],
        ["CLAUDE_CODE_AUTO_COMPACT_WINDOW", "1000000"], ["CLAUDE_CODE_EFFORT_LEVEL", "max"],
      ],
    }),
    entry("glm", "GLM", "bot", "https://api.z.ai/api/anthropic", "https://api.z.ai/api/v1", {
      models: { opus: "glm-5.4[1m]", sonnet: "glm-5.4[1m]", haiku: "glm-5.3-flash[1m]", codex: "glm-5.4" }, modelList: ["glm-5.4", "glm-5.3-flash"],
      extraEnv: [
        ["CLAUDE_CODE_AUTO_COMPACT_WINDOW", "1000000"], ["CLAUDE_CODE_MAX_CONTEXT_TOKENS", "1000000"], ["API_TIMEOUT_MS", "3000000"],
        ["DISABLE_TELEMETRY", "1"], ["CLAUDE_CODE_SIMPLE_SYSTEM_PROMPT", "0"],
      ],
    }),
    entry("deepseek", "DeepSeek", "deepseek", "https://api.deepseek.com/anthropic", "https://api.deepseek.com", {
      models: { opus: "deepseek-flash[1m]", sonnet: "deepseek-flash[1m]", haiku: "deepseek-flash", codex: "deepseek-flash" },
      modelList: ["deepseek-flash", "deepseek-v4-pro"],
      extraEnv: [["CLAUDE_CODE_SUBAGENT_MODEL", "deepseek-flash"], ["CLAUDE_CODE_EFFORT_LEVEL", "max"], ["CLAUDE_CODE_AUTO_COMPACT_WINDOW", "786432"]],
    }),
    entry("qwen-token-plan", "Qwen (Token Plan)", "qwen", `https://token-plan.${aliyun}/apps/anthropic`,
      `https://token-plan.${aliyun}/compatible-mode/v1`, {
        models: { opus: "qwen4-max", sonnet: "qwen3.8-flash", haiku: "qwen3.6-flash", codex: "auto" },
        modelList: [
          "auto", "qwen4-max", "qwen3.8-max", "qwen3.8-flash", "qwen3.7-max", "qwen3.7-plus", "qwen3.6-flash", "glm-5.3", "glm-5.2",
          "deepseek-v4.1-flash", "deepseek-v4.1-flash-1017", "deepseek-v4-pro", "deepseek-v4-pro-0813", "deepseek-v4-flash-0731",
        ],
        extraEnv: [["CLAUDE_CODE_SUBAGENT_MODEL", "auto"], ["CLAUDE_CODE_MAX_CONTEXT_TOKENS", "983616"]],
        family: "Qwen", plan: "Token Plan",
      }),
    entry("qwen-pay-as-you-go", "Qwen (Pay-as-you-go)", "qwen", `https://{workspace}.${aliyun}/apps/anthropic`,
      `https://{workspace}.${aliyun}/compatible-mode/v1`, {
        models: { opus: "qwen3.7-max", sonnet: "qwen3.7-max", haiku: "qwen3.6-flash", codex: "qwen3.7-max" },
        modelList: ["qwen3.8-max", "qwen3.7-max", "qwen3.6-flash", "deepseek-v4-pro", "glm-5.2"],
        extraEnv: [["CLAUDE_CODE_SUBAGENT_MODEL", "qwen3.7-max"]], workspace: true, family: "Qwen", plan: "Pay-as-you-go",
      }),
    entry("qwen-coding-plan", "Qwen (Coding Plan)", "qwen", "https://coding-intl.dashscope.aliyuncs.com/apps/anthropic", null, {
      models: { opus: "qwen3.7-plus", sonnet: "qwen3.7-plus", haiku: "qwen3.7-plus", codex: "" }, modelList: ["qwen3.7-plus"],
      extraEnv: [["CLAUDE_CODE_SUBAGENT_MODEL", "qwen3.7-plus"]], family: "Qwen", plan: "Coding Plan",
    }),
    entry("minimax", "MiniMax", "minimax", "https://api.minimax.io/anthropic", "https://api.minimax.io/v1", {
      models: { opus: "MiniMax-M3.1-Flash[1m]", sonnet: "MiniMax-M3.1-Flash[1m]", haiku: "MiniMax-M3.1-Flash[1m]", codex: "MiniMax-M3.1-Flash" },
      modelList: ["MiniMax-M3.1-Flash", "MiniMax-M3"],
      extraEnv: [["CLAUDE_CODE_AUTO_COMPACT_WINDOW", "524288"], ["CLAUDE_CODE_EFFORT_LEVEL", "max"]],
    }),
    entry("openrouter", "OpenRouter", "openrouter", "https://openrouter.ai/api", "https://openrouter.ai/api/v1", {
      models: {
        opus: "~anthropic/claude-opus-latest[1m]", sonnet: "~anthropic/claude-sonnet-latest[1m]", haiku: "~anthropic/claude-haiku-latest",
        codex: "~openai/gpt-sol-latest",
      },
      extraEnv: [
        ["ANTHROPIC_DEFAULT_FABLE_MODEL", "~anthropic/claude-fable-latest[1m]"],
        ["CLAUDE_CODE_SUBAGENT_MODEL", "~anthropic/claude-opus-latest[1m]"],
      ],
    }),
    entry("ollama", "Ollama", "ollama", "http://127.0.0.1:11434", "http://127.0.0.1:11434/v1", {
      models: { ...none, codex: "gpt-oss:120b" }, needsKey: false,
    }),
    entry("lmstudio", "LM Studio", "lmstudio", "http://127.0.0.1:1234", "http://127.0.0.1:1234/v1", {
      models: { ...none, codex: "openai/gpt-oss-20b" }, needsKey: false, extraEnv: [["CLAUDE_CODE_ATTRIBUTION_HEADER", "0"]],
    }),
    entry("vercel", "Vercel AI Gateway", "bot", "https://ai-gateway.vercel.sh/claude-code", "https://ai-gateway.vercel.sh/codex/v1", {
      models: { ...none, codex: "openai/gpt-6-astra" }, extraEnv: [["CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY", "1"]],
    }),
    entry("other", "Other", "server", null, null),
  ];
})();
/** The servers of a preview with a key, and the ones whose gateway runs. A change lasts until the page reloads. */
const previewProviderKeys = new Set<string>();
/** The provider servers that are on in a preview, with when each one started. */
const previewProvidersOn = new Map<string, number>();
/** `?session-offset=<seconds>` makes every running time of a preview that much longer, to check long times. */
const previewSessionOffset = Number(previewQuery.get("session-offset")) || 0;
// `?server-samples` gives this Mac an OpenRouter server that runs and an Ollama server that is off.
if (previewQuery.has("server-samples") && loadPreviewPreferences().providers.length === 0) {
  const sample = (id: string, template: string, name: string, base: string, port: number, models: ProviderModels): ProviderServer => ({
    id, template, name, icon: template, anthropicUrl: base, responsesUrl: `${base}/v1`, models, port, quickStart: false,
    keyHeader: "bearer", extraHeaders: [], extraEnv: [],
  });
  savePreview(current => ({
    ...current,
    providers: [
      sample("p-openrouter", "openrouter", "OpenRouter", "https://openrouter.ai/api", 8900, {
        opus: "~anthropic/claude-opus-latest[1m]", sonnet: "~anthropic/claude-sonnet-latest[1m]", haiku: "~anthropic/claude-haiku-latest",
        codex: "~openai/gpt-sol-latest", codexReview: null, codexSubagent: null,
      }),
      sample("p-ollama", "ollama", "Ollama", "http://127.0.0.1:11434", 8901, {
        opus: "", sonnet: "", haiku: "", codex: "gpt-oss:120b", codexReview: null, codexSubagent: null,
      }),
    ],
  }));
}
if (previewQuery.has("server-samples")) {
  previewProviderKeys.add("p-openrouter");
  previewProvidersOn.set("p-openrouter", performance.now());
}
function previewProviderStatuses(): ProviderStatus[] {
  return loadPreviewPreferences().providers.map(server => {
    const started = previewProvidersOn.get(server.id);
    const on = started !== undefined;
    const elapsedSeconds = on ? Math.floor((performance.now() - started) / 1000) + previewSessionOffset : null;
    return { id: server.id, on, port: on ? server.port : null, sessions: 0, error: null, elapsedSeconds };
  });
}

/** A preview keeps a saved setting in local storage. Caffeinate and the lid choice have their own calls. */
function savePreview(change: (current: Preferences) => Preferences): void {
  savePreviewPreferences(change(loadPreviewPreferences()));
}

function previewStatus(id: ToolId): Status {
  const session = previewSessions.get(id);
  const error = previewErrors.get(id) ?? null;
  if (session) {
    const elapsed = (performance.now() - session.started) / 1000;
    if (session.duration === null || elapsed < session.duration) {
      return {
        mode: "manual",
        supported: previewSupports(id),
        elapsedSeconds: Math.floor(elapsed) + previewSessionOffset,
        secondsLeft: session.duration === null ? null : Math.ceil(session.duration - elapsed),
        error,
      };
    }
    previewSessions.delete(id);
  }
  return { ...offStatus, supported: previewSupports(id), error };
}

/** Whether the preview made a recovery phrase. It lasts until the page reloads. */
let previewRecovery = false;
/** When the preview started a recording, if one runs. It lasts until the page reloads. */
let previewRecording: number | undefined;
/** The plans of a sample device: ChatGPT signs in four seconds after the code shows, and Copilot needs the app that is not registered. */
const previewPlans = { chatgpt: previewQuery.get("meetings") === "chatgpt", copilot: false };
let previewFlow: { plan: MeetingPlan; startedAt: number } | undefined;
/** The sample models: `?meetings=models-ready` has them all. A download of the sample takes 2 s (3 s for Gemma) and can be paused, cancelled and deleted. */
type PreviewModel = { name: string; bytes: number; seconds: number; ready: boolean; moved: number; running: number | undefined };
const previewModelsReady = previewQuery.get("meetings") === "models-ready";
const previewModels: Record<MeetingModelKind, PreviewModel> = {
  transcription: { name: "Whisper large-v3 turbo", bytes: 1_624_555_275, seconds: 3, ready: true, moved: 0, running: undefined },
  voices: { name: "pyannote 3.0 · WeSpeaker ResNet34 · Silero VAD", bytes: 34_132_848, seconds: 1, ready: true, moved: 0, running: undefined },
  local: { name: "Gemma 4 E4B", bytes: 8_031_237_344, seconds: 8, ready: previewModelsReady, moved: 0, running: undefined },
  embedding: { name: "EmbeddingGemma 300M", bytes: 333_590_944, seconds: 2, ready: previewModelsReady, moved: 0, running: undefined },
  screens: { name: "Qwen3-VL 4B · YuNet", bytes: 3_000_000_000, seconds: 4, ready: previewModelsReady, moved: 0, running: undefined },
};
function previewModel(kind: MeetingModelKind): MeetingsModelState {
  const model = previewModels[kind];
  const { name, bytes } = model;
  if (model.running !== undefined) {
    const moved = Math.min(bytes, model.moved + Math.floor(bytes * (Date.now() - model.running) / (model.seconds * 1000)));
    if (moved >= bytes) { model.ready = true; model.moved = 0; model.running = undefined; }
    else return { name, status: "downloading", bytes, done: moved, disk: moved, error: null };
  }
  if (model.ready) return { name, status: "ready", bytes, done: bytes, disk: bytes, error: null };
  return { name, status: model.moved > 0 ? "paused" : "missing", bytes, done: model.moved, disk: model.moved, error: null };
}
function previewModelStop(kind: MeetingModelKind, keep: boolean): void {
  const model = previewModels[kind];
  const now = previewModel(kind);
  model.running = undefined;
  model.moved = keep && now.status !== "ready" ? now.done : 0;
}
/** The sample library of the preview, made on first use. `?meetings=locked` starts with the vault locked, `?meetings=empty` with no meeting. */
let previewMeetings: PreviewLibrary | undefined;
/** The voices that the sample device knows from earlier meetings. */
const previewKnownVoices = sampleKnownVoices.map(voice => ({ ...voice }));
/** The sample device's own voice and glossary, and when the sample reading began (it takes six seconds, not thirty). */
/** The sample reading takes this long (a real one takes 30 s). */
const PREVIEW_READING = 6;
const previewVoiceInputs: VoiceInput[] = [{ id: "built-in", name: "MacBook Pro Microphone" }, { id: "usb", name: "USB headset" }, { id: "desk", name: "Desk speakerphone" }];
const previewMyVoice: { enrolled: boolean; open: boolean; device: string | null; started: number | undefined; recording: number | undefined; error: string | null; gone: boolean } = {
  enrolled: false, open: false, device: null, started: undefined, recording: undefined, error: null, gone: false,
};
let previewGlossary: string[] = ["Kubernetes", "Laura Pérez"];
let previewKeyMissing = previewQuery.get("meetings") === "key-missing";
let previewLocked = previewQuery.get("meetings") === "locked" || previewKeyMissing;
const previewLibrary = (): PreviewLibrary => {
  if (!previewMeetings) {
    previewMeetings = new PreviewLibrary();
    if (previewQuery.get("meetings") === "empty") previewMeetings.meetings = [];
  }
  return previewMeetings;
};
const previewLibraryOpen = (): PreviewLibrary => {
  if (previewLocked) throw "meetingsLocked";
  return previewLibrary();
};
function previewPlanState(): MeetingsPlans {
  if (previewFlow && Date.now() - previewFlow.startedAt >= 4000) {
    previewPlans[previewFlow.plan] = true;
    previewFlow = undefined;
  }
  const flow: MeetingPlanFlow | null = previewFlow
    ? { plan: previewFlow.plan, userCode: previewFlow.plan === "chatgpt" ? "ABCD-1234" : "WXYZ-5678", url: previewFlow.plan === "chatgpt" ? "https://auth.openai.com/codex/device" : "https://github.com/login/device", failed: null, secondsLeft: 900 }
    : null;
  return { chatgpt: { signedIn: previewPlans.chatgpt, needsSetup: false }, copilot: { signedIn: false, needsSetup: true }, flow };
}

/** `?meetings=processor` or `?meetings=system-version` shows a device that cannot follow meetings. */
function previewMeetingReason(): MeetingsState["reason"] {
  const asked = previewQuery.get("meetings");
  return asked === "processor" ? "processor" : asked === "system-version" ? "systemVersion" : null;
}
function previewSupports(id: ToolId): boolean {
  return id !== "meetings" || previewMeetingReason() === null;
}

function previewStatuses(): Statuses {
  return {
    activity: previewStatus("activity"), caffeinate: previewStatus("caffeinate"), proxy: previewStatus("proxy"),
    meetings: previewStatus("meetings"),
  };
}

/** The check of `RunFor::validate`. */
function previewRunError({ mode, seconds, pid }: RunFor): string | null {
  if (mode === "timer" && (!Number.isInteger(seconds) || seconds < 1 || seconds > 4_294_967_295)) {
    return "runForInvalidDuration";
  }
  if (mode === "process" && (pid === null || !Number.isInteger(pid) || pid < 1 || pid > 2_147_483_647)) {
    return "runForInvalidPid";
  }
  return null;
}

function previewCaffeinateError(settings: CaffeinateSettings): string | null {
  if (!Object.values(settings.flags).some(Boolean)) return "caffeinateNoFlags";
  return previewRunError(settings);
}

/** The seconds a session of `run` lasts in a preview. A process runs until stopped there, and a schedule until its end. */
function previewRunSeconds(run: RunFor, schedule: Preferences["schedule"]): number | null {
  if (run.mode === "timer") return run.seconds;
  if (run.mode !== "schedule") return null;
  const [hours, minutes] = schedule.end.split(":").map(Number);
  const now = new Date();
  const end = new Date(now);
  end.setHours(hours, minutes, 0, 0);
  if (end <= now) end.setDate(end.getDate() + 1);
  return Math.round((end.getTime() - now.getTime()) / 1000);
}

function setPreviewActive(id: ToolId, active: boolean, preferences: Preferences): void {
  previewErrors.delete(id);
  if (!active) {
    previewSessions.delete(id);
    return;
  }
  if (previewStatus(id).mode !== "off" || !previewSupports(id)) return;

  const settings = id === "caffeinate" ? preferences.caffeinate : undefined;
  const error = settings ? previewCaffeinateError(settings) : id === "activity" ? previewRunError(preferences.activityRun) : null;
  if (error) {
    previewErrors.set(id, error);
    return;
  }
  const duration = settings
    ? previewRunSeconds(settings, preferences.schedule)
    : id === "activity" ? previewRunSeconds(preferences.activityRun, preferences.schedule) : null;
  previewSessions.set(id, { started: performance.now(), duration, caffeinate: settings });
  // The app records when a tool starts, as the native side does.
  savePreview(current => ({ ...current, lastUsed: { ...current.lastUsed, [id]: Date.now() } }));
}

function updatePreviewCaffeinateSession(settings: CaffeinateSettings): void {
  if (previewStatus("caffeinate").mode === "off") return;
  const session = previewSessions.get("caffeinate");
  if (!session?.caffeinate) return;

  const current = session.caffeinate;
  const flagsChanged = (Object.keys(settings.flags) as CaffeinateFlag[])
    .some(flag => current.flags[flag] !== settings.flags[flag]);
  const restart = current.mode !== settings.mode
    || (settings.mode === "process" && current.pid !== settings.pid)
    || (settings.mode === "timer" && (current.seconds !== settings.seconds || flagsChanged));
  previewSessions.set("caffeinate", {
    started: restart ? performance.now() : session.started,
    duration: settings.mode === "timer" ? settings.seconds : null,
    caffeinate: settings,
  });
}

/** The controllers and the log of a preview. A change lasts until the page reloads. */
let previewControllers: Controller[] | undefined;
const previewPairing: PairingState = { open: false, expires: null, attemptsLeft: 0 };
/** The full shell that each controlled sample device granted this one. Only that device can turn it on, so a preview never changes it. */
function previewShellOf(id: string): ShellState {
  if (id !== "studio" || previewQuery.has("shell-off")) return null;
  const end = new Date();
  end.setHours(end.getHours() + 3, 0, 0, 0);
  return { until: previewQuery.has("shell-forever") ? "untilOff" : Math.floor(end.getTime() / 1000) };
}
/**
 * What each controlled sample device shares with this one. `?files-off`, `?files-ro` (read only), `?files-home` (the home folder), and `?files-disk` (the whole disk)
 * change what `studio` shares. Only that device can change it, so a preview never does.
 */
function previewShareOf(id: string): FileShare {
  if (id !== "studio" || previewQuery.has("files-off")) return { on: false };
  const scope: FilesScope = previewQuery.has("files-disk") ? "disk" : previewQuery.has("files-home") ? "home" : "folders";
  return {
    on: true, scope, mode: previewQuery.has("files-ro") ? "read" : "readWrite",
    until: previewQuery.has("files-forever") ? "untilOff" : Math.floor(Date.now() / 1000) + 2 * 3600,
    roots: previewShareRoots(scope),
  };
}
/** A sample device that has not shared files answers a file request as the real one does. */
function previewFilesGate(id: string, write: boolean): FileShare & { on: true } {
  if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
  previewGate("listFiles");
  const share = previewShareOf(id);
  if (!share.on || (write && share.mode !== "readWrite")) throw "notPermitted";
  return share;
}
/**
 * What the app reads when a grant is saved, so macOS asks its questions then. A preview waits as macOS would, and answers with a closed
 * Downloads and an iCloud Drive that no one answered. `?privacy-none` has nothing protected, and `?privacy-ok` has every place open.
 */
async function previewPrivacy(scope: FilesScope, folders: string[]): Promise<PrivacyCheck[]> {
  if (previewQuery.has("privacy-none")) return [];
  await new Promise(resolve => setTimeout(resolve, 1400));
  const all = previewQuery.has("privacy-ok");
  const home: PrivacyCheck[] = [
    { path: "~/Desktop", touch: "readable" }, { path: "~/Documents", touch: "readable" },
    { path: "~/Downloads", touch: all ? "readable" : "denied" }, { path: "~/Library/Mobile Documents", touch: all ? "readable" : "pending" },
  ];
  if (scope === "home") return home;
  if (scope === "disk") return [...home, { path: "/Volumes/Backup", touch: "readable" }];
  return folders.map(path => ({ path, touch: "readable" as const }));
}
/** The changes of the keys file that a preview shows with `?keys-warning`, until they are dismissed. */
let previewWarnings: KeysWarning[] | undefined;
function previewWarningList(): KeysWarning[] {
  previewWarnings ??= previewQuery.has("keys-warning")
    ? [{ id: 1, peer: "studio", name: "iMac del estudio", time: Math.floor(Date.now() / 1000) - 600 }] : [];
  return previewWarnings;
}
/** A preview shows a device pairing with this one with `?pair-in`, six seconds after the window opens. */
let previewPairingOpened = 0;
/** The window ends by itself, as on the device. */
function settlePreviewPairing(now: number): void {
  if (!previewPairing.open) return;
  if (previewQuery.has("pair-in") && now - previewPairingOpened >= 6) {
    previewControllerList().push({
      id: "mini", name: "Mac mini de la sala", kind: "desktop", lastAccess: null, connected: false,
      permissions: { level: previewPairingLevel(), screen: false, mailbox: false, shell: false, files: false, custom: ["tools", "awake", "passThrough", "providers", "hub"] }, shell: null, files: null,
    });
    Object.assign(previewPairing, { open: false, expires: null, attemptsLeft: 0 });
  } else if (previewPairing.expires !== null && previewPairing.expires <= now) {
    Object.assign(previewPairing, { open: false, expires: null, attemptsLeft: 0 });
  }
}
/** The mailbox of a preview: the frames of the design, with sample texts and files. */
const previewMailbox = new Map<string, MailboxItem[]>();
const mailboxListeners = new Set<(party: MailboxParty) => void>();
function mailboxKey(party: MailboxParty): string {
  return "device" in party ? `device:${party.device}` : `peer:${party.peer}`;
}
function previewMailboxItems(party: MailboxParty): MailboxItem[] {
  const key = mailboxKey(party);
  let items = previewMailbox.get(key);
  if (!items) {
    const now = Math.floor(Date.now() / 1000);
    const base = { text: null, name: null, size: 0, folder: false, error: null, read: true, done: 0, missing: false, place: null, secret: false, expiresAt: null };
    items = "device" in party
      ? [
        { ...base, id: "d1", at: now - 130, mine: true, text: "Here is the staging key note and the clips.", status: "delivered" },
        { ...base, id: "d2", at: now - 100, mine: true, name: "Clips.zip", size: 1_800_000_000, folder: true, status: "sending", done: 720_000_000 },
        { ...base, id: "d3", at: now - 90, mine: true, name: "report-q3.pdf", size: 4_200_000, status: "queued" },
        { ...base, id: "d4", at: now - 60, mine: false, text: "Got it, thanks", status: "received", read: false },
        { ...base, id: "d5", at: now - 10, mine: false, name: "screenshot.png", size: 320_000, status: "saved", read: false, place: "~/Downloads/Lazy Worker/iMac del estudio" },
        { ...base, id: "d6", at: now - 5, mine: true, text: "Are you there?", status: "failed", error: "mailboxOffline" },
      ]
      : [
        { ...base, id: "p1", at: now - 130, mine: false, text: "Here is the staging key note and the clips.", status: "received" },
        { ...base, id: "p2", at: now - 100, mine: false, name: "Clips.zip", size: 1_800_000_000, folder: true, status: "arriving", done: 720_000_000, read: false },
        { ...base, id: "p3", at: now - 90, mine: false, name: "report-q3.pdf", size: 4_200_000, status: "saved", read: false, place: "~/Downloads/Lazy Worker/MacBook Pro" },
        { ...base, id: "p4", at: now - 60, mine: true, text: "Got it, thanks", status: "delivered" },
        { ...base, id: "p5", at: now - 40, mine: true, name: "screenshot.png", size: 320_000, status: "waiting" },
        { ...base, id: "p6", at: now - 3 * 86400, mine: false, name: "old-notes.txt", size: 1_200, status: "saved", missing: true, place: "~/Downloads/Lazy Worker/MacBook Pro" },
        { ...base, id: "p7", at: now - 80, mine: false, secret: true, status: "received", read: false, expiresAt: now + 520 },
      ];
    if (previewQuery.has("mailbox-empty")) items = [];
    previewMailbox.set(key, items);
  }
  return items;
}
/** A preview shows a mailbox off there with `?mailbox-off`, and a device not reached with `?mailbox-away`. */
function previewMailboxCheck(party: MailboxParty): MailboxCheck | null {
  if (!("device" in party)) return null;
  const at = Math.floor(Date.now() / 1000) - 75;
  if (previewQuery.has("mailbox-off")) return { at, outcome: "off", reason: null };
  if (previewQuery.has("mailbox-away")) return { at, outcome: "unreachable", reason: "sshTimeout" };
  return { at, outcome: "allowed", reason: null };
}
function previewMailboxGranted(party: MailboxParty): boolean | null {
  return "device" in party ? previewMailboxCheck(party)?.outcome !== "off" : null;
}
function previewMailboxChanged(party: MailboxParty): void {
  for (const listener of mailboxListeners) listener(party);
}
/** Devices that a preview paired with, so the list shows them. */
const previewDeviceAdditions: RemoteDevice[] = [];
let previewOldChecked = false;
/** What this Mac shares with each sample device as its hub, and when it was last changed. A change lasts until the page reloads. */
const previewHubShares = new Map<string, HubShare>();
/** The copied lines of the browser preview. */
const previewCopies: ProxyCopy[] = [];
const previewHubSharedAt = new Map<string, number>();
/** A device whose share is on shows its connections as ready some seconds after the change. */
const previewHubReadyAfter = 1500;
function previewHubShareOf(id: string, online: boolean | null): Pick<RemoteDevice, "share" | "shareChannels" | "shareServices"> {
  const share = previewHubShares.get(id) ?? {};
  // The preview hub has its Pass-through on and its saved provider servers.
  const servers = loadPreviewPreferences().providers.filter(server => !share.noProviders?.includes(server.id)).length;
  const services = (share.noPassThrough ? 0 : 1) + servers;
  const ready = services > 0 && online === true && Date.now() - (previewHubSharedAt.get(id) ?? 0) > previewHubReadyAfter;
  return { share: { ...share, noProviders: [...share.noProviders ?? []] }, shareChannels: ready ? 2 : 0, shareServices: services };
}
/** The provider servers of sample devices whose gateway runs, by device and server id. A change lasts until the page reloads. */
const previewRemoteProvidersOn = new Set(["studio p-studio-kimi", "lab p-lab-openrouter"]);
let previewLog: RemoteLogEntry[] | undefined;

/** The registry of the browser preview, as `capabilities::registry` answers it. */
const previewCapabilities: DeclaredCapability[] = [
  { id: "tools", module: "tools" }, { id: "awake", module: "awake" }, { id: "passThrough", module: "ai" },
  { id: "providers", module: "ai" }, { id: "hub", module: "ai" }, { id: "applications", module: "applications" },
  { id: "actions", module: "actions" }, { id: "mailbox", module: "mailbox" }, { id: "meetings", module: "meetings" },
];
/** What the old Control permission gave, which a pairing window offers first, as `Level::pairing_default`. */
function previewPairingLevel(): AccessLevel {
  return { kind: "custom", capabilities: ["tools", "awake", "passThrough", "providers", "hub"] };
}

function sampleControllers(now: number): Controller[] {
  // `?stress` gives the first controller a 60-letter name and every permission, with a shell that ends today and files that last.
  // `?stress=far` ends both tomorrow, so their times show the date too.
  if (previewQuery.has("stress")) {
    const tomorrow = new Date();
    tomorrow.setHours(26, 0, 0, 0);
    const far = previewQuery.get("stress") === "far";
    return [{
      id: "studio", name: "Estación de trabajo del estudio de diseño del tercer piso 1B", kind: "desktop", lastAccess: now - 5 * 60, connected: true,
      permissions: { level: { kind: "full" }, screen: true, mailbox: true, shell: true, files: true, custom: ["tools", "awake", "passThrough", "providers", "hub"] },
      shell: { until: far ? Math.floor(tomorrow.getTime() / 1000) : now + 3600 },
      files: { scope: "folders", folders: ["~/Lazy Worker"], mode: "read", until: far ? Math.floor(tomorrow.getTime() / 1000) : "untilOff" },
    }];
  }
  const office: Controller = {
    id: "office", name: "MacBook Air de la oficina", kind: "laptop", lastAccess: now - 26 * 3600, connected: false,
    permissions: { level: previewPairingLevel(), screen: false, mailbox: false, shell: false, files: false, custom: ["tools", "awake", "passThrough", "providers", "hub"] }, shell: null, files: null,
  };
  // `?controllers=one` is one controller without Screen, so turning Screen Sharing on offers it by name.
  if (previewQuery.get("controllers") === "one") return [office];
  return [
    {
      id: "studio", name: "iMac del estudio", kind: "desktop", lastAccess: now - 5 * 60, connected: true,
      permissions: { level: { kind: "full" }, screen: true, mailbox: true, shell: false, files: false, custom: ["tools", "awake", "passThrough", "providers", "hub"] }, shell: null, files: null,
    },
    office,
    {
      id: "new", name: "Mac mini", kind: "desktop", lastAccess: null, connected: false,
      permissions: { level: { kind: "paired" }, screen: false, mailbox: true, shell: false, files: false, custom: ["tools", "awake", "passThrough", "providers", "hub"] }, shell: null, files: null,
    },
  ];
}

function previewEntries(now: number): RemoteLogEntry[] {
  const studio = { peer: "studio", name: "iMac del estudio" };
  const office = { peer: "office", name: "MacBook Air de la oficina" };
  return [
    { time: now - 20, ...studio, request: "getStatuses", outcome: "ok" },
    { time: now - 95, ...studio, request: "setToolActive", outcome: "ok" },
    { time: now - 240, ...office, request: "getDevices", outcome: "localOnly" },
    { time: now - 400, ...office, request: "setToolActive", outcome: "notPermitted", count: 7 },
    { time: now - 3 * 3600, ...office, request: "launchProxyApp", outcome: "notPermitted" },
    { time: now - 26 * 3600, ...office, request: "getPreferences", outcome: "ok" },
    { time: now - 2 * 86400, ...studio, request: "getStatuses", outcome: "ok" },
    { time: now - 130, ...studio, request: "fileUpload", outcome: "ok", detail: "Proyectos/lazy-worker/docs/informe.pdf", size: 8_000_000 },
    { time: now - 260, ...studio, request: "fileDelete", outcome: "ok", detail: "Lazy Worker/notas viejas.txt", size: 1_200 },
    { time: now - 900, ...studio, request: "fileDownload", outcome: "ok", detail: "Lazy Worker/Clips/demo.mp4", size: 18_400_000 },
    { time: now - 4 * 3600, ...office, request: "beginUpload", outcome: "notPermitted" },
    { time: now - 5 * 3600, ...studio, request: "filesGranted", outcome: "ok", detail: "folders readWrite" },
  ];
}

function previewControllerList(): Controller[] {
  previewControllers ??= sampleControllers(Math.floor(Date.now() / 1000));
  return previewControllers;
}

function previewLogList(): RemoteLogEntry[] {
  previewLog ??= previewEntries(Math.floor(Date.now() / 1000)).sort((a, b) => b.time - a.time);
  return previewLog;
}

/** A preview shows the remote access state with `?remote=off|password|keys|outdated|nouser`. The actions change it until the page reloads. */
const previewStates: Record<string, RemoteAccess> = {
  off: { remoteLogin: "off", passwordLogin: "unknown", userAllowed: null, managedFile: false, managedCurrent: false, sshProtected: false, macosMajor: 26 },
  password: { remoteLogin: "on", passwordLogin: "allowed", userAllowed: true, managedFile: false, managedCurrent: false, sshProtected: false, macosMajor: 26 },
  keys: { remoteLogin: "on", passwordLogin: "blocked", userAllowed: true, managedFile: true, managedCurrent: true, sshProtected: true, macosMajor: 26 },
  outdated: { remoteLogin: "on", passwordLogin: "blocked", userAllowed: true, managedFile: true, managedCurrent: false, sshProtected: false, macosMajor: 26 },
  nouser: { remoteLogin: "on", passwordLogin: "blocked", userAllowed: false, managedFile: true, managedCurrent: true, sshProtected: false, macosMajor: 26 },
};
const previewAccess: RemoteAccess = { ...(previewStates[previewQuery.get("remote") ?? ""] ?? previewStates.keys) };
/** `?macos=12` shows the guide of macOS 12, and `?remote-fails` makes turning on fail until the user does it in Sharing. */
if (previewQuery.has("macos")) previewAccess.macosMajor = Number(previewQuery.get("macos")) || 26;

/** A preview shows Screen Sharing on this device with `?screen=off|nouser`, and on the sample device with `?remote-screen=off|nouser|denied`. */
const previewScreen: ScreenSharing = {
  on: previewQuery.get("screen") !== "off", userAllowed: previewQuery.get("screen") === "nouser" ? false : true,
};
function previewRemoteScreen(): ScreenSharing {
  const mode = previewQuery.get("remote-screen");
  return { on: mode !== "off", userAllowed: mode === "nouser" ? false : true };
}

/**
 * The device this window controls, or `null` in the panel. A native window must be `remote-<id>` for the id in its address,
 * so a page of the panel cannot pose as one. A preview takes any name that is not an access state: `?remote=studio`.
 * `?lost` drops the link after a moment, `?mismatch` gives the device another version, and `?perm=none|control` limits it.
 */
const remoteParam = previewQuery.get("remote");
const remoteId: string | null = (() => {
  if (!remoteParam || remoteParam in previewStates) return null;
  if (!native) return remoteParam;
  return getCurrentWindow().label === `remote-${remoteParam}` && /^[0-9a-f]{32}$/.test(remoteParam) ? remoteParam : null;
})();
const linkListeners = new Set<(error: string | undefined) => void>();
let linkState: string | undefined;
function reportLink(error: string | undefined): void {
  if (error === linkState) return;
  linkState = error;
  linkListeners.forEach(listener => listener(error));
}
/** A preview link drops two and a half seconds after the window opens when the address has `?lost`. */
function previewLinkDown(): boolean {
  return previewQuery.has("lost") && performance.now() > 2500;
}
function previewPermissions(): Session["permissions"] {
  const level = previewQuery.get("perm");
  // `?no-apps` shows a device that has not allowed applications, and `?no-actions` one that has not allowed actions.
  const control = level !== "none";
  const applications = !previewQuery.has("no-apps");
  const actions = level !== "none" && level !== "control" && !previewQuery.has("no-actions");
  const capabilities: CapabilityId[] = [
    ...(control ? ["tools", "awake", "passThrough", "providers", "hub"] as const : []),
    ...(applications ? ["applications"] as const : []), ...(actions ? ["actions"] as const : []), "mailbox",
  ];
  // `?no-screen` shows a device that has not allowed its screen.
  return { control, applications, actions, screen: level !== "none" && !previewQuery.has("no-screen"), capabilities };
}
/** What a window that controls a device finds out before a call, as the device would answer it. */
function previewGate(command: string, args?: { tool?: string; active?: boolean; enabled?: boolean; include?: boolean }): void {
  if (remoteId === null) return;
  if (previewLinkDown()) {
    reportLink("sshUnreachable");
    throw "sshUnreachable";
  }
  reportLink(undefined);
  const reason = refusal(command, args, previewPermissions());
  if (reason) throw reason;
}
/** The tools that a preview shows on another device. A change lasts until the page reloads. */
const previewRemoteRunning = new Map<string, Set<ToolId>>();

/** The applications of the sample device. A preview has real icons for three of them. */
const previewApps: { bundleId: string; name: string; version: string; icon?: string }[] = [
  ["com.apple.Safari", "Safari", "17.4", safariIcon], ["com.apple.Notes", "Notes", "4.11", notesIcon],
  ["com.anthropic.claudefordesktop", "Claude", "0.9.2", claudeIcon], ["com.apple.Maps", "Maps", "3.0"],
  ["com.apple.mail", "Mail", "16.0"], ["com.apple.iCal", "Calendar", "14.0"], ["com.apple.Photos", "Photos", "9.0"],
  ["com.apple.Music", "Music", "1.4"], ["com.apple.TV", "TV", "1.4"], ["com.apple.podcasts", "Podcasts", "1.1"],
  ["com.apple.reminders", "Reminders", "7.0"], ["com.apple.freeform", "Freeform", "2.0"],
  ["com.apple.Preview", "Preview", "11.0"], ["com.apple.TextEdit", "TextEdit", "1.19"],
  ["com.apple.calculator", "Calculator", "11.0"], ["com.apple.systempreferences", "System Settings", "15.0"],
  ["com.apple.Terminal", "Terminal", "2.14"], ["com.apple.ActivityMonitor", "Activity Monitor", "10.14"],
  ["com.apple.finder", "Finder", "15.0"], ["com.apple.dt.Xcode", "Xcode", "16.1"],
  ["com.microsoft.VSCode", "Visual Studio Code with an extremely long name that has to wrap", "1.95"],
  ["org.mozilla.firefox", "Firefox", "132.0"], ["com.spotify.client", "Spotify", "1.2"],
  ["com.tinyspeck.slackmacgap", "Slack", "4.40"], ["us.zoom.xos", "zoom.us", "6.2"],
  ["com.figma.Desktop", "Figma", "124.0"], ["com.docker.docker", "Docker", "4.35"],
  ["com.rendis.lazyworker", "Lazy Worker", previewVersion],
].map(([bundleId, name, version, icon]) => ({ bundleId, name, version, icon }));
const previewOpen = new Set(["com.apple.Safari", "com.apple.finder", "com.anthropic.claudefordesktop"]);
const previewPinned = ["com.apple.Safari", "com.apple.Notes", "com.anthropic.claudefordesktop"];


/** The next time of a schedule on the clock of this browser, in seconds, as the device would say it. */
function previewNextRun(schedule: ActionSchedule | null): number | null {
  if (!schedule) return null;
  if (schedule.kind === "once") return schedule.at;
  const [hours, minutes] = schedule.time.split(":").map(Number);
  const next = new Date();
  next.setHours(hours, minutes, 0, 0);
  for (let guard = 0; guard < 9; guard++) {
    if (next.getTime() > Date.now() && (schedule.kind === "daily" || next.getDay() === schedule.day)) break;
    next.setDate(next.getDate() + 1);
  }
  return Math.floor(next.getTime() / 1000);
}

/** The actions of the sample devices. A change lasts until the page reloads. `this` is the device of the panel. */
const previewActionLists = new Map<string, SavedAction[]>();
function previewActions(id: string): SavedAction[] {
  let list = previewActionLists.get(id);
  if (!list) {
    const now = Math.floor(Date.now() / 1000);
    const action = (fields: Partial<SavedAction> & Pick<SavedAction, "id" | "name">): SavedAction => ({
      timeoutSeconds: 300, schedule: null, notifyOnFailure: false, scheduledBy: null, scheduledByName: null,
      lastRun: null, nextRun: null, busy: false, ...fields,
    });
    const daily: ActionSchedule = { kind: "daily", time: "02:00" };
    if (id === "this") {
      list = [
        action({
          id: "xcode", name: "Clear the Xcode cache", description: "Frees disk space before a big build", command: "rm -rf ~/Library/Developer/Xcode/DerivedData/*",
          schedule: { kind: "weekly", day: 1, time: "09:00" }, scheduledBy: "studio", scheduledByName: "iMac del estudio",
          notifyOnFailure: true, nextRun: previewNextRun({ kind: "weekly", day: 1, time: "09:00" }),
          lastRun: { start: now - 2 * 86400 - 3, end: now - 2 * 86400, exitCode: 1, timedOut: false, ok: false },
        }),
        action({ id: "downloads", name: "Clean downloads", description: "Deletes files older than 30 days from Downloads", command: "find ~/Downloads -mtime +30 -delete" }),
      ];
    } else {
      list = [
        action({
          id: "backup", name: "Backup", description: "Copies the work folder to the backup disk", schedule: daily, scheduledBy: "you", nextRun: previewNextRun(daily),
          lastRun: { start: now - 8 * 3600 - 12, end: now - 8 * 3600, exitCode: 0, timedOut: false, ok: true },
        }),
        action({ id: "docker", name: "Restart Docker" }),
        action({ id: "fails", name: "Check the disk" }),
      ];
    }
    previewActionLists.set(id, list);
  }
  return list;
}

/** A sample run. `backup` prints for about three seconds, `fails` ends with an error, and any other one is quick. */
type PreviewRun = { device: string; action: SavedAction; started: number; stopped: number | null };
const previewRuns = new Map<string, PreviewRun>();
const previewLines: Record<string, string[]> = {
  backup: ["sending incremental file list", "Documentos/plan.pdf", "Documentos/fotos/", "Documentos/fotos/ana.jpg", "sent 48.2M bytes  received 1.1K bytes", "total size is 3.4G"],
  fails: ["Checking the disk…", "error: the disk is not ready (code 2)"],
};
function previewRunView(run: PreviewRun): ActionRun {
  const duration = run.action.id === "backup" ? 3000 : run.action.id === "fails" ? 1500 : 600;
  const end = run.stopped ?? run.started + duration;
  const elapsed = Math.min(Date.now(), end) - run.started;
  const lines = previewLines[run.action.id] ?? ["Done."];
  const shown = run.stopped === null && Date.now() >= end ? lines.length : Math.min(lines.length, Math.ceil(lines.length * elapsed / duration));
  const running = run.stopped === null && Date.now() < end;
  return {
    state: running ? "running" : run.stopped !== null ? "stopped" : "finished",
    exitCode: running || run.stopped !== null ? null : run.action.id === "fails" ? 2 : 0,
    seconds: Math.floor(elapsed / 1000), output: lines.slice(0, shown).map(line => `${line}\n`).join(""), truncated: false,
  };
}
/** Settles the sample runs that ended, so the action shows its last run. */
function settlePreviewRuns(): void {
  for (const run of previewRuns.values()) {
    const view = previewRunView(run);
    run.action.busy = view.state === "running";
    if (view.state === "running" || run.action.lastRun?.start === Math.floor(run.started / 1000)) continue;
    const start = Math.floor(run.started / 1000);
    run.action.lastRun = {
      start, end: start + view.seconds, exitCode: view.exitCode, timedOut: false, ok: view.state === "finished" && view.exitCode === 0,
    };
  }
}
function previewTarget(target: string | null): string {
  if (target !== null && !previewDevices().devices.some(device => device.id === target)) throw "notPaired";
  return target ?? "this";
}
/** What a device says to a request of the Actions family, with the checks that the device would make. */
function previewActionCall(target: string | null, command: string): SavedAction[] {
  const device = previewTarget(target);
  if (target !== null && refusal(command, undefined, previewPermissions())) throw "notPermitted";
  settlePreviewRuns();
  return previewActions(device);
}
function previewAction(target: string | null, command: string, id: string): SavedAction {
  const found = previewActionCall(target, command).find(action => action.id === id);
  if (!found) throw "actionNotFound";
  return found;
}
function previewActionView(action: SavedAction, remote: boolean): SavedAction {
  const copy: SavedAction = { ...action, nextRun: previewNextRun(action.schedule) };
  if (remote) {
    delete copy.command;
    copy.scheduledByName = null;
    if (copy.scheduledBy && copy.scheduledBy !== "local") copy.scheduledBy = copy.scheduledBy === "you" ? "you" : "other";
  }
  return copy;
}

/** The sample list a preview shows, so the whole Devices view can be checked. Times follow the clock. */
function previewDevices(): DevicesOverview {
  const now = Math.floor(Date.now() / 1000);
  settlePreviewPairing(now);
  const overview = previewDeviceList(now);
  // `?no-devices` pairs this Mac with nothing, so the Client view can show that no server exists anywhere.
  if (previewQuery.has("no-devices")) overview.devices = [];
  // `?denied` and `?remote-off` show the first device as refusing this Mac, as a real check finds it.
  const refusing = previewQuery.has("denied") ? "denied" : previewQuery.has("remote-off") ? "remoteOff" : null;
  if (refusing && overview.devices[0]) overview.devices[0] = { ...overview.devices[0], refusal: refusing, online: refusing === "denied" };
  const providers = loadPreviewPreferences().providers.map(server => server.id);
  const shares = overview.devices.map(device => device.share);
  overview.shared = {
    passThrough: shares.filter(share => !share.noPassThrough).length,
    providers: Object.fromEntries(providers.map(id => [id, shares.filter(share => !share.noProviders?.includes(id)).length])),
  };
  return overview;
}

/** The devices the preview forgot while they were offline. */
const previewLeaving: DevicesOverview["leaving"] = [];

function previewDeviceList(now: number): DevicesOverview {
  return {
    shared: { passThrough: 0, providers: {} },
    leaving: [...previewLeaving],
    thisDevice: {
      name: "MacBook Pro", kind: "laptop", remoteAccess: { ...previewAccess }, pairing: { ...previewPairing },
      account: "alex",
      home: "/Users/alex",
      controllers: previewControllerList().map(controller => {
        // A grant that has ended is off, as on the device.
        const ended = typeof controller.shell?.until === "number" && controller.shell.until <= now;
        const shell = ended ? null : controller.shell;
        const filesEnded = typeof controller.files?.until === "number" && controller.files.until <= now;
        const files = filesEnded ? null : controller.files;
        return { ...controller, shell, files, permissions: { ...controller.permissions, shell: shell !== null, files: files !== null } };
      }),
      capabilities: previewCapabilities.map(capability => ({ ...capability })),
      pairingLevel: previewPairingLevel(),
      socket: { listening: true, error: null },
      warnings: previewWarningList().map(warning => ({ ...warning })),
    },
    devices: [
      {
        id: "studio", name: "iMac del estudio", kind: "desktop", online: true,
        user: "studio", host: "imac-del-estudio.local", port: 22, added: now - 12 * 86400,
        tools: [{ id: "activity", running: true }, { id: "caffeinate", running: false }],
        apps: { pinned: [...previewPinned] }, ...previewHubShareOf("studio", true),
      },
      {
        id: "old", name: "MacBook Air de la oficina con un nombre muy largo para probar el ajuste", kind: "laptop",
        user: "oficina", host: "192.168.1.40", port: 22, added: now - 90 * 86400,
        online: false, tools: [], apps: { pinned: [] }, ...previewHubShareOf("old", false),
      },
      // `?route-samples` adds a device that gave this Mac no Control, so its provider servers show without use.
      ...previewQuery.has("route-samples") ? [{
        id: "lab", name: "Mac mini del laboratorio", kind: "desktop" as const, online: true,
        user: "lab", host: "mac-mini.local", port: 22, added: now - 3 * 86400, tools: [], apps: { pinned: [] },
        ...previewHubShareOf("lab", true),
      }] : [],
      ...previewDeviceAdditions.map(device => ({ ...device, ...previewHubShareOf(device.id, device.online) })),
    ],
  };
}

/** The tools of a sample device, as a preview shows them in the Devices view. */
function previewRemoteStatuses(id: string): Statuses {
  const device = previewDevices().devices.find(item => item.id === id);
  const running = previewRemoteRunning.get(id)
    ?? new Set(device?.tools.filter(tool => tool.running).map(tool => tool.id));
  previewRemoteRunning.set(id, running);
  const status = (tool: ToolId): Status => ({
    ...offStatus, supported: true, mode: running.has(tool) ? "manual" : "off",
    elapsedSeconds: running.has(tool) ? 600 : null,
  });
  return { activity: status("activity"), caffeinate: status("caffeinate"), proxy: status("proxy"), meetings: status("meetings") };
}

/** The bell of a browser preview: a sample of each kind, some read. `?bell-empty` starts it empty. */
const previewNow = Math.floor(Date.now() / 1000);
let previewNotifications: AppNotification[] = previewQuery.has("bell-empty") ? [] : [
  { id: "p1", at: previewNow - 10, kind: "update", key: "notifyUpdate", params: { version: "0.9.2", detail: "restartToUpdate" }, route: "settings", live: true },
  { id: "p2", at: previewNow - 480, kind: "error", key: "caffeinate", params: { detail: "workerUnavailable" }, route: "caffeinate", live: true },
  { id: "p4", at: previewNow - 3 * 3600, kind: "info", key: "peerLeft", params: { name: "MacBook Air" }, route: "devices" },
];
const notificationListeners = new Set<() => void>();
function previewNotificationsChanged(): void {
  for (const listener of notificationListeners) listener();
}

export const desktop = {
  /** The device that this window controls, or `null` in the panel. */
  remote: remoteId === null ? null : { id: remoteId },
  /** Calls `listener` with an error code when the link to the controlled device fails, and with nothing when it works again. */
  onLink(listener: (error: string | undefined) => void): void {
    linkListeners.add(listener);
  },
  /** The language and theme of the person at this window. They are always read on this device. */
  async getViewer(): Promise<Viewer> {
    if (native) return call("getViewer");
    const { language, theme } = loadPreviewPreferences();
    return { language, theme };
  },
  /** Who answers, what this device may do there, and the version. */
  async getSession(): Promise<Session> {
    if (native) return call("getSession");
    previewGate("getSession");
    const device = previewDevices().devices.find(item => item.id === remoteId);
    return {
      device: { id: remoteId ?? "", name: device?.name ?? "Device", kind: device?.kind ?? "desktop" },
      permissions: previewPermissions(),
      shell: previewShellOf(remoteId ?? ""),
      version: previewQuery.has("mismatch") ? "0.5.0" : previewVersion,
      protocol: previewQuery.has("protocol") ? PROTOCOL + 1 : PROTOCOL,
    };
  },
  /** The name of the device before its session answers: the address of the window in the app, and the sample name in a preview. */
  async remoteName(): Promise<string> {
    // The app puts the name in the address of the window, as text, and this window may not read its own title.
    if (native) return (previewQuery.get("name") ?? "").slice(0, 80);
    return previewDevices().devices.find(item => item.id === remoteId)?.name ?? "Device";
  },
  /** Opens the window that controls a paired device, or brings it forward. */
  async openRemoteWindow(id: string): Promise<void> {
    if (native) return call("openRemoteWindow", { id });
    window.open(`${location.pathname}?remote=${encodeURIComponent(id)}`, "_blank");
  },
  /** The tools of another device, read for the Devices view. */
  async remoteStatuses(id: string): Promise<Statuses> {
    if (native) return call("remoteCall", { id, request: { command: "getStatuses" } });
    if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
    return previewRemoteStatuses(id);
  },
  async remoteSession(id: string): Promise<Session> {
    if (native) return call("remoteCall", { id, request: { command: "getSession" } });
    return { ...(await desktop.getSession()), shell: previewShellOf(id), device: { id, name: "", kind: "desktop" } };
  },
  /** Turns a tool of another device on or off. Control there covers its Pass-through too. */
  async remoteSetToolActive(id: string, tool: ToolId, active: boolean): Promise<Statuses> {
    if (native) return call("remoteCall", { id, request: { command: "setToolActive", args: { tool, active } } });
    if (refusal("setToolActive", { tool, active }, undefined)) throw "localOnly";
    const running = previewRemoteStatuses(id) && previewRemoteRunning.get(id)!;
    if (active) running.add(tool);
    else running.delete(tool);
    return previewRemoteStatuses(id);
  },
  /** The installed applications of another device, and which are open. The device decides who may ask. */
  async remoteApplications(id: string): Promise<RemoteApp[]> {
    if (native) return call("remoteCall", { id, request: { command: "listApplications" } });
    if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
    if (refusal("listApplications", undefined, previewPermissions())) throw "notPermitted";
    return previewApps.map(({ bundleId, name, version }) => ({ bundleId, name, version, open: previewOpen.has(bundleId) }));
  },
  /** Opens an application of another device. The device checks that the identifier is one that it listed. */
  async remoteOpenApplication(id: string, bundleId: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "openApplication", args: { bundleId } } });
    if (refusal("openApplication", undefined, previewPermissions())) throw "notPermitted";
    await new Promise(resolve => setTimeout(resolve, 700));
    if (!previewApps.some(app => app.bundleId === bundleId)) throw "appNotFound";
    previewOpen.add(bundleId);
  },
  /** The address of the cached icon of an application of another device, or `null` when it has none. */
  async remoteAppIcon(id: string, bundleId: string, version: string): Promise<string | null> {
    if (native) {
      const { path } = await call<{ path: string }>("getCachedIcon", { id, bundleId, version });
      return convertFileSrc(path);
    }
    await new Promise(resolve => setTimeout(resolve, 150));
    return previewApps.find(app => app.bundleId === bundleId)?.icon ?? null;
  },
  /** Saves up to three applications that the Devices view shows first for a device. */
  async setPinnedApps(id: string, bundleIds: string[]): Promise<void> {
    if (native) return call("setPinnedApps", { id, bundleIds });
    previewPinned.splice(0, previewPinned.length, ...bundleIds);
  },
  /** The actions of this device, with their commands. */
  async listActions(): Promise<SavedAction[]> {
    if (native) return call("listActions");
    return previewActionCall(null, "listActions").map(action => previewActionView(action, false));
  },
  /** The actions of another device, without their commands. The device decides who may ask. */
  async remoteListActions(id: string): Promise<SavedAction[]> {
    if (native) return call("remoteCall", { id, request: { command: "listActions" } });
    return previewActionCall(id, "listActions").map(action => previewActionView(action, true));
  },
  /** Writing an action is for the person at the device that holds it. */
  async createAction(draft: ActionDraft): Promise<void> {
    if (native) return call("createAction", { ...draft });
    previewGate("createAction");
    if (previewActions("this").length >= 64) throw "tooManyActions";
    previewActions("this").push({
      id: Math.random().toString(16).slice(2, 10), name: draft.name, description: draft.description.trim() || null, command: draft.command, timeoutSeconds: draft.timeoutSeconds,
      schedule: null, notifyOnFailure: false, scheduledBy: null, scheduledByName: null, lastRun: null, nextRun: null, busy: false,
    });
  },
  async updateAction(id: string, draft: ActionDraft): Promise<void> {
    if (native) return call("updateAction", { id, ...draft });
    previewGate("updateAction");
    Object.assign(previewAction(null, "updateAction", id), { ...draft, description: draft.description.trim() || null });
  },
  async deleteAction(id: string): Promise<void> {
    if (native) return call("deleteAction", { id });
    previewGate("deleteAction");
    const list = previewActions("this");
    const index = list.findIndex(action => action.id === id);
    if (index < 0) throw "actionNotFound";
    list.splice(index, 1);
  },
  /** Starts an action of this device (`target` is `null`) or of another one, and returns the id of the run. */
  async runAction(target: string | null, id: string): Promise<{ runId: string }> {
    if (native) return call<{ runId: string }>(...actionRequest(target, "runAction", { id }));
    const action = previewAction(target, "runAction", id);
    if (action.busy) throw "actionBusy";
    const runId = Math.random().toString(16).slice(2, 12);
    previewRuns.set(runId, { device: previewTarget(target), action, started: Date.now(), stopped: null });
    action.busy = true;
    return { runId };
  },
  async getActionRun(target: string | null, runId: string): Promise<ActionRun> {
    if (native) return call<ActionRun>(...actionRequest(target, "getActionRun", { runId }));
    previewActionCall(target, "getActionRun");
    const run = previewRuns.get(runId);
    if (!run || run.device !== previewTarget(target)) throw "actionRunNotFound";
    return previewRunView(run);
  },
  async stopActionRun(target: string | null, runId: string): Promise<void> {
    if (native) return call<void>(...actionRequest(target, "stopActionRun", { runId }));
    previewActionCall(target, "stopActionRun");
    const run = previewRuns.get(runId);
    if (!run || run.device !== previewTarget(target)) throw "actionRunNotFound";
    if (previewRunView(run).state === "running") run.stopped = Date.now();
  },
  async scheduleAction(target: string | null, id: string, schedule: ActionSchedule, notifyOnFailure: boolean): Promise<void> {
    if (native) return call<void>(...actionRequest(target, "scheduleAction", { id, schedule, notifyOnFailure }));
    const action = previewAction(target, "scheduleAction", id);
    if (schedule.kind === "once" && (schedule.at <= Date.now() / 1000 || schedule.at > Date.now() / 1000 + 366 * 86400)) {
      throw "scheduleInvalid";
    }
    Object.assign(action, { schedule, notifyOnFailure, scheduledBy: target === null ? "local" : "you", scheduledByName: null });
  },
  async clearSchedule(target: string | null, id: string): Promise<void> {
    if (native) return call<void>(...actionRequest(target, "clearSchedule", { id }));
    Object.assign(previewAction(target, "clearSchedule", id), { schedule: null, scheduledBy: null, scheduledByName: null, nextRun: null });
  },
  macApp,
  /** The permission states of Accessibility show on macOS, and in a browser preview with `?accessibility=<state>`. */
  showsAccessibility: macApp || (!native && previewQuery.has("accessibility")),
  /** True when the Devices view shows sample data, because no native app answers. */
  sampleDevices: !native,
  showWindowTitlebar: !native || macApp,
  showUpdateCheck: !native || macApp,
  showPresentationPrivacy: !native || macApp,
  async getVersion(): Promise<string> {
    return native ? getVersion() : previewVersion;
  },
  async getPreferences(): Promise<Preferences> {
    if (native) return call("getPreferences");
    // A preview shows What’s new with `?whatsnew`.
    return { ...loadPreviewPreferences(), seenVersion: previewQuery.has("whatsnew") ? null : previewVersion };
  },
  async getSystemLanguage(): Promise<Language> {
    // WebKit can expose only the primary preferred language to the webview.
    const local = native ? await call<Language | null>("getSystemLanguage").catch(() => null) : null;
    if (local) return local;
    for (const tag of navigator.languages) {
      const code = tag.toLowerCase().split(/[-_]/, 1)[0];
      if (code === "es" || code === "en") return code;
    }
    return "en";
  },
  async saveLanguage(language: Preferences["language"]): Promise<void> {
    if (native) return call("setLanguage", { language });
    savePreview(current => ({ ...current, language }));
  },
  async saveTheme(theme: Theme): Promise<void> {
    if (native) return call("setTheme", { theme });
    savePreview(current => ({ ...current, theme }));
  },
  async saveActivityRun(run: RunFor): Promise<void> {
    if (native) return call("setActivityRun", { run });
    const error = previewRunError(run);
    if (error) throw error;
    savePreview(current => ({ ...current, activityRun: run, schedule: { ...current.schedule, enabled: run.mode === "schedule" } }));
    const session = previewSessions.get("activity");
    if (session) previewSessions.set("activity", { started: performance.now(), duration: previewRunSeconds(run, loadPreviewPreferences().schedule) });
  },
  async saveActivityAwake(awake: ActivityAwake): Promise<void> {
    if (native) return call("setActivityAwake", { awake });
    savePreview(current => ({ ...current, activityAwake: awake }));
  },
  async saveSchedule(schedule: Preferences["schedule"]): Promise<void> {
    if (native) return call("setSchedule", { schedule });
    savePreview(current => ({ ...current, schedule: { ...schedule, enabled: current.activityRun.mode === "schedule" } }));
  },
  async saveQuickStart(tool: ToolId, include: boolean): Promise<void> {
    if (native) return call("setQuickStart", { tool, include });
    if (tool === "meetings") previewGate("setQuickStart", { tool, include });
    savePreview(current => ({ ...current, quickStart: { ...current.quickStart, [tool]: include } }));
  },
  async saveStartToolsOnLaunch(enabled: boolean): Promise<void> {
    if (native) return call("setStartToolsOnLaunch", { enabled });
    previewGate("setStartToolsOnLaunch", { enabled });
    savePreview(current => ({ ...current, startToolsOnLaunch: enabled }));
  },
  async saveHideWhileSharing(enabled: boolean): Promise<void> {
    if (native) return call("setHideWhileSharing", { enabled });
    savePreview(current => ({ ...current, hideWhileSharing: enabled }));
  },
  async saveNotifications(settings: NotificationSettings): Promise<void> {
    if (native) return call("setNotificationPreferences", settings);
    savePreview(current => ({ ...current, notifications: { ...settings } }));
  },
  /** Plays a notification sound. A browser preview has none. */
  async playNotificationSound(soundName: SoundName): Promise<void> {
    if (macApp) await call("playNotificationSound", { soundName });
  },
  /** Whether macOS lets the app show banners. A preview shows a blocked app with `?notify-denied` and an unasked one with `?notify-ask`. */
  async getNotificationPermission(): Promise<NotificationPermission> {
    if (macApp) return call("getNotificationPermission");
    return previewQuery.has("notify-denied") ? "denied" : previewQuery.has("notify-ask") ? "notDetermined" : "authorized";
  },
  /** Asks macOS again. It shows its prompt only while the person has not answered. */
  async requestNotificationPermission(): Promise<void> {
    if (macApp) await call("requestNotificationPermission");
  },
  /** Opens the Notifications pane of System Settings at this app. */
  async openNotificationSettings(): Promise<void> {
    if (macApp) await call("openNotificationSettings");
  },
  /** Calls `refresh` when the person answers the macOS prompt. */
  async onNotificationPermission(refresh: () => void): Promise<void> {
    if (macApp) await listen("notification-permission-changed", refresh);
  },
  /** The notifications of the bell, newest first. */
  async listNotifications(): Promise<AppNotification[]> {
    if (native) return call("listNotifications");
    return previewNotifications.map(entry => ({ ...entry, params: { ...entry.params } }));
  },
  /** Removes the named notifications from the bell. */
  async dismissNotifications(ids: string[]): Promise<void> {
    if (native) return call("dismissNotifications", { ids });
    previewNotifications = previewNotifications.filter(entry => !ids.includes(entry.id));
    previewNotificationsChanged();
  },
  /** Removes the notifications that point to a place the person opened, of one kind or of all. */
  async dismissNotificationRoute(route: string, kind: AppNotification["kind"] | null = null): Promise<void> {
    if (native) return call("dismissNotificationRoute", { route, kind });
    const before = previewNotifications.length;
    previewNotifications = previewNotifications.filter(entry => entry.route !== route || (kind !== null && entry.kind !== kind));
    if (previewNotifications.length !== before) previewNotificationsChanged();
  },
  async clearNotifications(): Promise<void> {
    if (native) return call("clearNotifications");
    previewNotifications = [];
    previewNotificationsChanged();
  },
  /** Adds a problem that the panel showed to the bell. */
  async recordNotification(kind: "error" | "info", key: string, params: Record<string, string>, route: string | null): Promise<void> {
    if (native) return call("recordNotification", { kind, key, params, route });
    const at = Math.floor(Date.now() / 1000);
    previewNotifications = [{ id: `p${at}-${previewNotifications.length}`, at, kind, key, params, route }, ...previewNotifications].slice(0, 100);
    previewNotificationsChanged();
  },
  /** Calls `refresh` when the list of the bell changes. */
  async onNotificationsChanged(refresh: () => void): Promise<void> {
    if (native) await listen("notifications-changed", refresh);
    else notificationListeners.add(refresh);
  },
  /** Calls `refresh` when a hub that controls this Mac tells it what it shares: when its link comes up, and on each change. */
  async onHubSharesChanged(refresh: () => void): Promise<void> {
    if (native) await listen("hub-shares-changed", refresh);
  },
  /** One conversation of the mailbox, newest last. */
  async mailboxList(party: MailboxParty): Promise<MailboxConversation> {
    if (native) return call("mailboxList", { party });
    const items = previewMailboxItems(party).map(item => ({ ...item }));
    // The file that arrives grows in a preview, so its bar moves.
    for (const item of previewMailboxItems(party)) {
      if ((item.status === "sending" || item.status === "arriving") && item.done < item.size) item.done = Math.min(item.size, item.done + 9_000_000);
    }
    const folder = "device" in party ? "~/Downloads/Lazy Worker/iMac del estudio" : "~/Downloads/Lazy Worker/MacBook Pro";
    return { items, folder, granted: previewMailboxGranted(party), check: previewMailboxCheck(party) };
  },
  /** The unread count of every conversation, and whether each device allows the mailbox. */
  async mailboxSummary(): Promise<MailboxSummary[]> {
    if (native) return call("mailboxSummary");
    return [{ device: "studio" }, { peer: "studio" }].map(party => ({
      party, unread: previewMailboxItems(party).filter(item => !item.read).length,
      pending: previewMailboxItems(party).filter(item => ["waiting", "compressing", "queued", "sending", "arriving", "pickingUp"].includes(item.status)).length,
      granted: previewMailboxGranted(party),
      check: previewMailboxCheck(party),
    }));
  },
  /** Asks a device that this one controls for what waits for this one, now. */
  async mailboxCheck(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxCheck", { party });
  },
  /** With `secret`, the text stays in memory only on both devices, and expires after 10 minutes. */
  async mailboxSendText(party: MailboxParty, text: string, secret = false): Promise<void> {
    if (native) return call("mailboxSendText", { party, text, secret });
    const trimmed = text.trim();
    if (!trimmed) throw "mailboxTextEmpty";
    previewMailboxItems(party).push({
      id: `t${Date.now()}`, at: Math.floor(Date.now() / 1000), mine: true, text: secret ? null : trimmed, name: null, size: 0, folder: false,
      status: "device" in party ? "delivered" : "waiting", error: null, read: true, done: 0, missing: false, place: null,
      secret, expiresAt: null,
    });
    previewMailboxChanged(party);
  },
  /** Sends files and folders that the person chose. A folder is compressed first. */
  async mailboxSendPaths(party: MailboxParty, paths: string[]): Promise<void> {
    if (native) return call("mailboxSendPaths", { party, paths });
    for (const path of paths) {
      const name = path.split("/").pop() || "file";
      previewMailboxItems(party).push({
        id: `f${Date.now()}${name}`, at: Math.floor(Date.now() / 1000), mine: true, text: null, name, size: 2_000_000, folder: false,
        status: "device" in party ? "sending" : "waiting", error: null, read: true, done: 0, missing: false, place: null,
        secret: false, expiresAt: null,
      });
    }
    previewMailboxChanged(party);
  },
  async mailboxCancel(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxCancel", { party, id });
    const item = previewMailboxItems(party).find(entry => entry.id === id);
    if (item) item.status = "stopped";
    previewMailboxChanged(party);
  },
  async mailboxRetry(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxRetry", { party, id });
    const item = previewMailboxItems(party).find(entry => entry.id === id);
    if (item) Object.assign(item, { status: item.mine ? "sending" : "arriving", error: null, done: 0 });
    previewMailboxChanged(party);
  },
  async mailboxRemove(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxRemove", { party, id });
    previewMailbox.set(mailboxKey(party), previewMailboxItems(party).filter(entry => entry.id !== id));
    previewMailboxChanged(party);
  },
  async mailboxClear(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxClear", { party });
    previewMailbox.set(mailboxKey(party), []);
    previewMailboxChanged(party);
  },
  async mailboxMarkRead(party: MailboxParty): Promise<void> {
    if (native) return call("mailboxMarkRead", { party });
    for (const item of previewMailboxItems(party)) item.read = true;
    previewMailboxChanged(party);
  },
  /** Puts a secret that arrived on the pasteboard. The app reads it from memory, so it never passes through here. */
  async mailboxCopySecret(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxCopySecret", { party, id });
  },
  /** Shows a file that arrived in Finder. A preview has no Finder. */
  async mailboxReveal(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxReveal", { party, id });
  },
  async mailboxOpen(party: MailboxParty, id: string): Promise<void> {
    if (native) return call("mailboxOpen", { party, id });
  },
  /** Where files that arrive are saved. `null` goes back to Downloads. */
  async mailboxSetFolder(folder: string | null): Promise<void> {
    if (native) return call("mailboxSetFolder", { folder });
  },
  /** Calls `changed` with the conversation that changed. */
  async onMailboxChanged(changed: (party: MailboxParty) => void): Promise<void> {
    if (native) await listen<MailboxParty>("mailbox-changed", event => changed(event.payload));
    else mailboxListeners.add(changed);
  },
  /** Calls `changed` when a device that controlled this one ended its own access from there. */
  async onPeersChanged(changed: () => void): Promise<void> {
    if (native) await listen("peers-changed", () => changed());
  },
  /** Calls `open` with the place that a click on a macOS banner or the menu bar asks for. */
  async onNotificationOpen(open: (route: string) => void): Promise<void> {
    if (native) await listen<string>("notification-open", event => open(event.payload));
  },
  /** Calls `open` when the floating window of a recording asks the panel to open its meeting. */
  async onMeetingOpen(open: (meeting: string) => void): Promise<void> {
    if (native) await listen<{ id: string }>("meeting-open", event => open(event.payload.id));
  },
  async saveSeenVersion(version: string | null): Promise<void> {
    if (native) return call("setSeenVersion", { version });
    savePreview(current => ({ ...current, seenVersion: version }));
  },
  async saveProxyRole(role: ProxySettings["role"]): Promise<void> {
    if (native) return call("setProxyRole", { role });
    previewGate("setProxyRole");
    savePreview(current => ({ ...current, proxy: { ...current.proxy, role } }));
  },
  async saveProxyPort(port: number): Promise<void> {
    if (native) return call("setProxyPort", { port });
    previewGate("setProxyPort");
    savePreview(current => ({ ...current, proxy: { ...current.proxy, port } }));
  },
  async saveRemotePower(remotePower: boolean): Promise<void> {
    if (native) return call("setRemotePower", { allowed: remotePower });
    previewGate("setRemotePower");
    savePreview(current => ({ ...current, proxy: { ...current.proxy, remotePower } }));
  },
  /** Saves the settings of Meetings. Only the person at this device does. */
  async saveMeetingsSettings(settings: MeetingsSettings): Promise<void> {
    if (native) return call("saveMeetingsSettings", { settings });
    previewGate("saveMeetingsSettings");
    savePreview(current => ({ ...current, meetings: settings }));
  },
  async getMeetingsState(): Promise<MeetingsState> {
    if (native) return call("getMeetingsState");
    const reason = previewMeetingReason();
    return {
      supported: reason === null, reason, detecting: previewStatus("meetings").mode !== "off",
      recording: previewRecording === undefined ? null : { id: "0000000000000001", seconds: Math.floor((Date.now() - previewRecording) / 1000), paused: false, warning: null },
      vault: { exists: true, locked: previewLocked, recovery: previewRecovery, damaged: false, biometrics: true },
      summaryInstructions: "You are a careful minute-taker. You write the summary of a meeting from its transcript, for people who were not there.\n\nWhat to write:\n- decisions: what the people agreed or settled.\n- tasks: what someone has to do. Name the owner and the due date only when the transcript says them.\n- questions: what stayed open.\n- keyPoints: the facts and arguments that matter.",
      // The sample device has the transcription model, and the local one only with `?meetings=models-ready`.
      models: {
        transcription: previewModel("transcription"),
        voices: previewModel("voices"),
        local: previewModel("local"),
        embedding: previewModel("embedding"),
        screens: previewModel("screens"),
      },
      suggested: { format: { chatgpt: "gpt-6-luna", copilot: "claude-sonnet-5.5" }, summary: { chatgpt: "gpt-6.2-sol", copilot: "claude-sonnet-5.5" } },
      plans: previewPlanState(),
      microphone: previewMicrophone,
    };
  },
  /** Asks the system for the microphone and answers what the person chose. Only the person at this device may. */
  async askMeetingMicrophone(): Promise<MeetingsState["microphone"]> {
    if (native) return call("askMeetingMicrophone");
    await new Promise(resolve => setTimeout(resolve, 400));
    previewMicrophone = "allowed";
    return previewMicrophone;
  },
  /** Opens the privacy pane of System Settings for one permission. */
  async openMeetingPrivacySettings(permission: "microphone" | "screenRecording"): Promise<void> {
    if (native) return call("openMeetingPrivacySettings", { permission });
  },
  /** Starts a recording at once, with detection on or off. Only the person at this device may. */
  async startMeetingRecording(): Promise<void> {
    if (native) return call("startMeetingRecording");
    previewGate("startMeetingRecording");
    previewRecording = Date.now();
  },
  /** Stops the recording and saves the meeting. */
  async stopMeetingRecording(): Promise<void> {
    if (native) return call("stopMeetingRecording");
    previewGate("stopMeetingRecording");
    previewRecording = undefined;
  },
  /** Starts a model download, or goes on with a paused one from where its file ends. */
  async downloadMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("downloadMeetingModel", { model });
    previewGate("downloadMeetingModel");
    previewModels[model].running = Date.now();
  },
  /** Stops a download and keeps its unfinished file. */
  async pauseMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("pauseMeetingModel", { model });
    previewGate("pauseMeetingModel");
    previewModelStop(model, true);
  },
  /** Stops a download, paused or running, and deletes its unfinished file. */
  async cancelMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("cancelMeetingModel", { model });
    previewGate("cancelMeetingModel");
    previewModelStop(model, false);
  },
  /** Deletes a downloaded model to free its space. */
  async deleteMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("deleteMeetingModel", { model });
    previewGate("deleteMeetingModel");
    previewModelStop(model, false);
    previewModels[model].ready = false;
  },
  /** Asks the engine of a job one short question. Answers how long it took, in milliseconds. */
  async testMeetingEngine(role: MeetingRole): Promise<{ millis: number }> {
    if (native) return call("testMeetingEngine", { role });
    previewGate("testMeetingEngine");
    await new Promise(resolve => setTimeout(resolve, 600));
    return { millis: 640 };
  },
  /** The models that a plan or a provider server lists for the account, with the efforts each one takes. */
  async listMeetingModels(from: { plan: MeetingPlan } | { server: string }): Promise<MeetingModel[]> {
    if (native) return call("listMeetingModels", from);
    previewGate("listMeetingModels");
    await new Promise(resolve => setTimeout(resolve, 300));
    return [
      { id: "fast-model", name: "Fast model", efforts: [] },
      { id: "main-model", name: "Main model", efforts: ["low", "medium", "high"] },
      { id: "gpt-6-luna", name: "GPT-6 Luna", efforts: ["low", "medium", "high"] },
      { id: "gpt-6.2-sol", name: "GPT-6.2 Sol", efforts: ["low", "medium", "high"] },
    ];
  },
  /** Starts the sign-in of a plan and answers the code that the person types. The app waits for them and finishes by itself. */
  async startMeetingPlanSignIn(plan: MeetingPlan): Promise<MeetingPlanFlow> {
    if (native) return call("startMeetingPlanSignIn", { plan });
    previewGate("startMeetingPlanSignIn");
    if (plan === "copilot") throw "meetingsPlanNeedsSetup";
    previewFlow = { plan, startedAt: Date.now() };
    return previewPlanState().flow!;
  },
  /** Opens the page where the code of a plan's sign-in is typed, in the default browser. The address is fixed in the app. */
  async openMeetingPlanPage(plan: MeetingPlan): Promise<void> {
    if (native) return call("openMeetingPlanPage", { plan });
    previewGate("openMeetingPlanPage");
  },
  /** Opens the official install page of a built-in client in the default browser. The address is fixed in the app. */
  async openProxyInstallPage(client: string): Promise<void> {
    if (native) return call("openProxyInstallPage", { client });
    previewGate("openProxyInstallPage");
  },
  /** Copies text that was selected in a meeting view, concealed from clipboard managers. */
  async copyMeetingText(text: string): Promise<void> {
    if (native) return call("copyMeetingText", { text });
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      throw "copyFailed";
    }
  },
  async cancelMeetingPlanSignIn(): Promise<void> {
    if (native) return call("cancelMeetingPlanSignIn");
    previewFlow = undefined;
  },
  /** The window has focus again: asks the service now, because the person may have just finished. */
  async pollMeetingPlanSignIn(): Promise<void> {
    if (native) return call("pollMeetingPlanSignIn");
  },
  async signOutMeetingPlan(plan: MeetingPlan): Promise<void> {
    if (native) return call("signOutMeetingPlan", { plan });
    previewPlans[plan] = false;
  },
  /** "Actualizar resumen": updates the running summary of a meeting that runs, or writes the final one again. */
  async updateMeetingSummary(id: string): Promise<void> {
    if (native) return call("updateMeetingSummary", { id });
    previewGate("updateMeetingSummary");
  },
  /** Writes the summary of a past meeting again with the engine, model and effort chosen for this one pass (Local-only). */
  async regenerateMeetingSummary(id: string, options: { engine?: MeetingEngine; model?: string; effort?: "low" | "medium" | "high" }): Promise<void> {
    if (native) return call("regenerateMeetingSummary", { id, ...options });
    previewGate("regenerateMeetingSummary");
    previewLibraryOpen().regenerate(id);
  },
  /** Makes the recovery phrase of the vault (24 words, shown once) and unlocks the vault first if the person has to. */
  async createMeetingRecoveryPhrase(): Promise<string> {
    if (native) return call("createMeetingRecoveryPhrase");
    previewGate("createMeetingRecoveryPhrase");
    previewRecovery = true;
    return "abandon ability able about above absent absorb abstract absurd abuse access accident account accuse achieve acid acoustic acquire across act action actor actress actual";
  },
  /** Opens the vault: Touch ID or the account password when Settings ask for it. */
  async unlockMeetings(): Promise<void> {
    if (native) return call("unlockMeetings");
    // `?meetings=key-missing` is a vault whose key is gone from the Keychain: only the recovery phrase opens it.
    if (previewKeyMissing) throw "vaultKeyMissing";
    previewLocked = false;
  },
  async lockMeetings(): Promise<void> {
    if (native) return call("lockMeetings");
    previewLocked = true;
  },
  /** Opens a vault whose key is gone from the Keychain, with the 24 words of its recovery phrase. */
  async recoverMeetings(phrase: string): Promise<void> {
    if (native) return call("recoverMeetings", { phrase });
    previewGate("recoverMeetings");
    previewKeyMissing = false;
    previewLocked = false;
  },
  /** The meetings that the filter keeps, newest first, with the folders and the tags. A locked vault answers `meetingsLocked`. */
  async listMeetings(filter: MeetingFilter = {}): Promise<MeetingLibrary> {
    if (native) return call("listMeetings", { filter });
    previewGate("listMeetings");
    return previewLibraryOpen().list(filter);
  },
  async getMeeting(id: string): Promise<MeetingDocument> {
    if (native) return call("getMeeting", { id });
    previewGate("getMeeting");
    return previewLibraryOpen().get(id);
  },
  /** One search over words and meaning. An empty query finds nothing. */
  async searchMeetings(query: string, filter: MeetingFilter = {}): Promise<SearchAnswer> {
    if (native) return call("searchMeetings", { query, filter });
    previewGate("searchMeetings");
    if (query.trim() === "") return { hits: [], meaning: false, pending: 0 };
    return previewLibraryOpen().search(query, filter, previewModel("embedding").status === "ready");
  },
  async updateMeeting(id: string, change: MeetingChange): Promise<void> {
    if (native) return call("updateMeeting", { id, change });
    previewGate("updateMeeting");
    previewLibraryOpen().update(id, change);
  },
  async deleteMeeting(id: string): Promise<void> {
    if (native) return call("deleteMeeting", { id });
    previewGate("deleteMeeting");
    previewLibraryOpen().delete(id);
  },
  async keepOnlyMeetingSummary(id: string): Promise<void> {
    if (native) return call("keepOnlyMeetingSummary", { id });
    previewGate("keepOnlyMeetingSummary");
    previewLibraryOpen().keepOnlySummary(id);
  },
  /** Replaces the tree of folders. A meeting whose folder is gone goes back to Recientes. */
  async saveMeetingFolders(folders: MeetingFolder[]): Promise<void> {
    if (native) return call("saveMeetingFolders", { folders });
    previewGate("saveMeetingFolders");
    previewLibraryOpen().saveFolders(folders);
  },
  /** Puts the summary of a meeting on the pasteboard as text that clipboard managers skip. The app builds the text. */
  async copyMeeting(id: string, language: Language): Promise<void> {
    if (native) return call("copyMeeting", { id, language });
    previewGate("copyMeeting");
  },
  /** Asks where to save in the system's dialog, then writes the meeting there as Markdown. Answers whether a file was written. */
  async exportMeeting(id: string, language: Language): Promise<boolean> {
    if (native) return !!(await call("exportMeeting", { id, language }));
    previewGate("exportMeeting");
    return true;
  },
  async listMeetingVoices(): Promise<MeetingVoice[]> {
    if (native) return call("listMeetingVoices");
    return previewKnownVoices.map(voice => ({ ...voice }));
  },
  /** Renames a known voice: later meetings call it by the new name. */
  async renameMeetingVoice(id: string, name: string): Promise<void> {
    if (native) return call("renameMeetingVoice", { id, name });
    const voice = previewKnownVoices.find(known => known.id === id);
    if (!voice) throw "meetingNotFound";
    voice.name = name;
  },
  /** Forgets a known voice. The meetings that named it keep the name that the person gave. */
  async deleteMeetingVoice(id: string): Promise<void> {
    if (native) return call("deleteMeetingVoice", { id });
    const at = previewKnownVoices.findIndex(known => known.id === id);
    if (at < 0) throw "meetingNotFound";
    previewKnownVoices.splice(at, 1);
  },
  /** Whether this device keeps the voice of the person ("Tu voz"). The voiceprint itself never reaches the page. */
  async getMyMeetingVoice(): Promise<boolean> {
    if (native) return !!(await call<{ enrolled: boolean }>("getMyMeetingVoice")).enrolled;
    return previewMyVoice.enrolled;
  },
  /** The inputs that can record, listed without opening one: no audio is heard, and no microphone indicator lights. */
  async listMyMeetingVoiceInputs(): Promise<VoiceInput[]> {
    if (native) return call("listMyMeetingVoiceInputs");
    return previewVoiceInputs;
  },
  /** Opens the microphone of the window on this input, or changes it. It stays open until `closeMyMeetingVoice`. The default is never assumed. */
  async openMyMeetingVoice(device: string): Promise<void> {
    if (native) return call("openMyMeetingVoice", { device });
    if (!previewMyVoice.open) {
      previewMyVoice.started = Date.now();
      previewMyVoice.gone = false;
      previewMyVoice.error = null;
    }
    previewMyVoice.open = true;
    // Choosing an input again ends the "gone" note, as the app does.
    if (device !== previewMyVoice.device) previewMyVoice.gone = false;
    previewMyVoice.device = device;
    previewMyVoice.recording = undefined;
  },
  /** Begins the reading on the open microphone. Poll `watchMyMeetingVoice`. */
  async startMyMeetingVoice(): Promise<void> {
    if (native) return call("startMyMeetingVoice");
    previewMyVoice.recording = Date.now();
    previewMyVoice.error = null;
  },
  /** Ends the reading early, once there is enough speech. */
  async finishMyMeetingVoice(): Promise<void> {
    if (native) return call("finishMyMeetingVoice");
    if (previewMyVoice.recording !== undefined) previewMyVoice.recording = Date.now() - PREVIEW_READING * 1000;
  },
  /** Closes the microphone of the window. */
  async closeMyMeetingVoice(): Promise<void> {
    if (native) return call("closeMyMeetingVoice");
    previewMyVoice.open = false;
    previewMyVoice.recording = undefined;
  },
  async watchMyMeetingVoice(): Promise<VoiceReading> {
    if (native) return call("watchMyMeetingVoice");
    // The sample window: three inputs. "USB headset" lets a reading end with too little speech, "Desk speakerphone"
    // cannot be opened, and a remembered input that is not in the list is gone.
    const total = 30;
    const base = { total, enough: 10, inputs: previewVoiceInputs, device: previewMyVoice.device, gone: false, speech: 0, seconds: 0, level: 0, error: null };
    if (!previewMyVoice.open) return { ...base, state: "idle" };
    if (previewMyVoice.device !== null && !previewVoiceInputs.some(input => input.id === previewMyVoice.device)) {
      previewMyVoice.device = null;
      previewMyVoice.gone = true;
    }
    const since = (Date.now() - (previewMyVoice.started ?? Date.now())) / 1000;
    const shared = { ...base, device: previewMyVoice.device, gone: previewMyVoice.gone };
    if (since < 1) return { ...shared, state: "asking" };
    if (previewMyVoice.device === null) return { ...shared, state: "ready" };
    if (previewMyVoice.device === "desk") return { ...shared, state: "failed", error: "meetingsMicrophoneUnavailable" };
    const wave = 0.3 + 0.3 * Math.abs(Math.sin(since * 3));
    if (previewMyVoice.recording === undefined) return { ...shared, state: "ready", level: wave, error: previewMyVoice.error };
    const elapsed = (Date.now() - previewMyVoice.recording) / 1000;
    if (elapsed < PREVIEW_READING) {
      const seconds = (elapsed / PREVIEW_READING) * total;
      return { ...shared, state: "recording", level: wave, seconds, speech: seconds * 0.9 };
    }
    if (elapsed < PREVIEW_READING + 1) return { ...shared, state: "working", seconds: total, speech: total * 0.9 };
    previewMyVoice.recording = undefined;
    if (previewMyVoice.device === "usb") {
      previewMyVoice.error = "meetingVoiceTooShort";
      return { ...shared, state: "ready", level: wave, error: previewMyVoice.error };
    }
    previewMyVoice.enrolled = true;
    previewMyVoice.open = false;
    return { ...shared, state: "done" };
  },
  /** Drops the reading that runs. The microphone stays open. */
  async cancelMyMeetingVoice(): Promise<void> {
    if (native) return call("cancelMyMeetingVoice");
    previewMyVoice.recording = undefined;
  },
  async deleteMyMeetingVoice(): Promise<void> {
    if (native) return call("deleteMyMeetingVoice");
    previewMyVoice.enrolled = false;
  },
  /** The words of the person's meetings, kept in the vault. */
  async getMeetingGlossary(): Promise<string[]> {
    if (native) return call("getMeetingGlossary");
    return [...previewGlossary];
  },
  /** Saves the list and answers it as the app keeps it (tidy, no repeats). */
  async saveMeetingGlossary(words: string[]): Promise<string[]> {
    if (native) return call("saveMeetingGlossary", { words });
    const kept: string[] = [];
    for (const word of words.map(word => word.split(/\s+/).filter(Boolean).join(" "))) {
      if (word && !kept.some(known => known.toLowerCase() === word.toLowerCase())) kept.push(word);
    }
    previewGlossary = kept;
    return [...kept];
  },
  /** The person named a voice of a meeting: "Sí, es Laura" or a typed name. A name that another voice has makes the two one. */
  async nameMeetingSpeaker(meeting: string, voice: string, name: string): Promise<MeetingVoices> {
    if (native) return call("nameMeetingSpeaker", { meeting, voice, name });
    previewGate("nameMeetingSpeaker");
    return previewLibraryOpen().name(meeting, voice, name);
  },
  /** "No": the name that the meeting window showed is not proposed again for this voice. */
  async rejectMeetingName(meeting: string, voice: string): Promise<MeetingVoices> {
    if (native) return call("rejectMeetingName", { meeting, voice });
    previewGate("rejectMeetingName");
    return previewLibraryOpen().reject(meeting, voice);
  },
  /** Where a picture of a shared screen loads from: the scheme of the app, which reads it from the vault and keeps no copy. */
  meetingPictureUrl(meeting: string, picture: number): string {
    return native ? `meeting-picture://localhost/${meeting}/${picture}` : previewPicture(picture);
  },
  async saveProxyApps(apps: ProxyApp[]): Promise<void> {
    if (native) return call("saveProxyApps", { apps });
    previewGate("saveProxyApps");
    savePreview(current => ({ ...current, proxy: { ...current.proxy, apps } }));
  },
  async getLoginLaunch(): Promise<boolean> {
    return call("getLoginLaunch");
  },
  async setLoginLaunch(enabled: boolean): Promise<void> {
    return call("setLoginLaunch", { enabled });
  },
  startPreviewTools(preferences: Preferences): void {
    if (native || !preferences.startToolsOnLaunch) return;
    for (const id of ["activity", "caffeinate", "proxy", "meetings"] as const) {
      if (preferences.quickStart[id]) setPreviewActive(id, true, preferences);
    }
  },
  async saveCaffeinateSettings(settings: CaffeinateSettings): Promise<Statuses> {
    if (native) return call("saveCaffeinateSettings", { settings });
    const error = previewCaffeinateError(settings);
    if (error) throw error;
    savePreviewPreferences({ ...loadPreviewPreferences(), caffeinate: settings });
    updatePreviewCaffeinateSession(settings);
    return previewStatuses();
  },
  async listProcesses(): Promise<RunningProcess[]> {
    return native ? call("listCaffeinateProcesses") : [
      { pid: 410, name: "Finder" },
      { pid: 625, name: "Safari" },
      { pid: 867, name: "Terminal" },
    ];
  },
  async getStatuses(): Promise<Statuses> {
    if (native) return call("getStatuses");
    previewGate("getStatuses");
    return previewStatuses();
  },
  async getProxyNetwork(): Promise<ProxyNetwork> {
    if (native) return call("getProxyNetwork");
    return { hostname: "studio.local", addresses: ["192.168.1.20"] };
  },
  async getProxyPeers(): Promise<ProxyPeer[]> {
    if (native) return call("getProxyPeers");
    const session = previewSessions.get("proxy");
    if (!session) return [];
    const seconds = Math.floor((performance.now() - session.started) / 1000);
    return [
      { address: "0123456789abcdef0123456789abcdef", name: "MacBook-work", device: true, connections: 2 + seconds % 3, idleSeconds: seconds % 4 },
      { address: "fedcba9876543210fedcba9876543210", name: "Studio", device: true, connections: 0, idleSeconds: 720 + seconds },
    ];
  },
  async getProxyLog(): Promise<ProxyLogEntry[]> {
    if (native) return call("getProxyLog");
    const session = previewSessions.get("proxy");
    if (!session) return [];
    const targets = ["api.anthropic.com:443", "statsig.anthropic.com:443", "api.openai.com:443", "192.168.1.1:443"];
    const count = Math.min(200, Math.floor((performance.now() - session.started) / 2500) + 1);
    const now = Math.floor(Date.now() / 1000);
    return Array.from({ length: count }, (_, index): ProxyLogEntry => {
      const id = count - 1 - index;
      const target = targets[id % targets.length];
      return {
        id,
        time: now - index * 3,
        peer: "MacBook-work",
        target,
        outcome: target.startsWith("192.168.") ? "blocked" : "ok",
      };
    });
  },
  async getDevices(): Promise<DevicesOverview> {
    return native ? call("getDevices") : previewDevices();
  },
  /** Sets the level of a device that controls this one, and whether it may open the screen. Only the person here sets them. */
  async setPeerPermissions(id: string, permissions: PairingPermissions): Promise<void> {
    if (native) return call("setPeerPermissions", { id, ...permissions });
    const controller = previewControllerList().find(item => item.id === id);
    if (!controller) throw "notPaired";
    const custom = permissions.level.kind === "custom" ? permissions.level.capabilities : controller.permissions.custom;
    controller.permissions = { ...controller.permissions, ...permissions, custom, mailbox: levelAllows(permissions.level, "mailbox") };
  },

  /**
   * Allows a full shell for a device that controls this one: `minutes` from 1 to 1440, or `null` until the person turns it off.
   * Only the person at this device can do it, and only here, never from a window that controls it.
   */
  async grantShell(id: string, minutes: number | null): Promise<ShellState> {
    if (native) return call("grantShell", { id, minutes });
    const controller = previewControllerList().find(item => item.id === id);
    if (!controller) throw "notPaired";
    if (minutes !== null && (!Number.isInteger(minutes) || minutes < 1 || minutes > 1440)) throw "shellDurationInvalid";
    controller.shell = { until: minutes === null ? "untilOff" : Math.floor(Date.now() / 1000) + minutes * 60 };
    previewLogList().unshift({
      time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "shellGranted", outcome: "ok",
    });
    return controller.shell;
  },
  /** Ends the shell of a device now. */
  async revokeShell(id: string): Promise<void> {
    if (native) return call("revokeShell", { id });
    const controller = previewControllerList().find(item => item.id === id);
    if (!controller) throw "notPaired";
    controller.shell = null;
    previewLogList().unshift({
      time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "shellRevoked", outcome: "ok",
    });
  },
  /**
   * Lets a device that controls this one reach files here: the `folders` that the person chose (or the whole disk), read only or
   * with writing, for `minutes` from 1 to 1440 or until the person turns it off. A leading `~/` is the home folder.
   * Only the person at this device can do it, and only here.
   */
  async grantFiles(id: string, scope: FilesScope, folders: string[], mode: FilesMode, minutes: number | null): Promise<FilesGranted> {
    if (native) return call("grantFiles", { id, scope, folders, mode, minutes });
    const controller = previewControllerList().find(item => item.id === id);
    if (!controller) throw "notPaired";
    if (minutes !== null && (!Number.isInteger(minutes) || minutes < 1 || minutes > 1440)) throw "shellDurationInvalid";
    if (scope === "folders" && (folders.length === 0 || folders.length > 16)) throw "filesFolderInvalid";
    controller.files = {
      scope, folders: scope === "disk" ? [] : scope === "home" ? ["~"] : [...folders], mode,
      until: minutes === null ? "untilOff" : Math.floor(Date.now() / 1000) + minutes * 60,
    };
    previewLogList().unshift({
      time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "filesGranted", outcome: "ok",
      detail: `${scope} ${mode}`,
    });
    return { ...controller.files, privacy: await previewPrivacy(scope, folders) };
  },
  /** Opens Privacy & Security at Full Disk Access. It changes nothing: the person turns the switch there. */
  async openFullDiskAccess(): Promise<void> {
    if (native) return call("openFullDiskAccess");
  },
  /** Ends the files that a device may reach, and the uploads it has in progress, now. */
  async revokeFiles(id: string): Promise<void> {
    if (native) return call("revokeFiles", { id });
    const controller = previewControllerList().find(item => item.id === id);
    if (!controller) throw "notPaired";
    controller.files = null;
    previewLogList().unshift({
      time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "filesRevoked", outcome: "ok",
    });
  },
  /** Opens the folder picker of this device and answers the path, or `null` when the person closed it. */
  async pickFolder(): Promise<string | null> {
    if (native) return call("pickFolder");
    return "/Users/alex/Documents/Proyectos";
  },
  /** Opens the file picker of this device and answers the paths, or none when the person closed it. */
  async pickFiles(): Promise<string[]> {
    if (native) return call("pickFiles");
    return ["/Users/alex/Desktop/informe.pdf", "/Users/alex/Desktop/foto.jpg"];
  },
  /** Opens the save window of this device, in Downloads, and answers the path, or `null` when the person closed it. */
  async pickSaveFile(name: string): Promise<string | null> {
    if (native) return call("pickSaveFile", { name });
    return `/Users/alex/Downloads/${name}`;
  },
  /** What a device that this one controls shares with it. The device decides who may ask. */
  async remoteFileShare(id: string): Promise<FileShare> {
    if (native) return call("remoteCall", { id, request: { command: "getFileShare" } });
    previewGate("getFileShare");
    return previewShareOf(id);
  },
  async remoteListFiles(id: string, root: string, path: string): Promise<FileListing> {
    if (native) return call("remoteCall", { id, request: { command: "listFiles", args: { root, path } } });
    previewFilesGate(id, false);
    await new Promise(resolve => setTimeout(resolve, 250));
    return previewList(root, path);
  },
  async remoteMakeFolder(id: string, root: string, path: string, name: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "makeFolder", args: { root, path, name } } });
    previewFilesGate(id, true);
    previewMakeFolder(root, path, name);
  },
  async remoteDeleteEntry(id: string, root: string, path: string, recursive: boolean): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "deleteEntry", args: { root, path, recursive } } });
    previewFilesGate(id, true);
    previewDelete(root, path, recursive);
  },
  /** Gives an entry of a shared folder a new name in its folder. It never replaces an entry. */
  async remoteRenameEntry(id: string, root: string, path: string, name: string): Promise<void> {
    if (native) return call("remoteCall", { id, request: { command: "renameEntry", args: { root, path, name } } });
    previewFilesGate(id, true);
    previewRename(root, path, name);
  },
  /** Saves a file of a shared folder in a private folder of this app and opens it with its default application. */
  async openRemoteFile(id: string, root: string, path: string): Promise<void> {
    if (native) return call("openRemoteFile", { id, root, path });
    previewFilesGate(id, false);
    previewQueue("download", id, path.split("/").pop() ?? path, previewFileSize(root, path), () => {}, true);
  },
  /** Queues files of this device to send into a folder of a shared folder of another device. */
  async queueUpload(id: string, root: string, path: string, files: string[]): Promise<void> {
    if (native) return call("queueUpload", { id, root, path, files });
    previewFilesGate(id, true);
    for (const file of files) {
      const name = file.split("/").pop() ?? file;
      const size = name.endsWith(".pdf") ? 8_000_000 : 2_400_000;
      previewQueue("upload", id, name, size, () => previewAddFile(root, path, name, size));
    }
  },
  /** Queues files of a shared folder to save here: one path to the file `destination`, several into the folder `destination`. */
  async queueDownload(id: string, root: string, paths: string[], destination: string): Promise<void> {
    if (native) return call("queueDownload", { id, root, paths, destination });
    previewFilesGate(id, false);
    for (const path of paths) previewQueue("download", id, path.split("/").pop() ?? path, previewFileSize(root, path), () => {});
  },
  async getTransfers(): Promise<Transfer[]> {
    if (native) return call("getTransfers");
    return previewTransfers();
  },
  async stopTransfer(id: number): Promise<void> {
    if (native) return call("stopTransfer", { id });
    previewStopTransfer(id);
  },
  async clearTransfers(): Promise<void> {
    if (native) return call("clearTransfers");
    previewClearTransfers();
  },
  /**
   * Calls `listener` when files are dragged over this window (`over`), leave it, or drop on it (`paths`). A preview has no
   * Finder, so it listens for a `lw-preview-drop` event on the window instead.
   */
  async onFileDrag(listener: (event: { kind: "over" } | { kind: "leave" } | { kind: "drop"; paths: string[] }) => void): Promise<void> {
    if (!native) {
      window.addEventListener("lw-preview-drop", event => listener({ kind: "drop", paths: (event as CustomEvent<string[]>).detail }));
      window.addEventListener("lw-preview-over", () => listener({ kind: "over" }));
      window.addEventListener("lw-preview-leave", () => listener({ kind: "leave" }));
      return;
    }
    await listen("tauri://drag-enter", () => listener({ kind: "over" }));
    await listen("tauri://drag-leave", () => listener({ kind: "leave" }));
    await listen<{ paths: string[] }>("tauri://drag-drop", event => listener({ kind: "drop", paths: event.payload.paths }));
  },
  /** Hides a note that the keys file changed during a shell. */
  async dismissKeysWarning(id: number): Promise<void> {
    if (native) return call("dismissKeysWarning", { id });
    previewWarnings = previewWarningList().filter(warning => warning.id !== id);
  },
  /** Opens a shell on a device that this one controls, in Terminal. The device decides whether it is on. */
  async openShell(id: string): Promise<void> {
    if (native) return call("openShell", { id });
    if (previewShellOf(id) === null) throw "notPermitted";
    if (previewQuery.has("terminal-fails")) throw "terminalFailed";
  },
  /** Copies the single-line ssh command that opens the shell of a device. It holds paths and options only. */
  async copyShellCommand(id: string): Promise<void> {
    if (native) return call("shellCommand", { id, copy: true });
    if (previewShellOf(id) === null) throw "notPermitted";
    await desktop.copyText("'/usr/bin/ssh' '-F' '/Users/alex/Library/Application Support/lazy-worker/remote/ssh_config' '-o' 'AddressFamily=inet' '-t' '-l' 'studio' '--' 'imac-del-estudio.local' 'shell'");
  },
  /** The devices on this network that announce an SSH server, other than this one. */
  async discoverDevices(): Promise<DiscoveredDevice[]> {
    if (native) return call("discoverDevices");
    await new Promise(resolve => setTimeout(resolve, 1400));
    // The studio has a pairing window open. The living room one does not, so its account is typed.
    return [
      {
        name: "iMac del estudio", host: "imac-del-estudio.local", port: 22,
        pairing: { account: "estudio", id: "0123456789abcdef0123456789abcdef" },
      },
      { name: "Mac mini de la sala", host: "mac-mini-de-la-sala.local", port: 22, pairing: null },
      // `?many-found` fills the list like a busy office network.
      ...(previewQuery.has("many-found") ? Array.from({ length: 12 }, (_, at) => ({
        name: `MacBook de la oficina ${at + 1}`, host: `macbook-oficina-${at + 1}.local`, port: 22, pairing: null,
      })) : []),
    ];
  },
  /** Runs the text of an action form in Terminal, the way an action runs, before it is saved. Only this device does it. */
  async testActionCommand(command: string): Promise<void> {
    if (native) return call("testActionCommand", { command });
    if (previewQuery.has("terminal-fails")) throw "terminalFailed";
    if (command.trim() === "") throw "actionInvalid";
  },
  /** Copies the line that runs the text of an action form in any terminal. Rust writes it, so the quoting is tested once. */
  async copyActionCommandLine(command: string): Promise<void> {
    if (native) return call("actionCommandLine", { command, copy: true });
    if (command.trim() === "") throw "actionInvalid";
    await desktop.copyText(`'/bin/zsh' -l -c '${command.replace(/'/g, "'\\''")}'`);
  },
  /**
   * Calls `place` with where macOS drew the window buttons of this window, in points from its top left: when the page
   * says it is ready, and again when a resize, a zoom, or leaving full screen moves them. The browser preview has none,
   * so the title bar keeps its fallbacks there.
   */
  async onWindowButtons(place: (buttons: { center: number; end: number }) => void): Promise<void> {
    if (macApp) await listen<{ center: number; end: number }>("window-buttons", event => place(event.payload));
  },
  /**
   * Says that this window has painted its first view, so the app shows it. It runs on this Mac and says nothing about
   * the link, so it skips `call`. The browser preview has no window to show.
   */
  async windowReady(): Promise<void> {
    if (native) await invoke("dispatch", { request: { command: "windowReady" } });
  },
  /**
   * Copies text on this device. The app writes the pasteboard: the webview loses the user gesture after an awaited call,
   * so `navigator.clipboard` fails there. A remote window copies on the device of the person who sits at it.
   */
  async copyText(text: string): Promise<void> {
    if (native) return call("copyText", { text });
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      throw "copyFailed";
    }
  },
  /**
   * Whether the network of the controlled device `id` inspects encrypted traffic: a TLS handshake through its Pass-through,
   * checked against the trust store of this Mac. Kept for the session; `again` runs it anew. A preview: `studio` is
   * verified, and `?inspected` makes its network sign with an authority of its own.
   */
  async checkPassThrough(id: string, again: boolean): Promise<PassThroughCheck> {
    if (native) return call("checkPassThrough", { device: id, again });
    if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
    await new Promise(resolve => setTimeout(resolve, 900));
    const inspected = previewQuery.has("inspected");
    const issuer = inspected ? { commonName: "ca.example.goskope.com", organization: "Netskope" } : { commonName: "WE1", organization: "Google Trust Services" };
    const state = inspected ? "untrustedIssuer" as const : "verified" as const;
    return {
      hosts: [
        { host: "api.anthropic.com", state, issuer },
        { host: "chatgpt.com", state, issuer },
      ],
      checkedAt: Math.floor(Date.now() / 1000),
    };
  },
  /**
   * Saves what this Mac keeps back from the controlled device `id`. It shares the rest of what is on. Keeping
   * something back ends its connections at once.
   */
  async setHubShare(id: string, share: HubShare): Promise<void> {
    if (native) return call("setHubShare", { id, share });
    if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
    if (new Set(share.noProviders).size !== (share.noProviders?.length ?? 0)) throw "badRequest";
    previewHubShares.set(id, { ...share, noProviders: [...share.noProviders ?? []] });
    previewHubSharedAt.set(id, Date.now());
  },
  /**
   * What the hubs that control this Mac share with it. A preview: with `?hub-samples` the first controller shares its
   * Pass-through and two provider servers, and `?hub-off` turns its Pass-through off there.
   */
  async getHubShares(): Promise<HubShareList[]> {
    if (native) return call("getHubShares");
    if (!previewQuery.has("hub-samples")) return [];
    const controller = previewControllerList()[0];
    if (!controller) return [];
    const kimi: ProviderModels = { opus: "kimi-k3", sonnet: "kimi-k3", haiku: "kimi-k3", codex: "kimi-k3", codexReview: null, codexSubagent: null };
    const deepseek: ProviderModels = { opus: "deepseek-v4-pro", sonnet: "deepseek-v4-pro", haiku: "deepseek-v4-flash", codex: "", codexReview: null, codexSubagent: null };
    const passThroughOn = !previewQuery.has("hub-off");
    return [{
      hub: controller.id, name: controller.name,
      shares: {
        passThrough: true, passThroughOn,
        providers: [
          { id: "p-hub-kimi", name: "Kimi team", template: "kimi", icon: "kimi", on: true, hasKey: true, anthropic: true, responses: true, models: kimi },
          { id: "p-hub-deepseek", name: "DeepSeek", template: "deepseek", icon: "deepseek", on: true, hasKey: true, anthropic: true, responses: false, models: deepseek },
        ],
        // A server of another Mac that the hub controls, which the hub bridges.
        bridged: [{
          device: "00000000000000000000000000000b1d", name: "Office iMac", passThrough: false,
          providers: [{ id: "p-office-kimi", name: "Kimi", template: "kimi", icon: "kimi", on: true, hasKey: true, anthropic: true, responses: true, models: kimi }],
        }],
      },
      ready: {
        passthrough: true, "provider:p-hub-kimi": true, "provider:p-hub-deepseek": false,
        "via:00000000000000000000000000000b1d:provider:p-office-kimi": true,
      },
    }];
  },
  /** The TLS check of the Pass-through that a hub shares with this Mac. The answer has the shape of `checkPassThrough`. */
  async checkHubPassThrough(hub: string, again: boolean): Promise<PassThroughCheck> {
    if (native) return call("checkHubPassThrough", { hub, again });
    const shared = (await desktop.getHubShares()).find(entry => entry.hub === hub);
    if (!shared?.shares.passThrough) throw "hubNotShared";
    await new Promise(resolve => setTimeout(resolve, 900));
    const issuer = { commonName: "WE1", organization: "Google Trust Services" };
    return {
      hosts: [
        { host: "api.anthropic.com", state: "verified", issuer },
        { host: "chatgpt.com", state: "verified", issuer },
      ],
      checkedAt: Math.floor(Date.now() / 1000),
    };
  },
  /** Checks now whether a device that this one controls answers and lets this Mac in. */
  async checkDevice(id: string): Promise<boolean> {
    if (native) return call("checkDevice", { id });
    await new Promise(resolve => setTimeout(resolve, 700));
    const device = previewDevices().devices.find(item => item.id === id);
    if (!device) throw "notPaired";
    // `?route-samples`: the offline device answers its first check, so its servers are known when it goes away.
    if (id === "old" && previewQuery.has("route-samples") && !previewOldChecked) {
      previewOldChecked = true;
      return true;
    }
    // A device that refuses this Mac (`?denied`, `?remote-off`) cannot be used.
    return device.online === true && !device.refusal;
  },
  /** Opens a window of ten minutes and returns the code to show. The permissions are those this device grants. */
  async openPairing(permissions: PairingPermissions): Promise<OpenedPairing> {
    if (native) return call("openPairing", { ...permissions });
    const expires = Math.floor(Date.now() / 1000) + 600;
    previewPairingOpened = Math.floor(Date.now() / 1000);
    Object.assign(previewPairing, { open: true, expires, attemptsLeft: 3 });
    return { code: "482913", account: "alex", expires };
  },
  /** Changes what the device that pairs next may do, while the pairing window stays open. */
  async setPairingPermissions(permissions: PairingPermissions): Promise<void> {
    if (native) return call("setPairingPermissions", { ...permissions });
  },
  async closePairing(): Promise<void> {
    if (native) return call("closePairing");
    Object.assign(previewPairing, { open: false, expires: null, attemptsLeft: 0 });
  },
  /** Pairs with the device at the address, using the code it shows. It can take up to a minute. */
  async pairDevice(user: string, host: string, port: number | null, code: string): Promise<RemoteDevice> {
    if (native) return call("pairDevice", { user, host, port, code });
    await new Promise(resolve => setTimeout(resolve, 900));
    if (!/^\d{6}$/.test(code)) throw "pairingCodeInvalid";
    // A preview takes one code, so a wrong one can be tried too.
    if (code !== "123456") throw "wrongCode";
    const device: RemoteDevice = {
      id: Array.from({ length: 32 }, () => Math.floor(Math.random() * 16).toString(16)).join(""),
      name: host, kind: "desktop", user, host, port: port ?? 22, added: Math.floor(Date.now() / 1000), online: true,
      tools: [], apps: { pinned: [] }, share: {}, shareChannels: 0, shareServices: 0,
    };
    previewDeviceAdditions.push(device);
    return device;
  },
  /** `removeOnDevice` is true: this device cannot take its own key out of the other one. */
  async forgetDevice(id: string): Promise<{ removeOnDevice: boolean; pending: boolean }> {
    if (native) return call("forgetDevice", { id });
    const index = previewDeviceAdditions.findIndex(device => device.id === id);
    if (index >= 0) previewDeviceAdditions.splice(index, 1);
    const known = previewDeviceList(Date.now()).devices.find(device => device.id === id);
    if (known && known.online !== true) {
      previewLeaving.push({ id, name: known.name, kind: known.kind });
      return { removeOnDevice: false, pending: true };
    }
    return { removeOnDevice: false, pending: false };
  },
  /** Brings back a device forgotten while it was out of reach. */
  async undoForgetDevice(id: string): Promise<void> {
    if (native) return call("undoForgetDevice", { id });
    const index = previewLeaving.findIndex(device => device.id === id);
    if (index >= 0) previewLeaving.splice(index, 1);
  },
  /** Stops asking a device forgotten out of reach to take this Mac's key out. */
  async dropForgetDevice(id: string): Promise<void> {
    if (native) return call("dropForgetDevice", { id });
    const index = previewLeaving.findIndex(device => device.id === id);
    if (index >= 0) previewLeaving.splice(index, 1);
  },
  async removePeer(id: string): Promise<void> {
    if (native) return call("removePeer", { id });
    const controller = previewControllerList().find(item => item.id === id);
    if (!controller) throw "notPaired";
    previewControllers = previewControllerList().filter(item => item.id !== id);
    previewLogList().unshift({
      time: Math.floor(Date.now() / 1000), peer: id, name: controller.name, request: "removePeer", outcome: "ok",
    });
  },
  /** One administrator prompt turns on Remote Login, allows this user, and lets only keys in. */
  async enableRemoteAccess(): Promise<RemoteAccess> {
    if (native) return call("enableRemoteAccess");
    await new Promise(resolve => setTimeout(resolve, 900));
    if (previewQuery.has("remote-fails") && previewAccess.remoteLogin === "off") throw "remoteLoginStillOff";
    Object.assign(previewAccess, { remoteLogin: "on", passwordLogin: "blocked", userAllowed: true, managedFile: true, managedCurrent: true, sshProtected: true });
    return { ...previewAccess };
  },
  /** Turns Remote Login off. The protection file stays for the next time it is on. */
  async disableRemoteAccess(): Promise<RemoteAccess> {
    if (native) return call("disableRemoteAccess");
    Object.assign(previewAccess, { remoteLogin: "off" });
    return { ...previewAccess };
  },
  async openSharingSettings(): Promise<void> {
    if (native) return call("openSharingSettings");
    // A preview acts as if the user turned Remote Login on and allowed themselves there.
    Object.assign(previewAccess, { remoteLogin: "on", userAllowed: true, passwordLogin: previewAccess.passwordLogin === "unknown" ? "allowed" : previewAccess.passwordLogin });
  },
  /** Whether Screen Sharing is on at this device. */
  async getScreenSharing(): Promise<ScreenSharing> {
    if (native) return call("getScreenSharing");
    return { ...previewScreen };
  },
  /** Whether Screen Sharing is on at another device. The device decides who may read it. */
  async remoteScreenSharing(id: string): Promise<ScreenSharing> {
    if (native) return call("remoteCall", { id, request: { command: "getScreenSharing" } });
    if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
    // `?remote-screen=denied` is a device that has not allowed its screen to this one.
    if (previewQuery.get("remote-screen") === "denied") throw "notPermitted";
    return previewRemoteScreen();
  },
  /** One administrator prompt turns on Screen Sharing. Only the person at this device does it. */
  async enableScreenSharing(): Promise<ScreenSharing> {
    if (native) return call("enableScreenSharing");
    await new Promise(resolve => setTimeout(resolve, 900));
    if (previewQuery.has("screen-fails") && !previewScreen.on) throw "screenStillOff";
    Object.assign(previewScreen, { on: true, userAllowed: true });
    return { ...previewScreen };
  },
  async openScreenSharingSettings(): Promise<void> {
    if (native) return call("openScreenSharingSettings");
    // A preview acts as if the user turned Screen Sharing on and allowed themselves there.
    Object.assign(previewScreen, { on: true, userAllowed: true });
  },
  /** Opens the screen of a device that this one controls, in Screen Sharing. macOS asks for the password of the account. */
  async openScreen(id: string): Promise<void> {
    if (native) return call("openScreen", { id });
    if (!previewRemoteScreen().on) throw "screenOpenFailed";
  },
  async cutAllAccess(): Promise<void> {
    if (native) return call("cutAllAccess");
    previewControllers = [];
    previewLogList().unshift({
      time: Math.floor(Date.now() / 1000), peer: null, name: null, request: "cutAll", outcome: "ok",
    });
  },
  /** The entries of the log, newest first. */
  async getRemoteLog(): Promise<RemoteLogEntry[]> {
    return native ? call("getRemoteLog") : previewLogList().map(entry => ({ ...entry }));
  },
  async detectProxyApps(): Promise<ProxyInstalls> {
    // A preview shows a running Claude App with `?app-running`, and Codex Code installed with `?codex-code`.
    return native ? call("detectProxyApps") : {
      claudeCode: true, claudeApp: true, codexCode: previewQuery.has("codex-code"), codexApp: true,
      claudeAppRunning: previewQuery.has("app-running"), codexAppRunning: false,
    };
  },
  /** Opens a proxy client. One that leaves through the Pass-through of a device needs Control there and that Pass-through on. */
  async launchProxyApp(id: string): Promise<void> {
    if (native) return call("launchProxyApp", { id });
    const app = loadPreviewPreferences().proxy.apps.find(candidate => candidate.id === id);
    if (app?.route.kind === "hubPassThrough") {
      const { hub: id, via } = app.route;
      const hub = (await desktop.getHubShares()).find(entry => entry.hub === id);
      if (via) {
        if (!hub?.shares.bridged?.some(entry => entry.device === via && entry.passThrough)) throw "hubNotShared";
        if (!hub.ready[`via:${via}:passthrough`]) throw "hubChannelUnavailable";
        return;
      }
      if (!hub?.shares.passThrough) throw "hubNotShared";
      if (!hub.shares.passThroughOn) throw "passThroughOffOn";
      if (!hub.ready.passthrough) throw "hubChannelUnavailable";
    }
    if (app?.route.kind === "devicePlan") {
      const shared = await desktop.remoteSharedProviders(app.route.device);
      if (!shared.control) throw "passThroughNeedsControl";
      if (!shared.passThrough) throw "passThroughOffOn";
    }
  },
  async getProviderTemplates(): Promise<ProviderTemplate[]> {
    return native ? call("getProviderTemplates") : previewTemplates;
  },
  /** On another device, the answer has the public fields only. */
  async getProviderServers(): Promise<ProviderServerState[]> {
    if (native) return call("getProviderServers");
    const statuses = previewProviderStatuses();
    return loadPreviewPreferences().providers.map((server, index) => ({
      ...server, on: statuses[index].on, hasKey: previewProviderKeys.has(server.id), sessions: 0, error: null,
      elapsedSeconds: statuses[index].elapsedSeconds,
    }));
  },
  async suggestProviderPort(): Promise<number | null> {
    if (native) return call("suggestProviderPort");
    previewGate("suggestProviderPort");
    const { providers, proxy } = loadPreviewPreferences();
    for (let port = 8900; port <= 9100; port++) {
      if (port !== proxy.port && providers.every(server => server.port !== port)) return port;
    }
    return null;
  },
  /** Answers the server as saved, with its id. It never carries a key. */
  async saveProviderServer(server: ProviderServer): Promise<ProviderServer> {
    if (native) return call("saveProviderServer", { server });
    previewGate("saveProviderServer");
    const current = loadPreviewPreferences();
    if (server.port === current.proxy.port || current.providers.some(other => other.id !== server.id && other.port === server.port)) {
      throw "providerPortTaken";
    }
    const saved = { ...server, id: server.id || `p-${Math.random().toString(16).slice(2, 14).padEnd(12, "0")}` };
    savePreview(preferences => ({
      ...preferences,
      providers: preferences.providers.some(other => other.id === saved.id)
        ? preferences.providers.map(other => (other.id === saved.id ? saved : other))
        : [...preferences.providers, saved],
    }));
    return saved;
  },
  /** Deletes the server with its key. */
  async deleteProviderServer(id: string): Promise<void> {
    if (native) return call("deleteProviderServer", { id });
    previewGate("deleteProviderServer");
    previewProviderKeys.delete(id);
    previewProvidersOn.delete(id);
    savePreview(preferences => ({ ...preferences, providers: preferences.providers.filter(server => server.id !== id) }));
  },
  /** Stores the key in the Keychain. No call ever answers a key. */
  async setProviderKey(id: string, key: string): Promise<void> {
    if (native) return call("setProviderKey", { id, key });
    previewGate("setProviderKey");
    if (!key.trim() || /\s/.test(key.trim())) throw "providerKeyInvalid";
    previewProviderKeys.add(id);
  },
  async hasProviderKey(id: string): Promise<boolean> {
    if (native) return call("hasProviderKey", { id });
    previewGate("hasProviderKey");
    return previewProviderKeys.has(id);
  },
  async deleteProviderKey(id: string): Promise<void> {
    if (native) return call("deleteProviderKey", { id });
    previewGate("deleteProviderKey");
    previewProviderKeys.delete(id);
  },
  /** With `key` when the user just typed one, else with the saved key. A preview fails with `?provider-test=<error>`. */
  async testProvider(server: ProviderServer, key: string | null): Promise<ProviderTest> {
    if (native) return call("testProvider", { server, key });
    previewGate("testProvider");
    await new Promise(resolve => setTimeout(resolve, 600));
    const fallback = previewTemplates.find(template => template.id === server.template)?.modelList ?? [];
    const side = (url: string | null, models: string[]) => url ? models : [];
    const error = previewQuery.get("provider-test") as ProviderTest["error"];
    if (error) return { ok: false, anthropicModels: side(server.anthropicUrl, fallback), responsesModels: side(server.responsesUrl, fallback), error };
    // OpenRouter names its models differently on each side, and lists hundreds of them.
    const listed = server.template === "openrouter" ? previewOpenRouter() : { anthropic: [...fallback, "preview-model"], responses: [...fallback, "preview-model"] };
    return { ok: true, anthropicModels: side(server.anthropicUrl, listed.anthropic), responsesModels: side(server.responsesUrl, listed.responses), error: null };
  },
  async setProviderActive(id: string, active: boolean): Promise<ProviderStatus[]> {
    if (native) return call("setProviderActive", { id, active });
    previewGate("setProviderActive");
    if (!active) previewProvidersOn.delete(id);
    else if (!previewProvidersOn.has(id)) previewProvidersOn.set(id, performance.now());
    return previewProviderStatuses();
  },
  async getProviderLog(): Promise<ProviderLogEntry[]> {
    if (native) return call("getProviderLog");
    previewGate("getProviderLog");
    const now = Math.floor(Date.now() / 1000);
    return [...previewProvidersOn.keys()].map((server, index): ProviderLogEntry => ({
      id: index, time: now - index * 40, server, launch: "preview", method: "POST", path: "/anthropic/v1/messages",
      status: 200, bytesIn: 2048, bytesOut: 18_432,
    }));
  },
  /**
   * Every provider server of the controlled device `id`, whether its Pass-through runs, and whether this Mac has Control there.
   * A preview: `studio` gave Control and has a Kimi server for both clients and a DeepSeek server for Claude Code only, and
   * `?providers-off` gives it none. Its Pass-through runs while its proxy tool runs. With `?route-samples`, `lab` has an
   * OpenRouter server and gave no Control, and `old` has a Kimi server.
   */
  async remoteSharedProviders(id: string): Promise<SharedProviders> {
    if (native) return call("remoteCall", { id, request: { command: "getSharedProviders" } });
    if (!previewDevices().devices.some(device => device.id === id)) throw "notPaired";
    const passThrough = previewRemoteStatuses(id).proxy.mode !== "off";
    // `?no-remote-power`: the person at `studio` keeps turning its servers on and off to themselves.
    const remotePower = !(id === "studio" && previewQuery.has("no-remote-power"));
    await new Promise(resolve => setTimeout(resolve, 400));
    const on = (server: string) => previewRemoteProvidersOn.has(`${id} ${server}`);
    const kimi: ProviderModels = { opus: "kimi-k3", sonnet: "kimi-k3", haiku: "kimi-k3", codex: "kimi-k3", codexReview: null, codexSubagent: null };
    const deepseek: ProviderModels = { opus: "deepseek-v4-pro", sonnet: "deepseek-v4-pro", haiku: "deepseek-v4-flash", codex: "", codexReview: null, codexSubagent: null };
    if (id === "lab") {
      return {
        servers: [{ id: "p-lab-openrouter", name: "OpenRouter", template: "openrouter", icon: "openrouter", on: on("p-lab-openrouter"), hasKey: true, anthropic: true, responses: true, models: null }],
        passThrough, control: false, remotePower,
      };
    }
    if (id === "old") {
      return {
        servers: [{ id: "p-old-kimi", name: "Kimi", template: "kimi", icon: "kimi", on: on("p-old-kimi"), hasKey: true, anthropic: true, responses: true, models: kimi }],
        passThrough, control: true, remotePower,
      };
    }
    if (id !== "studio" || previewQuery.has("providers-off")) return { servers: [], passThrough, control: true, remotePower };
    return {
      servers: [
        { id: "p-studio-kimi", name: "Kimi team", template: "kimi", icon: "kimi", on: on("p-studio-kimi"), hasKey: true, anthropic: true, responses: true, models: kimi },
        { id: "p-studio-deepseek", name: "DeepSeek", template: "deepseek", icon: "deepseek", on: on("p-studio-deepseek"), hasKey: true, anthropic: true, responses: false, models: deepseek },
      ],
      passThrough, control: true, remotePower,
    };
  },
  /**
   * Turns the gateway of a provider server of the controlled device `id` on or off. It needs Control there, and it may
   * wait for the person there, whose Keychain may ask first. A preview waits 5 s with `?remote-wait` and fails with
   * `?remote-power=<error>`.
   */
  async remoteSetProviderActive(id: string, server: string, active: boolean): Promise<void> {
    if (native) {
      await call("remoteCall", { id, request: { command: "setProviderActive", args: { id: server, active } } });
      return;
    }
    await new Promise(resolve => setTimeout(resolve, previewQuery.has("remote-wait") ? 5000 : 600));
    if (id === "lab") throw "notPermitted";
    if (id === "studio" && previewQuery.has("no-remote-power")) throw "remotePowerOff";
    const failure = previewQuery.get("remote-power");
    if (failure) throw failure;
    if (active) previewRemoteProvidersOn.add(`${id} ${server}`);
    else previewRemoteProvidersOn.delete(`${id} ${server}`);
  },
  /**
   * The full model list of a provider server of the controlled device `id`, as it lists them with its own key there. It
   * needs Control there and a server that is on. A preview fails with `?remote-models=<error>`.
   */
  async remoteListProviderModels(id: string, server: string): Promise<ProviderModelList> {
    if (native) return call("remoteCall", { id, request: { command: "listProviderModels", args: { id: server } } });
    await new Promise(resolve => setTimeout(resolve, 1200));
    if (!previewRemoteProvidersOn.has(`${id} ${server}`)) throw "providerOff";
    const failure = previewQuery.get("remote-models");
    if (failure) throw failure;
    const listed = Array.from({ length: 40 }, (_, index) => `preview-${id}-model-${index + 1}`);
    return { anthropic: ["kimi-k3", "deepseek-v4-pro", ...listed], responses: ["kimi-k3", ...listed] };
  },
  /** The line that the route of a proxy client runs, with `•••` for a key and `<port>` for a port of each launch. */
  async previewProxyCommand(id: string): Promise<CommandLine> {
    if (native) return call("previewProxyCommand", { id });
    const app = loadPreviewPreferences().proxy.apps.find(candidate => candidate.id === id);
    if (!app) throw "proxyLaunchFailed";
    const tool = app.command ?? builtInClient(app.id)?.command ?? "";
    const proxy = "http://lw:•••@127.0.0.1:<port>";
    switch (app.route.kind) {
      case "plan": return { line: tool, keyed: false };
      case "devicePlan":
      case "hubPassThrough": return { line: `HTTPS_PROXY=${proxy} HTTP_PROXY=${proxy} NO_PROXY=localhost,127.0.0.1,::1 ${tool}`, keyed: true };
      default:
        return app.id === "codex-code"
          ? { line: "LAZY_WORKER_TOKEN=••• codex -c 'model_provider=\"lazyworker\"' -c 'model_providers.lazyworker.base_url=\"http://127.0.0.1:<port>/openai/v1\"'", keyed: true }
          : { line: "ANTHROPIC_BASE_URL=http://127.0.0.1:<port>/anthropic ANTHROPIC_AUTH_TOKEN=••• ANTHROPIC_API_KEY= CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 claude", keyed: true };
    }
  },
  /** Copies that line. The app writes the pasteboard itself: a line with a key goes there whole, marked concealed, and comes back masked. */
  async copyProxyCommand(id: string): Promise<CopiedLine> {
    if (native) return call("copyProxyCommand", { id });
    const { line, keyed } = await desktop.previewProxyCommand(id);
    if (!keyed) return { line, session: null };
    const session = `preview-${previewCopies.length + 1}`;
    const masked = line.replace("<port>", "52044");
    previewCopies.push({ id: session, app: id, at: Math.floor(Date.now() / 1000), line: masked });
    return { line: masked, session };
  },
  /** A preview shows a desktop app whose port was taken with `?lost=port`, and a lost Terminal session with `?lost=key`. */
  async getLostLaunches(): Promise<LostLaunch[]> {
    if (native) return call("getLostLaunches");
    return [...previewLost];
  },
  /** Quits a desktop app whose port was taken after a restart, and opens it again on a new one. */
  async reopenProxyApp(id: string): Promise<void> {
    if (native) return call("reopenProxyApp", { id });
    if (!previewLost.some(entry => entry.client === id && entry.reopen)) throw "reopenNothing";
    await new Promise(resolve => window.setTimeout(resolve, 900));
    previewLost = previewLost.filter(entry => entry.client !== id);
  },
  /** A preview fills a link to near its limit with `?streams=near`, to its limit with `?streams=full`, and lists five devices with `?streams=many`. */
  async getLinkStreams(): Promise<LinkStreams> {
    if (native) return call("getLinkStreams");
    const limit = 512;
    const level = previewQuery.get("streams");
    const busy = level === "full" ? limit : level === "near" ? 431 : 37;
    const devices: Record<string, number> = !previewSessions.has("proxy") ? {}
      : level === "many" ? { studio: 41, old: 12, lab: 8, "0123456789abcdef0123456789abcdef": 3, fedcba9876543210fedcba9876543210: 1 }
      : { "0123456789abcdef0123456789abcdef": busy, fedcba9876543210fedcba9876543210: 3 };
    const hub = previewQuery.has("hub-samples") ? previewControllerList()[0]?.id : undefined;
    return { limit, devices, hubs: hub ? { [hub]: busy } : {} };
  },
  async getProxyCopies(): Promise<ProxyCopy[]> {
    if (native) return call("getProxyCopies");
    return [...previewCopies];
  },
  async revokeProxyCopy(id: string): Promise<void> {
    if (native) return call("revokeProxyCopy", { id });
    const at = previewCopies.findIndex(copy => copy.id === id);
    if (at < 0) throw "copyEnded";
    previewCopies.splice(at, 1);
  },
  /** Opens a proxy client's Code form, or a command of the user's own, with the provider server of its route. */
  async launchWithProvider(id: string, model: string | null): Promise<void> {
    if (native) return call("launchWithProvider", { id, model });
    previewGate("launchWithProvider");
    const app = loadPreviewPreferences().proxy.apps.find(candidate => candidate.id === id);
    if (app && builtInClient(app.id)?.app) throw "providerNeedsCode";
    if (app?.route.kind === "deviceProvider") {
      const shared = await desktop.remoteSharedProviders(app.route.device);
      const { server } = app.route;
      const entry = shared.servers.find(candidate => candidate.id === server);
      if (!shared.control || !entry) throw "providerNotShared";
      if (!entry.on) throw "providerOff";
    }
    if (app?.route.kind === "hubProvider") {
      const { hub: id, server, via } = app.route;
      const hub = (await desktop.getHubShares()).find(entry => entry.hub === id);
      const servers = via ? hub?.shares.bridged?.find(entry => entry.device === via)?.providers : hub?.shares.providers;
      if (!servers?.some(entry => entry.id === server)) throw "hubNotShared";
      if (!hub?.ready[`${via ? `via:${via}:` : ""}provider:${server}`]) throw "hubChannelUnavailable";
    }
    if (app?.route.kind === "provider" && !previewProvidersOn.has(app.route.server)) throw "providerOff";
  },
  async getActivityAccessibility(): Promise<ActivityAccessibility> {
    // A preview shows a missing permission with `?accessibility=required`.
    return native ? call("getActivityAccessibility") : (previewQuery.get("accessibility") as ActivityAccessibility | null) ?? "unsupported";
  },
  async requestActivityAccessibility(): Promise<void> {
    if (native) return call("requestActivityAccessibility");
    previewGate("requestActivityAccessibility");
  },
  /** True on the first launch of a new installation. A preview shows the setup with `?onboarding`. */
  async getFirstRun(): Promise<boolean> {
    return native ? call("getFirstRun") : previewQuery.has("onboarding");
  },
  async getLidStatus(): Promise<LidStatus> {
    // A preview shows a Mac that already stays awake with `?lid-external`.
    return native ? call("getLidStatus") : { supported: true, external: previewQuery.has("lid-external") };
  },
  /** Saves the choice. macOS can ask for an administrator password before it answers. */
  async setLidMode(mode: LidMode): Promise<LidStatus> {
    if (native) return call("setLidMode", { mode });
    await new Promise(resolve => setTimeout(resolve, 500));
    return { supported: true, external: false };
  },
  async getUpdateStatus(): Promise<UpdateStatus> {
    return macApp ? call("getUpdateStatus") : previewUpdate;
  },
  async checkForUpdate(): Promise<UpdateStatus> {
    if (macApp) return call("checkForUpdate");
    await new Promise(resolve => setTimeout(resolve, 700));
    // A preview finds an update with `?update=<version>`.
    previewUpdate = { version: previewQuery.get("update"), checked: Math.floor(Date.now() / 1000) };
    return previewUpdate;
  },
  async onAvailableUpdate(refresh: () => void): Promise<void> {
    if (macApp) await listen("available-update-changed", refresh);
  },
  /** Installs the latest release, which can be newer than the one the notice named, and restarts. */
  async restartToUpdate(): Promise<void> {
    if (macApp) await call("restartToUpdate");
  },
  onFocus(refresh: () => void): void {
    if (native) {
      void getCurrentWindow().onFocusChanged(({ payload: focused }) => {
        if (focused) refresh();
      }).catch(() => window.addEventListener("focus", refresh));
    } else {
      window.addEventListener("focus", refresh);
    }
  },
  async setToolActive(tool: ToolId, active: boolean): Promise<Statuses> {
    if (native) return call("setToolActive", { tool, active });
    previewGate("setToolActive", { tool, active });
    setPreviewActive(tool, active, loadPreviewPreferences());
    return previewStatuses();
  },
  setTheme(theme: Theme): void {
    if (native) void getCurrentWindow().setTheme(theme === "system" ? null : theme).catch(() => {});
  },
};
