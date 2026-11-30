import "./meetings.css";
import { desktop, defaults, type ActivityAccessibility, type MeetingEffort, type MeetingEngine, type MeetingModel, type MeetingRole, type MeetingsSettings, type MeetingsState, type ProviderServerState } from "./desktop";
import { fill, h, icon, labels, setAttribute, setText } from "./dom";
import { formatBytes } from "./files";
import { messages, type Language, type Message } from "./messages";

/** The languages that may be paired for a meeting (Whisper codes), as `PAIRABLE` in `meetings/settings.rs`. */
const spokenPairable = ["es", "en", "pt", "fr", "de", "it", "ca", "nl", "pl", "ja"] as const;
import { mountEnginePicker } from "./meetings-engine";
import { mountModels } from "./meetings-models";
import { concealCopies } from "./meeting-copy";
import { mountLibrary } from "./meeting-library";
import { mountLiveView } from "./meeting-view";
import { setHidden } from "./motion";
import { tabset } from "./tabs";
import { mountInstructions } from "./meeting-instructions";
import { mountKnownVoices } from "./meeting-known-voices";
import { mountMyVoice } from "./meeting-my-voice";
import { mountGlossary } from "./meeting-glossary";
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
  /** Opens the Devices view, where a device is paired. */
  openDevices(): void;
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
  const myVoice = mountMyVoice({ translate: t, refreshIcons: host.refreshIcons, fail: error => host.fail(error), enabled: () => enabled });
  const glossary = mountGlossary({ translate: t, refreshIcons: host.refreshIcons, fail: error => host.fail(error), enabled: () => enabled });
  renders.push(() => {
    myVoice.render();
    glossary.render();
  });
  {
    const start = row("circle-play", "meetingsOnStart", "meetingsOnStartNote");
    start.root.append(choice(start.label, [["ask", "meetingsOnStartAsk", "circle-help"], ["record", "meetingsOnStartRecord", "circle-dot"]] as const,
      () => settings.onStart, onStart => change(current => ({ ...current, onStart }))).root);

    const floating = row("picture-in-picture-2", "meetingsFloating", "meetingsFloatingNote");
    floating.root.append(choice(floating.label,
      [["text", "meetingsModeText", "align-left"], ["summary", "meetingsModeSummary", "list-checks"], ["both", "meetingsModeBoth", "columns-2"]] as const,
      () => settings.floatingMode, floatingMode => change(current => ({ ...current, floatingMode }))).root);

    const screens = row("monitor", "meetingsSharedScreens", "meetingsSharedScreensNote", undefined, "label");
    screens.root.append(toggle(screens.label, () => settings.sharedScreens, sharedScreens => change(current => ({ ...current, sharedScreens }))));

    // The models of shared screens: the row opens only while the switch is on and they are not all there.
    const screenModels = row("download", "meetingsScreenModelsRow", undefined);
    screenModels.root.append(goModels());
    const screenModelsBox = h("div", { class: "collapse", inert: true }, h("div", {}, screenModels.root));
    renders.push(() => {
      const open = settings.sharedScreens && (state?.models.screens.status ?? "ready") !== "ready";
      screenModelsBox.toggleAttribute("data-open", open);
      screenModelsBox.inert = !open;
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
    // "Tu voz" and the words of the meetings feed the transcript, so they sit with the languages and the voices.
    general.append(start.root, floating.root, screens.root, screenModelsBox, names.root, spoken.root, pairBox, language.root, myVoice.root, glossary.root, known.root);
  }

  // --- Formatting and Summary ----------------------------------------------------------------------------------------

  /** A button that leads to the Models tab. */
  function goModels(): HTMLButtonElement {
    const button = h("button", { type: "button", class: "access-action outline" }, icon("arrow-right"), bind(h("span"), "meetingsGoModels"));
    button.addEventListener("click", () => settingsTabs.select("models"));
    return button;
  }

  /** The engine of one job in plain rows: engine, model, effort, and what the app suggests with a way back to it. The model
      list comes from the service of the engine, and the effort control hides for a model that does not reason. */
  const efforts = [["low", "meetingsEffortLow", "zap"], ["medium", "meetingsEffortMedium", "timer"], ["high", "meetingsEffortHigh", "brain"]] as const;
  function profile(role: MeetingRole) {
    const engine = row("server", "meetingsEngineRow", "meetingsEngineRowNote");
    const button = h("button", { type: "button", class: "access-action outline meetings-engine-button", "aria-haspopup": "dialog" });
    const engineIcon = icon("laptop");
    const engineName = h("span", { class: "meetings-engine-name" });
    button.append(engineIcon, engineName, icon("chevron-down"));
    button.setAttribute("aria-labelledby", engine.label.id);
    button.addEventListener("click", () => picker.open(button, role));
    engine.root.append(button);

    const set = (apply: (current: { engine: MeetingEngine; effort: MeetingEffort | null }) => { engine: MeetingEngine; effort: MeetingEffort | null }) =>
      change(current => ({ ...current, [role]: apply(current[role]) }));
    const box = (content: HTMLElement) => h("div", { class: "collapse", inert: true }, h("div", {}, content));

    const model = row("cpu", "meetingsModel", "meetingsModelNote");
    const picked = h("select", { "aria-labelledby": model.label.id });
    model.root.append(h("span", { class: "group-by-control" }, picked, icon("chevron-down")));
    const effort = row("brain", "meetingsEffort", "meetingsEffortNote");
    const effortChoice = choice(effort.label, efforts, () => (settings[role].effort ?? "") as MeetingEffort, value => set(current => ({ ...current, effort: value })));
    effort.root.append(effortChoice.root);

    // What the app suggests: the model of the job and the effort. The label says both, and the button brings them back.
    const suggestionLabel = h("span", { class: "setting-label", id: uid() });
    const suggestionNote = bind(h("span", { class: "setting-note" }), "meetingsSuggestedNote");
    const reset = h("button", { type: "button", class: "access-action outline" }, icon("rotate-ccw"), bind(h("span"), "meetingsResetSuggested"));
    const resetTip = h("span", { class: "tip" }, reset);
    const suggested = h("div", { class: "setting-row meetings-row" }, icon("sparkles"), h("span", { class: "option-text" }, suggestionLabel, suggestionNote), resetTip);

    const modelBox = box(model.root);
    const effortBox = box(effort.root);
    const suggestedBox = box(suggested);

    // The list of the engine in use, read from its service once for each engine.
    let listed: MeetingModel[] = [];
    let listedFor = "";
    const source = (engine: MeetingEngine) => (engine.kind === "plan" ? { plan: engine.plan } : engine.kind === "provider" ? { server: engine.server } : undefined);
    const current = () => {
      const engine = settings[role].engine;
      return engine.kind === "local" ? undefined : engine.kind === "provider" ? engine.model : engine.model ?? "";
    };
    /** The efforts the chosen model takes. A plan on a model that the list does not hold, or a list that has not arrived, offers all three for ChatGPT only. */
    const takesOf = (chosen: string | undefined): readonly MeetingEffort[] => {
      const known = listed.find(entry => entry.id === chosen);
      const engine = settings[role].engine;
      return known ? known.efforts : engine.kind === "plan" && engine.plan === "chatgpt" ? ["low", "medium", "high"] : [];
    };
    /** The profile that the app suggests for what is chosen now, and the words that say it. */
    const suggestion = (): { target: { engine: MeetingEngine; effort: MeetingEffort | null }; text: string } | undefined => {
      const engine = settings[role].engine;
      const lowWord = t("meetingsEffortLow").toLowerCase();
      if (engine.kind === "local") return { target: { engine, effort: null }, text: fill(t("meetingsSuggestedModel"), { model: state?.models.local.name ?? "" }) };
      if (engine.kind === "plan") {
        const id = state?.suggested[role][engine.plan] ?? "";
        const name = listed.find(entry => entry.id === id)?.name ?? id;
        const low = takesOf(id).includes("low");
        return {
          target: { engine: { kind: "plan", plan: engine.plan, model: id }, effort: low ? "low" : null },
          text: fill(t(low ? "meetingsSuggestedFull" : "meetingsSuggestedModel"), { model: name, effort: lowWord }),
        };
      }
      const low = takesOf(engine.model).includes("low");
      return low ? { target: { engine, effort: "low" }, text: fill(t("meetingsSuggestedEffort"), { effort: lowWord }) } : undefined;
    };
    reset.addEventListener("click", () => {
      const suggested = suggestion();
      if (suggested) set(() => suggested.target);
    });

    renders.push(() => {
      const saved = settings[role];
      const [glyph, name] = engineLabel(saved.engine);
      engineIcon.dataset.lucide = glyph;
      setText(engineName, name);
      button.disabled = !enabled;
      const from = source(saved.engine);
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
      if (saved.engine.kind === "plan") {
        const id = state?.suggested[role][saved.engine.plan] ?? "";
        options.push(["", `${t("meetingsModelSuggested")} · ${listed.find(entry => entry.id === id)?.name ?? id}`]);
      }
      for (const entry of listed) options.push([entry.id, entry.name]);
      if (chosen && !options.some(([id]) => id === chosen)) options.push([chosen, chosen]);
      if (picked.options.length !== options.length || options.some(([id, text], at) => picked.options[at]?.value !== id || picked.options[at]?.textContent !== text)) {
        picked.replaceChildren(...options.map(([id, text]) => h("option", { value: id }, text)));
      }
      if (document.activeElement !== picked) picked.value = chosen ?? "";
      picked.disabled = !enabled;
      const hasModel = saved.engine.kind !== "local";
      modelBox.toggleAttribute("data-open", hasModel);
      modelBox.inert = !hasModel;
      // A plan on its suggested model has none saved, so its effort is read for the suggested id.
      const takes = takesOf(saved.engine.kind === "plan" && !chosen ? state?.suggested[role][saved.engine.plan] : chosen);
      for (const [value, effortButton] of effortChoice.buttons) effortButton.hidden = !takes.includes(value);
      effortBox.toggleAttribute("data-open", takes.length > 0);
      effortBox.inert = takes.length === 0;
      // The suggestion, and whether the profile is already it. A plan with no model saved uses the suggested one.
      const suggestedNow = suggestion();
      if (suggestedNow) setText(suggestionLabel, suggestedNow.text);
      const target = suggestedNow?.target.engine;
      const sameEngine = target !== undefined && (saved.engine.kind === "plan" && target.kind === "plan"
        ? saved.engine.plan === target.plan && (saved.engine.model ?? target.model) === target.model
        : JSON.stringify(target) === JSON.stringify(saved.engine));
      const same = suggestedNow !== undefined && sameEngine && suggestedNow.target.effort === saved.effort;
      reset.disabled = !enabled || same;
      if (same) resetTip.setAttribute("data-tip", t("meetingsResetSuggestedDone"));
      else resetTip.removeAttribute("data-tip");
      suggestedBox.toggleAttribute("data-open", suggestedNow !== undefined);
      suggestedBox.inert = suggestedNow === undefined;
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

    // With a cloud engine, the text of the meeting goes to that provider. It opens only then.
    const cloudNote = h("p", { class: "setting-note meetings-cloud-note" }, icon("info"), bind(h("span"), "meetingsCloudNote"));
    const cloud = box(cloudNote);
    renders.push(() => {
      const open = settings[role].engine.kind !== "local";
      cloud.toggleAttribute("data-open", open);
      cloud.inert = !open;
    });
    return [engine.root, modelBox, effortBox, suggestedBox, cloud];
  }

  const formatPanel = h("div", { class: "meetings-panel" });
  formatPanel.append(bind(h("p", { class: "setting-note meetings-intro" }), "meetingsFormatNote"), ...profile("format"));

  const summaryPanel = h("div", { class: "meetings-panel" });
  {
    summaryPanel.append(bind(h("p", { class: "setting-note meetings-intro" }), "meetingsSummaryEngineNote"), ...profile("summary"));

    // How often the running summary updates by itself: off, a preset, or a duration of the person's own. "Actualizar resumen"
    // and the end of the meeting update it either way.
    const presets = [30, 60, 120, 300, 600] as const;
    const live = row("history", "meetingsLiveSummary", "meetingsLiveNote");
    live.root.classList.add("meetings-wide-row");
    const every = (seconds: number) => (seconds < 60 ? `${seconds} s` : `${seconds / 60} min`);
    const offButton = h("button", { type: "button", "aria-pressed": "false" }, icon("hand"), bind(h("span"), "meetingsLiveOff"));
    const presetButtons = presets.map(seconds => [seconds, h("button", { type: "button", "aria-pressed": "false" }, icon("timer"), h("span", {}, every(seconds)))] as const);
    const customButton = h("button", { type: "button", "aria-pressed": "false" }, icon("sliders-horizontal"), bind(h("span"), "meetingsLiveCustom"));
    const group = h("div", { class: "segments segment-icons meetings-choice", role: "group", "aria-labelledby": live.label.id, "data-fit": true },
      offButton, ...presetButtons.map(([, button]) => button), customButton, h("span", { class: "segment-indicator", "aria-hidden": "true" }));
    // The custom field: a number and its unit, as the timer of Run for.
    const amount = h("input", { class: "field run-for-duration", type: "number", min: "1", step: "1", inputmode: "numeric" });
    bind(amount, "meetingsLiveCustomLabel", "aria-label");
    const unit = h("select", {}, h("option", { value: "minutes" }), h("option", { value: "seconds" }));
    bind(unit, "meetingsLiveCustomLabel", "aria-label");
    track(() => { unit.options[0].textContent = t("runForMinutes"); unit.options[1].textContent = t("runForSeconds"); });
    const customLabel = bind(h("span", { class: "setting-label", id: uid() }), "meetingsLiveCustomLabel");
    const customNote = bind(h("span", { class: "setting-note" }), "meetingsLiveCustomNote");
    const customRow = h("div", { class: "meetings-custom-every" }, customLabel,
      h("div", { class: "run-for-timer" }, amount, h("div", { class: "run-for-unit" }, unit, icon("chevron-right"))), customNote);
    const customBox = h("div", { class: "collapse", inert: true }, h("div", {}, customRow));
    const warning = h("p", { class: "setting-note meetings-cloud-note", "data-warning": true }, icon("triangle-alert"), bind(h("span"), "meetingsLiveCloudWarn"));
    const warningBox = h("div", { class: "collapse", inert: true }, h("div", {}, warning));
    live.root.append(h("div", { class: "meetings-wide" }, group, customBox, warningBox));

    let customOpen = false;
    let lastInterval = 600;
    const save = (seconds: number) => change(current => ({ ...current, liveSummarySeconds: seconds }));
    offButton.addEventListener("click", () => { customOpen = false; save(0); });
    for (const [seconds, button] of presetButtons) button.addEventListener("click", () => { customOpen = false; save(seconds); });
    customButton.addEventListener("click", () => {
      customOpen = true;
      if (settings.liveSummarySeconds === 0) save(lastInterval);
      else for (const apply of renders) apply();
    });
    const commit = () => {
      const seconds = Math.min(14400, Math.max(30, Math.round(amount.valueAsNumber * (unit.value === "minutes" ? 60 : 1)) || lastInterval));
      lastInterval = seconds;
      save(seconds);
    };
    amount.addEventListener("change", commit);
    unit.addEventListener("change", commit);
    const selected = () => (customOpen ? "custom" : settings.liveSummarySeconds === 0 ? "off"
      : (presets as readonly number[]).includes(settings.liveSummarySeconds) ? String(settings.liveSummarySeconds) : "custom");
    renders.push(() => {
      const seconds = settings.liveSummarySeconds;
      if (seconds > 0) lastInterval = seconds;
      const now = selected();
      const all: [string, HTMLButtonElement][] = [["off", offButton], ...presetButtons.map(([value, button]) => [String(value), button] as [string, HTMLButtonElement]), ["custom", customButton]];
      for (const [value, button] of all) {
        setAttribute(button, "aria-pressed", String(now === value));
        button.disabled = !enabled;
      }
      // A saved value shows in the unit that holds it whole.
      if (document.activeElement !== amount && document.activeElement !== unit) {
        const shown = lastInterval % 60 === 0 ? ["minutes", lastInterval / 60] as const : ["seconds", lastInterval] as const;
        unit.value = shown[0];
        amount.value = String(shown[1]);
      }
      amount.disabled = unit.disabled = !enabled;
      customBox.toggleAttribute("data-open", now === "custom");
      customBox.inert = now !== "custom";
      const loud = seconds > 0 && seconds < 300 && settings.summary.engine.kind !== "local";
      warningBox.toggleAttribute("data-open", loud);
      warningBox.inert = !loud;
    });

    const instructions = row("scroll-text", "meetingsInstructions", "meetingsInstructionsNote");
    const editInstructions: HTMLButtonElement = action("pencil", "meetingsInstructionsEdit", () => summaryInstructions.open(editInstructions));
    instructions.root.append(editInstructions);
    renders.push(() => {
      editInstructions.disabled = !enabled;
    });

    const fallback = row("shield-check", "meetingsFallback", "meetingsFallbackNote");
    dynamicNote(fallback.note!, "meetingsFallbackNote", () => ({ size: size(state?.models.local.bytes ?? 0), model: state?.models.local.name ?? "" }));
    const localReady = () => state?.models.local.status === "ready";
    const toModels = goModels();
    renders.push(() => {
      toModels.hidden = localReady();
      toModels.disabled = !enabled;
    });
    fallback.root.append(h("span", { class: "meetings-end" }, toModels,
      toggle(fallback.label, () => settings.fallbackLocal, fallbackLocal => change(current => ({ ...current, fallbackLocal })), () => !localReady())));
    summaryPanel.append(live.root, instructions.root, fallback.root);
  }

  // --- Models --------------------------------------------------------------------------------------------------------

  const modelsPanel = mountModels({
    translate: t,
    language: host.language,
    refreshIcons: host.refreshIcons,
    fail: error => host.fail(error),
    settings: () => settings,
    models: () => state?.models,
    enabled: () => enabled,
    refresh: () => api.refresh(),
  });
  renders.push(() => modelsPanel.render());

  // --- Connection ----------------------------------------------------------------------------------------------------

  const connection = h("div", { class: "meetings-panel" });
  {
    const output = row("arrow-up-right", "meetingsOutput", "meetingsOutputNote");
    const outputChoice = choice(output.label, [["direct", "meetingsOutputDirect", "globe"], ["device", "meetingsOutputDevice", "laptop"]] as const,
      () => settings.output.kind, kind => {
        // Another device needs one that this device controls.
        if (kind === "device" && devices.length === 0 && settings.output.kind !== "device") return;
        change(current => ({
          ...current,
          // The device is the one chosen before, or the first that this device controls.
          output: kind === "direct" ? { kind } : { kind, device: settings.output.kind === "device" ? settings.output.device : devices[0]?.id ?? "" },
        }));
      });
    output.root.append(outputChoice.root);
    // Each option says in plain words what it is. Without a paired device the second one is off and says why, with a way to pair one.
    const directButton = outputChoice.buttons.get("direct")!;
    const deviceButton = outputChoice.buttons.get("device")!;
    directButton.classList.add("reason");
    deviceButton.classList.add("reason");
    const pair = h("button", { type: "button", class: "paired-link" }, bind(h("span"), "meetingsOutputPairDevices"), icon("arrow-right"));
    pair.addEventListener("click", () => host.openDevices());
    const pairNote = h("p", { class: "setting-note meetings-cloud-note" }, icon("info"), h("span", {}, bind(h("span"), "meetingsOutputNoDevice"), " ", pair));
    const pairBox = h("div", { class: "collapse", inert: true }, h("div", {}, pairNote));
    renders.push(() => {
      directButton.setAttribute("data-tip", t("meetingsOutputDirectTip"));
      const none = devices.length === 0 && settings.output.kind !== "device";
      deviceButton.setAttribute("data-tip", t(none ? "meetingsOutputNoDeviceTip" : "meetingsOutputDeviceTip"));
      setAttribute(deviceButton, "aria-disabled", String(none));
      deviceButton.toggleAttribute("data-blocked", none);
      pairBox.toggleAttribute("data-open", none);
      pairBox.inert = !none;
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
    connection.append(output.root, pairBox, deviceBox, test.root, warningBox);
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
      { id: "format", title: "meetingsTabFormat", panel: formatPanel, icon: "type" },
      { id: "summary", title: "meetingsTabSummary", panel: summaryPanel, icon: "sparkles" },
      { id: "models", title: "meetingsTabModels", panel: modelsPanel.panel, icon: "hard-drive" },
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
      myVoice.retranslate();
      glossary.retranslate();
      picker.retranslate();
      modelsPanel.retranslate();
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
      // What the vault keeps for the person: whether their voice is recorded, and their words.
      void myVoice.load();
      void glossary.load();
      // A download shows its progress, so the state is read again while one runs.
      window.clearTimeout(pollTimer);
      if (Object.values(state.models).some(model => model.status === "downloading")) pollTimer = window.setTimeout(() => api.refresh().catch(() => {}), 1000);
    },
  };
  return api;
}
