import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { Language } from "../../i18n/messages";
import type {
  MeetingCopy,
  MeetingOrganization, MeetingOrganizeOp, MeetingEstimate, MeetingProposal, MeetingReorganizeStep,
  MeetingChange, MeetingDocument, MeetingEngine, MeetingFilter, MeetingFolder, MeetingLibrary, MeetingModel, MeetingBalance,
  MeetingModelKind, MeetingPlan, MeetingPlanFlow, MeetingRole, MeetingsPlans, MeetingsSettings, MeetingsState,
  MeetingVoice, MeetingVoices, SearchAnswer, VoiceInput, VoiceReading, MeetingTrial,
} from "../desktop-types";
import { previewPicture } from "../meeting-library-sample";
import type { MeetingSource } from "../meeting-types";
import * as preview from "../preview";
import { native } from "../preview/base";
import { call } from "./call";

export type MeetingSpeakerTarget = { kind: "self" } | { kind: "known"; id: string };

async function reorganize(step: MeetingReorganizeStep): Promise<MeetingEstimate | MeetingProposal | null> {
  if (native) return call("reorganizeMeetings", { step });
  return preview.meetings.reorganizeMeetings(step);
}

export const meetingsBridge = {
  /** Calls `open` when the floating window of a recording asks the panel to open its meeting. */
  async onMeetingOpen(open: (meeting: string) => void): Promise<void> {
    if (native) await listen<{ id: string }>("meeting-open", event => open(event.payload.id));
  },
  async onFloatingNotes(apply: (edit: { id: string; base: string; notes: string; error: string | null }) => void): Promise<void> {
    if (native) await getCurrentWebviewWindow().listen<Parameters<typeof apply>[0]>("meeting-floating-notes", event => apply(event.payload));
  },
  /** Saves the settings of Meetings. Only the person at this device does. */
  async saveMeetingsSettings(settings: MeetingsSettings): Promise<void> {
    if (native) return call("saveMeetingsSettings", { settings });
    return preview.meetings.saveMeetingsSettings(settings);
  },
  /** Turns the correction of the text during the meeting on or off, without touching the other settings (the floating panel uses it). */
  async setMeetingLiveFormat(on: boolean): Promise<void> {
    if (native) return call("setMeetingLiveFormat", { on });
    return preview.meetings.setMeetingLiveFormat(on);
  },
  /** Turns on or off that the app puts a finished meeting in its type, tags and folder by itself (on by default). */
  async setMeetingAutoOrganize(on: boolean): Promise<void> {
    if (native) return call("setMeetingAutoOrganize", { on });
    return preview.meetings.setMeetingAutoOrganize(on);
  },
  /** The types and tags that the app knows. */
  async getMeetingOrganization(): Promise<MeetingOrganization> {
    if (native) return call("getMeetingOrganization");
    return preview.meetings.getMeetingOrganization();
  },
  /** A change to the types, the tags, or what a classification did (accept, dismiss, undo). Answers the key of a type that it made. */
  async organizeMeetings(op: MeetingOrganizeOp): Promise<{ key?: string | null }> {
    if (native) return call("organizeMeetings", { op });
    return preview.meetings.organizeMeetings(op);
  },
  /** What a reorganization would cost, before anything is sent. */
  async estimateReorganization(criteria: string | null, extra: string): Promise<MeetingEstimate> {
    return (await reorganize({ step: "estimate", criteria, extra })) as MeetingEstimate;
  },
  /** The proposal: the folders as they would be, where each meeting goes, and tag merges. Nothing changes yet. */
  async proposeReorganization(criteria: string | null, extra: string): Promise<MeetingProposal> {
    return (await reorganize({ step: "propose", criteria, extra })) as MeetingProposal;
  },
  /** Applies a proposal as one step. */
  async applyReorganization(proposal: MeetingProposal): Promise<void> {
    await reorganize({ step: "apply", proposal });
  },
  /** Takes back the last reorganization. */
  async undoReorganization(): Promise<void> {
    await reorganize({ step: "undo" });
  },
  async previewMeetingWindow(language: Language): Promise<void> {
    if (native) return call("previewMeetingWindow");
    const params = new URLSearchParams({ demo: "1", lang: language, theme: document.documentElement.dataset.theme ?? "light" });
    window.open(`floating.html?${params}`, "_blank", `noopener,popup,width=660,height=420`);
  },
  async getMeetingsState(): Promise<MeetingsState> {
    if (native) return call("getMeetingsState");
    return preview.meetings.getMeetingsState();
  },
  /** Asks the system for the microphone and answers what the person chose. Only the person at this device may. */
  async askMeetingMicrophone(): Promise<MeetingsState["microphone"]> {
    if (native) return call("askMeetingMicrophone");
    return preview.meetings.askMeetingMicrophone();
  },
  /**
   * Makes macOS ask for recording the audio of other programs now, and resolves once the person answered. macOS reports
   * nothing about this permission, so nothing is answered. Only the person at this device may.
   */
  async askMeetingSystemAudio(): Promise<void> {
    if (native) return call("askMeetingSystemAudio");
  },
  /** Opens the privacy pane of System Settings for one permission. */
  async openMeetingPrivacySettings(permission: "microphone" | "screenRecording"): Promise<void> {
    if (native) return call("openMeetingPrivacySettings", { permission });
  },
  /** Opens System Settings at "Screen & System Audio Recording", where the person allows the audio of the meeting. */
  async openMeetingAudioSettings(): Promise<void> {
    if (native) return call("openMeetingAudioSettings");
  },
  async onMeetingRecordRequested(open: () => void): Promise<void> {
    if (native) await listen("meeting-record-requested", () => open());
  },
  async getMeetingSources(): Promise<MeetingSource[]> {
    if (native) return call("getMeetingSources");
    return preview.meetings.getMeetingSources();
  },
  async retryMeetingTranscription(id: string): Promise<void> {
    if (native) return call("retryMeetingTranscription", { id });
    return preview.meetings.retryMeetingTranscription(id);
  },
  async pauseMeetingRecording(paused: boolean): Promise<void> {
    if (native) return call("pauseMeetingRecording", { paused });
    return preview.meetings.pauseMeetingRecording(paused);
  },
  async createMeetingNotes(): Promise<string> {
    if (native) return call("createMeetingNotes");
    return preview.meetings.createMeetingNotes();
  },
  /** The caller chooses a program, "microphone" or "everything" explicitly. */
  async startMeetingRecording(source: string): Promise<void> {
    if (native) return call("startMeetingRecording", { source });
    return preview.meetings.startMeetingRecording(source);
  },
  /** Stops the recording and saves the meeting. */
  async stopMeetingRecording(): Promise<void> {
    if (native) return call("stopMeetingRecording");
    return preview.meetings.stopMeetingRecording();
  },
  /** Goes back to a recording that waits; the one that runs waits instead. */
  async resumeMeetingRecording(id: string): Promise<void> {
    if (native) return call("resumeMeetingRecording", { id });
    return preview.meetings.resumeMeetingRecording(id);
  },
  /** Answers the question about a call that the card asks. */
  async answerMeetingPrompt(record: boolean): Promise<void> {
    if (native) return call("answerMeetingPrompt", { record });
  },
  async showMeetingWindow(): Promise<void> {
    if (native) return call("showMeetingWindow");
  },
  async openMeetingInApp(id: string): Promise<void> {
    if (native) return call("openMeetingInApp", { id });
  },
  /** Starts a model download, or goes on with a paused one from where its file ends. */
  async downloadMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("downloadMeetingModel", { model });
    return preview.meetings.downloadMeetingModel(model);
  },
  /** Stops a download and keeps its unfinished file. */
  async pauseMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("pauseMeetingModel", { model });
    return preview.meetings.pauseMeetingModel(model);
  },
  /** Stops a download, paused or running, and deletes its unfinished file. */
  async cancelMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("cancelMeetingModel", { model });
    return preview.meetings.cancelMeetingModel(model);
  },
  /** Deletes a downloaded model to free its space. */
  async deleteMeetingModel(model: MeetingModelKind): Promise<void> {
    if (native) return call("deleteMeetingModel", { model });
    return preview.meetings.deleteMeetingModel(model);
  },
  /** Asks the engine of a job one short question. Answers how long it took, in milliseconds. */
  async testMeetingEngine(role: MeetingRole): Promise<{ millis: number }> {
    if (native) return call("testMeetingEngine", { role });
    return preview.meetings.testMeetingEngine();
  },
  /** The models that a plan or a provider server lists for the account, with the efforts each one takes. */
  async listMeetingModels(from: { plan: MeetingPlan } | { server: string }): Promise<MeetingModel[]> {
    if (native) return call("listMeetingModels", from);
    return preview.meetings.listMeetingModels(from);
  },
  /** What is left on the account of a provider server: OpenRouter's credits and free requests, `null` elsewhere. */
  async getMeetingBalance(server: string): Promise<MeetingBalance | null> {
    if (native) return call("getMeetingBalance", { server });
    return preview.meetings.getMeetingBalance(server);
  },
  /** Starts the sign-in of a plan and answers the code that the person types. The app waits for them and finishes by itself. */
  async startMeetingPlanSignIn(plan: MeetingPlan): Promise<MeetingPlanFlow> {
    if (native) return call("startMeetingPlanSignIn", { plan });
    return preview.meetings.startMeetingPlanSignIn(plan);
  },
  /** Opens the page where the code of a plan's sign-in is typed, in the default browser. The address is fixed in the app. */
  async openMeetingPlanPage(plan: MeetingPlan): Promise<void> {
    if (native) return call("openMeetingPlanPage", { plan });
    return preview.meetings.openMeetingPlanPage();
  },
  /** Copies text that was selected in a meeting view, concealed from clipboard managers. */
  async copyMeetingText(text: string): Promise<void> {
    if (native) return call("copyMeetingText", { text });
    return preview.system.copyMeetingText(text);
  },
  async cancelMeetingPlanSignIn(): Promise<void> {
    if (native) return call("cancelMeetingPlanSignIn");
    return preview.meetings.cancelMeetingPlanSignIn();
  },
  /** The window has focus again: asks the service now, because the person may have just finished. */
  async pollMeetingPlanSignIn(): Promise<void> {
    if (native) return call("pollMeetingPlanSignIn");
  },
  /** Asks each signed-in plan how much of it is left (at most once a minute) and answers the plans. */
  async refreshMeetingPlanUsage(): Promise<MeetingsPlans> {
    if (native) return call("refreshMeetingPlanUsage");
    return preview.meetings.refreshMeetingPlanUsage();
  },
  /** Opens a terminal with Anthropic's installer, when Claude Code is missing, and its sign-in. */
  async connectMeetingClaude(): Promise<void> {
    if (native) return call("connectMeetingClaude");
    return preview.meetings.connectMeetingClaude();
  },
  /** Asks Claude Code whether it is installed and signed in, and answers the plans. */
  async checkMeetingClaude(): Promise<MeetingsPlans> {
    if (native) return call("checkMeetingClaude");
    return preview.meetings.checkMeetingClaude();
  },
  async signOutMeetingPlan(plan: MeetingPlan): Promise<void> {
    if (native) return call("signOutMeetingPlan", { plan });
    return preview.meetings.signOutMeetingPlan(plan);
  },
  /** "Actualizar resumen": updates the running summary of a meeting that runs, or writes the final one again. */
  async updateMeetingSummary(id: string): Promise<void> {
    if (native) return call("updateMeetingSummary", { id });
    return preview.meetings.updateMeetingSummary();
  },
  /**
   * Writes the summary of a past meeting again (Local-only). With only `id` it uses the saved Resumen profile: that is the
   * whole call for a "Regenerate" that does not ask anything. `engine`, `model` and `effort` are for the one pass that the person
   * chose in the picker (after a failure, or "Regenerate with another model"). A meeting that still records is refused
   * (`meetingsSummaryRecording`).
   */
  async regenerateMeetingSummary(id: string, options: { engine?: MeetingEngine; model?: string; effort?: "low" | "medium" | "high" } = {}): Promise<void> {
    if (native) return call("regenerateMeetingSummary", { id, ...options });
    return preview.meetings.regenerateMeetingSummary(id);
  },
  /** "Guardarlo como prueba" (Local-only): a summary with another engine, beside the summary of the meeting; it replaces nothing. */
  async tryMeetingSummary(id: string, options: { engine?: MeetingEngine; model?: string; effort?: "low" | "medium" | "high" } = {}): Promise<void> {
    if (native) return call("tryMeetingSummary", { id, ...options });
    return preview.meetings.tryMeetingSummary(id, options.engine);
  },
  /** The trial summary of a meeting, while it is written and once it is ready; `null` when there is none. */
  async getMeetingTrial(id: string): Promise<MeetingTrial | null> {
    if (native) return call("getMeetingTrial", { id });
    return preview.meetings.getMeetingTrial(id);
  },
  /** "Usar este": the trial summary becomes the summary of the meeting. */
  async keepMeetingTrial(id: string): Promise<void> {
    if (native) return call("keepMeetingTrial", { id });
    return preview.meetings.keepMeetingTrial(id);
  },
  /** "Descartar": the trial summary goes. */
  async dropMeetingTrial(id: string): Promise<void> {
    if (native) return call("dropMeetingTrial", { id });
    return preview.meetings.dropMeetingTrial(id);
  },
  /**
   * "Procesar de nuevo": what the app does after a meeting ends, again (Local-only): the final summary with its title proposal
   * (`summary`, `title`) and the classification. `engine`, `model` and `effort` are for this run only; the settings stay.
   */
  async processMeetingAgain(id: string, options: { engine?: MeetingEngine; model?: string; effort?: "low" | "medium" | "high"; summary?: boolean; classify?: boolean; title?: boolean } = {}): Promise<void> {
    if (native) return call("processMeetingAgain", { id, ...options });
    return preview.meetings.processMeetingAgain(id, options.summary !== false);
  },
  /** Makes the recovery phrase of the vault (24 words, shown once) and unlocks the vault first if the person has to. */
  async createMeetingRecoveryPhrase(): Promise<string> {
    if (native) return call("createMeetingRecoveryPhrase");
    return preview.meetings.createMeetingRecoveryPhrase();
  },
  /** Opens the vault: Touch ID or the account password when Settings ask for it. */
  async unlockMeetings(): Promise<void> {
    if (native) return call("unlockMeetings");
    return preview.meetings.unlockMeetings();
  },
  async lockMeetings(): Promise<void> {
    if (native) return call("lockMeetings");
    return preview.meetings.lockMeetings();
  },
  /** Opens a vault whose key is gone from the Keychain, with the 24 words of its recovery phrase. */
  async recoverMeetings(phrase: string): Promise<void> {
    if (native) return call("recoverMeetings", { phrase });
    return preview.meetings.recoverMeetings();
  },
  /** The meetings that the filter keeps, newest first, with the folders and the tags. A locked vault answers `meetingsLocked`. */
  async listMeetings(filter: MeetingFilter = {}): Promise<MeetingLibrary> {
    if (native) return call("listMeetings", { filter });
    return preview.meetings.listMeetings(filter);
  },
  async getMeeting(id: string): Promise<MeetingDocument> {
    if (native) return call("getMeeting", { id });
    return preview.meetings.getMeeting(id);
  },
  /** One search over words and meaning. An empty query finds nothing. */
  async searchMeetings(query: string, filter: MeetingFilter = {}): Promise<SearchAnswer> {
    if (native) return call("searchMeetings", { query, filter });
    return preview.meetings.searchMeetings(query, filter);
  },
  async updateMeeting(id: string, change: MeetingChange): Promise<void> {
    if (native) return call("updateMeeting", { id, change });
    return preview.meetings.updateMeeting(id, change);
  },
  async deleteMeeting(id: string): Promise<void> {
    if (native) return call("deleteMeeting", { id });
    return preview.meetings.deleteMeeting(id);
  },
  /** Cuts a meeting in two at one of its lines, which starts the new one. Answers the id of the new meeting. */
  async splitMeeting(id: string, segment: number): Promise<string> {
    if (native) return call("splitMeeting", { id, segment });
    return preview.meetings.splitMeeting(id, segment);
  },
  /** Puts the meeting `other` into `id` at the time it happened. The other one is gone. */
  async joinMeetings(id: string, other: string): Promise<void> {
    if (native) return call("joinMeetings", { id, other });
    return preview.meetings.joinMeetings(id, other);
  },
  async keepOnlyMeetingSummary(id: string): Promise<void> {
    if (native) return call("keepOnlyMeetingSummary", { id });
    return preview.meetings.keepOnlyMeetingSummary(id);
  },
  /** Replaces the tree of folders. A meeting whose folder is gone goes back to Recientes. */
  async saveMeetingFolders(folders: MeetingFolder[]): Promise<void> {
    if (native) return call("saveMeetingFolders", { folders });
    return preview.meetings.saveMeetingFolders(folders);
  },
  /** Puts the summary of a meeting on the pasteboard as text that clipboard managers skip. The app builds the text. */
  async copyMeeting(id: string, language: Language, part: MeetingCopy = "summary"): Promise<void> {
    if (native) return call("copyMeeting", { id, language, part });
    return preview.meetings.copyMeeting();
  },
  /** Asks where to save in the system's dialog, then writes the meeting there as Markdown. Answers whether a file was written. */
  async exportMeeting(id: string, language: Language): Promise<boolean> {
    if (native) return !!(await call("exportMeeting", { id, language }));
    return preview.meetings.exportMeeting();
  },
  async listMeetingVoices(): Promise<MeetingVoice[]> {
    if (native) return call("listMeetingVoices");
    return preview.meetings.listMeetingVoices();
  },
  /** Renames a known voice: later meetings call it by the new name. */
  async renameMeetingVoice(id: string, name: string): Promise<void> {
    if (native) return call("renameMeetingVoice", { id, name });
    return preview.meetings.renameMeetingVoice(id, name);
  },
  /** Forgets a known voice. The meetings that named it keep the name that the person gave. */
  async deleteMeetingVoice(id: string): Promise<void> {
    if (native) return call("deleteMeetingVoice", { id });
    return preview.meetings.deleteMeetingVoice(id);
  },
  /** Whether this device keeps the voice of the person ("Tu voz"). The voiceprint itself never reaches the page. */
  async getMyMeetingVoice(): Promise<boolean> {
    if (native) return !!(await call<{ enrolled: boolean }>("getMyMeetingVoice")).enrolled;
    return preview.meetings.getMyMeetingVoice();
  },
  /** The inputs that can record, listed without opening one: no audio is heard, and no microphone indicator lights. */
  async listMyMeetingVoiceInputs(): Promise<VoiceInput[]> {
    if (native) return call("listMyMeetingVoiceInputs");
    return preview.meetings.listMyMeetingVoiceInputs();
  },
  /**
   * Opens the microphone of the window on this input, or changes it, and listens for the words of the text in `language`
   * from the first sound. It stays open until `closeMyMeetingVoice`. The default is never assumed. Poll `watchMyMeetingVoice`.
   * `test` is "Try the microphone": nothing is measured or kept, so it needs no open vault.
   */
  async openMyMeetingVoice(device: string, language: "es" | "en", test = false): Promise<void> {
    if (native) return call("openMyMeetingVoice", { device, language, test });
    return preview.meetings.openMyMeetingVoice(device, language, test);
  },
  /** Measures the reading: the window asks when it heard the end of the text, or the person does. */
  async finishMyMeetingVoice(): Promise<void> {
    if (native) return call("finishMyMeetingVoice");
    return preview.meetings.finishMyMeetingVoice();
  },
  /** Closes the microphone of the window. */
  async closeMyMeetingVoice(): Promise<void> {
    if (native) return call("closeMyMeetingVoice");
    return preview.meetings.closeMyMeetingVoice();
  },
  async watchMyMeetingVoice(): Promise<VoiceReading> {
    if (native) return call("watchMyMeetingVoice");
    return preview.meetings.watchMyMeetingVoice();
  },
  /** Starts the reading over: drops its audio and the words heard. The microphone stays open. */
  async cancelMyMeetingVoice(): Promise<void> {
    if (native) return call("cancelMyMeetingVoice");
    return preview.meetings.cancelMyMeetingVoice();
  },
  async deleteMyMeetingVoice(): Promise<void> {
    if (native) return call("deleteMyMeetingVoice");
    return preview.meetings.deleteMyMeetingVoice();
  },
  /** The words of the person's meetings, kept in the vault. */
  async getMeetingGlossary(): Promise<string[]> {
    if (native) return call("getMeetingGlossary");
    return preview.meetings.getMeetingGlossary();
  },
  /** Saves the list and answers it as the app keeps it (tidy, no repeats). */
  async saveMeetingGlossary(words: string[]): Promise<string[]> {
    if (native) return call("saveMeetingGlossary", { words });
    return preview.meetings.saveMeetingGlossary(words);
  },
  /** The person named a voice of a meeting: "Sí, es Laura" or a typed name. A name that another voice has makes the two one. */
  async nameMeetingSpeaker(meeting: string, voice: string, name: string): Promise<MeetingVoices> {
    if (native) return call("nameMeetingSpeaker", { meeting, voice, name });
    return preview.meetings.nameMeetingSpeaker(meeting, voice, name);
  },
  /** Corrects the speaker without treating the person's own voice as a saved name. */
  async assignMeetingSpeaker(meeting: string, voice: string, target: MeetingSpeakerTarget): Promise<MeetingVoices> {
    if (native) return call("assignMeetingSpeaker", { meeting, voice, target });
    return preview.meetings.assignMeetingSpeaker(meeting, voice, target);
  },
  /** "No": the name that the meeting window showed is not proposed again for this voice. */
  async rejectMeetingName(meeting: string, voice: string): Promise<MeetingVoices> {
    if (native) return call("rejectMeetingName", { meeting, voice });
    return preview.meetings.rejectMeetingName(meeting, voice);
  },
  /** Where a picture of a shared screen loads from: the scheme of the app, which reads it from the vault and keeps no copy. */
  meetingPictureUrl(meeting: string, picture: number): string {
    return native ? `meeting-picture://localhost/${meeting}/${picture}` : previewPicture(picture);
  },
};
