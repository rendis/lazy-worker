import { fill, h, icon, setText } from "../ui/dom";
import { actionButton } from "../ui/ui";
import { appName } from "../bridge/meeting-title";
import type { MeetingPrompt } from "../bridge/desktop-types";
import type { Message } from "../i18n/messages";

/** The question, and the title of the meeting on hold. */
export type CardState = MeetingPrompt & { held: string | null };

export type CardWords = { title: string; line: string; note: string; yes: string; yesIcon: string; no: string; noIcon: string };

/** What the card says, with `seconds` left of a countdown. */
export function cardWords(state: CardState, seconds: number, t: (key: Message) => string): CardWords {
  const app = { app: appName(state.key) ?? state.app };
  if (state.kind === "separate") {
    return { title: t("cardSeparateTitle"), line: fill(t("cardSeparateAbout"), app), note: "", yes: t("cardSeparate"), yesIcon: "split", no: t("cardSame"), noIcon: "link-2" };
  }
  const title = fill(t(state.holds ? "cardOther" : "cardDetected"), app);
  const note = state.holds ? (state.held ? fill(t("cardHolds"), { title: state.held }) : t("cardHoldsThis")) : "";
  if (state.kind === "count") {
    return { title, line: fill(t("cardStarts"), { n: seconds }), note, yes: t("cardNow"), yesIcon: "circle-dot", no: t("cancel"), noIcon: "x" };
  }
  return { title, line: state.browser ? fill(t("cardAskBrowser"), app) : t("cardAsk"), note, yes: t("meetingsRecord"), yesIcon: "circle-dot", no: t("cardNotNow"), noIcon: "x" };
}

/** The card, which ticks by itself until `stop`. The bar at its foot drains with the time that is left. */
export function floatCard(state: CardState, t: (key: Message) => string, answer: (yes: boolean) => void): { root: HTMLElement; stop(): void } {
  const ends = Date.now() + state.leftMs;
  const seconds = () => Math.max(1, Math.ceil((ends - Date.now()) / 1000));
  const words = cardWords(state, seconds(), t);
  const line = h("p", { class: "float-card-line" }, words.line);
  const press = (yes: boolean) => () => {
    for (const button of [yesButton, noButton]) button.disabled = true;
    answer(yes);
  };
  const yesButton = actionButton({ label: words.yes, icon: words.yesIcon, tone: "primary", class: "float-card-yes", onClick: press(true) });
  const noButton = actionButton({ label: words.no, icon: words.noIcon, class: "float-card-no", onClick: press(false) });
  const root = h("section", { class: "float-card", role: "alertdialog", "aria-label": words.title, "data-kind": state.kind },
    h("h1", {}, icon(state.kind === "separate" ? "circle-help" : "audio-lines"), h("span", {}, words.title)),
    line, words.note ? h("p", { class: "float-card-note" }, words.note) : undefined,
    h("div", { class: "float-card-actions" }, yesButton, noButton));
  let tick: number | undefined;
  if (state.kind === "count") {
    const bar = h("span", { class: "float-card-time", "aria-hidden": "true" }, h("span", {}));
    bar.style.setProperty("--left", String(state.totalMs > 0 ? state.leftMs / state.totalMs : 0));
    bar.style.setProperty("--time", `${state.leftMs}ms`);
    root.append(bar);
    tick = window.setInterval(() => setText(line, cardWords(state, seconds(), t).line), 200);
  }
  return { root, stop: () => window.clearInterval(tick) };
}
