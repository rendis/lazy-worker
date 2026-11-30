import {
  desktop, type MeetingEngine, type MeetingPlan, type MeetingRole, type MeetingsState, type ProviderServer, type ProviderServerState, type ProviderTemplate,
  type ProviderTest,
} from "./desktop";
import { anyIcon } from "./cards";
import { fill, h, icon, setText } from "./dom";
import { formatBytes } from "./files";
import type { Language, Message } from "./messages";
import { errorKey, ModelPicker, recommendedModels } from "./providers";
import { iconAction, percent } from "./meetings-models";
import { mountWindow } from "./windows";

/**
 * The window that picks the AI engine (mockups 12 to 15): the plans that sign in inside the app, the provider servers
 * that Proxy also lists, Gemma 4 E4B on this device, and "Agregar proveedor" with the catalog of Proxy. It has four
 * views that swap in the one window: the list, the catalog, the form of a provider, and the sign-in of a plan.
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
  state(): MeetingsState | undefined;
  /** Reads the state of the device again, which a sign-in or a download changes. */
  refresh(): Promise<void>;
  /** The provider servers of this device, as of the last read. */
  servers(): ProviderServerState[];
  reloadServers(): Promise<void>;
};

type View = "list" | "add" | "form" | "plan";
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
function rememberedModels(): Record<string, string> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(remembered) ?? "{}");
    return value && typeof value === "object" ? value as Record<string, string> : {};
  } catch {
    return {};
  }
}
function remember(server: string, model: string): void {
  try {
    localStorage.setItem(remembered, JSON.stringify({ ...rememberedModels(), [server]: model }));
  } catch {
    // Without storage the next choice asks again.
  }
}

const planGlyph: Record<MeetingPlan, string> = { chatgpt: "openai", copilot: "githubcopilot" };

export function mountEnginePicker(host: EnginePickerHost) {
  const t = host.translate;
  const shell = document.getElementById("meetings-engine-window")!;
  const body = document.getElementById("meetings-engine-body")!;
  const title = document.getElementById("meetings-engine-title")!;
  const back = document.getElementById("meetings-engine-back") as HTMLButtonElement;
  const dialog = mountWindow(shell, document.getElementById("meetings-engine-close") ?? undefined, {
    escape: () => (view !== "list" ? (leave(), true) : false),
    // What was typed goes with the window: the key, the name, and a sign-in that waits.
    onClose: () => {
      window.clearTimeout(timer);
      if (signing) void desktop.cancelMeetingPlanSignIn().catch(() => {});
      signing = undefined;
      form = undefined;
      body.replaceChildren();
    },
  });

  let view: View = "list";
  /** The job whose engine the window picks. */
  let role: MeetingRole = "summary";
  let templates: ProviderTemplate[] = [];
  let form: Form | undefined;
  let planShown: MeetingPlan | undefined;
  let timer = 0;
  let trigger: HTMLElement | undefined;
  /** The plan whose sign-in this window started, so it is chosen when the sign-in ends. */
  let signing: MeetingPlan | undefined;

  const size = (bytes: number) => formatBytes(bytes, host.language());
  const templateOf = (id: string) => templates.find(entry => entry.id === id);

  function heading(text: string): void {
    setText(title, text);
    back.hidden = view === "list";
    back.setAttribute("aria-label", t("meetingsEngineBack"));
  }

  // --- The list ------------------------------------------------------------------------------------------------------

  /** A line of the list: a radio, a mark, the name, and what is at its end. */
  function item(glyph: HTMLElement, name: string, end: HTMLElement | string | undefined, selected: boolean, pick?: () => void, note?: string): HTMLElement {
    const label = h("span", { class: "option-text" }, h("span", { class: "setting-label meetings-item-name" }, name), note && h("span", { class: "setting-note" }, note));
    const content = [h("span", { class: "meetings-radio", "aria-hidden": "true" }), glyph, label, end === undefined ? undefined : typeof end === "string" ? h("span", { class: "meetings-item-end" }, end) : end];
    const root = h("div", { class: "meetings-engine-item", role: "radio", "aria-checked": String(selected), tabindex: pick ? "0" : "-1" }, ...content);
    if (pick) {
      root.addEventListener("click", event => {
        if (!(event.target as HTMLElement).closest("button")) pick();
      });
      root.addEventListener("keydown", event => {
        if ((event.key === "Enter" || event.key === " ") && event.target === root) {
          event.preventDefault();
          pick();
        }
      });
    }
    if (!pick) root.setAttribute("aria-disabled", "true");
    return root;
  }

  const group = (name: Message, note: Message | undefined, ...items: (HTMLElement | undefined)[]) =>
    h("section", { class: "meetings-engine-group", role: "radiogroup", "aria-label": t(name) },
      h("h3", { class: "section-label meetings-group-head" }, h("span", {}, t(name)), note && h("span", { class: "meetings-group-note" }, t(note))), ...items);

  /** The state of a plan at a glance: a green dot and the word when it is connected, a hollow dot when it is not. */
  const stateMark = (on: boolean, text: Message) => h("span", { class: "meetings-state-mark", "data-on": String(on) }, h("span", { class: "meetings-state-dot", "aria-hidden": "true" }), t(text));

  function planRow(plan: MeetingPlan, current: MeetingEngine): HTMLElement {
    const state = host.state()?.plans[plan];
    const selected = current.kind === "plan" && current.plan === plan;
    const name = t(plan === "chatgpt" ? "meetingsEngineChatgpt" : "meetingsEngineCopilot");
    const short = name.split(" · ")[0];
    if (state?.signedIn) {
      const out = h("button", { type: "button", class: "text-link meetings-sign-out" }, t("meetingsPlanSignOut"));
      out.addEventListener("click", () => {
        void desktop.signOutMeetingPlan(plan).then(() => host.refresh()).then(() => show("list")).catch(host.fail);
      });
      return item(anyIcon(planGlyph[plan]), short, h("span", { class: "meetings-item-end" }, selected ? undefined : out, stateMark(true, "meetingsPlanConnected")), selected, () => host.choose(role, { kind: "plan", plan }), t("meetingsPlanYourPlan"));
    }
    if (state?.needsSetup) {
      // Never a dead end: the row is dimmed and its tip says why.
      const tip = h("span", { class: "tip meetings-item-end", tabindex: "0", "data-tip": t("meetingsPlanNeedsSetupTip") }, icon("info"), t("meetingsPlanNeedsSetup"));
      const row = item(anyIcon(planGlyph[plan]), short, tip, false);
      row.dataset.dim = "";
      return row;
    }
    const signIn = h("button", { type: "button", class: "access-action outline" }, icon("log-in"), h("span", {}, t("meetingsPlanSignIn")));
    signIn.addEventListener("click", () => startSignIn(plan));
    return item(anyIcon(planGlyph[plan]), short, h("span", { class: "meetings-item-end" }, stateMark(false, "meetingsPlanNotConnected"), signIn), false, () => startSignIn(plan), t("meetingsPlanYourPlan"));
  }

  function localRow(current: MeetingEngine): HTMLElement {
    const local = host.state()?.models.local;
    const selected = current.kind === "local";
    let end: HTMLElement | string;
    if (local?.status === "ready") end = t("meetingsEngineReady");
    else if (local?.status === "downloading" || local?.status === "paused") {
      // The download can stop and go on here; cancelling it, which deletes the file, asks in Models.
      const paused = local.status === "paused";
      const control = iconAction(paused ? "play" : "pause", t(paused ? "meetingsModelResume" : "meetingsModelPause"), () => {
        void (paused ? desktop.downloadMeetingModel("local") : desktop.pauseMeetingModel("local")).then(() => host.refresh()).catch(host.fail);
      });
      end = h("span", { class: "meetings-item-end" }, fill(t(paused ? "meetingsEnginePaused" : "meetingsEngineDownloading"), { percent: percent(local) }), control.closest<HTMLElement>(".tip") ?? control);
    }
    else {
      const download = h("button", { type: "button", class: "access-action outline" }, icon("download"), h("span", {}, fill(t("meetingsEngineDownload"), { size: size(local?.bytes ?? 0) })));
      download.addEventListener("click", () => download.disabled || void desktop.downloadMeetingModel("local").then(() => host.refresh()).catch(host.fail));
      end = download;
    }
    return item(icon("cpu"), local?.name ?? "", end, selected, () => {
      if (local?.status === "missing") void desktop.downloadMeetingModel("local").then(() => host.refresh()).catch(host.fail);
      host.choose(role, { kind: "local" });
    }, fill(t("meetingsEngineLocalNote"), { model: local?.name ?? "" }));
  }

  function serverRow(server: ProviderServerState, current: MeetingEngine): HTMLElement {
    const entry = templateOf(server.template);
    const needsKey = entry?.needsKey ?? true;
    const usable = !needsKey || server.hasKey;
    const end = !usable ? t("meetingsEngineNoKey") : server.template === "other" ? t("meetingsEngineCustomName") : needsKey ? t("meetingsEngineKeyInKeychain") : undefined;
    const selected = current.kind === "provider" && current.server === server.id;
    return item(anyIcon(server.icon), server.name, end, selected, usable ? () => openExisting(server) : undefined);
  }

  function showList(): void {
    view = "list";
    heading(t(role === "format" ? "meetingsEnginePickFormat" : "meetingsEnginePickSummary"));
    const current = host.engine(role);
    const about = h("p", { class: "setting-note meetings-engine-about" }, t("meetingsEnginePickNote"));
    const disclaimer = h("p", { class: "setting-note meetings-cloud-note" }, icon("info"), h("span", {}, t("meetingsPlanDisclaimer")));
    const add = h("button", { type: "button", class: "meetings-engine-add" }, icon("plus"), h("span", {}, t("meetingsEngineAdd")));
    add.addEventListener("click", () => showAdd());
    const servers = host.servers();
    body.replaceChildren(
      about,
      group("meetingsEnginePlans", undefined, planRow("chatgpt", current), planRow("copilot", current), disclaimer),
      ...(servers.length ? [group("meetingsEngineKeys", "meetingsEngineKeysNote", ...servers.map(server => serverRow(server, current)))] : []),
      group("meetingsEngineOnDevice", undefined, localRow(current)),
      add,
    );
    host.refreshIcons();
  }

  // --- The catalog ---------------------------------------------------------------------------------------------------

  function showAdd(): void {
    view = "add";
    heading(t("meetingsEngineAdd"));
    const planChip = (plan: MeetingPlan) => {
      const state = host.state()?.plans[plan];
      const chip = h("button", { type: "button", class: "provider-chip meetings-plan-chip" }, anyIcon(planGlyph[plan]),
        h("span", {}, t(plan === "chatgpt" ? "meetingsEngineChatgpt" : "meetingsEngineCopilot").split(" · ")[0]), icon("log-in"));
      chip.disabled = Boolean(state?.needsSetup);
      chip.addEventListener("click", () => startSignIn(plan));
      return state?.needsSetup ? h("span", { class: "tip", "data-tip": t("meetingsPlanNeedsSetupTip") }, chip) : chip;
    };
    // The catalog of Proxy: the plans of one provider share a chip that opens the first of them.
    const seen = new Set<string>();
    const chips = templates.flatMap(entry => {
      if (entry.family) {
        if (seen.has(entry.family)) return [];
        seen.add(entry.family);
      }
      const name = entry.family ?? (entry.id === "other" ? t("meetingsEngineCustomName") : entry.name);
      const chip = h("button", { type: "button", class: "provider-chip" }, anyIcon(entry.id === "other" ? "circle-plus" : entry.icon), h("span", {}, name), icon("plus"));
      chip.addEventListener("click", () => openForm(entry));
      return [chip];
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
      show("list");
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
      const copy = h("button", { type: "button", class: "icon-button", "aria-label": t("meetingsPlanCopyCode") }, icon("copy"));
      copy.addEventListener("click", () => void desktop.copyText(mine.userCode).catch(host.fail));
      const page = h("button", { type: "button", class: "access-action outline" }, icon("external-link"), h("span", {}, t("meetingsPlanOpenPage")));
      page.addEventListener("click", () => void desktop.openMeetingPlanPage(plan).catch(host.fail));
      parts.push(
        h("p", { class: "meetings-plan-page" }, mine.url),
        page,
        h("div", { class: "meetings-plan-code", role: "group", "aria-label": t("meetingsPlanCodeLabel") }, h("span", {}, mine.userCode), copy));
      if (mine.failed) {
        const retry = h("button", { type: "button", class: "access-action outline" }, icon("rotate-ccw"), h("span", {}, t("meetingsPlanRetry")));
        retry.addEventListener("click", () => startSignIn(plan));
        parts.push(h("p", { class: "setting-note meetings-plan-state", "data-tone": "bad" }, t(mine.failed as Message)), retry);
      } else {
        parts.push(h("p", { class: "setting-note meetings-plan-state", "data-waiting": "" }, icon("loader-circle"), h("span", {}, t("meetingsPlanWaiting"))));
      }
    } else if (host.state()?.plans[plan].signedIn) {
      parts.push(h("p", { class: "setting-note meetings-plan-state" }, icon("circle-check"), h("span", {}, t("meetingsPlanDone"))));
    }
    body.replaceChildren(...parts);
    host.refreshIcons();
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
    const current = host.engine(role);
    form.model = current.kind === "provider" && current.server === server.id ? current.model : rememberedModels()[server.id] ?? "";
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
      host.choose(role, { kind: "provider", server: id, model: current.model });
      current.key = "";
      await host.reloadServers();
      show("list");
    } catch (error) {
      current.error = errorKey(error, "saveFailed");
      current.busy = false;
      applyForm();
    }
  }

  let formParts: { apply: () => void } | undefined;

  function showForm(): void {
    const current = form;
    if (!current) return show("list");
    view = "form";
    const { template, existing } = current;
    const custom = template.id === "other";
    heading(custom ? t("meetingsFormCustomTitle") : templateName(current));
    const row = (glyph: string, label: string, control: HTMLElement, note?: HTMLElement | string, id?: string) =>
      h("div", { class: "setting-row meetings-form-row" }, icon(glyph),
        h("div", { class: "option-text" }, h("label", { class: "setting-label", for: id }, label), typeof note === "string" ? h("span", { class: "setting-note" }, note) : note), control);
    const field = (value: string, on: (value: string) => void, id: string, attributes: Record<string, string> = {}) => {
      const input = h("input", { class: "field provider-field", type: "text", autocomplete: "off", spellcheck: "false", id, ...attributes });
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
        const key = h("input", { class: "field provider-field", type: "password", autocomplete: "off", spellcheck: "false", id: "meetings-form-key", maxlength: "4096" });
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
        const checkButton = h("button", { type: "button", class: "access-action outline", id: "meetings-form-check" }, icon("plug-zap"), h("span", {}, t("meetingsFormCheck")));
        checkButton.addEventListener("click", () => void check());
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
    const saveButton = h("button", { type: "button", class: "open-button meetings-form-save" }, icon("check"), h("span", {}, t("meetingsFormSave")));
    saveButton.addEventListener("click", () => void save());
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
        status.hidden = !message;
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
    if (next === "list") showList();
    else if (next === "add") showAdd();
    else if (next === "plan") showPlan();
    else showForm();
    keepReading();
  }

  /** While a sign-in waits or a download runs, the state is read again, and the window follows it. */
  function keepReading(): void {
    window.clearTimeout(timer);
    if (!dialog.isOpen()) return;
    const state = host.state();
    const waiting = state?.plans.flow && !state.plans.flow.failed;
    const downloading = state?.models.local.status === "downloading";
    if (!waiting && !downloading && !(signing && view === "plan")) return;
    timer = window.setTimeout(() => {
      host.refresh().then(() => {
        if (!dialog.isOpen()) return;
        const plans = host.state()?.plans;
        // A sign-in that ended well chooses the plan and goes back to the list.
        if (signing && plans?.[signing].signedIn && !plans.flow) {
          const plan = signing;
          signing = undefined;
          host.choose(role, { kind: "plan", plan });
          show("list");
          return;
        }
        if (view === "list" || view === "plan") show(view);
        else keepReading();
      }).catch(() => keepReading());
    }, 1000);
  }

  /** One step back: from a form to the catalog, from the rest to the list. A sign-in that waits is given up. */
  function leave(): void {
    if (view === "plan" && signing) {
      signing = undefined;
      void desktop.cancelMeetingPlanSignIn().catch(() => {});
    }
    show(view === "form" && !form?.existing ? "add" : "list");
  }
  back.addEventListener("click", leave);
  // The person signs in on a page outside the app. When this window gets the focus back, they may have just finished: ask the service now.
  window.addEventListener("focus", () => {
    if (!dialog.isOpen() || view !== "plan" || !signing) return;
    void desktop.pollMeetingPlanSignIn().catch(() => {});
  });

  return {
    open(from: HTMLElement, forRole: MeetingRole): void {
      trigger = from;
      role = forRole;
      void (async () => {
        if (templates.length === 0) templates = await desktop.getProviderTemplates().catch(() => []);
        await host.reloadServers();
        form = undefined;
        show("list");
      })();
      dialog.open(from, undefined);
    },
    /** The state or the servers changed while the window is open: the list shows them. */
    update(): void {
      if (dialog.isOpen() && (view === "list" || view === "plan")) show(view);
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
