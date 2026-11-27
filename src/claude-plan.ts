import { desktop, type ProviderTest } from "./desktop";
import type { Message } from "./messages";
import { h, icon, loginMark } from "./cards";
import { errorKey } from "./providers";

/**
 * The Claude sign-in of this Mac as a hub: the Claude login row of the Pass-through, and a panel in the shared modal.
 * Sign in runs `claude setup-token` in the app, which keeps the token it prints in the Keychain. The panel takes a pasted
 * token instead, when that sign-in cannot finish. The token never comes back: the row only says that it is saved. The
 * share switch turns it on or off for every device this Mac controls. Devices, in its Share tab, sets it per device.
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
  /** The devices this Mac controls, and how many of them get the sign-in. */
  share(): { devices: number; shared: number };
  setShared(on: boolean): Promise<void>;
  /** The sign-in came or went, so what shows it renders again. */
  changed(): void;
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

  let signingIn = false;
  let signInError: Message | undefined;
  let signingOut = false;
  // The Claude login row of the Pass-through: Sign in while signed out, and a share switch once signed in.
  const loginNote = h("span", { class: "proxy-login-note" });
  const pasteLink = word("button", "claudePasteToken", { type: "button", class: "text-link" });
  const signIn = h("button", { type: "button", class: "access-action" }, icon("log-in"), word("span", "claudeSignIn"));
  // Closing the browser tab does not end the sign-in, so it can be stopped here.
  const cancelSignIn = word("button", "cancel", { type: "button", class: "text-link" });
  const shareInput = h("input", { type: "checkbox", role: "switch", "aria-labelledby": "claude-login-label" });
  const shareTip = h("span", { class: "tip" }, h("label", { class: "switch" }, shareInput, h("span", { "aria-hidden": "true" })));
  const signOut = h("button", { type: "button", class: "icon-button" }, icon("log-out"));
  const signOutTip = h("span", { class: "tip" }, signOut);
  const confirmOut = word("button", "claudeSignOut", { type: "button", class: "text-link danger-link" });
  const keepIn = word("button", "cancel", { type: "button", class: "text-link" });
  const confirmLine = h("span", { class: "provider-key-links" },
    word("span", "claudeSignOutConfirm", { class: "setting-note provider-warning" }), confirmOut, keepIn);
  const login = [
    loginMark("claude"),
    h("div", {}, word("span", "claudeLogin", { class: "setting-label", id: "claude-login-label" }),
      h("p", { class: "setting-note proxy-login-line" }, loginNote, pasteLink)),
    h("span", { class: "proxy-login-end" }, cancelSignIn, signIn, confirmLine, signOutTip, shareTip),
  ];
  signIn.addEventListener("click", () => {
    if (signingIn) return;
    signingIn = true;
    signInError = undefined;
    render();
    // The person approves in the browser. The app keeps the token, and this page never sees it.
    void desktop.signInClaudePlan().catch(error => {
      const key = errorKey(error, "claudeSignInFailed");
      signInError = key === "claudeSignInCancelled" ? undefined : key;
    }).then(async () => {
      signingIn = false;
      await refresh();
      host.changed();
    });
  });
  cancelSignIn.addEventListener("click", () => {
    signIn.focus();
    void desktop.cancelClaudeSignIn();
  });
  // The switch keeps the choice while each device saves it, so a render in between does not undo it.
  let sharePending: boolean | undefined;
  shareInput.addEventListener("change", () => {
    sharePending = shareInput.checked;
    void host.setShared(sharePending).then(() => {
      sharePending = undefined;
      render();
    });
  });
  signOut.addEventListener("click", () => {
    signingOut = true;
    render();
    keepIn.focus();
  });
  keepIn.addEventListener("click", () => {
    signingOut = false;
    render();
    signOut.focus();
  });
  confirmOut.addEventListener("click", () => void run(async () => {
    signingOut = false;
    await desktop.deleteClaudePlan();
    test = undefined;
  }).then(() => host.changed()));
  pasteLink.addEventListener("click", () => host.openModal(pasteLink));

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
    const share = host.share();
    const note = t(signingIn ? "claudeLoginWaiting" : signInError ?? (saved === undefined ? "claudePlanUnknown"
      : !has ? "claudeLoginOut" : share.devices > 0 && share.shared > 0 ? "claudeLoginShared" : "claudeLoginKept"));
    if (loginNote.textContent !== note) loginNote.textContent = note;
    loginNote.toggleAttribute("data-warning", signInError !== undefined);
    pasteLink.hidden = has || signInError === undefined;
    signIn.hidden = has;
    signIn.disabled = signingIn || Boolean(locked);
    signIn.setAttribute("aria-busy", String(signingIn));
    cancelSignIn.hidden = !signingIn;
    shareTip.hidden = !has || signingOut;
    signOutTip.hidden = !has || signingOut;
    confirmLine.hidden = !has || !signingOut;
    // Sharing is on by default, so with no device yet the switch shows on and waits for one.
    shareInput.checked = sharePending ?? (share.devices === 0 || share.shared > 0);
    shareInput.disabled = Boolean(locked) || share.devices === 0;
    shareTip.dataset.tip = locked ?? t(share.devices === 0 ? "internetAccessNoMac" : "claudeLoginShare");
    signOut.disabled = Boolean(locked);
    signOut.setAttribute("aria-label", t("claudeSignOut"));
    signOutTip.dataset.tip = locked ?? t("claudeSignOut");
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
    login,
    panel,
    /** Whether this Mac keeps a Claude sign-in. */
    saved: (): boolean => saved === true,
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
      panel.hidden = !open;
    },
    heading(): { title: string; note: string } {
      return { title: t("claudePlanTitle"), note: t("claudePlanAbout") };
    },
  };
}

export type ClaudePlan = ReturnType<typeof mountClaudePlan>;
