import { desktop, type ProviderTest } from "./desktop";
import type { Message } from "./messages";
import { anyIcon, h, icon } from "./cards";
import { errorKey } from "./providers";

/**
 * The Claude sign-in of this Mac as a hub: a card among the servers and a panel in the shared modal. The person pastes
 * the token of `claude setup-token`. It goes to the Keychain and never comes back: the panel only says that it is saved.
 * Each device that may use it is chosen in Devices, in its Share tab.
 */
export type ClaudePlanHost = {
  translate(key: Message): string;
  refreshIcons(): void;
  fail(message: Message): void;
  /** The reason that this window may not change it, or nothing when it may. */
  lockTip(): string | undefined;
  openModal(trigger: HTMLElement): void;
  closeModal(): void;
  openDevices(): void;
};

export function mountClaudePlan(host: ClaudePlanHost) {
  const t = host.translate;
  let saved: boolean | undefined;
  let removing = false;
  let busy = false;
  let test: ProviderTest | "testing" | { error: Message } | undefined;
  /** Words that change with the language, and the nodes that show them. */
  const words: [HTMLElement, Message][] = [];
  const word = <K extends keyof HTMLElementTagNameMap>(tag: K, key: Message, attributes: Record<string, string> = {}) => {
    const node = h(tag, attributes);
    words.push([node, key]);
    return node;
  };

  const nameId = "claude-plan-name";
  const link = h("button", {
    type: "button", class: "tool-row-link", "aria-labelledby": nameId, "aria-haspopup": "dialog", "aria-expanded": "false",
    "aria-controls": "proxy-modal",
  });
  const cardNote = h("span", { class: "provider-card-note" });
  const card = h("div", { class: "tool-row proxy-card provider-card claude-plan-card" },
    link,
    h("span", { class: "tool-name" }, anyIcon("claude"), word("strong", "claudePlanTitle", { id: nameId })),
    h("span", { class: "proxy-card-line" }, cardNote));
  link.addEventListener("click", () => host.openModal(link));

  const input = h("input", {
    class: "field provider-field", type: "password", autocomplete: "off", spellcheck: "false", id: "claude-plan-token",
  });
  const save = h("button", { type: "button", class: "provider-test" }, icon("check"), word("span", "save"));
  const testButton = h("button", { type: "button", class: "provider-test" }, icon("plug-zap"), word("span", "providerTest"));
  const savedMark = h("span", { class: "provider-key-saved" }, icon("check"), word("span", "claudePlanSaved"));
  const replace = word("button", "providerKeyReplace", { type: "button", class: "text-link" });
  const remove = word("button", "providerKeyRemove", { type: "button", class: "text-link danger-link" });
  const savedLinks = h("span", { class: "provider-key-links" }, savedMark, replace, remove);
  const confirmRemove = word("button", "providerKeyRemove", { type: "button", class: "text-link danger-link" });
  const keep = word("button", "cancel", { type: "button", class: "text-link" });
  const confirm = h("span", { class: "provider-key-links" },
    word("span", "claudePlanRemoveConfirm", { class: "setting-note provider-warning" }), confirmRemove, keep);
  const state = h("p", { class: "setting-note provider-test-state", role: "status" });
  const tokenRow = h("div", { class: "setting-row provider-key-row" }, icon("key-round"),
    h("div", {}, word("label", "claudePlanToken", { class: "setting-label", for: "claude-plan-token" }),
      h("span", { class: "setting-note" }, word("span", "claudePlanTokenNote"))),
    h("div", { class: "provider-key-entry" },
      h("div", { class: "provider-key-control" }, input, save, savedLinks, confirm, testButton),
      state));
  const devicesLink = word("button", "claudePlanOpenDevices", { type: "button", class: "text-link provider-who-link" });
  devicesLink.addEventListener("click", () => {
    host.closeModal();
    host.openDevices();
  });
  const whoRow = h("div", { class: "setting-row" }, icon("monitor-smartphone"),
    h("div", {}, word("span", "providerWho", { class: "setting-label" }), word("p", "claudePlanWho", { class: "setting-note" })),
    devicesLink);
  const limitsRow = h("div", { class: "setting-row" }, icon("receipt"),
    h("div", {}, word("span", "claudePlanLimits", { class: "setting-label" }), word("p", "claudePlanLimitsNote", { class: "setting-note" })));
  const panel = h("div", { class: "proxy-modal-panel claude-plan-panel", hidden: true }, tokenRow, whoRow, limitsRow);

  async function refresh(): Promise<void> {
    try {
      saved = (await desktop.getClaudePlan()).hasToken;
    } catch {
      saved = undefined;
    }
    render();
  }

  async function run(work: () => Promise<void>): Promise<void> {
    if (busy) return;
    busy = true;
    render();
    try {
      await work();
    } catch (error) {
      test = { error: errorKey(error, "saveFailed") };
    }
    busy = false;
    await refresh();
  }

  save.addEventListener("click", () => void run(async () => {
    const token = input.value.trim();
    if (!token) return;
    await desktop.setClaudePlan(token);
    input.value = "";
    test = undefined;
  }));
  input.addEventListener("keydown", event => {
    if (event.key === "Enter") save.click();
  });
  input.addEventListener("input", () => {
    test = undefined;
    render();
  });
  replace.addEventListener("click", () => {
    saved = false;
    test = undefined;
    render();
    input.focus();
  });
  remove.addEventListener("click", () => {
    removing = true;
    render();
  });
  keep.addEventListener("click", () => {
    removing = false;
    render();
  });
  confirmRemove.addEventListener("click", () => void run(async () => {
    removing = false;
    await desktop.deleteClaudePlan();
    test = undefined;
  }));
  testButton.addEventListener("click", () => {
    if (busy) return;
    const typed = input.value.trim() || null;
    test = "testing";
    render();
    void desktop.testClaudePlan(typed).then(result => {
      test = result;
    }).catch(error => {
      test = { error: errorKey(error, "providerTestFailed") };
    }).then(render);
  });

  function testLine(): { text: string; tone: string } {
    if (test === "testing") return { text: t("providerTesting"), tone: "idle" };
    if (test && "ok" in test) {
      if (test.ok) return { text: t("providerTestOk").replace("{count}", String(test.anthropicModels.length)), tone: "ok" };
      return { text: t(test.error === "providerKeyRejected" ? "claudePlanRejected" : test.error ?? "providerTestFailed"), tone: "error" };
    }
    if (test) return { text: t(test.error), tone: "error" };
    return { text: "", tone: "idle" };
  }

  function render(): void {
    for (const [node, key] of words) {
      const text = t(key);
      if (node.textContent !== text) node.textContent = text;
    }
    const locked = host.lockTip();
    const has = saved === true;
    const note = t(saved === undefined ? "claudePlanUnknown" : has ? "claudePlanSavedNote" : "claudePlanNotSet");
    if (cardNote.textContent !== note) cardNote.textContent = note;
    cardNote.toggleAttribute("data-warning", saved === false);
    link.disabled = Boolean(locked);
    input.hidden = has;
    save.hidden = has;
    savedLinks.hidden = !has || removing;
    confirm.hidden = !has || !removing;
    input.disabled = busy || Boolean(locked);
    save.disabled = busy || Boolean(locked) || input.value.trim() === "";
    for (const button of [replace, remove, confirmRemove]) button.disabled = busy || Boolean(locked);
    testButton.disabled = busy || Boolean(locked) || (!has && input.value.trim() === "") || test === "testing";
    testButton.dataset.state = test === "testing" ? "testing" : "";
    const line = testLine();
    if (state.textContent !== line.text) state.textContent = line.text;
    state.dataset.tone = line.tone;
  }

  return {
    card,
    panel,
    refresh,
    render,
    /** Nothing typed stays once the panel closes or shows something else. */
    discard(): void {
      input.value = "";
      removing = false;
      if (test !== "testing") test = undefined;
    },
    focus(): void {
      (saved ? testButton : input).focus();
    },
    setOpen(open: boolean): void {
      link.setAttribute("aria-expanded", String(open));
      panel.hidden = !open;
    },
    heading(): { title: string; note: string } {
      return { title: t("claudePlanTitle"), note: t("claudePlanAbout") };
    },
  };
}

export type ClaudePlan = ReturnType<typeof mountClaudePlan>;
