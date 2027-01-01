// The sample device of Meetings: models, plans, the vault, the library, and the voice of the person.
import type { LiveRecording } from "../meeting-types";
import {
  type MeetingEstimate, type MeetingOrganization, type MeetingOrganizeOp, type MeetingProposal, type MeetingReorganizeStep,
  type MeetingChange, type MeetingDocument, type MeetingFilter, type MeetingFolder, type MeetingLibrary, type MeetingModel, type MeetingBalance, type MeetingEffort,
  type MeetingModelKind, type MeetingPlan, type MeetingPlanFlow, type MeetingVoice, type MeetingVoices, type MeetingsModelState,
  type MeetingsPlans, type MeetingsSettings, type MeetingsState, type SearchAnswer, type VoiceInput, type VoiceReading,
  type MeetingEngine, type MeetingTrial,
} from "../desktop-types";
import { organization, organize, reorganize } from "./organization";
import { PreviewLibrary, sampleKnownVoices } from "../meeting-library-sample";
import { previewMeetingReason, previewStatus } from "./awake";
import { previewQuery } from "./base";
import { previewedSystem, previewGate } from "./gate";
import { type Language, messages } from "../../i18n/messages";
import { loadPreviewPreferences, savePreview } from "./preferences";
import { recordNotification } from "./system";
import type { MeetingSource } from "../meeting-types";
import type { MeetingSpeakerTarget } from "../desktop";
import { sampleSegments, sampleSummary, sampleVoices } from "../meeting-sample";

/** The sample device has not been asked for the microphone with `?first-use`, and has refused it with `?mic-denied`. */
let previewMicrophone: MeetingsState["microphone"] = previewQuery.has("mic-denied") ? "denied" : previewQuery.has("first-use") ? "notAsked" : "allowed";
/** Whether the preview made a recovery phrase. It lasts until the page reloads. */
let previewRecovery = false;
/** When the preview started a recording, if one runs. It lasts until the page reloads. */
type Sample = {
  startedAt: number; pausedAt?: number; id: string; source: string; interrupted: boolean; partial: boolean;
  screens: boolean; names: boolean; resumeMs: number; voices: MeetingVoices;
};
let previewRecording: Sample | undefined;
const elapsed = (recording: Sample) => (recording.pausedAt ?? Date.now()) - recording.startedAt;
let nextMeeting = 32768;
/** The plans of a sample device: a plan signs in four seconds after its code shows. */
// `?meetings=models-ready` is signed in to Copilot too: it writes the summaries there (`desktop-types.ts`).
const previewPlans = { chatgpt: previewQuery.get("meetings") === "chatgpt", copilot: ["copilot", "models-ready"].includes(previewQuery.get("meetings") ?? "") };
/** Claude Code on the sample device: `?claude=ready`, `?claude=signed-out`, `?claude=expired` (it writes the summaries), `?claude=old` (its version must be updated), or not installed. It is ready some seconds after its terminal opens. */
const previewClaude = { installed: ["ready", "signed-out", "expired", "old"].includes(previewQuery.get("claude") ?? ""), outdated: previewQuery.get("claude") === "old", signedIn: previewQuery.get("claude") === "ready", opened: undefined as number | undefined };
let previewFlow: { plan: MeetingPlan; startedAt: number } | undefined;
/**
 * The sample models: `?meetings=models-ready` has them all, and `?meetings=models-missing` has none of the transcription,
 * with slow downloads that already run, to watch Meetings prepare itself. A download of the sample takes a few seconds and can be paused,
 * cancelled and deleted.
 */
type PreviewModel = { name: string; bytes: number; seconds: number; ready: boolean; moved: number; running: number | undefined };
const previewModelsReady = previewQuery.get("meetings") === "models-ready";
const previewModelsMissing = previewQuery.get("meetings") === "models-missing";
/** What Meetings needs to record downloads by itself from the launch, as in the app. */
const previewStart = previewModelsMissing ? Date.now() : undefined;
const mac = previewedSystem().name === "macos";
const previewModels: Record<MeetingModelKind, PreviewModel> = {
  transcription: { name: "Cohere Transcribe 2.0", bytes: 2_356_239_852, seconds: previewModelsMissing ? 24 : 2, ready: !previewModelsMissing, moved: 0, running: previewStart },
  voices: {
    name: mac ? "pyannote community-1 · WeSpeaker ResNet34 · Silero VAD · Conv-TasNet · Nemotron 3" : "pyannote · WeSpeaker ResNet34 · Silero VAD",
    bytes: mac ? 177_995_409 : 66_825_643, seconds: previewModelsMissing ? 12 : 1, ready: !previewModelsMissing, moved: 0, running: previewStart,
  },
  embedding: { name: "EmbeddingGemma 300M (Gemma 3)", bytes: 333_590_944, seconds: previewModelsMissing ? 20 : 2, ready: previewModelsReady, moved: 0, running: previewStart },
  screens: { name: "YuNet", bytes: 232_589, seconds: 1, ready: previewModelsReady, moved: 0, running: undefined },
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
/** The sample library of the preview, made on first use. `?meetings=locked` starts with the vault locked, `?meetings=empty` with no meeting, `?meetings=single` with one meeting that has no type, tags or folder. */
let previewMeetings: PreviewLibrary | undefined;
/** The voices that the sample device knows from earlier meetings. */
const previewKnownVoices = sampleKnownVoices;
/** The sample device's own voice and glossary, and when the sample reading began (it takes six seconds, not thirty). */
/** The sample reading takes this long (a real one takes 30 s). */
/** How fast the sample person reads, in words a second. */
const PREVIEW_WORDS_PER_SECOND = 2.5;
const previewVoiceInputs: VoiceInput[] = [{ id: "built-in", name: "MacBook Pro Microphone" }, { id: "usb", name: "USB headset" }, { id: "desk", name: "Desk speakerphone" }];
const previewMyVoice: {
  enrolled: boolean; open: boolean; device: string | null; language: Language; started: number | undefined; listening: number | undefined;
  finished: number | undefined; error: string | null; gone: boolean; count: number;
} = { enrolled: false, open: false, device: null, language: "en", started: undefined, listening: undefined, finished: undefined, error: null, gone: false, count: 0 };
let previewGlossary: string[] = ["Kubernetes", "Laura Pérez"];
let previewKeyMissing = previewQuery.get("meetings") === "key-missing";
let previewLocked = previewQuery.get("meetings") === "locked" || previewKeyMissing;
const previewLibrary = (): PreviewLibrary => {
  if (!previewMeetings) {
    previewMeetings = new PreviewLibrary();
    if (previewQuery.get("meetings") === "empty") previewMeetings.meetings = [];
    if (previewQuery.get("meetings") === "single") {
      const [first] = previewMeetings.meetings;
      previewMeetings.meetings = [Object.assign(first, { title: "Reunión de Teams", titleAuto: true, kind: null, tags: [], folder: null, suggested: null, suggestedTitle: null, organized: null, app: "teams" })];
      previewMeetings.folders = [];
    }
  }
  return previewMeetings;
};
const previewLibraryOpen = (): PreviewLibrary => {
  if (previewLocked) throw "meetingsLocked";
  return previewLibrary();
};
function previewPlanState(): MeetingsPlans {
  if (previewClaude.opened !== undefined) {
    const waited = Date.now() - previewClaude.opened;
    if (waited >= 3000) [previewClaude.installed, previewClaude.outdated] = [true, false];
    if (waited >= 7000) previewClaude.signedIn = true;
  }
  if (previewFlow && Date.now() - previewFlow.startedAt >= 4000) {
    if (previewFlow.plan !== "claude") previewPlans[previewFlow.plan] = true;
    previewFlow = undefined;
  }
  const flow: MeetingPlanFlow | null = previewFlow
    ? { plan: previewFlow.plan, userCode: previewFlow.plan === "chatgpt" ? "ABCD-1234" : "WXYZ-5678", url: previewFlow.plan === "chatgpt" ? "https://auth.openai.com/codex/device" : "https://github.com/login/device", failed: null, secondsLeft: 900 }
    : null;
  // `?usage=low` shows a plan with little left.
  const low = previewQuery.get("usage") === "low";
  return {
    chatgpt: { signedIn: previewPlans.chatgpt, usage: previewPlans.chatgpt ? { left: low ? 12 : 64, window: "week", resetsAt: Math.floor(Date.now() / 1000) + 3 * 86400, unlimited: false } : null },
    copilot: { signedIn: previewPlans.copilot, usage: previewPlans.copilot ? { left: low ? 8 : 41, window: "credits", resetsAt: Math.floor(Date.now() / 1000) + 16 * 86400, unlimited: false } : null },
    claude: { known: true, installed: previewClaude.installed, outdated: previewClaude.outdated, signedIn: previewClaude.signedIn, tier: previewClaude.signedIn ? "Max" : null, pays: false, usage: null },
    flow,
  };
}

export async function refreshMeetingPlanUsage(): Promise<MeetingsPlans> {
  return previewPlanState();
}

export async function saveMeetingsSettings(settings: MeetingsSettings): Promise<void> {
  previewGate("saveMeetingsSettings");
  // As the app does: the lock is not turned off while the vault is locked.
  if (previewLocked && loadPreviewPreferences().meetings.requireTouchId && !settings.requireTouchId) throw "meetingsLocked";
  savePreview(current => ({ ...current, meetings: settings }));
}

export async function setMeetingLiveFormat(liveFormat: boolean): Promise<void> {
  previewGate("setMeetingLiveFormat");
  savePreview(current => ({ ...current, meetings: { ...current.meetings, liveFormat } }));
}

export async function setMeetingAutoOrganize(autoOrganize: boolean): Promise<void> {
  previewGate("setMeetingAutoOrganize");
  savePreview(current => ({ ...current, meetings: { ...current.meetings, autoOrganize } }));
}

export async function getMeetingOrganization(): Promise<MeetingOrganization> {
  previewGate("getMeetingOrganization");
  return organization(previewLibraryOpen());
}

export async function organizeMeetings(op: MeetingOrganizeOp): Promise<{ key?: string | null }> {
  previewGate("organizeMeetings");
  return organize(previewLibraryOpen(), op);
}

export async function reorganizeMeetings(step: MeetingReorganizeStep): Promise<MeetingEstimate | MeetingProposal | null> {
  previewGate("reorganizeMeetings");
  if (step.step === "propose") await new Promise(resolve => window.setTimeout(resolve, 1400));
  return reorganize(previewLibraryOpen(), step);
}

/** `?held` plays a recording that waits while another call is recorded. */
let previewWaiting = previewQuery.has("held");
const previewHeld = (): LiveRecording[] => previewWaiting && previewRecording && !previewLocked
  ? [{ id: previewLibrary().meetings.find(item => item.series === "daily norte")?.id ?? "", title: "Daily Norte", seconds: 754, app: "teams", paused: true, held: true, warning: null }] : [];

export async function resumeMeetingRecording(_id: string): Promise<void> {
  previewGate("resumeMeetingRecording");
  previewWaiting = false;
}

export async function splitMeeting(id: string, segment: number): Promise<string> {
  previewGate("splitMeeting");
  return previewLibraryOpen().split(id, segment);
}

export async function joinMeetings(id: string, other: string): Promise<void> {
  previewGate("joinMeetings");
  previewLibraryOpen().join(id, other);
}

export async function getMeetingsState(): Promise<MeetingsState> {
  const reason = previewMeetingReason();
  if (!previewKeyMissing && !loadPreviewPreferences().meetings.requireTouchId) previewLocked = false;
  const models = {
    transcription: previewModel("transcription"),
    voices: previewModel("voices"),
    embedding: previewModel("embedding"),
    screens: previewModel("screens"),
  };
  return {
    supported: reason === null, reason, detecting: previewStatus("meetings").mode !== "off",
    recording: previewRecording === undefined ? null : {
      id: previewRecording.id, seconds: Math.floor(elapsed(previewRecording) / 1000), paused: previewRecording.pausedAt !== undefined,
      warning: previewRecording.interrupted ? "meetingIncomplete" : null,
      app: sourceApp(previewRecording.source), microphoneOnly: previewRecording.source === "microphone",
      partial: previewRecording.partial,
      transcriptionInterrupted: previewRecording.interrupted,
      firstLossMs: previewRecording.partial ? 0 : null,
      sample: { screens: previewRecording.screens, names: previewRecording.names, resumeMs: previewRecording.resumeMs, voices: structuredClone(previewRecording.voices) },
    },
    held: previewHeld(),
    vault: { exists: true, locked: previewLocked, recovery: previewRecovery, damaged: false, biometrics: true },
    summaryInstructions: "You are a careful minute-taker. You write the summary of a meeting from its transcript, for people who were not there.\n\nWhat to write:\n- overview: two or three sentences with what matters most: the result of the meeting, what was decided, what is still open. Leave it empty when the meeting is trivial.\n- topics: group what was said by subject, in the order of the meeting, two to six of them. In each topic give the result, the reasons, the decisions, the questions that stayed open and what is blocked.\n- tasks: what someone has to do. Name the owner and the due date only when the transcript says them, or when the owner is the person who commits to it; never guess them.\n\nHow to write:\n- Write the content, not who said it: not \"Ana said that the budget grew\", but \"The budget grew by 10%\". Never write that something \"was discussed\": write what was concluded.\n- Name a person only when it matters: who decided, who owns a task, who disagreed.\n- Never start two items in a row with the same words, and do not open most points with the same impersonal form (in Spanish, \"Se acordó\", \"Se discutió\"): state the fact itself.\n- Merge related remarks into one point, and related points into one topic: a topic with a single point belongs inside another topic. Leave out small talk and repeats.\n- Each point must make sense on its own, without the others.\n- Write in the third person, in short plain sentences.",
    models,
    suggested: {
      format: { chatgpt: "gpt-6-luna", copilot: "gpt-5-mini", claude: "haiku" }, summary: { chatgpt: "gpt-6.2-sol", copilot: "claude-sonnet-5.6", claude: "sonnet" }, slides: { chatgpt: "gpt-6.2-sol", copilot: "claude-haiku-5.5", claude: "sonnet" },
      effort: { format: { chatgpt: "low", copilot: "low", claude: "low" }, summary: { chatgpt: "low", copilot: "medium", claude: "medium" }, slides: { chatgpt: "low", copilot: "low", claude: "low" } },
      openrouter: { format: ["anthropic/claude-haiku-5.5", "openai/gpt-6-luna"], summary: ["openai/gpt-6.2-sol", "anthropic/claude-sonnet-5.5", "anthropic/claude-haiku-5.5"], slides: ["anthropic/claude-haiku-5.5", "anthropic/claude-sonnet-5.5"] },
    },
    plans: previewPlanState(),
    microphone: previewMicrophone,
    // `?screen-off` shows a device that has not allowed the screen yet.
    screenRecording: !previewQuery.has("screen-off"),
  };
}

export async function askMeetingMicrophone(): Promise<MeetingsState["microphone"]> {
  await new Promise(resolve => setTimeout(resolve, 400));
  previewMicrophone = "allowed";
  return previewMicrophone;
}

export async function getMeetingSources(): Promise<MeetingSource[]> {
  const teams = { key: "teams", name: "Teams", browser: false, shares: true };
  if (previewQuery.has("no-sources")) return [];
  if (previewQuery.has("audio-only-app")) return [{ key: "slack", name: "Slack", browser: false, shares: false }];
  if (previewQuery.has("browser-source")) return [{ key: "chrome", name: "Chrome", browser: true, shares: true }];
  if (previewQuery.has("multiple-sources")) return [teams, { key: "zoom", name: "Zoom", browser: false, shares: true }];
  return [teams];
}

const sourceApp = (source: string): string | null => source === "microphone" || source === "everything" ? null : source;

function makeMeeting(app: string | null): MeetingDocument {
  const id = (++nextMeeting).toString(16).padStart(16, "0");
  return {
    id, title: "", titleAuto: true, startedAt: Math.floor(Date.now() / 1000), seconds: 0, app, folder: null,
    tags: [], people: [], waiting: false, unnamed: 0, tasks: [], summaryOnly: false, segments: [], summary: null,
    summaryDoc: null, edited: false, notes: "", pictures: [], marks: [], marked: [], usage: [], voices: sampleVoices(false, false),
  };
}

export async function createMeetingNotes(): Promise<string> {
  previewGate("createMeetingNotes");
  const meeting = makeMeeting(null);
  previewLibraryOpen().meetings.unshift(meeting);
  return meeting.id;
}

export async function startMeetingRecording(source: string): Promise<void> {
  previewGate("startMeetingRecording");
  if (previewRecording) throw "meetingsBusy";
  const call = (await getMeetingSources()).find(entry => entry.key === source);
  if (sourceApp(source) && !call) throw "meetingSourceUnavailable";
  const prefs = loadPreviewPreferences().meetings;
  if (previewModel("transcription").status !== "ready" || previewModel("voices").status !== "ready") {
    throw "meetingsModelsMissing";
  }
  const meeting = makeMeeting(sourceApp(source));
  previewLibraryOpen().meetings.unshift(meeting);
  const interrupted = previewQuery.has("interrupted");
  const names = !!call?.shares && prefs.proposeNames;
  meeting.voices = sampleVoices(previewQuery.has("names"), names);
  previewRecording = {
    startedAt: Date.now(), id: meeting.id, source, interrupted, partial: interrupted || previewQuery.has("partial"),
    screens: !!call?.shares && prefs.sharedScreens, names, resumeMs: 0, voices: meeting.voices,
  };
}

export async function pauseMeetingRecording(paused: boolean): Promise<void> {
  previewGate("pauseMeetingRecording");
  if (!previewRecording) throw "meetingNoRecording";
  if (paused) previewRecording.pausedAt ??= Date.now();
  else if (previewRecording.pausedAt !== undefined) {
    previewRecording.startedAt += Date.now() - previewRecording.pausedAt;
    delete previewRecording.pausedAt;
  }
}

export async function stopMeetingRecording(): Promise<void> {
  previewGate("stopMeetingRecording");
  if (!previewRecording) return;
  const active = previewRecording;
  const meeting = previewLibraryOpen().meetings.find(item => item.id === active.id);
  previewRecording = undefined;
  if (!meeting) return;
  const seconds = Math.floor(elapsed(active) / 1000);
  meeting.seconds = seconds;
  const resume = active.resumeMs;
  meeting.segments = active.interrupted ? [] : sampleSegments(seconds).filter(line => line.startMs >= resume);
  for (const line of meeting.segments) {
    if (line.speaker) line.speaker = meeting.voices.merged[line.speaker] ?? line.speaker;
  }
  meeting.summary = active.partial ? null : sampleSummary(seconds);
  if (meeting.summary) meeting.summary.live = false;
  if (active.partial) Object.assign(meeting, { losses: [{ startMs: 0, endMs: Math.max(100, resume || seconds * 1000), reason: "model" }], lossNote: true });
  // `?improving` plays the end-of-meeting pass for a few seconds (`=hold` keeps it on, `=fail` ends with the live text).
  const improve = previewQuery.get("improving");
  if (improve !== null && !active.interrupted && !active.partial) {
    const summary = meeting.summary;
    Object.assign(meeting, { improving: true, transcribing: true, summary: null });
    if (improve !== "hold") {
      globalThis.setTimeout(() => Object.assign(meeting, { improving: false, transcribing: false, improveFailed: improve === "fail", summary }), 8000);
    }
  }
}

export async function retryMeetingTranscription(id: string): Promise<void> {
  if (!previewRecording || previewRecording.id !== id || !previewRecording.interrupted) throw "meetingNoRecording";
  previewRecording.interrupted = false;
  previewRecording.resumeMs = elapsed(previewRecording);
}

// As the app does at launch: what Meetings always needs and offers no choice downloads by itself.
if (previewModelsMissing) for (const kind of ["voices", "embedding"] as const) previewModels[kind].running = Date.now();

export async function downloadMeetingModel(model: MeetingModelKind): Promise<void> {
  previewGate("downloadMeetingModel");
  if (previewModel(model).status === "downloading") throw "meetingsModelBusy";
  previewModels[model].running = Date.now();
}

export async function pauseMeetingModel(model: MeetingModelKind): Promise<void> {
  previewGate("pauseMeetingModel");
  previewModelStop(model, true);
}

export async function cancelMeetingModel(model: MeetingModelKind): Promise<void> {
  previewGate("cancelMeetingModel");
  previewModelStop(model, false);
}

export async function deleteMeetingModel(model: MeetingModelKind): Promise<void> {
  previewGate("deleteMeetingModel");
  previewModelStop(model, false);
  previewModels[model].ready = false;
}

export async function testMeetingEngine(): Promise<{ millis: number }> {
  previewGate("testMeetingEngine");
  await new Promise(resolve => setTimeout(resolve, 600));
  return { millis: 640 };
}

export async function getMeetingBalance(server: string): Promise<MeetingBalance | null> {
  previewGate("getMeetingBalance");
  await new Promise(resolve => setTimeout(resolve, 300));
  return server.endsWith("openrouter") ? { credits: 23.85, freeLeft: 1000, freeLimit: 1000 } : null;
}

export async function listMeetingModels(from: { plan: MeetingPlan } | { server: string }): Promise<MeetingModel[]> {
  previewGate("listMeetingModels");
  await new Promise(resolve => setTimeout(resolve, 300));
  if ("plan" in from && from.plan === "claude") {
    return ([["haiku", "Haiku"], ["sonnet", "Sonnet"], ["opus", "Opus"]] as const).map(([id, name]) => ({ id, name, efforts: ["low", "medium", "high"] }));
  }
  // A Copilot plan lists what each model costs, the cheapest first.
  if ("plan" in from && from.plan === "copilot") {
    // `?usage=low` shows an account billed by tokens: two prices for a million tokens.
    const cost = (multiplier: number) => (previewQuery.get("usage") === "low" ? { multiplier: null, input: multiplier * 200 + 10, output: multiplier * 1000 + 50 } : { multiplier, input: null, output: null });
    return [
      { id: "gpt-5-mini", name: "GPT-5 mini", efforts: ["low", "medium", "high"], cost: cost(0), sees: true },
      { id: "gpt-4.1", name: "GPT-4.1", efforts: [], cost: cost(0), sees: false },
      { id: "claude-haiku-5.5", name: "Claude Haiku 5.5", efforts: ["low", "medium"], cost: cost(0.33), sees: true },
      { id: "claude-sonnet-5.5", name: "Claude Sonnet 5.5", efforts: ["low", "medium", "high"], cost: cost(1), sees: true },
      { id: "claude-sonnet-5.6", name: "Claude Sonnet 5.6", efforts: ["low", "medium", "high"], cost: cost(1), sees: true },
      { id: "gpt-6.2-sol", name: "GPT-6.2 Sol", efforts: ["low", "medium", "high"], cost: cost(1), sees: true },
      { id: "claude-opus-5.5", name: "Claude Opus 5.5", efforts: ["low", "medium", "high"], cost: cost(3), sees: true },
    ];
  }
  // OpenRouter says the price of each model, whether it is free and whether it keeps no prompt.
  if ("server" in from && from.server.endsWith("openrouter")) {
    const model = (id: string, name: string, input: number, output: number, zdr: boolean, efforts: MeetingEffort[], context: number, about: string): MeetingModel =>
      ({ id, name, efforts, cost: { multiplier: null, input, output }, router: { free: input === 0 && output === 0, zdr, context, about }, sees: !/glm|intellect|nemo|deepseek/.test(id) });
    return [
      model("z-ai/glm-5.3:free", "Z.ai: GLM 5.3 (free)", 0, 0, true, ["low", "high"], 1_048_576, "GLM-5.3 is a large reasoning model from Z.ai, built for complex software engineering and long tasks of agents."),
      model("prime-intellect/intellect-4:free", "Prime Intellect: Intellect 4 (free)", 0, 0, false, ["low", "high"], 1_048_576, "INTELLECT-4 is a 284B-parameter model from Prime Intellect, post-trained for long-running tasks."),
      model("mistralai/mistral-nemo", "Mistral: Mistral Nemo", 0.029, 0.03, true, [], 131_072, "A 12B model with a context of 128k tokens, built by Mistral with NVIDIA. It is multilingual, Spanish included."),
      model("mistralai/ministral-14b-2512", "Mistral: Ministral 3 14B 2512", 0.2, 0.2, true, [], 262_144, "The largest model of the Ministral 3 family, comparable to Mistral Small 3.2 24B."),
      model("anthropic/claude-haiku-5.5", "Anthropic: Claude Haiku 5.5", 0.1, 0.5, true, ["low", "medium", "high"], 1_000_000, "Anthropic's small, fast model for high-volume, cost-sensitive work such as summarization."),
      model("deepseek/deepseek-v4.1-flash", "DeepSeek: V4.1 Flash", 0.019, 0.095, false, ["low", "high"], 1_048_576, "DeepSeek's December update for coding agents and computer use."),
      model("anthropic/claude-sonnet-5.5", "Anthropic: Claude Sonnet 5.5", 2, 10, true, ["low", "medium", "high"], 1_000_000, "Anthropic's Sonnet-class model for well-scoped everyday work."),
      model("openai/gpt-6-luna", "OpenAI: GPT-6 Luna", 0.1, 0.5, true, ["low", "medium", "high"], 1_050_000, "The fast, cost-efficient model of the GPT-6 series, below GPT-6 Sol."),
      model("openai/gpt-6.2-sol", "OpenAI: GPT-6.2 Sol", 2, 10, true, ["low", "medium", "high"], 1_050_000, "OpenAI's frontier model for complex professional work and long documents."),
    ];
  }
  // The person's own server lists every model it holds, each with what it can do for each job.
  if ("server" in from && from.server === "p-ollama") {
    return [
      { id: "ministral-3:8b", name: "ministral-3:8b", efforts: [], own: { context: 262_144, format: null, summary: null, slides: null } },
      { id: "qwen3.5:9b", name: "qwen3.5:9b", efforts: [], own: { context: 262_144, format: null, summary: null, slides: "meetingsOwnNoVision" } },
      { id: "smollm2:135m", name: "smollm2:135m", efforts: [], own: { context: 8192, format: null, summary: "meetingsOwnShortContext", slides: "meetingsOwnNoVision" } },
      { id: "nomic-embed-text", name: "nomic-embed-text", efforts: [], own: { context: 2048, format: "meetingsOwnNotText", summary: "meetingsOwnNotText", slides: "meetingsOwnNotText" } },
    ];
  }
  return [
    { id: "fast-model", name: "Fast model", efforts: [] },
    { id: "main-model", name: "Main model", efforts: ["low", "medium", "high"] },
    { id: "gpt-6-luna", name: "GPT-6 Luna", efforts: ["low", "medium", "high"] },
    { id: "gpt-6.2-sol", name: "GPT-6.2 Sol", efforts: ["low", "medium", "high"] },
  ];
}

export async function startMeetingPlanSignIn(plan: MeetingPlan): Promise<MeetingPlanFlow> {
  previewGate("startMeetingPlanSignIn");
  previewFlow = { plan, startedAt: Date.now() };
  return previewPlanState().flow!;
}

export async function openMeetingPlanPage(): Promise<void> {
  previewGate("openMeetingPlanPage");
}

export async function cancelMeetingPlanSignIn(): Promise<void> {
  previewFlow = undefined;
}

export async function connectMeetingClaude(): Promise<void> {
  previewGate("connectMeetingClaude");
  previewClaude.opened = Date.now();
}

export async function checkMeetingClaude(): Promise<MeetingsPlans> {
  return previewPlanState();
}

export async function signOutMeetingPlan(plan: MeetingPlan): Promise<void> {
  if (plan !== "claude") previewPlans[plan] = false;
}

export async function updateMeetingSummary(): Promise<void> {
  previewGate("updateMeetingSummary");
}

export async function regenerateMeetingSummary(id: string): Promise<void> {
  previewGate("regenerateMeetingSummary");
  previewLibraryOpen().regenerate(id);
}

/** The sample trials: the summary of the meeting with another overview, ready after a moment. */
const previewTrials = new Map<string, MeetingTrial & { at: number }>();

export async function tryMeetingSummary(id: string, engine?: MeetingEngine): Promise<void> {
  previewGate("tryMeetingSummary");
  const profile = { engine: engine ?? { kind: "unset" as const }, effort: null };
  previewTrials.set(id, { state: "working", code: null, summary: null, profile, at: Date.now() });
}

export async function getMeetingTrial(id: string): Promise<MeetingTrial | null> {
  previewGate("getMeetingTrial");
  const trial = previewTrials.get(id);
  if (!trial) return null;
  if (trial.state === "working" && Date.now() - trial.at > 2500) {
    const kept = (await getMeeting(id)).summary;
    trial.state = "ready";
    trial.summary = kept ? { ...kept, overview: previewTrialOverview(), updatedAt: Date.now() } : null;
  }
  const { at: _at, ...shown } = trial;
  return shown;
}

function previewTrialOverview(): string {
  return loadPreviewPreferences().language === "es"
    ? "El equipo acordó lanzar la versión el lunes 15 y dejar la demo para la próxima semana. Ana prepara las notas de versión."
    : "The team agreed to ship the release on Monday the 15th and move the demo to next week. Ana prepares the release notes.";
}

export async function keepMeetingTrial(id: string): Promise<void> {
  previewGate("keepMeetingTrial");
  const trial = previewTrials.get(id);
  if (trial?.state !== "ready" || !trial.summary) throw "meetingsNotFound";
  previewLibraryOpen().putSummary(id, trial.summary);
  previewTrials.delete(id);
}

export async function dropMeetingTrial(id: string): Promise<void> {
  previewGate("dropMeetingTrial");
  previewTrials.delete(id);
}

export async function processMeetingAgain(id: string, summary = true): Promise<void> {
  previewGate("processMeetingAgain");
  if (summary) previewLibraryOpen().regenerate(id);
}

export async function createMeetingRecoveryPhrase(): Promise<string> {
  previewGate("createMeetingRecoveryPhrase");
  previewRecovery = true;
  return "abandon ability able about above absent absorb abstract absurd abuse access accident account accuse achieve acid acoustic acquire across act action actor actress actual";
}

export async function unlockMeetings(): Promise<void> {
  // `?meetings=key-missing` is a vault whose key is gone from the Keychain: only the recovery phrase opens it.
  if (previewKeyMissing) throw "vaultKeyMissing";
  previewLocked = false;
  // `&lock-older` is a device whose lock an older version turned on: the first unlock turns it off and says so.
  if (!previewLockOlder) return;
  previewLockOlder = false;
  savePreview(current => ({ ...current, meetings: { ...current.meetings, requireTouchId: false } }));
  previewLockOff?.();
  await recordNotification("info", "meetingsLockOff", { detail: "meetingsLockOffDetail" }, "meetings:privacy");
}

let previewLockOlder = previewQuery.has("lock-older");
let previewLockOff: (() => void) | undefined;
export function onMeetingsLockOff(off: () => void): void {
  previewLockOff = off;
}

export async function lockMeetings(): Promise<void> {
  previewLocked = true;
}
// The preview has no screen lock or idle time: `window.dispatchEvent(new Event("vault-locked"))` stands in for them.
window.addEventListener("vault-locked", () => { previewLocked = true; });

export async function recoverMeetings(): Promise<void> {
  previewGate("recoverMeetings");
  previewKeyMissing = false;
  previewLocked = false;
}

export async function listMeetings(filter: MeetingFilter = {}): Promise<MeetingLibrary> {
  previewGate("listMeetings");
  return previewLibraryOpen().list(filter);
}

export async function getMeeting(id: string): Promise<MeetingDocument> {
  previewGate("getMeeting");
  const meeting = previewLibraryOpen().get(id);
  // `?why=nobody` (or `people`, `engine`…): a meeting that has no pictures of a shared screen, and the reason.
  const why = previewQuery.get("why");
  return why ? { ...meeting, pictures: [], noPictures: why } : meeting;
}

export async function searchMeetings(query: string, filter: MeetingFilter = {}): Promise<SearchAnswer> {
  previewGate("searchMeetings");
  if (query.trim() === "") return { hits: [], meaning: false, pending: 0 };
  return previewLibraryOpen().search(query, filter, previewModel("embedding").status === "ready");
}

export async function updateMeeting(id: string, change: MeetingChange): Promise<void> {
  previewGate("updateMeeting");
  // Keep the live draft pending until the meeting ends, so recovery can be exercised in the library.
  if (previewQuery.has("notes-failure") && change.notes !== undefined && (previewRecording?.id === id || previewQuery.get("notes-failure") === "persistent")) {
    throw "vaultFailed";
  }
  previewLibraryOpen().update(id, change);
}

export async function deleteMeeting(id: string): Promise<void> {
  previewGate("deleteMeeting");
  previewLibraryOpen().delete(id);
}

export async function keepOnlyMeetingSummary(id: string): Promise<void> {
  previewGate("keepOnlyMeetingSummary");
  previewLibraryOpen().keepOnlySummary(id);
}

export async function saveMeetingFolders(folders: MeetingFolder[]): Promise<void> {
  previewGate("saveMeetingFolders");
  previewLibraryOpen().saveFolders(folders);
}

export async function copyMeeting(): Promise<void> {
  previewGate("copyMeeting");
}

export async function exportMeeting(): Promise<boolean> {
  previewGate("exportMeeting");
  return true;
}

export async function listMeetingVoices(): Promise<MeetingVoice[]> {
  if (previewLocked) throw "meetingsLocked";
  return previewKnownVoices.map(voice => ({ ...voice }));
}

export async function renameMeetingVoice(id: string, name: string): Promise<void> {
  const voice = previewKnownVoices.find(known => known.id === id);
  if (!voice) throw "meetingNotFound";
  voice.name = name;
}

export async function deleteMeetingVoice(id: string): Promise<void> {
  const at = previewKnownVoices.findIndex(known => known.id === id);
  if (at < 0) throw "meetingNotFound";
  previewKnownVoices.splice(at, 1);
}

export async function getMyMeetingVoice(): Promise<boolean> {
  if (previewLocked) throw "meetingsLocked";
  return previewMyVoice.enrolled;
}

export async function listMyMeetingVoiceInputs(): Promise<VoiceInput[]> {
  return previewVoiceInputs;
}

export async function openMyMeetingVoice(device: string, language: Language, test = false): Promise<void> {
  // As the app: the voiceprint needs an open vault, which the view opens first. A test keeps nothing and needs none.
  if (previewLocked && !test) throw "meetingsLocked";
  if (!previewMyVoice.open) {
    previewMyVoice.started = Date.now();
    previewMyVoice.gone = false;
    previewMyVoice.error = null;
  }
  previewMyVoice.open = true;
  previewMyVoice.language = language;
  // Choosing an input again ends the "gone" note, as the app does, and starts the reading over.
  if (device !== previewMyVoice.device) {
    previewMyVoice.gone = false;
    previewMyVoice.listening = undefined;
  }
  previewMyVoice.device = device;
  previewMyVoice.finished = undefined;
}

export async function finishMyMeetingVoice(): Promise<void> {
  if (previewMyVoice.open && previewMyVoice.finished === undefined) previewMyVoice.finished = Date.now();
}

export async function closeMyMeetingVoice(): Promise<void> {
  previewMyVoice.open = false;
  previewMyVoice.listening = undefined;
  previewMyVoice.finished = undefined;
}

export async function watchMyMeetingVoice(): Promise<VoiceReading> {
  // The sample window: three inputs. "USB headset" lets a reading end with too little speech, "Desk speakerphone"
  // gives no sound, and a remembered input that is not in the list is gone. The sample person reads the text from the
  // first second, and the window hears the last eight words they said.
  const base: VoiceReading = {
    state: "idle", inputs: previewVoiceInputs, device: previewMyVoice.device, gone: false, seconds: 0, level: 0, error: null,
    heard: "", heardCount: 0, hearing: false,
  };
  if (!previewMyVoice.open) return base;
  if (previewMyVoice.device !== null && !previewVoiceInputs.some(input => input.id === previewMyVoice.device)) {
    previewMyVoice.device = null;
    previewMyVoice.gone = true;
  }
  const since = (Date.now() - (previewMyVoice.started ?? Date.now())) / 1000;
  const shared = { ...base, device: previewMyVoice.device, gone: previewMyVoice.gone, error: previewMyVoice.error, hearing: since > 2 };
  if (since < 1.2) return { ...shared, state: "connecting" };
  if (previewMyVoice.device === null) return { ...shared, state: "ready" };
  if (previewMyVoice.device === "desk") return since < 3 ? { ...shared, state: "connecting" } : { ...shared, state: "failed", error: "meetingVoiceNoSound" };
  previewMyVoice.listening ??= Date.now();
  const wave = 0.3 + 0.3 * Math.abs(Math.sin(since * 3));
  if (previewMyVoice.finished !== undefined) {
    if (Date.now() - previewMyVoice.finished < 1500) return { ...shared, state: "working" };
    previewMyVoice.finished = undefined;
    previewMyVoice.listening = Date.now();
    if (previewMyVoice.device === "usb") {
      previewMyVoice.error = "meetingVoiceTooShort";
      return { ...shared, state: "ready", level: wave, error: previewMyVoice.error };
    }
    previewMyVoice.enrolled = true;
    previewMyVoice.open = false;
    return { ...shared, state: "done" };
  }
  const reading = (Date.now() - previewMyVoice.listening) / 1000;
  const words = messages[previewMyVoice.language].meetingsVoiceText.split(/\s+/);
  const said = Math.min(words.length, Math.floor(Math.max(0, reading - 1) * PREVIEW_WORDS_PER_SECOND));
  previewMyVoice.count += 1;
  return {
    ...shared, state: "ready", level: wave, seconds: Math.min(30, reading),
    heard: words.slice(Math.max(0, said - 8), said).join(" "), heardCount: previewMyVoice.count,
  };
}

export async function cancelMyMeetingVoice(): Promise<void> {
  previewMyVoice.listening = Date.now();
  previewMyVoice.error = null;
}

export async function deleteMyMeetingVoice(): Promise<void> {
  previewMyVoice.enrolled = false;
}

export async function getMeetingGlossary(): Promise<string[]> {
  if (previewLocked) throw "meetingsLocked";
  return [...previewGlossary];
}

export async function saveMeetingGlossary(words: string[]): Promise<string[]> {
  const kept: string[] = [];
  for (const word of words.map(word => word.split(/\s+/).filter(Boolean).join(" "))) {
    if (word && !kept.some(known => known.toLowerCase() === word.toLowerCase())) kept.push(word);
  }
  previewGlossary = kept;
  return [...kept];
}

export async function nameMeetingSpeaker(meeting: string, voice: string, name: string): Promise<MeetingVoices> {
  previewGate("nameMeetingSpeaker");
  return previewLibraryOpen().name(meeting, voice, name);
}

export async function assignMeetingSpeaker(meeting: string, voice: string, target: MeetingSpeakerTarget): Promise<MeetingVoices> {
  previewGate("assignMeetingSpeaker");
  return previewLibraryOpen().assign(meeting, voice, target);
}

export async function rejectMeetingName(meeting: string, voice: string): Promise<MeetingVoices> {
  previewGate("rejectMeetingName");
  return previewLibraryOpen().reject(meeting, voice);
}
