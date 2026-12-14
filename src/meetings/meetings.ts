import "./meetings.css";
import { desktop, defaults, type ActivityAccessibility, type MeetingEffort, type MeetingEngine, type MeetingModel, type MeetingModelKind, type MeetingPlan, type MeetingRole, type MeetingsSettings, type MeetingsState, type ProviderServerState, type ProviderTemplate } from "../bridge/desktop";
import { anyIcon } from "../ui/cards";
import { meetingTitle } from "../bridge/meeting-title";
import { speechModels } from "../bridge/meeting-asr";
import { collapse, disclosure, fill, h, icon, labels, setAttribute, setText } from "../ui/dom";
import { formatBytes } from "../bridge/files";
import { messages, type Language, type Message } from "../i18n/messages";

/** The languages that may be paired for a meeting (Whisper codes), as `PAIRABLE` in `meetings/settings.rs`. */
const spokenPairable = ["es", "en", "pt", "fr", "de", "it", "ca", "nl", "pl", "ja"] as const;
import { mountEnginePicker, planGlyph, remember, rememberedModels } from "./meetings-engine";
import { mountSetup } from "./meeting-setup";
import { mountModels, percent, setSlot } from "./meetings-models";
import { concealCopies } from "./meeting-copy";
import { mountLibrary } from "./meeting-library";
import { mountLiveView } from "./meeting-view";
import { durations, enterNode, fadeText, fadeThrough, hideNow, only, setHidden, spotlight, swap } from "../ui/motion";
import { tabset } from "../ui/tabs";
import { actionButton, confirmInline, emptyState, iconButton, infoTip, notice, progressBar, segments, settingRow, switchControl, textField, tip } from "../ui/ui";
import { mountInstructions } from "./meeting-instructions";
import { mountKnownVoices } from "./meeting-known-voices";
import { mountMyVoice } from "./meeting-my-voice";
import { mountPreparation } from "./meeting-preparation";
import { mountGlossary } from "./meeting-glossary";
import { mountWindow } from "../ui/windows";
import { askPermission } from "../ui/permission";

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
  openMeetings?(): void;
  saveBeforeRecording?(): Promise<void>;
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

  /**
   * Changes the settings. Choosing what needs a model starts its download at once (shared screens on, the summaries on
   * this device, another transcription model): the choice is the person's yes, and the option cannot work without it.
   * A choice that no longer uses a model pauses its download, and the part already here stays for later.
   */
  const change = (apply: (current: MeetingsSettings) => MeetingsSettings) => {
    host.update(current => {
      const next = apply(current);
      const local = (value: MeetingsSettings) => value.summary.engine.kind === "local" || value.format.engine.kind === "local";
      const dropped: MeetingModelKind[] = [
        ...(current.sharedScreens && !next.sharedScreens ? ["screens" as const] : []),
        ...(local(current) && !local(next) ? ["local" as const] : []),
      ];
      for (const kind of dropped) {
        if (state?.models[kind].status === "downloading") void desktop.pauseMeetingModel(kind).then(() => api.refresh()).catch(host.fail);
      }
      const added: MeetingModelKind[] = [
        ...(!current.sharedScreens && next.sharedScreens ? ["screens" as const] : []),
        ...(!local(current) && local(next) ? ["local" as const] : []),
        ...speechModels(next).filter(kind => !speechModels(current).includes(kind)),
      ];
      for (const kind of added) {
        const status = state?.models[kind].status;
        if (status === "missing" || status === "paused") void desktop.downloadMeetingModel(kind).then(() => api.refresh()).catch(host.fail);
      }
      return next;
    });
  };

  // --- Pieces of a row -----------------------------------------------------------------------------------------------

  /** A line of the settings card: an icon, its name with a note under it, and its control at the end. */
  function row(glyph: string, title: Message, noteKey: Message | undefined, control?: HTMLElement | false, tag: "div" | "label" = "div") {
    const label = bind(h("span", { class: "setting-label", id: uid() }), title);
    const note = noteKey ? bind(h("span", { class: "setting-note" }), noteKey) : undefined;
    const root = settingRow({ icon: glyph, label, note, class: "meetings-row", as: tag, control: control || undefined });
    return { root, label, note };
  }

  /** An exclusive choice with an icon and a word for each option, as `.segments` draws it. */
  function choice<T extends string>(
    label: HTMLElement, options: readonly (readonly [T, Message, string])[], read: () => T, write: (value: T) => void,
  ) {
    const root = segments({
      name: "choice", icons: true, fit: true, class: "meetings-choice", labelledBy: label.id,
      choices: options.map(([value, key, glyph]) => ({ value, icon: glyph, label: bind(h("span"), key) })),
    });
    const buttons = options.map(([value], at) => {
      const button = root.querySelectorAll("button")[at] as HTMLButtonElement;
      button.addEventListener("click", () => write(value));
      return [value, button] as const;
    });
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
    const { input, root } = switchControl({ attributes: { "aria-labelledby": label.id } });
    input.addEventListener("change", () => write(input.checked));
    renders.push(() => {
      if (input.checked !== read()) input.checked = read();
      input.disabled = !enabled || unavailable();
    });
    return root;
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
    return actionButton({
      icon: glyph, label: bind(h("span"), key),
      onClick: () => void Promise.resolve(run()).catch((error: unknown) => host.fail(error)),
    });
  }

  /** A note that sets its text from a value and keeps its place while it has none. */
  function dynamicNote(node: HTMLElement, key: Message, values: () => Record<string, string | number>) {
    track(() => setText(node, fill(t(key), values())), false);
    renders.push(() => setText(node, fill(t(key), values())));
  }

  const size = (bytes: number) => formatBytes(bytes, host.language());

  /** Which folds the person opened, kept in this viewer's browser: a fold id and a flag, never meeting content. */
  const foldKey = "lazy-worker.meetings.intelligence";
  function readFolds(): Record<string, boolean> {
    try {
      const value: unknown = JSON.parse(localStorage.getItem(foldKey) ?? "{}");
      return value && typeof value === "object" ? value as Record<string, boolean> : {};
    } catch {
      return {};
    }
  }
  /** The sections of an accordion, by its name: opening one closes the others. */
  const accordions = new Map<string, { id: string; fold: ReturnType<typeof disclosure> }[]>();
  /** Keeps which folds are open for the next time. */
  function saveFolds(changes: Record<string, boolean>): void {
    try {
      localStorage.setItem(foldKey, JSON.stringify({ ...readFolds(), ...changes }));
    } catch {
      // Without storage the sections open again next time.
    }
  }

  /**
   * A section: a heading line across the pane (its icon, its name, an optional note, what it holds now in `summary`, and
   * the chevron at the end) that folds what follows. It reads as a heading, never as one more option. Advanced starts
   * closed; the others open. A section of an `accordion` starts closed, and only one of its sections is open at a time.
   */
  function section(id: string, glyph: string, title: Message, note: Message | undefined, children: HTMLElement[], closedAtFirst = false,
    options: { summary?: HTMLElement; accordion?: string } = {}) {
    const name = bind(h("span", { class: "meetings-section-name", id: uid() }), title);
    const peers = options.accordion ? accordions.get(options.accordion) ?? [] : [];
    const fold = disclosure({
      label: [h("span", { class: "meetings-section-icon" }, icon(glyph)),
        h("span", { class: "meetings-section-words" }, name, note && bind(h("span", { class: "setting-note" }), note)),
        ...(options.summary ? [options.summary] : [])],
      class: "meetings-section-trigger", chevron: "end",
      onChange: open => {
        const group = options.accordion ? accordions.get(options.accordion) ?? [] : [];
        const closed = open ? group.filter(peer => peer.id !== id && peer.fold.open) : [];
        for (const peer of closed) peer.fold.set(false);
        saveFolds({ [id]: open, ...Object.fromEntries(closed.map(peer => [peer.id, false])) });
      },
    }, ...children);
    const opened = closedAtFirst || options.accordion ? readFolds()[id] === true : readFolds()[id] !== false;
    fold.set(opened && !peers.some(peer => peer.fold.open));
    if (options.accordion) accordions.set(options.accordion, [...peers, { id, fold }]);
    return { fold, name, root: h("section", { class: "meetings-section" }, h("h3", { class: "meetings-section-head" }, fold.trigger), fold.root) };
  }

  /** Opens one section of an accordion and closes the others, as a press on its heading does. */
  function openSection(accordion: string, id: string): void {
    for (const peer of accordions.get(accordion) ?? []) {
      if (peer.fold.open !== (peer.id === id)) peer.fold.set(peer.id === id);
    }
    saveFolds(Object.fromEntries((accordions.get(accordion) ?? []).map(peer => [peer.id, peer.id === id])));
  }

  /** What a section holds now, beside its heading: words, and with `marked` a dot that is full while it is ready. */
  function summaryMark(marked: boolean) {
    const words = h("span", { class: "meetings-section-summary-words" });
    const mark = marked ? h("span", { class: "meetings-state-mark" }, h("span", { class: "meetings-state-dot", "aria-hidden": "true" }), h("span")) : undefined;
    const root = h("span", { class: "meetings-section-summary" }, words, mark);
    return {
      root,
      set(text: string, state?: { on: boolean; word: string }): void {
        setText(words, text);
        if (!mark || !state) return;
        mark.setAttribute("data-on", String(state.on));
        setText(mark.lastElementChild as HTMLElement, state.word);
      },
    };
  }

  // --- General -------------------------------------------------------------------------------------------------------

  const general = h("div", { class: "meetings-panel" });
  // Settings lead back to the checks used before a recording.
  const firstSteps = actionButton({ icon: "arrow-right", label: bind(h("span"), "meetingPrepBreadcrumb"), tone: "primary" });
  renders.push(() => { firstSteps.disabled = !enabled; });
  const myVoice = mountMyVoice({
    translate: t, refreshIcons: host.refreshIcons, fail: error => host.fail(error), enabled: () => enabled,
    language: () => host.language(),
    openVault: async from => openVault(from, (await desktop.getMeetingsState()).vault),
  });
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

    const opening = h("span", { role: "status", class: "visually-hidden" });
    const preview = action("play", "floatTry", async () => {
      if (preview.getAttribute("aria-busy") === "true") return;
      preview.setAttribute("aria-busy", "true");
      preview.setAttribute("aria-disabled", "true");
      setText(opening, t("floatOpening"));
      try {
        // Open immediately. Keep a fast launch legible for one transition, even if the preview already exists.
        await Promise.all([
          desktop.previewMeetingWindow(host.language(), settings.floatingMode),
          new Promise(resolve => window.setTimeout(resolve, durations.move)),
        ]);
      } finally {
        preview.removeAttribute("aria-busy");
        preview.removeAttribute("aria-disabled");
        setText(opening, "");
      }
    });
    preview.classList.add("meetings-preview");
    preview.append(icon("loader-circle"), bind(h("span", { "aria-hidden": "true" }), "floatOpening"));
    const demo = row("flask-conical", "floatDemoTitle", "floatDemoAbout", h("div", {}, preview, opening));
    renders.push(() => {
      preview.disabled = !enabled || !!state?.recording;
      setText(demo.note!, t(state?.recording ? "floatDemoBusy" : "floatDemoAbout"));
    });

    const names = row("id-card", "meetingsVoiceNames", "meetingsVoiceNamesNote", undefined, "label");
    names.root.append(toggle(names.label, () => settings.proposeNames, proposeNames => change(current => ({ ...current, proposeNames, firstUseDone: true }))));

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
    const overview = section("recognition", "audio-lines", "meetingVoiceRecognition", undefined,
      [spoken.root, pairBox, myVoice.root, glossary.root, known.root]);
    const processing = section("processing", "sliders-horizontal", "meetingVoiceProcessing", undefined,
      [language.root, names.root, floating.root, demo.root, start.root]);
    general.append(bind(h("h2", { class: "meeting-page-title" }), "meetingVoiceSettings"),
      bind(h("p", { class: "meeting-page-intro" }), "meetingVoiceSettingsIntro"), overview.root, processing.root,
      h("div", { class: "meeting-paper-actions" }, action("shield", "settingsPrivacy", () => settingsTabs.select("privacy")),
        h("span", { class: "meeting-paper-spacer" }), firstSteps));
  }

  // --- Engines -------------------------------------------------------------------------------------------------------
  // One tab holds every engine of Meetings as an accordion: the transcription, the summaries (who writes them and the
  // tasks), the extras, the space the models take, and the rare options. Each model sits where its job is chosen, and
  // each heading says what its section holds now, so the tab reads at a glance with every section closed.

  /** A row with an icon, its name and description, and the controls of `.meetings-end` at its end. */
  function engineRow(glyph: HTMLElement, titleKey: Message | undefined, noteKey?: Message) {
    const label = h("span", { class: "setting-label meetings-item-name" });
    if (titleKey) bind(label, titleKey);
    const note = noteKey ? bind(h("span", { class: "setting-note" }), noteKey) : h("span", { class: "setting-note" });
    const end = h("span", { class: "meetings-end" });
    const root = settingRow({ icon: glyph, label, note, class: "meetings-row", control: end });
    return { root, label, note, end };
  }

  /** The state of a plan at a glance: a green dot and its word when it is connected, a hollow dot when it is not. */
  function stateMark(on: boolean, key: Message) {
    return h("span", { class: "meetings-state-mark meetings-slot", "data-on": String(on) }, h("span", { class: "meetings-state-dot", "aria-hidden": "true" }), bind(h("span"), key));
  }

  /** The plans that sign in inside the app: connected with a way out, or a way in. Copilot says it is not available yet. */
  function planRow(plan: MeetingPlan) {
    const row = engineRow(anyIcon(planGlyph[plan]), plan === "chatgpt" ? "meetingsEngineChatgpt" : "meetingsEngineCopilot", "meetingsEnginesPlanNote");
    const connected = stateMark(true, "meetingsPlanConnected");
    const disconnected = stateMark(false, "meetingsPlanNotConnected");
    const signOut = actionButton({
      icon: "log-out", label: bind(h("span"), "meetingsPlanSignOut"),
      onClick: () => void desktop.signOutMeetingPlan(plan).then(() => api.refresh()).catch((error: unknown) => host.fail(error)),
    });
    const signOutTip = tip({ class: "meetings-slot" }, signOut);
    const signIn = actionButton({ icon: "log-in", label: bind(h("span"), "meetingsPlanSignIn"), onClick: () => picker.openSignIn(signIn, plan) });
    const signInSlot = h("span", { class: "meetings-slot" }, signIn);
    row.end.append(connected, signOutTip, disconnected, signInSlot);
    renders.push(() => {
      const known = state?.plans[plan];
      const setup = Boolean(known?.needsSetup) && !known?.signedIn;
      const on = Boolean(known?.signedIn);
      const uses = (engine: MeetingEngine) => engine.kind === "plan" && engine.plan === plan;
      const used = uses(settings.format.engine) || uses(settings.summary.engine);
      // A plan that this build cannot sign in to (its app is not registered yet) is not offered at all.
      setHidden(row.root, setup);
      setSlot(connected, on);
      setSlot(signOutTip, on);
      setSlot(disconnected, !on);
      setSlot(signInSlot, !on);
      // A plan that a task uses stays signed in, and its button says why.
      signOut.disabled = !enabled || used;
      if (used) signOutTip.setAttribute("data-tip", t("meetingsPlanInUse"));
      else signOutTip.removeAttribute("data-tip");
      signIn.disabled = !enabled;
    });
    return row.root;
  }

  /** The templates of the providers, which say whether one needs a key. */
  let templates: ProviderTemplate[] = [];
  /** A server that a task can use: it has its key, or needs none. */
  const usable = (server: ProviderServerState) => server.hasKey || templates.find(entry => entry.id === server.template)?.needsKey === false;

  const engines = h("div", { class: "meetings-rows" });
  const serverRows = new Map<string, { root: HTMLElement; icon: string; render: () => void }>();
  const addEngine = settingRow({
    as: "button", icon: "plus", class: "meetings-row meetings-add-row", attributes: { "aria-haspopup": "dialog" },
    label: bind(h("span"), "meetingsEngineAdd"), note: bind(h("span", { class: "setting-note" }), "meetingsEngineAddRowNote"),
  }) as HTMLButtonElement;
  addEngine.addEventListener("click", () => picker.openAdd(addEngine));
  engines.append(planRow("chatgpt"), planRow("copilot"), addEngine);
  renders.push(() => {
    addEngine.disabled = !enabled;
    // The providers of Proxy, in place: a row is made when a server comes and goes when it goes.
    for (const [id, entry] of serverRows) {
      if (servers.some(server => server.id === id && server.icon === entry.icon)) continue;
      entry.root.remove();
      serverRows.delete(id);
    }
    for (const server of servers) {
      let entry = serverRows.get(server.id);
      if (!entry) {
        const row = engineRow(anyIcon(server.icon), undefined);
        const mark = h("span", { class: "meetings-item-end" });
        row.end.append(mark);
        entry = {
          root: row.root, icon: server.icon,
          render: () => {
            const now = servers.find(item => item.id === server.id);
            if (!now) return;
            setText(row.label, now.name);
            setText(row.note, usable(now) ? (now.hasKey ? t("meetingsEngineKeyInKeychain") : "") : t("meetingsEngineNoKey"));
          },
        };
        serverRows.set(server.id, entry);
        engines.insertBefore(row.root, addEngine);
        enterNode(row.root);
      }
      entry.render();
    }
  });

  // --- The tasks: formatting and summary -----------------------------------------------------------------------------

  /** A new engine suggests low effort; the same engine with another model keeps what the person chose. */
  function chooseEngine(role: MeetingRole, engine: MeetingEngine): void {
    change(current => {
      const before = current[role].engine;
      const same = before.kind === engine.kind && (engine.kind !== "plan" || (before as typeof engine).plan === engine.plan) && (engine.kind !== "provider" || (before as typeof engine).server === engine.server);
      return { ...current, [role]: { engine, effort: same ? current[role].effort : engine.kind === "local" ? null : "low" } };
    });
  }

  /** A menu of a task row, as the Group by select of Tools draws it. Its options are set by `render` from what exists. */
  function menu(label: Message, write: (value: string) => void) {
    const control = h("select");
    bind(control, label, "aria-label");
    control.addEventListener("change", () => write(control.value));
    const slot = h("span", { class: "group-by-control meetings-slot meetings-menu" }, control, icon("chevron-down"));
    /** Sets the options when they changed, and the chosen one unless the person is using the menu. */
    const show = (options: readonly (readonly [string, string])[], value: string) => {
      if (control.options.length !== options.length || options.some(([id, text], at) => control.options[at]?.value !== id || control.options[at]?.textContent !== text)) {
        control.replaceChildren(...options.map(([id, text]) => h("option", { value: id }, text)));
      }
      if (document.activeElement !== control) control.value = value;
    };
    return { slot, control, show };
  }

  /** The engine of one job in a row: its engine, model and effort as three menus, and what the app suggests with a way
      back to it. The model list comes from the service of the engine, and the effort menu hides for a model that does not
      reason. */
  const efforts = [["low", "meetingsEffortLow"], ["medium", "meetingsEffortMedium"], ["high", "meetingsEffortHigh"]] as const;
  function task(role: MeetingRole, glyph: string, titleKey: Message, noteKey: Message) {
    const label = bind(h("span", { class: "setting-label" }), titleKey);
    const note = h("span", { class: "setting-note" });
    const set = (apply: (current: { engine: MeetingEngine; effort: MeetingEffort | null }) => { engine: MeetingEngine; effort: MeetingEffort | null }) =>
      change(current => ({ ...current, [role]: apply(current[role]) }));

    const engineMenu = menu("meetingsEngineRow", value => pickEngine(value));
    function pickEngine(value: string): void {
      if (value === "local") return chooseEngine(role, { kind: "local" });
      const at = value.indexOf(":");
      const [kind, id] = [value.slice(0, at), value.slice(at + 1)];
      if (kind === "plan") return chooseEngine(role, { kind: "plan", plan: id as MeetingPlan });
      const model = rememberedModels()[id];
      const server = servers.find(item => item.id === id);
      if (model && server) return chooseEngine(role, { kind: "provider", server: id, model });
      // A server never used here asks its model in its own window, and the menu keeps the engine it had.
      if (server) picker.openServer(engineMenu.control, role, server);
      for (const apply of renders) apply();
    }
    const modelMenu = menu("meetingsModel", id => {
      const entry = listed.find(found => found.id === id);
      const engine = settings[role].engine;
      if (engine.kind === "provider") remember(engine.server, id);
      set(current => {
        const next: MeetingEngine = current.engine.kind === "provider" ? { ...current.engine, model: id }
          : current.engine.kind === "plan" ? { kind: "plan", plan: current.engine.plan, ...(id ? { model: id } : {}) } : current.engine;
        // A model that takes the effort of the profile keeps it; one that does not reason has none to keep.
        const effort = entry && entry.efforts.length === 0 ? null : current.effort ?? (entry ? "low" : null);
        return { engine: next, effort };
      });
    });
    const effortMenu = menu("meetingsEffort", value => set(current => ({ ...current, effort: value as MeetingEffort })));
    const resetIcon = iconButton({
      icon: "rotate-ccw", label: t("meetingsResetSuggested"),
      onClick: () => {
        const suggested = suggestion();
        if (suggested) set(() => suggested.target);
      },
    });
    const { button: reset, root: resetTip } = resetIcon;
    track(() => reset.setAttribute("aria-label", t("meetingsResetSuggested")));
    const controls = h("span", { class: "meetings-end meetings-task-controls" }, engineMenu.slot, modelMenu.slot, effortMenu.slot, resetTip);
    const root = settingRow({ icon: glyph, label, note, class: "meetings-row meetings-task-row", control: controls });

    // The list of the engine in use, read from its service once for each engine.
    let listed: MeetingModel[] = [];
    let listedFor = "";
    /** Why the list of the engine did not load, shown under the task until it loads. */
    let unlisted: Message | undefined;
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
    function suggestion(): { target: { engine: MeetingEngine; effort: MeetingEffort | null }; text: string } | undefined {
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
    }

    const render = () => {
      const saved = settings[role];
      // The engines that exist, and the one in use even when it is gone, so the menu never shows another one in its place.
      const engineName = (engine: MeetingEngine) => engine.kind === "local" ? t("meetingsEngineLocal")
        : engine.kind === "plan" ? t(engine.plan === "chatgpt" ? "meetingsEngineChatgpt" : "meetingsEngineCopilot").split(" · ")[0]
        : servers.find(server => server.id === engine.server)?.name ?? engine.server;
      const keyOf = (engine: MeetingEngine) => engine.kind === "local" ? "local" : engine.kind === "plan" ? `plan:${engine.plan}` : `provider:${engine.server}`;
      const options: [string, string][] = [];
      for (const plan of ["chatgpt", "copilot"] as const) {
        if (state?.plans[plan].signedIn) options.push([`plan:${plan}`, engineName({ kind: "plan", plan })]);
      }
      for (const server of servers) if (usable(server)) options.push([`provider:${server.id}`, server.name]);
      options.push(["local", t("meetingsEngineLocal")]);
      const inUse = keyOf(saved.engine);
      if (!options.some(([id]) => id === inUse)) options.unshift([inUse, engineName(saved.engine)]);
      engineMenu.show(options, inUse);
      engineMenu.control.disabled = !enabled;

      // A plan whose sign-in ended offers nothing: its model, effort and suggestion wait for a new sign-in.
      const signedOut = saved.engine.kind === "plan" && state?.plans[saved.engine.plan].signedIn === false;
      const from = signedOut ? undefined : source(saved.engine);
      const key = JSON.stringify(from ?? null);
      if (key !== listedFor) {
        listedFor = key;
        listed = [];
        unlisted = undefined;
        if (from) {
          void desktop.listMeetingModels(from).then(found => {
            if (listedFor === key) {
              listed = found;
              for (const apply of renders) apply();
            }
          }, (error: unknown) => {
            if (listedFor === key) {
              unlisted = typeof error === "string" && error in messages.en ? error as Message : "meetingsEngineFailed";
              for (const apply of renders) apply();
            }
            // The service ended the sign-in: the state says so, and every row of that plan turns off.
            if (error === "meetingsEngineSignedOut") void api.refresh().catch(() => {});
          });
        }
      }
      // A plan with no model of its own uses the suggested one of this job. A server needs a model, and shows the saved one.
      const chosen = current();
      const models: [string, string][] = [];
      if (saved.engine.kind === "plan") {
        const id = state?.suggested[role][saved.engine.plan] ?? "";
        models.push(["", `${t("meetingsModelSuggested")} · ${listed.find(entry => entry.id === id)?.name ?? id}`]);
      }
      for (const entry of listed) models.push([entry.id, entry.name]);
      if (chosen && !models.some(([id]) => id === chosen)) models.push([chosen, chosen]);
      modelMenu.show(models, chosen ?? "");
      modelMenu.control.disabled = !enabled || signedOut;
      setSlot(modelMenu.slot, saved.engine.kind !== "local");

      // A plan on its suggested model has none saved, so its effort is read for the suggested id.
      const takes = takesOf(saved.engine.kind === "plan" && !chosen ? state?.suggested[role][saved.engine.plan] : chosen);
      const levels: [string, string][] = efforts.filter(([value]) => takes.includes(value)).map(([value, word]) => [value, t(word)]);
      if (!saved.effort) levels.unshift(["", t("meetingsEffort")]);
      effortMenu.show(levels, saved.effort ?? "");
      effortMenu.control.disabled = !enabled || signedOut;
      setSlot(effortMenu.slot, takes.length > 0);

      // The suggestion, and whether the profile is already it. A plan with no model saved uses the suggested one.
      const suggestedNow = suggestion();
      const why = unlisted ? ` ${fill(t("meetingsModelsUnlisted"), { reason: t(unlisted) })}` : "";
      setText(note, (suggestedNow ? `${t(noteKey)} ${suggestedNow.text}` : t(noteKey)) + why);
      const target = suggestedNow?.target.engine;
      const sameEngine = target !== undefined && (saved.engine.kind === "plan" && target.kind === "plan"
        ? saved.engine.plan === target.plan && (saved.engine.model ?? target.model) === target.model
        : JSON.stringify(target) === JSON.stringify(saved.engine));
      const same = suggestedNow !== undefined && sameEngine && suggestedNow.target.effort === saved.effort;
      reset.disabled = !enabled || signedOut || same || suggestedNow === undefined;
      resetTip.setAttribute("data-tip", same || suggestedNow === undefined ? t("meetingsResetSuggestedDone") : t("meetingsResetSuggested"));
    };
    renders.push(render);
    return root;
  }

  const formatTask = task("format", "type", "meetingsTaskFormat", "meetingsFormatNote");
  const summaryTask = task("summary", "sparkles", "meetingsTaskSummary", "meetingsSummaryEngineNote");

  /** A line under a task: no icon of its own, it lines up with the name above. */
  function subRow(titleKey: Message, noteKey?: Message) {
    const label = bind(h("span", { class: "setting-label", id: uid() }), titleKey);
    const note = noteKey ? bind(h("span", { class: "setting-note" }), noteKey) : undefined;
    const root = settingRow({ label, note, class: "meetings-row meetings-sub-row" });
    return { root, label, note };
  }

  // How often the running summary updates by itself: off, a preset, or a duration of the person's own. "Actualizar resumen"
  // and the end of the meeting update it either way.
  const cadence = subRow("meetingsLiveSummary");
  const presets = [30, 60, 120, 300, 600] as const;
  const every = (seconds: number) => (seconds < 60 ? `${seconds} s` : `${seconds / 60} min`);
  const group = segments({
    name: "every", fit: true, class: "meetings-choice meetings-cadence", labelledBy: cadence.label.id,
    choices: [
      ...presets.map(seconds => ({ value: String(seconds), label: every(seconds) })),
      { value: "custom", label: bind(h("span"), "meetingsLiveCustom") },
      { value: "off", label: bind(h("span"), "meetingsLiveOff") },
    ],
  });
  const cadenceButtons = [...group.querySelectorAll("button")];
  const presetButtons = presets.map((seconds, at) => [seconds, cadenceButtons[at]] as const);
  const customButton = cadenceButtons[presets.length];
  const offButton = cadenceButtons[presets.length + 1];
  offButton.classList.add("reason");
  track(() => offButton.setAttribute("data-tip", t("meetingsLiveOffTip")));
  cadence.root.append(group);
  // The custom field: a number and its unit, as the timer of Run for.
  const amount = textField({ class: "run-for-duration", attributes: { type: "number", min: "1", step: "1", inputmode: "numeric" } }) as HTMLInputElement;
  bind(amount, "meetingsLiveCustomLabel", "aria-label");
  const unit = h("select", {}, h("option", { value: "minutes" }), h("option", { value: "seconds" }));
  bind(unit, "meetingsLiveCustomLabel", "aria-label");
  track(() => { unit.options[0].textContent = t("runForMinutes"); unit.options[1].textContent = t("runForSeconds"); });
  const customRow = h("div", { class: "meetings-custom-every" }, bind(h("span", { class: "setting-label", id: uid() }), "meetingsLiveCustomLabel"),
    h("div", { class: "run-for-timer" }, amount, h("div", { class: "run-for-unit" }, unit, icon("chevron-right"))), bind(h("span", { class: "setting-note" }), "meetingsLiveCustomNote"));
  const customBox = collapse(customRow);
  const liveWarning = h("p", { class: "setting-note meetings-cloud-note", "data-warning": true }, icon("triangle-alert"), bind(h("span"), "meetingsLiveCloudWarn"));
  const warningBox = collapse(liveWarning);
  {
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
      const all: [string, HTMLButtonElement][] = [...presetButtons.map(([value, button]) => [String(value), button] as [string, HTMLButtonElement]), ["custom", customButton], ["off", offButton]];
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
      customBox.set(now === "custom");
      warningBox.set(seconds > 0 && seconds < 300 && settings.summary.engine.kind !== "local");
    });
  }

  const instructions = subRow("meetingsInstructions");
  const editInstructions: HTMLButtonElement = action("pencil", "meetingsInstructionsEdit", () => summaryInstructions.open(editInstructions));
  instructions.root.append(editInstructions);
  renders.push(() => {
    editInstructions.disabled = !enabled;
  });

  // The summary never stays without a text: when the engine fails, this device writes it, once its model is there.
  const fallback = subRow("meetingsFallback", "meetingsFallbackNote");
  dynamicNote(fallback.note!, "meetingsFallbackNote", () => ({ size: size(state?.models.local.bytes ?? 0), model: state?.models.local.name ?? "" }));
  const fallbackSwitch = toggle(fallback.label, () => settings.fallbackLocal, fallbackLocal => change(current => ({ ...current, fallbackLocal })), () => state?.models.local.status !== "ready");
  const fallbackTip = tip({}, fallbackSwitch);
  track(() => fallbackTip.setAttribute("data-tip", t("meetingsFallbackTip")));
  renders.push(() => {
    if (state?.models.local.status === "ready") fallbackTip.removeAttribute("data-tip");
    else fallbackTip.setAttribute("data-tip", t("meetingsFallbackTip"));
  });
  fallback.root.append(fallbackTip);

  // With a cloud engine, the text of the meeting goes to that provider. It opens only then, as a notice: it says where the
  // words of a meeting go, so it stands apart from the options.
  const cloud = collapse(h("div", { class: "meetings-cloud-notice" }, notice({ icon: "cloud", text: bind(h("span"), "meetingsCloudNote") })));
  renders.push(() => cloud.set(settings.format.engine.kind !== "local" || settings.summary.engine.kind !== "local"));

  // --- The models of this device -------------------------------------------------------------------------------------

  const speech = h("section", { class: "meetings-speech-models", role: "radiogroup" });
  const modelsPanel = mountModels({
    chooseEngine: transcriptionEngine => change(current => ({ ...current, transcriptionEngine })),
    canChooseEngine: () => enabled && !state?.recording,
    transcription: speech,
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

  /** A small heading inside a section, for a group of its rows. */
  const subhead = (key: Message) => bind(h("h4", { class: "meetings-subhead" }), key);
  const enginesTab = h("div", { class: "meetings-panel meetings-intelligence" });
  const inAccordion = { accordion: "engines" };

  // Transcription: the speech model, chosen in place, and the model of the voices, which it always needs.
  const transcriptionSummary = summaryMark(true);
  const transcriptionGroup = section("transcription", "mic", "asrTranscription", "meetingsSectionTranscriptionNote",
    [h("div", { class: "meetings-rows" }, speech, modelsPanel.item("voices"))], true, { ...inAccordion, summary: transcriptionSummary.root });
  speech.setAttribute("aria-labelledby", transcriptionGroup.name.id);
  renders.push(() => {
    const engine = settings.transcriptionEngine ?? "whisper";
    const model = state?.models[engine === "cohereNano" ? "cohereNano" : "transcription"];
    if (!model) return;
    const moving = model.status === "downloading" || model.status === "paused";
    transcriptionSummary.set(t(engine === "cohereNano" ? "asrNano" : "asrWhisper"), {
      on: model.status === "ready",
      word: model.status === "ready" ? t("meetingsModelReady") : moving ? `${percent(model)}%` : t("meetingsSummaryToDownload"),
    });
  });

  // Summaries: who writes them, with the model of this device among them, then what is done with each meeting.
  engines.insertBefore(modelsPanel.item("local"), addEngine);
  const summariesSummary = summaryMark(true);
  const summariesGroup = section("summaries", "sparkles", "meetingsTabSummaries", "meetingsSectionSummariesNote", [
    subhead("meetingsSectionEngines"), engines,
    subhead("meetingsSectionTasks"), h("div", { class: "meetings-rows" }, formatTask, summaryTask, cadence.root, customBox.root, warningBox.root, instructions.root, fallback.root, cloud.root),
  ], true, { ...inAccordion, summary: summariesSummary.root });
  renders.push(() => {
    const engine = settings.summary.engine;
    const name = engine.kind === "local" ? t("meetingsEngineLocal")
      : engine.kind === "plan" ? t(engine.plan === "chatgpt" ? "meetingsEngineChatgpt" : "meetingsEngineCopilot").split(" · ")[0]
      : servers.find(server => server.id === engine.server)?.name ?? engine.server;
    const ready = !engineMissing();
    summariesSummary.set(name, { on: ready, word: t(ready ? "meetingsModelReady" : "meetingsSummaryToSetUp") });
  });

  // Extras: what Meetings does only when the person wants it, each with the model it downloads.
  const screens = row("monitor", "meetingsSharedScreens", "meetingsSharedScreensNote", undefined, "label");
  screens.root.append(toggle(screens.label, () => settings.sharedScreens, sharedScreens => change(current => ({ ...current, sharedScreens, firstUseDone: true }))));
  // The model of shared screens opens under its switch while it is on, and while it is here, so it can be deleted.
  const screenModel = collapse(modelsPanel.item("screens"));
  renders.push(() => screenModel.set(settings.sharedScreens || (state?.models.screens.status ?? "missing") !== "missing"));
  const extrasSummary = summaryMark(false);
  const extrasGroup = section("extras", "puzzle", "meetingsSectionExtras", "meetingsSectionExtrasNote",
    [h("div", { class: "meetings-rows" }, screens.root, screenModel.root, modelsPanel.item("embedding"))], true, { ...inAccordion, summary: extrasSummary.root });
  renders.push(() => {
    const on = Number(settings.sharedScreens) + Number(state?.models.embedding.status === "ready");
    extrasSummary.set(fill(t("meetingsSummaryExtrasOn"), { n: on, total: 2 }));
  });

  // Space: what the models take, with one way to download what Meetings needs, or to pause and resume them all.
  const spaceSummary = summaryMark(false);
  const spaceGroup = section("space", "hard-drive", "meetingsSectionSpace", "meetingsSectionSpaceNote", [modelsPanel.root], true,
    { ...inAccordion, summary: spaceSummary.root });
  renders.push(() => {
    if (!state) return;
    spaceSummary.set(size(Object.values(state.models).reduce((total, model) => total + (model.status === "ready" ? model.disk : model.done), 0)));
  });

  // How the connection to an AI service leaves, and a test of the services, are rare: they sit last.
  const connection = h("div", { class: "meetings-rows" });
  const advancedSummary = summaryMark(false);
  const advancedSection = section("advanced", "sliders-horizontal", "meetingsSectionAdvanced", "meetingsSectionAdvancedNote", [connection], true,
    { ...inAccordion, summary: advancedSummary.root });
  renders.push(() => advancedSummary.set(t(settings.output.kind === "device" ? "meetingsOutputDevice" : "meetingsOutputDirect")));
  enginesTab.append(transcriptionGroup.root, summariesGroup.root, extrasGroup.root, spaceGroup.root, advancedSection.root);

  /** Shows a section of the Engines tab: the space of the models by default, where their downloads pause and resume. */
  function showEngines(id = "space"): void {
    tabs.select("settings");
    settingsTabs.select("engines");
    openSection("engines", id);
  }

  // --- Whether the chosen engines can work -----------------------------------------------------------------------------

  /** Whether a chosen engine misses something: the local model, a signed-in plan, or its server. */
  function engineMissing(): boolean {
    if (!state) return false;
    return [settings.format.engine, settings.summary.engine].some(engine =>
      engine.kind === "local" ? state!.models.local.status !== "ready"
        : engine.kind === "plan" ? !state!.plans[engine.plan].signedIn
        : !servers.some(server => server.id === engine.server));
  }


  /** Leads from the library to the summaries in the settings when a plan, provider or local model needs attention. */
  function readiness(): HTMLElement {
    const fix = actionButton({ icon: "arrow-right", label: bind(h("span"), "meetingsEngineFix") });
    fix.addEventListener("click", () => setup.open(fix, "summaries"));
    const line = notice({ class: "meetings-readiness", text: bind(h("span"), "meetingsEngineMissing"), action: fix });
    const box = collapse(line);
    renders.push(() => box.set(engineMissing()));
    return box.root;
  }

  // --- Connection ----------------------------------------------------------------------------------------------------

  /** Both jobs: the Resumen engine, then the Formato one when it is another service. Resolves with the slower answer. */
  async function testEngines(): Promise<number> {
    const { millis: summaryMillis } = await desktop.testMeetingEngine("summary");
    const formatMillis = settings.format.engine.kind === "local" ? 0 : (await desktop.testMeetingEngine("format")).millis;
    return Math.max(summaryMillis, formatMillis);
  }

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
        const millis = await testEngines();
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
    const hideHead = h("span", { class: "meetings-label-line" });
    hide.label.replaceWith(hideHead);
    hideHead.append(hide.label, infoTip({ textKey: "meetingsHideOnCaptureTip" }));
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
      if (recovery.note) {
        bind(recovery.note, made ? "meetingsRecoveryDone" : "meetingsRecoveryNote");
        recovery.note.classList.toggle("meetings-important", !made);
      }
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
    const lock = action("lock-keyhole", "libLockNow", async () => { await library.lockNow(); await api.refresh(); });
    const vaultRow = row("lock-keyhole", "meetingVaultTitle", "meetingVaultNote", lock);
    renders.push(() => { lock.disabled = !state || state.vault.locked || !!state.recording; });
    privacy.append(bind(h("h2", { class: "meeting-page-title" }), "settingsPrivacy"),
      section("vault", "lock-keyhole", "meetingsTabLibrary", undefined, [vaultRow.root, touch.root, relockBox, recovery.root, retention.root]).root,
      section("capture", "shield", "meetingPrepCapture", undefined, [hide.root, hideWarningBox]).root);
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

  const picker = mountEnginePicker({
    translate: t,
    language: host.language,
    refreshIcons: host.refreshIcons,
    fail: error => host.fail(error),
    engine: role => settings[role].engine,
    choose: chooseEngine,
    state: () => state,
    refresh: () => api.refresh(),
    servers: () => servers,
    reloadServers: async () => {
      servers = await desktop.getProviderServers().catch(() => servers);
      for (const apply of renders) apply();
    },
  });

  // The guided setup changes the same settings as these tabs, one question a step.
  const setup = mountSetup({
    translate: t,
    language: () => host.language(),
    settings: () => settings,
    state: () => state,
    servers: () => servers,
    usable,
    change,
    useEngine(engine, from) {
      if (engine.kind !== "provider") {
        chooseEngine("format", engine);
        chooseEngine("summary", engine);
        return;
      }
      const server = servers.find(item => item.id === engine.server);
      const model = rememberedModels()[engine.server];
      if (model) {
        chooseEngine("format", { kind: "provider", server: engine.server, model });
        chooseEngine("summary", { kind: "provider", server: engine.server, model });
      } else if (server) picker.openServer(from, "summary", server);
    },
    signIn: (from, plan) => picker.openSignIn(from, plan),
    addProvider: from => picker.openAdd(from, "summary"),
    myVoice: from => myVoice.open(from, "enroll"),
    hasMyVoice: () => myVoice.enrolled(),
    refresh: () => api.refresh(),
    refreshIcons: host.refreshIcons,
    enabled: () => enabled,
    fail: error => host.fail(error),
  });
  renders.push(setup.render);

  // --- Tabs ----------------------------------------------------------------------------------------------------------

  // Each tab is a pane of glass whose rows scroll inside it, a little within its edge, so its rounded border and the light
  // line under it stay whole while the rows pass.
  const pane = (content: HTMLElement) => h("div", { class: "meetings-pane" }, content);
  const settingsTabs = tabset({
    id: "meetings-settings", label: t("meetingsTabSettings"), labelKey: "meetingsTabSettings", translate: t, className: "settings-tabs",
    tabs: [
      { id: "general", title: "meetingVoiceSettings", panel: pane(general), icon: "audio-lines" },
      { id: "engines", title: "meetingsTabEngines", panel: pane(enginesTab), icon: "cpu" },
      { id: "privacy", title: "settingsPrivacy", panel: pane(privacy), icon: "shield" },
    ],
  });

  // While a meeting runs, "En curso" in the library shows the live view. A window that controls another device never
  // shows it: the live text belongs to the person at the device.
  const live = mountLiveView({
    translate: t,
    language: host.language,
    refreshIcons: host.refreshIcons,
    recordingChanged: () => void api.refresh().catch(() => {}),
    fail: error => host.fail(error),
    previewRecording: async () => {
      const recording = (await desktop.getMeetingsState()).recording;
      if (!recording) return null;
      const doc = await desktop.getMeeting(recording.id).catch(() => undefined);
      return { ...recording, title: doc && !doc.titleAuto ? doc.title : null };
    },
    notesChanged: () => {
      drawRecovery();
      if (tabs.selected() === "finish") void updateFinish();
    },
    headline: words => { liveWords = words; drawHeader(); },
  });
  const library = mountLibrary({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: error => host.fail(error), remote: host.remote,
    settings: () => settings, live, record: () => record.click(), beforeLock: prepareNotesForLock, onLocked: clearPrivatePages,
  });
  // The tabs fit their words, at the start, over one full-width pane of rows, as the Settings view.
  settingsTabs.bar.toggleAttribute("data-fit", true);
  // The guided setup opens beside the tabs, for a person who would rather answer one question at a time.
  const setupButton = actionButton({ icon: "wand-sparkles", label: bind(h("span"), "setupOpen") });
  setupButton.addEventListener("click", () => setup.open(setupButton));
  renders.push(() => { setupButton.disabled = !enabled; });
  const settingsPanel = h("div", { class: "meetings-settings" }, h("div", { class: "meetings-settings-head" }, settingsTabs.bar, setupButton), settingsTabs.panels);
  // The settings belong to the person at this device, so a window that controls another one has no tab for them.
  setHidden(settingsPanel, host.remote);
  let stopInProgress = false;
  const prep = mountPreparation({
    translate: t,
    state: () => state,
    refresh: () => api.refresh(),
    sources: () => desktop.getMeetingSources(),
    initialCapture: () => ({ screens: settings.firstUseDone && settings.sharedScreens, names: settings.firstUseDone && settings.proposeNames }),
    speechModels: () => speechModels(settings),
    start: startRecording,
    notes: startNotes,
    test: async from => { await myVoice.open(from, "test"); },
    configure: from => setup.open(from),
    language: () => host.language(),
    fail: host.fail,
  });
  renders.push(prep.render);

  const finishHeading = bind(h("h2", { class: "meeting-page-title", tabindex: "-1" }), "meetingFinishTitle");
  const finishName = h("h3");
  const finishNotes = actionButton({ label: bind(h("span"), "meetingFinishNotesAction"), onClick: () => openFinished("notes") });
  const finishOpen = actionButton({ label: bind(h("span"), "meetingFinishOpen"), tone: "primary", onClick: () => openFinished("summary") });
  const finishRecover = actionButton({ label: bind(h("span"), "meetingNotesRecover"), attributes: { hidden: true },
    onClick: () => openRecovery(finished?.id) });
  const finishText: Record<string, HTMLElement> = {};
  function finishCheck(glyph: string, title: Message, key: string): HTMLElement {
    const value = h("span", { class: "meeting-check", role: "status" });
    finishText[key] = value;
    return settingRow({ icon: glyph, label: bind(h("span"), title), control: value, class: "meetings-row" });
  }
  const finishPanel = h("div", { class: "meeting-paper-scroll" },
    h("div", { class: "meeting-paper meeting-finish" }, icon("check"), finishHeading,
      bind(h("p", { class: "meeting-page-intro" }), "meetingFinishIntro"),
      h("section", { class: "meeting-page-section" }, finishName,
        finishCheck("notebook-pen", "meetingFinishNotes", "notes"),
        finishCheck("audio-lines", "meetingPrepLocalTranscription", "transcript"),
        finishCheck("users", "meetingFinishVoiceReview", "voices"),
        finishCheck("file-text", "liveSummary", "summary")),
      h("div", { class: "meeting-paper-actions" }, finishNotes, finishRecover, h("span", { class: "meeting-paper-spacer" }), finishOpen)));
  let finished: NonNullable<MeetingsState["recording"]> | undefined;
  let finishPoll = 0;
  let finishWatchUntil = 0;

  function openFinished(tab: "summary" | "notes"): void {
    if (finished) api.open(finished.id, undefined, tab);
  }

  async function updateFinish(): Promise<void> {
    window.clearTimeout(finishPoll);
    const item = finished;
    if (!item || tabs.selected() !== "finish") return;
    const doc = await desktop.getMeeting(item.id).catch(() => undefined);
    if (finished !== item || tabs.selected() !== "finish") return;
    setText(finishName, doc ? meetingTitle(doc, t) : item.title ?? t("meetings"));
    const pending = t("meetingFinishPending");
    const ready = t("meetingPrepReady");
    const notesPending = live.pendingNotes(item.id);
    const canRecover = live.noteDrafts().some(draft => draft.id === item.id);
    const notesSaved = !!doc?.notes.trim() && !notesPending;
    finishText.notes.dataset.ready = String(notesSaved);
    setText(finishText.notes, canRecover ? t("meetingNotesUnsaved") : !doc || notesPending ? pending
      : notesSaved ? t("meetingFinishNotesSaved") : t("meetingFinishNoNotes"));
    setHidden(finishRecover, !canRecover);
    const partial = item.partial || !!doc?.losses?.length;
    const hasText = !!doc?.segments.length;
    finishText.transcript.dataset.ready = String(!partial && !!doc && !doc.transcribing && hasText);
    setText(finishText.transcript, partial ? t("meetingFinishPartial") : doc?.transcribing ? pending : hasText ? ready : t("meetingFinishNoText"));
    finishText.voices.dataset.ready = String(!!doc && !doc.transcribing && !doc.unnamed && hasText);
    setText(finishText.voices, !doc || doc.transcribing ? pending : doc.unnamed ? t("meetingFinishReviewPending") : hasText ? ready : t("meetingFinishNoText"));
    const summaryReady = !!doc?.summary && !doc.summary.live;
    finishText.summary.dataset.ready = String(summaryReady);
    setText(finishText.summary, summaryReady ? t("meetingFinishSummaryReady") : !doc || doc.transcribing ? pending : hasText ? t("meetingFinishSummaryPending") : t("meetingFinishNoText"));
    finishNotes.disabled = !doc;
    finishOpen.disabled = !doc;
    if (Date.now() < finishWatchUntil && (!doc || (notesPending && !canRecover) || doc.transcribing || (!partial && hasText && !summaryReady))) {
      finishPoll = window.setTimeout(() => void updateFinish(), 2200);
    }
  }

  const notesHeading = bind(h("h2", { class: "meeting-page-title", tabindex: "-1" }), "meetingNotesTitle");
  const notesInput = bind(h("textarea", { class: "meeting-notes-only", spellcheck: "true", rows: "8" }), "liveNotesPlaceholder", "placeholder");
  bind(notesInput, "meetingNotesTitle", "aria-label");
  const notesSaved = h("span", { class: "setting-note", role: "status" });
  const notesBack = actionButton({ label: bind(h("span"), "meetingNotesBack"), onClick: () => {
    void saveScratch();
    void prepare().catch(host.fail);
  } });
  const notesPanel = h("div", { class: "meeting-paper-scroll" },
    h("div", { class: "meeting-paper meeting-finish" }, icon("notebook-pen"), notesHeading,
      bind(h("p", { class: "meeting-page-intro" }), "meetingNotesIntro"), notesInput,
      h("div", { class: "meeting-paper-actions" }, notesBack, h("span", { class: "meeting-paper-spacer" }), notesSaved)));
  let notesId: string | undefined;
  let notesBase = "";
  let notesTimer = 0;

  async function saveScratch(): Promise<void> {
    window.clearTimeout(notesTimer);
    const id = notesId;
    if (!id) return;
    const saved = await live.writeDraft(id);
    if (notesId !== id) return;
    if (saved) notesBase = notesInput.value;
    setText(notesSaved, t(saved ? "liveNotesSaved" : "meetingNotesUnsaved"));
  }

  function clearScratch(): void {
    window.clearTimeout(notesTimer);
    notesId = undefined;
    notesBase = "";
    notesInput.value = "";
    setText(notesSaved, "");
  }

  notesInput.addEventListener("input", () => {
    if (!notesId) return;
    live.stageNotes(notesId, notesBase, notesInput.value, t("meetingNotesTitle"));
    setText(notesSaved, "");
    window.clearTimeout(notesTimer);
    notesTimer = window.setTimeout(() => void saveScratch(), 1200);
  });
  notesInput.addEventListener("blur", () => void saveScratch());

  let recoveryId: string | undefined;
  let recoveryWriting: string | undefined;
  const recoveryHeading = bind(h("h2", { class: "meeting-page-title", tabindex: "-1" }), "meetingNotesRecover");
  const recoveryStatus = h("p", { class: "setting-note", role: "status" });
  const recoveryChoice = bind(h("select"), "meetingNotesRecover", "aria-label");
  const recoveryText = bind(h("textarea", { class: "meeting-notes-only", rows: "8", readonly: true }), "liveNotes", "aria-label");
  const recoveryRetry = actionButton({ label: bind(h("span"), "liveRetry"), tone: "primary" });
  const recoveryCopy = actionButton({ label: bind(h("span"), "copy") });
  const recoveryOpen = actionButton({ label: bind(h("span"), "meetingFinishNotesAction") });
  const recoveryBack = actionButton({ label: bind(h("span"), "meetingsSettingsBack"), onClick: () => api.showLibrary() });
  const discard = actionButton({ label: bind(h("span"), "meetingNotesLockAnyway"), tone: "danger", onClick: () => {
    void library.lockNow(true).catch(host.fail);
  } });
  const lockWarning = collapse(notice({ icon: "triangle-alert", tone: "warning", role: "alert",
    text: bind(h("span"), "meetingNotesLockWarning"), action: discard }));
  const recoveryPanel = h("div", { class: "meeting-paper-scroll" },
    h("div", { class: "meeting-paper meeting-finish" }, recoveryHeading, recoveryStatus, recoveryChoice, recoveryText,
      h("div", { class: "meeting-paper-actions" }, recoveryBack, recoveryOpen, recoveryCopy, recoveryRetry), lockWarning.root));
  const recoverNotes = actionButton({ label: bind(h("span"), "meetingNotesRecover"), onClick: () => openRecovery() });
  const recoveryNotice = collapse(notice({ icon: "triangle-alert", text: bind(h("span"), "meetingNotesUnsaved"), action: recoverNotes }));

  function drawRecovery(): void {
    const pending = live.noteDrafts();
    const selected = pending.find(draft => draft.id === recoveryId);
    recoveryNotice.set(pending.length > 0);
    recoveryChoice.replaceChildren(...pending.map(draft => h("option", { value: draft.id }, draft.label)));
    recoveryChoice.value = selected?.id ?? "";
    setHidden(recoveryChoice, pending.length < 2);
    recoveryText.value = selected ? live.noteDraft(selected.id) ?? "" : "";
    setText(recoveryStatus, selected ? t(selected.error === "conflict" ? "meetingNotesConflict" : "meetingNotesUnsaved") : "");
    const writing = !!selected && recoveryWriting === selected.id;
    recoveryRetry.disabled = !selected || writing;
    recoveryCopy.disabled = !selected;
    recoveryOpen.disabled = !selected || writing;
  }

  function openRecovery(id?: string): void {
    const pending = live.noteDrafts();
    recoveryId = pending.find(draft => draft.id === id)?.id ?? pending[0]?.id;
    if (!recoveryId) return;
    drawRecovery();
    tabs.select("recover-notes");
    focusPage(recoveryHeading, "recover-notes");
  }

  async function prepareNotesForLock(): Promise<boolean> {
    window.clearTimeout(notesTimer);
    const saved = await live.saveAllNotes();
    if (!saved) {
      openRecovery();
      lockWarning.set(true);
    }
    return saved;
  }

  function clearPrivatePages(): void {
    if (notesId) clearScratch();
    recoveryId = recoveryWriting = undefined;
    recoveryText.value = "";
    recoveryChoice.replaceChildren();
    live.forgetNotes();
    if (finished) {
      finished = undefined;
      setText(finishName, "");
      for (const value of Object.values(finishText)) setText(value, "");
    }
    if (["notes", "finish", "recover-notes"].includes(tabs.selected())) api.showLibrary();
  }

  recoveryChoice.addEventListener("change", () => {
    recoveryId = recoveryChoice.value;
    drawRecovery();
  });
  recoveryRetry.addEventListener("click", () => {
    const id = recoveryId;
    if (!id || recoveryRetry.disabled) return;
    recoveryWriting = id;
    drawRecovery();
    void live.writeDraft(id).then(saved => {
      if (recoveryWriting === id) recoveryWriting = undefined;
      if (recoveryId !== id || tabs.selected() !== "recover-notes") return;
      if (saved) api.open(id, undefined, "notes");
      else drawRecovery();
    });
  });
  recoveryCopy.addEventListener("click", () => {
    const id = recoveryId;
    const draft = id ? live.noteDraft(id) : undefined;
    if (id && draft !== undefined) {
      void desktop.copyMeetingText(draft).then(() => live.copiedDraft(id, draft)).catch(host.fail);
    }
  });
  recoveryOpen.addEventListener("click", () => {
    if (recoveryId) api.open(recoveryId, undefined, "notes");
  });

  const tabs = tabset({
    id: "meetings", label: t("meetings"), labelKey: "meetings", translate: t, natural: true,
    tabs: [
      { id: "library", title: "meetingsTabLibrary", panel: library.root, icon: "calendar-days" },
      { id: "settings", title: "meetingsTabSettings", panel: settingsPanel, icon: "settings" },
      ...(!host.remote ? [
        { id: "prepare", title: "meetingPrepBreadcrumb", panel: prep.root },
        { id: "finish", title: "meetingFinishBreadcrumb", panel: finishPanel },
        { id: "notes", title: "meetingPrepNotes", panel: notesPanel },
        { id: "recover-notes", title: "meetingNotesRecover", panel: recoveryPanel },
      ] as const : []),
    ],
    onSelect: id => {
      drawHeader();
      if (id !== "finish") window.clearTimeout(finishPoll);
      if (id !== "notes" && notesId) {
        void saveScratch();
        // Going back to preparation may resume these notes. A new visit from the library starts a new document.
        if (id !== "prepare") clearScratch();
      }
      if (id !== "recover-notes") {
        lockWarning.set(false);
        recoveryId = undefined;
        recoveryText.value = "";
      }
    },
  });
  // Keep recording independent of the controls for automatic detection and Quick start.
  const actions = record.closest<HTMLElement>(".module-actions")!;
  const header = actions.parentElement!;
  const recordText = record.querySelector<HTMLElement>("[data-text]")!;
  const recordTip = record.closest<HTMLElement>("[data-tip-text]")!;
  // Keep the title bar outside the clipped, independently scrolling document and transcript.
  header.after(library.documentBar);
  const heading = header.querySelector<HTMLElement>(".module-heading")!;
  const title = heading.querySelector("h1")!;
  const description = header.querySelector<HTMLElement>(".module-description")!;
  const gearIcon = iconButton({
    icon: "sliders-horizontal", label: t("meetingsSettingsOpen"), class: "meetings-gear",
    attributes: { "aria-controls": settingsPanel.id },
  });
  const { button: gear, root: gearTip } = gearIcon;
  // The guided setup is one press away from the library, beside the settings it changes; inside Settings it sits by the tabs.
  const setupIcon = iconButton({ icon: "wand-sparkles", label: t("setupOpen"), onClick: () => setup.open(setupIcon.button) });
  renders.push(() => { setupIcon.button.disabled = !enabled; });
  const help = heading.querySelector<HTMLElement>(".module-help")!;
  const backIcon = iconButton({ icon: "chevron-left", label: t("meetingsSettingsBack"), attributes: { tabindex: "-1" } });
  const { button: backButton, root: back } = backIcon;
  back.classList.add("view-back");
  title.before(back);

  // Detecting meetings and Quick start are the tool's own controls (`toolPills`), under the title of the library as
  // every tool's are under its title. The header itself sits in the title bar.
  const controls = header.querySelector<HTMLElement>(".tool-pills")!;
  library.root.querySelector(".lib-heading")!.append(controls);
  actions.append(setupIcon.root, gearTip);
  track(() => { gearIcon.setLabel(t("meetingsSettingsOpen")); setupIcon.setLabel(t("setupOpen")); });

  /** While a recording shows, the title is the meeting's and the line under it says what it listens to; the capsule sits on the title line. */
  let liveWords: { title: string; source: string } | null = null;
  const titleKey = title.dataset.text as Message;
  let headerLayout = "";
  let focusGear = false;
  function drawHeader(): void {
    const page = tabs.selected();
    const settingsOpen = page === "settings";
    const preparation = page === "prepare";
    const ending = page === "finish";
    const scratch = page === "notes";
    const recoveringNotes = page === "recover-notes";
    const subpage = preparation || ending || scratch || recoveringNotes;
    setAttribute(actions, "data-meeting-page", page);
    const recording = liveWords !== null && page === "library";
    const libraryTools = page === "library" && !recording;
    // The words of a recording are set by the view, so the language change must not set the others over them.
    if (recording || subpage) {
      delete title.dataset.text;
      delete description.dataset.text;
    } else {
      title.dataset.text = titleKey;
      description.dataset.text = settingsOpen ? "meetingsSettingsDescription" : "meetingsDescription";
    }
    fadeText(title, preparation ? t("meetingPrepBreadcrumb") : ending ? t("meetingFinishBreadcrumb") : scratch ? t("meetingPrepNotes") : recoveringNotes ? t("meetingNotesRecover") : recording ? liveWords!.title : t(titleKey));
    fadeText(description, subpage ? "" : recording ? liveWords!.source : t(settingsOpen ? "meetingsSettingsDescription" : "meetingsDescription"));
    const canGoBack = !host.remote && (settingsOpen || recording || subpage);
    backIcon.setLabel(t(recording ? "meetingsLiveBack" : "meetingsSettingsBack"));
    const showRecord = !host.remote && (settingsOpen || (libraryTools && !!(state?.vault.locked || state?.recording)));
    const button = showRecord ? (state?.recording ? "stop" : "record") : "none";
    const next = [libraryTools, canGoBack, button].join(" ");
    if (next === headerLayout) return;
    headerLayout = next;
    // The controls share one row. Change its width and hit targets only while the whole row is faded.
    header.inert = true;
    fadeThrough(header, () => {
      hideNow(help, !libraryTools);
      hideNow(gearTip, !libraryTools || host.remote);
      hideNow(setupIcon.root, !libraryTools || host.remote);
      hideNow(controls, !libraryTools);
      hideNow(back, !canGoBack);
      backButton.tabIndex = canGoBack ? 0 : -1;
      hideNow(recordTip, !showRecord);
      const on = !!state?.recording;
      recordText.dataset.text = on ? "meetingsStop" : "meetingsRecord";
      const tipKey = on ? "meetingsStopTip" : "meetingsRecordTip";
      recordTip.dataset.tipText = tipKey;
      setAttribute(recordTip, "data-tip", t(tipKey));
      setText(recordText, t(on ? "meetingsStop" : "meetingsRecord"));
      setAttribute(record, "aria-pressed", String(on));
      header.inert = false;
      if (focusGear && libraryTools) gear.focus({ preventScroll: true });
      focusGear = false;
    });
  }
  /** Leaves the meeting that runs for the library, and keeps it in sight in the floating window. */
  function leaveLive(): void {
    library.leaveLive();
    live.float().catch(() => {});
  }
  function openSettings(open: boolean): void {
    focusGear = !open;
    tabs.select(open ? "settings" : "library");
    if (open) focusPage(settingsPanel.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')!, "settings");
  }
  gear.addEventListener("click", () => openSettings(true));
  // The settings are a place visited from the library: leaving Meetings leaves them, so coming back shows the library.
  const meetingsView = record.closest<HTMLElement>("[data-module-view]");
  if (meetingsView) {
    new MutationObserver(() => {
      if (!meetingsView.hidden) return;
      if (tabs.selected() === "settings") tabs.select("library");
    }).observe(meetingsView, { attributes: true, attributeFilter: ["hidden"] });
  }
  backButton.addEventListener("click", () => {
    if (tabs.selected() === "settings") openSettings(false);
    else if (tabs.selected() !== "library") api.showLibrary();
    else if (liveWords !== null) leaveLive();
  });
  // Escape leads back, unless a window, a list, or a field uses it first (they stop it or hold the focus).
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape" || event.defaultPrevented || tabs.selected() === "library" || body.closest("[hidden]")) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, select, [contenteditable], [role=listbox], [role=menu]")) return;
    if (tabs.selected() === "settings") openSettings(false);
    else api.showLibrary();
  });
  drawHeader();
  firstSteps.addEventListener("click", () => void prepare());
  settingsPanel.classList.add("meeting-paper-settings");
  document.querySelector("[data-meetings-settings]")?.addEventListener("click", () => {
    settingsTabs.select("general");
    openSettings(true);
  });



  const unsupportedReason = h("p", { class: "setting-note" });
  const unsupportedBox = emptyState({ icon: "triangle-alert", title: bind(h("h2"), "meetingsNotSupported"), text: unsupportedReason, class: "meetings-state", attributes: { hidden: true } });
  // A vault that opened read-only after damage says so, and that nothing was deleted.
  const damagedNote = notice({ text: bind(h("span"), "vaultReadOnly") });
  const damagedBox = h("div", { class: "collapse", inert: true }, h("div", {}, damagedNote));
  renders.push(() => {
    const open = state?.vault.damaged === true;
    damagedBox.toggleAttribute("data-open", open);
    damagedBox.inert = !open;
  });
  // The downloads that run, with how far they are, so the person follows them without the first steps or the settings
  // open. The arrow leads to the models, where each one pauses or stops.
  function downloading(): HTMLElement {
    const words = h("span", { class: "meetings-downloading-words" });
    // The percent keeps its own width beside the words, so a new figure moves nothing.
    const figure = h("span", { class: "meetings-downloading-percent" });
    const bar = progressBar();
    const open = iconButton({ icon: "arrow-right", label: t("meetingsDownloadsOpen"), onClick: () => {
      showEngines();
      // Once the section has opened, the eye goes to the downloads themselves.
      window.setTimeout(() => spotlight(...modelsPanel.downloads()), durations.move + durations.fadeIn + 60);
    } });
    // The downloads pause, resume and cancel from here too, each as an icon, before the way to their place.
    const withStatus = (...statuses: string[]) => state
      ? (Object.entries(state.models) as [MeetingModelKind, MeetingsState["models"][MeetingModelKind]][]).filter(([, model]) => statuses.includes(model.status)).map(([kind]) => kind)
      : [];
    const run = (kinds: MeetingModelKind[], act: (kind: MeetingModelKind) => Promise<void>) =>
      void Promise.all(kinds.map(act)).then(() => api.refresh()).catch(host.fail);
    const pauseAll = iconButton({ icon: "pause", label: t("meetingsPauseAll"), onClick: () => run(withStatus("downloading"), desktop.pauseMeetingModel) });
    const resumeAll = iconButton({ icon: "play", label: t("meetingsResumeAll"), onClick: () => run(withStatus("paused"), desktop.downloadMeetingModel) });
    const cancelAll = iconButton({ icon: "x", label: t("meetingsDownloadsCancel"), onClick: () => {
      const done = withStatus("downloading", "paused").reduce((sum, kind) => sum + (state?.models[kind].done ?? 0), 0);
      setText(askWords, fill(t("meetingsDownloadsCancelAsk"), { size: size(done) }));
      setText(yesWords, t("meetingsDownloadsCancelYes"));
      // The question takes the place of the words and the controls, so the notice keeps its one line.
      swap([ask.root], [controls, text]);
      ask.no.focus();
    } });
    const askWords = h("span");
    const yesWords = h("span");
    const ask = confirmInline({
      question: askWords, yes: yesWords, yesIcon: "circle-x", hidden: true,
      onYes: () => { swap([controls, text], [ask.root]); run(withStatus("downloading", "paused"), desktop.cancelMeetingModel); },
      onNo: () => swap([controls, text], [ask.root]),
    });
    const controls = h("span", { class: "meetings-downloading-controls" }, pauseAll.root, resumeAll.root, cancelAll.root, open.root);
    const text = h("span", { class: "meetings-downloading-text" }, h("span", { class: "meetings-downloading-line" }, words, figure), bar.root);
    const line = notice({ class: "meetings-downloading", icon: "download", text, action: h("span", { class: "meetings-downloading-end" }, controls, ask.root) });
    const box = collapse(line);
    renders.push(() => {
      const moving = state ? Object.values(state.models).filter(model => model.status === "downloading" || model.status === "paused") : [];
      const running = moving.some(model => model.status === "downloading");
      setHidden(pauseAll.root, !running);
      setHidden(resumeAll.root, running);
      pauseAll.setLabel(t("meetingsPauseAll"));
      resumeAll.setLabel(t("meetingsResumeAll"));
      cancelAll.setLabel(t("meetingsDownloadsCancel"));
      box.set(moving.length > 0);
      if (moving.length === 0) return;
      const bytes = moving.reduce((sum, model) => sum + model.bytes, 0);
      const done = moving.reduce((sum, model) => sum + model.done, 0);
      const share = done / Math.max(1, bytes);
      bar.set(share);
      bar.paused(moving.every(model => model.status === "paused"));
      setText(words, fill(t(moving.length === 1 ? "meetingsDownloadsOne" : "meetingsDownloadsMany"), { n: String(moving.length) }));
      setText(figure, `${Math.floor(100 * share)}%`);
      open.button.setAttribute("aria-label", t("meetingsDownloadsOpen"));
      open.root.setAttribute("data-tip", t("meetingsDownloadsOpen"));
    });
    return box.root;
  }
  // What the vault or the summaries still need is said in the column of the library, the pane it concerns, and in the settings of the engines.
  library.notices.append(damagedBox, downloading(), readiness(), recoveryNotice.root);
  const shown = h("div", { class: "meetings-shown" }, tabs.panels);
  body.append(shown, unsupportedBox);
  // Copy and cut of meeting text go through the native, concealed pasteboard, never WebKit's rich copy.
  concealCopies(body, desktop.copyMeetingText, error => host.fail(error));
  host.refreshIcons();

  /** The button starts a recording, and stops the one that runs. */
  let previousRecording: MeetingsState["recording"] = null;
  function showRecording(): void {
    const current = state?.recording ?? null;
    const before = previousRecording;
    previousRecording = current;
    const on = !!current;
    // Enter live on start and keep the saved meeting one action away after stopping.
    if (on && !before && !host.remote) tabs.select("library");
    if (!on && before && !host.remote && (stopInProgress || liveWords !== null)) {
      finished = before;
      finishWatchUntil = Date.now() + 120_000;
      tabs.select("finish");
      focusPage(finishHeading, "finish");
      void updateFinish();
    }
    drawHeader();
    if (state) void library.state(state);
  }

  /**
   * Opens the vault before an action that keeps something in it (a recording, the voice of the person), so the action
   * never ends in "locked". What the system asks (Touch ID or the password) is explained first. False when the person
   * declines. A vault that does not exist yet reads as locked: it is made here with no question, because an empty vault
   * holds nothing to protect, and a vault without "Require Touch ID" opens without one too.
   */
  async function openVault(from: HTMLElement, vault: MeetingsState["vault"]): Promise<boolean> {
    if (!vault.locked) return true;
    if (vault.exists && settings.requireTouchId) {
      const go = await askPermission({
        from, glyph: "fingerprint", title: t("permVaultTitle"), why: t("permVaultWhy"),
        next: t(vault.biometrics ? "permVaultNextTouch" : "permVaultNextPassword"), action: t("permissionRequest"),
      });
      if (!go) return false;
    }
    await desktop.unlockMeetings();
    return true;
  }

  function focusPage(element: HTMLElement, page: string): void {
    window.setTimeout(() => {
      if (tabs.selected() === page) element.focus({ preventScroll: true });
    }, durations.fadeOut + 20);
  }

  async function prepare(): Promise<void> {
    if (host.remote || supported === false || state?.recording) return;
    tabs.select("prepare");
    focusPage(prep.title, "prepare");
    await prep.open();
  }

  async function startRecording(source: string, capture: { screens: boolean; names: boolean } | null, from: HTMLElement): Promise<void> {
    if (!state || !(await openVault(from, state.vault))) return;
    if (capture && (capture.screens || capture.names) && !state.screenRecording) {
      const go = await askPermission({
        from, glyph: "monitor", title: t("permScreenTitle"), why: t("permScreenWhy"), next: t("permScreenNext"), action: t("permissionRequest"),
      });
      if (!go) return;
    }
    change(current => ({
      ...current,
      firstUseDone: true,
      sharedScreens: capture?.screens ?? current.sharedScreens,
      proposeNames: capture?.names ?? current.proposeNames,
    }));
    await host.saveBeforeRecording?.();
    try {
      await desktop.startMeetingRecording(source);
      void saveScratch();
      clearScratch();
    } catch (error) {
      if (error === "meetingSourceUnavailable") await prep.open();
      throw error;
    }
    await api.refresh();
  }

  async function startNotes(from: HTMLElement): Promise<void> {
    if (!state || !(await openVault(from, state.vault))) return;
    if (!notesId) {
      notesId = await desktop.createMeetingNotes();
    }
    tabs.select("notes");
    focusPage(notesHeading, "notes");
  }

  async function stopRecording(): Promise<void> {
    if (stopInProgress) return;
    stopInProgress = true;
    try {
      void live.saveNotes();
      await desktop.stopMeetingRecording();
      await api.refresh();
    } finally {
      stopInProgress = false;
    }
  }

  record.addEventListener("click", () => {
    void (state?.recording ? stopRecording() : prepare()).catch(host.fail);
  });
  window.addEventListener("focus", () => {
    if (tabs.selected() === "prepare" && !body.closest("[hidden]")) void api.refresh().catch(host.fail);
  });
  live.stop.addEventListener("click", () => void stopRecording().catch(host.fail));
  void desktop.onMeetingRecordRequested(() => {
    host.openMeetings?.();
    void prepare().catch(host.fail);
  }).catch(host.fail);

  // --- What the view shows -------------------------------------------------------------------------------------------

  function showSupport(): void {
    const unsupported = supported === false;
    only([shown, unsupportedBox], unsupported ? [unsupportedBox] : [shown]);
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
      setup.retranslate();
      modelsPanel.retranslate();
      prep.retranslate();
      if (tabs.selected() === "finish") void updateFinish();
      drawRecovery();
      for (const apply of renders) apply();
      showSupport();
    },
    /** Leaves the settings for the library, where Grabar is: the place a notification of Meetings leads to. */
    showLibrary(): void {
      tabs.select("library");
      library.showLibrary();
    },
    showTasks(): void {
      tabs.select("library");
      library.showTasks();
    },
    /** Opens a meeting by its id, from the floating window's "Abrir" or "Ver reunión". */
    open(id: string, line?: number, tab?: "summary" | "notes" | "transcript"): void {
      tabs.select("library");
      void library.open(id, line, tab).catch((error: unknown) => host.fail(error));
    },
    /** Reads what only this device knows. A window that controls another device reads none of it. */
    async refresh(): Promise<void> {
      if (host.remote) return;
      const [nextState, nextVoices, overview, nextServers, nextAccessibility] = await Promise.all([
        desktop.getMeetingsState().then(current => {
          if (current.vault.locked) clearPrivatePages();
          return current;
        }),
        desktop.listMeetingVoices().catch(() => []),
        desktop.getDevices().catch(() => undefined),
        desktop.getProviderServers().catch(() => servers),
        desktop.getActivityAccessibility().catch(() => accessibility),
      ]);
      state = nextState;
      if (templates.length === 0) templates = await desktop.getProviderTemplates().catch(() => []);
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
