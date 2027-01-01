import "./meetings.css";
import { desktop, defaults, type ActivityAccessibility, type DevicesOverview, type HubShareList, type MeetingEffort, type MeetingEngine, type MeetingModel, type MeetingPlan, type MeetingProfile, type MeetingRole, type MeetingsSettings, type MeetingsState, type ProviderServerState, type ProviderTemplate } from "../bridge/desktop";
import { anyIcon } from "../ui/cards";
import { modelName } from "../ui/model-picker";
import { spokenPairable } from "../bridge/meeting-asr";
import { collapse, fill, h, icon, labels, setAttribute, setText } from "../ui/dom";
import { messages, type Language, type Message } from "../i18n/messages";

import { mountEnginePicker, OWN_SERVERS, planGlyph, rememberedModel } from "./meetings-engine";
import { mountJobs } from "./meeting-jobs";
import { mountMeetingPages } from "./meetings-pages";
import { claudeWay } from "./claude-code";
import { modelInUse } from "./meeting-models";
import { costText, effortMark, effortWord, isLow, mountPlanMeter, planName, planTitle, usageText, type MeterJob } from "./meeting-plans";
import { summariesChosen } from "../bridge/meeting-summaries";
import { engineNoticeClosed, mountBanner } from "./meeting-banner";
import { mountStatus, needs, setSlot } from "./meeting-readiness";
import { planSignedOut, repeatWhile, roleFlag, roleProblem, withoutModel, workingRoles } from "./meeting-roles";
import { concealCopies } from "./meeting-copy";
import { createDocumentDrafts } from "./document-drafts";
import { mountLibrary } from "./meeting-library";
import { mountLiveView } from "./meeting-view";
import { durations, enterNode, fadeText, fadeThrough, hideNow, only, setHidden, spotlight } from "../ui/motion";
import { tabset } from "../ui/tabs";
import { actionButton, confirmCard, setOpening, emptyState, iconButton, notice, segments, settingRow, switchControl, textField, tip } from "../ui/ui";
import { mountInstructions } from "./meeting-instructions";
import { exitButton, exitIndicator, mountExit, type ExitController, type ExitDevice } from "./meeting-exit";
import { mountKnownVoices } from "./meeting-known-voices";
import { mountMyVoice } from "./meeting-my-voice";
import { mountPreparation } from "./meeting-preparation";
import { mountGlossary } from "./meeting-glossary";
import { mountWindow } from "../ui/windows";
import { askKnown, askPermission, rememberExplained, wasExplained } from "../ui/permission";

/**
 * The Meetings view: the library tab (`meeting-library.ts`) and the settings, a tab bar over one pane for each part. Everything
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

type Device = ExitDevice;

/** How often the way out through a paired device is read again while it is in view. */
const EXIT_LOOK_MS = 30_000;
/** How often a page of Meetings other than the library reads whether the vault is still open. */
const VAULT_LOOK_MS = 3000;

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
  // Whether `devices` was read at least once: until then, a chosen device missing from it is not yet known to be gone.
  let devicesKnown = false;
  let controllers: ExitController[] = [];
  let hubs: HubShareList[] = [];
  let hubsKnown = false;
  function keepDevices(overview: DevicesOverview): void {
    devices = overview.devices.map(({ id, name, online }) => ({ id, name, online }));
    controllers = overview.thisDevice.controllers.map(({ id, name }) => ({ id, name }));
    devicesKnown = true;
  }
  /** The provider servers of this device, which Proxy lists too. The engine button names the one that is chosen. */
  let servers: ProviderServerState[] = [];
  /** What `render` shows again after a change: the controls and the texts that depend on a value. */
  const renders: (() => void)[] = [];
  let counter = 0;
  const uid = () => `meetings-label-${++counter}`;
  let pollTimer = 0;
  /** The vault waits for the person. One that does not exist yet reads as locked too, and holds nothing. */
  const locked = () => !!state && state.vault.exists && state.vault.locked;

  /** The shared screens switch starts the detector download or pauses it for later. */
  const change = (apply: (current: MeetingsSettings) => MeetingsSettings) => {
    // `host.update` applies the change over what shows and again over what is saved, so the model is asked for outside it.
    const wanted = apply(settings).sharedScreens;
    const turned = wanted !== settings.sharedScreens;
    host.update(apply);
    if (!turned) return;
    const status = state?.models.screens.status;
    if (wanted && (status === "missing" || status === "paused")) {
      void desktop.downloadMeetingModel("screens").then(() => api.refresh()).catch(host.fail);
    } else if (!wanted && status === "downloading") {
      void desktop.pauseMeetingModel("screens").then(() => api.refresh()).catch(host.fail);
    }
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
  function select<T extends string>(label: HTMLElement, options: readonly (readonly [T, Message])[], read: () => T, write: (value: T) => void, locked: () => boolean = () => false) {
    const control = h("select", { "aria-labelledby": label.id },
      ...options.map(([value, key]) => bind(h("option", { value }), key)));
    control.addEventListener("change", () => write(control.value as T));
    renders.push(() => {
      if (control.value !== read() && document.activeElement !== control) control.value = read();
      control.disabled = !enabled || locked();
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

  // --- General -------------------------------------------------------------------------------------------------------

  /** The rows of each block of the settings page, by the question it answers. */
  const blocks: Record<"voice" | "during" | "after" | "privacy", HTMLElement[]> = { voice: [], during: [], after: [], privacy: [] };
  const myVoice = mountMyVoice({
    translate: t, refreshIcons: host.refreshIcons, fail: error => host.fail(error), enabled: () => enabled,
    language: () => host.language(), locked,
    openVault: from => openVault(from),
    owner: { value: () => settings.ownerName, save: ownerName => change(current => ({ ...current, ownerName })) },
  });
  const glossary = mountGlossary({
    translate: t, refreshIcons: host.refreshIcons, fail: error => host.fail(error), enabled: () => enabled,
    openVault: from => openVault(from),
  });
  renders.push(() => {
    myVoice.render();
    glossary.render();
  });
  {
    const start = row("circle-play", "meetingsOnStart", "meetingsOnStartNote");
    start.root.append(choice(start.label, [["ask", "meetingsOnStartAsk", "circle-help"], ["record", "meetingsOnStartRecord", "circle-dot"]] as const,
      () => settings.onStart, onStart => change(current => ({ ...current, onStart }))).root);

    const opening = h("span", { role: "status", class: "visually-hidden" });
    const preview = action("play", "floatTry", async () => {
      if (preview.getAttribute("aria-busy") === "true") return;
      preview.setAttribute("aria-busy", "true");
      preview.setAttribute("aria-disabled", "true");
      setText(opening, t("floatOpening"));
      try {
        // Open immediately. Keep a fast launch legible for one transition, even if the preview already exists.
        await Promise.all([
          desktop.previewMeetingWindow(host.language()),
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
    const demo = row("flask-conical", "floatDemoTitle", "floatDemoAbout", h("div", { class: "meetings-end" }, preview, opening));
    renders.push(() => {
      preview.disabled = !enabled || !!state?.recording;
      setText(demo.note!, t(state?.recording ? "floatDemoBusy" : "floatDemoAbout"));
    });

    const names = row("id-card", "meetingsVoiceNames", "meetingsVoiceNamesNote", undefined, "label");
    names.root.append(toggle(names.label, () => settings.proposeNames, proposeNames => change(current => ({ ...current, proposeNames, firstUseDone: true }))));

    const spoken = row("languages", "meetingsSpokenLanguage", "meetingsSpokenLanguageNote");
    spoken.root.append(select(spoken.label, [
      ["auto", "meetingsSpokenAuto"], ["es", "meetingsLanguageEs"], ["en", "meetingsLanguageEn"], ["pair", "meetingsSpokenPair"],
    ] as const, () => settings.spokenLanguage, spokenLanguage => change(current => ({ ...current, spokenLanguage })), () => !!state?.recording));
    // A recording keeps the language it started with: while one runs, the choice waits for the next.
    renders.push(() => setText(spoken.note!, t(state?.recording ? "meetingsSpokenLocked" : "meetingsSpokenLanguageNote")));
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
        for (const option of control.options) {
          option.textContent = names.of(option.value) ?? option.value;
        }
        if (control.value !== settings.spokenPair[at] && document.activeElement !== control) control.value = settings.spokenPair[at];
        control.disabled = !enabled || !!state?.recording;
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
    renders.push(() => setText(known.note!, locked() ? t("meetingsLocked") : fill(t("meetingsKnownVoicesNote"), { n: voices })));
    const manage: HTMLButtonElement = action("settings", "meetingsManage", async () => {
      if (await openVault(manage)) await knownVoices.open(manage);
    });
    known.root.append(manage);
    // "Tu voz" and the words of the meetings feed the transcript, so they sit with the languages and the voices.
    blocks.voice.push(spoken.root, pairBox, myVoice.root, glossary.root, known.root);
    blocks.during.push(start.root, demo.root, names.root);
    blocks.after.push(language.root);
  }

  // --- Engines -------------------------------------------------------------------------------------------------------
  // The Summaries tab holds who may write for Meetings (the plans and the providers), the model and effort of each job,
  // what to do when a plan has little left, and how the calls leave.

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

  /** The jobs that an engine does now, in words: "Used for: Summaries, Live text". Empty when none does. */
  const usedBy = (mine: (engine: MeetingEngine) => boolean): string => {
    const jobs = [mine(settings.summary.engine) ? t("meetingsTaskSummary") : "", mine(settings.format.engine) ? t("meetingsTaskFormat") : "", mine(settings.slides.engine) ? t("meetingsTaskSlides") : ""].filter(Boolean);
    return jobs.length ? fill(t("meetingsUsedFor"), { jobs: jobs.join(", ") }) : "";
  };

  /** The plans that sign in inside the app: connected with a way out, or a way in. */
  function planRow(plan: MeetingPlan) {
    const row = engineRow(anyIcon(planGlyph[plan]), planTitle[plan]);
    const connected = stateMark(true, "meetingsPlanConnected");
    const disconnected = stateMark(false, "meetingsPlanNotConnected");
    const signOut = actionButton({
      icon: "log-out", label: bind(h("span"), "meetingsPlanSignOut"),
      onClick: () => void desktop.signOutMeetingPlan(plan).then(() => api.refresh()).catch((error: unknown) => host.fail(error)),
    });
    const signOutTip = tip({ class: "meetings-slot" }, signOut);
    const signIn = actionButton({ icon: "log-in", label: bind(h("span"), "meetingsPlanSignIn"), onClick: () => picker.openSignIn(signIn, plan) });
    const signInSlot = h("span", { class: "meetings-slot" }, signIn);
    // A row here is an account: who does each job with it is chosen above, and the row only says which jobs use it.
    const left = h("span");
    const uses = h("span", { class: "meetings-used" });
    row.note.replaceChildren(left, uses);
    row.end.append(connected, signOutTip, disconnected, signInSlot);
    renders.push(() => {
      const known = state?.plans[plan];
      const on = Boolean(known?.signedIn);
      const usedFor = usedBy(engine => engine.kind === "plan" && engine.plan === plan);
      const used = usedFor !== "";
      setSlot(connected, on);
      // A connected plan says how much of it is left, once its service said it, and which jobs use it.
      setText(left, (on ? usageText(known?.usage, t, host.language()) : "") || t("meetingsEnginesPlanNote"));
      left.toggleAttribute("data-warn", on && isLow(known?.usage, settings.planLimit));
      setText(uses, on ? usedFor || t("meetingsUsedNone") : "");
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

  /** Claude Code: the person's own program and session, so the app offers no way out of it. */
  function claudeRow() {
    const row = engineRow(anyIcon(planGlyph.claude), planTitle.claude);
    const connected = stateMark(true, "meetingsPlanConnected");
    const disconnected = stateMark(false, "meetingsPlanNotConnected");
    const words = h("span");
    const connect = actionButton({ icon: "log-in", label: words, onClick: () => jobs.claude(connect) });
    const slot = h("span", { class: "meetings-slot" }, connect);
    const left = h("span");
    const uses = h("span", { class: "meetings-used" });
    row.note.replaceChildren(left, uses);
    row.end.append(connected, disconnected, slot);
    renders.push(() => {
      const claude = state?.plans.claude;
      const on = Boolean(claude?.signedIn);
      setSlot(connected, on);
      setSlot(disconnected, !on);
      setSlot(slot, !on);
      setText(left, on ? claude?.pays ? t("claudePays") : claude?.tier ? `Plan ${claude.tier}` : t("claudeAccountNote") : t("claudeAccountNote"));
      setText(uses, on ? usedBy(engine => engine.kind === "plan" && engine.plan === "claude") || t("meetingsUsedNone") : "");
      setText(words, t(claudeWay(claude).word));
      connect.disabled = !enabled;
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
  engines.append(planRow("chatgpt"), planRow("copilot"), claudeRow(), addEngine);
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
            const state = usable(now) ? (now.hasKey ? t("meetingsEngineKeyInKeychain") : "") : t("meetingsEngineNoKey");
            setText(row.note, [state, usedBy(engine => engine.kind === "provider" && engine.server === now.id)].filter(Boolean).join(" · "));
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

  /** The effort that the app suggests with an engine for a job: the one of the plan, and low for a provider. */
  const suggestedEffort = (role: MeetingRole, engine: MeetingEngine): MeetingEffort => (engine.kind === "plan" ? state?.suggested.effort[role][engine.plan] ?? "low" : "low");

  /** A new engine takes its suggested effort; the same engine with another model keeps what the person chose. */
  function chooseEngine(role: MeetingRole, engine: MeetingEngine): void {
    change(current => {
      const before = current[role].engine;
      const same = before.kind === engine.kind && (engine.kind !== "plan" || (before as typeof engine).plan === engine.plan) && (engine.kind !== "provider" || (before as typeof engine).server === engine.server);
      return { ...current, [role]: { engine, effort: same ? current[role].effort : engine.kind === "unset" ? null : suggestedEffort(role, engine) } };
    });
  }

  const claudeWrites = () => settings.summary.engine.kind === "plan" && settings.summary.engine.plan === "claude";
  /** Asks Claude Code whether it is installed and signed in, and shows it. */
  async function checkClaude(): Promise<void> {
    if (host.remote || !state) return;
    const plans = await desktop.checkMeetingClaude();
    if (!state) return;
    state = { ...state, plans: { ...plans, flow: state.plans.flow } };
    for (const apply of renders) apply();
    picker.update();
  }

  /** Asks the plans how much of each is left, and shows it. A read that fails changes nothing. */
  function refreshUsage(): void {
    if (host.remote || !state || !(state.plans.chatgpt.signedIn || state.plans.copilot.signedIn || claudeWrites())) return;
    void desktop.refreshMeetingPlanUsage().then(plans => {
      if (!state) return;
      state = { ...state, plans: { ...plans, flow: state.plans.flow } };
      for (const apply of renders) apply();
      picker.update();
    }).catch(() => {});
  }

  /** The engine of one job in a row: who does it now in words (engine, model with its cost, effort), Change, its on/off
      switch, and a direct trash icon to clear the model. Matches the floating setup modal (`meeting-jobs.ts`). */
  function task(role: MeetingRole, glyph: string, titleKey: Message, noteKey: Message) {
    const label = bind(h("span", { class: "setting-label", id: uid() }), titleKey);
    // What the job is, then who does it now: the engine, its model with what it costs, and the effort.
    const now = h("span", { class: "meetings-task-now" });
    // Last, on a line of its own: the device that the job leaves through, when it is not this one.
    const viaWords = h("span");
    const via = h("span", { class: "meetings-task-via" }, icon("monitor"), viaWords);
    const note = h("span", { class: "setting-note" }, bind(h("span"), noteKey), now, via);
    const flag = roleFlag[role];
    // One page chooses the service, the model and the effort of the job: it has room for what each list says of its models.
    const chooseLabel = bind(h("span"), "jobsChange");
    const choose: HTMLButtonElement = actionButton({ icon: "sliders-horizontal", label: chooseLabel, attributes: { "data-models-open": role }, onClick: () => picker.openModels(undefined, role) });
    const power = toggle(label, () => settings[flag], on => change(current => ({ ...current, [flag]: on, firstUseDone: true })));
    const removeIcon = iconButton({
      icon: "trash-2", label: t("jobsRemoveModel"),
      onClick: () => change(current => withoutModel(current, role)),
    });
    const { button: remove, root: removeTip } = removeIcon;
    const controls = h("span", { class: "meetings-end meetings-task-controls" }, choose, power, removeTip);
    const root = settingRow({ icon: glyph, label, note, class: "meetings-row meetings-task-row", control: controls });

    /** Who does the job now, for the card of the plan meter. */
    let said: MeterJob = { label: "", glyph, engine: "", model: "", cost: "", effort: null, effortText: "" };
    // The list of the engine in use, read from its service once for each engine.
    let listed: MeetingModel[] = [];
    let listedFor = "";
    /** Why the list of the engine did not load, shown under the task until it loads. */
    let unlisted: Message | undefined;
    /** Output key for which an `unlisted` failure was already retried once the exit became usable. */
    let retriedOutput = "";
    const source = (engine: MeetingEngine) => (engine.kind === "plan" ? { plan: engine.plan } : engine.kind === "provider" ? { server: engine.server } : undefined);

    const render = () => {
      const saved = settings[role];
      const on = settings[flag];
      const has = saved.engine.kind !== "unset";
      // Ollama and LM Studio run on this device, so nothing of theirs goes out.
      const local = saved.engine.kind === "provider" && OWN_SERVERS.includes(servers.find(server => server.id === (saved.engine as { server: string }).server)?.template ?? "");
      const leaves = exit.viaLine();
      setHidden(via, leaves === undefined || !has || !on || local);
      if (leaves !== undefined) setText(viaWords, leaves);
      const engineName = (engine: MeetingEngine) => engine.kind === "unset" ? t("meetingsEngineNone")
        : engine.kind === "plan" ? planName(engine.plan, t)
        : servers.find(server => server.id === engine.server)?.name ?? engine.server;
      setText(chooseLabel, t(has ? "jobsChange" : "statusChoose"));
      choose.disabled = !enabled;
      choose.toggleAttribute("data-attention", on && !has);
      root.toggleAttribute("data-dim", !on);

      // A plan whose sign-in ended offers nothing: its model and effort wait for a new sign-in.
      const signedOut = saved.engine.kind === "plan" && planSignedOut(state, saved.engine.plan);
      const from = signedOut ? undefined : source(saved.engine);
      const key = JSON.stringify(from ?? null);
      const outputKey = JSON.stringify(settings.output);
      const recover = from !== undefined && unlisted !== undefined && !local && exit.usable() && retriedOutput !== outputKey;
      if (key !== listedFor || recover) {
        if (key !== listedFor) {
          listedFor = key;
          listed = [];
          retriedOutput = "";
        } else {
          retriedOutput = outputKey;
        }
        unlisted = undefined;
        if (from) {
          void desktop.listMeetingModels(from).then(async found => {
            // The suggestions of the app follow the list that it just read.
            await api.refresh().catch(() => {});
            if (listedFor === key) {
              listed = found;
              retriedOutput = "";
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
      const id = modelInUse(role, saved.engine, state?.suggested);
      const model = listed.find(entry => entry.id === id);
      const words = [engineName(saved.engine)];
      if (has) words.push(model?.name ?? id, costText(model, t, host.language()));
      const why = unlisted ? fill(t("meetingsModelsUnlisted"), { reason: t(unlisted) }) : "";
      const effortText = saved.effort ? fill(t("meetingsEffortWord"), { effort: effortWord(saved.effort, t).toLowerCase() }) : "";
      said = {
        label: t(titleKey), glyph, engine: words[0], model: words[1] ?? "", cost: words[2] ?? "", effort: saved.effort, effortText,
      };
      // The effort goes last with its icon, the same one as in the window that chooses it.
      const line = [words.filter(Boolean).join(" · "), saved.effort ?? "", why].join("|");
      if (now.dataset.line !== line) {
        now.dataset.line = line;
        const effort = saved.effort
          ? h("span", { class: "meetings-task-effort" }, effortMark(saved.effort), effortText)
          : undefined;
        // Each piece of the line is whole: the engine, the model, its price and the effort wrap as units, never inside.
        const pieces = [...words.map((word, at) => word && h("span", { class: at === 2 ? "meetings-task-price" : undefined }, word)).filter((piece): piece is HTMLElement => !!piece), ...(effort ? [effort] : [])];
        pieces.slice(0, -1).forEach(piece => piece.append(h("span", { "aria-hidden": "true" }, " ·")));
        now.replaceChildren(...pieces, ...(why ? [h("span", {}, why)] : []));
      }

      remove.disabled = !enabled || !has;
      removeIcon.setLabel(t(has ? "jobsRemoveModel" : "jobsRemoveModelNone"));
    };
    renders.push(render);
    return { root, said: () => said };
  }

  const formatTask = task("format", "type", "meetingsTaskFormat", "meetingsFormatNote");
  const summaryTask = task("summary", "sparkles", "meetingsTaskSummary", "meetingsSummaryEngineNote");
  const slidesTask = task("slides", "monitor", "meetingsTaskSlides", "meetingsSlidesEngineNote");

  /** A line under a task: no icon of its own, it lines up with the name above. */
  function subRow(titleKey: Message, noteKey?: Message) {
    const label = bind(h("span", { class: "setting-label", id: uid() }), titleKey);
    const note = noteKey ? bind(h("span", { class: "setting-note" }), noteKey) : undefined;
    const root = settingRow({ label, note, class: "meetings-row meetings-sub-row" });
    return { root, label, note };
  }

  // Whether the text is corrected while the meeting runs. Off is the default: one pass at the end. Turning it on explains what it
  // costs first, in place, and only the answer changes the setting.
  const liveFormat = row("type", "meetingsLiveFormat", "meetingsLiveFormatNote", undefined, "label");
  const liveFormatAsk = confirmCard({
    question: bind(h("span"), "meetingsLiveFormatAsk"), detail: bind(h("span"), "meetingsLiveFormatDetail"), yes: bind(h("span"), "meetingsLiveFormatTurnOn"), tone: "primary", yesIcon: "type",
    onYes: () => change(current => ({ ...current, liveFormat: true })),
  });
  const liveFormatSwitch = toggle(liveFormat.label, () => settings.liveFormat, on => {
    if (!on) {
      liveFormatAsk.close();
      change(current => ({ ...current, liveFormat: false }));
      return;
    }
    // The switch stays off until the person answers.
    liveFormatAsk.open(liveFormatSwitch);
    for (const apply of renders) apply();
  }, () => !settings.formatEnabled);
  liveFormat.root.append(liveFormatSwitch);
  const liveFormatNote = () => setText(liveFormat.note!, t(settings.liveFormat ? "meetingsLiveFormatNoteOn" : "meetingsLiveFormatNote"));
  track(liveFormatNote, false);
  renders.push(() => {
    if (settings.liveFormat || !settings.formatEnabled) liveFormatAsk.close();
    liveFormat.root.toggleAttribute("data-dim", !settings.formatEnabled);
    liveFormatNote();
  });

  // Whether a finished meeting gets its type, tags and folder by itself. On is the default; off, they wait as suggestions.
  const autoOrganize = subRow("meetingsAutoOrganize", "meetingsAutoOrganizeNote");
  autoOrganize.root.append(toggle(autoOrganize.label, () => settings.autoOrganize, on => change(current => ({ ...current, autoOrganize: on })), () => !settings.summariesEnabled));
  const autoOrganizeNote = () => setText(autoOrganize.note!, t(!settings.summariesEnabled ? "meetingsAutoOrganizeNoteNoSummaries"
    : settings.autoOrganize ? "meetingsAutoOrganizeNoteOn" : "meetingsAutoOrganizeNote"));
  track(autoOrganizeNote, false);
  renders.push(() => {
    autoOrganize.root.toggleAttribute("data-dim", !settings.summariesEnabled);
    autoOrganizeNote();
  });

  // Whether the app starts and stops the person's own model server: shown only while a job uses one.
  const ownStart = subRow("meetingsOwnStart", "meetingsOwnStartNote");
  ownStart.root.append(toggle(ownStart.label, () => settings.ownServerStart, on => change(current => ({ ...current, ownServerStart: on }))));
  const usesOwn = () => [settings.summary.engine, settings.format.engine].some(engine => engine.kind === "provider" && ["ollama", "lmstudio"].includes(servers.find(server => server.id === engine.server)?.template ?? ""));
  renders.push(() => setHidden(ownStart.root, !usesOwn()));

  // How often the running summary updates by itself: off, a preset, or a duration of the person's own. "Actualizar resumen"
  // and the end of the meeting update it either way.
  const cadence = subRow("meetingsLiveSummary", "meetingsLiveSummaryNote");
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
      warningBox.set(seconds > 0 && seconds < 300 && settings.summary.engine.kind !== "unset");
    });
  }

  const instructions = row("pencil", "meetingsInstructions", "meetingsInstructionsNote");
  const editInstructions: HTMLButtonElement = action("pencil", "meetingsInstructionsEdit", () => summaryInstructions.open(editInstructions));
  instructions.root.append(editInstructions);
  renders.push(() => {
    editInstructions.disabled = !enabled;
  });

  // With a cloud engine, the text of the meeting goes to that provider. It opens only then, as a notice: it says where the
  // words of a meeting go, so it stands apart from the options.
  const cloud = collapse(h("div", { class: "meetings-cloud-notice" }, notice({ icon: "cloud", text: bind(h("span"), "meetingsCloudNote") })));
  renders.push(() => cloud.set(settings.format.engine.kind !== "unset" || settings.summary.engine.kind !== "unset"));

  // What happens when a plan has less left than the person's limit: nothing, the bell says it, or the plan is not used.
  const limit = row("gauge", "meetingsPlanLimit", "meetingsPlanLimitNote");
  const limitChoice = choice(limit.label, [["off", "meetingsLimitOff", "circle-off"], ["warn", "meetingsLimitWarn", "bell"], ["stop", "meetingsLimitStop", "octagon-pause"]] as const,
    () => settings.planLimit.action, action => change(current => ({ ...current, planLimit: { ...current.planLimit, action } })));
  const limitPercents = [10, 20, 30, 50] as const;
  const limitSelect = h("select");
  bind(limitSelect, "meetingsLimitPercent", "aria-label");
  limitSelect.addEventListener("change", () => change(current => ({ ...current, planLimit: { ...current.planLimit, percent: Number(limitSelect.value) } })));
  limit.root.append(h("span", { class: "meetings-end" }, h("span", { class: "group-by-control" }, limitSelect, icon("chevron-down")), limitChoice.root));
  renders.push(() => {
    // The saved percent shows even when it is not one of the offered ones.
    const offered = [...new Set([...limitPercents, settings.planLimit.percent])].sort((a, b) => a - b);
    const words = offered.map(percent => fill(t("meetingsLimitUnder"), { percent: `${percent}%` }));
    if ([...limitSelect.options].map(option => option.textContent).join("|") !== words.join("|")) {
      limitSelect.replaceChildren(...offered.map((percent, at) => h("option", { value: String(percent) }, words[at])));
    }
    if (document.activeElement !== limitSelect) limitSelect.value = String(settings.planLimit.percent);
    limitSelect.disabled = !enabled || settings.planLimit.action === "off";
  });

  /** A small heading inside a pane, for a group of its rows. */
  const subhead = (key: Message) => bind(h("h3", { class: "meetings-subhead" }), key);
  const connection = h("div", { class: "meetings-rows" });
  /** Reads what hubs currently share with this device. A remote device window never reads it. */
  async function readHubs(): Promise<void> {
    if (host.remote) return;
    try {
      hubs = await desktop.getHubShares();
      hubsKnown = true;
    } catch {
      return;
    }
    exit.refresh();
    for (const apply of renders) apply();
    banner.render();
  }
  if (!host.remote) {
    void desktop.onHubSharesChanged(() => void readHubs());
  }

  const exit = mountExit({
    translate: t, settings: () => settings, devices: () => devices, devicesKnown: () => devicesKnown,
    controllers: () => controllers, hubs: () => hubs, hubsKnown: () => hubsKnown, refreshHubs: readHubs,
    choose: output => change(current => ({ ...current, output })),
    openDevices: () => host.openDevices(),
    changed: () => {
      for (const apply of renders) apply();
      banner.render();
    },
    fail: error => host.fail(error),
  });

  // --- Whether the chosen engines can work -----------------------------------------------------------------------------

  /** The first enabled AI job whose chosen service cannot work right now, with its reason. */
  function engineProblemEntry(): { job: MeetingRole; reason: Message } | undefined {
    for (const job of ["format", "summary", "slides"] as const) {
      const reason = settings[roleFlag[job]] ? roleProblem(job, settings, state, servers) : undefined;
      if (reason) return { job, reason };
    }
    return undefined;
  }

  /** What keeps a chosen service from working, apart from a model: a plan whose sign-in ended, a provider that is gone. */
  function engineProblem(): Message | undefined {
    return engineProblemEntry()?.reason;
  }




  // --- Connection ----------------------------------------------------------------------------------------------------

  /** Each job that works, once. Resolves with the slowest answer. */
  async function testEngines(): Promise<number> {
    let slowest = 0;
    for (const role of workingRoles(settings)) slowest = Math.max(slowest, (await desktop.testMeetingEngine(role)).millis);
    return slowest;
  }

  {
    // Where everything that Meetings sends to the internet leaves: one button that names it and opens the window.
    const output = row("globe", "meetingsOutput", "meetingsOutputNote");
    const exitControl = exitButton(from => exit.open(from));
    output.root.append(exitControl.button);
    renders.push(() => {
      const problem = exit.problem();
      const via = exit.via();
      exitControl.set(exit.where(), problem !== undefined);
      exitControl.button.disabled = !enabled;
      if (output.note) setText(output.note, problem ?? (via === undefined ? t("meetingsOutputNote") : fill(t("meetingsExitNoteDevice"), { device: via })));
      output.note?.classList.toggle("meetings-important", problem !== undefined);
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
    renders.push(() => { testButton.disabled = !enabled || workingRoles(settings).length === 0; });
    connection.append(output.root, test.root);
  }

  // --- Privacy -------------------------------------------------------------------------------------------------------

  {
    const touch = row("fingerprint", "meetingsTouchId", "meetingsTouchIdNote", undefined, "label");
    const asks = toggle(touch.label, () => settings.requireTouchId, requireTouchId => void (async () => {
      // Turning it off while the meetings are locked would be a way around the question, so it is asked first.
      try {
        if (requireTouchId || await openVault(asks, "permVaultWhyOff")) change(current => ({ ...current, requireTouchId }));
      } finally {
        for (const apply of renders) apply();
      }
    })().catch(host.fail));
    touch.root.append(asks);
    touch.root.dataset.lockRow = "";
    const relock = row("lock", "meetingsRelock", "meetingsRelockNote");
    relock.root.classList.add("meetings-sub-row");
    relock.root.append(choice(relock.label, [["screenLock", "meetingsRelockScreenLock", "lock"], ["idle10", "meetingsRelockIdle", "clock"]] as const,
      () => settings.relock, value => change(current => ({ ...current, relock: value }))).root);
    const relockBox = h("div", { class: "collapse", inert: true }, h("div", {}, relock.root));
    renders.push(() => {
      relockBox.toggleAttribute("data-open", settings.requireTouchId);
      relockBox.inert = !settings.requireTouchId;
    });

    const recovery = row("key-round", "meetingsRecovery", "meetingsRecoveryNote");
    const create = action("plus", "meetingsRecoveryCreate", async () => {
      if (await openVault(create)) showPhrase(await desktop.createMeetingRecoveryPhrase(), create);
    });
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
    const lock = action("lock-keyhole", "libLockNow", () => library.lockNow());
    const vaultRow = row("lock-keyhole", "meetingVaultTitle", "meetingVaultNote", lock);
    renders.push(() => {
      // Without "Ask for Touch ID" there is nothing to lock: the meetings would open by themselves.
      setHidden(lock, !settings.requireTouchId);
      lock.disabled = !state || state.vault.locked || !!state.recording;
    });
    blocks.privacy.push(vaultRow.root, touch.root, relockBox, recovery.root, retention.root);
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
    profile: role => settings[role],
    usable,
    useProfiles: (profiles: Record<MeetingRole, MeetingProfile>) => change(current => ({ ...current, ...profiles })),
    zeroRetention: () => settings.openrouterZdr,
    setZeroRetention: on => change(current => ({ ...current, openrouterZdr: on })),
    ownStart: () => settings.ownServerStart,
    setOwnStart: on => change(current => ({ ...current, ownServerStart: on })),
    openPage: () => {
      // The page leads back to where it was opened from: the settings, or the library with its meeting.
      const from = tabs.selected();
      if (from !== "models") pageFrom = from === "settings" ? "settings" : "library";
      // Opened from elsewhere in the app (Home's table of jobs), Meetings comes to the front with the page.
      host.openMeetings?.();
      tabs.select("models");
      return modelsPanel;
    },
    closePage: () => {
      if (pageFrom === "library") {
        tabs.select("library");
        return;
      }
      settingsTabs.select("summaries");
      openSettings(true);
    },
    refreshUsage,
    connectClaude: from => jobs.claude(from, false),
    state: () => state,
    refresh: () => api.refresh(),
    servers: () => servers,
    reloadServers: async () => {
      servers = await desktop.getProviderServers().catch(() => servers);
      for (const apply of renders) apply();
    },
  });

  renders.push(() => picker.sync());

  // What Meetings does and with what: the one place where it is set, as a window and as the first block of this page.
  /** Where the page of the models was opened from, and leads back to. */
  let pageFrom: "settings" | "library" = "settings";
  /** The table of jobs opened by itself in this launch. */
  let greeted = false;
  /**
   * The first time Meetings shows, the table of jobs opens by itself, once: it says that Meetings prepares itself and
   * asks the one thing that waits for the person, who writes the summaries.
   */
  function greet(): void {
    if (greeted || !state || !enabled || supported !== true || settings.firstUseDone || body.closest("[hidden]") || tabs.selected() !== "library") return;
    greeted = true;
    change(current => ({ ...current, firstUseDone: true }));
    if (settings.summariesEnabled && !summariesChosen(settings)) jobs.open(status.chip, "summary");
  }
  const jobs = mountJobs({
    translate: t,
    language: () => host.language(),
    settings: () => settings,
    state: () => state,
    servers: () => servers,
    usable,
    enabled: () => enabled,
    change,
    useEngine(engine, from) {
      // A plan asks which of its models write, and with how much effort: they cost differently.
      if (engine.kind === "plan") return picker.openModels(engine.plan);
      if (engine.kind !== "provider") {
        chooseEngine("format", engine);
        chooseEngine("summary", engine);
        return;
      }
      const server = servers.find(item => item.id === engine.server);
      const format = rememberedModel(engine.server, "format");
      const summary = rememberedModel(engine.server, "summary");
      if (format && summary) {
        chooseEngine("format", picker.engineWith("format", engine.server, format));
        chooseEngine("summary", picker.engineWith("summary", engine.server, summary));
      } else if (server) picker.openServer(from, "summary", server);
    },
    signIn: (from, plan) => picker.openSignIn(from, plan),
    useClaude: (model, asked) => {
      const engine = settings.summary.engine;
      chooseEngine("summary", { kind: "plan", plan: "claude", model: model ?? (engine.kind === "plan" && engine.plan === "claude" ? engine.model : undefined) });
      if (asked && !settings.summariesEnabled) change(current => ({ ...current, summariesEnabled: true }));
    },
    checkClaude,
    chooseModels: (_from, plan) => picker.openModels(plan),
    chooseRole: role => picker.openModels(undefined, role),
    addProvider: (from, template) => picker.openAdd(from, "summary", template),
    engineProblem,
    refresh: () => api.refresh(),
    refreshIcons: host.refreshIcons,
    fail: error => host.fail(error),
  });
  renders.push(jobs.render);

  // --- The settings --------------------------------------------------------------------------------------------------
  // A tab bar over one pane of glass for each part, so nothing is looked for in one long list: what Meetings does and
  // with what, the languages and the voice, the meeting itself, the summaries and who writes them, and the privacy.
  // Each pane scrolls inside itself.

  // The layout is the one of Settings: tabs of words alone, the full width, and as many columns of groups as fit (one in a narrow window),
  // each group a heading over its rows.
  const pane = (...children: (HTMLElement | false)[]) => h("div", { class: "meetings-pane" }, h("div", { class: "meetings-panel meetings-page" }, ...children.filter(Boolean) as HTMLElement[]));
  const part = (key: Message, ...children: HTMLElement[]) => h("section", { class: "meetings-block" }, subhead(key), h("div", { class: "meetings-rows" }, ...children));
  const wide = (...children: HTMLElement[]) => h("div", { class: "meetings-block meetings-block-wide" }, ...children);
  const [spokenRow, pairRow, myVoiceRow, glossaryRow, knownRow] = blocks.voice;
  const [startRow, demoRow, namesRow] = blocks.during;
  const [vaultLine, touchRow, relockRow, recoveryRow, ...keptRows] = blocks.privacy;
  const settingsTabs = tabset({
    id: "meetings-settings", label: t("meetingsSettingsTabs"), labelKey: "meetingsSettingsTabs", translate: t, className: "settings-tabs",
    tabs: [
      { id: "voice", title: "meetingsTabVoice", panel: pane(
        part("meetingsGroupLanguages", spokenRow, pairRow, glossaryRow),
        part("meetingsGroupVoices", myVoiceRow, knownRow)) },
      { id: "during", title: "meetingsTabDuring", panel: pane(
        part("meetingsGroupStart", startRow, namesRow),
        part("meetingsGroupFloating", demoRow)) },
      { id: "summaries", title: "meetingsTabSummaries", panel: pane(
        part("meetingsSectionEngines", cloud.root, engines),
        part("meetingsSectionJobs", formatTask.root, summaryTask.root, slidesTask.root, ownStart.root, autoOrganize.root),
        part("meetingsSectionWriting", ...blocks.after, instructions.root, liveFormat.root, cadence.root, customBox.root, warningBox.root),
        part("meetingsSectionModels", limit.root),
        part("meetingsAdvancedConnection", connection),
        wide(jobs.advancedBlock)) },
      { id: "privacy", title: "meetingsBlockPrivacy", panel: pane(
        part("meetingsGroupProtection", vaultLine, touchRow, relockRow, recoveryRow),
        part("meetingsGroupKept", ...keptRows)) },
    ],
    onSelect: id => {
      if (id !== "summaries") return;
      refreshUsage();
      void checkClaude().catch(() => {});
    },
  });

  // While a meeting runs, "En curso" in the library shows the live view. A window that controls another device never
  // shows it: the live text belongs to the person at the device.
  const live = mountLiveView({
    translate: t,
    language: host.language,
    refreshIcons: host.refreshIcons,
    recordingChanged: () => void api.refresh().catch(() => {}),
    fail: error => host.fail(error),
    back: () => leaveLive(),
    openJobs: from => jobs.open(from, "summary"),
    engineUnset: () => engineUnset(),
    previewRecording: async () => {
      const recording = (await desktop.getMeetingsState()).recording;
      if (!recording) return null;
      const doc = await desktop.getMeeting(recording.id).catch(() => undefined);
      return { ...recording, title: doc && !doc.titleAuto ? doc.title : null, titleSuggested: doc?.titleSuggested };
    },
    notesChanged: () => {
      pages.drawRecovery();
      if (tabs.selected() === "finish") void pages.updateFinish();
    },
    headline: words => { liveWords = words; drawHeader(); },
  });
  const draftWords = { title: "docTitle", folder: "docFolder", kind: "docKind", people: "docPeople", tags: "docTags", tasks: "libTasks", notes: "docNotes", summaryDoc: "docSummary" } as const;
  const drafts = createDocumentDrafts({
    read: id => desktop.getMeeting(id), write: (id, change) => desktop.updateMeeting(id, change),
    label: field => t(draftWords[field]), changed: () => pages.drawRecovery(), fail: error => host.fail(error),
  });
  const library = mountLibrary({
    translate: t, language: host.language, refreshIcons: host.refreshIcons, fail: error => host.fail(error), remote: host.remote,
    settings: () => settings, change, live, drafts, record: () => record.click(),
    beforeLock: () => pages.prepareNotesForLock(), onLocked: byPerson => pages.clearPrivatePages(byPerson),
    vaultChanged: () => void api.refresh().catch(() => {}),
    summaries: host.remote ? undefined : { chosen: () => !state || summariesChosen(settings), choose: from => jobs.open(from, "summary") },
  });
  renders.push(() => library.settingsChanged());
  // The page reads as the Settings view does: its title, the tabs under it, the same gutter at both sides.
  const settingsTitle = bind(h("h2", { class: "meetings-settings-title", tabindex: "-1" }), "meetingsSettingsOpen");
  const settingsPanel = h("div", { class: "meetings-settings", id: "meetings-settings-page" }, settingsTitle, settingsTabs.bar, settingsTabs.panels);
  /** The page of the AI models, a step below the settings: the picker draws it (`meetings-engine.ts`). */
  const modelsPanel = h("div", { class: "meetings-models-host", id: "meetings-models-page" });
  // The settings belong to the person at this device, so a window that controls another one has no tab for them.
  setHidden(settingsPanel, host.remote);
  let stopInProgress = false;
  /** Nobody writes the summaries yet: a recording goes on, and its summary waits. */
  const engineUnset = () => !host.remote && !!state && settings.summariesEnabled && !summariesChosen(settings);
  const prep = mountPreparation({
    translate: t,
    state: () => state,
    refresh: () => api.refresh(),
    sources: () => desktop.getMeetingSources(),
    needs: () => needs(settings, state?.models),
    start: startRecording,
    notes: startNotes,
    test: async from => { await myVoice.open(from, "test"); },
    language: () => host.language(),
    fail: host.fail,
    engineUnset,
    openJobs: from => jobs.open(from, "summary"),
  });
  renders.push(prep.render);

  const pages = mountMeetingPages({
    translate: t,
    bind,
    live,
    drafts,
    fail: host.fail,
    language: () => host.language(),
    refreshIcons: host.refreshIcons,
    selectedTab: () => tabs.selected(),
    selectTab: id => tabs.select(id),
    focusPage,
    openMeeting: (id, tab) => api.open(id, undefined, tab),
    showLibrary: () => api.showLibrary(),
    lockNow: discardDrafts => library.lockNow(discardDrafts),
  });

  const tabs = tabset({
    id: "meetings", label: t("meetings"), labelKey: "meetings", translate: t, natural: true,
    tabs: [
      { id: "library", title: "meetingsTabLibrary", panel: library.root, icon: "calendar-days" },
      { id: "settings", title: "meetingsTabSettings", panel: settingsPanel, icon: "settings" },
      ...(!host.remote ? [
        { id: "models", title: "meetingsModelsPage", panel: modelsPanel },
        { id: "finish", title: "meetingFinishBreadcrumb", panel: pages.finishPanel },
        { id: "notes", title: "meetingPrepNotes", panel: pages.notesPanel },
        { id: "recover-notes", title: "meetingNotesRecover", panel: pages.recoveryPanel },
      ] as const : []),
    ],
    onSelect: id => {
      if (id !== "models") picker.leavePage();
      drawHeader();
      pages.onTabSelect(id);
    },
  });
  // Keep recording independent of the controls for automatic detection and Quick start.
  const actions = record.closest<HTMLElement>(".module-actions")!;
  const header = actions.parentElement!;
  const recordText = record.querySelector<HTMLElement>("[data-text]")!;
  const recordTip = record.closest<HTMLElement>("[data-tip-text]")!;
  const heading = header.querySelector<HTMLElement>(".module-heading")!;
  const title = heading.querySelector("h1")!;
  const description = header.querySelector<HTMLElement>(".module-description")!;
  const gearIcon = iconButton({
    icon: "sliders-horizontal", label: t("meetingsSettingsOpen"), class: "meetings-gear",
    attributes: { "aria-controls": settingsPanel.id },
  });
  const { button: gear, root: gearTip } = gearIcon;
  // The one control of the header that a document keeps (`layout.css`).
  gearTip.classList.add("meetings-gear-tip");
  /** Explains the microphone and asks for it, or opens System Settings when macOS no longer asks. */
  function allowMicrophone(from: HTMLElement): void {
    void (async () => {
      try {
        if (state?.microphone === "denied") await desktop.openMeetingPrivacySettings("microphone");
        else if (await askKnown("microphone", t, from)) await desktop.askMeetingMicrophone();
        await api.refresh();
      } catch (error) {
        host.fail(error);
      }
    })();
  }
  // The status of Meetings sits before Grabar: what it prepares, or what waits, and the one place of the downloads.
  const status = mountStatus({
    translate: t, settings: () => settings, state: () => state, engineProblem,
    summariesBy: () => {
      if (!settings.summariesEnabled) return undefined;
      const engine = settings.summary.engine;
      return engine.kind === "unset" ? undefined : engine.kind === "plan" ? planName(engine.plan, t)
        : servers.find(server => server.id === engine.server)?.name;
    },
    // The status says what waits, so it opens on the offending job (or summaries when unchosen).
    open: from => jobs.open(from, engineProblemEntry()?.job ?? (settings.summariesEnabled && !summariesChosen(settings) ? "summary" : undefined)),
    // Anything missing shows in the strip of the library, which says it in full: the header keeps its status for when nothing is.
    stripShown: () => banner.wanted(),
  });
  renders.push(status.render);
  // The same readiness, said in plain words at the top of the library: what downloads, that recording works, and the one choice that waits.
  const banner = mountBanner({
    translate: t, language: host.language, settings: () => settings, state: () => state, engineProblem,
    exitProblem: () => exit.problem(),
    useHere: () => change(current => ({ ...current, output: { kind: "direct" } })),
    shown: () => enabled && supported === true && !host.remote,
    chooseSummaries: from => jobs.pick(from),
    connectClaude: from => jobs.claude(from),
    closed: () => {
      for (const apply of renders) apply();
    },
    allowMicrophone,
    openJobs: from => jobs.open(from),
    refresh: () => api.refresh(),
    fail: error => host.fail(error),
  });
  renders.push(banner.render);
  // Once the line about the summaries is closed, Meetings in the sidebar keeps a quiet dot while nobody writes them, and a
  // press on it opens the list of who writes them over the library. Nothing else asks.
  const sidebarEntries = [...document.querySelectorAll<HTMLButtonElement>('.sidebar [data-view="meetings"]')];
  const attention = () => !host.remote && enabled && supported === true && !!state && settings.summariesEnabled && !summariesChosen(settings) && engineNoticeClosed();
  const attentionWords = sidebarEntries.map(entry => {
    const words = h("span", { class: "visually-hidden" });
    entry.append(words);
    entry.addEventListener("click", () => {
      if (attention()) window.setTimeout(() => jobs.pick(entry), 0);
    });
    return words;
  });
  renders.push(() => {
    const on = attention();
    for (const entry of sidebarEntries) entry.toggleAttribute("data-attention", on);
    for (const words of attentionWords) setText(words, on ? t("navEngineMissing") : "");
  });
  library.banner.append(banner.root);
  const statusSlot = h("span", { class: "meetings-status-slot" }, status.root);
  const help = heading.querySelector<HTMLElement>(".module-help")!;
  const backIcon = iconButton({ icon: "chevron-left", label: t("meetingsSettingsBack"), attributes: { tabindex: "-1" } });
  const { button: backButton, root: back } = backIcon;
  back.classList.add("view-back");
  title.before(back);

  // Detecting meetings and Quick start are the tool's own controls (`toolPills`), under the title of the library as
  // every tool's are under its title. The header itself sits in the title bar.
  const controls = header.querySelector<HTMLElement>(".tool-pills")!;
  // Beside them, how much is left of the plan that writes the summaries: what the person pays with stays in sight.
  const meter = mountPlanMeter({
    translate: t, language: host.language,
    plans: () => {
      // The plan of the summaries first, then the one of the live text when it is another.
      const used: MeetingPlan[] = [];
      for (const role of ["summary", "format"] as const) {
        const engine = settings[role].engine;
        if (engine.kind === "plan" && state?.plans[engine.plan].signedIn && !used.includes(engine.plan)) used.push(engine.plan);
      }
      return used.map(plan => {
        const usage = state!.plans[plan].usage;
        // Claude Code never says what is left: its model says it is the one that writes.
        const model = plan === "claude" ? modelName(modelInUse("summary", settings.summary.engine, state?.suggested)) : undefined;
        return { plan, name: planName(plan, t), usage, low: isLow(usage, settings.planLimit), model };
      });
    },
    jobs: () => [formatTask.said(), summaryTask.said(), slidesTask.said()],
    icon: name => icon(name),
    glyph: plan => anyIcon(planGlyph[plan]),
    open: () => api.showSummaries(),
  });
  renders.push(meter.render);
  // Before the Record button, so the order of the keyboard is the order of the line.
  const exitPill = exitIndicator(from => exit.open(from));
  hideNow(exitPill.root, host.remote);
  renders.push(() => {
    exitPill.set(exit.indicator());
    exitPill.button.disabled = !enabled;
  });
  const headingActions = library.root.querySelector(".lib-heading-actions")!;
  headingActions.before(h("div", { class: "meetings-heading-tools" }, controls));
  headingActions.prepend(exitPill.root);
  // The plan meter sits at the end of the line of the tabs, where there is room, so the title line stays one line.
  library.root.querySelector(".lib-table-tools")!.append(meter.root);
  actions.prepend(statusSlot);
  actions.append(gearTip);
  track(() => gearIcon.setLabel(t("meetingsSettingsOpen")));

  /** While a recording shows, the title is the meeting's and the line under it says what it listens to; the capsule sits on the title line. */
  let liveWords: { title: string; source: string } | null = null;
  const titleKey = title.dataset.text as Message;
  let headerLayout = "";
  let focusGear = false;
  function drawHeader(): void {
    const page = tabs.selected();
    const settingsOpen = page === "settings";
    const ending = page === "finish";
    const scratch = page === "notes";
    const recoveringNotes = page === "recover-notes";
    const choosingModels = page === "models";
    const subpage = ending || scratch || recoveringNotes || choosingModels;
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
    fadeText(title, choosingModels ? t("meetingsModelsPage") : ending ? t("meetingFinishBreadcrumb") : scratch ? t("meetingPrepNotes") : recoveringNotes ? t("meetingNotesRecover") : recording ? liveWords!.title : t(titleKey));
    fadeText(description, subpage ? "" : recording ? liveWords!.source : t(settingsOpen ? "meetingsSettingsDescription" : "meetingsDescription"));
    const canGoBack = !host.remote && (settingsOpen || subpage);
    backIcon.setLabel(t(choosingModels ? "meetingsModelsBack" : "meetingsSettingsBack"));
    // A device that cannot run Meetings has nothing to prepare, set or record: only the reason shows.
    const usable = supported !== false;
    // The library has its own Record button. This one stands in only where that page does not: the unlock screen of a vault that exists (a vault not made yet reads as locked too, but its library shows).
    const showRecord = usable && !host.remote && (settingsOpen || (libraryTools && !!((state?.vault.exists && state.vault.locked) || state?.recording)));
    const button = showRecord ? (state?.recording ? "stop" : "record") : "none";
    const next = [libraryTools, canGoBack, button, usable].join(" ");
    if (next === headerLayout) return;
    headerLayout = next;
    // The controls share one row. Change its width and hit targets only while the whole row is faded.
    header.inert = true;
    fadeThrough(header, () => {
      hideNow(help, !libraryTools);
      hideNow(gearTip, !libraryTools || host.remote || !usable);
      hideNow(statusSlot, !libraryTools || host.remote || !usable);
      hideNow(controls, !libraryTools || !usable);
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
    if (open && supported === false) return;
    focusGear = !open;
    tabs.select(open ? "settings" : "library");
    if (open) {
      refreshUsage();
      // The library opens and locks the vault by itself, so what the settings say of it may be old.
      void api.refresh().catch(host.fail);
      focusPage(settingsTitle, "settings");
    }
  }
  gear.addEventListener("click", () => openSettings(true));
  // The settings are a place visited from the library: leaving Meetings leaves them, so coming back shows the library.
  const meetingsView = record.closest<HTMLElement>("[data-module-view]");
  // Nothing says that a paired device went away or came back, so while the way out through one is in view it is read again.
  const watchExit = repeatWhile(() => !host.remote && settings.output.kind === "device" && !document.hidden && !body.closest("[hidden]"), EXIT_LOOK_MS, () => {
    void desktop.getDevices().then(keepDevices, () => {}).then(() => {
      exit.refresh(true);
      for (const apply of renders) apply();
      banner.render();
    });
  });
  renders.push(watchExit);
  document.addEventListener("visibilitychange", watchExit);
  if (meetingsView) {
    new MutationObserver(() => {
      watchExit();
      if (!meetingsView.hidden) return;
      if (tabs.selected() === "settings") tabs.select("library");
    }).observe(meetingsView, { attributes: true, attributeFilter: ["hidden"] });
  }
  backButton.addEventListener("click", () => {
    if (tabs.selected() === "models") picker.closePage();
    else if (tabs.selected() === "settings") openSettings(false);
    else if (tabs.selected() !== "library") api.showLibrary();
  });
  // Escape leads back, unless a window, a list, or a field uses it first (they stop it or hold the focus).
  document.addEventListener("keydown", event => {
    if (event.key !== "Escape" || event.defaultPrevented || tabs.selected() === "library" || body.closest("[hidden]")) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, select, [contenteditable], [role=listbox], [role=menu]")) return;
    if (tabs.selected() === "models") picker.closePage();
    else if (tabs.selected() === "settings") openSettings(false);
    else api.showLibrary();
  });
  drawHeader();
  document.querySelector("[data-meetings-settings]")?.addEventListener("click", () => openSettings(true));



  const unsupportedReason = h("p", { class: "setting-note" });
  // A system that cannot record is no fault to warn about: it says where meetings are recorded, and leads to what works here.
  const records = desktop.system.can.meetings;
  const unsupportedBox = emptyState({
    icon: records ? "triangle-alert" : "audio-lines", title: bind(h("h2"), "meetingsNotSupported"), text: unsupportedReason,
    action: records ? undefined : actionButton({ icon: "book-open", label: bind(h("span"), "meetingsWhatWorks"), attributes: { "data-help-article": "platforms" } }),
    class: "meetings-state", attributes: { hidden: true },
  });
  // A vault that opened read-only after damage says so, and that nothing was deleted.
  const damagedNote = notice({ text: bind(h("span"), "vaultReadOnly") });
  const damagedBox = h("div", { class: "collapse", inert: true }, h("div", {}, damagedNote));
  renders.push(() => {
    const open = state?.vault.damaged === true;
    damagedBox.toggleAttribute("data-open", open);
    damagedBox.inert = !open;
  });
  // What the vault or the summaries still need is said in the column of the library, the pane it concerns, and in the settings of the engines.
  library.notices.append(damagedBox, pages.recoveryNotice.root);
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
      pages.showFinish(before);
    }
    drawHeader();
    if (state) void library.state(state);
  }

  /**
   * Opens the vault before an action that keeps something in it (a recording, the voice of the person), so the action
   * never ends in "locked". What the system asks (Touch ID or the password) is explained first. False when the person
   * declines. A vault that does not exist yet reads as locked: it is made here with no question, because an empty vault
   * holds nothing to protect, and a vault without "Require Touch ID" opens without one too. The state is read now: the
   * screen may have locked since the last read.
   */
  async function openVault(from: HTMLElement, why: Message = "permVaultWhy"): Promise<boolean> {
    const { vault } = await desktop.getMeetingsState();
    if (!vault.locked) return true;
    if (vault.exists && settings.requireTouchId) {
      const go = await askPermission({
        from, glyph: "fingerprint", title: t("permVaultTitle"), why: t(why),
        // The line about where to stop the question is for who is not stopping it now.
        next: t(why === "permVaultWhyOff" ? (vault.biometrics ? "libLockedBody" : "libLockedBodyPassword") : vault.biometrics ? "permVaultNextTouch" : "permVaultNextPassword"), action: t("permissionRequest"),
      });
      if (!go) return false;
    }
    await desktop.unlockMeetings();
    void api.refresh().catch(() => {});
    return true;
  }

  // The library follows the lock while it shows. Behind it (the settings, the notes, the end of a meeting) this does, so
  // no page keeps what the vault holds after it locks, and every row says how it stands.
  if (!host.remote) window.setInterval(() => {
    if (!state || tabs.selected() === "library" || document.hidden || body.offsetParent === null) return;
    const known = state.vault.locked;
    void desktop.getMeetingsState().then(now => { if (now.vault.locked !== known) return api.refresh(); }).catch(() => {});
  }, VAULT_LOOK_MS);

  /** Gives the keyboard to the title of a page that opens, unless the person already went to a field of it: what they type would be lost. */
  function focusPage(element: HTMLElement, page: string): void {
    window.setTimeout(() => {
      if (tabs.selected() !== page || element.closest('[role="tabpanel"]')?.contains(document.activeElement)) return;
      element.focus({ preventScroll: true });
    }, durations.fadeOut + 20);
  }

  /** Record was pressed, here, in Inicio or in the menu of the menu bar: it starts, or asks what it cannot know. */
  async function prepare(): Promise<void> {
    if (host.remote || supported === false || state?.recording || preparing) return;
    markPreparing(true);
    try {
      await prep.open(record);
    } finally {
      markPreparing(false);
    }
  }

  /** From the press on Record until the live view shows (or the window asks, or it fails): every Record button says so and waits. */
  let preparing = false;
  function markPreparing(on: boolean): void {
    preparing = on;
    for (const button of document.querySelectorAll<HTMLButtonElement>("[data-meetings-record], .lib-record, #home-record button, button#home-record")) {
      const word = button.querySelector<HTMLElement>(":scope > span:not(.busy-ring)");
      setOpening(button, on);
      button.disabled = on || (button === record && (!enabled || supported === false));
      if (!word) continue;
      if (on) {
        word.dataset.before = word.textContent ?? "";
        word.textContent = t("meetingsPreparing");
      } else if (word.dataset.before !== undefined) {
        word.textContent = word.dataset.before;
        delete word.dataset.before;
      }
    }
  }


  async function startRecording(source: string, watched: boolean, from: HTMLElement): Promise<void> {
    if (!state || !(await openVault(from))) return;
    // macOS tells an app nothing about the permission for system audio, and asks for it on the first recording that listens
    // to the device. So the first one says what for before it starts, and the warning of a silent meeting is the way back.
    if (desktop.showsPermissions && source !== "microphone" && !wasExplained("systemAudio")) {
      if (!(await askKnown("systemAudio", t, from))) return;
      rememberExplained("systemAudio");
    }
    // Shared slides and voice names follow the settings; the system asks for the screen only once they read a window. Where it
    // lets the person choose the window for each recording, the first one says what for.
    if (watched && (settings.sharedScreens || settings.proposeNames) && !(desktop.showsPermissions ? state.screenRecording : wasExplained("screenRecording"))) {
      if (!(await askKnown("screenRecording", t, from))) return;
      rememberExplained("screenRecording");
    }
    if (!settings.firstUseDone) change(current => ({ ...current, firstUseDone: true }));
    await host.saveBeforeRecording?.();
    try {
      await desktop.startMeetingRecording(source);
      pages.flushNotes();
    } catch (error) {
      if (error === "meetingSourceUnavailable") await prep.open(record);
      throw error;
    }
    await api.refresh();
  }

  async function startNotes(from: HTMLElement): Promise<void> {
    if (!state || !(await openVault(from))) return;
    await pages.openNotes();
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
    if (prep.isOpen()) void api.refresh().catch(host.fail);
  });
  live.stop.addEventListener("click", () => void stopRecording().catch(host.fail));
  void desktop.onMeetingRecordRequested(() => {
    host.openMeetings?.();
    void prepare().catch(host.fail);
  }).catch(host.fail);

  // --- What the view shows -------------------------------------------------------------------------------------------

  function showSupport(): void {
    const unsupported = supported === false;
    // Nothing of Meetings stays open on a device that cannot run it: its settings and its windows go.
    if (unsupported && tabs.selected() !== "library") tabs.select("library");
    drawHeader();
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
      greet();
      record.disabled = !available || supports === false || preparing;
      setAttribute(record, "aria-disabled", String(record.disabled));
      if (changed) showSupport();
    },
    /** Sets every word again after a change of language. */
    retranslate(): void {
      retranslate();
      pages.retranslateOrganize();
      showRecording();
      tabs.retranslate();
      settingsTabs.retranslate();
      library.retranslate();
      knownVoices.retranslate();
      myVoice.retranslate();
      glossary.retranslate();
      picker.retranslate();
      jobs.retranslate();
      status.retranslate();
      banner.retranslate();
      exit.retranslate();
      prep.retranslate();
      if (tabs.selected() === "finish") void pages.updateFinish();
      pages.drawRecovery();
      for (const apply of renders) apply();
      showSupport();
    },
    /** Leaves the settings for the library, where Grabar is: the place a notification of Meetings leads to. */
    showLibrary(): void {
      tabs.select("library");
      library.showLibrary();
    },
    /** Opens the table of jobs, where the downloads run, from a link such as the bell's. */
    showDownloads(): void {
      if (supported === false) return;
      if (tabs.selected() !== "library") tabs.select("library");
      jobs.open(status.root);
    },
    /** Opens the settings on the summaries: who writes them, with which model, and what happens when a plan has little left. */
    showSummaries(): void {
      if (host.remote || supported === false) return;
      tabs.select("settings");
      settingsTabs.select("summaries");
      refreshUsage();
      window.setTimeout(() => spotlight(limit.root), 320);
    },
    /** Opens the settings on Privacy, from the notification that says that Meetings no longer asks to open. */
    showPrivacy(): void {
      if (host.remote || supported === false) return;
      tabs.select("settings");
      settingsTabs.select("privacy");
      window.setTimeout(() => {
        const row = blocks.privacy.find(block => "lockRow" in block.dataset);
        if (row) spotlight(row);
      }, 320);
    },
    /** Opens the page of the models on a job, from a notification that says its model changed. */
    showModels(role: MeetingRole): void {
      if (host.remote || supported === false) return;
      picker.openModels(undefined, role);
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
      const [nextState, nextVoices, overview, nextHubs, nextServers, nextAccessibility] = await Promise.all([
        desktop.getMeetingsState().then(current => {
          if (current.vault.locked) {
            pages.clearPrivatePages();
            knownVoices.close();
          } else void live.releaseNotes().then(() => drafts.release());
          return current;
        }),
        desktop.listMeetingVoices().catch(() => []),
        desktop.getDevices().catch(() => undefined),
        desktop.getHubShares().catch(() => undefined),
        desktop.getProviderServers().catch(() => servers),
        desktop.getActivityAccessibility().catch(() => accessibility),
      ]);
      state = nextState;
      if (templates.length === 0) templates = await desktop.getProviderTemplates().catch(() => []);
      accessibility = nextAccessibility;
      servers = nextServers;
      voices = nextVoices.length;
      // A read that failed keeps the list it had, so a chosen device is never said to be gone for it.
      if (overview) keepDevices(overview);
      if (nextHubs) {
        hubs = nextHubs;
        hubsKnown = true;
      }
      exit.refresh();
      for (const apply of renders) apply();
      showSupport();
      showRecording();
      picker.update();
      refreshUsage();
      greet();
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
