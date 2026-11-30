import "./meetings.css";
import { desktop, defaults, type ActivityAccessibility, type MeetingEffort, type MeetingEngine, type MeetingModel, type MeetingRole, type MeetingsSettings, type MeetingsState, type ProviderServerState } from "./desktop";
import { fill, h, icon, labels, setAttribute, setText } from "./dom";
import { formatBytes } from "./files";
import { messages, type Language, type Message } from "./messages";

/** The languages that may be paired for a meeting (Whisper codes), as `PAIRABLE` in `meetings/settings.rs`. */
const spokenPairable = ["es", "en", "pt", "fr", "de", "it", "ca", "nl", "pl", "ja"] as const;
import { mountEnginePicker } from "./meetings-engine";
import { concealCopies } from "./meeting-copy";
import { mountLibrary } from "./meeting-library";
import { mountLiveView } from "./meeting-view";
import { setHidden } from "./motion";
import { tabset } from "./tabs";
import { mountInstructions } from "./meeting-instructions";
import { mountKnownVoices } from "./meeting-known-voices";
import { mountWindow } from "./windows";

/**
 * The Meetings view: the library tab (`meeting-library.ts`) and the settings card with its four tabs. Everything
 * here is text the person chose or the app wrote; a name that came from a meeting is only ever set as text.
 *
 * `render` shows the saved settings. A control asks the host to change them, and the host saves them with the rest of
 * the preferences. `refresh` reads what only this device knows: whether it supports meetings, the models, the
 * voices, and the devices it controls.
 */
type Host = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  /** Changes the settings of Meetings. They are saved with the preferences, in order. */
  update(change: (settings: MeetingsSettings) => MeetingsSettings): void;
  /** Shows the notice of a request that failed. */
  fail(error: unknown): void;
  /** True in a window that controls another device: the settings, recording, and the vault belong to the person there. */
  remote: boolean;
};

type Device = { id: string; name: string };

export function mountMeetings(host: Host) {
  const t = host.translate;
  const { bind, track, retranslate } = labels(t);
  const body = document.getElementById("meetings-body")!;
  const record = document.querySelector<HTMLButtonElement>("[data-meetings-record]")!;

  let settings: MeetingsSettings = defaults.meetings;
  let enabled = false;
  /** Whether this device supports meetings. Unknown until the statuses are read. */
  let supported: boolean | undefined;
  let state: MeetingsState | undefined;
  let voices = 0;
  /** The Accessibility permission, which the screen cover needs to read the capture signal. */
  let accessibility: ActivityAccessibility = "unsupported";
  let devices: Device[] = [];
  /** The provider servers of this device, which Proxy lists too. The engine button names the one that is chosen. */
  let servers: ProviderServerState[] = [];
  /** What `render` shows again after a change: the controls and the texts that depend on a value. */
  const renders: (() => void)[] = [];
  let counter = 0;
  const uid = () => `meetings-label-${++counter}`;
  let pollTimer = 0;

  const change = (apply: (current: MeetingsSettings) => MeetingsSettings) => host.update(apply);

  // --- Pieces of a row -----------------------------------------------------------------------------------------------

  /** A line of the settings card: an icon, its name with a note under it, and its control at the end. */
  function row(glyph: string, title: Message, noteKey: Message | undefined, control?: HTMLElement | false, tag: "div" | "label" = "div") {
    const label = bind(h("span", { class: "setting-label", id: uid() }), title);
    const note = noteKey ? bind(h("span", { class: "setting-note" }), noteKey) : undefined;
    const root = h(tag, { class: "setting-row meetings-row" }, icon(glyph), h("span", { class: "option-text" }, label, note), control || undefined);
    return { root, label, note };
  }

  /** An exclusive choice with an icon and a word for each option, as `.segments` draws it. */
  function choice<T extends string>(
    label: HTMLElement, options: readonly (readonly [T, Message, string])[], read: () => T, write: (value: T) => void,
  ) {
    const buttons = options.map(([value, key, glyph]) => {
      const button = h("button", { type: "button", "aria-pressed": "false" }, icon(glyph), bind(h("span"), key));
      button.addEventListener("click", () => write(value));
      return [value, button] as const;
    });
    const root = h("div", { class: "segments segment-icons meetings-choice", role: "group", "aria-labelledby": label.id, "data-fit": true },
      ...buttons.map(([, button]) => button), h("span", { class: "segment-indicator", "aria-hidden": "true" }));
    renders.push(() => {
      for (const [value, button] of buttons) {
        setAttribute(button, "aria-pressed", String(read() === value));
        button.disabled = !enabled;
      }
    });
    return { root, buttons: new Map(buttons) };
  }

  /** An on/off option, as `.switch` draws it. */
  function toggle(label: HTMLElement, read: () => boolean, write: (value: boolean) => void, unavailable: () => boolean = () => false) {
    const input = h("input", { type: "checkbox", role: "switch", "aria-labelledby": label.id });
    input.addEventListener("change", () => write(input.checked));
    renders.push(() => {
      if (input.checked !== read()) input.checked = read();
      input.disabled = !enabled || unavailable();
    });
    return h("span", { class: "switch" }, input, h("span", { "aria-hidden": "true" }));
  }

  /** A choice from a list, as the Group by select of Tools draws it. */
  function select<T extends string>(label: HTMLElement, options: readonly (readonly [T, Message])[], read: () => T, write: (value: T) => void) {
    const control = h("select", { "aria-labelledby": label.id },
      ...options.map(([value, key]) => bind(h("option", { value }), key)));
    control.addEventListener("change", () => write(control.value as T));
    renders.push(() => {
      if (control.value !== read() && document.activeElement !== control) control.value = read();
      control.disabled = !enabled;
    });
    return h("span", { class: "group-by-control" }, control, icon("chevron-down"));
  }

  /** A button with an icon and a word, as the outlined actions of Devices draw it. */
  function action(glyph: string, key: Message, run: () => void | Promise<void>) {
    const button = h("button", { type: "button", class: "access-action outline" }, icon(glyph), bind(h("span"), key));
    button.addEventListener("click", () => {
      Promise.resolve(run()).catch((error: unknown) => host.fail(error));
    });
    return button;
  }

  /** A note that sets its text from a value and keeps its place while it has none. */
  function dynamicNote(node: HTMLElement, key: Message, values: () => Record<string, string | number>) {
    track(() => setText(node, fill(t(key), values())), false);
    renders.push(() => setText(node, fill(t(key), values())));
  }

  const size = (bytes: number) => formatBytes(bytes, host.language());

  // --- General -------------------------------------------------------------------------------------------------------

  const general = h("div", { class: "meetings-panel" });
  {
    const start = row("circle-play", "meetingsOnStart", "meetingsOnStartNote");
    start.root.append(choice(start.label, [["ask", "meetingsOnStartAsk", "circle-help"], ["record", "meetingsOnStartRecord", "circle-dot"]] as const,
      () => settings.onStart, onStart => change(current => ({ ...current, onStart }))).root);

    const floating = row("picture-in-picture-2", "meetingsFloating", "meetingsFloatingNote");
    floating.root.append(choice(floating.label,
      [["text", "meetingsModeText", "align-left"], ["summary", "meetingsModeSummary", "list-checks"], ["both", "meetingsModeBoth", "columns-2"]] as const,
      () => settings.floatingMode, floatingMode => change(current => ({ ...current, floatingMode }))).root);

    const live = row("history", "meetingsLiveSummary", "meetingsLiveSummaryNote");
    // Off, or an interval in minutes. "Actualizar resumen" and the end of the meeting update the summary either way.
    let lastInterval = 10;
    const minutes = h("input", { class: "field run-for-duration", type: "number", min: "1", max: "240", step: "1", inputmode: "numeric", "aria-label": "Minutes" });
    const unit = bind(h("span", { class: "setting-note" }), "runForMinutes");
    const setMinutes = (value: number) => change(current => ({ ...current, liveSummaryMinutes: value }));
    minutes.addEventListener("change", () => {
      const value = Math.min(240, Math.max(1, Math.round(minutes.valueAsNumber) || lastInterval));
      lastInterval = value;
      minutes.value = String(value);
      setMinutes(value);
    });
    const liveChoice = choice(live.label, [["off", "meetingsLiveOff", "hand"], ["every", "meetingsLiveEvery", "timer"]] as const,
      () => (settings.liveSummaryMinutes > 0 ? "every" : "off"), value => setMinutes(value === "off" ? 0 : lastInterval));
    renders.push(() => {
      if (settings.liveSummaryMinutes > 0) lastInterval = settings.liveSummaryMinutes;
      if (document.activeElement !== minutes) minutes.value = String(lastInterval);
      minutes.disabled = !enabled || settings.liveSummaryMinutes === 0;
    });
    live.root.append(h("div", { class: "meetings-end" }, liveChoice.root, h("div", { class: "run-for-timer" }, minutes, unit)));

    const screens = row("monitor", "meetingsSharedScreens", "meetingsSharedScreensNote", undefined, "label");
    screens.root.append(toggle(screens.label, () => settings.sharedScreens, sharedScreens => change(current => ({ ...current, sharedScreens }))));

    // The models of shared screens: the row opens only while the switch is on and they are not all there.
    const screenModels = row("download", "meetingsScreenModels", "meetingsScreenModelsNote");
    dynamicNote(screenModels.note!, "meetingsScreenModelsNote", () => ({ size: size(state?.models.screens.bytes ?? 0), model: state?.models.screens.name ?? "" }));
    const screenStatus = h("span", { class: "meetings-model-status", "aria-live": "polite" });
    const downloadScreens = action("download", "meetingsDownload", async () => {
      await desktop.downloadMeetingModel("screens");
      await api.refresh();
    });
    screenModels.root.append(h("span", { class: "meetings-end" }, downloadScreens, screenStatus));
    const screenModelsBox = h("div", { class: "collapse", inert: true }, h("div", {}, screenModels.root));
    renders.push(() => {
      const current = state?.models.screens;
      const model = current?.status ?? "missing";
      screenStatus.dataset.status = model;
      const words = model === "ready" ? t("meetingsModelReady")
        : model === "downloading" ? fill(t("meetingsModelProgress"), { percent: Math.floor(100 * (current?.done ?? 0) / Math.max(1, current?.bytes ?? 1)) })
        : t(current?.error ? (current.error as Message) : "meetingsScreenModelsMissingRow");
      screenStatus.replaceChildren(icon(model === "ready" ? "circle-check" : "circle-alert"), h("span", {}, words));
      downloadScreens.hidden = model !== "missing";
      downloadScreens.disabled = !enabled;
      const open = settings.sharedScreens && model !== "ready";
      screenModelsBox.toggleAttribute("data-open", open);
      screenModelsBox.inert = !open;
      host.refreshIcons();
    });

    const names = row("id-card", "meetingsVoiceNames", "meetingsVoiceNamesNote", undefined, "label");
    names.root.append(toggle(names.label, () => settings.proposeNames, proposeNames => change(current => ({ ...current, proposeNames }))));

    const spoken = row("languages", "meetingsSpokenLanguage", "meetingsSpokenLanguageNote");
    spoken.root.append(select(spoken.label, [
      ["auto", "meetingsSpokenAuto"], ["es", "meetingsLanguageEs"], ["en", "meetingsLanguageEn"], ["pair", "meetingsSpokenPair"],
    ] as const, () => settings.spokenLanguage, spokenLanguage => change(current => ({ ...current, spokenLanguage }))));
    // The two languages of "Two languages", named in the language of the interface.
    const pairRow = row("languages", "meetingsSpokenPairRow", undefined);
    pairRow.root.classList.add("meetings-sub-row");
    const pairNames = () => new Intl.DisplayNames([host.language()], { type: "language" });
    const pairSelect = (at: 0 | 1) => {
      const control = h("select", { "aria-labelledby": pairRow.label.id });
      for (const code of spokenPairable) control.append(h("option", { value: code }));
      control.addEventListener("change", () => change(current => {
        const spokenPair: [string, string] = [...current.spokenPair];
        spokenPair[at] = control.value;
        return { ...current, spokenPair };
      }));
      renders.push(() => {
        const names = pairNames();
        [...control.options].forEach(option => { option.textContent = names.of(option.value) ?? option.value; });
        if (control.value !== settings.spokenPair[at] && document.activeElement !== control) control.value = settings.spokenPair[at];
        control.disabled = !enabled;
      });
      return h("span", { class: "group-by-control" }, control, icon("chevron-down"));
    };
    pairRow.root.append(pairSelect(0), pairSelect(1));
    const pairBox = h("div", { class: "collapse", inert: true }, h("div", {}, pairRow.root));
    renders.push(() => {
      const open = settings.spokenLanguage === "pair";
      pairBox.toggleAttribute("data-open", open);
      pairBox.inert = !open;
    });

    const language = row("globe", "meetingsSummaryLanguage", "meetingsSummaryLanguageNote");
    language.root.append(select(language.label, [
      ["asSpoken", "meetingsLanguageAsSpoken"], ["es", "meetingsLanguageEs"], ["en", "meetingsLanguageEn"],
    ] as const, () => settings.summaryLanguage, summaryLanguage => change(current => ({ ...current, summaryLanguage }))));

    const known = row("users", "meetingsKnownVoices", "meetingsKnownVoicesNote");
    dynamicNote(known.note!, "meetingsKnownVoicesNote", () => ({ n: voices }));
    const manage: HTMLButtonElement = action("settings", "meetingsManage", () => knownVoices.open(manage));
    known.root.append(manage);
    general.append(start.root, floating.root, live.root, screens.root, screenModelsBox, names.root, spoken.root, pairBox, language.root, known.root);
  }

  // --- Intelligence --------------------------------------------------------------------------------------------------

  const intelligence = h("div", { class: "meetings-panel" });
  const cloudNote = h("p", { class: "setting-note meetings-cloud-note" }, icon("info"), bind(h("span"), "meetingsCloudNote"));
  {
    const transcription = row("mic", "meetingsTranscription", "meetingsTranscriptionNote");
    dynamicNote(transcription.note!, "meetingsTranscriptionNote", () => ({ size: size(state?.models.transcription.bytes ?? 0), model: state?.models.transcription.name ?? "" }));
    const status = h("span", { class: "meetings-model-status" });
    const download = action("download", "meetingsDownload", async () => {
      await desktop.downloadMeetingModel("transcription");
      await api.refresh();
    });
    transcription.root.append(h("span", { class: "meetings-end" }, download, status));
    renders.push(() => {
      const current = state?.models.transcription;
      const model = current?.status ?? "missing";
      status.dataset.status = model;
      // A download that failed says why, until the next one starts.
      const words = model === "ready" ? t("meetingsModelReady")
        : model === "downloading" ? fill(t("meetingsModelProgress"), { percent: Math.floor(100 * (current?.done ?? 0) / Math.max(1, current?.bytes ?? 1)) })
        : t(current?.error ? (current.error as Message) : "meetingsModelMissing");
      status.replaceChildren(icon(model === "ready" ? "circle-check" : "circle-alert"), h("span", {}, words));
      download.hidden = model !== "missing";
      // The bar of the download is its percent in words; the view reads the state again until the download ends.
      status.setAttribute("aria-live", "polite");
      download.disabled = !enabled;
      host.refreshIcons();
    });

    // One engine, model and effort for each job. The model list comes from the service of the engine; the effort control hides
    // for a model that does not reason. Choosing another engine suggests low effort, which is what both jobs want.
    const efforts = [["low", "meetingsEffortLow", "zap"], ["medium", "meetingsEffortMedium", "timer"], ["high", "meetingsEffortHigh", "brain"]] as const;
    function profile(role: MeetingRole, glyph: string, title: Message, note: Message) {
      const engine = row(glyph, title, note);
      const button = h("button", { type: "button", class: "access-action outline meetings-engine-button", "aria-haspopup": "dialog" });
      const engineIcon = icon("laptop");
      const engineName = h("span", { class: "meetings-engine-name" });
      button.append(engineIcon, engineName, icon("chevron-down"));
      button.setAttribute("aria-labelledby", engine.label.id);
      button.addEventListener("click", () => picker.open(button, role));
      engine.root.append(button);

      const set = (apply: (current: { engine: MeetingEngine; effort: MeetingEffort | null }) => { engine: MeetingEngine; effort: MeetingEffort | null }) =>
        change(current => ({ ...current, [role]: apply(current[role]) }));

      const model = row("cpu", "meetingsModel", "meetingsModelNote");
      model.root.classList.add("meetings-sub-row");
      const picked = h("select", { "aria-labelledby": model.label.id });
      model.root.append(h("span", { class: "group-by-control" }, picked, icon("chevron-down")));
      const effort = row("brain", "meetingsEffort", "meetingsEffortNote");
      effort.root.classList.add("meetings-sub-row");
      const effortChoice = choice(effort.label, efforts, () => (settings[role].effort ?? "") as MeetingEffort, value => set(current => ({ ...current, effort: value })));
      effort.root.append(effortChoice.root);
      const box = (content: HTMLElement) => h("div", { class: "collapse", inert: true }, h("div", {}, content));
      const modelBox = box(model.root);
      const effortBox = box(effort.root);

      // The list of the engine in use, read from its service once for each engine.
      let listed: MeetingModel[] = [];
      let listedFor = "";
      const source = (engine: MeetingEngine) => (engine.kind === "plan" ? { plan: engine.plan } : engine.kind === "provider" ? { server: engine.server } : undefined);
      const current = () => {
        const engine = settings[role].engine;
        return engine.kind === "local" ? undefined : engine.kind === "provider" ? engine.model : engine.model ?? "";
      };
      renders.push(() => {
        const profile = settings[role];
        const [glyph, name] = engineLabel(profile.engine);
        engineIcon.dataset.lucide = glyph;
        setText(engineName, name);
        button.disabled = !enabled;
        const from = source(profile.engine);
        const key = JSON.stringify(from ?? null);
        if (key !== listedFor) {
          listedFor = key;
          listed = [];
          if (from) {
            void desktop.listMeetingModels(from).then(found => {
              if (listedFor === key) {
                listed = found;
                for (const apply of renders) apply();
              }
            }).catch(() => {});
          }
        }
        // A plan with no model of its own uses the suggested one of this job. A server needs a model, and shows the saved one.
        const chosen = current();
        const options: [string, string][] = [];
        if (profile.engine.kind === "plan") options.push(["", t("meetingsModelSuggested")]);
        for (const entry of listed) options.push([entry.id, entry.name]);
        if (chosen && !options.some(([id]) => id === chosen)) options.push([chosen, chosen]);
        if (picked.options.length !== options.length || options.some(([id, text], at) => picked.options[at]?.value !== id || picked.options[at]?.textContent !== text)) {
          picked.replaceChildren(...options.map(([id, text]) => h("option", { value: id }, text)));
        }
        if (document.activeElement !== picked) picked.value = chosen ?? "";
        picked.disabled = !enabled;
        const hasModel = profile.engine.kind !== "local";
        modelBox.toggleAttribute("data-open", hasModel);
        modelBox.inert = !hasModel;
        // What the chosen model takes. A plan on its suggested model, or a list that has not arrived, offers all three (ChatGPT
        // only; Copilot sends none).
        const known = listed.find(entry => entry.id === chosen);
        const takes: readonly MeetingEffort[] = known ? known.efforts
          : profile.engine.kind === "plan" && profile.engine.plan === "chatgpt" ? ["low", "medium", "high"] : [];
        for (const [value, button] of effortChoice.buttons) button.hidden = !takes.includes(value);
        effortBox.toggleAttribute("data-open", takes.length > 0);
        effortBox.inert = takes.length === 0;
      });
      picked.addEventListener("change", () => {
        const id = picked.value;
        const entry = listed.find(found => found.id === id);
        set(current => {
          const engine: MeetingEngine = current.engine.kind === "provider" ? { ...current.engine, model: id }
            : current.engine.kind === "plan" ? { kind: "plan", plan: current.engine.plan, ...(id ? { model: id } : {}) } : current.engine;
          // A model that takes the effort of the profile keeps it; one that does not reason has none to keep.
          const effort = entry && entry.efforts.length === 0 ? null : current.effort ?? (entry ? "low" : null);
          return { engine, effort };
        });
      });
      return [engine.root, modelBox, effortBox];
    }
    const formatRows = profile("format", "type", "meetingsFormat", "meetingsFormatNote");
    const summaryRows = profile("summary", "sparkles", "meetingsSummaryEngine", "meetingsSummaryEngineNote");

    const fallback = row("shield-check", "meetingsFallback", "meetingsFallbackNote");
    dynamicNote(fallback.note!, "meetingsFallbackNote", () => ({ size: size(state?.models.local.bytes ?? 0), model: state?.models.local.name ?? "" }));
    const localReady = () => state?.models.local.status === "ready";
    const downloadLocal = action("download", "meetingsDownload", () => desktop.downloadMeetingModel("local"));
    renders.push(() => {
      downloadLocal.hidden = localReady();
      downloadLocal.disabled = !enabled;
    });
    fallback.root.append(h("span", { class: "meetings-end" }, downloadLocal,
      toggle(fallback.label, () => settings.fallbackLocal, fallbackLocal => change(current => ({ ...current, fallbackLocal })), () => !localReady())));

    // The model that finds meetings by meaning: it runs on this device, and its index stays in the vault.
    const search = row("search", "meetingsSearchModel", "meetingsSearchModelNote");
    dynamicNote(search.note!, "meetingsSearchModelNote", () => ({ size: size(state?.models.embedding.bytes ?? 0), model: state?.models.embedding.name ?? "" }));
    const searchStatus = h("span", { class: "meetings-model-status", "aria-live": "polite" });
    const downloadSearch = action("download", "meetingsDownload", async () => {
      await desktop.downloadMeetingModel("embedding");
      await api.refresh();
    });
    search.root.append(h("span", { class: "meetings-end" }, downloadSearch, searchStatus));
    renders.push(() => {
      const current = state?.models.embedding;
      const model = current?.status ?? "missing";
      searchStatus.dataset.status = model;
      const words = model === "ready" ? t("meetingsModelReady")
        : model === "downloading" ? fill(t("meetingsModelProgress"), { percent: Math.floor(100 * (current?.done ?? 0) / Math.max(1, current?.bytes ?? 1)) })
        : t(current?.error ? (current.error as Message) : "meetingsModelMissing");
      searchStatus.replaceChildren(icon(model === "ready" ? "circle-check" : "circle-alert"), h("span", {}, words));
      downloadSearch.hidden = model !== "missing";
      downloadSearch.disabled = !enabled;
      host.refreshIcons();
    });

    // With a cloud engine, the text of the meeting goes to that provider. It opens only then.
    const cloud = h("div", { class: "collapse", inert: true }, h("div", {}, cloudNote));
    renders.push(() => {
      const open = settings.format.engine.kind !== "local" || settings.summary.engine.kind !== "local";
      cloud.toggleAttribute("data-open", open);
      cloud.inert = !open;
    });
    const instructions = row("scroll-text", "meetingsInstructions", "meetingsInstructionsNote");
    const editInstructions: HTMLButtonElement = action("pencil", "meetingsInstructionsEdit", () => summaryInstructions.open(editInstructions));
    instructions.root.append(editInstructions);
    renders.push(() => {
      editInstructions.disabled = !enabled;
    });
    intelligence.append(transcription.root, search.root, ...formatRows, ...summaryRows, instructions.root, fallback.root, cloud);
  }

  // --- Connection ----------------------------------------------------------------------------------------------------

  const connection = h("div", { class: "meetings-panel" });
  {
    const output = row("arrow-up-right", "meetingsOutput", "meetingsOutputNote");
    const outputChoice = choice(output.label, [["direct", "meetingsOutputDirect", "globe"], ["device", "meetingsOutputDevice", "laptop"]] as const,
      () => settings.output.kind, kind => change(current => ({
        ...current,
        // The device is the one chosen before, or the first that this device controls.
        output: kind === "direct" ? { kind } : { kind, device: settings.output.kind === "device" ? settings.output.device : devices[0]?.id ?? "" },
      })));
    output.root.append(outputChoice.root);
    // Another device needs one that this device controls.
    renders.push(() => {
      const button = outputChoice.buttons.get("device")!;
      if (devices.length === 0 && settings.output.kind !== "device") button.disabled = true;
    });

    const device = row("laptop", "meetingsDevice", "meetingsDeviceNote");
    const deviceSelect = h("select", { "aria-labelledby": device.label.id });
    deviceSelect.addEventListener("change", () => change(current => ({ ...current, output: { kind: "device", device: deviceSelect.value } })));
    device.root.append(h("span", { class: "group-by-control" }, deviceSelect, icon("chevron-down")));
    const deviceBox = h("div", { class: "collapse", inert: true }, h("div", {}, device.root));
    const warning = h("p", { class: "setting-note meetings-cloud-note" }, icon("info"), bind(h("span"), "meetingsOutputWarning"));
    const warningBox = h("div", { class: "collapse", inert: true }, h("div", {}, warning));
    renders.push(() => {
      const chosen = settings.output.kind === "device" ? settings.output.device : undefined;
      const options = devices.map(item => h("option", { value: item.id }, item.name));
      // A device that is gone shows as unavailable, and nothing is chosen for the person.
      if (chosen !== undefined && !devices.some(item => item.id === chosen)) {
        options.unshift(h("option", { value: chosen, disabled: true }, t("meetingsDeviceNone")));
      }
      if (options.length === 0) options.push(h("option", { value: "", disabled: true }, t("meetingsDeviceNone")));
      deviceSelect.replaceChildren(...options);
      deviceSelect.value = chosen ?? options[0].value;
      deviceSelect.disabled = !enabled;
      const open = settings.output.kind === "device";
      for (const box of [deviceBox, warningBox]) {
        box.toggleAttribute("data-open", open);
        box.inert = !open;
      }
    });

    const test = row("activity", "meetingsTest", "meetingsTestNote");
    // The answer shows next to the button: how long the engine took, or why it did not answer.
    const testState = h("span", { class: "meetings-model-status", role: "status", "aria-live": "polite" });
    const testButton = action("zap", "meetingsTestAction", async () => {
      testState.replaceChildren(icon("loader-circle"), h("span", {}, t("meetingsFormChecking")));
      testState.dataset.status = "downloading";
      host.refreshIcons();
      try {
        // Both jobs: the Resumen engine, then the Formato one when it is another service. The slower answer shows.
        const { millis: summaryMillis } = await desktop.testMeetingEngine("summary");
        const formatMillis = settings.format.engine.kind === "local" ? 0 : (await desktop.testMeetingEngine("format")).millis;
        const millis = Math.max(summaryMillis, formatMillis);
        testState.dataset.status = "ready";
        testState.replaceChildren(icon("circle-check"), h("span", {}, fill(t("meetingsTestOk"), { seconds: (millis / 1000).toFixed(1).replace(".", host.language() === "es" ? "," : ".") })));
      } catch (error) {
        testState.dataset.status = "missing";
        const key = typeof error === "string" && error in messages.en ? error as Message : "meetingsEngineFailed";
        testState.replaceChildren(icon("circle-alert"), h("span", {}, t(key)));
      }
      host.refreshIcons();
    });
    test.root.append(h("span", { class: "meetings-end" }, testState, testButton));
    renders.push(() => { testButton.disabled = !enabled; });
    connection.append(output.root, deviceBox, test.root, warningBox);
  }

  // --- Privacy -------------------------------------------------------------------------------------------------------

  const privacy = h("div", { class: "meetings-panel" });
  {
    const hide = row("eye-off", "meetingsHideOnCapture", "meetingsHideOnCaptureNote", undefined, "label");
    hide.root.append(toggle(hide.label, () => settings.hideOnCapture, hideOnCapture => change(current => ({ ...current, hideOnCapture }))));

    const touch = row("fingerprint", "meetingsTouchId", "meetingsTouchIdNote", undefined, "label");
    touch.root.append(toggle(touch.label, () => settings.requireTouchId, requireTouchId => change(current => ({ ...current, requireTouchId }))));
    const relock = row("lock", "meetingsRelock", undefined);
    relock.root.classList.add("meetings-sub-row");
    relock.root.append(choice(relock.label, [["screenLock", "meetingsRelockScreenLock", "lock"], ["idle10", "meetingsRelockIdle", "clock"]] as const,
      () => settings.relock, value => change(current => ({ ...current, relock: value }))).root);
    const relockBox = h("div", { class: "collapse", inert: true }, h("div", {}, relock.root));
    renders.push(() => {
      relockBox.toggleAttribute("data-open", settings.requireTouchId);
      relockBox.inert = !settings.requireTouchId;
    });

    const recovery = row("key-round", "meetingsRecovery", "meetingsRecoveryNote");
    const create = action("plus", "meetingsRecoveryCreate", async () => showPhrase(await desktop.createMeetingRecoveryPhrase(), create));
    const createLabel = create.querySelector<HTMLElement>("span")!;
    renders.push(() => {
      create.disabled = !enabled;
      const made = state?.vault.recovery ?? false;
      bind(createLabel, made ? "meetingsRecoveryReplace" : "meetingsRecoveryCreate");
      if (recovery.note) bind(recovery.note, made ? "meetingsRecoveryDone" : "meetingsRecoveryNote");
    });
    recovery.root.append(create);

    const retention = row("history", "meetingsRetention", "meetingsRetentionNote");
    retention.root.append(select(retention.label, [
      ["always", "meetingsRetentionAlways"], ["days30", "meetingsRetention30"], ["days7", "meetingsRetention7"],
    ] as const, () => settings.keepTranscripts, keepTranscripts => change(current => ({ ...current, keepTranscripts }))));
    // Without Accessibility the cover cannot see a capture, so the window can show in a shared screen.
    const hideWarning = h("p", { class: "setting-note meetings-cloud-note" }, icon("triangle-alert"), bind(h("span"), "meetingsHideNoAccessibility"));
    const hideWarningBox = h("div", { class: "collapse", inert: true }, h("div", {}, hideWarning));
    renders.push(() => {
      const open = settings.hideOnCapture && accessibility === "required";
      hideWarningBox.toggleAttribute("data-open", open);
      hideWarningBox.inert = !open;
    });
    privacy.append(hide.root, hideWarningBox, touch.root, relockBox, recovery.root, retention.root);
  }

  // --- The recovery phrase window ------------------------------------------------------------------------------------

  const phraseWindow = document.getElementById("meetings-phrase-window")!;
  const phraseWords = document.getElementById("meetings-phrase-words")!;
  // The words leave the page when the window closes, so nothing keeps them.
  const phraseDialog = mountWindow(phraseWindow, document.getElementById("meetings-phrase-close") ?? undefined, { onClose: () => phraseWords.replaceChildren() });
  document.getElementById("meetings-phrase-done")!.addEventListener("click", () => phraseDialog.close());

  /** Shows the words once, as text. The vault now has a phrase. */
  function showPhrase(phrase: string, from: HTMLElement): void {
    phraseWords.replaceChildren(...phrase.split(" ").map(word => h("li", {}, word)));
    phraseDialog.open(from, document.getElementById("meetings-phrase-done") ?? undefined);
    if (state) state.vault.recovery = true;
    for (const apply of renders) apply();
  }

  // --- The known voices window ----------------------------------------------------------------------------------------

  const knownVoices = mountKnownVoices({ translate: t, refreshIcons: host.refreshIcons, fail: error => host.fail(error), changed: () => void api.refresh().catch(() => {}) });

  // --- The summary instructions window ----------------------------------------------------------------------------------

  const summaryInstructions = mountInstructions({
    saved: () => settings.summaryInstructions,
    original: () => state?.summaryInstructions ?? "",
    save: summaryInstructions => change(current => ({ ...current, summaryInstructions })),
  });

  // --- The engine window --------------------------------------------------------------------------------------------

  function engineLabel(engine: MeetingEngine): [string, string] {
    switch (engine.kind) {
      case "local": return ["cpu", `${t("meetingsEngineLocal")} · ${state?.models.local.name ?? ""}`];
      case "plan": return engine.plan === "chatgpt" ? ["message-square", t("meetingsEngineChatgpt")] : ["bot", t("meetingsEngineCopilot")];
      case "provider": return ["server", fill(t("meetingsEngineProvider"), { name: servers.find(server => server.id === engine.server)?.name ?? engine.server, model: engine.model })];
    }
  }

  const picker = mountEnginePicker({
    translate: t,
    language: host.language,
    refreshIcons: host.refreshIcons,
    fail: error => host.fail(error),
    engine: role => settings[role].engine,
    // A new engine suggests low effort; the same engine with another model keeps what the person chose.
    choose: (role, engine) => change(current => {
      const before = current[role].engine;
      const same = before.kind === engine.kind && (engine.kind !== "plan" || (before as typeof engine).plan === engine.plan) && (engine.kind !== "provider" || (before as typeof engine).server === engine.server);
      return { ...current, [role]: { engine, effort: same ? current[role].effort : engine.kind === "local" ? null : "low" } };
    }),
    state: () => state,
    refresh: () => api.refresh(),
    servers: () => servers,
    reloadServers: async () => {
      servers = await desktop.getProviderServers().catch(() => servers);
      for (const apply of renders) apply();
    },
  });

  // --- Tabs ----------------------------------------------------------------------------------------------------------

  const settingsTabs = tabset({
    id: "meetings-settings", label: t("meetingsTabSettings"), translate: t,
    tabs: [
      { id: "general", title: "settingsGeneral", panel: general, icon: "settings" },
      { id: "intelligence", title: "meetingsTabIntelligence", panel: intelligence, icon: "sparkles" },
      { id: "connection", title: "meetingsTabConnection", panel: connection, icon: "link" },
      { id: "privacy", title: "settingsPrivacy", panel: privacy, icon: "shield" },
    ],
  });

  // While a meeting runs, "En curso" in the library shows the live view. A window that controls another device never
  // shows it: the live text belongs to the person at the device.
  const live = mountLiveView({
    translate: t,
    language: host.language,
    refreshIcons: host.refreshIcons,
    recordingChanged: () => void api.refresh().catch(() => {}),
    stop: () => desktop.stopMeetingRecording(),
    fail: error => host.fail(error),
    previewRecording: async () => (await desktop.getMeetingsState()).recording,
  });
  const library = mountLibrary({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: error => host.fail(error), remote: host.remote,
    settings: () => settings, live,
  });
  const settingsPanel = h("div", { class: "meetings-settings" }, settingsTabs.bar, settingsTabs.panels);
  // The settings belong to the person at this device, so a window that controls another one has no tab for them.
  settingsPanel.hidden = host.remote;
  const tabs = tabset({
    id: "meetings", label: t("meetings"), translate: t, natural: true,
    tabs: [
      { id: "library", title: "meetingsTabLibrary", panel: library.root, icon: "calendar-days" },
      { id: "settings", title: "meetingsTabSettings", panel: settingsPanel, icon: "settings" },
    ],
  });

  const unsupportedReason = h("p", { class: "setting-note" });
  const unsupportedBox = h("div", { class: "meetings-state", hidden: true }, icon("triangle-alert"),
    bind(h("h2"), "meetingsNotSupported"), unsupportedReason);
  // A vault that opened read-only after damage says so, and that nothing was deleted.
  const damagedNote = h("p", { class: "setting-note meetings-cloud-note", role: "status" }, icon("triangle-alert"), bind(h("span"), "vaultReadOnly"));
  const damagedBox = h("div", { class: "collapse", inert: true }, h("div", {}, damagedNote));
  renders.push(() => {
    const open = state?.vault.damaged === true;
    damagedBox.toggleAttribute("data-open", open);
    damagedBox.inert = !open;
  });
  const shown = h("div", { class: "meetings-shown" }, damagedBox, tabs.bar, tabs.panels);
  body.append(shown, unsupportedBox);
  // Copy and cut of meeting text go through the native, concealed pasteboard, never WebKit's rich copy.
  concealCopies(body, desktop.copyMeetingText, error => host.fail(error));
  host.refreshIcons();

  const recordText = record.querySelector<HTMLElement>("[data-text]")!;
  const recordTip = record.closest<HTMLElement>("[data-tip-text]")!;

  /** The button starts a recording, and stops the one that runs. */
  function showRecording(): void {
    const on = !!state?.recording;
    recordText.dataset.text = on ? "meetingsStop" : "meetingsRecord";
    recordTip.dataset.tipText = on ? "meetingsStopTip" : "meetingsRecordTip";
    setText(recordText, t(on ? "meetingsStop" : "meetingsRecord"));
    setAttribute(record, "aria-pressed", String(on));
    if (state) void library.state(state);
  }

  record.addEventListener("click", () => {
    const act = state?.recording ? desktop.stopMeetingRecording() : desktop.startMeetingRecording();
    act.then(() => api.refresh()).catch((error: unknown) => host.fail(error));
  });

  // --- What the view shows -------------------------------------------------------------------------------------------

  function showSupport(): void {
    const unsupported = supported === false;
    setHidden(shown, unsupported);
    setHidden(unsupportedBox, !unsupported);
    const reason = state?.reason ?? "system";
    setText(unsupportedReason, t(reason === "processor" ? "meetingsReasonProcessor" : reason === "systemVersion" ? "meetingsReasonSystemVersion" : "meetingsReasonSystem"));
  }

  const api = {
    /**
     * Shows the saved settings. `available` is false while the app loads or the worker is not there, and `supports` is
     * `undefined` until the statuses are known.
     */
    render(next: MeetingsSettings, available: boolean, supports: boolean | undefined): void {
      settings = next;
      enabled = available && !host.remote;
      const changed = supports !== supported;
      supported = supports;
      for (const apply of renders) apply();
      record.disabled = !available || supports === false;
      setAttribute(record, "aria-disabled", String(record.disabled));
      if (changed) showSupport();
    },
    /** Sets every word again after a change of language. */
    retranslate(): void {
      retranslate();
      showRecording();
      settingsTabs.retranslate();
      tabs.retranslate();
      library.retranslate();
      knownVoices.retranslate();
      picker.retranslate();
      for (const apply of renders) apply();
      showSupport();
    },
    /** Opens a meeting by its id, from the floating window's "Abrir" or "Ver reunión". */
    open(id: string): void {
      tabs.select("library");
      void library.open(id).catch((error: unknown) => host.fail(error));
    },
    /** Reads what only this device knows. A window that controls another device reads none of it. */
    async refresh(): Promise<void> {
      if (host.remote) return;
      const [nextState, nextVoices, overview, nextServers, nextAccessibility] = await Promise.all([
        desktop.getMeetingsState(),
        desktop.listMeetingVoices().catch(() => []),
        desktop.getDevices().catch(() => undefined),
        desktop.getProviderServers().catch(() => servers),
        desktop.getActivityAccessibility().catch(() => accessibility),
      ]);
      state = nextState;
      accessibility = nextAccessibility;
      servers = nextServers;
      voices = nextVoices.length;
      devices = (overview?.devices ?? []).map(({ id, name }) => ({ id, name }));
      for (const apply of renders) apply();
      showSupport();
      showRecording();
      picker.update();
      // A download shows its progress, so the state is read again while one runs.
      window.clearTimeout(pollTimer);
      if (state.models.transcription.status === "downloading" || state.models.embedding.status === "downloading" || state.models.screens.status === "downloading") pollTimer = window.setTimeout(() => api.refresh().catch(() => {}), 1000);
    },
  };
  return api;
}
