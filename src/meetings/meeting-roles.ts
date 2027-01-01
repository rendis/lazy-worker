import type { MeetingPlan, MeetingRole, MeetingsSettings, MeetingsState, ProviderServerState } from "../bridge/desktop";
import type { Message } from "../i18n/messages";

/** The jobs of Meetings that a service does, and what the settings say of them. */

/** The switch of each job. */
export const roleFlag: Record<MeetingRole, "formatEnabled" | "summariesEnabled" | "sharedScreens"> = {
  format: "formatEnabled", summary: "summariesEnabled", slides: "sharedScreens",
};

/** Whether a plan is known to have no session. Claude Code says nothing until it was asked. */
export function planSignedOut(state: MeetingsState | undefined, plan: MeetingPlan): boolean {
  const found = state?.plans[plan];
  return found?.signedIn === false && (plan !== "claude" || state!.plans.claude.known);
}

/** What the button of each problem of Claude Code says. */
const claudeAsks: Partial<Record<Message, Message>> = { problemClaude: "meetingsPlanSignIn", problemClaudeMissing: "claudeInstall", problemClaudeOld: "claudeUpdate" };
export const claudeAsk = (problem: Message | undefined): Message | undefined => problem && claudeAsks[problem];

/** The problems that a sign-in ends, or what comes before it in Claude Code. */
export const asksSignIn = (problem: Message | undefined) => problem === "problemSignedOut" || (problem !== undefined && problem in claudeAsks);

/** What keeps the service of a job from working, apart from a model: a plan whose sign-in ended, a provider that is gone. */
export function roleProblem(role: MeetingRole, settings: MeetingsSettings, state: MeetingsState | undefined, servers: ProviderServerState[]): Message | undefined {
  if (!state) return undefined;
  const { engine } = settings[role];
  if (engine.kind === "plan" && planSignedOut(state, engine.plan)) {
    if (engine.plan !== "claude") return "problemSignedOut";
    const { installed, outdated } = state.plans.claude;
    return !installed ? "problemClaudeMissing" : outdated ? "problemClaudeOld" : "problemClaude";
  }
  if (engine.kind === "provider" && !servers.some(server => server.id === engine.server)) return "problemProvider";
  return undefined;
}

/** The jobs that send something: they are on and have a model. */
export function workingRoles(settings: MeetingsSettings): MeetingRole[] {
  return (["summary", "format", "slides"] as const).filter(role => settings[roleFlag[role]] && settings[role].engine.kind !== "unset");
}

/** The settings with a job that has no model, which removes no provider and no file. */
export const withoutModel = (settings: MeetingsSettings, role: MeetingRole): MeetingsSettings =>
  ({ ...settings, [role]: { engine: { kind: "unset" }, effort: null } });

/**
 * Repeats `look` each `every` ms while `wanted`, and does nothing otherwise. Call the answer whenever `wanted` may have
 * changed: it starts or stops the wait. Back after a longer pause, it looks at once.
 */
export function repeatWhile(wanted: () => boolean, every: number, look: () => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let last = Date.now();
  return function update(): void {
    if (!wanted()) {
      clearTimeout(timer);
      timer = undefined;
    } else {
      timer ??= setTimeout(() => {
        timer = undefined;
        if (!wanted()) return;
        last = Date.now();
        look();
        update();
      }, Math.max(0, last + every - Date.now()));
    }
  };
}
