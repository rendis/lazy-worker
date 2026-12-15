import {
  desktop, type MeetingEffort, type MeetingEngine, type MeetingModel, type MeetingPlan, type MeetingProfile, type MeetingRole, type MeetingsState, type ProviderServer,
  type ProviderServerState, type ProviderTemplate, type ProviderTest,
} from "../bridge/desktop";
import { anyIcon } from "../ui/cards";
import { fill, h, icon, setText } from "../ui/dom";
import type { Language, Message } from "../i18n/messages";
import { errorKey, ModelPicker, recommendedModels } from "../ui/model-picker";
import { actionButton, chip as chipOf, copyButton, segments, settingRow, textField } from "../ui/ui";
import { mountWindow } from "../ui/windows";
import { setHidden } from "../ui/motion";
import { effortFor, modelLabel, usageText } from "./meeting-plans";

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
  /** Saves the engine and the effort of both jobs at once. */
  useProfiles(profiles: Record<MeetingRole, MeetingProfile>): void;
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
/** What the model view holds: the list of the plan, and the model and effort chosen for each job. */
type Models = {
  plan: MeetingPlan;
  list?: MeetingModel[];
  error?: Message;
  chosen: Record<MeetingRole, { model: string; effort: MeetingEffort | null }>;
  apply?: () => void;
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
      body.replaceChildren();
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

  const templateOf = (id: string) => templates.find(entry => entry.id === id);

  function heading(text: string): void {
    setText(title, text);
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
        icon: anyIcon(planGlyph[plan]), label: t(plan === "chatgpt" ? "meetingsEngineChatgpt" : "meetingsEngineCopilot").split(" · ")[0],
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

  const planName = (plan: MeetingPlan) => t(plan === "chatgpt" ? "meetingsEngineChatgpt" : "meetingsEngineCopilot").split(" · ")[0];
  const roles = ["summary", "format"] as const;

  /** Opens the list of a plan. What each job uses now is chosen; a job on another engine gets the suggestion. */
  function openModels(plan: MeetingPlan): void {
    const current = { plan, chosen: { summary: { model: "", effort: null }, format: { model: "", effort: null } } } as Models;
    models = current;
    host.refreshUsage();
    showModels();
    desktop.listMeetingModels({ plan }).then(list => {
      if (models !== current) return;
      current.list = list;
      const suggested = host.state()?.suggested;
      for (const role of roles) {
        const saved = host.profile(role);
        const mine = saved.engine.kind === "plan" && saved.engine.plan === plan ? saved : undefined;
        const wanted = suggested?.[role][plan] ?? "";
        // A list with costs comes the cheapest first, and the live text is a light job: it takes the cheapest.
        const light = role === "format" && list[0]?.cost ? list[0].id : undefined;
        const id = (mine && mine.engine.kind === "plan" ? mine.engine.model : undefined) ?? light ?? wanted;
        const model = list.find(entry => entry.id === id) ?? list.find(entry => entry.id === wanted) ?? list[0];
        current.chosen[role] = { model: model.id, effort: effortFor(model, mine?.effort ?? null, suggested?.effort[role][plan] ?? "low") };
      }
      if (view === "models") showModels();
    }, (error: unknown) => {
      if (models !== current) return;
      current.error = typeof error === "string" ? errorKey(error, "meetingsEngineFailed") : "meetingsEngineFailed";
      if (error === "meetingsEngineSignedOut") void host.refresh().catch(() => {});
      if (view === "models") showModels();
    });
  }

  function saveModels(): void {
    const current = models;
    if (!current?.list) return;
    const profile = (role: MeetingRole): MeetingProfile => ({ engine: { kind: "plan", plan: current.plan, model: current.chosen[role].model }, effort: current.chosen[role].effort });
    host.useProfiles({ summary: profile("summary"), format: profile("format") });
    dialog.close();
  }

  const effortWords = [["low", "meetingsEffortLow"], ["medium", "meetingsEffortMedium"], ["high", "meetingsEffortHigh"]] as const;

  function showModels(): void {
    const current = models;
    if (!current) return show("add");
    view = "models";
    heading(fill(t("meetingsModelsTitle"), { plan: planName(current.plan) }));
    const usage = h("p", { class: "setting-note meetings-plan-state meetings-plan-usage" }, icon("gauge"), h("span"));
    const parts: HTMLElement[] = [h("p", { class: "setting-note meetings-engine-about" }, t("meetingsModelsNote")), usage];
    const applies: (() => void)[] = [() => {
      const words = usageText(host.state()?.plans[current.plan].usage, t, host.language());
      setText(usage.lastElementChild as HTMLElement, words);
      setHidden(usage, !words);
    }];
    if (!current.list) {
      parts.push(current.error
        ? h("p", { class: "setting-note meetings-plan-state", "data-tone": "bad", role: "status" }, icon("circle-alert"), h("span", {}, t(current.error)))
        : h("p", { class: "setting-note meetings-plan-state", "data-waiting": "", role: "status" }, icon("loader-circle"), h("span", {}, t("meetingsModelsLoading"))));
      if (current.error) {
        parts.push(h("div", { class: "meetings-form-actions" }, actionButton({ icon: "rotate-ccw", label: t("meetingsPlanRetry"), tone: "primary", onClick: () => openModels(current.plan) })));
      }
    } else {
      const list = current.list;
      const suggested = host.state()?.suggested;
      const priced = list.some(entry => entry.cost);
      if (priced) parts.push(h("p", { class: "setting-note meetings-engine-about" }, t("meetingsModelsCostNote")));
      for (const role of roles) {
        const chosen = current.chosen[role];
        const titleId = `meetings-models-${role}`;
        const title = h("h3", { class: "section-label meetings-group-head", id: titleId }, h("span", {}, t(role === "summary" ? "meetingsModelsSummary" : "meetingsModelsFormat")));
        // The effort of the chosen model: its levels take input, the others wait, and a model with none says so.
        const group = segments({ name: "effort", fit: true, class: "meetings-choice meetings-models-effort", label: t("meetingsEffort"), choices: effortWords.map(([value, word]) => ({ value, label: t(word) })) });
        const levels = [...group.querySelectorAll("button")];
        const none = h("span", { class: "setting-note" });
        levels.forEach((button, at) => button.addEventListener("click", () => {
          chosen.effort = effortWords[at][0];
          applyModels();
        }));
        const effortRow = settingRow({ icon: "brain", label: h("span", {}, t("meetingsEffort")), note: none, class: "meetings-form-row", control: group });
        const pick = (id: string) => {
          const model = list.find(entry => entry.id === id);
          chosen.model = id;
          chosen.effort = effortFor(model, chosen.effort, suggested?.effort[role][current.plan] ?? "low");
          applyModels();
        };
        // Both jobs choose the same way: one menu of the plan's models, each with what it costs, the suggested one marked.
        const select = h("select", { "aria-labelledby": titleId }, ...list.map(model => h("option", { value: model.id },
          [modelLabel(model, t, host.language()), role === "summary" && model.id === suggested?.summary[current.plan] ? t("meetingsModelSuggested") : ""].filter(Boolean).join(" · "))));
        select.addEventListener("change", () => pick(select.value));
        const control = settingRow({
          icon: "box", label: h("span", {}, t("meetingsModel")), note: t(role === "summary" ? "meetingsSummaryEngineNote" : "meetingsFormatNote"),
          class: "meetings-form-row meetings-models-select", control: h("span", { class: "group-by-control" }, select, icon("chevron-down")),
        });
        const mark = () => { if (document.activeElement !== select) select.value = chosen.model; };
        parts.push(title, control, effortRow);
        applies.push(() => {
          mark();
          const takes = list.find(entry => entry.id === chosen.model)?.efforts ?? [];
          levels.forEach((button, at) => {
            const value = effortWords[at][0];
            button.setAttribute("aria-pressed", String(chosen.effort === value));
            button.disabled = !takes.includes(value);
          });
          setText(none, takes.length ? "" : t("meetingsEffortNone"));
        });
      }
      const use = actionButton({ tone: "primary", icon: "check", label: h("span", {}, t("meetingsModelsUse")), onClick: saveModels });
      parts.push(h("div", { class: "meetings-form-actions meetings-models-foot" }, use));
    }
    current.apply = () => { for (const apply of applies) apply(); };
    body.replaceChildren(...parts);
    applyModels();
    host.refreshIcons();
  }

  function applyModels(): void {
    models?.apply?.();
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
    if (!current || current.busy || !current.checked?.ok || !current.model) return;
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
      remember(id, current.model);
      if (role) host.choose(role, { kind: "provider", server: id, model: current.model });
      current.key = "";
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
    const modelNote = h("span", { class: "setting-note meetings-model-note" });
    const picker = new ModelPicker(t, value => {
      current.model = value;
      current.error = null;
      applyForm();
    });
    rows.push(row("box", t("meetingsFormModel"), picker.root, modelNote));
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
        saveButton.disabled = !open || !current.model || current.busy;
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
          openModels(plan);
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
    })();
  }

  return {
    /** "Agregar motor": the catalog of plans and providers. With a job, a provider saved there becomes its engine. */
    openAdd(from: HTMLElement, forRole?: MeetingRole): void {
      openWith(from, forRole, () => show("add"));
    },
    /** The sign-in of a plan. */
    openSignIn(from: HTMLElement, plan: MeetingPlan): void {
      openWith(from, undefined, () => startSignIn(plan));
    },
    /** The model and effort of a plan that is signed in, for both jobs. */
    openModels(from: HTMLElement, plan: MeetingPlan): void {
      openWith(from, undefined, () => openModels(plan));
    },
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
}

export type EnginePicker = ReturnType<typeof mountEnginePicker>;
