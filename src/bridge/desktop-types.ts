// The types and defaults of `desktop`, for the native app and for a browser preview alike.
import { type Language } from "../i18n/messages";
import { type FilesGrant } from "./files";
import { type LiveItem, type LiveRecording, type MeetingLoss, type LiveSegment, type LiveSummary, type LiveVoices, type MeetingFolderPick, type MeetingOrganized, type MeetingSuggested, type Pause } from "./meeting-types";
import { system } from "./system";
import { type ToolId } from "./tools";

/** One stretch of the day, as `HH:MM`. It passes midnight when `end` comes first. */
export type TimeRange = { start: string; end: string };
/** When Activity runs each day. `start` and `end` are the first range; `more` has the others, and an older version sends none. */
export type Schedule = TimeRange & { enabled: boolean; more?: TimeRange[] };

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
  /** When on, opening this desktop app outside Lazy Worker while on a Pass-through route closes and reopens it via Lazy Worker. */
  enforceAppLaunch?: boolean;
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
 * and commands equal to `BuiltIn` in `src-tauri/src/proxy/apps.rs`. The system opens a desktop app, so it has no command.
 */
export const builtInClients = [
  { id: "claude-app", name: "Claude App", icon: "sparkles", tool: "claude", app: true, command: undefined },
  { id: "claude-code", name: "Claude Code", icon: "sparkles", tool: "claude", app: false, command: "claude" },
  { id: "codex-app", name: "Codex App", icon: "terminal", tool: "codex", app: true, command: undefined },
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
/** `authorized`: the one-time administrator permission is in place, so a choice asks for no password. */
export type LidStatus = { supported: boolean; external: boolean; authorized: boolean };
/** `checked` is the time of the last check that got an answer, in seconds since the Unix epoch. */
/** `back`: the waiting version is the stable one, older than the running beta. */
export type UpdateStatus = { version: string | null; back: boolean; checked: number | null };
/** How far an update that installs is: bytes while it downloads (`total` null when unknown), then `installing`. */
export type UpdateProgress = { downloaded: number; total: number | null; installing: boolean };
/**
 * Which built-in tools are on this device, and which desktop apps run now. `Managed` says Lazy Worker opened a running app
 * with the connection its card has now, so it needs no restart. `Routed` is the name an older device gives the same answer.
 */
export type ProxyInstalls = {
  claudeCode: boolean; claudeApp: boolean; codexCode: boolean; codexApp: boolean;
  claudeAppRunning: boolean; codexAppRunning: boolean;
  claudeAppRouted: boolean; codexAppRouted: boolean;
  claudeAppManaged: boolean; codexAppManaged: boolean;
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
 * Every provider server of a paired device, whether its Pass-through runs, and what that device lets this one use.
 * `control` is its permission for the providers, and `usePassThrough` the one for the internet. Read the second with
 * `mayUseInternet`.
 */
export type SharedProviders = {
  servers: SharedProviderServer[]; passThrough: boolean; control: boolean;
  /** Missing from a device of before the two permissions were apart, where `control` stands for both. */
  usePassThrough?: boolean;
  /** Whether the person there lets a device that may use its servers turn them on or off. Missing from an older device: allowed. */
  remotePower?: boolean;
};
/** Whether a paired device lets this one use its internet, and turn it on there. */
export const mayUseInternet = (shared: Pick<SharedProviders, "control" | "usePassThrough">): boolean => shared.usePassThrough ?? shared.control;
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
/** What a report is about (`journal::report::Kind`). */
export type ReportKind = "problem" | "idea";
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
  /** True for what only informs: it shows below the others in one line and is not counted. */
  quiet?: boolean;
};
export type LauncherShortcut = {
  enabled: boolean;
  alt: boolean;
  cmd: boolean;
  ctrl: boolean;
  shift: boolean;
  key: string;
};
/** The keys that `launcher_shortcuts` of `platform/<system>/global_shortcut.rs` puts first. */
export const defaultLauncherShortcut: LauncherShortcut = {
  // The desktop of Linux asks the person about the keys, so they turn them on first.
  enabled: system.name !== "linux",
  alt: true,
  cmd: false,
  ctrl: false,
  shift: system.name !== "macos",
  key: "space",
};
export const defaultWhiteboardShortcut: LauncherShortcut = { ...defaultLauncherShortcut, shift: true, key: "d" };
export type ShortcutConflict = "system" | "inUse" | "unavailable";
export type LauncherPresetStatus = {
  shortcut: LauncherShortcut;
  conflict?: ShortcutConflict;
};
export type LauncherShortcutStatus = {
  shortcut: LauncherShortcut;
  registered: boolean;
  conflict?: ShortcutConflict;
  presets: LauncherPresetStatus[];
};
export type LauncherAction = { id: string; name: string; description?: string };
export type LauncherProvider = { id: string; name: string; template: string; icon: string; on: boolean; hasKey: boolean };
export type LauncherCachedApp = {
  bundleId: string;
  name: string;
  version: string;
  open: boolean;
  badge?: string;
  terminal?: boolean;
  routeThrough?: string;
  routed?: boolean;
  iconPath?: string;
};
export type LauncherDevice = {
  id: string;
  name: string;
  kind: DeviceKind;
  online: boolean | null;
  refusal?: string;
  /** Whether it dials this one, which only a Windows device does. */
  held?: boolean;
  pinnedApps: string[];
  loading: boolean;
  capabilities: string[];
  shellActive: boolean;
  apps: LauncherCachedApp[];
  actions: LauncherAction[];
  passThroughOn?: boolean;
  remotePower: boolean;
  providers: LauncherProvider[];
};
export type LauncherProxyApp = {
  id: string;
  name: string;
  icon: string;
  custom: boolean;
  quickStart: boolean;
  route: ClientRoute;
};
/** The question about a call that waits for the person (`recorder::Prompt`). */
export type MeetingPrompt = {
  key: string;
  app: string;
  /** All of a browser's audio is heard, not only the call. */
  browser: boolean;
  kind: "ask" | "count" | "separate";
  holds: boolean;
  leftMs: number;
  totalMs: number;
};
export type LauncherRecording = {
  id: string;
  paused: boolean;
  seconds: number;
  title?: string;
  app?: string;
};
export type LauncherSnapshot = {
  look: "glass" | "blur" | "plain" | null;
  refreshing: boolean;
  statuses: Statuses;
  quickStart: {
    activity: boolean;
    caffeinate: boolean;
    proxy: boolean;
    canStartSelected: boolean;
    canStopSelected: boolean;
  };
  meetings: {
    supported: boolean;
    recording?: LauncherRecording;
    /** The recordings that wait while another one runs. */
    held?: LauncherRecording[];
    /** The question of the meeting card. */
    prompt?: MeetingPrompt;
    floatingHidden: boolean;
    vaultUnlocked: boolean;
  };
  proxyApps: LauncherProxyApp[];
  proxyInstalls: ProxyInstalls;
  providers: LauncherProvider[];
  localActions: LauncherAction[];
  devices: LauncherDevice[];
  mirrors: { deviceId: string; bundleId: string }[];
};
export type MirrorAutoClose = "never" | "after10m" | "after30m" | "after1h";
export type Preferences = {
  language: Language | "system";
  theme: Theme;
  /** How long Activity runs. In Schedule mode `schedule.enabled` is on. */
  activityRun: RunFor;
  schedule: Schedule;
  quickStart: Record<ToolId, boolean>;
  startToolsOnLaunch: boolean;
  caffeinate: CaffeinateSettings;
  /** Hide Lazy Worker while another app captures the screen. */
  hideWhileSharing: boolean;
  /** What still opens meanwhile, because the person asks for it. */
  launcherWhileSharing: boolean;
  boardsWhileSharing: boolean;
  /** When a mirrored application window opened on this device closes by itself after going unused. */
  mirrorAutoClose: MirrorAutoClose;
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
  /** Which releases the updater installs. Only the person at this device chooses it. */
  updateChannel: UpdateChannel;
  /** Whether this device installs an update by itself when nobody needs it. On by default; only the person here changes it. */
  autoUpdate: boolean;
  /** The provider servers of this Mac. A remote device gets only their id, name, template, icon, and port. */
  providers: ProviderServer[];
  /** Where the app tells the person about something new. */
  notifications: NotificationSettings;
  /** Global keyboard shortcut that opens the floating quick launcher. */
  launcherShortcut: LauncherShortcut;
  whiteboardShortcut: LauncherShortcut;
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
/** `claude` is Claude Code, the program of the person with its own session: it writes the summaries only. */
export type MeetingPlan = "chatgpt" | "copilot" | "claude";
/** The part of a meeting that a copy takes. */
export type MeetingCopy = "summary" | "transcript";

/** `model` of a plan is left out for the suggested one of the job, and `suggested` marks one of a provider (OpenRouter): both go on to the newest of its family. `unset`: not chosen yet, so summaries wait and nothing leaves the device. */
export type MeetingEngine = { kind: "unset" } | { kind: "plan"; plan: MeetingPlan; model?: string } | { kind: "provider"; server: string; model: string; suggested?: boolean };
export type MeetingEffort = "low" | "medium" | "high";
/** An engine and how much it thinks (`null`: the model's own). The two jobs each have one: `format` (live formatting) and `summary`. */
export type MeetingProfile = { engine: MeetingEngine; effort: MeetingEffort | null };
/** A trial summary ("Guardarlo como prueba"): written beside the summary of the meeting, kept in memory until "Usar este" or "Descartar". */
export type MeetingTrial = { state: "working" | "ready" | "failed"; code: string | null; summary: LiveSummary | null; profile: MeetingProfile };
export type MeetingRole = "format" | "summary" | "slides";
/** A model that a plan or a server lists. `efforts` is empty for a model that does not reason, and the effort control hides. */
/** `sees`: whether the model reads images, when its service says so (shared screens need it); absent when unknown. */
export type MeetingModel = { id: string; name: string; efforts: MeetingEffort[]; cost?: MeetingModelCost; own?: MeetingOwnFit; router?: MeetingRouter; sees?: boolean };
/** What OpenRouter says of a model: it costs nothing, it has an endpoint that keeps no prompt (zero data retention), what it reads, and what it is. */
export type MeetingRouter = { free: boolean; zdr: boolean; /** The most tokens it reads. */ context?: number; /** The first words of OpenRouter's description of it (text only). */ about?: string };
/** What is left on an OpenRouter account: its credits in US dollars, and the requests to free models left today of the day's limit. `null` is not known. */
export type MeetingBalance = { credits: number | null; freeLeft: number | null; freeLimit: number | null };
/** What a model of the person's own server (Ollama, LM Studio) can do: its longest context in tokens, and why each job may not use it. */
export type MeetingOwnFit = { context: number; format: string | null; summary: string | null; slides: string | null };
/** What a model costs in a Copilot plan, as its list says it: `multiplier` premium requests for one request (0 is included), or credits for a million tokens read (`input`) and written (`output`). */
export type MeetingModelCost = { multiplier: number | null; input: number | null; output: number | null };
/** How much of a plan is left: the measure with the least left. `resetsAt` is in seconds since the Unix epoch. */
export type MeetingUsage = { left: number; window: "credits" | "session" | "week"; resetsAt: number | null; unlimited: boolean };
/** What happens when a plan has less than `percent` left: nothing, the bell says it, or the plan is not used. */
export type MeetingPlanLimit = { action: "off" | "warn" | "stop"; percent: number };
/** Where everything Meetings sends to the internet leaves: this device, a controlled device, or a Hub (direct or bridged). */
export type MeetingsOutput =
  | { kind: "direct" }
  | { kind: "device"; device: string }
  | { kind: "hub"; hub: string; via?: string };
export type MeetingsSettings = {
  onStart: "ask" | "record";
  /** Seconds between the updates of the running summary, from 30; 0 is off. */
  liveSummarySeconds: number;
  sharedScreens: boolean;
  proposeNames: boolean;
  summaryLanguage: "asSpoken" | "es" | "en";
  /** The person's own instructions for the summary; `null` is the original text (`MeetingsState.summaryInstructions`). */
  summaryInstructions: string | null;
  /** What people speak in the meetings: the transcription writes only in these languages. `auto` is Spanish and English. */
  spokenLanguage: "auto" | "es" | "en" | "pair";
  /** The two languages of `pair` (codes of `spokenPairable`). */
  spokenPair: [string, string];
  /** How the person's own name reads in an export ("Tu voz"); `null` writes "Yo" / "Me". Bounded to 60 characters. */
  ownerName: string | null;
  /** Live formatting of the transcript. */
  format: MeetingProfile;
  /** Whether AI formatting of the transcript runs (live or at the end). On by default. */
  formatEnabled: boolean;
  /** The running summary, the final summary and the title. An older file called it `engine`. */
  summary: MeetingProfile;
  /** Whether running and final summaries are written automatically. On by default. */
  summariesEnabled: boolean;
  /** What looks at the frames of shared screens: a model that reads images. Without one no frame is taken. */
  slides: MeetingProfile;
  /** Correct the text while the meeting runs (more requests and credit). Off, the text is corrected once when the meeting ends. */
  liveFormat: boolean;
  /** A finished meeting gets its type, tags, and folder by itself (on by default). Off, they wait as suggestions. */
  autoOrganize: boolean;
  /** Start the person's own model server (Ollama, LM Studio) when a job needs it, and stop it again when the app started it and nothing else uses it. */
  ownServerStart: boolean;
  /** OpenRouter answers only from endpoints with zero data retention, and its list shows only the models that have one. */
  openrouterZdr: boolean;
  /** The person's own base criteria of Reorganize; `null` is ours (`MeetingEstimate.ours`). Only a text that differs from ours is kept, at most 2000 characters. */
  organizeCriteria: string | null;
  planLimit: MeetingPlanLimit;
  output: MeetingsOutput;
  requireTouchId: boolean;
  relock: "screenLock" | "idle10";
  keepTranscripts: "always" | "days30" | "days7";
  /** The first-use steps are done, or were set aside with Listo. Until then Grabar opens them. */
  firstUseDone: boolean;
};
/** `bytes` is the size of the download and `done` how much has arrived. `disk` is what its files take now, an unfinished one included. `error` is the message key of the last download that failed. */
export type MeetingsModelState = { name: string; status: "missing" | "downloading" | "paused" | "ready"; bytes: number; done: number; disk: number; error: string | null };
export type MeetingModelKind = "transcription" | "voices" | "embedding" | "screens";
/** The sign-in that waits for the person: the code they type at `url`. `failed` is the message key of why it ended. */
export type MeetingPlanFlow = { plan: MeetingPlan; userCode: string; url: string; failed: string | null; secondsLeft: number };
/** The plans: ChatGPT and Copilot sign in inside the app, and Claude Code by itself. No token reaches the view. */
export type MeetingPlanState = { signedIn: boolean; /** As of the last read; `null` while not known. */ usage: MeetingUsage | null };
/** Claude Code on this device. Until `known` the rest says nothing. `tier` is the name of its plan, `pays` a session that bills by use, and `outdated` a version that must be updated first. */
export type MeetingClaudeState = MeetingPlanState & { known: boolean; installed: boolean; outdated: boolean; tier: string | null; pays: boolean };
export type MeetingsPlans = { chatgpt: MeetingPlanState; copilot: MeetingPlanState; claude: MeetingClaudeState; flow: MeetingPlanFlow | null };
/** What the Meetings view reads about this device (`meetings::State`). `reason` says why a device cannot follow meetings. */
export type MeetingsState = {
  supported: boolean;
  reason: "processor" | "systemVersion" | "system" | null;
  detecting: boolean;
  recording: LiveRecording | null;
  /** The recordings that wait while another call is recorded, the last one left first. */
  held?: LiveRecording[];
  models: Record<MeetingModelKind, MeetingsModelState>;
  plans: MeetingsPlans;
  /** The vault: `exists` once the first meeting is made, `locked` until the person proves themselves, `recovery` once a phrase exists, `damaged` when the file is damaged in the middle and opens read-only. */
  vault: { exists: boolean; locked: boolean; recovery: boolean; damaged: boolean; /** The system offers Touch ID now. */ biometrics: boolean };
  /** The original text of the summary instructions. */
  summaryInstructions: string;
  /** The model that each plan suggests for each job, and the effort that goes with it. */
  suggested: { format: Record<MeetingPlan, string>; summary: Record<MeetingPlan, string>; slides: Record<MeetingPlan, string>; effort: Record<MeetingRole, Record<MeetingPlan, MeetingEffort>>; openrouter: Record<MeetingRole, string[]> };
  /** Whether the system lets Lazy Worker use the microphone. */
  microphone: "allowed" | "notAsked" | "denied";
  /** Whether the system already lets the app read the screen. A recording that keeps shared screens explains it first. */
  screenRecording: boolean;
};
/** A pending item of a meeting. `sources` are the ids of the lines of the transcript that it comes from. */
export type MeetingTask = { text: string; owner: string | null; /** The voice of the owner (`v3`, `you`) when it is a person of the meeting: the view shows a chip. */ ownerVoice?: string | null; due: string | null; done: boolean; sources: number[]; unsourced: boolean };
/** A meeting as a line of the library (`meetings::model::Item`). Its text came from a meeting, so the view shows it as text only. */
export type MeetingItem = {
  favorite?: boolean;
  cover?: boolean;
  id: string; title: string; startedAt: number; seconds: number; app: string | null; folder: string | null; tags: string[]; people: string[];
  /** Something waits for the person, such as voices without a name. */
  waiting: boolean;
  /** How many voices with something to say have no name yet. */
  unnamed: number;
  tasks: MeetingTask[];
  /** The name of the call window. It waits for a yes while the title is the recorder's own. */
  suggestedTitle?: string | null;
  /** The AI gave the title: it stands, marked until the person says yes to it, changes it, or closes the meeting. */
  titleSuggested?: boolean;
  /** The title is still the recorder's (program and time): a view names it with `meetingTitle` instead. */
  titleAuto?: boolean;
  /** The one type of the meeting (a key of the list of types), and the series that its window name makes. */
  kind?: string | null;
  series?: string | null;
  /** What the classification proposes while it waits for a yes (the app does not organize by itself, or the person cleared it). */
  suggested?: MeetingSuggested | null;
  /** What the last classification did by itself, so Undo can take it back. */
  organized?: MeetingOrganized | null;
};
/** `types` is the rule of a folder (keys of types that land in it when the app organizes by itself); `auto` says the app made it. */
export type MeetingFolder = { id: string; name: string; parent: string | null; types?: string[]; auto?: boolean };
/** A type of meeting: the key never changes, the names are what each language shows. */
export type MeetingKind = { key: string; en: string; es: string; group?: string | null; base?: boolean };
export type MeetingTag = { name: string; origin: "user" | "system"; aliases: string[]; count: number };
/** The types and tags that the app knows (`meetings::organize::View`). */
export type MeetingOrganization = { kinds: MeetingKind[]; suggestedKinds: MeetingKind[]; tags: MeetingTag[]; canUndo: boolean;
  /** A newer release wrote the registry: it reads here, and every change is refused (`meetingsOrganizationReadOnly`). */
  readOnly: boolean };
export type MeetingPart = "kind" | "tags" | "folder" | "all";
export type MeetingOrganizeOp =
  | { op: "addKind"; name: string; language: "en" | "es" }
  | { op: "renameKind"; key: string; name: string; language: "en" | "es" }
  | { op: "removeKind"; key: string }
  | { op: "acceptKind"; key: string }
  | { op: "dismissKind"; key: string }
  | { op: "renameTag"; from: string; to: string }
  | { op: "mergeTags"; from: string; into: string }
  | { op: "removeTag"; name: string }
  | { op: "accept"; id: string; part: MeetingPart }
  | { op: "dismiss"; id: string }
  | { op: "undo"; id: string };
/** A reorganization: the folders as they would be, where each meeting goes (`null` takes it out of every folder), tag merges, and the type and tags that meetings with no type get. */
export type MeetingProposal = {
  folders: MeetingFolder[];
  moves: Record<string, string | null>;
  merges: { from: string; into: string }[];
  /** Meetings that had no type, by id: the type (a key of the list) and the tags they get; `title` waits as a suggestion. */
  classified: Record<string, { kind: string | null; tags: string[]; title: string | null }>;
  /** The folders as they were when it was proposed: applying it is refused when the person changed them since. */
  base: MeetingFolder[];
  /** Meetings that no rule placed and that did not fit the calls that place them one by one: they stay as they are. */
  leftOut: number;
};
/** What a reorganization would use: `calls` counts the calls that give a type to meetings with none, the call of the folder rules and, at most, the calls that place the meetings no rule places. `ours` is our base criteria in both languages. */
export type MeetingEstimate = { meetings: number; calls: number; quote: { engine: string; model: string; input: number; output: number; credits: number | null }; ours: { en: string; es: string } };
/** `criteria` is the base criteria as the window shows them (`null` is ours); `extra` the instructions for this run, maybe empty. */
export type MeetingReorganizeStep =
  | { step: "estimate"; criteria: string | null; extra: string }
  | { step: "propose"; criteria: string | null; extra: string }
  | { step: "apply"; proposal: MeetingProposal }
  | { step: "undo" };
export type MeetingLibrary = { meetings: MeetingItem[]; folders: MeetingFolder[]; tags: string[] };
/** The filters behind the funnel icon. Times are seconds since the Unix epoch. */
export type MeetingFilter = { folder?: string; tag?: string; person?: string; from?: number; to?: number };
/** A change to a meeting. A field that is left out stays. An empty `folder` takes the meeting out of its folder. */
export type MeetingChange = {
  favorite?: boolean;
  cover?: boolean;
  title?: string; folder?: string; tags?: string[]; people?: string[]; notes?: string;
  /** The person closed the meeting with this suggested title in front of them: it stands from now on. */
  seenTitle?: string;
  /** The type of the meeting (a key of the list of types). */
  kind?: string;
  expectedNotes?: string;
  /** The summary as the person edited it (Tiptap JSON). Empty goes back to the summary of the model. */
  summaryDoc?: string; tasks?: MeetingTask[];
  /** The edits go, and the items come from the summary of the model again. */
  resetSummary?: boolean;
  /** The note about missing audio or text was dismissed (`true`) or brought back. */
  lossesSeen?: boolean;
  /** A line marked as important, or no longer: the summary covers every marked line. */
  mark?: { segment: number; marked: boolean };
};
/** A picture of shared content: when it was shown (milliseconds on the meeting clock) and its size. The page loads it with `meetingPictureUrl`. */
export type MeetingPicture = { id: number; atMs: number; mime: string; width: number; height: number };
/** The names of the voices of a meeting (`meetings::vault::VoicesView`). A name came from the person, or from a known voice (`known`). */
export type MeetingVoices = LiveVoices;
/**
 * What the calls of a meeting used, for one job with one engine and model (`engine::spend::Spent`). `engine` is `local`,
 * `chatgpt`, `copilot` or the name of the provider server. When `measured` is below `calls`, the totals are a lower bound.
 * `credits` is an estimate from the price list of the plan and is absent when no price is known.
 */
export type MeetingUsageLine = {
  job: "format" | "summary" | "classify" | "slides";
  engine: string; model: string;
  calls: number; failed: number; measured: number;
  input: number; output: number; cached: number;
  credits?: number;
};
/** A meeting with everything the document shows (`meetings::vault::Meeting`). */
export type MeetingDocument = MeetingItem & {
  /** Only the summary is kept: the transcript and the pictures are gone. */
  summaryOnly: boolean;
  transcribing?: boolean;
  /** The end-of-meeting pass reads the meeting again now ("Improving the transcript…"). */
  improving?: boolean;
  /** The end-of-meeting pass could not run or failed: the transcript is the live text. */
  improveFailed?: boolean;
  losses?: MeetingLoss[];
  lossesSeen?: boolean;
  /** The losses are worth the note: more than 30 s or 5 % of the meeting, or a failure of unknown extent (the app's rule). */
  lossNote?: boolean;
  /** The times when its recording waited. */
  pauses?: Pause[];
  segments: LiveSegment[];
  summary: LiveSummary | null;
  summaryDoc: string | null;
  /** The person edited the summary or its items. */
  edited: boolean;
  notes: string;
  pictures: MeetingPicture[];
  /** Why there is no picture of a shared screen, when it is known. A word of a newer release may be one this one does not have. */
  noPictures?: string;
  marks: number[];
  /** The lines that the person marked, by segment id. */
  marked: number[];
  voices: MeetingVoices;
  /** What the meeting's calls used, a line for each job, engine and model. Empty when it made none. */
  usage: MeetingUsageLine[];
};
export type SearchHit = { item: MeetingItem; kind: "title" | "properties" | "summary" | "notes" | "transcript"; snippet: string; segment: number | null; meaning: boolean };
/** `meaning` says the query was also read by meaning, and `pending` how many meetings wait for the index. */
export type SearchAnswer = { hits: SearchHit[]; meaning: boolean; pending: number };
export type { LiveItem, LiveSegment, LiveSummary, MeetingFolderPick, MeetingOrganized, MeetingSuggested };
/** A voice that this device knows. Its name came from the person or from a meeting, so it is shown as text only. */
export type MeetingVoice = { id: string; name: string };
/** The reading of the person's own voice ("Tu voz"): where it is, how loud they are, and why it failed (a message key). */
/** The input that can record: a stable id (what the person's choice is kept by) and its name. */
export type VoiceInput = { id: string; name: string };
/**
 * How the window of "Tu voz" stands. `ready`: the input is open and the window listens; `heard` holds the words of the last
 * seconds, and `heardCount` tells a new reading from the same words. A reading that ends without a voiceprint goes back to
 * `ready` with its `error`. `failed`: the microphone cannot be used.
 */
export type VoiceReading = {
  state: "idle" | "asking" | "connecting" | "ready" | "working" | "done" | "failed";
  level: number;
  /** Seconds of audio that a measure would take now. */
  seconds: number;
  heard: string;
  heardCount: number;
  /** Whether the speech model is loaded, so words can be heard. */
  hearing: boolean;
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
/** Stable installs tested releases only; Beta also the betas, which bring new features first. */
export type UpdateChannel = "stable" | "beta";
export type MailboxParty = { device: string } | { peer: string };
/**
 * The one conversation with a device. The app keeps it apart by who opens the link: `device` is what goes through this
 * device's control of it, and `peer` what goes through its control of this one.
 */
export type MailboxWith = { id: string; device: boolean; peer: boolean };
/** The sides that a conversation has, the one that this device opens first. */
export function mailboxParties({ id, device, peer }: MailboxWith): MailboxParty[] {
  return [...(device ? [{ device: id }] : []), ...(peer ? [{ peer: id }] : [])];
}
/** What a paste sent from the pasteboard: copied files and folders, a picture as a PNG file, or nothing. */
export type MailboxPasted = { sent: "files" | "image" | "none"; count: number };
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
export type CapabilityId = "tools" | "awake" | "passThrough" | "providers" | "hub" | "applications" | "actions" | "mailbox" | "meetings" | "screen" | "useApplications";
/** The module that declares a capability, under which the capability window lists it. */
export type CapabilityModule = "tools" | "awake" | "ai" | "applications" | "actions" | "mailbox" | "meetings" | "screen";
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
  permissions: Record<ControllerPermission, boolean> & { level: AccessLevel };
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
/** `badge` is what the Dock of that device shows on the application's icon (the count of what waits there), when it shows one. `terminal` marks a terminal program: using it from here needs the shell that only the person at that device turns on. */
/**
 * Where the desktop app of an AI client leaves its device when it opens there: by the route saved in Open my apps there,
 * through the device named `through` (empty when that device does not know its name). `routed` says that the copy that
 * runs now opened by that route.
 */
export type RemoteAppRoute = { through: string; routed: boolean };
export type RemoteApp = { bundleId: string; name: string; version: string; open: boolean; badge?: string; terminal?: boolean; route?: RemoteAppRoute };
/**
 * What a device lets another one do with its applications in a window there: whether its system can share them, and the two
 * permissions it needs. `signOut` says that what the person allowed starts with their next session there.
 */
export type AppMirrorStatus = { supported: boolean; screenRecording: boolean; accessibility: boolean; signOut?: boolean };
export type AppMirrorPermission = "screenRecording" | "accessibility";
/** An application of the device `id` that is shown in a window here. */
export type AppMirror = { id: string; bundleId: string };
/** Whether the device prioritizes smoothness while an application of another one shows here, and whether its one-time administrator step is done. */
export type SmoothMirror = { on: boolean; ready: boolean };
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
  /** It has no server to dial: it keeps a link open to this device, and everything goes through it. */
  held?: boolean;
  /** `null` until the first reachability check ends. */
  online: boolean | null;
  /** Why a device that is there does not let this Mac in: it removed this Mac, or its remote access is off. */
  refusal?: "denied" | "remoteOff" | null;
  /** The Lazy Worker version the device last reported, kept for when it does not answer. Nothing before its first session. */
  lastVersion?: string | null;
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
/** Stands in `noProviders` for every provider server, those added later too. */
export const everyProvider = "every-provider";
/** Whether a share lends any provider, and whether it lends the server `id`. */
export const lendsProviders = (share: HubShare): boolean => !share.noProviders?.includes(everyProvider);
export const lendsProvider = (share: HubShare, id: string): boolean => lendsProviders(share) && !share.noProviders?.includes(id);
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
/** `ours` says that the switch is here and not in the settings of the system. */
export type ScreenSharing = { on: boolean; userAllowed: boolean | null; ours?: boolean };
/** Whether this device lets another one pair with it. `expires` is Unix seconds. */
/** `paired` is the id of the device that came in with the code of the last window, once that window is closed. `refused` says
 * that it was not saved, because an old entry with another key has to go first: the one here or the one there. */
export type PairingState = { open: boolean; expires: number | null; attemptsLeft: number; paired?: string; refused?: "pairingKnownHere" | "pairingKnownThere" };
/** What this device shows while it waits for another one to pair. `account` is the name the other device types. */
export type OpenedPairing = { code: string; account: string; expires: number };
/** A device that announced an SSH server on this network. */
export type DiscoveredDevice = {
  name: string; host: string; port: number;
  /** What its open pairing window announced on this network. It is a hint: the code is still needed to pair. */
  pairing: {
    account: string; id: string;
    /** It has no server to dial, so it opens the link to this device itself once the code is typed here. */
    dials?: boolean;
  } | null;
};
/** What a pairing grants: its level. Screen is one capability of it. */
export type PairingPermissions = { level: AccessLevel };
export type ShareCounts = { passThrough: number; providers: Record<string, number> };
export type DevicesOverview = {
  thisDevice: {
    /** Empty when the system gives no name. */
    name: string;
    kind: DeviceKind;
    remoteAccess: RemoteAccess;
    /** Whether the system has the SSH client that reaches other devices. Windows can come without it. */
    sshClient: boolean;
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
    /** The level the window offers when the person says a new device is their own. The person at this device chooses it. */
    recommendedLevel: AccessLevel;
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

// The sample workspace is already set up unless the preview is testing a fresh profile.
const preparedPreview = !new URLSearchParams(location.search).has("first-use");
/** `?claude=expired`: the sample writes its summaries with Claude Code, whose session ended. */
/** `?meetings=copilot`: the sample writes its summaries with a Copilot plan (Claude Sonnet 5.5, medium effort). */
// `?meetings=copilot` has the Copilot plan as the engine, and `?meetings=models-ready` too, since nothing may be missing there.
const previewClaude = new URLSearchParams(location.search).get("claude") === "expired";
const previewCopilot = ["copilot", "models-ready"].includes(new URLSearchParams(location.search).get("meetings") ?? "");

export const defaults: Preferences = {
  language: "system",
  theme: "system",
  activityRun: { mode: "timer", seconds: 900, pid: null },
  schedule: { enabled: false, start: "09:00", end: "17:00", more: [] },
  quickStart: { activity: false, caffeinate: false, proxy: false, meetings: false },
  startToolsOnLaunch: true,
  hideWhileSharing: true,
  launcherWhileSharing: true,
  boardsWhileSharing: true,
  mirrorAutoClose: "never",
  lidAwake: "sleep",
  activityAwake: "charger",
  pinned: [],
  lastUsed: { activity: null, caffeinate: null, proxy: null, meetings: null },
  seenVersion: null,
  updateChannel: "stable",
  autoUpdate: true,
  providers: [],
  notifications: { mode: "system", sound: true, soundName: "pop" },
  launcherShortcut: { ...defaultLauncherShortcut },
  whiteboardShortcut: { ...defaultWhiteboardShortcut },
  caffeinate: {
    mode: "untilStopped",
    flags: { i: false, d: false, m: false, s: true, u: false },
    seconds: 1800,
    pid: null,
  },
  meetings: {
    onStart: "record",
    liveSummarySeconds: 600,
    sharedScreens: preparedPreview,
    proposeNames: preparedPreview,
    summaryLanguage: "asSpoken",
    summaryInstructions: null,
    spokenLanguage: "auto",
    spokenPair: ["es", "en"],
    ownerName: null,
    format: { engine: { kind: "unset" }, effort: null },
    formatEnabled: true,
    summary: previewClaude ? { engine: { kind: "plan", plan: "claude" }, effort: "medium" } : previewCopilot ? { engine: { kind: "plan", plan: "copilot", model: "claude-sonnet-5.5" }, effort: "medium" } : { engine: { kind: "unset" }, effort: null },
    summariesEnabled: true,
    slides: { engine: { kind: "unset" }, effort: null },
    liveFormat: false,
    autoOrganize: true,
    ownServerStart: true,
    openrouterZdr: false,
    organizeCriteria: null,
    planLimit: { action: "warn", percent: 20 },
    output: { kind: "direct" },
    requireTouchId: false,
    relock: "screenLock",
    keepTranscripts: "always",
    firstUseDone: preparedPreview,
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

/** An open app of this device (with its bundle id) or another running process. */
export type RunningProcess = { pid: number; name: string; bundleId?: string };
