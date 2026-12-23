import {
  desktop, type ProviderKeyHeader, type ProviderLogEntry, type ProviderServer, type ProviderServerState, type ProviderTemplate,
  type ProviderTest,
} from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { anyIcon, card, enter, glide, leave, places } from "../ui/cards";
import { disclosure, h, icon, setCollapse } from "../ui/dom";
import { flowText, inTiming, only, reducedMotion, setHidden } from "../ui/motion";
import { sessionTimer, setSessionTimer } from "../ui/session-timer";
import { actionButton, confirmCard, fillSegments, iconButton, infoTip, powerButton, segments, segmentsGroup, settingRow, setTip, statusLabel, switchControl, textField, textLink, tip, pills } from "../ui/ui";
import { moreMenu } from "../ui/menus";
import { mountWindow } from "../ui/windows";
import { errorKey, ModelPicker, recommendedModels } from "../ui/model-picker";
import { connectVisual, resultPanel } from "../ui/success";

/** Provider servers on this Mac: their cards, the chips that add one, and the form in the shared modal. */
export type ProvidersHost = {
  translate(key: Message): string;
  quickStartHint(): string;
  refreshIcons(): void;
  fail(message: Message): void;
  /** The reason that this window may not change provider servers, or nothing when it may. */
  lockTip(): string | undefined;
  /** Shows the shared modal with the provider form. */
  openModal(trigger: HTMLElement): void;
  closeModal(): void;
  proxyPort(): number;
  /** The list or the state of the servers changed, so the client tools render again. */
  changed(): void;
  /** "Shared with your 3 Macs" for a server, or nothing while this Mac controls no device. */
  sharedNote(id: string): string;
  /** The apps that can open with this server now: installed, and able to use what it offers. */
  useApps(server: ProviderServerState): { id: string; name: string }[];
  /** Opens that app with this server (its connection becomes the server) and leaves the form for the apps. */
  useWith(app: string, server: ProviderServerState): Promise<void>;
};

type Draft = {
  server: ProviderServer;
  template: ProviderTemplate;
  workspace: string;
  /** The saved server this form changes, or nothing for a new one. */
  saved: ProviderServerState | undefined;
  /** The saved key shows as Saved. Replace opens the field, and Delete (in the More menu) asks first. */
  keyMode: "saved" | "enter";
  test: ProviderTest | "testing" | undefined;
  more: boolean;
  advanced: boolean;
  deleting: boolean;
  /** Meetings writes its summaries or live text with this provider, so its deletion says so. */
  usedByMeetings: boolean;
  busy: boolean;
  /** A new server that saved and started: the form gives way to the next step, opening an app with it. */
  ready: ProviderServerState | undefined;
  error: Message | undefined;
  suggestion: number | null | undefined;
};

const otherIcons = ["server", "sparkles", "bot", "brain", "cpu", "cloud"];
/** One plain line about the provider of each chip, by chip: the family name in lower case, or the template id. */
const chipAbout: Record<string, Message> = {
  kimi: "providerAboutKimi", glm: "providerAboutGlm", deepseek: "providerAboutDeepseek", qwen: "providerAboutQwen",
  minimax: "providerAboutMinimax", openrouter: "providerAboutOpenrouter", ollama: "providerAboutOllama",
  lmstudio: "providerAboutLmstudio", vercel: "providerAboutVercel", other: "providerAboutOther",
};
/** What each plan of a family is, and its icon. */
const planAbout: Record<string, { note: Message; icon: string }> = {
  "qwen-token-plan": { note: "providerPlanQwenToken", icon: "box" },
  "qwen-pay-as-you-go": { note: "providerPlanQwenPayg", icon: "receipt" },
  "qwen-coding-plan": { note: "providerPlanQwenCoding", icon: "code" },
};
const firstPort = 8900;

function toServer(state: ProviderServerState): ProviderServer {
  const { on: _on, hasKey: _hasKey, sessions: _sessions, error: _error, ...server } = state;
  return server;
}

export function mountProviders(host: ProvidersHost) {
  const t = host.translate;
  const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
  const cards = element("proxy-provider-rows");
  const chips = element("provider-templates");
  const search = element<HTMLInputElement>("provider-add-search");
  const picker = mountWindow(element("provider-add-window"), element("provider-add-close"));
  /** What opened the window that adds a provider, so the form gives the focus back there. */
  let pickerFrom: HTMLElement | undefined;
  const empty = element("provider-empty");
  const panel = element("provider-panel");

  let templates: ProviderTemplate[] = [];
  let servers: ProviderServerState[] = [];
  let loaded = false;
  let shown = false;
  let lastHeading: { title: string; note: string; icon: string } | undefined;
  let requested = 0;
  /** When `servers` was read, so a card counts its time on between two reads. */
  let readAt = 0;
  let locked: string | undefined;
  let draft: Draft | undefined;
  const pending = new Set<string>();
  let log: ProviderLogEntry[] = [];
  /**
   * The lists the last Test of each saved server found, for this session, so the client tools offer them too.
   * `where` holds the addresses they came from: a server that moves lists again.
   */
  const lists = new Map<string, { where: string; anthropic: string[]; responses: string[] }>();
  const asked = new Set<string>();
  const where = (server: Pick<ProviderServer, "anthropicUrl" | "responsesUrl">) => JSON.stringify([server.anthropicUrl, server.responsesUrl]);
  function remember(id: string, server: ProviderServer, result: ProviderTest): void {
    if (id && result.ok) lists.set(id, { where: where(server), anthropic: result.anthropicModels, responses: result.responsesModels });
  }
  /** Words that change with the language, and the nodes that show them. */
  const words: [HTMLElement, Message, string?][] = [];
  function word<K extends keyof HTMLElementTagNameMap>(tag: K, key: Message, attributes: Record<string, string> = {}) {
    const node = h(tag, attributes);
    words.push([node, key]);
    return node;
  }
  function tipWord(key: Message): HTMLElement {
    const node = infoTip({ text: t(key) });
    words.push([node, key, "tip"]);
    return node;
  }

  const template = (id: string) => templates.find(entry => entry.id === id);
  /** The templates of a family, in their order, or the template alone. */
  const plans = (entry: ProviderTemplate) => entry.family ? templates.filter(other => other.family === entry.family) : [entry];
  /** A plan shows as "Qwen · Token Plan", so a card names it in full. */
  const templateName = (id: string) => {
    if (id === "other") return t("providerOther");
    const entry = template(id);
    return entry?.family && entry.plan ? `${entry.family} · ${entry.plan}` : entry?.name ?? id;
  };

  // ---- The form --------------------------------------------------------------------------------

  const iconChoices = h("div", { class: "provider-icons", role: "group" }, ...otherIcons.map(name =>
    iconButton({ icon: anyIcon(name), label: name, attributes: { "data-icon": name, "aria-pressed": "false" } }).root));
  const iconRow = settingRow({ icon: "image", label: word("span", "proxyIcon", { class: "setting-label" }), control: iconChoices });
  const name = textField({ class: "provider-field", attributes: { maxlength: "60", id: "provider-name" } });
  const planInputs = segmentsGroup({ name: "plan", radio: "provider-plan", icons: true, class: "provider-plans", labelledBy: "provider-plan-label" });
  const planTip = h("span", { class: "provider-plans-wrap" }, planInputs);
  const planNote = h("span", { class: "setting-note", id: "provider-plan-note" });
  planInputs.setAttribute("aria-describedby", "provider-plan-note");
  const planRow = settingRow({
    icon: "layers", class: "provider-plan-row", label: word("span", "providerPlan", { class: "setting-label", id: "provider-plan-label" }),
    control: [planTip, planNote],
  });
  const nameRow = settingRow({ icon: "tag", label: word("label", "proxyName", { class: "setting-label", for: "provider-name" }), control: name });
  const workspace = (textField({ class: "provider-field", attributes: { type: "text", autocomplete: "off", spellcheck: "false", maxlength: "63", id: "provider-workspace" } }) as HTMLInputElement);
  const workspaceRow = settingRow({
    icon: "building-2",
    label: h("span", { class: "provider-label" }, word("label", "providerWorkspace", { class: "setting-label", for: "provider-workspace" }),
      tipWord("providerWorkspaceTip")),
    control: workspace,
  });

  const anthropicUrl = (textField({ class: "provider-field provider-url", attributes: { type: "url", autocomplete: "off", spellcheck: "false", maxlength: "512", id: "provider-anthropic-url", placeholder: "https://…/anthropic" } }) as HTMLInputElement);
  const responsesUrl = (textField({ class: "provider-field provider-url", attributes: { type: "url", autocomplete: "off", spellcheck: "false", maxlength: "512", id: "provider-responses-url", placeholder: "https://…/v1" } }) as HTMLInputElement);
  const addresses = h("div", { class: "provider-block" },
    h("div", { class: "provider-block-head" }, word("h3", "providerAddresses"), word("span", "providerAddressesNote", { class: "setting-note" })),
    h("div", { class: "provider-line" },
      h("span", { class: "provider-label" },
        h("span", {}, word("label", "providerForClaudeCode", { class: "setting-label", for: "provider-anthropic-url" }),
          word("span", "providerAnthropicApi", { class: "setting-note" })),
        tipWord("providerAnthropicTip")),
      anthropicUrl),
    h("div", { class: "provider-line" },
      h("span", { class: "provider-label" },
        h("span", {}, word("label", "providerForCodex", { class: "setting-label", for: "provider-responses-url" }),
          word("span", "providerResponsesApi", { class: "setting-note" })),
        tipWord("providerResponsesTip")),
      responsesUrl));

  const key = (textField({ class: "provider-field", attributes: { type: "password", autocomplete: "off", spellcheck: "false", id: "provider-key" } }) as HTMLInputElement);
  const keyNote = h("span", { class: "setting-note" });
  const savedKey = h("span", { class: "provider-key-saved" }, icon("check"), word("span", "providerKeySaved"));
  const replace = actionButton({ icon: "refresh-cw", label: word("span", "providerKeyReplace") });
  const keepKey = actionButton({ icon: "x", label: word("span", "cancel") });
  const savedLinks = h("span", { class: "provider-key-links" }, replace);
  // Delete is the one secondary action of a saved key, so it sits in the More menu and asks in its row.
  const keyMore = moreMenu({
    label: t("providerKeyMore"), class: "outlined", fail: error => host.fail(errorKey(error, "providerKeyFailed")),
    choices: () => [{ glyph: "trash-2", label: t("providerKeyDelete"), danger: true, question: t("providerKeyDeleteConfirm"), detail: [t("providerKeyDeleteDetail"), draft?.usedByMeetings ? t("providerDeleteMeetings") : ""].filter(Boolean).join(" "), run: forgetKey }],
  });
  const test = actionButton({ icon: "plug-zap", label: word("span", "providerTest"), class: "provider-test" });
  const testState = h("p", { class: "setting-note provider-test-state", role: "status" });
  const keyRow = settingRow({
    icon: "key-round", class: "provider-key-row", plain: true,
    label: h("div", {}, h("div", { class: "provider-key-title" }, word("label", "providerKey", { class: "setting-label", for: "provider-key" }), savedKey), keyNote),
    control: h("div", { class: "provider-key-entry" },
      h("div", { class: "provider-key-control" }, key, keepKey, savedLinks, test, keyMore.root),
      testState),
  });

  const pickers = {
    opus: new ModelPicker(t, value => setModel("opus", value)),
    sonnet: new ModelPicker(t, value => setModel("sonnet", value)),
    haiku: new ModelPicker(t, value => setModel("haiku", value)),
    codex: new ModelPicker(t, value => setModel("codex", value)),
    codexReview: new ModelPicker(t, value => setModel("codexReview", value)),
    codexSubagent: new ModelPicker(t, value => setModel("codexSubagent", value)),
  };
  const modelLine = (label: Message, picker: ModelPicker) =>
    h("div", { class: "provider-line" }, word("span", label, { class: "provider-model-label" }), picker.root);
  const claudeBlock = h("div", { class: "provider-block" },
    h("div", { class: "provider-block-head" }, word("h3", "providerClaudeCode")),
    modelLine("modelOpus", pickers.opus), modelLine("modelSonnet", pickers.sonnet), modelLine("modelHaiku", pickers.haiku));
  const more = disclosure({
    label: [word("span", "providerMore")], look: "link", class: "provider-more",
    onChange: open => { if (draft) draft.more = open; },
  }, modelLine("modelReview", pickers.codexReview), modelLine("modelSubagent", pickers.codexSubagent));
  const codexBlock = h("div", { class: "provider-block" },
    h("div", { class: "provider-block-head" }, word("h3", "providerCodex"), more.trigger),
    modelLine("modelCodex", pickers.codex), more.root);
  const claudeWrap = h("div", { class: "collapse" }, h("div", {}, claudeBlock));
  const codexWrap = h("div", { class: "collapse" }, h("div", {}, codexBlock));

  const port = textField({
    class: "provider-port", attributes: { type: "number", min: "1024", max: "65535", step: "1", inputmode: "numeric", id: "provider-port" },
  }) as HTMLInputElement;
  const portNote = h("span", { class: "setting-note provider-port-note", role: "status" });
  const usePort = h("button", { type: "button", class: "provider-use-port" });
  const portRow = settingRow({
    icon: "hash", label: word("label", "proxyPort", { class: "setting-label", for: "provider-port" }),
    control: h("div", { class: "provider-port-entry" }, portNote, usePort, port),
  });
  // Who can use it: this Mac, and the devices that the person here shared it with in Devices.
  const whoMark = h("span", { class: "provider-who-mark" });
  const whoText = h("span");
  const whoLink = textLink({ label: [], class: "provider-who-link" });
  const whoLinkTip = tip({}, whoLink);
  const whoRow = settingRow({
    icon: "shield",
    label: h("span", { class: "provider-label" }, word("span", "providerWho", { class: "setting-label" }), tipWord("providerWhoTip")),
    control: h("span", { class: "provider-who" }, whoMark, whoText, whoLinkTip),
  });
  whoLink.addEventListener("click", () => {
    host.closeModal();
    document.querySelector<HTMLButtonElement>('[data-view="devices"]')?.click();
  });
  const quickControl = switchControl({ attributes: { "data-quick-start": true, "aria-labelledby": "provider-quick-label" } });
  const quick = quickControl.input;
  const quickSwitch = quickControl.root;
  quickSwitch.setAttribute("data-quick-start-hint", "");
  const quickRow = settingRow({ icon: "zap", label: word("span", "quickStart", { class: "setting-label", id: "provider-quick-label" }), control: quickSwitch });

  const headerInputs = segments({
    name: "header", radio: "provider-key-header", class: "mini-segments provider-key-header",
    choices: [{ value: "bearer", label: "Bearer" }, { value: "xApiKey", label: "x-api-key" }],
  });
  const headerRow = settingRow({
    icon: "key-square",
    label: h("span", { class: "provider-label" }, word("span", "providerKeyHeader", { class: "setting-label" }), tipWord("providerKeyHeaderTip")),
    control: headerInputs,
  });
  const headerList = h("div", { class: "provider-pairs" });
  const envList = h("div", { class: "provider-pairs" });
  const addHeader = actionButton({ icon: "plus", label: word("span", "providerAdd"), attributes: { "data-add": "extraHeaders" } });
  const addEnv = actionButton({ icon: "plus", label: word("span", "providerAdd"), attributes: { "data-add": "extraEnv" } });
  const pairsRow = (iconName: string, label: Message, tip: Message, list: HTMLElement, add: HTMLElement) =>
    settingRow({
      icon: iconName, class: "provider-pairs-row",
      label: h("span", { class: "provider-label" }, word("span", label, { class: "setting-label" }), tipWord(tip)),
      control: h("div", { class: "provider-pairs-entry" }, list, add),
    });
  const advanced = disclosure({
    label: [word("span", "providerAdvanced", { class: "setting-label" }), word("span", "providerAdvancedNote", { class: "setting-note" })],
    onChange: open => { if (draft) draft.advanced = open; },
  }, portRow, headerRow,
  pairsRow("list-plus", "providerHeaders", "providerHeadersTip", headerList, addHeader),
  pairsRow("sliders-horizontal", "providerEnv", "providerEnvTip", envList, addEnv));
  const advancedBody = advanced.root.firstElementChild as HTMLElement;

  const gated = h("fieldset", { class: "provider-gated" }, claudeWrap, codexWrap, whoRow, quickRow, advanced.trigger, advanced.root);
  // Everything under the key stays folded away until a Test passes, so the form starts as a name, a key, and one line.
  const gatedWrap = h("div", { class: "collapse provider-gated-wrap", inert: true }, h("div", {}, gated));
  const saveError = h("p", { class: "setting-note provider-save-error", role: "alert" });
  // Delete is an icon with a tip. It still asks in place before it deletes.
  const deleteControl = iconButton({ icon: "trash-2", label: t("providerDelete"), class: "danger provider-delete" });
  const deleteButton = deleteControl.button;
  const deleteTip = deleteControl.root;
  // Under the question, only when Meetings uses the provider (`confirm-detail` hides itself while it is empty).
  const deleteMeetings = h("span");
  const deleteAsk = confirmCard({
    question: word("span", "providerDeleteConfirm"), yes: word("span", "providerDelete"), detail: deleteMeetings,
    onYes: () => {
      if (draft) draft.deleting = false;
      void removeServer();
    },
    onNo: () => { if (draft) { draft.deleting = false; render(); } },
  });
  // A new server saves and starts in one step. A saved one keeps its state, because the person may have it off on purpose.
  const saveWord = word("span", "save");
  const startWord = word("span", "providerSaveAndStart");
  const save = actionButton({ tone: "primary", icon: "check", class: "provider-save", label: [saveWord, startWord] });
  const footer = h("footer", { class: "proxy-modal-footer provider-footer" }, deleteTip, saveError, save);
  const form = h("div", { class: "provider-form" }, iconRow, planRow, nameRow, workspaceRow, addresses, keyRow, gatedWrap, footer);
  // After a new server saves, the form gives way to one question: open an app with it now.
  const readyActions = h("div", { class: "provider-ready-apps" });
  const readyNote = h("p", { class: "setting-note provider-ready-note" });
  const ready = resultPanel({ visual: connectVisual("key-round", "terminal"), actions: [h("div", { class: "provider-ready" }, readyNote, readyActions)] });
  const readyBox = ready.root;
  readyBox.classList.add("provider-ready-panel");
  panel.append(form, readyBox);
  setHidden(readyBox, true);

  function setModel(field: keyof ProviderServer["models"], value: string): void {
    if (!draft) return;
    const nullable = field === "codexReview" || field === "codexSubagent";
    draft.server.models = { ...draft.server.models, [field]: nullable ? value || null : value };
    render();
  }

  const fill = (url: string | null) => {
    const text = url?.trim() ?? "";
    return text ? text.split("{workspace}").join(draft!.workspace.trim()) : null;
  };

  /** The server as it would be saved: the workspace in its addresses, and no empty extra lines. */
  function effective(): ProviderServer {
    const server = draft!.server;
    return {
      ...server,
      name: server.name.trim(),
      anthropicUrl: fill(server.anthropicUrl),
      responsesUrl: fill(server.responsesUrl),
      extraHeaders: server.extraHeaders.filter(pair => pair.name.trim()).map(pair => ({ name: pair.name.trim(), value: pair.value })),
      extraEnv: server.extraEnv.filter(pair => pair.name.trim()).map(pair => ({ name: pair.name.trim(), value: pair.value })),
    };
  }

  /** Everything under the key waits for a Test. A saved server was tested when it was made. */
  function unlocked(): boolean {
    if (!draft) return false;
    if (draft.saved) return true;
    return typeof draft.test === "object" && draft.test.error !== "providerKeyRejected";
  }

  function hasKey(): boolean {
    return Boolean(draft?.saved?.hasKey) && draft?.keyMode !== "enter";
  }

  function canTest(): boolean {
    if (!draft || draft.busy || draft.test === "testing" || locked) return false;
    const server = effective();
    if (!server.anthropicUrl && !server.responsesUrl) return false;
    if (draft.template.workspace && !draft.saved && !draft.workspace.trim()) return false;
    return Boolean(key.value.trim()) || hasKey() || !draft.template.needsKey;
  }

  /** A port problem in plain words, and the port to use instead. */
  function portProblem(): Message | undefined {
    if (!draft) return;
    const value = draft.server.port;
    if (!Number.isInteger(value) || value < 1024 || value > 65535) return "providerPortInvalid";
    if (value === host.proxyPort()) return "providerPortPassThrough";
    if (servers.some(other => other.id !== draft!.server.id && other.port === value)) return "providerPortTaken";
    if (draft.saved && draft.saved.port === value && draft.saved.error === "providerPortInUse") return "providerPortBusy";
    if (draft.error === "providerPortTaken" || draft.error === "providerPortInUse") return draft.error;
  }

  function suggest(): void {
    if (!draft || draft.suggestion !== undefined) return;
    draft.suggestion = null;
    const current = draft;
    void desktop.suggestProviderPort().catch(() => null).then(port => {
      if (draft !== current) return;
      current.suggestion = port;
      render();
    });
  }

  function testLine(): { text: string; tone: string } {
    const result = draft!.test;
    if (result === "testing") return { text: t("providerTesting"), tone: "idle" };
    if (result?.ok) {
      const both = result.anthropicModels.length && result.responsesModels.length;
      const count = result.anthropicModels.length || result.responsesModels.length;
      return {
        text: both ? t("providerTestOkBoth").replace("{claude}", String(result.anthropicModels.length))
          .replace("{codex}", String(result.responsesModels.length))
          : t(count === 1 ? "providerTestOkOne" : "providerTestOk").replace("{count}", String(count)),
        tone: "ok",
      };
    }
    if (result?.error) {
      // A missing list already says to write the names. Other failures offer the template's list.
      const fallback = result.error !== "providerKeyRejected" && result.error !== "providerNoList"
        && result.anthropicModels.length + result.responsesModels.length
        ? ` ${t("providerTestFallback").replace("{name}", draft!.template.name)}` : "";
      return { text: `${t(result.error)}${fallback}`, tone: "error" };
    }
    if (draft!.saved) return { text: "", tone: "idle" };
    return { text: t(draft!.template.needsKey ? "providerTestFirst" : "providerTestFirstNoKey"), tone: "idle" };
  }

  function renderPairs(list: HTMLElement, field: "extraHeaders" | "extraEnv"): void {
    const pairs = draft!.server[field];
    const placeholder = field === "extraHeaders" ? ["X-Workspace", "value"] : ["CLAUDE_CODE_MAX_OUTPUT_TOKENS", "32000"];
    if (list.children.length !== pairs.length) {
      list.replaceChildren(...pairs.map((_, index) => h("div", { class: "provider-pair" },
        textField({ attributes: { "data-pair": field, "data-index": String(index), "data-part": "name", placeholder: placeholder[0] } }),
        textField({ attributes: { "data-pair": field, "data-index": String(index), "data-part": "value", placeholder: placeholder[1] } }),
        iconButton({
          icon: "x", label: t("remove"), attributes: { "data-pair-remove": field, "data-index": String(index) },
        }).root)));
      host.refreshIcons();
    }
    pairs.forEach((pair, index) => {
      const [nameField, valueField, removeTip] = list.children[index].children as unknown as [HTMLInputElement, HTMLInputElement, HTMLElement];
      if (document.activeElement !== nameField) nameField.value = pair.name;
      if (document.activeElement !== valueField) valueField.value = pair.value;
      nameField.setAttribute("aria-label", t("providerPairName"));
      valueField.setAttribute("aria-label", t("providerPairValue"));
      removeTip.dataset.tip = t("remove");
      removeTip.querySelector("button")!.setAttribute("aria-label", t("remove"));
    });
  }

  function renderForm(): void {
    if (!draft) return;
    for (const [node, key, attribute] of words) {
      const text = t(key);
      if (attribute === "tip") {
        node.dataset.tip = text;
        node.setAttribute("aria-label", text);
      } else if (node.textContent !== text) node.textContent = text;
    }
    const other = draft.template.id === "other";
    const server = draft.server;
    setHidden(iconRow, !other);
    for (const button of iconChoices.querySelectorAll<HTMLButtonElement>("button")) {
      button.setAttribute("aria-pressed", String(button.dataset.icon === server.icon));
      button.setAttribute("aria-label", button.dataset.icon!);
    }
    iconChoices.setAttribute("aria-label", t("proxyIcon"));
    renderPlans();
    if (document.activeElement !== name) name.value = server.name;
    setHidden(workspaceRow, !draft.template.workspace || draft.saved !== undefined);
    if (document.activeElement !== workspace) workspace.value = draft.workspace;
    // The addresses lead the form of a provider of the user's own. A template keeps them under Advanced.
    const addressParent = other ? form : advancedBody;
    if (addresses.parentElement !== addressParent) {
      if (other) form.insertBefore(addresses, keyRow);
      else advancedBody.prepend(addresses);
    }
    if (document.activeElement !== anthropicUrl) anthropicUrl.value = server.anthropicUrl ?? "";
    if (document.activeElement !== responsesUrl) responsesUrl.value = server.responsesUrl ?? "";

    keyNote.textContent = t(draft.template.needsKey ? "providerKeyNote" : "providerKeyOptional");
    const mode = draft.saved?.hasKey ? draft.keyMode : "enter";
    const keyParts = mode === "enter" ? (draft.saved?.hasKey ? [key, keepKey] : [key]) : [savedLinks, keyMore.root, savedKey];
    only([key, keepKey, savedLinks, keyMore.root, savedKey], keyParts);
    keyMore.setLabel(t("providerKeyMore"));
    key.placeholder = draft.template.needsKey ? t("providerKeyPlaceholder") : t("providerKeyOptionalPlaceholder");
    test.disabled = !canTest();
    test.dataset.state = draft.test === "testing" ? "testing" : "";
    const line = testLine();
    flowText(testState, line.text, () => { testState.dataset.tone = line.tone; });
    for (const control of [replace, keyMore.button, key]) control.toggleAttribute("disabled", Boolean(locked));

    const open = unlocked();
    setCollapse(gatedWrap, open);
    gated.disabled = Boolean(locked);
    const current = effective();
    setCollapse(claudeWrap, Boolean(current.anthropicUrl));
    setCollapse(codexWrap, Boolean(current.responsesUrl));
    // Claude Code takes the ids of the Anthropic side, and Codex the ids of the Responses side.
    const found = typeof draft.test === "object" ? draft.test
      : draft.saved && lists.get(draft.saved.id)?.where === where(current) ? lists.get(draft.saved.id) : undefined;
    const claudeList = found ? "anthropicModels" in found ? found.anthropicModels : found.anthropic : [];
    const codexList = found ? "responsesModels" in found ? found.responsesModels : found.responses : [];
    const models = server.models;
    const off = !open || Boolean(locked);
    const recommended = recommendedModels(draft.template);
    const claude = (label: Message, value: string) =>
      ({ label: t(label), recommended: recommended.anthropic, options: claudeList, value, disabled: off });
    const codex = (label: Message, value: string | null, empty?: string) =>
      ({ label: t(label), recommended: recommended.responses, options: codexList, value: value ?? "", empty, disabled: off });
    pickers.opus.set(claude("modelOpus", models.opus));
    pickers.sonnet.set(claude("modelSonnet", models.sonnet));
    pickers.haiku.set(claude("modelHaiku", models.haiku));
    pickers.codex.set(codex("modelCodex", models.codex));
    pickers.codexReview.set(codex("modelReview", models.codexReview, t("modelSame")));
    pickers.codexSubagent.set(codex("modelSubagent", models.codexSubagent, t("modelSame")));
    more.set(draft.more);

    renderWho();

    if (document.activeElement !== port) port.value = server.port ? String(server.port) : "";
    const problem = portProblem();
    if (problem) suggest();
    // The port lives under Advanced, so a problem with it opens that part.
    if (problem && !draft.advanced) draft.advanced = true;
    const replacement = draft.suggestion && draft.suggestion !== server.port ? draft.suggestion : undefined;
    portNote.textContent = problem ? t(problem).replace("{port}", String(problem === "providerPortPassThrough" ? host.proxyPort() : server.port)) : "";
    portNote.dataset.tone = problem ? "error" : "idle";
    port.toggleAttribute("aria-invalid", Boolean(problem));
    setHidden(usePort, !problem || replacement === undefined);
    usePort.textContent = t("providerUsePort").replace("{port}", String(replacement ?? ""));
    usePort.dataset.port = String(replacement ?? "");
    quick.checked = server.quickStart;
    quickSwitch.dataset.quickName = server.name;
    quickSwitch.dataset.quickStartHint = host.quickStartHint();
    headerInputs.dataset.selection = server.keyHeader;
    headerInputs.setAttribute("aria-label", t("providerKeyHeader"));
    for (const input of headerInputs.querySelectorAll("input")) input.checked = input.value === server.keyHeader;
    renderPairs(headerList, "extraHeaders");
    renderPairs(envList, "extraEnv");
    advanced.set(draft.advanced);

    setHidden(deleteTip, !draft.saved);
    deleteTip.dataset.tip = t("providerDelete");
    deleteButton.setAttribute("aria-label", t("providerDelete"));
    deleteButton.disabled = Boolean(locked) || draft.busy;
    deleteMeetings.textContent = draft.usedByMeetings ? t("providerDeleteMeetings") : "";
    if (draft.saved && draft.deleting) deleteAsk.open(deleteButton);
    else deleteAsk.close();
    saveError.textContent = draft.error && !portProblem() ? t(draft.error) : "";
    only([saveWord, startWord], draft.saved ? [saveWord] : [startWord]);
    save.disabled = !open || draft.busy || Boolean(locked) || Boolean(problem) || !current.name;
  }

  /** The plans of the template's family as one choice. A saved server shows its plan and keeps it. */
  function renderPlans(): void {
    const current = draft!.template;
    const options = plans(current);
    setHidden(planRow, options.length < 2);
    if (options.length < 2) return;
    const signature = JSON.stringify(options.map(entry => [entry.id, entry.plan]));
    if (planInputs.dataset.signature !== signature) {
      planInputs.dataset.signature = signature;
      fillSegments(planInputs, { name: "plan", radio: "provider-plan" }, options.map(entry => ({
        value: entry.id, icon: planAbout[entry.id]?.icon ?? "layers", label: entry.plan ?? entry.name,
      })));
      host.refreshIcons();
    }
    planInputs.dataset.selection = current.id;
    for (const input of planInputs.querySelectorAll("input")) {
      input.checked = input.value === current.id;
      input.disabled = draft!.saved !== undefined || Boolean(locked);
    }
    const kept = draft!.saved ? t("providerPlanKept") : undefined;
    setTip(planTip, kept !== undefined);
    if (kept) planTip.dataset.tip = kept;
    else delete planTip.dataset.tip;
    const about = planAbout[current.id];
    const text = about ? t(about.note) : "";
    if (planNote.textContent !== text) {
      const changed = planNote.textContent !== "";
      planNote.textContent = text;
      if (changed && !reducedMotion.matches) planNote.animate([{ opacity: 0 }, { opacity: 1 }], inTiming);
    }
  }

  // ---- Cards -----------------------------------------------------------------------------------

  type Card = { root: HTMLElement; update(server: ProviderServerState): void };
  const rows = new Map<string, { signature: string; card: Card }>();

  function lockReason(server: ProviderServerState): Message | undefined {
    const needsKey = template(server.template)?.needsKey ?? true;
    if (!server.on && needsKey && !server.hasKey) return "providerNeedsKey";
  }

  function serverCard(server: ProviderServerState): Card {
    const tagName = templateName(server.template);
    // The plan shows beside the name only when it says more than the name. One line, with the full name in a tip.
    const tag = tagName !== server.name
      ? tip({ class: "provider-tag-wrap", text: tagName }, h("span", { class: "provider-tag" }, tagName)) : undefined;
    const status = statusLabel();
    const timer = sessionTimer();
    const note = h("span", { class: "provider-card-note" });
    const quickInput = h("input", {
      type: "checkbox", role: "switch", "data-quick-start": true, "data-provider-quick": server.id,
    });
    // Its own switch and Quick start, as every thing that turns on has them (`pills`). A reason it is off is the tip
    // of its power.
    const nameId = `provider-${server.id}-pill-name`;
    const power = powerButton({ size: "header", labelledBy: `${nameId} provider-${server.id}-name`, attributes: { "data-provider-power": server.id } });
    const powerTip = tip({ class: "provider-power" }, power);
    const controls = pills({
      glyph: icon("power"), name: h("span", { id: nameId, "data-text": "providerPill" }, t("providerPill")),
      status, timer, power: powerTip, quick: quickInput, hint: host.quickStartHint(), quickName: server.name,
    });
    const quickLabel = controls.quickRoot!;
    const { root, link } = card({
      id: `provider-${server.id}`,
      className: "proxy-card provider-card",
      link: { "data-provider": server.id, "aria-haspopup": "dialog", "aria-expanded": "false", "aria-controls": "proxy-modal" },
      icon: anyIcon(server.icon),
      name: server.name,
      afterName: tag,
      middle: [controls.root, h("span", { class: "proxy-card-line" }, note)],
    });
    return {
      root,
      update(current) {
        status.dataset.mode = current.on ? "manual" : "off";
        status.textContent = t(current.on ? "providerOn" : "off");
        const elapsed = current.on && current.elapsedSeconds !== null ? current.elapsedSeconds + (performance.now() - readAt) / 1000 : null;
        setSessionTimer(timer, { elapsed }, t);
        const reason = lockReason(current);
        const error = current.error ? errorKey(current.error, "providerStartFailed") : undefined;
        // The card says who may use it. A problem or the clients that use it now come first.
        note.textContent = error ? t(error) : reason ? t(reason) : current.on && current.sessions
          ? t("providerSessions").replace("{count}", String(current.sessions)) : current.on ? host.sharedNote(current.id) : t("notShared");
        note.toggleAttribute("data-warning", Boolean(error || reason));
        quickInput.checked = current.quickStart;
        quickInput.disabled = Boolean(locked);
        quickLabel.classList.toggle("reason", Boolean(locked));
        // Locked, the pill says why; else the frame writes what Quick start does for this provider.
        quickLabel.dataset.quickName = current.name;
        if (locked) quickLabel.dataset.tip = locked;
        power.setAttribute("aria-checked", String(current.on));
        power.setAttribute("aria-busy", String(pending.has(current.id)));
        power.disabled = Boolean(locked) || pending.has(current.id) || (reason !== undefined && !current.on);
        const tip = locked ?? (reason && !current.on ? t(reason) : undefined);
        if (tip) powerTip.dataset.tip = tip;
        else delete powerTip.dataset.tip;
        link.disabled = Boolean(locked);
        link.setAttribute("aria-expanded", String(draft?.saved?.id === current.id));
      },
    };
  }

  function renderCards(): void {
    // The cards that the first list brings appear at once. Only a card added later opens.
    const first = !shown;
    if (loaded) shown = true;
    const before = !first && servers.some(server => !rows.has(server.id)) ? places(cards) : undefined;
    const added: HTMLElement[] = [];
    // The Quick start hint is not part of it: main.ts sets it on every switch, so the startup setting rebuilds no card.
    const labels = [t("quickStart"), t("off"), t("providerOn"), templates.length];
    let built = false;
    for (const server of servers) {
      const signature = JSON.stringify([server.name, server.icon, server.template, labels]);
      let entry = rows.get(server.id);
      if (entry?.signature !== signature) {
        const next = serverCard(server);
        if (entry) entry.card.root.replaceWith(next.root);
        else if (!first) added.push(next.root);
        entry = { signature, card: next };
        rows.set(server.id, entry);
        built = true;
      }
      entry.card.update(server);
    }
    for (const [id, entry] of rows) {
      if (servers.every(server => server.id !== id)) {
        leave(entry.card.root);
        rows.delete(id);
      }
    }
    // A card that is closing keeps its place and does not count for the order.
    servers.forEach((server, index) => {
      const root = rows.get(server.id)!.card.root;
      const placed = [...cards.children].filter(child => !child.hasAttribute("data-leaving"));
      if (placed[index] !== root) cards.insertBefore(root, placed[index] ?? null);
    });
    if (built) host.refreshIcons();
    added.forEach(enter);
    if (before) glide(before);
  }

  /** One chip per provider. The templates of a family share a chip that opens their first plan. */
  function chipList(): { key: string; label: string; icon: string; open: string; about: string }[] {
    const list: { key: string; label: string; icon: string; open: string; about: string }[] = [];
    for (const entry of templates) {
      const key = entry.family?.toLowerCase() ?? entry.id;
      if (list.some(chip => chip.key === key)) continue;
      const about = chipAbout[key];
      list.push({
        key,
        label: entry.family ?? (entry.id === "other" ? t("providerOther") : entry.name),
        icon: entry.id === "other" ? "circle-plus" : entry.icon,
        open: entry.id,
        about: about ? t(about) : "",
      });
    }
    return list;
  }

  /** The groups of the window that adds a provider, by chip key. A key it does not list is a cloud service. */
  const groupOf = (key: string): "cloud" | "gateway" | "local" | "other" =>
    key === "other" ? "other" : ["openrouter", "vercel"].includes(key) ? "gateway" : ["ollama", "lmstudio"].includes(key) ? "local" : "cloud";
  const groupTitles: Record<"cloud" | "gateway" | "local", Message> = {
    cloud: "providerGroupCloud", gateway: "providerGroupGateway", local: "providerGroupLocal",
  };

  /**
   * The window that adds a provider: one row per chip, by group, filtered as the person types. "Another compatible
   * provider" closes the list, so a search never hides it. A row opens the provider form, as the chips did.
   */
  function renderChips(): void {
    const list = chipList();
    const signature = JSON.stringify([list, t("providerAddTemplate"), t("providerOtherRow"), t("providerGroupCloud")]);
    if (chips.dataset.signature !== signature) {
      chips.dataset.signature = signature;
      const row = (chip: ReturnType<typeof chipList>[number]) => {
        const other = chip.key === "other";
        const label = other ? t("providerOtherRow") : chip.label;
        return h("button", {
          type: "button", class: "provider-row", "data-template": chip.open, "data-search": `${chip.label} ${label}`.toLowerCase(),
          "data-group": groupOf(chip.key), "aria-label": t("providerAddTemplate").replace("{name}", label),
        }, h("span", { class: "provider-row-icon" }, anyIcon(chip.icon)),
        h("span", { class: "provider-row-text" }, h("span", { class: "provider-row-name" }, label),
          chip.about && !other ? h("span", { class: "provider-row-about" }, chip.about) : undefined),
        icon("chevron-right"));
      };
      const groups = (["cloud", "gateway", "local"] as const).map(group => {
        const rows = list.filter(chip => groupOf(chip.key) === group).map(row);
        return rows.length ? h("section", { class: "provider-group", "data-group": group },
          h("h3", { class: "provider-group-title" }, t(groupTitles[group])), ...rows) : undefined;
      });
      const other = list.find(chip => chip.key === "other");
      chips.replaceChildren(...groups.filter(Boolean) as HTMLElement[],
        h("p", { class: "setting-note provider-no-match", hidden: "" }, t("providerNoMatch")),
        ...(other ? [h("section", { class: "provider-group provider-group-other" }, row(other))] : []));
      host.refreshIcons();
      filterChips();
    }
    search.placeholder = t("providerSearch");
    search.setAttribute("aria-label", t("providerSearch"));
    for (const button of chips.querySelectorAll<HTMLButtonElement>("[data-template]")) button.disabled = Boolean(locked);
    setCollapse(empty, loaded && servers.length === 0);
  }

  /** Shows the rows whose name holds every word typed, and the groups that keep a row. */
  function filterChips(): void {
    const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
    let shown = 0;
    for (const group of chips.querySelectorAll<HTMLElement>(".provider-group:not(.provider-group-other)")) {
      let kept = 0;
      for (const row of group.querySelectorAll<HTMLElement>(".provider-row")) {
        const match = words.every(word => row.dataset.search!.includes(word));
        setHidden(row, !match);
        if (match) kept++;
      }
      setHidden(group, kept === 0);
      shown += kept;
    }
    const none = chips.querySelector<HTMLElement>(".provider-no-match");
    if (none) setHidden(none, shown > 0);
  }

  /** The next step of a server that just saved: one button for each app that can open with it. */
  let readySignature = "";
  function renderReady(): void {
    const server = draft?.ready;
    only([form, readyBox], server ? [readyBox] : [form]);
    if (!server) {
      readySignature = "";
      return;
    }
    const apps = host.useApps(server);
    const signature = JSON.stringify([server.id, server.name, apps, document.documentElement.lang]);
    if (signature === readySignature) return;
    readySignature = signature;
    ready.show(t("providerReady").replace("{name}", () => server.name), true);
    readyNote.textContent = t(apps.length ? "providerReadyNote" : "providerReadyNone");
    readyActions.replaceChildren(...apps.map((app, index) => actionButton({
      tone: index === 0 ? "primary" : "secondary", icon: "play", label: h("span", {}, t("providerUseWith").replace("{app}", () => app.name)),
      attributes: { "data-use-app": app.id },
    })));
    host.refreshIcons();
  }
  readyActions.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLButtonElement>("[data-use-app]");
    const server = draft?.ready;
    if (!button || !server || button.disabled) return;
    for (const other of readyActions.querySelectorAll("button")) other.disabled = true;
    void host.useWith(button.dataset.useApp!, server).catch(error => host.fail(errorKey(error, "proxyLaunchFailed")));
  });

  function render(): void {
    renderCards();
    renderChips();
    renderForm();
    renderReady();
  }

  // ---- State -----------------------------------------------------------------------------------

  /** Says who can use the server of the form: this Mac and the devices that the person here gave Control. */
  function renderWho(): void {
    const text = t(locked ? "providerWhoHidden" : "providerWhoControl");
    if (whoText.textContent !== text) whoText.textContent = text;
    const mark = locked ? "lock-keyhole" : "monitor-smartphone";
    if (whoMark.dataset.icon !== mark) {
      whoMark.dataset.icon = mark;
      whoMark.replaceChildren(icon(mark));
      host.refreshIcons();
    }
    whoLink.textContent = t("providerWhoManage");
    // Control is the person's own choice at this device, so a window that controls it shows why the link is off.
    whoLink.disabled = Boolean(locked);
    if (locked) whoLinkTip.dataset.tip = locked;
    else delete whoLinkTip.dataset.tip;
  }

  async function refresh(force = false): Promise<void> {
    if (!force && performance.now() - requested < 2000) return;
    requested = performance.now();
    try {
      if (templates.length === 0) templates = await desktop.getProviderTemplates();
      servers = await desktop.getProviderServers();
      readAt = performance.now();
      loaded = true;
      if (draft?.saved) {
        const saved = servers.find(server => server.id === draft!.saved!.id);
        // A deleted server takes its form with it.
        if (!saved) host.closeModal();
        else draft.saved = saved;
      }
    } catch {
      // A window that controls another device keeps the last list when the link drops.
    }
    render();
    host.changed();
  }

  function begin(next: Draft, trigger: HTMLElement): void {
    draft = next;
    key.value = "";
    for (const picker of Object.values(pickers)) picker.reset();
    render();
    host.openModal(trigger);
    if (!next.saved) suggestNew(next);
    scheduleTest(0);
  }

  function suggestNew(next: Draft): void {
    void desktop.suggestProviderPort().catch(() => null).then(port => {
      if (draft !== next || next.server.port) return;
      next.server.port = port ?? firstPort;
      render();
    });
  }

  function blank(entry: ProviderTemplate): ProviderServer {
    const taken = new Set(servers.map(server => server.name));
    let label = entry.id === "other" ? "" : entry.name;
    for (let count = 2; label && taken.has(label); count++) label = `${entry.name} (${count})`;
    return {
      id: "", template: entry.id, name: label, icon: entry.icon, anthropicUrl: entry.anthropicUrl, responsesUrl: entry.responsesUrl,
      models: { ...entry.models, codexReview: null, codexSubagent: null }, port: 0, quickStart: false, keyHeader: entry.keyHeader,
      extraHeaders: [], extraEnv: entry.extraEnv.map(([name, value]) => ({ name, value })),
    };
  }

  function fresh(server: ProviderServer, entry: ProviderTemplate, saved?: ProviderServerState): Draft {
    return {
      server: structuredClone(server), template: entry, workspace: "", saved, keyMode: "saved", test: undefined, more: false,
      advanced: false, deleting: false, usedByMeetings: false, busy: false, ready: undefined, error: undefined, suggestion: undefined,
    };
  }

  /** Any change to where a Test goes, or with what key, asks for a new Test. */
  function untested(): void {
    if (draft && !draft.saved && draft.test !== "testing") draft.test = undefined;
  }

  let testTimer = 0;
  /** The Test runs by itself once the person stops typing, and when the template or an address changes. */
  function scheduleTest(delay = 700): void {
    window.clearTimeout(testTimer);
    if (!draft || draft.saved && !key.value.trim()) return;
    testTimer = window.setTimeout(() => void runTest(), delay);
  }

  /** What a Test depends on, so a result of an older question is dropped. */
  const testInput = () => JSON.stringify([draft && effective(), key.value.trim()]);

  async function runTest(): Promise<void> {
    if (!draft || !canTest()) return;
    const current = draft;
    const asked = testInput();
    current.test = "testing";
    render();
    let result: ProviderTest;
    try {
      result = await desktop.testProvider(effective(), key.value.trim() || null);
    } catch (error) {
      const server = effective();
      result = {
        ok: false, anthropicModels: server.anthropicUrl ? current.template.modelList : [],
        responsesModels: server.responsesUrl ? current.template.modelList : [],
        error: errorKey(error, "providerTestFailed") as ProviderTest["error"],
      };
    }
    if (draft !== current) return;
    if (testInput() !== asked) {
      current.test = undefined;
      render();
      scheduleTest(0);
      return;
    }
    current.test = result;
    // A model the template left empty takes the first one the provider lists.
    const models = current.server.models;
    for (const field of ["opus", "sonnet", "haiku"] as const) {
      if (!models[field]) models[field] = result.anthropicModels[0] ?? "";
    }
    if (!models.codex) models.codex = result.responsesModels[0] ?? "";
    if (current.saved) remember(current.saved.id, effective(), result);
    render();
  }

  async function saveDraft(): Promise<void> {
    if (!draft || draft.busy) return;
    const current = draft;
    const typed = key.value.trim();
    if (current.template.needsKey && !typed && !hasKey()) {
      current.error = "providerKeyMissing";
      render();
      return;
    }
    current.busy = true;
    current.error = undefined;
    render();
    try {
      const saved = await desktop.saveProviderServer(effective());
      current.server.id = saved.id;
      if (typeof current.test === "object") remember(saved.id, effective(), current.test);
      if (typed) {
        try {
          await desktop.setProviderKey(saved.id, typed);
        } catch (error) {
          // The server is saved without its key. The form stays open on it, so the key can go in again.
          await refresh(true);
          current.saved = servers.find(server => server.id === saved.id);
          current.keyMode = "enter";
          throw error;
        }
      }
      key.value = "";
      await refresh(true);
      const wasNew = !current.saved;
      if (wasNew) {
        const created = servers.find(server => server.id === saved.id);
        if (created && !created.on) await setActive(created);
      }
      // A new server that is on goes on to the next step; a saved one just closes.
      const started = servers.find(server => server.id === saved.id);
      if (draft !== current) return;
      if (wasNew && started?.on && !locked) {
        current.saved = started;
        current.ready = started;
      } else host.closeModal();
    } catch (error) {
      current.error = errorKey(error, "saveFailed");
    } finally {
      current.busy = false;
      render();
    }
  }

  async function removeServer(): Promise<void> {
    if (!draft?.saved) return;
    const current = draft;
    current.busy = true;
    render();
    try {
      await desktop.deleteProviderServer(current.saved!.id);
      await refresh(true);
      host.closeModal();
    } catch (error) {
      current.error = errorKey(error, "saveFailed");
    } finally {
      current.busy = false;
      current.deleting = false;
      render();
    }
  }

  async function forgetKey(): Promise<void> {
    if (!draft?.saved) return;
    const current = draft;
    current.busy = true;
    try {
      await desktop.deleteProviderKey(current.saved!.id);
      await refresh(true);
      current.keyMode = "enter";
    } catch (error) {
      current.error = errorKey(error, "providerKeyFailed");
      current.keyMode = "saved";
    } finally {
      current.busy = false;
      render();
    }
  }

  async function setActive(server: ProviderServerState): Promise<void> {
    if (pending.has(server.id)) return;
    pending.add(server.id);
    render();
    host.changed();
    try {
      const statuses = await desktop.setProviderActive(server.id, !server.on);
      servers = servers.map(entry => {
        const status = statuses.find(candidate => candidate.id === entry.id);
        return status ? { ...entry, on: status.on, sessions: status.sessions, error: status.error } : entry;
      });
    } catch (error) {
      host.fail(errorKey(error, "providerStartFailed"));
      await refresh(true);
    } finally {
      pending.delete(server.id);
      render();
      host.changed();
    }
  }

  async function setQuick(server: ProviderServerState, quickStart: boolean): Promise<void> {
    servers = servers.map(entry => entry.id === server.id ? { ...entry, quickStart } : entry);
    render();
    try {
      await desktop.saveProviderServer({ ...toServer(server), quickStart });
    } catch (error) {
      host.fail(errorKey(error, "saveFailed"));
    }
    await refresh(true);
  }

  // ---- Events ----------------------------------------------------------------------------------

  search.addEventListener("input", filterChips);
  chips.addEventListener("click", event => {
    const button = (event.target as Element).closest<HTMLButtonElement>("[data-template]");
    const entry = button && template(button.dataset.template!);
    if (!entry || locked) return;
    // The form takes the place of the list, and closing it gives the focus back to what opened the list.
    const trigger = pickerFrom?.isConnected ? pickerFrom : button!;
    picker.close(false);
    begin(fresh(blank(entry), entry), trigger);
  });
  cards.addEventListener("click", event => {
    const target = event.target as Element;
    const open = target.closest<HTMLElement>("[data-provider]");
    const power = target.closest<HTMLElement>("[data-provider-power]");
    if (open && !locked) {
      const server = servers.find(entry => entry.id === open.dataset.provider);
      if (!server) return;
      const entry = template(server.template) ?? template("other")!;
      const next = fresh(toServer(server), entry, server);
      begin(next, open);
      void usedByMeetings(server.id).then(used => { next.usedByMeetings = used; });
    }
    if (power && !locked) {
      const server = servers.find(entry => entry.id === power.dataset.providerPower);
      if (server) void setActive(server);
    }
  });
  cards.addEventListener("change", event => {
    const input = event.target as HTMLInputElement;
    const server = servers.find(entry => entry.id === input.dataset.providerQuick);
    if (server && !locked) void setQuick(server, input.checked);
  });

  // Another plan is another template: its addresses, models, and settings replace the ones of the plan before.
  planInputs.addEventListener("change", event => {
    const next = template((event.target as HTMLInputElement).value);
    if (!draft || draft.saved || locked || !next || next === draft.template) return;
    const before = draft.server;
    const server = blank(next);
    if (before.name !== blank(draft.template).name) server.name = before.name;
    server.port = before.port;
    server.quickStart = before.quickStart;
    server.extraHeaders = before.extraHeaders;
    draft.template = next;
    draft.server = server;
    draft.test = undefined;
    draft.error = undefined;
    for (const picker of Object.values(pickers)) picker.reset();
    render();
    scheduleTest();
  });
  iconChoices.addEventListener("click", event => {
    const choice = (event.target as Element).closest<HTMLElement>("[data-icon]")?.dataset.icon;
    if (!draft || !choice) return;
    draft.server.icon = choice;
    render();
  });
  name.addEventListener("input", () => {
    if (!draft) return;
    draft.server.name = name.value;
    render();
  });
  // A workspace id is part of an address, so only letters, digits, and dashes reach the field.
  workspace.addEventListener("input", () => {
    if (!draft) return;
    const clean = workspace.value.replace(/[^A-Za-z0-9-]/g, "");
    if (clean !== workspace.value) workspace.value = clean;
    draft.workspace = clean;
    untested();
    render();
    scheduleTest();
  });
  for (const [field, input] of [["anthropicUrl", anthropicUrl], ["responsesUrl", responsesUrl]] as const) {
    input.addEventListener("input", () => {
      if (!draft) return;
      draft.server[field] = input.value.trim() || null;
      untested();
      render();
      scheduleTest();
    });
  }
  key.addEventListener("input", () => {
    untested();
    if (draft) draft.error = undefined;
    render();
    scheduleTest();
  });
  key.addEventListener("keydown", event => {
    if (event.key === "Enter") {
      window.clearTimeout(testTimer);
      void runTest();
    }
  });
  test.addEventListener("click", () => {
    window.clearTimeout(testTimer);
    void runTest();
  });
  replace.addEventListener("click", () => {
    if (!draft) return;
    draft.keyMode = "enter";
    render();
    key.focus();
  });
  keepKey.addEventListener("click", () => {
    if (!draft) return;
    key.value = "";
    draft.keyMode = "saved";
    render();
  });
  port.addEventListener("input", () => {
    if (!draft) return;
    draft.server.port = port.valueAsNumber;
    if (draft.error === "providerPortTaken" || draft.error === "providerPortInUse") draft.error = undefined;
    render();
  });
  usePort.addEventListener("click", () => {
    if (!draft || !usePort.dataset.port) return;
    draft.server.port = Number(usePort.dataset.port);
    draft.suggestion = undefined;
    draft.error = undefined;
    port.value = usePort.dataset.port;
    render();
  });
  quick.addEventListener("change", () => {
    if (!draft) return;
    draft.server.quickStart = quick.checked;
    render();
  });
  headerInputs.addEventListener("change", event => {
    if (!draft) return;
    draft.server.keyHeader = (event.target as HTMLInputElement).value as ProviderKeyHeader;
    untested();
    render();
    scheduleTest();
  });
  for (const list of [headerList, envList]) {
    list.addEventListener("input", event => {
      const input = event.target as HTMLInputElement;
      if (!draft || !input.dataset.pair) return;
      const field = input.dataset.pair as "extraHeaders" | "extraEnv";
      const index = Number(input.dataset.index);
      // A variable name has capitals, digits, and underscores only.
      if (field === "extraEnv" && input.dataset.part === "name") {
        const clean = input.value.toUpperCase().replace(/[^A-Z0-9_]/g, "");
        if (clean !== input.value) input.value = clean;
      }
      if (field === "extraHeaders" && input.dataset.part === "name") {
        const clean = input.value.replace(/[^A-Za-z0-9-]/g, "");
        if (clean !== input.value) input.value = clean;
      }
      draft.server[field] = draft.server[field].map((pair, at) =>
        at === index ? { ...pair, [input.dataset.part!]: input.value } : pair);
      if (field === "extraHeaders") untested();
      render();
    });
    list.addEventListener("click", event => {
      const button = (event.target as Element).closest<HTMLElement>("[data-pair-remove]");
      if (!draft || !button) return;
      const field = button.dataset.pairRemove as "extraHeaders" | "extraEnv";
      draft.server[field] = draft.server[field].filter((_, at) => at !== Number(button.dataset.index));
      list.replaceChildren();
      render();
    });
  }
  for (const add of [addHeader, addEnv]) {
    add.addEventListener("click", () => {
      if (!draft) return;
      const field = add.dataset.add as "extraHeaders" | "extraEnv";
      draft.server[field] = [...draft.server[field], { name: "", value: "" }];
      render();
      (add.previousElementSibling?.lastElementChild?.firstElementChild as HTMLElement | null)?.focus();
    });
  }
  /** Meetings keeps its engines in the preferences: a question about deleting says so when one is this provider. */
  function usedByMeetings(id: string | undefined): Promise<boolean> {
    return desktop.getPreferences().then(
      ({ meetings }) => [meetings.summary.engine, meetings.format.engine].some(engine => engine.kind === "provider" && engine.server === id),
      () => false,
    );
  }
  deleteButton.addEventListener("click", () => {
    if (!draft) return;
    const current = draft;
    void usedByMeetings(current.saved?.id).then(used => {
      current.usedByMeetings = used;
      current.deleting = true;
      if (draft === current) render();
    });
  });
  save.addEventListener("click", () => void saveDraft());

  void refresh(true);

  return {
    panel,
    /** Opens the window that adds a provider, with the search cleared and in focus. */
    openPicker(from: HTMLElement): void {
      if (locked) return;
      pickerFrom = from;
      search.value = "";
      filterChips();
      picker.open(from, search);
    },
    /** The servers with their state. Another device sends only what they are and whether they run. */
    servers: () => servers,
    /** True once the first list of servers came. */
    loaded: () => loaded,
    template,
    recommended: (id: string) => recommendedModels(template(id)),
    /**
     * The lists of a saved server on this Mac. The first ask in a session runs a Test with the saved key, in the
     * background, and `changed` tells the client tools when it answers. Another device's servers have none.
     */
    models(id: string): { anthropic: string[]; responses: string[] } | undefined {
      const server = servers.find(entry => entry.id === id);
      if (!server || locked || !("anthropicUrl" in server)) return undefined;
      const known = lists.get(id);
      if (known?.where === where(server)) return known;
      const needsKey = template(server.template)?.needsKey ?? true;
      const ask = `${id} ${where(server)}`;
      if (!asked.has(ask) && (server.hasKey || !needsKey)) {
        asked.add(ask);
        void desktop.testProvider(toServer(server), null).then(result => {
          remember(id, server, result);
          if (result.ok) host.changed();
        }).catch(() => undefined);
      }
      return undefined;
    },
    anyOn: () => servers.some(server => server.on),
    /** Turns the gateway of a server on or off, as its power button in AI does. */
    toggle(id: string): void {
      const server = servers.find(entry => entry.id === id);
      if (server && !locked) void setActive(server);
    },
    /** True while the power of a server changes. */
    busy: (id: string) => pending.has(id),
    /** Why a server that is off cannot start, or nothing when it can. */
    powerBlocked: (server: ProviderServerState) => lockReason(server),
    refresh,
    log: () => log,
    async refreshLog(): Promise<void> {
      if (locked || !servers.some(server => server.on)) {
        log = [];
        return;
      }
      log = await desktop.getProviderLog().catch(() => log);
    },
    render(lockTip: string | undefined): void {
      locked = lockTip;
      void refresh();
      render();
    },
    /** The head of the modal while it shows the form. */
    heading(): { title: string; note: string; icon: string } | undefined {
      // A closing modal keeps the head it had.
      if (!draft) return lastHeading;
      const other = draft.template.id === "other";
      return lastHeading = {
        title: draft.saved ? draft.saved.name : other ? t("providerNewOther")
          : t("providerNew").replace("{name}", draft.template.family ?? draft.template.name),
        note: draft.saved ? (draft.saved.name === draft.template.name ? "" : templateName(draft.template.id)) : other ? t("providerOwn") : "",
        icon: draft.server.icon,
      };
    },
    /** Leaving the form discards what was typed in it. */
    discard(): void {
      draft = undefined;
      key.value = "";
      for (const picker of Object.values(pickers)) picker.reset();
      for (const card of rows.values()) card.card.root.querySelector(".tool-row-link")?.setAttribute("aria-expanded", "false");
    },
    focus(): void {
      (draft?.saved ? name : name.value ? key : name).focus();
    },
  };
}

export type Providers = ReturnType<typeof mountProviders>;
