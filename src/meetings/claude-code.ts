import { desktop, type MeetingClaudeState, type MeetingEngine } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill, h, icon } from "../ui/dom";
import { actionButton } from "../ui/ui";

/**
 * Claude Code as who writes the summaries: the official program of Anthropic that the person has, with their own session.
 * The app opens a terminal on Anthropic's installer and sign-in, and only asks the program whether it is ready. The words of
 * its row in the list, and the view that takes the place of that list in the same window: what is missing while it is not
 * ready, and its three models once it is.
 */
type Translate = (key: Message) => string;

export const claudeModels = [["haiku", "Haiku", "claudeHaiku"], ["sonnet", "Sonnet", "claudeSonnet"], ["opus", "Opus", "claudeOpus"]] as const;
/** How often the window asks the program again while the person finishes in the terminal. */
const LOOK_EVERY = 2000;

/** What Claude Code is to the person now, in one line. */
export function claudeNote(claude: MeetingClaudeState | undefined, t: Translate): string {
  if (!claude?.known) return t("claudeNote");
  if (!claude.installed) return t("claudeNoteMissing");
  if (claude.outdated) return t("claudeNoteOld");
  if (!claude.signedIn) return t("claudeNoteSignedOut");
  if (claude.pays) return t("claudeNotePays");
  return claude.tier ? fill(t("claudeNoteReady"), { plan: claude.tier }) : t("claudeNoteReadyPlain");
}

/** What a press does while Claude Code is not ready: install it, update it, or sign in to it. */
export const claudeWay = (claude: MeetingClaudeState | undefined): { word: Message; glyph: string } =>
  (claude?.known && !claude.installed ? { word: "claudeInstall", glyph: "download" }
    : claude?.outdated ? { word: "claudeUpdate", glyph: "refresh-cw" } : { word: "meetingsPlanSignIn", glyph: "log-in" });

export function mountClaudeView(host: {
  translate: Translate;
  state(): MeetingClaudeState | undefined;
  engine(): MeetingEngine;
  suggested(): string;
  enabled(): boolean;
  /** Claude Code writes the summaries from now on, with this model or the one it has. */
  use(model?: string): void;
  /** Asks the program again; the state follows. */
  check(): Promise<void>;
  /** What the window says changed: its title and what it holds. */
  changed(): void;
  done(): void;
  refreshIcons(): void;
  fail(error: unknown): void;
}) {
  const t = host.translate;
  const root = h("div", { class: "claude-view" });
  let open = false;
  /** The terminal was opened, so the window waits for the person. */
  let opened = false;
  /** The program was asked as the view opened, and has not answered yet. */
  let checking = false;
  let visits = 0;
  let timer = 0;
  let drawn = "";

  const ready = () => host.state()?.signedIn === true;
  const inUse = () => {
    const engine = host.engine();
    return engine.kind === "plan" && engine.plan === "claude" ? engine : undefined;
  };

  function connect(): void {
    opened = true;
    render();
    desktop.connectMeetingClaude().catch((error: unknown) => {
      opened = false;
      render();
      host.fail(error);
    });
    look();
  }

  /** Asks again while the person is in the terminal. Once the session is there, Claude writes the summaries. */
  function look(): void {
    window.clearTimeout(timer);
    if (!open || ready()) return;
    timer = window.setTimeout(() => void ask(), LOOK_EVERY);
  }
  async function ask(): Promise<void> {
    window.clearTimeout(timer);
    const before = host.state()?.outdated;
    await host.check().catch(() => {});
    if (!open) return;
    // The terminal only updated it: a session that is missing too has its own step.
    if (before && !host.state()?.outdated && !ready()) opened = false;
    if (ready() && !inUse()) host.use();
    host.changed();
    look();
  }
  // Back from the terminal or the browser, they may have just finished.
  window.addEventListener("focus", () => {
    if (open && opened && !ready()) void ask();
  });

  function steps(): HTMLElement[] {
    const claude = host.state();
    const step = (at: number, words: Message, state: "done" | "now" | "next") => h("li", { "data-state": state, "aria-current": state === "now" ? "step" : undefined },
      h("span", { class: "claude-step-mark", "aria-hidden": "true" }, state === "done" ? icon("check") : state === "now" && (opened || checking) ? icon("loader-circle") : String(at)), h("span", {}, t(words)));
    const outdated = Boolean(claude?.outdated);
    const installed = Boolean(claude?.installed) && !outdated;
    const terminal = actionButton({
      icon: "square-terminal", label: t(opened ? "claudeTerminalAgain" : "claudeTerminal"), tone: opened ? "secondary" : "primary",
      attributes: { "data-claude": "terminal" }, onClick: connect,
    });
    terminal.disabled = checking || !host.enabled();
    return [
      h("p", { class: "setting-note" }, t(opened ? "claudeConnectWait" : "claudeConnectNote")),
      h("ol", { class: "claude-steps", role: "list" }, step(1, outdated ? "claudeStepUpdate" : "claudeStepInstall", installed ? "done" : "now"), step(2, "claudeStepSignIn", installed ? "now" : "next")),
      ...(outdated ? [h("p", { class: "setting-note" }, t("claudeOldBrew"))] : []),
      h("p", { class: "setting-note claude-private" }, icon("lock"), h("span", {}, t("claudePrivate"))),
      h("div", { class: "claude-foot" }, terminal),
    ];
  }

  function models(): HTMLElement[] {
    const claude = host.state()!;
    const engine = inUse();
    const chosen = engine?.model ?? host.suggested();
    const rows = claudeModels.map(([id, name, note]) => {
      const row = h("button", { type: "button", role: "radio", class: "meetings-models-row claude-model", "aria-checked": String(id === chosen), "aria-selected": String(id === chosen), "data-claude": id, tabindex: id === chosen ? "0" : "-1" },
        h("span", { class: "meetings-models-pick", "aria-hidden": "true" }),
        h("span", { class: "claude-model-name" }, h("strong", {}, name), id === host.suggested() ? h("span", { class: "meetings-models-suggested" }, t("meetingsModelSuggested")) : undefined),
        h("span", { class: "setting-note" }, t(note)));
      row.disabled = !host.enabled();
      row.addEventListener("click", () => host.use(id));
      return row;
    });
    const list = h("div", { class: "meetings-models-list", role: "radiogroup", "aria-label": t("meetingsModel") }, ...rows);
    list.addEventListener("keydown", event => {
      const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
      if (!step) return;
      event.preventDefault();
      const at = rows.findIndex(row => row === document.activeElement);
      const next = rows[(at + step + rows.length) % rows.length];
      next.focus();
      next.click();
    });
    return [
      h("p", { class: "claude-connected" }, icon("circle-check"), h("span", {}, claude.pays ? t("claudeConnectedPays") : claude.tier ? fill(t("claudeConnected"), { plan: claude.tier }) : t("claudeConnectedPlain"))),
      h("h3", { class: "section-label" }, t("meetingsModel")),
      list,
      h("div", { class: "claude-foot" },
        h("p", { class: "setting-note claude-private" }, icon("lock"), h("span", {}, t("claudeOnlyText"))),
        actionButton({ icon: "check", label: t("pairDone"), tone: "primary", attributes: { "data-claude": "done" }, onClick: () => host.done() })),
    ];
  }

  function render(): void {
    if (!open) return;
    const said = JSON.stringify([host.state(), host.engine(), host.enabled(), opened, checking, t("claudeNote")]);
    if (said === drawn) return;
    drawn = said;
    const focused = root.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.claude : undefined;
    root.setAttribute("aria-busy", String(checking));
    root.replaceChildren(...(ready() ? models() : steps()));
    if (focused) (root.querySelector<HTMLElement>(`[data-claude="${focused}"]`) ?? root.querySelector<HTMLElement>("[data-claude='done']"))?.focus({ preventScroll: true });
    host.refreshIcons();
  }

  return {
    root,
    title: (): Message => (ready() ? "claudeWrites" : "claudeConnect"),
    /**
     * Shows the view, once the program said how it is now: the person may have just finished by themselves. What is missing
     * opens in the terminal at once, because the press that led here asked for it by its name (`named`); an installation that
     * no button named waits for a press here.
     */
    show(named: boolean): void {
      const before = host.state();
      const saidInstall = named && Boolean(before?.known) && !before?.installed;
      const visit = ++visits;
      open = true;
      opened = false;
      checking = true;
      drawn = "";
      if (ready() && !inUse()) host.use();
      render();
      void host.check().catch(() => {}).then(() => {
        if (!open || visit !== visits) return;
        checking = false;
        const claude = host.state();
        if (ready()) {
          if (!inUse()) host.use();
        } else if (claude?.known && (claude.installed || saidInstall)) return connect();
        host.changed();
      });
    },
    hide(): void {
      open = false;
      window.clearTimeout(timer);
    },
    render,
  };
}
