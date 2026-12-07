import "./meetings.css";
import { desktop, defaults, type ActivityAccessibility, type MeetingEffort, type MeetingEngine, type MeetingModel, type MeetingPlan, type MeetingRole, type MeetingsSettings, type MeetingsState, type ProviderServerState, type ProviderTemplate } from "../bridge/desktop";
import { anyIcon } from "../ui/cards";
import { collapse, disclosure, fill, h, icon, labels, setAttribute, setText } from "../ui/dom";
import { formatBytes } from "../bridge/files";
import { messages, type Language, type Message } from "../i18n/messages";

/** The languages that may be paired for a meeting (Whisper codes), as `PAIRABLE` in `meetings/settings.rs`. */
const spokenPairable = ["es", "en", "pt", "fr", "de", "it", "ca", "nl", "pl", "ja"] as const;
import { mountEnginePicker, planGlyph, remember, rememberedModels } from "./meetings-engine";
import { mountModels, setSlot } from "./meetings-models";
import { concealCopies } from "./meeting-copy";
import { mountLibrary } from "./meeting-library";
import { mountLiveView } from "./meeting-view";
import { durations, enterNode, inTiming, only, outTiming, setHidden, still } from "../ui/motion";
import { tabset } from "../ui/tabs";
import { actionButton, emptyState, iconButton, infoTip, notice, progressBar, segments, setTone, settingRow, switchControl, textField, tip } from "../ui/ui";
import { mountInstructions } from "./meeting-instructions";
import { mountKnownVoices } from "./meeting-known-voices";
import { mountMyVoice } from "./meeting-my-voice";
import { mountPrimer } from "./meetings-primer";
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

  // --- General -------------------------------------------------------------------------------------------------------

  const general = h("div", { class: "meetings-panel" });
  // The first-use steps open again from here, at their start.
  const firstStepsRow = row("list-checks", "meetingsFirstSteps", "meetingsFirstStepsNote");
  const firstSteps = actionButton({ icon: "arrow-right", label: bind(h("span"), "meetingsFirstStepsOpen") });
  firstStepsRow.root.append(firstSteps);
  // The highest-value row for a new person is teal until the first use is done, outlined after.
  renders.push(() => {
    firstSteps.disabled = !enabled;
    setTone(firstSteps, settings.firstUseDone ? "secondary" : "primary");
  });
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
    general.append(firstStepsRow.root, start.root, floating.root, screens.root, screenModelsBox, names.root, spoken.root, pairBox, language.root, myVoice.root, glossary.root, known.root);
  }

  // --- Summaries and Models ------------------------------------------------------------------------------------------
  // Summaries holds the engines that exist (plans and providers), the tasks that use them, and the rare options, each a
  // section that folds. Models holds what this device downloads. Each is a tab of its own, so neither is
  // a long page.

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
  /**
   * A section: a heading line across the pane (its icon, its name, one line of what it holds, and the chevron at the end)
   * that folds what follows. It reads as a heading, never as one more option. Advanced starts closed; the others open.
   */
  function section(id: string, glyph: string, title: Message, note: Message, children: HTMLElement[], closedAtFirst = false) {
    const fold = disclosure({
      label: [h("span", { class: "meetings-section-icon" }, icon(glyph)),
        h("span", { class: "meetings-section-words" }, bind(h("span", { class: "meetings-section-name" }), title), bind(h("span", { class: "setting-note" }), note))],
      class: "meetings-section-trigger", chevron: "end",
      onChange: open => {
        try {
          localStorage.setItem(foldKey, JSON.stringify({ ...readFolds(), [id]: open }));
        } catch {
          // Without storage the sections open again next time.
        }
      },
    }, ...children);
    fold.set(closedAtFirst ? readFolds()[id] === true : readFolds()[id] !== false);
    return { fold, root: h("section", { class: "meetings-section" }, h("h3", { class: "meetings-section-head" }, fold.trigger), fold.root) };
  }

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
      const models: [string, string][] = [];
      if (saved.engine.kind === "plan") {
        const id = state?.suggested[role][saved.engine.plan] ?? "";
        models.push(["", `${t("meetingsModelSuggested")} · ${listed.find(entry => entry.id === id)?.name ?? id}`]);
      }
      for (const entry of listed) models.push([entry.id, entry.name]);
      if (chosen && !models.some(([id]) => id === chosen)) models.push([chosen, chosen]);
      modelMenu.show(models, chosen ?? "");
      modelMenu.control.disabled = !enabled;
      setSlot(modelMenu.slot, saved.engine.kind !== "local");

      // A plan on its suggested model has none saved, so its effort is read for the suggested id.
      const takes = takesOf(saved.engine.kind === "plan" && !chosen ? state?.suggested[role][saved.engine.plan] : chosen);
      const levels: [string, string][] = efforts.filter(([value]) => takes.includes(value)).map(([value, word]) => [value, t(word)]);
      if (!saved.effort) levels.unshift(["", t("meetingsEffort")]);
      effortMenu.show(levels, saved.effort ?? "");
      effortMenu.control.disabled = !enabled;
      setSlot(effortMenu.slot, takes.length > 0);

      // The suggestion, and whether the profile is already it. A plan with no model saved uses the suggested one.
      const suggestedNow = suggestion();
      setText(note, suggestedNow ? `${t(noteKey)} ${suggestedNow.text}` : t(noteKey));
      const target = suggestedNow?.target.engine;
      const sameEngine = target !== undefined && (saved.engine.kind === "plan" && target.kind === "plan"
        ? saved.engine.plan === target.plan && (saved.engine.model ?? target.model) === target.model
        : JSON.stringify(target) === JSON.stringify(saved.engine));
      const same = suggestedNow !== undefined && sameEngine && suggestedNow.target.effort === saved.effort;
      reset.disabled = !enabled || same || suggestedNow === undefined;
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

  // Summaries: who writes them, then what is done with each meeting, then the rare options folded at the end.
  const summariesTab = h("div", { class: "meetings-panel meetings-intelligence" });
  const enginesGroup = section("engines", "sparkles", "meetingsSectionEngines", "meetingsSectionEnginesNote", [engines]);
  const tasksGroup = section("tasks", "list-checks", "meetingsSectionTasks", "meetingsSectionTasksNote", [h("div", { class: "meetings-rows" }, formatTask, summaryTask, cadence.root, customBox.root, warningBox.root, instructions.root, fallback.root, cloud.root)]);
  // How the connection to an AI service leaves, and a test of the services, are rare: they sit last, closed at first.
  const connection = h("div", { class: "meetings-rows" });
  const advancedSection = section("advanced", "sliders-horizontal", "meetingsSectionAdvanced", "meetingsSectionAdvancedNote", [connection], true);
  summariesTab.append(enginesGroup.root, tasksGroup.root, advancedSection.root);
  // Models: what this device downloads, with what each one is for and whether it is in use.
  const modelsTab = h("div", { class: "meetings-panel meetings-intelligence" }, modelsPanel.root);

  /** Shows the models of this device: the Models tab of the settings. */
  function showModels(): void {
    tabs.select("settings");
    settingsTabs.select("models");
  }

  /** Leads to the models of this device. */
  function goModels(): HTMLButtonElement {
    const button = actionButton({ icon: "arrow-right", label: bind(h("span"), "meetingsGoModels") });
    button.addEventListener("click", showModels);
    return button;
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

  /**
   * One plain line, with one button that opens the first steps at the one that waits: who writes the summaries, with
   * the sign-in, the service or the download that it still needs. The guide says what is missing and why.
   */
  function readiness(): HTMLElement {
    const fix = actionButton({ icon: "arrow-right", label: bind(h("span"), "meetingsEngineFix") });
    fix.addEventListener("click", () => primer.open(fix));
    const line = notice({ class: "meetings-readiness", text: bind(h("span"), "meetingsEngineMissing"), action: fix });
    const box = collapse(line);
    renders.push(() => box.set(engineMissing()));
    return box.root;
  }
  summariesTab.prepend(readiness());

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

  // --- The first use -----------------------------------------------------------------------------------------------

  const primer = mountPrimer({
    translate: t,
    language: host.language,
    refreshIcons: host.refreshIcons,
    fail: error => host.fail(error),
    state: () => state,
    settings: () => settings,
    servers: () => servers,
    update: change,
    chooseEngine,
    picker,
    voice: myVoice,
    testEngines,
    refresh: () => api.refresh(),
  });
  renders.push(() => primer.render());
  firstSteps.addEventListener("click", () => primer.open(firstSteps, true));

  // --- Tabs ----------------------------------------------------------------------------------------------------------

  // Each tab is a pane of glass whose rows scroll inside it, a little within its edge, so its rounded border and the light
  // line under it stay whole while the rows pass.
  const pane = (content: HTMLElement) => h("div", { class: "meetings-pane" }, content);
  const settingsTabs = tabset({
    id: "meetings-settings", label: t("meetingsTabSettings"), labelKey: "meetingsTabSettings", translate: t, className: "settings-tabs",
    tabs: [
      { id: "general", title: "settingsGeneral", panel: pane(general), icon: "settings" },
      { id: "summaries", title: "meetingsTabSummaries", panel: pane(summariesTab), icon: "sparkles" },
      { id: "models", title: "meetingsTabModels", panel: pane(modelsTab), icon: "hard-drive" },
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
    previewRecording: async () => (await desktop.getMeetingsState()).recording,
    headline: words => { liveWords = words; drawHeader(); },
  });
  const library = mountLibrary({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: error => host.fail(error), remote: host.remote,
    settings: () => settings, live, record: () => record.click(),
  });
  // The tabs fit their words, at the start, over one full-width pane of rows, as the Settings view.
  settingsTabs.bar.toggleAttribute("data-fit", true);
  const settingsPanel = h("div", { class: "meetings-settings" }, settingsTabs.bar, settingsTabs.panels);
  // The settings belong to the person at this device, so a window that controls another one has no tab for them.
  setHidden(settingsPanel, host.remote);
  const tabs = tabset({
    id: "meetings", label: t("meetings"), labelKey: "meetings", translate: t, natural: true,
    tabs: [
      { id: "library", title: "meetingsTabLibrary", panel: library.root, icon: "calendar-days" },
      { id: "settings", title: "meetingsTabSettings", panel: settingsPanel, icon: "settings" },
    ],
    onSelect: id => showGear(id === "settings"),
  });
  // The settings of Meetings are a place you visit from the library, not a tab beside it. Their button opens the group of
  // the tool at the right of the header (settings | status, Quick start, power), apart from Record, the one primary
  // action. While they show, the title reads "Reuniones › Ajustes", and "Reuniones", its chevron, the button, and Escape
  // lead back. The panels still swap through the tab set, so they crossfade; its bar is not shown.
  const actions = record.closest<HTMLElement>(".module-actions")!;
  const heading = actions.parentElement!.querySelector<HTMLElement>(".module-heading")!;
  const title = heading.querySelector("h1")!;
  const description = actions.parentElement!.querySelector<HTMLElement>(".module-description")!;
  const gearIcon = iconButton({
    icon: "sliders-horizontal", label: t("meetingsSettingsOpen"), class: "meetings-gear",
    attributes: { "aria-pressed": "false", "aria-controls": settingsPanel.id },
  });
  const { button: gear, root: gearTip } = gearIcon;
  gearTip.classList.add("meetings-gear-tip");
  const divider = h("span", { class: "header-divider", "aria-hidden": "true" });
  // The way back has its tip; the wrapper takes the fade of the title, and never clips its tip.
  const backIcon = iconButton({ icon: "chevron-left", label: t("meetingsSettingsBack"), attributes: { tabindex: "-1" } });
  const { button: backButton, root: back } = backIcon;
  back.classList.add("view-back");
  const crumb = h("span", { class: "view-crumb", "aria-hidden": "true" }, h("span", { class: "view-crumb-mark" }, "›"), bind(h("span"), "meetingsTabSettings"));
  for (const node of [gearTip, divider, back, crumb]) setHidden(node, host.remote);
  actions.querySelector(".module-status")!.before(gearTip, divider);
  title.before(back);
  title.after(crumb);
  let settingsOpen = false;
  function showGear(open: boolean): void {
    settingsOpen = open;
    // The way back is the crumb; the button keeps its name, and its pressed state says that the settings show.
    const words = t("meetingsSettingsOpen");
    setAttribute(gear, "aria-pressed", String(open));
    setAttribute(gear, "aria-label", words);
    gearTip.dataset.tip = words;
    setAttribute(backButton, "aria-label", t("meetingsSettingsBack"));
    back.dataset.tip = t("meetingsSettingsBack");
    backButton.tabIndex = open || liveWords !== null ? 0 : -1;
    // The crumb grows to its own width and back, so the motion is even and the help icon after it glides.
    crumb.style.setProperty("--crumb-width", `${crumb.scrollWidth}px`);
    heading.toggleAttribute("data-subview", open);
    drawHeader();
  }

  /** While a recording shows, the title is the meeting's and the line under it says what it listens to; the capsule sits on the title line. */
  let liveWords: { title: string; source: string } | null = null;
  const titleKey = title.dataset.text as Message;
  /** Sets a text of the header over a short fade, so a new title never jumps. */
  function swapText(node: HTMLElement, text: string): void {
    if (node.textContent === text) return;
    if (still(node) || node.textContent === "") {
      node.textContent = text;
      return;
    }
    const out = node.animate([{ opacity: 1 }, { opacity: 0 }], { ...outTiming, fill: "forwards" });
    const done = () => {
      node.textContent = text;
      out.cancel();
      node.animate([{ opacity: 0 }, { opacity: 1 }], inTiming);
    };
    out.finished.then(done, done);
  }
  function drawHeader(): void {
    // A new language gives the crumb new words: it keeps their width once they are set.
    if (settingsOpen) requestAnimationFrame(() => crumb.style.setProperty("--crumb-width", `${crumb.scrollWidth}px`));
    const recording = liveWords !== null && !settingsOpen;
    // The words of a recording are set by the view, so the language change must not set the others over them.
    if (recording) {
      delete title.dataset.text;
      delete description.dataset.text;
    } else {
      title.dataset.text = titleKey;
      description.dataset.text = settingsOpen ? "meetingsSettingsDescription" : "meetingsDescription";
    }
    swapText(title, recording ? liveWords!.title : t(titleKey));
    swapText(description, recording ? liveWords!.source : t(settingsOpen ? "meetingsSettingsDescription" : "meetingsDescription"));
    heading.toggleAttribute("data-live", recording);
    // The live view is a place in Meetings too: its chevron leads back to the library while the recording goes on.
    heading.toggleAttribute("data-back", recording);
    backButton.tabIndex = settingsOpen || recording ? 0 : -1;
    const backWords = t(recording ? "meetingsLiveBack" : "meetingsSettingsBack");
    setAttribute(backButton, "aria-label", backWords);
    back.dataset.tip = backWords;
  }
  /** Leaves the meeting that runs for the library, and keeps it in sight in the floating window. */
  function leaveLive(): void {
    library.leaveLive();
    live.float().catch(() => {});
  }
  function openSettings(open: boolean): void {
    tabs.select(open ? "settings" : "library");
    // The focus goes to the first place of what opened, and back to the button that opened it.
    // After the old panel fades, so nothing in the swap takes the focus back.
    if (open) window.setTimeout(() => settingsPanel.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus({ preventScroll: true }), durations.fadeOut + 20);
    else gear.focus({ preventScroll: true });
  }
  gear.addEventListener("click", () => openSettings(!settingsOpen));
  // The settings are a place visited from the library: leaving Meetings leaves them, so coming back shows the library.
  const meetingsView = record.closest<HTMLElement>("[data-module-view]");
  if (meetingsView) {
    new MutationObserver(() => {
      if (meetingsView.hidden && settingsOpen) tabs.select("library");
    }).observe(meetingsView, { attributes: true, attributeFilter: ["hidden"] });
  }
  backButton.addEventListener("click", () => {
    if (settingsOpen) openSettings(false);
    else if (liveWords !== null) leaveLive();
  });
  title.addEventListener("click", () => { if (settingsOpen) openSettings(false); });
  // Escape leads back, unless a window, a list, or a field uses it first (they stop it or hold the focus).
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape" || event.defaultPrevented || !settingsOpen || settingsPanel.closest("[hidden]")) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, select, [contenteditable], [role=listbox], [role=menu]")) return;
    openSettings(false);
  });
  showGear(false);

  // The recording capsule sits on the title line, before the one Stop of the view.
  actions.prepend(live.capsule);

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
      showModels();
    } });
    const line = notice({ class: "meetings-downloading", icon: "download", text: h("span", { class: "meetings-downloading-text" }, h("span", { class: "meetings-downloading-line" }, words, figure), bar.root), action: open.root });
    const box = collapse(line);
    renders.push(() => {
      const moving = state ? Object.values(state.models).filter(model => model.status === "downloading" || model.status === "paused") : [];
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
  library.notices.append(damagedBox, downloading(), readiness());
  const shown = h("div", { class: "meetings-shown" }, tabs.panels);
  body.append(shown, unsupportedBox);
  // Copy and cut of meeting text go through the native, concealed pasteboard, never WebKit's rich copy.
  concealCopies(body, desktop.copyMeetingText, error => host.fail(error));
  host.refreshIcons();

  const recordText = record.querySelector<HTMLElement>("[data-text]")!;
  const recordTip = record.closest<HTMLElement>("[data-tip-text]")!;

  /** The button starts a recording, and stops the one that runs. */
  let wasRecording = false;
  function showRecording(): void {
    const on = !!state?.recording;
    // A recording that starts shows "En curso" at once, wherever the person was in the section.
    if (on && !wasRecording && !host.remote) tabs.select("library");
    wasRecording = on;
    recordText.dataset.text = on ? "meetingsStop" : "meetingsRecord";
    recordTip.dataset.tipText = on ? "meetingsStopTip" : "meetingsRecordTip";
    setText(recordText, t(on ? "meetingsStop" : "meetingsRecord"));
    setAttribute(record, "aria-pressed", String(on));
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

  /**
   * Starts a recording. What the system will ask is explained first, in the window of permissions: opening the locked
   * meetings (Touch ID or the password), and reading the screen while a setting keeps shared screens or reads names.
   */
  async function startRecording(): Promise<void> {
    if (!state) return;
    try {
      if (!(await openVault(record, state.vault))) return;
    } catch (error) {
      return host.fail(error);
    }
    if ((settings.sharedScreens || settings.proposeNames) && !state.screenRecording) {
      const go = await askPermission({
        from: record, glyph: "monitor", title: t("permScreenTitle"), why: t("permScreenWhy"), next: t("permScreenNext"), action: t("permissionRequest"),
      });
      if (!go) return;
    }
    desktop.startMeetingRecording().then(() => api.refresh()).catch((error: unknown) => host.fail(error));
  }
  record.addEventListener("click", () => {
    if (state?.recording) {
      desktop.stopMeetingRecording().then(() => api.refresh()).catch((error: unknown) => host.fail(error));
      return;
    }
    // Before the first recording, the four steps of the first use open instead.
    if (!settings.firstUseDone && !host.remote && state?.supported) {
      primer.open(record);
      return;
    }
    startRecording();
  });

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
      showGear(gear.getAttribute("aria-pressed") === "true");
      library.retranslate();
      knownVoices.retranslate();
      myVoice.retranslate();
      glossary.retranslate();
      picker.retranslate();
      modelsPanel.retranslate();
      primer.retranslate();
      for (const apply of renders) apply();
      showSupport();
    },
    /** Leaves the settings for the library, where Grabar is: the place a notification of Meetings leads to. */
    showLibrary(): void {
      if (settingsOpen) openSettings(false);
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
