import type { SystemCapability, SystemFacts, SystemName } from "../bridge/system";
import type { Message } from "../i18n/messages";

// The articles of Help: one per task a person comes to do, grouped by tool. Their words are keys of src/i18n/messages.ts
// (`help<Article>…`), so English and Spanish stay together and follow the words of the app. A step that happens in the
// panel names the picture that shows it: `scripts/capture-help.mjs` (`npm run help:shots`) opens the browser preview,
// follows `scene`, rings `target` with the number of the step and keeps the part of the window around it, in both
// languages and both themes, under src/assets/help/. `[[id]]` in a text is a link to that article.

/** The topics of the list, in its order: the first steps, then one per tool. */
export type HelpTopic = "start" | "meetings" | "whiteboard" | "devices" | "ai" | "awake" | "launcher";

export const topics: readonly { id: HelpTopic; title: Message; icon: string }[] = [
  { id: "start", title: "helpTopicStart", icon: "rocket" },
  { id: "meetings", title: "meetings", icon: "audio-lines" },
  { id: "whiteboard", title: "whiteboard", icon: "pen-tool" },
  { id: "devices", title: "devices", icon: "monitor-smartphone" },
  { id: "ai", title: "ai", icon: "bot-message-square" },
  { id: "awake", title: "awake", icon: "activity" },
  { id: "launcher", title: "launcherTitle", icon: "search" },
];

/** Where the button at the end of an article leads: a view, or a route of the bell, a button pressed there, and what is lit. */
export type HelpPlace = { view: string; route?: string; press?: string; spot?: string };

/**
 * How the capture script reaches the picture of a step, in the browser preview: the page and query it opens (`index.html`
 * by default), what it presses on the way, in order, and the element it rings (`target`, and `also` with no number). The
 * picture keeps `width` × `height` around the target (560 × 240 by default), inside `frame` (`main` by default).
 * `{key}` in a selector is the text of that message in the language of the picture.
 */
export type HelpScene = {
  page?: string;
  query?: string;
  /** `optional`: pressed only when it is there, such as a column that may already show. */
  open: readonly ({ click: string; wait?: number; optional?: boolean } | { type: string; in: string; wait?: number } | { stroke: readonly [number, number][] })[];
  target: string;
  also?: string;
  frame?: string;
  /** What the picture keeps whole across, when the nearest wide parent of the target is the whole window. */
  context?: string;
  width?: number;
  height?: number;
};

/**
 * Where a piece of Help belongs: `needs` leaves it out of a system without that capability, `on` keeps it for one system.
 * A system reads only what it can do; `articlesFor` takes out the rest.
 */
export type HelpWhere = { needs?: SystemCapability; on?: SystemName };

/** `there`: the picture shows the other device, a Mac, so every system shows the same one. */
export type HelpShot = HelpWhere & { alt: Message; scene: HelpScene; there?: true };

export type HelpStep = HelpWhere & { title: Message; text: Message; shot?: HelpShot };

/** A line of "If something fails", alone when every system can need it. */
export type HelpTrouble = Message | (HelpWhere & { line: Message });

export type HelpId = "what-is" | "report" | "platforms" | "home" | "menu-bar" | "record" | "speakers" | "summary" | "reprocess" | "organize" | "whiteboard" | "pair" | "permissions" | "permissions-macos" | "control" | "apps" | "files" | "terminal" | "mailbox" | "update" | "no-connect" | "ai-open" | "providers" | "share" | "keep-awake" | "appear-active" | "launcher" | "windows-limits" | "windows-use" | "linux-use" | "control-windows";

export type HelpArticle = HelpWhere & {
  id: HelpId;
  topic: HelpTopic;
  icon: string;
  title: Message;
  /** One sentence: what it is for. */
  summary: Message;
  steps: readonly HelpStep[];
  /** Shows the table of `platforms.ts` in the place of the steps. */
  table?: true;
  tip: Message;
  /** "If something fails": one line for each thing that goes wrong, with what to do. */
  trouble: readonly HelpTrouble[];
  related: readonly HelpId[];
  /** The button at the end, named after the place it opens. */
  go: { label: Message; place: HelpPlace };
};

/**
 * The file name of the picture of a step, before its language and theme: `record-1` for `record-1-es-dark.webp`. A system
 * other than macOS has one of its own where its window looks different: `launcher-1-windows`.
 */
export function shotName(article: HelpArticle, step: number, system: SystemFacts["name"] = "macos"): string {
  return `${article.id}-${step + 1}${system === "macos" || article.steps[step].shot?.there ? "" : `-${system}`}`;
}

/** The articles that this system can use, with only the steps, pictures and lines that are true on it. */
export function articlesFor(system: SystemFacts): readonly HelpArticle[] {
  const here = ({ needs, on }: HelpWhere): boolean => (!needs || system.can[needs]) && (!on || on === system.name);
  const kept = articles.filter(here);
  return kept.map(article => ({
    ...article,
    steps: article.steps.filter(here).map(step => step.shot && !here(step.shot) ? { ...step, shot: undefined } : step),
    trouble: article.trouble.filter(line => typeof line === "string" || here(line)),
    related: article.related.filter(id => kept.some(other => other.id === id)),
  }));
}

/** The message of a line of "If something fails". */
export const troubleLine = (trouble: HelpTrouble): Message => typeof trouble === "string" ? trouble : trouble.line;

/** Every article, for every system. A view reads `articlesFor`. */
export const articles: readonly HelpArticle[] = [
  {
    id: "what-is", topic: "start", icon: "sparkles",
    title: "helpWhatIsTitle", summary: "helpWhatIsSummary",
    steps: [
      { on: "macos", title: "helpWhatIsStep1", text: "helpWhatIsStep1Text", shot: { alt: "helpWhatIsStep1Alt", scene: {"open":[],"target":"#tool-navigation [data-view=\"meetings\"]","frame":".sidebar","height":360} } },
      { on: "windows", title: "helpWhatIsStep1", text: "helpWhatIsStep1Text", shot: { alt: "helpWhatIsStep1Alt", scene: {"open":[],"target":"#tool-navigation [data-view=\"whiteboard\"]","frame":".sidebar","height":360} } },
      { title: "helpWhatIsStep2", text: "helpWhatIsStep2Text", shot: { alt: "helpWhatIsStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"tools\"]"}],"target":"[data-home-tool=\"caffeinate\"] [data-tool-power=\"caffeinate\"]","also":"[data-home-tool=\"caffeinate\"] .bolt-toggle","frame":"#home-tools"} } },
      { title: "helpWhatIsStep3", text: "helpWhatIsStep3Text", shot: { alt: "helpWhatIsStep3Alt", scene: {"open":[],"target":"#guide-button","frame":"#window-titlebar","context":".tour-tip","width":480,"height":49} } },
    ],
    tip: "helpWhatIsTip",
    trouble: ["helpWhatIsTrouble1", { needs: "meetings", line: "helpWhatIsTrouble2" }, { on: "macos", line: "helpWhatIsTrouble3" }],
    related: ["home","menu-bar","launcher","platforms","windows-use","windows-limits","linux-use"],
    go: {"label":"home","place":{"view":"tools"}},
  },
  {
    id: "home", topic: "start", icon: "house",
    title: "helpHomeTitle", summary: "helpHomeSummary",
    steps: [
      { title: "helpHomeStep1", text: "helpHomeStep1Text", shot: { alt: "helpHomeStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"tools\"]"}],"target":"#home-active","frame":"#home-stats","height":150} } },
      { title: "helpHomeStep2", text: "helpHomeStep2Text", shot: { alt: "helpHomeStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"tools\"]"}],"target":".home-start-step","frame":".home-start-fold","height":260} } },
      { title: "helpHomeStep3", text: "helpHomeStep3Text", shot: { alt: "helpHomeStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"tools\"]"}],"target":"[data-home-tool=\"caffeinate\"] .bolt-toggle","also":".home-tools-columns .home-column-label","frame":".home-tools-pane","height":300} } },
      { title: "helpHomeStep4", text: "helpHomeStep4Text", shot: { alt: "helpHomeStep4Alt", scene: {"open":[],"target":"#workspace-search","frame":".sidebar","height":220} } },
    ],
    tip: "helpHomeTip",
    trouble: ["helpHomeTrouble1", "helpHomeTrouble2"],
    related: ["what-is","launcher"],
    go: {"label":"home","place":{"view":"tools"}},
  },
  {
    id: "menu-bar", topic: "start", icon: "key-round",
    title: "helpMenuBarTitle", summary: "helpMenuBarSummary",
    steps: [
      { title: "helpMenuBarStep1", text: "helpMenuBarStep1Text" },
      { title: "helpMenuBarStep2", text: "helpMenuBarStep2Text", shot: { alt: "helpMenuBarStep2Alt", scene: {"open":[],"target":"#workspace-search","frame":".sidebar","height":220} } },
      { title: "helpMenuBarStep3", text: "helpMenuBarStep3Text", shot: { alt: "helpMenuBarStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-general"}],"target":"#launcher-shortcut-setting"} } },
    ],
    tip: "helpMenuBarTip",
    trouble: ["helpMenuBarTrouble1", "helpMenuBarTrouble2"],
    related: ["launcher","what-is"],
    go: {"label":"settings","place":{"view":"settings","press":"#settings-tab-general","spot":"#launcher-shortcut-setting"}},
  },
  {
    id: "report", topic: "start", icon: "message-square",
    title: "reportTitle", summary: "helpReportSummary",
    steps: [
      { title: "helpReportStep1", text: "helpReportStep1Text", shot: { alt: "helpReportStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-about"}],"target":"#report-row"} } },
      { title: "helpReportStep2", text: "helpReportStep2Text", shot: { alt: "helpReportStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-about"},{"click":"#report-row"}],"target":".report-record-part","frame":".report-window"} } },
      { title: "helpReportStep3", text: "helpReportStep3Text" },
    ],
    tip: "helpReportTip",
    trouble: ["helpReportTrouble1", "helpReportTrouble2"],
    related: ["what-is","platforms"],
    go: {"label":"reportTitle","place":{"view":"settings","press":"#settings-tab-about","spot":"#report-row"}},
  },
  {
    id: "platforms", topic: "start", icon: "table-2",
    title: "helpPlatformsTitle", summary: "helpPlatformsSummary",
    steps: [], table: true,
    tip: "helpPlatformsTip",
    trouble: [],
    related: ["what-is","windows-limits","control-windows"],
    go: {"label":"home","place":{"view":"tools"}},
  },
  {
    id: "permissions-macos", topic: "start", icon: "shield-check", on: "macos",
    title: "helpPermissionsMacTitle", summary: "helpPermissionsMacSummary",
    steps: [
      { title: "helpPermissionsMacFirst", text: "helpPermissionsMacFirstText", shot: { alt: "helpPermissionsMacFirstAlt", scene: {"query":"?onboarding&first-use&accessibility=required&notify-ask&screen-off","open":[{"click":"#onboarding-next","wait":600},{"click":"#onboarding-next","wait":600},{"click":"#onboarding-next","wait":900}],"target":"#onboarding [data-permission-row=\"microphone\"]","frame":"#onboarding .onboarding-card","height":380} } },
      { title: "helpPermissionsMacStep1", text: "helpPermissionsMacStep1Text", shot: { alt: "helpPermissionsMacStep1Alt", scene: {"query":"?first-use&accessibility=required","open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-permissions"},{"click":"[aria-controls=\"settings-permissions-meetings\"]"}],"target":"#settings-panel-permissions [data-permission-row=\"microphone\"]","frame":"#settings-panel-permissions","height":300} } },
      { title: "helpPermissionsMacStep2", text: "helpPermissionsMacStep2Text", shot: { alt: "helpPermissionsMacStep2Alt", scene: {"query":"?first-use&accessibility=required","open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-permissions"},{"click":"[aria-controls=\"settings-permissions-meetings\"]"}],"target":"[data-permission-action=\"microphone:allow\"]","frame":"#settings-panel-permissions","height":300} } },
      { title: "helpPermissionsMacStep3", text: "helpPermissionsMacStep3Text", shot: { alt: "helpPermissionsMacStep3Alt", scene: {"query":"?first-use","open":[{"click":".sidebar [data-view=\"meetings\"]","wait":800},{"click":"#meetings-jobs-close","wait":400},{"click":".meetings-prep-mic button","wait":700}],"target":"#permission-window .action-footer button","frame":"#permission-window .log-window","width":480,"height":420} } },
      { title: "helpPermissionsMacStep4", text: "helpPermissionsMacStep4Text", shot: { alt: "helpPermissionsMacStep4Alt", scene: {"query":"?first-use&accessibility=required","open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-permissions"},{"click":"[aria-controls=\"settings-permissions-meetings\"]"}],"target":"[data-permission-row=\"systemAudio\"] [data-permission-action]","frame":"#settings-panel-permissions","height":300} } },
      { title: "helpPermissionsMacSharing", text: "helpPermissionsMacSharingText", shot: { alt: "helpPermissionsMacSharingAlt", scene: {"open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-permissions"}],"target":"#settings-presentation .settings-row","also":"#sharing-exceptions","frame":"#settings-panel-permissions","height":380} } },
    ],
    tip: "helpPermissionsMacTip",
    trouble: ["helpPermissionsMacTrouble1", "helpPermissionsMacTrouble2"],
    related: ["record","appear-active"],
    go: {"label":"settingsPermissions","place":{"view":"settings","route":"settings:permissions"}},
  },
  {
    id: "windows-use", topic: "start", icon: "app-window", on: "windows",
    title: "helpWindowsUseTitle", summary: "helpWindowsUseSummary",
    steps: [
      { title: "helpWindowsUseStep1", text: "helpWindowsUseStep1Text" },
      { title: "helpWindowsUseStep2", text: "helpWindowsUseStep2Text", shot: { alt: "helpWindowsUseStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-general"}],"target":"#launcher-shortcut-setting"} } },
      { title: "helpWindowsUseStep3", text: "helpWindowsUseStep3Text", shot: { alt: "helpWindowsUseStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"}],"target":"#add-device"} } },
      { title: "helpWindowsUseStep4", text: "helpWindowsUseStep4Text" },
      { title: "helpWindowsUseStep5", text: "helpWindowsUseStep5Text" },
    ],
    tip: "helpWindowsUseTip",
    trouble: ["helpWindowsUseTrouble1"],
    related: ["windows-limits","menu-bar","control-windows","launcher"],
    go: {"label":"settings","place":{"view":"settings"}},
  },
  {
    id: "linux-use", topic: "start", icon: "app-window", on: "linux",
    title: "helpLinuxUseTitle", summary: "helpLinuxUseSummary",
    steps: [
      { title: "helpLinuxUseStep1", text: "helpLinuxUseStep1Text" },
      { title: "helpLinuxUseStep2", text: "helpLinuxUseStep2Text", shot: { alt: "helpWindowsUseStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-general"}],"target":"#launcher-shortcut-setting"} } },
      { title: "helpLinuxUseStep3", text: "helpLinuxUseStep3Text", shot: { alt: "helpWindowsUseStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"}],"target":"#add-device"} } },
      { title: "helpLinuxUseStep4", text: "helpLinuxUseStep4Text" },
      { title: "helpLinuxUseStep5", text: "helpLinuxUseStep5Text" },
    ],
    tip: "helpLinuxUseTip",
    trouble: ["helpLinuxUseTrouble1"],
    related: ["platforms","menu-bar","control","launcher"],
    go: {"label":"settings","place":{"view":"settings"}},
  },
  {
    id: "windows-limits", topic: "start", icon: "list-x", on: "windows",
    title: "helpWindowsTitle", summary: "helpWindowsSummary",
    steps: [
      { title: "helpWindowsStep1", text: "helpWindowsStep1Text" },
      { title: "helpWindowsStep2", text: "helpWindowsStep2Text" },
      { title: "helpWindowsStep3", text: "helpWindowsStep3Text" },
      { title: "helpWindowsStep4", text: "helpWindowsStep4Text" },
      { title: "helpWindowsStep5", text: "helpWindowsStep5Text" },
    ],
    tip: "helpWindowsTip",
    trouble: [],
    related: ["platforms","windows-use","control-windows","mailbox","keep-awake"],
    go: {"label":"devices","place":{"view":"devices","spot":"#add-device"}},
  },
  {
    id: "record", topic: "meetings", icon: "mic", needs: "meetings",
    title: "helpRecordTitle", summary: "helpRecordSummary",
    steps: [
      { title: "helpRecordStep1", text: "helpRecordStep1Text", shot: { alt: "helpRecordStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"}],"target":".lib-record"} } },
      { title: "helpRecordStep2", text: "helpRecordStep2Text" },
      { title: "helpRecordStep3", text: "helpRecordStep3Text", shot: { alt: "helpRecordStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":".lib-record","wait":900},{"click":"#permission-window .action-footer button","optional":true,"wait":1600}],"target":".meeting-live-stop","also":".meeting-live-pause"} } },
      { title: "helpRecordStep4", text: "helpRecordStep4Text", shot: { alt: "helpRecordStep4Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":".meetings-gear","wait":900},{"click":"#meetings-settings-tab-voice","wait":500}],"target":"select:has(option[value=\"pair\"])","context":".meetings-row:has(option[value=\"pair\"])"} } },
    ],
    tip: "helpRecordTip",
    trouble: ["helpRecordTrouble1", "helpRecordTrouble2", "helpRecordTrouble3", "helpRecordTrouble4"],
    related: ["speakers","summary","permissions-macos"],
    go: {"label":"meetings","place":{"view":"meetings"}},
  },
  {
    id: "speakers", topic: "meetings", icon: "users", needs: "meetings",
    title: "helpSpeakersTitle", summary: "helpSpeakersSummary",
    steps: [
      { title: "helpSpeakersStep1", text: "helpSpeakersStep1Text", shot: { alt: "helpSpeakersStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":"[data-meeting-row=\"0000000000000001\"]","wait":1200}],"target":"button.meeting-participants >> visible=true"} } },
      { title: "helpSpeakersStep2", text: "helpSpeakersStep2Text", shot: { alt: "helpSpeakersStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":"[data-meeting-row=\"0000000000000001\"]","wait":1200},{"click":".doc-tabs button >> nth=2","wait":600}],"target":".turn-answers >> visible=true","frame":".doc-tab-transcript","height":300} } },
      { title: "helpSpeakersStep3", text: "helpSpeakersStep3Text" },
      { on: "macos", title: "helpSpeakersStep4", text: "helpSpeakersStep4Text", shot: { alt: "helpSpeakersStep4Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":".meetings-gear","wait":900},{"click":"#meetings-settings-tab-summaries","wait":500},{"click":".meetings-jobs-advanced .meetings-jobs-advanced-words","wait":500}],"target":".meetings-jobs-advanced [data-job=\"voices\"] .meetings-job-title","context":".meetings-jobs-advanced [data-job=\"voices\"]"} } },
    ],
    tip: "helpSpeakersTip",
    trouble: ["helpSpeakersTrouble1"],
    related: ["summary","record"],
    go: {"label":"meetings","place":{"view":"meetings"}},
  },
  {
    id: "summary", topic: "meetings", icon: "sparkles", needs: "meetings",
    title: "helpSummaryTitle", summary: "helpSummarySummary",
    steps: [
      { title: "helpSummaryStep1", text: "helpSummaryStep1Text", shot: { alt: "helpSummaryStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"}],"target":"[data-meeting-row=\"0000000000000001\"]"} } },
      { title: "helpSummaryStep2", text: "helpSummaryStep2Text", shot: { alt: "helpSummaryStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":"[data-meeting-row=\"0000000000000001\"]","wait":1200}],"target":".doc-cite >> nth=0"} } },
      { title: "helpSummaryStep3", text: "helpSummaryStep3Text", shot: { alt: "helpSummaryStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"}],"target":"[data-lib-tasks]"} } },
    ],
    tip: "helpSummaryTip",
    trouble: ["helpSummaryTrouble1", "helpSummaryTrouble2"],
    related: ["reprocess","speakers"],
    go: {"label":"meetings","place":{"view":"meetings"}},
  },
  {
    id: "reprocess", topic: "meetings", icon: "refresh-cw", needs: "meetings",
    title: "helpReprocessTitle", summary: "helpReprocessSummary",
    steps: [
      { title: "helpReprocessStep1", text: "helpReprocessStep1Text", shot: { alt: "helpReprocessStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":"[data-meeting-row=\"0000000000000001\"]","wait":1200}],"target":".doc-regenerate"} } },
      { title: "helpReprocessStep2", text: "helpReprocessStep2Text" },
      { title: "helpReprocessStep3", text: "helpReprocessStep3Text", shot: { alt: "helpReprocessStep3Alt", scene: {"query":"?meetings=copilot&server-samples","open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":".meetings-gear","wait":900},{"click":"#meetings-settings-tab-summaries","wait":500},{"click":"[data-models-open=\"summary\"]","wait":1500}],"target":".meetings-models-tools","also":".meetings-models-service","frame":"#meetings-models-page","width":720,"height":360} } },
    ],
    tip: "helpReprocessTip",
    trouble: ["helpReprocessTrouble1"],
    related: ["summary","organize"],
    go: {"label":"meetings","place":{"view":"meetings","route":"meetings:summaries"}},
  },
  {
    id: "organize", topic: "meetings", icon: "tags", needs: "meetings",
    title: "helpOrganizeTitle", summary: "helpOrganizeSummary",
    steps: [
      { title: "helpOrganizeStep1", text: "helpOrganizeStep1Text", shot: { alt: "helpOrganizeStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":"[data-meeting-row=\"0000000000000008\"]","wait":1200}],"target":".doc-org-undo"} } },
      { title: "helpOrganizeStep2", text: "helpOrganizeStep2Text", shot: { alt: "helpOrganizeStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":".lib-column-toggle[aria-label=\"{libColumnOpen}\"]","optional":true}],"target":".lib-tools [aria-label=\"{orgManage}\"]","frame":"#lib-column","height":260} } },
      { title: "helpOrganizeStep3", text: "helpOrganizeStep3Text", shot: { alt: "helpOrganizeStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"meetings\"]"},{"click":".lib-column-toggle[aria-label=\"{libColumnOpen}\"]","optional":true}],"target":".lib-tools [aria-label=\"{orgReorganize}\"]","frame":"#lib-column","height":260} } },
    ],
    tip: "helpOrganizeTip",
    trouble: ["helpOrganizeTrouble1"],
    related: ["reprocess","summary"],
    go: {"label":"meetings","place":{"view":"meetings"}},
  },
  {
    id: "pair", topic: "devices", icon: "link",
    title: "helpPairTitle", summary: "helpPairSummary",
    steps: [
      { title: "helpPairStep1", text: "helpPairStep1Text", shot: { there: true, alt: "helpPairStep1Alt", scene: {"query":"?pair-in","open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":"#add-device"},{"click":"#add-device-window [data-mode=\"allow\"]","wait":1500}],"target":"#add-device-window .pair-open","frame":"#add-device-window .log-window"} } },
      { title: "helpPairStep2", text: "helpPairStep2Text", shot: { alt: "helpPairStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"}],"target":"#add-device"} } },
      { title: "helpPairStep3", text: "helpPairStep3Text" },
      { title: "helpPairStep4", text: "helpPairStep4Text", shot: { alt: "helpPairStep4Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":"#add-device"},{"click":"#add-device-window [data-mode=\"control\"]","wait":2000},{"click":".found-row >> nth=0"},{"type":"123456","in":".pair-code-field","wait":3000},{"click":"[data-mutual]","wait":2500}],"target":".mutual-row","frame":"#add-device-window .log-window"} } },
    ],
    tip: "helpPairTip",
    trouble: ["helpPairTrouble1", { on: "windows", line: "helpPairTrouble2" }, "helpPairTrouble3"],
    related: ["permissions","control-windows","no-connect"],
    go: {"label":"devices","place":{"view":"devices","spot":"#add-device"}},
  },
  // One article for both ends: a Mac reads how to control a Windows device, and Windows how to be used from a Mac
  // (its words are in src/i18n/windows.ts).
  {
    id: "control-windows", topic: "devices", icon: "arrow-left-right",
    title: "helpControlWindowsTitle", summary: "helpControlWindowsSummary",
    steps: [
      { needs: "remoteLogin", title: "helpControlWindowsStep1", text: "helpControlWindowsStep1Text", shot: { alt: "helpControlWindowsStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-self-row .device-toggle"},{"click":".device-pane[data-open] [data-tab=\"access\"]"}],"target":".device-pane[data-open] [data-tab=\"access\"]","frame":".device-pane[data-open]","height":300} } },
      { needs: "remoteLogin", title: "helpControlWindowsStep2", text: "helpControlWindowsStep2Text", shot: { alt: "helpControlWindowsStep2Alt", scene: {"query":"?system=windows","open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":"#add-device"},{"click":"#add-device-window [data-mode=\"allow\"]","wait":2600}],"target":"#add-device-window .pair-code-line","context":"#add-device-window .pair-open","frame":"#add-device-window .log-window"} } },
      { needs: "remoteLogin", title: "helpControlWindowsStep3", text: "helpControlWindowsStep3Text", shot: { alt: "helpControlWindowsStep3Alt", scene: {"query":"?held","open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":"#add-device"},{"click":"#add-device-window [data-mode=\"control\"]","wait":2000},{"click":".found-row >> text=PC del taller"}],"target":".pair-code-field","frame":"#add-device-window .log-window","height":300} } },
      { needs: "remoteLogin", title: "helpControlWindowsStep4", text: "helpControlWindowsStep4Text", shot: { alt: "helpControlWindowsStep4Alt", scene: {"query":"?held=paired","open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device:has-text(\"PC del taller\") .device-toggle","wait":900}],"target":".device-pane[data-open] [data-tab=\"tools\"]","frame":".device-pane[data-open]","height":320} } },
      { on: "windows", title: "helpControlWindowsStep1", text: "helpControlWindowsStep1Text", shot: { alt: "helpControlWindowsStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":"#add-device"},{"click":"#add-device-window [data-mode=\"allow\"]","wait":2600}],"target":"#add-device-window .pair-code-line","context":"#add-device-window .pair-open","frame":"#add-device-window .log-window"} } },
      { on: "windows", title: "helpControlWindowsStep2", text: "helpControlWindowsStep2Text" },
      { on: "windows", title: "helpControlWindowsStep3", text: "helpControlWindowsStep3Text" },
      { on: "windows", title: "helpControlWindowsStep4", text: "helpControlWindowsStep4Text", shot: { alt: "helpControlWindowsStep4Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"permissions\"]","wait":900}],"target":".device-pane[data-open] .shortcut-cards","frame":".device-pane[data-open]","height":300} } },
    ],
    tip: "helpControlWindowsTip",
    trouble: ["helpControlWindowsTrouble1", "helpControlWindowsTrouble2"],
    related: ["pair","control","terminal","no-connect"],
    go: {"label":"devices","place":{"view":"devices"}},
  },
  {
    id: "permissions", topic: "devices", icon: "shield", needs: "controlled",
    title: "helpPermissionsTitle", summary: "helpPermissionsSummary",
    steps: [
      { title: "helpPermissionsStep1", text: "helpPermissionsStep1Text", shot: { alt: "helpPermissionsStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"permissions\"]","wait":900}],"target":".device-pane[data-open] [data-tab=\"permissions\"]","frame":".device-pane[data-open]","height":300} } },
      { title: "helpPermissionsStep2", text: "helpPermissionsStep2Text", shot: { alt: "helpPermissionsStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"permissions\"]","wait":900}],"target":".device-pane[data-open] .shortcut-cards","frame":".device-pane[data-open]","height":420} } },
      { title: "helpPermissionsStep3", text: "helpPermissionsStep3Text", shot: { alt: "helpPermissionsStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"permissions\"]","wait":900}],"target":".device-pane[data-open] .sensitive-duration >> nth=0","frame":".device-pane[data-open]","height":320,"width":760} } },
    ],
    tip: "helpPermissionsTip",
    trouble: ["helpPermissionsTrouble1"],
    related: ["files","terminal"],
    go: {"label":"devices","place":{"view":"devices","route":"device:this"}},
  },
  {
    id: "control", topic: "devices", icon: "monitor",
    title: "helpControlTitle", summary: "helpControlSummary",
    steps: [
      { title: "helpControlStep1", text: "helpControlStep1Text", shot: { alt: "helpControlStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"}],"target":".device-toggle >> nth=0","frame":"#device-list","height":260} } },
      { title: "helpControlStep2", text: "helpControlStep2Text", shot: { alt: "helpControlStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"}],"target":".device-pane[data-open] [data-tab=\"tools\"]","frame":".device-pane[data-open]","height":320} } },
      { needs: "deviceWindows", title: "helpControlStep3", text: "helpControlStep3Text", shot: { alt: "helpControlStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"}],"target":".device-pane[data-open] .device-open"} } },
    ],
    tip: "helpControlTip",
    trouble: ["helpControlTrouble1", { needs: "screenSharing", line: "helpControlTrouble2" }, { needs: "remoteLogin", line: "helpControlTrouble3" }],
    related: ["apps","permissions","terminal","windows-limits"],
    go: {"label":"devices","place":{"view":"devices"}},
  },
  {
    id: "apps", topic: "devices", icon: "app-window", needs: "deviceWindows",
    title: "helpAppsTitle", summary: "helpAppsSummary",
    steps: [
      { title: "helpAppsStep1", text: "helpAppsStep1Text" },
      { title: "helpAppsStep2", text: "helpAppsStep2Text", shot: { alt: "helpAppsStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"}],"target":".device-pane[data-open] [data-tab=\"apps\"]","frame":".device-pane[data-open]","height":320} } },
      { title: "helpAppsStep3", text: "helpAppsStep3Text", shot: { alt: "helpAppsStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"apps\"]"}],"target":".device-pane[data-open] .app-use >> nth=0","frame":".device-pane[data-open]","height":360} } },
    ],
    tip: "helpAppsTip",
    trouble: ["helpAppsTrouble1", "helpAppsTrouble2", { on: "macos", line: "helpAppsTrouble3" }],
    related: ["permissions","control-windows","no-connect"],
    go: {"label":"devices","place":{"view":"devices"}},
  },
  {
    id: "files", topic: "devices", icon: "folder-open", needs: "remoteFiles",
    title: "helpFilesTitle", summary: "helpFilesSummary",
    steps: [
      { title: "helpFilesStep1", text: "helpFilesStep1Text", shot: { alt: "helpFilesStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"permissions\"]","wait":900}],"target":".device-pane[data-open] .sensitive-row[data-sensitive=\"files\"]","frame":".device-pane[data-open]","height":320} } },
      { title: "helpFilesStep2", text: "helpFilesStep2Text", shot: { alt: "helpFilesStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"permissions\"]","wait":900}],"target":".device-pane[data-open] .sensitive-folders","frame":".device-pane[data-open]","height":320,"width":760} } },
      { title: "helpFilesStep3", text: "helpFilesStep3Text", shot: { alt: "helpFilesStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"}],"target":".device-pane[data-open] .device-actions button:has-text(\"{connectFiles}\")","frame":".device-pane[data-open]","height":300} } },
    ],
    tip: "helpFilesTip",
    trouble: ["helpFilesTrouble1"],
    related: ["permissions","mailbox"],
    go: {"label":"devices","place":{"view":"devices","route":"device:this"}},
  },
  {
    id: "terminal", topic: "devices", icon: "terminal",
    title: "helpTerminalTitle", summary: "helpTerminalSummary",
    steps: [
      { title: "helpTerminalStep1", text: "helpTerminalStep1Text", shot: { there: true, alt: "helpTerminalStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"permissions\"]","wait":900}],"target":".device-pane[data-open] .sensitive-row[data-sensitive=\"shell\"]","frame":".device-pane[data-open]","height":320} } },
      { title: "helpTerminalStep2", text: "helpTerminalStep2Text", shot: { there: true, alt: "helpTerminalStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"},{"click":".device-pane[data-open] [data-tab=\"permissions\"]","wait":900}],"target":".device-pane[data-open] .sensitive-row[data-sensitive=\"shell\"] .sensitive-duration","frame":".device-pane[data-open]","height":320,"width":760} } },
      { title: "helpTerminalStep3", text: "helpTerminalStep3Text", shot: { alt: "helpTerminalStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"}],"target":".device-pane[data-open] .device-actions button:has-text(\"{connectTerminal}\")","frame":".device-pane[data-open]","height":300} } },
    ],
    tip: "helpTerminalTip",
    trouble: ["helpTerminalTrouble1"],
    related: ["permissions","files"],
    go: {"label":"devices","place":{"view":"devices","route":"device:this"}},
  },
  {
    id: "mailbox", topic: "devices", icon: "mail",
    title: "helpMailboxTitle", summary: "helpMailboxSummary",
    steps: [
      { title: "helpMailboxStep1", text: "helpMailboxStep1Text" },
      { title: "helpMailboxStep2", text: "helpMailboxStep2Text", shot: { alt: "helpMailboxStep2Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-toggle >> nth=0"}],"target":".device-pane[data-open] .mailbox-button"} } },
      { title: "helpMailboxStep3", text: "helpMailboxStep3Text" },
    ],
    tip: "helpMailboxTip",
    trouble: ["helpMailboxTrouble1"],
    related: ["permissions","files"],
    go: {"label":"devices","place":{"view":"devices"}},
  },
  {
    id: "update", topic: "devices", icon: "refresh-cw",
    title: "helpUpdateTitle", summary: "helpUpdateSummary",
    steps: [
      { title: "helpUpdateStep1", text: "helpUpdateStep1Text", shot: { alt: "helpUpdateStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-about"}],"target":"#auto-update-row"} } },
      { title: "helpUpdateStep2", text: "helpUpdateStep2Text", shot: { alt: "helpUpdateStep2Alt", scene: {"query":"?update-all=many","open":[{"click":".sidebar [data-view=\"devices\"]"}],"target":"button:has-text(\"{updateAll}\")","frame":"#device-list","height":260} } },
      { title: "helpUpdateStep3", text: "helpUpdateStep3Text" },
    ],
    tip: "helpUpdateTip",
    trouble: ["helpUpdateTrouble1"],
    related: ["control","no-connect"],
    go: {"label":"settings","place":{"view":"settings","press":"#settings-tab-about","spot":"#auto-update-row"}},
  },
  {
    id: "no-connect", topic: "devices", icon: "circle-alert",
    title: "helpNoConnectTitle", summary: "helpNoConnectSummary",
    steps: [
      { title: "helpNoConnectStep1", text: "helpNoConnectStep1Text", shot: { alt: "helpNoConnectStep1Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":"#device-list .device-toggle >> nth=1"}],"target":".device-pane[data-open] .device-offline button","frame":".device-pane[data-open]","height":340} } },
      { title: "helpNoConnectStep2", text: "helpNoConnectStep2Text" },
      { title: "helpNoConnectStep3", text: "helpNoConnectStep3Text", shot: { there: true, alt: "helpNoConnectStep3Alt", scene: {"open":[{"click":".sidebar [data-view=\"devices\"]"},{"click":".device-self-row .device-toggle"},{"click":".device-pane[data-open] [data-tab=\"access\"]"}],"target":".device-pane[data-open] [data-tab=\"access\"]","frame":".device-pane[data-open]","height":320} } },
    ],
    tip: "helpNoConnectTip",
    trouble: ["helpNoConnectTrouble1", "helpNoConnectTrouble2"],
    related: ["pair","control","control-windows"],
    go: {"label":"devices","place":{"view":"devices"}},
  },
  {
    id: "ai-open", topic: "ai", icon: "app-window",
    title: "helpAiOpenTitle", summary: "helpAiOpenSummary",
    steps: [
      { title: "helpAiOpenStep1", text: "helpAiOpenStep1Text", shot: { alt: "helpAiOpenStep1Alt", scene: {"open":[{"click":".sidebar [data-section=\"ai\"]"}],"target":".proxy-provider-card[data-provider=\"claude\"]"} } },
      { title: "helpAiOpenStep2", text: "helpAiOpenStep2Text", shot: { alt: "helpAiOpenStep2Alt", scene: {"open":[{"click":".sidebar [data-section=\"ai\"]"}],"target":".route-chip[data-app=\"claude-app\"]"} } },
      { title: "helpAiOpenStep3", text: "helpAiOpenStep3Text", shot: { alt: "helpAiOpenStep3Alt", scene: {"open":[{"click":".sidebar [data-section=\"ai\"]"}],"target":".access-action[data-action=\"open\"][data-app=\"claude-app\"]"} } },
    ],
    tip: "helpAiOpenTip",
    trouble: ["helpAiOpenTrouble1", "helpAiOpenTrouble2"],
    related: ["providers","share"],
    go: {"label":"ai","place":{"view":"proxy","press":"#proxy-role-tab-client"}},
  },
  {
    id: "providers", topic: "ai", icon: "key-round",
    title: "helpProvidersTitle", summary: "helpProvidersSummary",
    steps: [
      { title: "helpProvidersStep1", text: "helpProvidersStep1Text", shot: { alt: "helpProvidersStep1Alt", scene: {"open":[{"click":".sidebar [data-section=\"ai\"]"}],"target":"#proxy-role-tab-providers"} } },
      { title: "helpProvidersStep2", text: "helpProvidersStep2Text", shot: { alt: "helpProvidersStep2Alt", scene: {"open":[{"click":".sidebar [data-section=\"ai\"]"},{"click":"#proxy-role-tab-providers"}],"target":"#provider-add"} } },
      { title: "helpProvidersStep3", text: "helpProvidersStep3Text" },
    ],
    tip: "helpProvidersTip",
    trouble: ["helpProvidersTrouble1"],
    related: ["ai-open","share"],
    go: {"label":"ai","place":{"view":"proxy","press":"#proxy-role-tab-providers"}},
  },
  {
    id: "share", topic: "ai", icon: "share-2",
    title: "helpShareTitle", summary: "helpShareSummary",
    steps: [
      { title: "helpShareStep1", text: "helpShareStep1Text", shot: { alt: "helpShareStep1Alt", scene: {"open":[{"click":".sidebar [data-section=\"ai\"]"}],"target":"#proxy-role-tab-server"} } },
      { title: "helpShareStep2", text: "helpShareStep2Text", shot: { alt: "helpShareStep2Alt", scene: {"open":[{"click":".sidebar [data-section=\"ai\"]"},{"click":"#proxy-role-tab-server"}],"target":"#proxy-server [data-tool-power=\"proxy\"]","frame":"#proxy-passthrough-card"} } },
      { title: "helpShareStep3", text: "helpShareStep3Text" },
    ],
    tip: "helpShareTip",
    trouble: ["helpShareTrouble1", "helpShareTrouble2", "helpShareTrouble3"],
    related: ["ai-open","permissions"],
    go: {"label":"ai","place":{"view":"proxy","press":"#proxy-role-tab-server"}},
  },
  {
    id: "keep-awake", topic: "awake", icon: "coffee",
    title: "helpKeepAwakeTitle", summary: "helpKeepAwakeSummary",
    steps: [
      { title: "helpKeepAwakeStep1", text: "helpKeepAwakeStep1Text", shot: { alt: "helpKeepAwakeStep1Alt", scene: {"open":[{"click":".sidebar [data-section=\"awake\"]"}],"target":"[data-tool-card=\"caffeinate\"] [data-tool-power=\"caffeinate\"]","frame":"[data-tool-card=\"caffeinate\"]"} } },
      { title: "helpKeepAwakeStep2", text: "helpKeepAwakeStep2Text", shot: { alt: "helpKeepAwakeStep2Alt", scene: {"open":[{"click":".sidebar [data-section=\"awake\"]"},{"click":"#caffeinate-run-mode-timer"}],"target":"[data-tool-card=\"caffeinate\"] .run-for-presets","frame":"[data-tool-card=\"caffeinate\"]"} } },
      { title: "helpKeepAwakeStep3", text: "helpKeepAwakeStep3Text", shot: { alt: "helpKeepAwakeStep3Alt", scene: {"open":[{"click":".sidebar [data-section=\"awake\"]"}],"target":"[data-tool-card=\"caffeinate\"] .setting-row:has(input[value=\"charger\"]) .segments","frame":"[data-tool-card=\"caffeinate\"]"} } },
    ],
    tip: "helpKeepAwakeTip",
    trouble: ["helpKeepAwakeTrouble1", "helpKeepAwakeTrouble2"],
    related: ["appear-active","what-is"],
    go: {"label":"awake","place":{"view":"caffeinate","spot":"[data-tool-card=\"caffeinate\"]"}},
  },
  {
    id: "appear-active", topic: "awake", icon: "mouse-pointer-2",
    title: "helpAppearActiveTitle", summary: "helpAppearActiveSummary",
    steps: [
      { on: "macos", title: "helpAppearActiveStep1", text: "helpAppearActiveStep1Text", shot: { alt: "helpAppearActiveStep1Alt", scene: {"query":"?accessibility=required","open":[{"click":".sidebar [data-view=\"settings\"]"},{"click":"#settings-tab-permissions"},{"click":"[aria-controls=\"settings-permissions-activity\"]"}],"target":"[data-permission-row=\"accessibility\"]"} } },
      { on: "linux", title: "helpAppearActiveStep1", text: "helpAppearActiveStep1Text" },
      { title: "helpAppearActiveStep2", text: "helpAppearActiveStep2Text", shot: { alt: "helpAppearActiveStep2Alt", scene: {"open":[{"click":".sidebar [data-section=\"awake\"]"}],"target":"[data-tool-card=\"activity\"] [data-tool-power=\"activity\"]","frame":"[data-tool-card=\"activity\"]"} } },
      { title: "helpAppearActiveStep3", text: "helpAppearActiveStep3Text", shot: { alt: "helpAppearActiveStep3Alt", scene: {"open":[{"click":".sidebar [data-section=\"awake\"]"}],"target":"[data-tool-card=\"activity\"] .segments:has([id^=\"activity-run-mode\"])","frame":"[data-tool-card=\"activity\"]"} } },
    ],
    tip: "helpAppearActiveTip",
    trouble: [{ on: "macos", line: "helpAppearActiveTrouble1" }, { on: "linux", line: "helpAppearActiveTrouble1" }],
    related: ["keep-awake","what-is"],
    go: {"label":"awake","place":{"view":"activity","spot":"[data-tool-card=\"activity\"]"}},
  },
  {
    id: "launcher", topic: "launcher", icon: "search",
    title: "helpLauncherTitle", summary: "helpLauncherSummary",
    steps: [
      { title: "helpLauncherStep1", text: "helpLauncherStep1Text", shot: { alt: "helpLauncherStep1Alt", scene: {"page":"launcher.html?preview","open":[],"target":"input","frame":"body","height":300} } },
      { title: "helpLauncherStep2", text: "helpLauncherStep2Text" },
      { title: "helpLauncherStep3", text: "helpLauncherStep3Text", shot: { alt: "helpLauncherStep3Alt", scene: {"page":"launcher.html?preview","open":[],"target":".ln-hints","frame":"body","height":300} } },
    ],
    tip: "helpLauncherTip",
    trouble: ["helpLauncherTrouble1"],
    related: ["menu-bar","ai-open"],
    go: {"label":"launcherTitle","place":{"view":"settings","route":"launcher"}},
  },
  {
    id: "whiteboard", topic: "whiteboard", icon: "pen-tool",
    title: "helpWhiteboardTitle", summary: "helpWhiteboardSummary",
    steps: [
      { title: "helpWhiteboardStep1", text: "helpWhiteboardStep1Text", shot: { alt: "helpWhiteboardStep1Alt", scene: { open: [{ click: '.sidebar [data-view="whiteboard"]' }], target: 'button:has-text("{wbNewBoard}")', context: '.wb-search-row', height: 416 } } },
      { title: "helpWhiteboardStep2", text: "helpWhiteboardStep2Text", shot: { alt: "helpWhiteboardStep2Alt", scene: { page: "whiteboard-board.html", open: [], target: '#tools [data-command="image"]', frame: "body", context: "#tools", width: 580, height: 122 } } },
      { title: "helpWhiteboardPresent", text: "helpWhiteboardPresentText", shot: { alt: "helpWhiteboardPresentAlt", scene: { page: "whiteboard-controls.html", query: "?interact", open: [], target: '[data-action="hide"]', also: '[data-action="clear"]', frame: "body", context: "#wb-controls-strip", width: 580, height: 122 } } },
      { title: "helpWhiteboardPlay", text: "helpWhiteboardPlayText", shot: { alt: "helpWhiteboardPlayAlt", scene: { page: "whiteboard-board.html", open: [{ stroke: [[440, 400], [453, 413], [478, 378]] }, { stroke: [[496, 400], [593, 400]] }, { click: '[data-command="narrate"]' }], target: '#wb-narration', frame: "body", context: "#wb-narration", height: 208 } } },
      { title: "helpWhiteboardStep3", text: "helpWhiteboardStep3Text", shot: { alt: "helpWhiteboardStep3Alt", scene: { page: "whiteboard-controls.html", query: "?interact", open: [{ click: '[data-action="more"]' }], target: '#wb-controls-submenu [data-ctrl-key="C"]', frame: "body", context: "#wb-controls-submenu", width: 580, height: 330 } } },
    ],
    tip: "helpWhiteboardTip",
    trouble: ["helpWhiteboardKeys", { on: "macos", line: "helpWhiteboardTrouble1" }, "helpWhiteboardTrouble2"],
    related: ["what-is", "launcher", "menu-bar"],
    go: { label: "whiteboard", place: { view: "whiteboard", route: "tool:whiteboard" } },
  },
];
