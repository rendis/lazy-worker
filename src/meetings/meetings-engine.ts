import {
  desktop, type MeetingBalance, type MeetingEffort, type MeetingEngine, type MeetingModel, type MeetingPlan, type MeetingProfile, type MeetingRole, type MeetingsState, type ProviderServer,
  type ProviderServerState, type ProviderTemplate, type ProviderTest,
} from "../bridge/desktop";
import { anyIcon } from "../ui/cards";
import { fill, h, icon, setText } from "../ui/dom";
import type { Language, Message } from "../i18n/messages";
import { errorKey, ModelPicker, recommendedModels } from "../ui/model-picker";
import { actionButton, chip as chipOf, copyButton, iconButton, notice, segments, settingRow, textField, tip } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { durations, reducedMotion, setHidden } from "../ui/motion";
import { runSpend, runTokens } from "./run-estimate";

/** The least context each job takes from a model of the person's own server (`engine/own.rs`). */
const OWN_SUMMARY_CONTEXT = 16_384;
const OWN_FORMAT_CONTEXT = 4_096;
/** The person's own servers: their models are read with what each can do, in the models window, never a list of ours. */
const OWN_SERVERS = ["ollama", "lmstudio"];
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
  /** Asks the plans how much of each is left; the state follows. */
  refreshUsage(): void;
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
  /** What is left on the account of each engine that says it (OpenRouter), once read. */
  balances: Map<string, MeetingBalance | null>;
  apply?: () => void;
  /** One run of the summary: the view chooses for it and saves nothing. */
  run?: RunOptions & { redo: RunRedo };
};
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

/** The model that the person used with each server of Proxy, so choosing it again needs no search. */
const remembered = "lazy-worker.meetings.models";
export function rememberedModels(): Record<string, string> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(remembered) ?? "{}");
    return value && typeof value === "object" ? value as Record<string, string> : {};
  } catch {
    return {};
  }
}
export function remember(server: string, model: string): void {
  try {
    localStorage.setItem(remembered, JSON.stringify({ ...rememberedModels(), [server]: model }));
  } catch {
    // Without storage the next choice asks again.
  }
}

export const planGlyph: Record<MeetingPlan, string> = { chatgpt: "openai", copilot: "githubcopilot" };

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
      afterUse = undefined;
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
  let models: Models | undefined;
  /** What to do once the person chose models and pressed "Usar estos modelos" (the view that opened the picker asked for it). */
  let afterUse: (() => void) | undefined;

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
      h("div", { class: "provider-templates" }, planChip("chatgpt"), planChip("copilot")),
      h("div", { class: "provider-templates meetings-catalog" }, ...chips),
    );
    host.refreshIcons();
  }

  // --- The sign-in of a plan -----------------------------------------------------------------------------------------

  function startSignIn(plan: MeetingPlan): void {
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
  const roles = ["format", "summary"] as const;
  const roleIcon: Record<MeetingRole, string> = { format: "type", summary: "sparkles" };
  const keyOf = (engine: MeetingEngine) => (engine.kind === "unset" ? "unset" : engine.kind === "plan" ? `plan:${engine.plan}` : `provider:${engine.server}`);
  const sourceOf = (engine: MeetingEngine) => (engine.kind === "plan" ? { plan: engine.plan } : engine.kind === "provider" ? { server: engine.server } : undefined);
  const engineName = (engine: MeetingEngine) => (engine.kind === "unset" ? t("meetingsEngineNone") : engine.kind === "plan" ? planName(engine.plan)
    : host.servers().find(server => server.id === engine.server)?.name ?? engine.server);
  const modelOf = (engine: MeetingEngine) => (engine.kind === "unset" ? "" : engine.model ?? "");
  const suggestedEffort = (role: MeetingRole, engine: MeetingEngine): MeetingEffort => (engine.kind === "plan" ? host.state()?.suggested.effort[role][engine.plan] ?? "low" : "low");
  /** The model that the app suggests for a job on an engine: the cheapest of a list with costs for the live text, a light job; else the one of the plan. */
  const suggestedModel = (role: MeetingRole, engine: MeetingEngine, list: MeetingModel[]) => (engine.kind !== "plan" ? undefined
    : role === "format" && list[0]?.cost ? list[0].id : host.state()?.suggested[role][engine.plan]);

  /**
   * Opens the model and effort of the two jobs, on the one that `role` names. With a plan, as after its sign-in, both
   * jobs move to that plan; a job that was on it keeps its model.
   */
  function openModels(role: MeetingRole, plan?: MeetingPlan, server?: string): void {
    const current: Models = { role, chosen: { summary: { ...host.profile("summary") }, format: { ...host.profile("format") } }, lists: new Map(), dearFirst: false, freeOnly: false, effortOnly: false, balances: new Map() };
    // A server of the person's own: the job moves to it, and the window lists its models with what each can do.
    if (server) {
      const engine = current.chosen[role].engine;
      if (engine.kind !== "provider" || engine.server !== server) current.chosen[role] = { engine: { kind: "provider", server, model: "" }, effort: null };
    }
    if (plan) {
      for (const job of roles) {
        const engine = current.chosen[job].engine;
        if (engine.kind !== "plan" || engine.plan !== plan) current.chosen[job] = { engine: { kind: "plan", plan }, effort: null };
      }
    }
    models = current;
    host.refreshUsage();
    for (const job of roles) load(current, current.chosen[job].engine);
    showModels();
  }

  /** Reads the list of an engine once, then gives each job on it a model of that list. */
  function load(current: Models, engine: MeetingEngine): void {
    const from = sourceOf(engine);
    const key = keyOf(engine);
    if (!from || current.lists.has(key)) return settle(current);
    current.lists.set(key, {});
    desktop.listMeetingModels(from).then(list => {
      current.lists.set(key, { list });
      settle(current);
      // OpenRouter says what is left on the account: its credits and the free requests of the day.
      if ("server" in from && from.server && list.some(model => model.router)) {
        void desktop.getMeetingBalance(from.server).then(balance => {
          current.balances.set(key, balance);
          if (models === current) applyModels();
        }, () => {});
      }
      if (models === current && view === "models") showModels();
    }, (error: unknown) => {
      current.lists.set(key, { error: typeof error === "string" ? errorKey(error, "meetingsEngineFailed") : "meetingsEngineFailed" });
      if (error === "meetingsEngineSignedOut") void host.refresh().catch(() => {});
      if (models === current && view === "models") showModels();
    });
  }

  /** A job with no model, or with one that its engine does not list, takes the suggested one, else the first; its effort follows the model. */
  function settle(current: Models): void {
    for (const job of roles) {
      const chosen = current.chosen[job];
      const engine = chosen.engine;
      const list = current.lists.get(keyOf(engine))?.list;
      if (engine.kind === "unset" || !list?.length) continue;
      const wanted = modelOf(engine) || (engine.kind === "provider" ? rememberedModels()[engine.server] : undefined);
      // A model that the person typed for a server stays, even when the list does not hold it.
      if (engine.kind === "provider" && engine.model) continue;
      // A model of the person's own server that cannot do the job is never taken for it, nor one of OpenRouter that keeps the
      // prompt while the person asks for zero retention.
      const usable = list.filter(entry => !entry.own?.[job] && !keepsPrompt(entry));
      const model = usable.find(entry => entry.id === wanted) ?? usable.find(entry => entry.id === suggestedModel(job, engine, list)) ?? usable[0];
      if (!model) continue;
      current.chosen[job] = { engine: { ...engine, model: model.id }, effort: effortFor(model, chosen.effort, suggestedEffort(job, engine)) };
    }
  }

  /** An OpenRouter model with no endpoint of zero data retention, while the person asks for it: it is not listed, nor taken. */
  const keepsPrompt = (model: MeetingModel | undefined) => host.zeroRetention() && model?.router?.zdr === false;
  /** Whether a job can be saved as chosen: a server needs its model, and with zero retention asked one that keeps no prompt. */
  const ready = (profile: MeetingProfile) => {
    const engine = profile.engine;
    if (engine.kind === "plan") return true;
    if (engine.kind !== "provider" || !engine.model) return false;
    return !keepsPrompt(models?.lists.get(keyOf(engine))?.list?.find(entry => entry.id === engine.model));
  };

  function saveModels(): void {
    const current = models;
    if (!current) return;
    if (current.run) {
      const { run } = current;
      const chosen = current.chosen.summary;
      if (!ready(chosen) || !Object.values(run.redo).some(Boolean)) return;
      dialog.close();
      run.run(chosen, { ...run.redo });
      return;
    }
    const next = { summary: host.profile("summary"), format: host.profile("format") };
    for (const job of roles) {
      const chosen = current.chosen[job];
      if (!ready(chosen)) continue;
      if (chosen.engine.kind === "provider") remember(chosen.engine.server, chosen.engine.model);
      next[job] = chosen;
    }
    host.useProfiles(next);
    const after = afterUse;
    dialog.close();
    after?.();
  }

  const effortWords = [["low", "meetingsEffortLow"], ["medium", "meetingsEffortMedium"], ["high", "meetingsEffortHigh"]] as const;

  /** Draws the view again and puts the focus back on the control that changed it. */
  function redraw(focus: string): void {
    showModels();
    body.querySelector<HTMLElement>(`[data-models-focus="${focus}"]`)?.focus();
  }

  function showModels(): void {
    const current = models;
    if (!current) return show("add");
    view = "models";
    const run = current.run;
    heading(run ? run.title : t("meetingsModelChange"), run ? "refresh-cw" : "sliders-horizontal");
    const role = run ? "summary" : current.role;
    const chosen = current.chosen[role];
    const engine = chosen.engine;

    // The job: both choose the same way, one at a time.
    const jobs = segments({ name: "job", fit: true, icons: true, class: "meetings-choice meetings-models-jobs", label: t("meetingsModelChange"), choices: roles.map(job => ({ value: job, icon: roleIcon[job], label: t(job === "summary" ? "meetingsModelsSummary" : "meetingsModelsFormat") })) });
    [...jobs.querySelectorAll("button")].forEach((button, at) => {
      button.setAttribute("aria-pressed", String(roles[at] === role));
      button.setAttribute("data-models-focus", `job:${roles[at]}`);
      button.addEventListener("click", () => {
        current.role = roles[at];
        redraw(`job:${roles[at]}`);
      });
    });

    // Who does it: the plans that are signed in and the providers that can answer.
    const engines: MeetingEngine[] = [];
    for (const plan of ["chatgpt", "copilot"] as const) if (host.state()?.plans[plan].signedIn) engines.push({ kind: "plan", plan });
    for (const server of host.servers()) if (host.usable(server)) engines.push({ kind: "provider", server: server.id, model: "" });
    if (!engines.some(entry => keyOf(entry) === keyOf(engine))) engines.unshift(engine);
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
    const parts: HTMLElement[] = run ? [...runHead(run, current), h("h3", { class: "section-label meetings-group-head" }, h("span", {}, t("runWho")), h("span", { class: "meetings-run-once" }, t("runOnce"))), whoRow] : [jobs, whoRow];
    current.apply = () => {
      const now = current.chosen[current.role].engine;
      const balance = now.kind === "provider" ? current.balances.get(keyOf(now)) : undefined;
      setText(usage, now.kind === "plan" ? usageText(host.state()?.plans[now.plan].usage, t, host.language()) : balance ? balanceText(balance, t, host.language()) : "");
    };

    // The window keeps one size whatever the engine: the search, the list box and the effort are always there. While a
    // list loads, or with no engine chosen, the box says so in its middle, and the search and the effort wait.
    const listed = current.lists.get(keyOf(engine));
    const list = engine.kind === "unset" ? undefined : listed?.list;
    const picked = modelOf(engine);
    const suggested = list ? suggestedModel(role, engine, list) : undefined;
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
        model.id === suggested ? suggestedMark(model, suggestedEffort(role, engine)) : undefined,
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
    if (run && engine.kind === "unset") parts.push(status!);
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
    let foot: HTMLElement[] = [];
    if (run) foot = runFoot(run, current, list?.find(entry => entry.id === picked));
    else {
      const use = actionButton({ tone: "primary", icon: "check", label: h("span", {}, t("meetingsModelsUse")), onClick: saveModels });
      parts.push(h("div", { class: "meetings-form-actions meetings-models-foot" }, use));
    }
    // A run's action stays at the foot of the window, outside what scrolls.
    if (run) body.replaceChildren(h("div", { class: "meetings-engine-scroll" }, ...parts), ...foot);
    else body.replaceChildren(...parts);
    // A run keeps one scroll, the window's own: its list shows every row (`meetings.css`).
    if (!run) wholeRows(box);
    applyModels();
    host.refreshIcons();
  }

  /** Why a model of the person's own server cannot do a job, in their words. */
  function ownBlocked(code: string, job: MeetingRole): string {
    if (code === "meetingsOwnShortContext") return fill(t("meetingsOwnNeeds"), { count: contextWords(job === "summary" ? OWN_SUMMARY_CONTEXT : OWN_FORMAT_CONTEXT) });
    return t(code === "meetingsOwnNotText" ? "meetingsOwnNotTextShort" : code as Message);
  }

  /** A context in thousands of tokens: "262 K". */
  function contextWords(tokens: number): string {
    return `${Math.round(tokens / 1024).toLocaleString(host.language())} K`;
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
    const rows = ([["summary", "sparkles", "runRedoSummary", "runRedoSummaryHint"], ["classify", "shapes", "runRedoClassify", "runRedoClassifyHint"], ["title", "text-cursor-input", "runRedoTitle", "runRedoTitleHint"]] as const).map(([key, glyph, words, hint]) => {
      const input = h("input", { type: "checkbox", "data-models-focus": `redo:${key}` });
      input.checked = run.redo[key];
      input.disabled = run.fixed?.[key] !== undefined;
      input.addEventListener("change", () => {
        run.redo[key] = input.checked;
        // The title is proposed by the summary and by the classification: with neither there is none to propose.
        if (!run.redo.summary && !run.redo.classify) run.redo.title = false;
        if (key === "title" && input.checked && !run.redo.summary && !run.redo.classify) run.redo.summary = true;
        if (current === models) redraw(`redo:${key}`);
      });
      return h("label", { class: "meetings-run-option", "data-checked": String(input.checked) }, input, icon(glyph), h("span", { class: "meetings-run-option-words" }, h("span", { class: "meetings-run-option-name" }, t(words)), h("span", { class: "meetings-run-option-hint" }, t(hint))));
    }).filter((_, index) => run.redo.trial !== true || index === 0);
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

  /**
   * The list of models shows whole rows only: its height drops to the last row that fits, and the chosen model shows in
   * the middle without a scroll of the person, inside the list only, so the window keeps its top. Rows snap (`meetings.css`).
   */
  function wholeRows(box: HTMLElement): void {
    // The rows that a filter folds away take no room; the names of the price columns stay on top.
    const rows = [...box.querySelectorAll<HTMLElement>(".meetings-model")].filter(row => !row.hidden);
    if (rows.length < 2) return;
    box.style.removeProperty("height");
    const style = getComputedStyle(box);
    const head = box.querySelector<HTMLElement>(".meetings-model-head")?.offsetHeight ?? 0;
    const pad = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom) + head;
    const frame = parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth);
    const gap = parseFloat(style.rowGap) || 0;
    // Offsets, not boxes: the window may still be scaling in.
    const step = rows[1].offsetTop - rows[0].offsetTop;
    if (step <= 0) return;
    const fit = Math.max(2, Math.min(rows.length, Math.floor((box.clientHeight - pad + gap) / step)));
    box.style.height = `${fit * step - gap + pad + frame}px`;
    const chosen = rows.findIndex(row => row.getAttribute("aria-selected") === "true");
    box.scrollTop = chosen < 0 ? 0 : Math.max(0, Math.min(chosen - Math.floor((fit - 1) / 2), rows.length - fit)) * step;
  }

  /** The end of a run: the warning of an edited summary, the note that nothing is saved, the estimate, and the action. */
  function runFoot(run: NonNullable<Models["run"]>, current: Models, model: MeetingModel | undefined): HTMLElement[] {
    const engine = current.chosen.summary.engine;
    const language = host.language();
    const spend = runSpend(engine.kind, model, run.chars, run.redo);
    const count = (n: number) => n.toLocaleString(language, { maximumFractionDigits: 1 });
    const words = spend.kind === "free" ? t("runFree") : spend.kind === "included" ? t("runIncluded")
      : spend.kind === "uses" ? (spend.uses === 1 ? t("runUse") : fill(t("runUses"), { count: count(spend.uses) }))
      : spend.kind === "dollars" ? fill(t("runDollars"), { amount: spend.dollars.toLocaleString(language, { style: "currency", currency: "USD", minimumFractionDigits: 2, maximumFractionDigits: spend.dollars < 0.01 ? 3 : 2 }) })
      : spend.kind === "calls" ? (spend.calls === 1 ? t("runCall") : fill(t("runCalls"), { count: count(spend.calls) })) : "";
    const { input, output } = runTokens(run.chars, run.redo);
    const detail = fill(t("runTokensTip"), { input: count(input), output: count(output) });
    const estimate = tip({ text: detail, class: "setting-note meetings-run-estimate", attributes: { tabindex: "0", "aria-label": `${words}. ${detail}` } }, h("span", {}, words));
    const cancel = iconButton({ icon: "x", label: t("cancel"), class: "meetings-run-cancel", onClick: () => dialog.close() });
    const go = actionButton({ tone: "primary", icon: run.redo.trial ? "flask-conical" : "refresh-cw", label: h("span", {}, run.redo.trial ? t("runTrialAction") : run.action), onClick: saveModels });
    go.disabled = !ready(current.chosen.summary) || (!run.redo.summary && !run.redo.classify);
    return [h("div", { class: "meetings-run-foot" }, estimate, cancel.root, go)];
  }

  /** Opens the model view for one run of the summary of a meeting: the saved profile chosen first, nothing saved. */
  function openRun(from: HTMLElement, options: RunOptions): void {
    openWith(from, undefined, () => {
      const current: Models = {
        role: "summary", chosen: { summary: { ...host.profile("summary") }, format: { ...host.profile("format") } }, lists: new Map(), dearFirst: false, freeOnly: false, effortOnly: false, balances: new Map(),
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
    form.model = current?.kind === "provider" && current.server === server.id ? current.model : rememberedModels()[server.id] ?? "";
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
      remember(id, current.model);
      if (role) host.choose(role, { kind: "provider", server: id, model: current.model });
      await host.reloadServers();
      dialog.close();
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
    /** The model and effort of the two jobs, on the one that `role` names. With a plan, both jobs move to it. */
    openModels(from: HTMLElement, plan?: MeetingPlan, role: MeetingRole = "summary", after?: () => void): void {
      openWith(from, undefined, () => openModels(role, plan));
      afterUse = after;
    },
    /** "Procesar de nuevo" / "Regenerar": the model and effort for one run, and what is done again. Nothing is saved. */
    openRun,
    /** The model of a server that Proxy lists: its form asks for the model, and the job gets the engine when it is saved. */
    openServer(from: HTMLElement, forRole: MeetingRole, server: ProviderServerState): void {
      openWith(from, forRole, () => openExisting(server));
    },
    /** The state or the servers changed while the window is open: the sign-in shows it. */
    update(): void {
      if (dialog.isOpen() && (view === "add" || view === "plan")) show(view);
      else if (dialog.isOpen() && view === "models") applyModels();
    },
    /** Sets every word again after a change of language. */
    retranslate(): void {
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

/** The picker of this page, once Settings mounted it: another view asks it for the model of a job and says what to do after. */
let mounted: EnginePicker | undefined;

/**
 * Opens the model and effort picker of the summaries (the real one of Settings) from `from`, and runs `after` when the person
 * uses the models they chose. Answers false when the page has no picker (it is not mounted).
 */
export function openModelsFor(from: HTMLElement, after?: () => void, role: MeetingRole = "summary"): boolean {
  if (!mounted) return false;
  mounted.openModels(from, undefined, role, after);
  return true;
}

/** Opens the window of one run of the summary (`RunOptions`). Answers false when the page has no picker. */
export function openRunFor(from: HTMLElement, options: RunOptions): boolean {
  if (!mounted) return false;
  mounted.openRun(from, options);
  return true;
}
