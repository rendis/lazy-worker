import type { MeetingEffort, MeetingModel, MeetingPlan, MeetingUsage } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill, h, setAttribute, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";
import { formatHourMinute, formatShortDay } from "../ui/time";

/**
 * The words about a plan (ChatGPT, Copilot) that several places of Meetings say the same way: what a model costs, how
 * much of the plan is left, and which effort a model takes. Every number comes from the service; none is ours.
 */

type Translate = (key: Message) => string;

const number = (value: number, language: string) => new Intl.NumberFormat(language, { maximumFractionDigits: 2 }).format(value);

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

/** The name of a model in a menu, with what it costs after it. */
export function modelLabel(model: MeetingModel, t: Translate, language: string): string {
  const cost = costText(model, t, language);
  return cost ? `${model.name} · ${cost}` : model.name;
}

type MeterPlan = { plan: MeetingPlan; name: string; usage: MeetingUsage | null; low: boolean };

/**
 * The meters of the plans, in the heading of the library: for each signed-in plan, its name, how much of it is left as
 * a bar and a percent, which limit that is and when it renews. A meter turns amber under the limit of the person. A
 * press leads to the summaries settings. A plan shows once its service said how much is left. The longest text of a
 * meter is the plan name (14 characters) over "weekly limit · renews 28 sept".
 */
export function mountPlanMeter(host: {
  translate: Translate;
  language(): string;
  /** The signed-in plans, the one that writes the summaries first. */
  plans(): MeterPlan[];
  glyph(plan: MeetingPlan): HTMLElement;
  open(): void;
}) {
  const t = host.translate;
  const root = h("span", { class: "meetings-meters" });
  const meters = new Map<MeetingPlan, { button: HTMLElement; draw(now: MeterPlan | undefined): void }>();

  function meter(plan: MeetingPlan) {
    const name = h("span", { class: "meetings-meter-name" });
    const detail = h("span", { class: "meetings-meter-detail" });
    const fillBar = h("span");
    const bar = h("span", { class: "meetings-meter-bar", "aria-hidden": "true" }, fillBar);
    const figure = h("span", { class: "meetings-meter-figure" });
    const button = h("button", { type: "button", class: "meetings-meter" },
      h("span", { class: "meetings-meter-glyph", "aria-hidden": "true" }, host.glyph(plan)), h("span", { class: "meetings-meter-words" }, name, detail), bar, figure);
    button.addEventListener("click", () => host.open());
    const draw = (now: MeterPlan | undefined) => {
      const usage = now?.usage;
      setHidden(button, !now || !usage);
      if (!now || !usage) return;
      setText(name, now.name);
      const window = t(usage.window === "credits" ? "meetingsMeterCredits" : usage.window === "week" ? "meetingsMeterWeek" : "meetingsMeterSession");
      const renews = usage.resetsAt && usage.resetsAt * 1000 > Date.now()
        ? fill(t("meetingsUsageRenews"), { when: usage.resetsAt * 1000 - Date.now() < 24 * 3600 * 1000 ? formatHourMinute(usage.resetsAt, host.language()) : formatShortDay(usage.resetsAt, host.language()) })
        : "";
      setText(detail, usage.unlimited ? t("meetingsUsageUnlimited") : [window, renews].filter(Boolean).join(" · "));
      setText(figure, usage.unlimited ? "" : `${usage.left}%`);
      setHidden(bar, usage.unlimited);
      fillBar.style.setProperty("--left", String(usage.left / 100));
      button.toggleAttribute("data-low", now.low);
      setAttribute(button, "aria-label", `${now.name}: ${usageText(usage, t, host.language())}`);
    };
    return { button, draw };
  }

  function render(): void {
    const now = host.plans();
    for (const entry of now) {
      if (!meters.has(entry.plan)) meters.set(entry.plan, meter(entry.plan));
    }
    // The plan that writes the summaries comes first.
    const order = now.map(entry => meters.get(entry.plan)!.button);
    if (order.some((button, at) => root.children[at] !== button)) root.append(...order);
    for (const [plan, drawn] of meters) drawn.draw(now.find(entry => entry.plan === plan));
  }

  return { root, render };
}
