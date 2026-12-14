import { desktop, type MeetingEngine, type MeetingModelKind, type MeetingPlan, type MeetingsSettings, type MeetingsState, type ProviderServerState } from "../bridge/desktop";
import { formatBytes } from "../bridge/files";
import type { Message } from "../i18n/messages";
import { anyIcon } from "../ui/cards";
import { fill, h, labels, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { actionButton, choiceCard, iconButton, selectField, settingRow, switchControl } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { needs, profileOf, progressOf, type Profile } from "./meeting-readiness";
import { planGlyph } from "./meetings-engine";

type Host = {
  translate(key: Message): string;
  language(): string;
  settings(): MeetingsSettings;
  state(): MeetingsState | undefined;
  servers(): ProviderServerState[];
  /** A server that a summary can use: it has its key, or needs none. */
  usable(server: ProviderServerState): boolean;
  change(apply: (current: MeetingsSettings) => MeetingsSettings): void;
  /** Uses an engine for the formatting and the summary. A server used for the first time asks its model in its window. */
  useEngine(engine: MeetingEngine | { kind: "provider"; server: string }, from: HTMLElement): void;
  signIn(from: HTMLElement, plan: MeetingPlan): void;
  addProvider(from: HTMLElement): void;
  refresh(): Promise<void>;
  refreshIcons(): void;
  enabled(): boolean;
  fail(error: unknown): void;
};

/**
 * Where the meetings are processed: one question, three answers in the words of what the person gets and what it costs,
 * each naming under a line the models it uses and how much it downloads. Under them the languages and the two extras,
 * with their defaults already set, and one Prepare that starts every download in the background. It changes the settings
 * at once, so it opens again from the settings (Change) and from the status of the library (Choose).
 */
export function mountSetup(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  const shell = document.getElementById("meetings-setup-window")!;
  const body = document.getElementById("meetings-setup-body")!;
  const size = (bytes: number) => formatBytes(bytes, host.language());
  const settings = () => host.settings();
  const models = () => host.state()?.models;
  /** ChatGPT was chosen before its sign-in: once signed in, it becomes the engine. */
  let wantPlan = false;

  const close = iconButton({ icon: "x", label: t("close"), tip: false, attributes: { id: "meetings-setup-close", "data-label": "close" } }).button;
  const eyebrow = bind(h("span", { class: "meetings-setup-eyebrow" }), "setupEyebrow");
  const heading = bind(h("h2", { class: "meetings-setup-title", id: "meetings-setup-name", tabindex: "-1" }), "setupWhereTitle");
  const lead = bind(h("p", { class: "meetings-setup-lead" }), "setupWhereLead");

  /** What a choice would use and download: the speech models and the voices always, the local model for this device. */
  function choiceNeeds(profile: Profile) {
    // Any engine that runs elsewhere needs the same here: the speech models and the voices.
    const engine: MeetingEngine = profile === "local" ? { kind: "local" } : { kind: "plan", plan: "chatgpt" };
    return needs({ ...settings(), summary: { ...settings().summary, engine }, format: { ...settings().format, engine } }, models())
      .filter(need => need.kind !== "screens" && need.kind !== "embedding");
  }

  /** A card's foot: the model that turns the voice into text and the one that summarizes, under a line, then its state. */
  function footLines() {
    const speech = h("span");
    const summary = h("span");
    const state = h("span", { class: "meetings-setup-card-state" });
    const extra = h("span", { class: "meetings-setup-card-extra" });
    return { root: h("span", { class: "meetings-setup-card-models" }, speech, summary, state, extra), speech, summary, state, extra };
  }
  const sizeTag = () => ({ label: h("span"), icon: "download", tone: "download" as const });

  const localFoot = footLines();
  const localSize = sizeTag();
  const localCard = choiceCard({
    icon: "hard-drive", title: bind(h("span"), "profileLocal"), note: bind(h("span"), "setupLocalWhy"),
    tags: [{ label: bind(h("span"), "setupTagOffline"), icon: "cloud", tone: "good" }, localSize], foot: localFoot.root,
  });
  localCard.root.addEventListener("click", () => { wantPlan = false; host.useEngine({ kind: "local" }, localCard.root); });

  const planFoot = footLines();
  const planSize = sizeTag();
  const signIn = actionButton({ icon: "log-in", label: bind(h("span"), "meetingsPlanSignIn") });
  signIn.addEventListener("click", () => { wantPlan = true; host.signIn(signIn, "chatgpt"); });
  planFoot.extra.append(signIn);
  const planCard = choiceCard({
    icon: anyIcon(planGlyph.chatgpt), title: bind(h("span"), "profileChatgpt"), note: bind(h("span"), "setupPlanWhy"),
    tags: [{ label: bind(h("span"), "setupTagRecommended"), icon: "star" }, planSize], foot: planFoot.root,
  });
  planCard.root.addEventListener("click", () => {
    if (host.state()?.plans.chatgpt.signedIn) {
      wantPlan = false;
      host.useEngine({ kind: "plan", plan: "chatgpt" }, planCard.root);
    } else {
      wantPlan = true;
      host.signIn(planCard.root, "chatgpt");
    }
  });

  const keyFoot = footLines();
  const keySize = sizeTag();
  const serverMenu = selectField({ attributes: { "aria-label": t("setupProviderPick") } });
  serverMenu.addEventListener("change", () => host.useEngine({ kind: "provider", server: serverMenu.value }, serverMenu));
  const addKey = actionButton({ icon: "plus", label: bind(h("span"), "setupProviderAdd") });
  addKey.addEventListener("click", () => { wantPlan = false; host.addProvider(addKey); });
  keyFoot.extra.append(serverMenu, addKey);
  const keyCard = choiceCard({
    icon: "key-round", title: bind(h("span"), "profileKey"), note: bind(h("span"), "setupKeyWhy"),
    tags: [{ label: bind(h("span"), "setupTagPays"), icon: "receipt" }, keySize], foot: keyFoot.root,
  });
  keyCard.root.addEventListener("click", () => {
    wantPlan = false;
    const usable = host.servers().filter(host.usable);
    if (usable.length) host.useEngine({ kind: "provider", server: usable[0].id }, keyCard.root);
    else host.addProvider(keyCard.root);
  });

  // The languages and the extras: set already, in sight, so the person changes them only if they want.
  const languages = selectField({ attributes: { "aria-label": t("meetingsSpokenLanguage") } });
  languages.addEventListener("change", () => host.change(current => ({ ...current, spokenLanguage: languages.value as MeetingsSettings["spokenLanguage"] })));
  const languagesRow = settingRow({
    icon: "languages", label: bind(h("span"), "meetingsSpokenLanguage"), note: bind(h("span", { class: "setting-note" }), "setupLanguagesNote"),
    control: languages, class: "meetings-row meetings-setup-row",
  });
  function extra(glyph: string, title: Message, note: Message, kind: MeetingModelKind, read: () => boolean, write: (on: boolean) => void) {
    const control = switchControl({ attributes: { "aria-label": t(title) } });
    control.input.addEventListener("change", () => write(control.input.checked));
    const words = h("span", { class: "setting-note" });
    const root = settingRow({ icon: glyph, label: bind(h("span"), title), note: words, control: control.root, class: "meetings-row meetings-setup-row" });
    return {
      root,
      draw(): void {
        const model = models()?.[kind];
        control.input.checked = read();
        control.input.disabled = !host.enabled();
        setText(words, fill(t(note), { model: model?.name ?? "", size: size(model?.bytes ?? 0) }));
      },
    };
  }
  const screens = extra("monitor", "setupSlides", "setupSlidesNote", "screens", () => settings().sharedScreens,
    sharedScreens => host.change(current => ({ ...current, sharedScreens, firstUseDone: true })));
  // Search by topic has no setting: its model is the switch. Off pauses a download that runs; once here it stays, and
  // Space in the settings deletes it.
  const search = extra("search", "needSearch", "setupSearchModelNote", "embedding", () => (models()?.embedding.status ?? "missing") !== "missing"
    && models()?.embedding.status !== "paused", on => {
    const run = on ? desktop.downloadMeetingModel("embedding") : desktop.pauseMeetingModel("embedding");
    void run.then(() => host.refresh()).catch(host.fail);
  });

  const footNote = h("p", { class: "setting-note meetings-setup-foot-note" });
  const prepareWords = h("span");
  const prepare = actionButton({ tone: "primary", icon: "download", label: prepareWords });
  prepare.addEventListener("click", () => {
    const missing = needs(settings(), models()).filter(need => need.model.status === "missing" || need.model.status === "paused");
    host.change(current => ({ ...current, firstUseDone: true }));
    void Promise.all(missing.map(need => desktop.downloadMeetingModel(need.kind))).then(() => host.refresh()).catch(host.fail);
    dialog.close();
  });

  body.append(
    h("div", { class: "meetings-setup-top" }, eyebrow, close),
    h("div", { class: "meetings-setup-content" }, heading, lead,
      h("div", { class: "meetings-setup-cards", role: "radiogroup", "aria-labelledby": heading.id }, localCard.root, planCard.root, keyCard.root),
      h("div", { class: "meetings-rows meetings-setup-more" }, languagesRow, screens.root, search.root)),
    h("div", { class: "meetings-setup-foot" }, footNote, prepare));
  const dialog = mountWindow(shell, close);

  /** The words of a card: the models it uses, and what it downloads. */
  function draw(profile: Profile, foot: ReturnType<typeof footLines>, tag: { label: HTMLElement }, summaryName: string) {
    const list = choiceNeeds(profile);
    const progress = progressOf(list);
    const speech = list.find(need => need.essential && need.kind !== "voices")?.model.name ?? "";
    setText(foot.speech, fill(t("setupTranscribes"), { model: speech }));
    setText(foot.summary, fill(t("setupSummarizes"), { model: summaryName }));
    setText(tag.label, fill(t("setupDownloads"), { size: size(progress.left) }));
    // Nothing to download says nothing: the tag of a size goes, so a ready choice shows no amber.
    setHidden(tag.label.parentElement ?? tag.label, !progress.left);
  }

  function render(): void {
    const chosen = settings();
    const state = host.state();
    const profile = profileOf(chosen);
    const plan = state?.plans.chatgpt;
    if (wantPlan && plan?.signedIn) {
      wantPlan = false;
      host.useEngine({ kind: "plan", plan: "chatgpt" }, planCard.root);
    }
    localCard.select(profile === "local");
    planCard.select(profile === "chatgpt");
    keyCard.select(profile === "key");
    setHidden(planCard.root, Boolean(plan?.needsSetup) && !plan?.signedIn);
    draw("local", localFoot, localSize, models()?.local.name ?? "");
    setText(localFoot.state, t("setupLocalMemory"));
    draw("chatgpt", planFoot, planSize, (chosen.summary.engine.kind === "plan" ? chosen.summary.engine.model : undefined) ?? state?.suggested.summary.chatgpt ?? "");
    setText(planFoot.state, t(plan?.signedIn ? "meetingsPlanConnected" : "setupNotSignedIn"));
    planFoot.state.toggleAttribute("data-on", Boolean(plan?.signedIn));
    setHidden(signIn, Boolean(plan?.signedIn));
    const usable = host.servers().filter(host.usable);
    const server = chosen.summary.engine.kind === "provider" ? chosen.summary.engine : undefined;
    draw("key", keyFoot, keySize, server ? server.model : t("setupKeyModel"));
    setText(keyFoot.state, usable.length ? fill(t("setupKeysSaved"), { n: usable.length }) : t("setupKeyAsks"));
    if (serverMenu.options.length !== usable.length || usable.some((item, at) => serverMenu.options[at]?.value !== item.id)) {
      serverMenu.replaceChildren(...usable.map(item => h("option", { value: item.id }, item.name)));
    }
    if (server && document.activeElement !== serverMenu) serverMenu.value = server.server;
    setHidden(serverMenu, usable.length < 2 || profile !== "key");
    setHidden(addKey, usable.length > 0);

    const spoken: [MeetingsSettings["spokenLanguage"], Message][] = [["auto", "meetingsSpokenAuto"], ["es", "meetingsLanguageEs"], ["en", "meetingsLanguageEn"], ["pair", "meetingsSpokenPair"]];
    if (languages.options.length !== spoken.length) languages.replaceChildren(...spoken.map(([value]) => h("option", { value })));
    spoken.forEach(([, key], at) => { languages.options[at].textContent = t(key); });
    if (document.activeElement !== languages) languages.value = chosen.spokenLanguage;
    languages.disabled = !host.enabled();
    screens.draw();
    search.draw();

    const progress = progressOf(needs(chosen, models()));
    setText(footNote, progress.open.length === 0 ? t("setupAllHere") : progress.started
      ? fill(t("statusLeftNote"), { size: size(progress.left) }) : fill(t("setupPrepareNote"), { size: size(progress.left) }));
    const preparing = progress.open.length > 0 && !progress.moving;
    setText(prepareWords, t(preparing ? "statusPrepare" : "setupDone"));
    const glyph = prepare.querySelector("[data-lucide], svg");
    if (glyph && glyph.getAttribute("data-lucide") !== (preparing ? "download" : "check")) glyph.setAttribute("data-lucide", preparing ? "download" : "check");
    prepare.disabled = !host.enabled();
    host.refreshIcons();
  }

  return {
    render(): void { if (dialog.isOpen()) render(); },
    open(from: HTMLElement): void {
      wantPlan = false;
      render();
      dialog.open(from, heading);
    },
    retranslate(): void { retranslate(); if (dialog.isOpen()) render(); },
  };
}
