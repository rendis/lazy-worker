import type { MeetingBalance, MeetingEffort, MeetingModel, MeetingPlan, MeetingUsage } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill, h, setAttribute } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { hoverCard } from "../ui/ui";
import { formatHourMinute, formatShortDay } from "../ui/time";

/**
 * The words about a plan (ChatGPT, Copilot) that several places of Meetings say the same way: what a model costs, how
 * much of the plan is left, and which effort a model takes. Every number comes from the service; none is ours.
 */

type Translate = (key: Message) => string;

/** A plan with "· your plan", as its row in the settings names it. */
export const planTitle = { chatgpt: "meetingsEngineChatgpt", copilot: "meetingsEngineCopilot", claude: "meetingsEngineClaude" } as const satisfies Record<MeetingPlan, Message>;

/** The name of a plan as the app shows it ("ChatGPT", "Copilot", "Claude Code"), without "· your plan". */
export function planName(plan: MeetingPlan, t: Translate): string {
  return t(planTitle[plan]).split(" · ")[0];
}

/** The engine of a usage line or a quote (`chatgpt`, `copilot`, or the name of a provider server) in words. */
export function engineLabel(engine: string, t: Translate): string {
  return engine === "chatgpt" || engine === "copilot" || engine === "claude" ? planName(engine, t) : engine;
}

/** The words of an effort level ("Medium", "Medio"). */
export const effortWord = (effort: MeetingEffort, t: Translate): string =>
  t(effort === "low" ? "meetingsEffortLow" : effort === "medium" ? "meetingsEffortMedium" : "meetingsEffortHigh");

/** The mark of an effort, wherever an effort shows: three bars, as many lit as the effort is high. */
export function effortMark(effort: MeetingEffort): HTMLElement {
  return h("span", { class: "meetings-effort-mark", "data-level": effort, "aria-hidden": "true" }, h("span"), h("span"), h("span"));
}

const number = (value: number, language: string) => new Intl.NumberFormat(language, { maximumFractionDigits: 2 }).format(value);

/** The two prices of a model billed by tokens, as numbers alone for the columns of a list: credits for a million tokens in and out. */
export function tokenPrices(model: MeetingModel, language: string): { input: string; output: string } | undefined {
  const cost = model.cost;
  return cost && (cost.input !== null || cost.output !== null) ? { input: number(cost.input ?? 0, language), output: number(cost.output ?? 0, language) } : undefined;
}

/** What orders the models by cost: the multiplier of a use, else the credits of a million tokens in and out. None when the list does not say it. */
export function costWeight(model: MeetingModel): number | undefined {
  const cost = model.cost;
  if (!cost) return undefined;
  if (cost.input !== null || cost.output !== null) return (cost.input ?? 0) + (cost.output ?? 0);
  return cost.multiplier ?? undefined;
}

/** What a model costs in its plan, in a few words: "Included", "1× per use", or its credits for a million tokens. Empty when the list does not say it. */
export function costText(model: MeetingModel | undefined, t: Translate, language: string): string {
  const cost = model?.cost;
  if (!cost) return "";
  if (cost.input !== null || cost.output !== null) {
    return fill(t("meetingsCostTokens"), { input: number(cost.input ?? 0, language), output: number(cost.output ?? 0, language) });
  }
  if (cost.multiplier === null) return "";
  return cost.multiplier === 0 ? t("meetingsCostIncluded") : fill(t("meetingsCostMultiplier"), { n: number(cost.multiplier, language) });
}

/** What is left on an OpenRouter account: "US$23.85 left · 1,000 of 1,000 free requests today". Empty while nothing is known. */
export function balanceText(balance: MeetingBalance, t: Translate, language: string): string {
  const parts: string[] = [];
  if (balance.credits !== null) {
    const money = new Intl.NumberFormat(language, { style: "currency", currency: "USD", currencyDisplay: "symbol" }).format(balance.credits);
    parts.push(fill(t("meetingsRouterCredits"), { credits: money }));
  }
  if (balance.freeLeft !== null && balance.freeLimit !== null) {
    parts.push(fill(t("meetingsRouterFreeLeft"), { left: number(balance.freeLeft, language), limit: number(balance.freeLimit, language) }));
  }
  return parts.join(" · ");
}

/** How much of a plan is left and when it renews: "41% of the plan's credits left · renews 1 Jan". Empty while not known. Its longest text has about 50 characters. */
export function usageText(usage: MeetingUsage | null | undefined, t: Translate, language: string, now = Date.now()): string {
  if (!usage) return "";
  if (usage.unlimited) return t("meetingsUsageUnlimited");
  const key: Message = usage.window === "credits" ? "meetingsUsageCredits" : usage.window === "week" ? "meetingsUsageWeek" : "meetingsUsageSession";
  const left = fill(t(key), { percent: `${usage.left}%` });
  if (!usage.resetsAt || usage.resetsAt * 1000 <= now) return left;
  // Within a day the hour says it; after that, the day.
  const soon = usage.resetsAt * 1000 - now < 24 * 3600 * 1000;
  const when = soon ? formatHourMinute(usage.resetsAt, language) : formatShortDay(usage.resetsAt, language);
  return `${left} · ${fill(t("meetingsUsageRenews"), { when })}`;
}

/** Whether a plan has less left than the limit of the person. */
export function isLow(usage: MeetingUsage | null | undefined, limit: { action: string; percent: number }): boolean {
  return Boolean(usage) && limit.action !== "off" && !usage!.unlimited && usage!.left < limit.percent;
}

/**
 * The effort to save with a model: the wanted one when the model takes it, else the suggested one, else its first; none
 * for a model that does not reason. A model that the list does not hold keeps what was wanted.
 */
export function effortFor(model: MeetingModel | undefined, wanted: MeetingEffort | null, suggested: MeetingEffort): MeetingEffort | null {
  if (!model) return wanted;
  if (model.efforts.length === 0) return null;
  if (wanted && model.efforts.includes(wanted)) return wanted;
  return model.efforts.includes(suggested) ? suggested : model.efforts[0];
}

type MeterPlan = { plan: MeetingPlan; name: string; usage: MeetingUsage | null; low: boolean; /** Its model, for a plan that never says what is left (Claude Code). */ model?: string };
/** Who does one job now, in words: the engine, its model, its effort and what it costs. */
export type MeterJob = { label: string; glyph: string; engine: string; model: string; cost: string; effort: MeetingEffort | null; effortText: string };

/**
 * The meter of the plan that writes the summaries, in the heading of the library beside the pills: one small capsule
 * for every plan in use: a lone plan with its name, a bar of what is left, its percent and the day it renews; two plans
 * side by side in it, each with its mark, bar and percent. Under the pointer or the keyboard focus it
 * opens a card (`hoverCard`) that says who does each job (engine, model, effort, cost) and how much is left of each
 * plan in use, because the two jobs may use two plans. It turns amber under the limit of the person, and a press leads
 * to the summaries settings. It shows once a plan in use said how much is left;
 * Claude Code never says it, so it shows its model. Its longest text is "ChatGPT", "100%"
 * and "· 28 sept".
 */
export function mountPlanMeter(host: {
  translate: Translate;
  language(): string;
  /** The signed-in plans that the jobs use, the one of the summaries first. */
  plans(): MeterPlan[];
  /** Who does each job now. */
  jobs(): MeterJob[];
  glyph(plan: MeetingPlan): HTMLElement;
  icon(name: string): Element;
  open(): void;
}) {
  const t = host.translate;
  const button = h("button", { type: "button", class: "meetings-meter" });
  button.addEventListener("click", () => host.open());
  const card = hoverCard(button, { id: "meetings-meter-card", class: "meetings-meter-card", end: true });
  const root = h("span", { class: "meetings-meters" }, card.root);
  let drawn = "";

  /** Within a day the hour says it; after that, the day. */
  const renews = (usage: MeetingUsage) => {
    if (!usage.resetsAt || usage.resetsAt * 1000 <= Date.now()) return "";
    return usage.resetsAt * 1000 - Date.now() < 24 * 3600 * 1000 ? formatHourMinute(usage.resetsAt, host.language()) : formatShortDay(usage.resetsAt, host.language());
  };

  function render(): void {
    const plans = host.plans().filter(entry => entry.usage || entry.model);
    setHidden(root, plans.length === 0);
    if (plans.length === 0) return;
    const jobs = host.jobs();
    // Built again only when what it says changes, so a refresh never redraws it under the pointer.
    const said = JSON.stringify([jobs, plans, host.language()]);
    if (said === drawn) return;
    drawn = said;

    // One capsule for every plan in use: a lone plan shows its name and the day it renews; two share it, each with its
    // mark, its bar and its percent, and the card says the rest.
    const alone = plans.length === 1;
    button.replaceChildren(...plans.map(entry => {
      const usage = entry.usage;
      if (!usage) {
        return h("span", { class: "meetings-meter-part" },
          h("span", { class: "meetings-meter-glyph", "aria-hidden": "true" }, host.glyph(entry.plan)),
          alone ? h("span", { class: "meetings-meter-name" }, entry.name) : undefined,
          alone ? h("span", { class: "meetings-meter-detail" }, `· ${entry.model}`) : undefined);
      }
      const fillBar = h("span");
      fillBar.style.setProperty("--left", String(usage.left / 100));
      const when = renews(usage);
      return h("span", { class: "meetings-meter-part", "data-low": entry.low ? "" : undefined },
        h("span", { class: "meetings-meter-glyph", "aria-hidden": "true" }, host.glyph(entry.plan)),
        alone ? h("span", { class: "meetings-meter-name" }, entry.name) : undefined,
        usage.unlimited ? undefined : h("span", { class: "meetings-meter-bar", "aria-hidden": "true" }, fillBar),
        usage.unlimited ? undefined : h("span", { class: "meetings-meter-figure" }, `${usage.left}%`),
        usage.unlimited ? h("span", { class: "meetings-meter-detail" }, alone ? t("meetingsUsageUnlimited") : "∞")
          : alone && when ? h("span", { class: "meetings-meter-detail" }, `· ${when}`) : undefined);
    }));
    button.toggleAttribute("data-low", plans.some(entry => entry.low));
    setAttribute(button, "aria-label", plans.map(entry => `${entry.name}: ${entry.usage ? usageText(entry.usage, t, host.language()) : entry.model}`).join(". "));

    card.panel.replaceChildren(
      h("div", { class: "meetings-card-jobs" }, ...jobs.map(job => h("div", { class: "meetings-card-job" },
        h("span", { class: "meetings-card-glyph", "aria-hidden": "true" }, host.icon(job.glyph)),
        h("span", { class: "meetings-card-label" }, job.label),
        h("span", { class: "meetings-card-who" }, [job.engine, job.model].filter(Boolean).join(" · ")),
        h("span", { class: "meetings-card-how" },
          ...(job.effort ? [h("span", { class: "meetings-card-effort" }, effortMark(job.effort), job.effortText)] : []),
          ...(job.cost ? [h("span", {}, job.cost)] : []))))),
      ...plans.filter(entry => entry.usage).map(entry => {
        const left = entry.usage!;
        const cardBar = h("span");
        cardBar.style.setProperty("--left", String(left.unlimited ? 1 : left.left / 100));
        return h("div", { class: "meetings-card-plan", "data-low": entry.low ? "" : undefined },
          h("span", { class: "meetings-card-glyph", "aria-hidden": "true" }, host.glyph(entry.plan)),
          h("span", { class: "meetings-card-plan-name" }, entry.name),
          h("span", { class: "meetings-card-figure" }, left.unlimited ? "" : `${left.left}%`),
          h("span", { class: "meetings-meter-bar meetings-card-bar", "aria-hidden": "true" }, cardBar),
          h("span", { class: "meetings-card-left" }, usageText(left, t, host.language())));
      }));
  }

  return { root, render };
}
