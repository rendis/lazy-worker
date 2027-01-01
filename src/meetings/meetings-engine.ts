import {
  desktop, type MeetingBalance, type MeetingEffort, type MeetingEngine, type MeetingModel, type MeetingPlan, type MeetingProfile, type MeetingRole, type MeetingsState, type ProviderServer,
  type ProviderServerState, type ProviderTemplate, type ProviderTest,
} from "../bridge/desktop";
import { anyIcon } from "../ui/cards";
import { fill, h, icon, scrollerOf, setText } from "../ui/dom";
import type { Language, Message } from "../i18n/messages";
import { errorKey, modelName, ModelPicker, recommendedModels } from "../ui/model-picker";
import { actionButton, chip as chipOf, copyButton, iconButton, notice, searchField, segments, settingRow, switchControl, textField, tip } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { durations, reducedMotion, setHidden } from "../ui/motion";
import { modelInUse, newestSuggested } from "./meeting-models";
import { runSpend, runTokens } from "./run-estimate";

/** The least context each job takes from a model of the person's own server (`engine/own.rs`). */
const OWN_SUMMARY_CONTEXT = 16_384;
const OWN_FORMAT_CONTEXT = 4_096;
/** The most the app asks a model of the person's own server to read at once (`engine/own.rs`). */
const OWN_WANTED_CONTEXT = 32_768;
/** The person's own servers: their models are read with what each can do, in the models window, never a list of ours. */
export const OWN_SERVERS = ["ollama", "lmstudio"];
import { balanceText, costText, costWeight, effortFor, effortMark, effortWord, planName as planWords, tokenPrices, usageText } from "./meeting-plans";

/**
 * The window that adds an AI engine (mockups 13 to 15): the catalog of Proxy with the plans that sign in inside the app,
 * the form of a provider, and the sign-in of a plan. The engines that exist are chosen in the task rows of the Meetings
 * settings (`meetings.ts`), which open this window only to add one, to sign in to a plan, or to ask the model of a
 * server that has none yet. It has four views that swap in the one window: the catalog, the form of a provider, the
 * sign-in of a plan, and the model and effort of a plan. A sign-in that ends well leads to the last one, so the person
 * always chooses the model that writes with their plan: models cost differently, and the list says what each one costs.
 *
 * It sends nothing of its own: a provider is saved through the same requests as Proxy's form (`saveProviderServer`,
 * `setProviderKey`, `testProvider`), so a provider added here appears in Proxy with the same key in the Keychain. A key is
 * typed here and never read back. The text it shows from outside (names of servers, models, the code of a sign-in) is set
 * as text only.
 */
export type EnginePickerHost = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
  /** The engine of a job: `format` (live formatting) or `summary`. */
  engine(role: MeetingRole): MeetingEngine;
  /** Saves the engine of a job with the rest of the settings. */
  choose(role: MeetingRole, engine: MeetingEngine): void;
  /** The saved engine and effort of a job. */
  profile(role: MeetingRole): MeetingProfile;
  /** Whether a provider server can answer: it has its key, or needs none. */
  usable(server: ProviderServerState): boolean;
  /** Saves the engine and the effort of both jobs at once. */
  useProfiles(profiles: Record<MeetingRole, MeetingProfile>): void;
  /** OpenRouter answers only from endpoints with zero data retention (a saved setting). */
  zeroRetention(): boolean;
  setZeroRetention(on: boolean): void;
  /** Whether the app starts and stops the person's own model server (a saved setting). */
  ownStart(): boolean;
  setOwnStart(on: boolean): void;
  /** Shows the page of the models (Meetings settings › AI › Models) and gives the element it is drawn in. */
  openPage(): HTMLElement;
  /** Leaves the page of the models for the settings it came from. */
  closePage(): void;
  /** Asks the plans how much of each is left; the state follows. */
  refreshUsage(): void;
  /** Connects Claude Code in its own window. */
  connectClaude(from: HTMLElement): void;
  state(): MeetingsState | undefined;
  /** Reads the state of the device again, which a sign-in or a download changes. */
  refresh(): Promise<void>;
  /** The provider servers of this device, as of the last read. */
  servers(): ProviderServerState[];
  reloadServers(): Promise<void>;
};

type View = "add" | "form" | "plan" | "models";
/** What a run of the summary does again: the summary (with its title proposal) and the classification. */
export type RunRedo = { summary: boolean; title: boolean; classify: boolean; trial?: boolean };
/**
 * "Procesar de nuevo" and "Regenerar": the model view of the summary for one run only. Nothing is saved: `run` gets the
 * profile and what to do again, and the settings stay as they are.
 */
export type RunOptions = {
  title: string;
  /** The name of the meeting, under the title. */
  meeting: string;
  /** The person edited the summary: doing it again replaces their edits. */
  edited: boolean;
  /** The characters of the transcript, for the estimate of what goes to the model. */
  chars: number;
  /** One line under the name: what this run redoes and what it keeps. */
  lead?: string;
  /** What starts checked; a row that is absent is not offered. */
  redo: RunRedo;
  /** Which rows can be changed (Regenerate always writes the summary). */
  fixed?: Partial<RunRedo>;
  action: string;
  run(profile: MeetingProfile, redo: RunRedo): void;
};
/** What the model view holds: the job that shows, the engine, model and effort chosen for each job, and the list of each engine once read. */
type Models = {
  role: MeetingRole;
  chosen: Record<MeetingRole, MeetingProfile>;
  lists: Map<string, { list?: MeetingModel[]; error?: Message }>;
  /** The dearest first; the list of the service comes the cheapest first. */
  dearFirst: boolean;
  /** Only the free models of a list that says which ones are (OpenRouter). Not saved. */
  freeOnly: boolean;
  /** Only the models that take levels of effort. Not saved. */
  effortOnly: boolean;
  /** Only the models included in the plan (Copilot). Not saved. */
  includedOnly: boolean;
  /** Only the models of the person's own server that can do the job. On at first. Not saved. */
  fitOnly: boolean;
  /** What is left on the account of each engine that says it (OpenRouter), once read. */
  balances: Map<string, MeetingBalance | null>;
  apply?: () => void;
  /** One run of the summary: the view chooses for it and saves nothing. */
  run?: RunOptions & { redo: RunRedo };
};
type Profiles = Record<MeetingRole, MeetingProfile>;
type Checked = { ok: boolean; models: string[]; error: Message | null; seconds: number };

/** What the form of one provider holds while it is open. An existing server asks only for its model. */
type Form = {
  template: ProviderTemplate;
  existing?: ProviderServerState;
  name: string;
  address: string;
  workspace: string;
  key: string;
  checking: boolean;
  checked?: Checked;
  model: string;
  busy: boolean;
  error: Message | null;
  /** Counts the checks, so the answer of an old one is ignored. */
  round: number;
};

/**
 * The model that the person used with each server of Proxy for each job, so choosing it again needs no search. Per job: the
 * live text wants a cheap, fast model and the summary a capable one, so one job never brings the other's model along.
 */
const remembered = "lazy-worker.meetings.models-by-job";
function rememberedModels(): Record<string, string> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(remembered) ?? "{}");
    return value && typeof value === "object" ? value as Record<string, string> : {};
  } catch {
    return {};
  }
}
export function rememberedModel(server: string, role: MeetingRole): string | undefined {
  return rememberedModels()[`${role}:${server}`];
}
export function remember(server: string, role: MeetingRole, model: string): void {
  try {
    localStorage.setItem(remembered, JSON.stringify({ ...rememberedModels(), [`${role}:${server}`]: model }));
  } catch {
    // Without storage the next choice asks again.
  }
}

export const planGlyph: Record<MeetingPlan, string> = { chatgpt: "openai", copilot: "githubcopilot", claude: "claude" };

export function mountEnginePicker(host: EnginePickerHost) {
  const t = host.translate;
  const shell = document.getElementById("meetings-engine-window")!;
  const body = document.getElementById("meetings-engine-body")!;
  const title = document.getElementById("meetings-engine-title")!;
  const back = document.getElementById("meetings-engine-back") as HTMLButtonElement;
  const dialog = mountWindow(shell, document.getElementById("meetings-engine-close") ?? undefined, {
    escape: () => (view !== "add" ? (leave(), true) : false),
    // What was typed goes with the window: the key, the name, and a sign-in that waits.
    onClose: () => {
      window.clearTimeout(timer);
      if (signing) void desktop.cancelMeetingPlanSignIn().catch(() => {});
      signing = undefined;
      form = undefined;
      models = undefined;
      // The window fades out with its words in it: they go once it is gone (at once without motion), unless it opened again.
      const clear = () => {
        if (!dialog.isOpen()) body.replaceChildren();
      };
      if (reducedMotion.matches) clear();
      else window.setTimeout(clear, durations.fadeIn + 60);
    },
  });

  let view: View = "add";
  /** The job that the engine of this window is for: a provider with a model, saved here, becomes its engine. None when the window only adds an engine. */
  let role: MeetingRole | undefined;
  let templates: ProviderTemplate[] = [];
  let form: Form | undefined;
  let planShown: MeetingPlan | undefined;
  let timer = 0;
  let trigger: HTMLElement | undefined;
  /** The plan whose sign-in this window started, so it is chosen when the sign-in ends. */
  let signing: MeetingPlan | undefined;
  /** The catalog was shown since the window opened, so Back has a catalog to return to. Opened on a sign-in or a form directly, the window has no Back. */
  let fromCatalog = false;
  /** The model view of one run of the summary, in the window. */
  let models: Models | undefined;
  /**
   * The page of the models, while it shows: what it shows as chosen, what the search holds, and for Undo what the jobs had
   * before each change of this visit. `saved` is what the page last saved or read, and `waiting` the jobs moved to a service
   * whose list still loads.
   */
  let page: { root: HTMLElement; models: Models; query: string; saved: Profiles; steps: { role: MeetingRole; before: Profiles }[]; waiting: MeetingRole[]; apply?: () => void } | undefined;

  const templateOf = (id: string) => templates.find(entry => entry.id === id);

  function heading(text: string, glyph = "sparkles"): void {
    setText(title, text);
    // The icon of the title follows the view: the sliders of the Change button for the model and effort.
    const lead = shell.querySelector<Element>("header > :is(svg, i[data-lucide])");
    if (lead && !lead.classList.contains(`lucide-${glyph}`) && lead.getAttribute("data-lucide") !== glyph) {
      lead.replaceWith(icon(glyph));
      host.refreshIcons();
    }
    setHidden(back, !(fromCatalog && view !== "add"));
    back.setAttribute("aria-label", t("meetingsEngineBack"));
  }

  // --- The catalog ---------------------------------------------------------------------------------------------------

  function showAdd(): void {
    view = "add";
    fromCatalog = true;
    heading(t("meetingsEngineAdd"));
    const planChip = (plan: MeetingPlan) => {
      return chipOf({
        icon: anyIcon(planGlyph[plan]), label: planWords(plan, t),
        trailing: "log-in", class: "meetings-plan-chip", onClick: () => startSignIn(plan),
      });
    };
    // The catalog of Proxy: the plans of one provider share a chip that opens the first of them.
    const seen = new Set<string>();
    const chips = templates.flatMap(entry => {
      if (entry.family) {
        if (seen.has(entry.family)) return [];
        seen.add(entry.family);
      }
      const name = entry.family ?? (entry.id === "other" ? t("meetingsEngineCustomName") : entry.name);
      return [chipOf({ icon: anyIcon(entry.id === "other" ? "circle-plus" : entry.icon), label: name, trailing: "plus", onClick: () => openForm(entry) })];
    });
    body.replaceChildren(
      h("p", { class: "setting-note meetings-engine-about" }, t("meetingsEngineAddNote")),
      h("h3", { class: "section-label meetings-group-head" }, h("span", {}, t("meetingsEnginePlans"))),
      h("div", { class: "provider-templates" }, planChip("chatgpt"), planChip("copilot"), planChip("claude")),
      h("div", { class: "provider-templates meetings-catalog" }, ...chips),
    );
    host.refreshIcons();
  }

  // --- The sign-in of a plan -----------------------------------------------------------------------------------------

  function startSignIn(plan: MeetingPlan): void {
    if (plan === "claude") {
      const from = trigger ?? body;
      dialog.close();
      return host.connectClaude(from);
    }
    planShown = plan;
    signing = plan;
    show("plan");
    desktop.startMeetingPlanSignIn(plan).then(() => host.refresh()).then(() => view === "plan" && show("plan")).catch((error: unknown) => {
      signing = undefined;
      host.fail(error);
      dialog.close();
    });
  }

  function showPlan(): void {
    view = "plan";
    const plan = planShown ?? "chatgpt";
    heading(t(plan === "chatgpt" ? "meetingsPlanTitleChatgpt" : "meetingsPlanTitleCopilot"));
    const flow = host.state()?.plans.flow;
    const mine = flow && flow.plan === plan ? flow : undefined;
    const parts: HTMLElement[] = [h("p", { class: "setting-note" }, t("meetingsPlanCodeNote"))];
    if (mine) {
      const copy = copyButton({ label: t("meetingsPlanCopyCode"), copy: () => desktop.copyText(mine.userCode), onError: host.fail });
      const page = actionButton({ icon: "external-link", label: t("meetingsPlanOpenPage"), tone: mine.failed ? "secondary" : "primary", onClick: () => void desktop.openMeetingPlanPage(plan).catch(host.fail) });
      parts.push(
        h("p", { class: "meetings-plan-page" }, mine.url),
        page,
        h("div", { class: "meetings-plan-code", role: "group", "aria-label": t("meetingsPlanCodeLabel") }, h("span", {}, mine.userCode), copy.root));
      if (mine.failed) {
        const retry = actionButton({ icon: "rotate-ccw", label: t("meetingsPlanRetry"), tone: "primary", onClick: () => startSignIn(plan) });
        parts.push(h("p", { class: "setting-note meetings-plan-state", "data-tone": "bad" }, t(mine.failed as Message)), retry);
      } else {
        parts.push(h("p", { class: "setting-note meetings-plan-state", "data-waiting": "" }, icon("loader-circle"), h("span", {}, t("meetingsPlanWaiting"))));
      }
    } else if (host.state()?.plans[plan].signedIn) {
      parts.push(h("p", { class: "setting-note meetings-plan-state" }, icon("circle-check"), h("span", {}, t("meetingsPlanDone"))));
    }
    // The token of a plan is not an official API, so the person reads this where they sign in.
    parts.push(h("p", { class: "setting-note meetings-cloud-note" }, icon("info"), h("span", {}, t("meetingsPlanDisclaimer"))));
    body.replaceChildren(...parts);
    host.refreshIcons();
  }

  // --- The model and effort of a plan --------------------------------------------------------------------------------

  const planName = (plan: MeetingPlan) => planWords(plan, t);
  const roles = ["format", "summary", "slides"] as const;
  const roleIcon: Record<MeetingRole, string> = { format: "type", summary: "sparkles", slides: "monitor" };
  /** The words of each job on the page: its tab, its filter of own models, its column, and what a model can or cannot do for it. */
  const jobWords: Record<MeetingRole, { tab: Message; onlyFit: Message; task: Message; fits: Message; not: Message; none: Message }> = {
    format: { tab: "meetingsModelsFormat", onlyFit: "meetingsModelsOnlyFitFormat", task: "meetingsTaskFormat", fits: "meetingsModelFitsFormat", not: "meetingsModelNotFormat", none: "meetingsModelNoFormat" },
    summary: { tab: "meetingsModelsSummary", onlyFit: "meetingsModelsOnlyFitSummary", task: "meetingsTaskSummary", fits: "meetingsModelFitsSummary", not: "meetingsModelNotSummary", none: "meetingsModelNoSummary" },
    slides: { tab: "meetingsModelsSlides", onlyFit: "meetingsModelsOnlyFitSlides", task: "meetingsTaskSlides", fits: "meetingsModelFitsSlides", not: "meetingsModelNotSlides", none: "meetingsModelNoSlides" },
  };
  /** Whether a model can do a job: an own server's model that the server says cannot, or one that reads no images for the slides, cannot. */
  const unfit = (model: MeetingModel, job: MeetingRole) => Boolean(model.own?.[job]) || (job === "slides" && model.sees === false);
  const keyOf = (engine: MeetingEngine) => (engine.kind === "unset" ? "unset" : engine.kind === "plan" ? `plan:${engine.plan}` : `provider:${engine.server}`);
  const sourceOf = (engine: MeetingEngine) => (engine.kind === "plan" ? { plan: engine.plan } : engine.kind === "provider" ? { server: engine.server } : undefined);
  const engineName = (engine: MeetingEngine) => (engine.kind === "unset" ? t("meetingsEngineNone") : engine.kind === "plan" ? planName(engine.plan)
    : host.servers().find(server => server.id === engine.server)?.name ?? engine.server);
  const modelOf = (engine: MeetingEngine) => (engine.kind === "unset" ? "" : engine.model ?? "");
  const suggestedEffort = (role: MeetingRole, engine: MeetingEngine): MeetingEffort => (engine.kind === "plan" ? host.state()?.suggested.effort[role][engine.plan] ?? "low" : "low");
  /** The models that the app suggests for a job on an engine, the first one first: the one of a plan, or those of OpenRouter. No other engine has one. */
  const suggestedModels = (role: MeetingRole, engine: MeetingEngine): string[] => {
    if (engine.kind === "provider") return host.servers().find(server => server.id === engine.server)?.template === "openrouter" ? host.state()?.suggested.openrouter[role] ?? [] : [];
    const one = engine.kind === "plan" ? host.state()?.suggested[role][engine.plan] : undefined;
    return one ? [one] : [];
  };
  /** An engine with one of its models. A suggested one of a provider is marked, so the job follows its family. */
  const withModel = (role: MeetingRole, engine: MeetingEngine, model: string): MeetingEngine => (engine.kind === "unset" ? engine
    : engine.kind === "plan" ? { kind: "plan", plan: engine.plan, model }
    : { kind: "provider", server: engine.server, model, ...(suggestedModels(role, engine).includes(model) ? { suggested: true } : {}) });
  const savedProfiles = (): Profiles => ({ summary: host.profile("summary"), format: host.profile("format"), slides: host.profile("slides") });

  /**
   * Opens the model and effort of the jobs, on the one that `role` names. With a plan, as after its sign-in, the live text
   * and the summaries move to that plan; a job that was on it keeps its model. The person chose it to get here, so it is saved.
   */
  function openModels(role: MeetingRole, plan?: MeetingPlan, server?: string): void {
    const saved = savedProfiles();
    const current: Models = { role, chosen: { ...saved }, lists: new Map(), dearFirst: false, freeOnly: false, effortOnly: false, includedOnly: false, fitOnly: true, balances: new Map() };
    host.refreshUsage();
    // The page replaces whatever window led to it (a sign-in, the form of a server).
    if (dialog.isOpen()) dialog.close();
    page = { root: host.openPage(), models: current, query: "", saved, steps: [], waiting: [] };
    for (const job of roles) load(current, current.chosen[job].engine);
    // A server of the person's own: the job moves to it, and the page lists its models with what each can do.
    if (server) move([role], { kind: "provider", server, model: "" });
    // The slides are never moved: a frame of a meeting goes out only to a model the person chose for it.
    if (plan) move(plan === "claude" ? ["summary"] : ["format", "summary"], { kind: "plan", plan });
    showPage();
  }

  /** Draws again what shows `current`: the page, or the window of a run. With `light`, only the words that change by themselves (what is left of a plan or an account). */
  function follow(current: Models, light = false): void {
    if (page?.models === current) return light ? page.apply?.() : showPage();
    if (models === current) {
      if (light) applyModels();
      else if (view === "models") showModels();
    }
  }

  /** Reads the list of an engine once, then gives each job on it a model of that list. */
  function load(current: Models, engine: MeetingEngine): void {
    const from = sourceOf(engine);
    const key = keyOf(engine);
    if (!from || current.lists.has(key)) return settle(current);
    current.lists.set(key, {});
    desktop.listMeetingModels(from).then(async list => {
      // The suggestions of the app follow the list that it just read.
      await host.refresh().catch(() => {});
      current.lists.set(key, { list });
      settle(current);
      // The jobs that the person moved to this service and that waited for its list are saved with the model they got.
      if (page?.models === current) {
        const here = page.waiting.filter(job => keyOf(current.chosen[job].engine) === key);
        page.waiting = page.waiting.filter(job => !here.includes(job));
        keep(here);
      }
      // OpenRouter says what is left on the account: its credits and the free requests of the day.
      if ("server" in from && from.server && list.some(model => model.router)) {
        void desktop.getMeetingBalance(from.server).then(balance => {
          current.balances.set(key, balance);
          follow(current, true);
        }, () => {});
      }
      follow(current);
    }, (error: unknown) => {
      current.lists.set(key, { error: typeof error === "string" ? errorKey(error, "meetingsEngineFailed") : "meetingsEngineFailed" });
      if (error === "meetingsEngineSignedOut") void host.refresh().catch(() => {});
      follow(current);
    });
  }

  /**
   * Gives each job a model of the list of its engine. One that follows the suggestion shows the model it uses now. One that
   * was moved to a service takes the model used there before, else a suggested one, else the only one; with more to choose
   * from it waits for the person, since what the page shows as chosen is saved. A run saves nothing, so it takes the first.
   */
  function settle(current: Models): void {
    for (const job of roles) {
      const chosen = current.chosen[job];
      const engine = chosen.engine;
      const list = current.lists.get(keyOf(engine))?.list;
      if (engine.kind === "unset" || !list?.length) continue;
      const suggestions = suggestedModels(job, engine);
      if (engine.kind === "provider" && engine.suggested) {
        current.chosen[job] = { ...chosen, engine: { ...engine, model: newestSuggested(engine.model, suggestions) } };
        continue;
      }
      // A model that the person typed for a server stays, even when the list does not hold it, and so does the saved one of a plan.
      if (modelOf(engine) && (engine.kind === "provider" || !current.run)) continue;
      const wanted = modelOf(engine) || (engine.kind === "provider" ? rememberedModel(engine.server, job) : undefined);
      // A model of the person's own server that cannot do the job is never taken for it, nor one of OpenRouter that keeps the
      // prompt while the person asks for zero retention.
      const usable = list.filter(entry => !unfit(entry, job) && !keepsPrompt(entry));
      const model = usable.find(entry => entry.id === wanted) ?? suggestions.map(id => usable.find(entry => entry.id === id)).find(Boolean)
        ?? (current.run || (engine.kind === "provider" && usable.length === 1) ? usable[0] : undefined);
      if (!model) continue;
      // A plan saved with no effort keeps the model's own.
      const own = engine.kind === "plan" && chosen.effort === null && !current.run;
      current.chosen[job] = { engine: withModel(job, engine, model.id), effort: own ? null : effortFor(model, chosen.effort, suggestedEffort(job, engine)) };
    }
  }

  /** An OpenRouter model with no endpoint of zero data retention, while the person asks for it: it is not listed, nor taken. */
  const keepsPrompt = (model: MeetingModel | undefined) => host.zeroRetention() && model?.router?.zdr === false;
  /** Whether a job can use what is chosen: a server needs its model, with zero retention asked one that keeps no prompt, and never an unfit model. */
  const ready = (current: Models, profile: MeetingProfile, role?: MeetingRole) => {
    const engine = profile.engine;
    if (engine.kind === "unset") return false;
    const list = current.lists.get(keyOf(engine))?.list;
    const model = list?.find(entry => entry.id === modelOf(engine));
    if (role && model && unfit(model, role)) return false;
    if (engine.kind === "plan") return true;
    if (engine.kind !== "provider" || !engine.model) return false;
    return !keepsPrompt(model);
  };
  /** Whether two profiles say the same: the engine, its model and the effort. Two suggested models of one family are the same choice. */
  const sameProfile = (a: MeetingProfile, b: MeetingProfile): boolean => {
    if (a.effort !== b.effort || keyOf(a.engine) !== keyOf(b.engine)) return false;
    if (a.engine.kind !== "provider" || b.engine.kind !== "provider") return modelOf(a.engine) === modelOf(b.engine);
    if (!a.engine.suggested !== !b.engine.suggested) return false;
    return a.engine.model === b.engine.model || Boolean(a.engine.suggested) && (newestSuggested(a.engine.model, [b.engine.model]) === b.engine.model || newestSuggested(b.engine.model, [a.engine.model]) === a.engine.model);
  };
  const sameProfiles = (a: Profiles, b: Profiles) => roles.every(job => sameProfile(a[job], b[job]));
  /** Whether a job shows a service that it does not use yet, because none of its models is chosen. */
  const undecided = (shown: NonNullable<typeof page>, job: MeetingRole) => keyOf(shown.models.chosen[job].engine) !== keyOf(shown.saved[job].engine);

  /** Runs the summary once with what the window of a run chose. */
  function saveModels(): void {
    const current = models;
    const run = current?.run;
    if (!current || !run) return;
    const chosen = current.chosen.summary;
    const effective = run.redo.trial ? { summary: true, title: false, classify: false, trial: true } : { ...run.redo };
    if (!ready(current, chosen, "summary") || (!effective.summary && !effective.classify)) return;
    dialog.close();
    run.run(chosen, effective);
  }

  /** Saves what the page chose for these jobs, at once, and keeps what they had for Undo. A job with no model yet keeps the one it had. */
  function keep(jobs: readonly MeetingRole[]): void {
    const shown = page;
    if (!shown) return;
    const before = shown.saved;
    const next = { ...before };
    for (const job of jobs) {
      const chosen = shown.models.chosen[job];
      const engine = chosen.engine;
      if (!ready(shown.models, chosen, job)) continue;
      if (engine.kind === "provider") remember(engine.server, job, engine.model);
      // The suggested model of a plan is saved as the suggestion and not by its name, so the job takes the next version by itself.
      const follows = engine.kind === "plan" && engine.model !== undefined && suggestedModels(job, engine).includes(engine.model);
      next[job] = follows ? { ...chosen, engine: { kind: "plan", plan: engine.plan } } : chosen;
    }
    if (sameProfiles(before, next)) return;
    shown.steps.push({ role: shown.models.role, before });
    shown.saved = next;
    host.useProfiles(next);
  }

  /** Moves jobs to another service. A plan suggests its own model; a provider is saved once its list gives one, or the person chooses it. */
  function move(jobs: readonly MeetingRole[], engine: MeetingEngine): void {
    const shown = page;
    if (!shown) return;
    for (const job of jobs) {
      const saved = shown.saved[job];
      shown.models.chosen[job] = keyOf(saved.engine) === keyOf(engine) ? { ...saved } : { engine, effort: engine.kind === "plan" ? suggestedEffort(job, engine) : null };
    }
    const listed = Boolean(shown.models.lists.get(keyOf(engine))?.list);
    shown.waiting = [...shown.waiting.filter(job => !jobs.includes(job)), ...(engine.kind === "provider" && !listed ? jobs : [])];
    load(shown.models, engine);
    if (engine.kind === "plan" || listed) keep(jobs);
  }

  /** Shows the saved profiles again, with the model that each job uses now. */
  function showSaved(focus?: string): void {
    const shown = page;
    if (!shown) return;
    shown.waiting = [];
    shown.models.chosen = { ...shown.saved };
    for (const job of roles) load(shown.models, shown.models.chosen[job].engine);
    showPage(focus);
  }

  /** Takes back the last change of this visit, on the job it was made for; a service with no model chosen yet goes first. */
  function undoPage(): void {
    const shown = page;
    if (!shown) return;
    if (!roles.some(job => undecided(shown, job))) {
      const step = shown.steps.pop();
      if (!step) return;
      shown.models.role = step.role;
      shown.saved = step.before;
      host.useProfiles(step.before);
    }
    showSaved(shown.steps.length ? "undo" : `job:${shown.models.role}`);
  }

  const effortWords = [["low", "meetingsEffortLow"], ["medium", "meetingsEffortMedium"], ["high", "meetingsEffortHigh"]] as const;

  /** Draws the view again and puts the focus back on the control that changed it. */
  function redraw(focus: string): void {
    showModels();
    body.querySelector<HTMLElement>(`[data-models-focus="${focus}"]`)?.focus();
  }

  /** The engines that can write: the plans signed in and the providers that can answer, with `engine` first when it is neither. */
  function enginesWith(engine: MeetingEngine, role: MeetingRole): MeetingEngine[] {
    const engines: MeetingEngine[] = [];
    // Claude Code writes the summaries only.
    for (const plan of ["chatgpt", "copilot", "claude"] as const) if (host.state()?.plans[plan]?.signedIn && (plan !== "claude" || role === "summary")) engines.push({ kind: "plan", plan });
    for (const server of host.servers()) if (host.usable(server)) engines.push({ kind: "provider", server: server.id, model: "" });
    if (!engines.some(entry => keyOf(entry) === keyOf(engine))) engines.unshift(engine);
    return engines;
  }

  /** The window of one run of the summary: what is done again, who writes it, its model and effort, and the estimate. */
  function showModels(): void {
    const current = models;
    const run = current?.run;
    if (!current || !run) return show("add");
    view = "models";
    heading(run.title, "refresh-cw");
    const role = "summary";
    const chosen = current.chosen[role];
    const engine = chosen.engine;

    // Who does it: the plans that are signed in and the providers that can answer.
    const engines = enginesWith(engine, role);
    const who = h("select", { "aria-label": t("meetingsEngineRow"), "data-models-focus": "who" }, ...engines.map(entry => h("option", { value: keyOf(entry) }, engineName(entry))));
    who.value = keyOf(engine);
    who.addEventListener("change", () => {
      const next = engines.find(entry => keyOf(entry) === who.value)!;
      current.chosen[role] = { engine: next, effort: null };
      load(current, next);
      redraw("who");
    });
    const usage = h("span", { class: "setting-note" });
    const whoRow = settingRow({ icon: "cpu", label: h("span", {}, t("meetingsEngineRow")), note: usage, class: "meetings-form-row meetings-models-select meetings-models-who", control: h("span", { class: "group-by-control" }, who, icon("chevron-down")) });
    const parts: HTMLElement[] = [...runHead(run, current), h("h3", { class: "section-label meetings-group-head" }, h("span", {}, t("runWho")), h("span", { class: "meetings-run-once" }, t("runOnce"))), whoRow];
    current.apply = () => {
      const now = current.chosen.summary.engine;
      const balance = now.kind === "provider" ? current.balances.get(keyOf(now)) : undefined;
      setText(usage, now.kind === "plan" ? usageText(host.state()?.plans[now.plan].usage, t, host.language()) : balance ? balanceText(balance, t, host.language()) : "");
    };

    // The window keeps one size whatever the engine: the search, the list box and the effort are always there. While a
    // list loads, or with no engine chosen, the box says so in its middle, and the search and the effort wait.
    const listed = current.lists.get(keyOf(engine));
    const list = engine.kind === "unset" ? undefined : listed?.list;
    const picked = modelOf(engine);
    const suggested = list ? suggestedModels(role, engine) : [];
    // One list of the engine's models: the whole name, what it costs at the end, the suggested one marked.
    // A list billed by tokens shows two numbers in two columns, named once at the top of the box, in place of a sentence
    // in every row. The person orders it by cost; a model with no cost stays last.
    const priced = (list ?? []).some(model => costWeight(model) !== undefined);
    const byTokens = (list ?? []).some(model => tokenPrices(model, host.language()));
    const ordered = [...(list ?? [])];
    if (priced && current.dearFirst) {
      ordered.sort((a, b) => (costWeight(b) ?? -1) - (costWeight(a) ?? -1));
    }
    // The models of the person's own server that cannot do this job go last, each with why.
    ordered.sort((a, b) => Number(Boolean(a.own?.[role])) - Number(Boolean(b.own?.[role])));
    // OpenRouter's list says which models are free and which keep no prompt: two filters beside the search show only those.
    const router = (list ?? []).some(model => model.router);
    const filtered = (model: MeetingModel) => !router || ((!current.freeOnly || model.router?.free === true) && (!current.effortOnly || model.efforts.length > 0) && !keepsPrompt(model));
    const rows = ordered.map(model => {
      const prices = byTokens ? tokenPrices(model, host.language()) : undefined;
      const blocked = model.own?.[role] ?? undefined;
      const cost = blocked ? ownBlocked(blocked, role) : model.own ? fill(t("meetingsOwnContext"), { count: contextWords(model.own.context) }) : byTokens ? "" : costText(model, t, host.language());
      const row = h("button", { type: "button", role: "option", class: "meetings-model", "aria-selected": String(model.id === picked), "aria-disabled": blocked ? "true" : undefined, "data-blocked": blocked ? "" : undefined, "data-models-focus": `model:${model.id}`, "data-prices": byTokens ? "" : undefined },
        h("span", { class: "meetings-model-check", "aria-hidden": "true" }, model.id === picked ? icon("check") : undefined),
        h("span", { class: "meetings-model-name" }, model.name),
        suggested.includes(model.id) ? suggestedMark(model, suggestedEffort(role, engine)) : undefined,
        router && model.efforts.length ? tip({ text: t("meetingsModelTakesEffort"), class: "meetings-model-effort-tip" }, h("span", { class: "meetings-model-effort", "aria-label": t("meetingsModelTakesEffort") }, icon("brain"))) : undefined,
        cost ? h("span", { class: "meetings-model-cost" }, cost) : undefined,
        prices ? h("span", { class: "meetings-model-price", "aria-label": costText(model, t, host.language()) }, h("span", {}, prices.input), h("span", {}, prices.output)) : undefined);
      row.addEventListener("click", () => {
        if (blocked) return;
        current.chosen[role] = { engine: { ...engine, model: model.id } as MeetingEngine, effort: effortFor(model, chosen.effort, suggestedEffort(role, engine)) };
        redraw(`model:${model.id}`);
      });
      setHidden(row, !filtered(model));
      return { model, row };
    });
    const none = h("p", { class: "setting-note meetings-model-none", hidden: "" }, t("meetingsModelsNone"));
    const status = engine.kind === "unset"
      ? h("p", { class: "setting-note meetings-model-wait", role: "status" }, icon("info"), h("span", {}, t("meetingsModelsUnset")))
      : list ? undefined
      : listed?.error
        ? h("p", { class: "setting-note meetings-model-wait", "data-tone": "bad", role: "status" }, icon("circle-alert"), h("span", {}, t(listed.error)),
          actionButton({ icon: "rotate-ccw", label: t("meetingsPlanRetry"), onClick: () => {
            current.lists.delete(keyOf(engine));
            load(current, engine);
            showModels();
          } }))
        : h("p", { class: "setting-note meetings-model-wait", "data-waiting": "", role: "status" }, icon("loader-circle"), h("span", {}, t("meetingsModelsLoading")));
    const box = h("div", { class: "meetings-model-list", role: "listbox", "aria-label": t("meetingsModel"), "aria-busy": String(!list && engine.kind !== "unset") },
      byTokens ? h("div", { class: "meetings-model-head", "aria-hidden": "true" }, h("span", {}, t("meetingsCostUnit")), h("span", {}, t("meetingsCostIn")), h("span", {}, t("meetingsCostOut"))) : undefined,
      ...rows.map(entry => entry.row), none, status);
    const search = textField({ class: "meetings-model-search", attributes: { type: "search", placeholder: t("meetingsModelsSearch"), "aria-label": t("meetingsModelsSearch") } }) as HTMLInputElement;
    search.disabled = !list;
    // The rows that do not match fold away, and the list keeps its place.
    const narrow = () => {
      const words = search.value.trim().toLowerCase();
      let shown = 0;
      for (const { model, row } of rows) {
        const match = filtered(model) && (!words || model.name.toLowerCase().includes(words) || model.id.toLowerCase().includes(words));
        setHidden(row, !match);
        if (match) shown += 1;
      }
      setHidden(none, shown > 0 || !list);
    };
    search.addEventListener("input", narrow);
    // The order by cost sits beside the search, and keeps its place when a list says no cost.
    const order = iconButton({
      icon: current.dearFirst ? "arrow-down-wide-narrow" : "arrow-up-narrow-wide", label: t(current.dearFirst ? "meetingsModelsDearFirst" : "meetingsModelsCheapFirst"),
      attributes: { "data-models-focus": "order" },
      onClick: () => {
        current.dearFirst = !current.dearFirst;
        redraw("order");
      },
    });
    order.root.classList.toggle("meetings-model-order-off", !priced);
    order.button.disabled = !priced;
    // With no engine there is no list to choose from: one line says so, in place of a search and an empty box.
    if (engine.kind === "unset") parts.push(status!);
    else parts.push(h("div", { class: "meetings-model-tools" }, search, ...(router ? routerFilters(current) : []), order.root), box);
    if (router) narrow();

    // The effort of the chosen model: its levels take input, the others wait, and a model with none says so.
    const takes = list?.find(entry => entry.id === picked)?.efforts ?? [];
    const group = segments({ name: "effort", fit: true, class: "meetings-choice meetings-models-effort", label: t("meetingsEffort"), choices: effortWords.map(([value, word]) => ({ value, label: [effortMark(value), h("span", {}, t(word))] })) });
    [...group.querySelectorAll("button")].forEach((button, at) => {
      const value = effortWords[at][0];
      button.setAttribute("aria-pressed", String(chosen.effort === value));
      button.setAttribute("data-models-focus", `effort:${value}`);
      button.disabled = !takes.includes(value);
      button.addEventListener("click", () => {
        current.chosen[role] = { ...chosen, effort: value };
        redraw(`effort:${value}`);
      });
    });
    parts.push(settingRow({ icon: "brain", label: h("span", {}, t("meetingsEffort")), note: list && !takes.length ? t("meetingsEffortNone") : undefined, class: "meetings-form-row meetings-models-effort-row", control: group }));
    // The action stays at the foot of the window, outside what scrolls; the list shows every row (`meetings.css`).
    body.replaceChildren(h("div", { class: "meetings-engine-scroll" }, ...parts), ...runFoot(run, current, list?.find(entry => entry.id === picked)));
    applyModels();
    host.refreshIcons();
  }

  // --- The page of the models --------------------------------------------------------------------------------------

  /** A meeting of 30 minutes, in characters of transcript, for the estimate of the page. */
  const HALF_HOUR_CHARS = 27_000;

  /**
   * The page of the models (mockups of Dec 2026): the job, the service with what is left of it and its switch, a search
   * with the filters that its list allows, the models in columns of what the list says, and the chosen one in full beside
   * them. A column or a filter shows only when the list holds what it needs. Words from outside are text only.
   */
  function showPage(focus?: string): void {
    const shown = page;
    if (!shown) return;
    const current = shown.models;
    const role = current.role;
    const chosen = current.chosen[role];
    const engine = chosen.engine;
    const language = host.language();
    const scroller = scrollerOf(shown.root);
    const scrolled = scroller?.scrollTop ?? 0;

    // The job: all three choose the same way, one at a time, with Undo at the far right: a choice is saved as it is made.
    const jobs = segments({ name: "job", fit: true, icons: true, class: "meetings-choice meetings-models-jobs", label: t("meetingsModelChange"), choices: roles.map(job => ({ value: job, icon: roleIcon[job], label: t(jobWords[job].tab) })) });
    [...jobs.querySelectorAll("button")].forEach((button, at) => {
      button.setAttribute("aria-pressed", String(roles[at] === role));
      button.setAttribute("data-models-focus", `job:${roles[at]}`);
      button.addEventListener("click", () => {
        current.role = roles[at];
        showPage(`job:${roles[at]}`);
      });
    });
    const undo = iconButton({ icon: "undo-2", label: t("meetingsModelsUndo"), class: "meetings-models-undo", attributes: { "data-models-focus": "undo" }, onClick: undoPage });
    undo.button.disabled = !shown.steps.length && !roles.some(job => undecided(shown, job));
    const topBar = h("div", { class: "meetings-models-bar" }, jobs, undo.root);

    // The service: its name chooses another, a line says what is left of it, and its switch, if it has one.
    const engines = enginesWith(engine, role);
    const who = h("select", { "aria-label": t("meetingsEngineRow"), "data-models-focus": "who" }, ...engines.map(entry => h("option", { value: keyOf(entry) }, engineName(entry))));
    who.value = keyOf(engine);
    who.addEventListener("change", () => {
      move([role], engines.find(entry => keyOf(entry) === who.value)!);
      showPage("who");
    });
    const server = engine.kind === "provider" ? host.servers().find(entry => entry.id === engine.server) : undefined;
    const own = OWN_SERVERS.includes(server?.template ?? "");
    const logo = engine.kind === "plan" ? anyIcon(planGlyph[engine.plan]) : server ? anyIcon(server.icon) : icon("cpu");
    const meta = h("span", { class: "setting-note meetings-models-meta" });
    const add = actionButton({ icon: "plus", label: h("span", {}, t("meetingsEngineAdd")), class: "meetings-models-add", onClick: () => api.openAdd(add, role) });
    const listed = current.lists.get(keyOf(engine));
    const list = engine.kind === "unset" ? undefined : listed?.list;
    const router = (list ?? []).some(model => model.router);
    const switchRow = (glyph: string, title: Message, note: Message, on: boolean, focusKey: string, set: (on: boolean) => void) => {
      const id = `meetings-models-switch-${focusKey}`;
      const { input, root } = switchControl({ attributes: { "aria-labelledby": id, "data-models-focus": focusKey } });
      input.checked = on;
      input.addEventListener("change", () => set(input.checked));
      return h("div", { class: "meetings-models-switch" }, icon(glyph), h("span", { class: "meetings-models-switch-words" }, h("span", { class: "setting-label", id }, t(title)), h("span", { class: "setting-note" }, t(note))), root);
    };
    const card = h("section", { class: "meetings-models-service", "aria-label": t("meetingsEngineRow") },
      h("span", { class: "meetings-models-logo" }, logo),
      h("span", { class: "meetings-models-service-words" }, h("span", { class: "group-by-control meetings-models-service-who" }, who, icon("chevron-down")), meta),
      add,
      router ? switchRow("shield-check", "meetingsRouterZdrTitle", "meetingsRouterZdrNote", host.zeroRetention(), "zdr", on => {
        host.setZeroRetention(on);
        settle(current);
        showPage("zdr");
      }) : undefined,
      own ? switchRow("power", "meetingsOwnStart", "meetingsOwnStartNote", host.ownStart(), "own-start", on => host.setOwnStart(on)) : undefined);
    shown.apply = () => {
      const now = current.chosen[current.role].engine;
      const balance = now.kind === "provider" ? current.balances.get(keyOf(now)) : undefined;
      setText(meta, now.kind === "plan" ? usageText(host.state()?.plans[now.plan].usage, t, language) : balance ? balanceText(balance, t, language) : "");
      setHidden(meta, !meta.textContent);
    };

    // The models: what the list says decides the columns and the filters.
    const all = list ?? [];
    const picked = modelOf(engine);
    const suggested = list ? suggestedModels(role, engine) : [];
    const byTokens = all.some(model => tokenPrices(model, language));
    const priced = all.some(model => costWeight(model) !== undefined);
    const byUses = !byTokens && all.some(model => model.cost?.multiplier !== null && model.cost?.multiplier !== undefined);
    const mixed = (has: (model: MeetingModel) => boolean) => all.some(has) && !all.every(has);
    const fits = (model: MeetingModel) => !unfit(model, role);
    const included = (model: MeetingModel) => model.cost?.multiplier === 0;
    const takesEffort = (model: MeetingModel) => model.efforts.length > 0;
    type Filter = { key: string; glyph: string; word: Message; on: boolean; has: (model: MeetingModel) => boolean; flip: () => boolean };
    const filters: Filter[] = [];
    if (router && mixed(model => model.router?.free === true)) filters.push({ key: "free", glyph: "gift", word: "meetingsModelsOnlyFree", on: current.freeOnly, has: model => model.router?.free === true, flip: () => (current.freeOnly = !current.freeOnly) });
    if (byUses && mixed(included)) filters.push({ key: "included", glyph: "circle-check", word: "meetingsModelsOnlyIncluded", on: current.includedOnly, has: included, flip: () => (current.includedOnly = !current.includedOnly) });
    if (all.some(model => model.own) && mixed(fits)) filters.push({ key: "fits", glyph: "circle-check", word: jobWords[role].onlyFit, on: current.fitOnly, has: fits, flip: () => (current.fitOnly = !current.fitOnly) });
    if (mixed(takesEffort)) filters.push({ key: "effort", glyph: "brain", word: "meetingsModelsOnlyEffort", on: current.effortOnly, has: takesEffort, flip: () => (current.effortOnly = !current.effortOnly) });
    // Zero retention is not a filter but a setting: a model that keeps the prompt is never listed while it is on. A service's
    // model that reads no images is not listed for the slides (an own server's shows, marked, as for every job).
    const base = all.filter(model => !keepsPrompt(model) && !(role === "slides" && model.sees === false && !model.own));
    const passes = (model: MeetingModel) => filters.every(filter => !filter.on || filter.has(model));
    const ordered = [...base];
    if (priced) ordered.sort((a, b) => current.dearFirst ? (costWeight(b) ?? -1) - (costWeight(a) ?? -1) : (costWeight(a) ?? Infinity) - (costWeight(b) ?? Infinity));
    if (all.some(model => model.own)) ordered.sort((a, b) => Number(!fits(a)) - Number(!fits(b)) || (b.own?.context ?? 0) - (a.own?.context ?? 0));

    const search = searchField({ placeholder: list ? fill(t("meetingsModelsSearchCount"), { count: base.length.toLocaleString(language) }) : t("meetingsModelsSearch"), clearLabel: t("meetingsModelsSearchClear"), class: "meetings-models-search" });
    search.input.value = shown.query;
    search.input.disabled = !list;
    search.input.setAttribute("data-models-focus", "search");
    const chips = filters.map(filter => {
      const count = base.filter(filter.has).length;
      return chipOf({ icon: filter.glyph, label: h("span", {}, t(filter.word), h("span", { class: "meetings-models-count" }, count.toLocaleString(language))), class: "meetings-models-filter",
        attributes: { "aria-pressed": String(filter.on), "data-models-focus": `filter:${filter.key}` },
        onClick: () => {
          filter.flip();
          showPage(`filter:${filter.key}`);
        } });
    });
    const order = priced ? chipOf({ icon: current.dearFirst ? "arrow-down-wide-narrow" : "arrow-up-narrow-wide", class: "meetings-models-filter",
      label: h("span", {}, t(current.dearFirst ? "meetingsModelsDearest" : "meetingsModelsCheapest")),
      attributes: { "data-models-focus": "order", "aria-label": t(current.dearFirst ? "meetingsModelsDearFirst" : "meetingsModelsCheapFirst") },
      onClick: () => {
        current.dearFirst = !current.dearFirst;
        showPage("order");
      } }) : undefined;

    // The columns: prices in and out, a cost per use, or what an own server's model reads and the jobs it can do.
    const columns: { head: string; class: string; cell: (model: MeetingModel) => Node | string }[] = [];
    const mark = (ok: boolean, words: string) => h("span", { class: "meetings-models-fit", "data-ok": String(ok), "aria-label": words, role: "img" }, icon(ok ? "circle-check" : "circle-x"));
    if (byTokens) {
      columns.push({ head: t("meetingsCostIn"), class: "number", cell: model => priceCell(model, "input") });
      columns.push({ head: t("meetingsCostOut"), class: "number", cell: model => priceCell(model, "output") });
    } else if (byUses) {
      columns.push({ head: t("meetingsModelsCost"), class: "number", cell: model => costText(model, t, language) });
    }
    if (all.some(model => model.own)) {
      columns.push({ head: t("meetingsModelsReads"), class: "number", cell: model => model.own ? contextWords(model.own.context) : "" });
      for (const job of roles) {
        columns.push({ head: t(jobWords[job].task), class: "mark", cell: model => {
          const why = model.own?.[job];
          return mark(!why, why ? ownBlocked(why, job) : t(jobWords[job].fits));
        } });
      }
    }
    const badges = router || all.some(takesEffort);
    const template = ["20px", "minmax(0, 1fr)", ...columns.map(column => (column.class === "mark" ? "76px" : byUses ? "96px" : "64px")), ...(badges ? ["40px"] : [])].join(" ");
    const head = h("div", { class: "meetings-models-head", "aria-hidden": "true" }, h("span"), h("span", {}, t("meetingsModel")), ...columns.map(column => h("span", { class: column.class }, column.head)), ...(badges ? [h("span")] : []));
    const rows = ordered.map(model => {
      const blocked = unfit(model, role);
      const [maker, rest] = router && model.name.includes(": ") ? [model.name.slice(0, model.name.indexOf(": ")), model.name.slice(model.name.indexOf(": ") + 2)] : [undefined, model.name];
      const context = model.router?.context ? fill(t("meetingsOwnContext"), { count: contextWords(model.router.context) }) : undefined;
      const infoText = [maker, context].filter(Boolean).join(" · ");
      const isSuggested = suggested.includes(model.id);
      const subParts: HTMLElement[] = [];
      if (isSuggested) subParts.push(h("span", { class: "meetings-models-suggested" }, t("meetingsModelSuggested")));
      if (infoText) subParts.push(h("span", {}, infoText));
      const row = h("button", { type: "button", role: "option", class: "meetings-models-row", "aria-selected": String(model.id === picked), "aria-disabled": blocked ? "true" : undefined, "data-blocked": blocked ? "" : undefined, "data-models-focus": `model:${model.id}` },
        h("span", { class: "meetings-models-pick", "aria-hidden": "true" }),
        h("span", { class: "meetings-models-name" }, h("span", {}, rest), subParts.length ? h("span", { class: "meetings-models-sub" }, ...subParts) : undefined),
        ...columns.map(column => h("span", { class: column.class }, column.cell(model))),
        ...(badges ? [h("span", { class: "meetings-models-badges" },
          model.router?.zdr ? tip({ text: t("meetingsModelZdr") }, h("span", { "aria-label": t("meetingsModelZdr") }, icon("shield-check"))) : undefined,
          takesEffort(model) ? tip({ text: t("meetingsModelTakesEffort") }, h("span", { "aria-label": t("meetingsModelTakesEffort") }, icon("brain"))) : undefined)] : []));
      row.style.gridTemplateColumns = template;
      row.addEventListener("click", () => {
        current.chosen[role] = { engine: withModel(role, engine, model.id), effort: effortFor(model, chosen.effort, suggestedEffort(role, engine)) };
        keep([role]);
        showPage(`model:${model.id}`);
      });
      return { model, row };
    });
    head.style.gridTemplateColumns = template;
    const none = h("p", { class: "setting-note meetings-models-none" }, t("meetingsModelsNone"));
    const count = h("p", { class: "setting-note meetings-models-total" });
    const status = engine.kind === "unset"
      ? h("p", { class: "setting-note meetings-model-wait", role: "status" }, icon("info"), h("span", {}, t("meetingsModelsUnsetPage")))
      : list ? undefined
      : listed?.error
        ? h("p", { class: "setting-note meetings-model-wait", "data-tone": "bad", role: "status" }, icon("circle-alert"), h("span", {}, t(listed.error)),
          actionButton({ icon: "rotate-ccw", label: t("meetingsPlanRetry"), onClick: () => {
            current.lists.delete(keyOf(engine));
            load(current, engine);
            showPage();
          } }))
        : h("p", { class: "setting-note meetings-model-wait", "data-waiting": "", role: "status" }, icon("loader-circle"), h("span", {}, t("meetingsModelsLoading")));
    const box = h("div", { class: "meetings-models-list", role: "listbox", "aria-label": t("meetingsModel"), "aria-busy": String(!list && engine.kind !== "unset") },
      ...(list && rows.length ? [head] : []), ...rows.map(entry => entry.row), none, status, count);
    // The search and the filters fold the rows that do not match away, and the count under the list says how many show.
    const narrow = () => {
      shown.query = search.input.value;
      const words = shown.query.trim().toLowerCase();
      let showing = 0;
      for (const { model, row } of rows) {
        const match = passes(model) && (!words || model.name.toLowerCase().includes(words) || model.id.toLowerCase().includes(words));
        setHidden(row, !match);
        if (match) showing += 1;
      }
      setHidden(none, showing > 0 || !list);
      const total = showing === base.length ? fill(t("meetingsModelsTotal"), { count: base.length.toLocaleString(language) }) : fill(t("meetingsModelsShowing"), { count: showing.toLocaleString(language), total: base.length.toLocaleString(language) });
      setText(count, [total, byTokens ? t("meetingsCostUnit") : "", own ? t("meetingsOwnNoAdvice") : ""].filter(Boolean).join(" · "));
      setHidden(count, !list || !base.length);
    };
    search.input.addEventListener("input", narrow);
    narrow();

    const parts: HTMLElement[] = [h("h2", { class: "meetings-settings-title", tabindex: "-1" }, t("meetingsModelsPage")), topBar, card];
    if (engine.kind !== "unset") parts.push(h("div", { class: "meetings-models-tools" }, search.root, ...chips, ...(order ? [order] : [])));
    const model = list?.find(entry => entry.id === picked);
    parts.push(h("div", { class: "meetings-models-body" }, box, detail(current, model)));
    shown.root.replaceChildren(h("div", { class: "meetings-models-page" }, ...parts));
    shown.apply();
    host.refreshIcons();
    if (scroller) scroller.scrollTop = scrolled;
    if (focus) shown.root.querySelector<HTMLElement>(`[data-models-focus="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
  }

  /** One price of a model, or "Free" in the first column of one that costs nothing. */
  function priceCell(model: MeetingModel, side: "input" | "output"): Node | string {
    const prices = tokenPrices(model, host.language());
    if (!prices) return "";
    if (model.router?.free) return side === "input" ? h("span", { class: "meetings-models-free" }, t("meetingsModelsFree")) : "";
    return prices[side];
  }

  /** The chosen model in full: what it is, what it reads and costs, what it can do, its effort, and a meeting's estimate. */
  function detail(current: Models, model: MeetingModel | undefined): HTMLElement {
    const role = current.role;
    const chosen = current.chosen[role];
    const engine = chosen.engine;
    const language = host.language();
    if (!model) return h("aside", { class: "meetings-models-detail", "aria-label": t("meetingsModel") }, noModel(current));
    const fact = (label: string, value: string) => h("div", { class: "meetings-models-fact" }, h("span", {}, label), h("strong", {}, value));
    const facts: HTMLElement[] = [];
    const reads = model.own?.context ?? model.router?.context;
    if (reads) facts.push(fact(t("meetingsModelReadsUpTo"), contextWords(reads)));
    const prices = tokenPrices(model, language);
    if (prices) facts.push(fact(t("meetingsCostUnit"), model.router?.free ? t("meetingsModelsFree") : `${prices.input} · ${prices.output}`));
    else if (costText(model, t, language)) facts.push(fact(t("meetingsModelsCost"), costText(model, t, language)));
    const line = (glyph: string, words: string, tone?: "ok" | "bad") => h("p", { class: "meetings-models-line", "data-tone": tone }, icon(glyph), h("span", {}, words));
    const lines: HTMLElement[] = [];
    if (model.router) lines.push(model.router.zdr ? line("shield-check", t("meetingsModelZdr"), "ok") : line("shield-off", t("meetingsModelNoZdr"), "bad"));
    if (model.own) {
      for (const job of roles) {
        const why = model.own[job];
        lines.push(why ? line("circle-x", fill(t(jobWords[job].not), { why: ownBlocked(why, job) }), "bad")
          : line("circle-check", t(jobWords[job].fits), "ok"));
      }
    }
    // What leaves the device for the slides, said where the model is chosen.
    if (role === "slides" && !model.own) lines.push(line("eye-off", t("meetingsSlidesSent")));
    lines.push(line("brain", t(model.efforts.length ? "meetingsModelTakesEffort" : "meetingsEffortNone")));
    const effort = model.efforts.length ? segments({ name: "effort", fit: true, class: "meetings-choice meetings-models-effort", label: t("meetingsEffort"), choices: effortWords.map(([value, word]) => ({ value, label: [effortMark(value), h("span", {}, t(word))] })) }) : undefined;
    [...(effort?.querySelectorAll("button") ?? [])].forEach((button, at) => {
      const value = effortWords[at][0];
      button.setAttribute("aria-pressed", String(chosen.effort === value));
      button.setAttribute("data-models-focus", `effort:${value}`);
      button.disabled = !model.efforts.includes(value);
      button.addEventListener("click", () => {
        current.chosen[role] = { ...chosen, effort: value };
        keep([role]);
        showPage(`effort:${value}`);
      });
    });
    const blocked = unfit(model, role);
    if (blocked) lines.push(line("ban", t(jobWords[role].none), "bad"));
    // A look at a slide is a picture and a short answer: no estimate of a half hour of text fits it.
    const words = blocked || role === "slides" ? "" : spendWords(runSpend(engine.kind === "unset" ? "unset" : engine.kind, model, HALF_HOUR_CHARS, { summary: role === "summary", classify: role === "summary" }));
    return h("aside", { class: "meetings-models-detail", "aria-label": t("meetingsModel") },
      h("h3", { class: "meetings-models-title" }, model.name),
      model.id !== model.name ? h("p", { class: "meetings-models-id" }, model.id) : undefined,
      model.router?.about ? h("p", { class: "setting-note meetings-models-about" }, model.router.about) : undefined,
      facts.length ? h("div", { class: "meetings-models-facts" }, ...facts) : undefined,
      ...lines,
      effort,
      model.own && !blocked ? h("p", { class: "setting-note meetings-models-loads" }, icon("settings-2"), h("span", {}, fill(t("meetingsOwnLoads"), { count: contextWords(Math.min(model.own.context, OWN_WANTED_CONTEXT)) }))) : undefined,
      words ? h("p", { class: "setting-note meetings-models-estimate" }, fill(t("meetingsModelsHalfHour"), { spend: words })) : undefined);
  }

  /** Why no model of the list is chosen: the job was moved to this service and still uses the one it had, or the list does not hold its model. */
  function noModel(current: Models): HTMLElement | undefined {
    const shown = page;
    const role = current.role;
    const engine = current.chosen[role].engine;
    if (!shown || engine.kind === "unset" || !current.lists.get(keyOf(engine))?.list) return undefined;
    const say = (glyph: string, ...words: string[]) => h("p", { class: "meetings-models-line", role: "status" }, icon(glyph), h("span", {}, words.join(" ")));
    if (undecided(shown, role)) {
      const had = shown.saved[role].engine;
      const now = [engineName(had), modelName(modelInUse(role, had, host.state()?.suggested))].filter(Boolean).join(" · ");
      return say("info", fill(t("meetingsModelsPick"), { service: engineName(engine) }), ...(had.kind === "unset" ? [] : [fill(t("meetingsModelsPickUntil"), { current: now })]));
    }
    return say("circle-alert", fill(t("meetingsModelsUnlistedModel"), { model: modelName(modelInUse(role, engine, host.state()?.suggested)), service: engineName(engine) }));
  }

  /** What one run costs, in a few words: free, included, uses of a plan, dollars, or calls. */
  function spendWords(spend: ReturnType<typeof runSpend>): string {
    const language = host.language();
    const count = (n: number) => n.toLocaleString(language, { maximumFractionDigits: 1 });
    return spend.kind === "free" ? t("runFree") : spend.kind === "included" ? t("runIncluded")
      : spend.kind === "uses" ? (spend.uses === 1 ? t("runUse") : fill(t("runUses"), { count: count(spend.uses) }))
      : spend.kind === "dollars" ? fill(t("runDollars"), { amount: spend.dollars.toLocaleString(language, { style: "currency", currency: "USD", minimumFractionDigits: 2, maximumFractionDigits: spend.dollars < 0.01 ? 4 : 2 }) })
      : spend.kind === "calls" ? (spend.calls === 1 ? t("runCall") : fill(t("runCalls"), { count: count(spend.calls) })) : "";
  }

  /** Why a model of the person's own server cannot do a job, in their words. */
  function ownBlocked(code: string, job: MeetingRole): string {
    if (code === "meetingsOwnShortContext") return fill(t("meetingsOwnNeeds"), { count: contextWords(job === "summary" ? OWN_SUMMARY_CONTEXT : OWN_FORMAT_CONTEXT) });
    if (code === "meetingsOwnNoVision") return t("meetingsOwnNoVisionShort");
    return t(code === "meetingsOwnNotText" ? "meetingsOwnNotTextShort" : code as Message);
  }

  /** A context in thousands of tokens: "262 K". */
  function contextWords(tokens: number): string {
    const language = host.language();
    // A million and up reads as millions, the way the services say it ("1 M"); less, as thousands of 1,024.
    if (tokens >= 1_000_000) return `${(tokens / 1_000_000).toLocaleString(language, { maximumFractionDigits: 1 })} M`;
    return `${Math.round(tokens / 1024).toLocaleString(language)} K`;
  }

  function applyModels(): void {
    models?.apply?.();
  }

  /** OpenRouter's two filters, as pressed icons with a tip: only the free models, and only the ones with zero data retention. The second is saved, and OpenRouter keeps every call to it. */
  function routerFilters(current: Models): HTMLElement[] {
    const free = iconButton({ icon: "gift", label: t("meetingsRouterFree"), attributes: { "aria-pressed": String(current.freeOnly), "data-models-focus": "free" },
      onClick: () => {
        current.freeOnly = !current.freeOnly;
        redraw("free");
      } });
    const zdr = iconButton({ icon: "shield-check", label: t("meetingsRouterZdr"), attributes: { "aria-pressed": String(host.zeroRetention()), "data-models-focus": "zdr" },
      onClick: () => {
        host.setZeroRetention(!host.zeroRetention());
        settle(current);
        redraw("zdr");
      } });
    const effort = iconButton({ icon: "brain", label: t("meetingsRouterEffort"), attributes: { "aria-pressed": String(current.effortOnly), "data-models-focus": "effort-only" },
      onClick: () => {
        current.effortOnly = !current.effortOnly;
        redraw("effort-only");
      } });
    return [free.root, zdr.root, effort.root];
  }

  /** "Sugerido" on the suggested model, with the bars of its suggested effort when the model takes one; the tip says both. */
  function suggestedMark(model: MeetingModel, effort: MeetingEffort): HTMLElement {
    const takes = model.efforts.includes(effort);
    const words = takes ? fill(t("meetingsSuggestedTip"), { model: model.name, effort: effortWord(effort, t).toLocaleLowerCase(host.language()) }) : model.name;
    return tip({ text: words, class: "meetings-model-mark-tip" },
      h("span", { class: "meetings-model-mark", "aria-label": `${t("meetingsModelSuggested")}: ${words}` }, takes ? effortMark(effort) : undefined, h("span", {}, t("meetingsModelSuggested"))));
  }

  /** The top of a run: the meeting, and what is done again, each a row that the person checks. */
  function runHead(run: NonNullable<Models["run"]>, current: Models): HTMLElement[] {
    const trialOn = run.redo.trial === true;
    const rows = ([
      ["title", "text-cursor-input", "runRedoTitle", "runRedoTitleHint"],
      ["classify", "shapes", "runRedoClassify", "runRedoClassifyHint"],
      ["summary", "sparkles", "runRedoSummary", "runRedoSummaryHint"],
    ] as const).map(([key, glyph, words, hint]) => {
      const blockedByTrial = trialOn && key !== "summary";
      const forcedByTrial = trialOn && key === "summary";
      const checked = blockedByTrial ? false : forcedByTrial ? true : run.redo[key];
      const disabled = blockedByTrial || forcedByTrial || run.fixed?.[key] !== undefined;
      const input = h("input", { type: "checkbox", "data-models-focus": `redo:${key}` });
      input.checked = checked;
      input.disabled = disabled;
      input.addEventListener("change", () => {
        run.redo[key] = input.checked;
        // The title is proposed by the summary and by the classification: with neither there is none to propose.
        if (!run.redo.summary && !run.redo.classify) run.redo.title = false;
        if (key === "title" && input.checked && !run.redo.summary && !run.redo.classify) run.redo.summary = true;
        if (current === models) redraw(`redo:${key}`);
      });
      return h("label", { class: "meetings-run-option", "data-checked": String(checked), "data-disabled": blockedByTrial ? "true" : undefined }, input, icon(glyph), h("span", { class: "meetings-run-option-words" }, h("span", { class: "meetings-run-option-name" }, t(words)), h("span", { class: "meetings-run-option-hint" }, t(hint))));
    });
    // "Guardarlo como prueba": the summary is written beside the one the meeting keeps, which stays until the person chooses.
    if (run.redo.trial !== undefined) {
      const input = h("input", { type: "checkbox", "data-models-focus": "redo:trial" });
      input.checked = run.redo.trial;
      input.addEventListener("change", () => {
        run.redo.trial = input.checked;
        if (current === models) redraw("redo:trial");
      });
      rows.push(h("label", { class: "meetings-run-option", "data-checked": String(input.checked) }, input, icon("flask-conical"), h("span", { class: "meetings-run-option-words" }, h("span", { class: "meetings-run-option-name" }, t("runTrial")), h("span", { class: "meetings-run-option-hint" }, t("runTrialHint")))));
    }
    return [
      h("p", { class: "meetings-run-meeting" }, run.meeting),
      ...(run.lead ? [h("p", { class: "setting-note meetings-run-lead" }, run.lead)] : []),
      h("h3", { class: "section-label meetings-group-head" }, h("span", {}, t("runRedo"))),
      h("div", { class: "meetings-run-options", role: "group", "aria-label": t("runRedo") }, ...rows),
      ...(run.edited && run.redo.summary && !run.redo.trial ? [notice({ text: t("runEdited"), tone: "pending", class: "meetings-run-edited" })] : []),
    ];
  }

  /** The end of a run: the warning of an edited summary, the note that nothing is saved, the estimate, and the action. */
  function runFoot(run: NonNullable<Models["run"]>, current: Models, model: MeetingModel | undefined): HTMLElement[] {
    const engine = current.chosen.summary.engine;
    const language = host.language();
    const effective = run.redo.trial ? { summary: true, title: false, classify: false, trial: true } : run.redo;
    const spend = runSpend(engine.kind, model, run.chars, effective);
    const count = (n: number) => n.toLocaleString(language, { maximumFractionDigits: 1 });
    const words = spendWords(spend);
    const { input, output } = runTokens(run.chars, effective);
    const detail = fill(t("runTokensTip"), { input: count(input), output: count(output) });
    const estimate = tip({ text: detail, class: "setting-note meetings-run-estimate", attributes: { tabindex: "0", "aria-label": `${words}. ${detail}` } }, h("span", {}, words));
    const cancel = iconButton({ icon: "x", label: t("cancel"), class: "meetings-run-cancel", onClick: () => dialog.close() });
    const go = actionButton({ tone: "primary", icon: run.redo.trial ? "flask-conical" : "refresh-cw", label: h("span", {}, run.redo.trial ? t("runTrialAction") : run.action), onClick: saveModels });
    go.disabled = !ready(current, current.chosen.summary, "summary") || (!effective.summary && !effective.classify);
    return [h("div", { class: "meetings-run-foot" }, estimate, cancel.root, go)];
  }

  /** Opens the model view for one run of the summary of a meeting: the saved profile chosen first, nothing saved. */
  function openRun(from: HTMLElement, options: RunOptions): void {
    openWith(from, undefined, () => {
      const current: Models = {
        role: "summary", chosen: { summary: { ...host.profile("summary") }, format: { ...host.profile("format") }, slides: { ...host.profile("slides") } }, lists: new Map(), dearFirst: false, freeOnly: false, effortOnly: false, includedOnly: false, fitOnly: true, balances: new Map(),
        run: { ...options, redo: { ...options.redo } },
      };
      models = current;
      host.refreshUsage();
      load(current, current.chosen.summary.engine);
      showModels();
    });
  }

  // --- The form of a provider ----------------------------------------------------------------------------------------

  const blank = (template: ProviderTemplate, existing?: ProviderServerState): Form => ({
    template, existing, name: existing?.name ?? (template.family ?? template.name), address: "", workspace: "", key: "", checking: false, model: "", busy: false, error: null, round: 0,
  });

  function openForm(template: ProviderTemplate): void {
    form = blank(template);
    if (template.id === "other") form.name = "";
    showForm();
    // A provider on this device needs no key: its list of models loads at once.
    if (!template.needsKey) void check();
  }

  /** A server of Proxy: only its model is asked, and its list loads with the key that is already in the Keychain. */
  function openExisting(server: ProviderServerState): void {
    if (OWN_SERVERS.includes(server.template)) return openModels(role ?? "summary", undefined, server.id);
    const template = templateOf(server.template) ?? { id: server.template, name: server.name, icon: server.icon, anthropicUrl: server.anthropicUrl, responsesUrl: server.responsesUrl, models: { opus: "", sonnet: "", haiku: "", codex: "" }, modelList: [], needsKey: true, workspace: false, keyHeader: server.keyHeader, extraEnv: [], family: null, plan: null };
    form = blank(template, server);
    const current = role ? host.engine(role) : undefined;
    form.model = current?.kind === "provider" && current.server === server.id ? current.model : rememberedModel(server.id, role ?? "summary") ?? "";
    showForm();
    void check();
  }

  /** The server the form describes, as Proxy saves it. */
  function draft(current: Form): ProviderServer {
    const { template, existing } = current;
    if (existing) {
      const { on: _on, hasKey: _hasKey, sessions: _sessions, error: _error, elapsedSeconds: _elapsed, ...server } = existing;
      return server;
    }
    const spot = (url: string | null) => (url ? url.replace("{workspace}", current.workspace.trim()) : null);
    const custom = template.id === "other";
    return {
      id: "", template: template.id, name: current.name.trim() || template.name, icon: template.icon,
      anthropicUrl: custom ? null : spot(template.anthropicUrl),
      // A custom service speaks the OpenAI API: its address is the base of Chat Completions.
      responsesUrl: custom ? current.address.trim() || null : spot(template.responsesUrl),
      models: { opus: template.models.opus, sonnet: template.models.sonnet, haiku: template.models.haiku, codex: template.models.codex, codexReview: null, codexSubagent: null },
      port: 0, quickStart: false, keyHeader: template.keyHeader, extraHeaders: [],
      extraEnv: template.extraEnv.map(([name, value]) => ({ name, value })),
    };
  }

  /** The models of the side that the engine calls: Chat Completions, or Messages when the server has only that. */
  const listOf = (server: ProviderServer, result: ProviderTest) => (server.responsesUrl ? result.responsesModels : result.anthropicModels);

  async function check(): Promise<void> {
    const current = form;
    if (!current || current.busy) return;
    const typed = current.key.trim();
    if (current.template.needsKey && !current.existing && !typed) {
      current.error = "meetingsFormKeyMissing";
      applyForm();
      return;
    }
    const round = ++current.round;
    current.checking = true;
    current.error = null;
    current.checked = undefined;
    applyForm();
    const server = draft(current);
    const started = performance.now();
    try {
      const result = await desktop.testProvider(server, typed || null);
      if (form !== current || current.round !== round) return;
      const seconds = Math.round((performance.now() - started) / 100) / 10;
      current.checked = { ok: result.ok, models: result.ok ? listOf(server, result) : [], error: result.ok ? null : errorKey(result.error, "providerNoList"), seconds };
    } catch (error) {
      if (form !== current || current.round !== round) return;
      current.checked = { ok: false, models: [], error: errorKey(error, "providerUnreachable"), seconds: 0 };
    } finally {
      if (form === current && current.round === round) {
        current.checking = false;
        applyForm();
      }
    }
  }

  async function save(): Promise<void> {
    const current = form;
    const own = OWN_SERVERS.includes(current?.template.id ?? "");
    if (!current || current.busy || !current.checked?.ok || (!current.model && !own)) return;
    current.busy = true;
    current.error = null;
    applyForm();
    try {
      let id = current.existing?.id;
      if (!id) {
        const server = draft(current);
        server.port = (await desktop.suggestProviderPort().catch(() => null)) ?? 8900;
        id = (await desktop.saveProviderServer(server)).id;
        const typed = current.key.trim();
        if (typed) await desktop.setProviderKey(id, typed);
      }
      current.key = "";
      if (own) {
        // Its model is chosen next, from its own list, with what each one can do.
        await host.reloadServers();
        return openModels(role ?? "summary", undefined, id);
      }
      // A model typed with no job in mind is where both jobs start on this server.
      for (const job of role ? [role] : roles) remember(id, job, current.model);
      await host.reloadServers();
      dialog.close();
      if (!role) return;
      const engine = withModel(role, { kind: "provider", server: id, model: "" }, current.model);
      if (page) {
        // The open page saves it as any choice made there, so Undo takes it back.
        page.models.chosen[role] = { engine, effort: suggestedEffort(role, engine) };
        load(page.models, engine);
        keep([role]);
        showPage();
      } else host.choose(role, engine);
    } catch (error) {
      current.error = errorKey(error, "saveFailed");
      current.busy = false;
      applyForm();
    }
  }

  let formParts: { apply: () => void } | undefined;

  function showForm(): void {
    const current = form;
    if (!current) return show("add");
    view = "form";
    const { template, existing } = current;
    const custom = template.id === "other";
    heading(custom ? t("meetingsFormCustomTitle") : templateName(current));
    const row = (glyph: string, label: string, control: HTMLElement, note?: HTMLElement | string, id?: string) =>
      settingRow({ icon: glyph, label: h("label", { for: id }, label), note, class: "meetings-form-row", control });
    const field = (value: string, on: (value: string) => void, id: string, attributes: Record<string, string> = {}) => {
      const input = textField({ class: "provider-field", attributes: { id, ...attributes } }) as HTMLInputElement;
      input.value = value;
      input.addEventListener("input", () => {
        on(input.value);
        current.error = null;
      });
      return input;
    };
    const rows: HTMLElement[] = [];
    if (custom) rows.push(h("p", { class: "setting-note meetings-form-note" }, t("meetingsFormCustomNote")));
    if (!existing) {
      rows.push(row("tag", t("meetingsFormName"), field(current.name, value => (current.name = value), "meetings-form-name", { maxlength: "60" }), undefined, "meetings-form-name"));
      if (template.family) {
        const select = h("select", { id: "meetings-form-plan" }, ...templates.filter(entry => entry.family === template.family).map(entry => h("option", { value: entry.id }, entry.plan ?? entry.name)));
        select.value = template.id;
        select.addEventListener("change", () => {
          const next = templateOf(select.value);
          if (next) {
            form = { ...blank(next), name: current.name, key: current.key };
            showForm();
          }
        });
        rows.push(row("layers", t("meetingsFormPlan"), h("span", { class: "group-by-control" }, select, icon("chevron-down")), undefined, "meetings-form-plan"));
      }
      if (template.workspace) rows.push(row("building-2", t("meetingsFormWorkspace"), field(current.workspace, value => (current.workspace = value), "meetings-form-workspace", { maxlength: "63" }), undefined, "meetings-form-workspace"));
      if (custom) rows.push(row("link", t("meetingsFormAddress"), field(current.address, value => (current.address = value), "meetings-form-address", { type: "url", maxlength: "512", placeholder: "https://…/v1" }), undefined, "meetings-form-address"));
      if (template.needsKey) {
        const key = textField({ class: "provider-field", attributes: { type: "password", id: "meetings-form-key", maxlength: "4096" } }) as HTMLInputElement;
        key.value = current.key;
        // The key is checked by itself when it is pasted, and by hand with Check.
        let wait = 0;
        key.addEventListener("input", () => {
          current.key = key.value;
          current.error = null;
          current.checked = undefined;
          current.round++;
          window.clearTimeout(wait);
          if (key.value.trim()) wait = window.setTimeout(() => void check(), 700);
          applyForm();
        });
        const checkButton = actionButton({ icon: "plug-zap", label: t("meetingsFormCheck"), attributes: { id: "meetings-form-check" }, onClick: () => void check() });
        const status = h("span", { class: "meetings-form-status", role: "status" });
        rows.push(row("key-round", t("meetingsFormKey"), h("span", { class: "meetings-form-key" }, key, status, checkButton), t("meetingsFormKeyNote"), "meetings-form-key"));
      } else {
        rows.push(h("p", { class: "setting-note meetings-form-note" }, t("meetingsFormKeyNoneNeeded")));
      }
    }
    const own = OWN_SERVERS.includes(template.id);
    const modelNote = h("span", { class: "setting-note meetings-model-note" });
    const picker = new ModelPicker(t, value => {
      current.model = value;
      current.error = null;
      applyForm();
    });
    // The model of an own server is chosen after, from its list with what each can do.
    if (!own) rows.push(row("box", t("meetingsFormModel"), picker.root, modelNote));
    const status = h("p", { class: "setting-note meetings-form-error", role: "status" });
    const saveButton = actionButton({ tone: "primary", icon: "check", label: h("span", {}, t("meetingsFormSave")), class: "meetings-form-save", onClick: () => void save() });
    rows.push(status, h("div", { class: "meetings-form-actions" }, saveButton));
    body.replaceChildren(...rows);

    const statusOf = () => body.querySelector<HTMLElement>(".meetings-form-status");
    const checkOf = () => body.querySelector<HTMLButtonElement>("#meetings-form-check");
    formParts = {
      apply() {
        const checked = current.checked;
        const state = statusOf();
        if (state) {
          state.dataset.state = current.checking ? "checking" : checked ? (checked.ok ? "ok" : "bad") : "";
          state.replaceChildren(...(current.checking ? [icon("loader-circle"), h("span", {}, t("meetingsFormChecking"))]
            : checked ? [icon(checked.ok ? "check" : "circle-alert"), h("span", {}, checked.ok ? fill(t("meetingsFormChecked"), { seconds: String(checked.seconds).replace(".", host.language() === "es" ? "," : ".") }) : t(checked.error ?? "providerNoList"))]
            : []));
        }
        const button = checkOf();
        if (button) button.disabled = current.checking || current.busy || !current.key.trim();
        // The model stays closed until the key is checked, then its list comes from the service.
        const open = Boolean(checked?.ok);
        const recommended = recommendedModels(template);
        picker.set({
          label: t("meetingsFormModel"), recommended: template.responsesUrl || custom ? recommended.responses : recommended.anthropic,
          options: checked?.models ?? [], value: current.model, disabled: !open || current.busy, loading: current.checking ? t("meetingsFormChecking") : undefined,
        });
        setText(modelNote, open ? t("meetingsFormModelRead") : t("meetingsFormModelAfterKey"));
        const message = current.error ? t(current.error) : "";
        setText(status, message);
        setHidden(status, !message);
        saveButton.disabled = !open || (!current.model && !own) || current.busy;
      },
    };
    applyForm();
    host.refreshIcons();
  }

  const templateName = (current: Form) => (current.existing ? current.existing.name : current.template.family ?? current.template.name);
  function applyForm(): void {
    formParts?.apply();
  }

  // --- The window ----------------------------------------------------------------------------------------------------

  function show(next: View): void {
    window.clearTimeout(timer);
    if (next === "add") showAdd();
    else if (next === "plan") showPlan();
    else if (next === "models") showModels();
    else showForm();
    keepReading();
  }

  /** While a sign-in waits, the state is read again, and the window follows it. A sign-in that ended well closes it. */
  function keepReading(): void {
    window.clearTimeout(timer);
    if (!dialog.isOpen()) return;
    const state = host.state();
    const waiting = state?.plans.flow && !state.plans.flow.failed;
    if (!waiting && !(signing && view === "plan")) return;
    timer = window.setTimeout(() => {
      host.refresh().then(() => {
        if (!dialog.isOpen()) return;
        const plans = host.state()?.plans;
        // The sign-in ended well: the person chooses the model that writes with the plan.
        if (signing && plans?.[signing].signedIn && !plans.flow) {
          const plan = signing;
          signing = undefined;
          fromCatalog = false;
          openModels("summary", plan);
          return;
        }
        if (view === "plan") show(view);
        else keepReading();
      }).catch(() => keepReading());
    }, 1000);
  }

  /** One step back: from a sign-in or a form of the catalog to the catalog (a sign-in that waits is given up), from the rest out of the window. */
  function leave(): void {
    if (!fromCatalog || view === "add") {
      dialog.close();
      return;
    }
    if (signing) void desktop.cancelMeetingPlanSignIn().catch(() => {});
    signing = undefined;
    form = undefined;
    models = undefined;
    show("add");
  }
  back.addEventListener("click", leave);
  // The person signs in on a page outside the app. When this window gets the focus back, they may have just finished: ask the service now.
  window.addEventListener("focus", () => {
    if (!dialog.isOpen() || view !== "plan" || !signing) return;
    void desktop.pollMeetingPlanSignIn().catch(() => {});
  });

  /** Opens the window on a view; the catalog of providers loads first. */
  function openWith(from: HTMLElement, forRole: MeetingRole | undefined, first: () => void): void {
    trigger = from;
    role = forRole;
    form = undefined;
    fromCatalog = false;
    dialog.open(from, undefined);
    void (async () => {
      if (templates.length === 0) templates = await desktop.getProviderTemplates().catch(() => []);
      await host.reloadServers();
      first();
      // The window is modal: when nothing in it has the focus, the first control does, and the tab order runs from there.
      const window = document.getElementById("meetings-engine-window");
      if (dialog.isOpen() && window && !window.contains(document.activeElement)) {
        body.querySelector<HTMLElement>("input:not(:disabled), select:not(:disabled), button:not(:disabled)")?.focus({ preventScroll: true });
      }
    })();
  }

  const api = {
    /** "Agregar motor": the catalog of plans and providers. With a job, a provider saved there becomes its engine. */
    openAdd(from: HTMLElement, forRole?: MeetingRole, template?: string): void {
      openWith(from, forRole, () => {
        const entry = template ? templates.find(item => item.id === template) : undefined;
        if (entry) openForm(entry);
        else show("add");
      });
    },
    /** The sign-in of a plan. */
    openSignIn(from: HTMLElement, plan: MeetingPlan): void {
      openWith(from, undefined, () => startSignIn(plan));
    },
    /** The page of the models of the two jobs, on the one that `role` names. With a plan, both jobs move to it. */
    openModels(plan?: MeetingPlan, role: MeetingRole = "summary"): void {
      void host.reloadServers().then(() => openModels(role, plan));
    },
    /** An engine of a provider with one of its models, marked when it is a suggested one of the job. */
    engineWith: (role: MeetingRole, server: string, model: string): MeetingEngine => withModel(role, { kind: "provider", server, model: "" }, model),
    /** The settings changed: the page shows them again when the change was not its own (a save that failed, a model removed elsewhere). */
    sync(): void {
      if (!page || sameProfiles(page.saved, savedProfiles())) return;
      page.saved = savedProfiles();
      page.steps = [];
      showSaved();
    },
    /** Back from the page of the models to the settings. */
    closePage(): void {
      page = undefined;
      host.closePage();
    },
    /** The person left the page of the models. */
    leavePage(): void {
      page = undefined;
    },
    /** "Procesar de nuevo" / "Regenerar": the model and effort for one run, and what is done again. Nothing is saved. */
    openRun,
    /** The model of a server that Proxy lists: its form asks for the model, and the job gets the engine when it is saved. */
    openServer(from: HTMLElement, forRole: MeetingRole, server: ProviderServerState): void {
      openWith(from, forRole, () => openExisting(server));
    },
    /** The state or the servers changed while the window is open: the sign-in shows it. */
    update(): void {
      page?.apply?.();
      if (dialog.isOpen() && (view === "add" || view === "plan")) show(view);
      else if (dialog.isOpen() && view === "models") applyModels();
    },
    /** Sets every word again after a change of language. */
    retranslate(): void {
      if (page) showPage();
      if (dialog.isOpen()) show(view);
    },
    close(): void {
      signing = undefined;
      dialog.close();
    },
    isOpen: () => dialog.isOpen(),
    trigger: () => trigger,
  };
  mounted = api;
  return api;
}

export type EnginePicker = ReturnType<typeof mountEnginePicker>;

/** The picker of this page, once Settings mounted it: another view opens the window of a run with it. */
let mounted: EnginePicker | undefined;

/** Opens the window of one run of the summary (`RunOptions`). Answers false when the page has no picker. */
export function openRunFor(from: HTMLElement, options: RunOptions): boolean {
  if (!mounted) return false;
  mounted.openRun(from, options);
  return true;
}
