import "./speaker-chips.css";
import { fill, h, setText } from "../ui/dom";
import { setTip } from "../ui/ui";
import type { Message } from "../i18n/messages";
import type { LiveProposal } from "./meeting-live";
import { speakerColor, speakerName } from "./meeting-live";
import { canonVoice, chipState, splitSpeakers, type ChipState, type SplitOptions } from "./speaker-tokens";

/**
 * The people of a meeting as chips, in every view that names them (the document, the live summary, the floating window,
 * the tasks, the transcript). A chip holds a voice and never a name: it reads the name when it is drawn and again at each
 * `update`, so a name that is confirmed or changed in one place shows in all of them without writing a summary again.
 *
 * A chip is a button when the view can name the voice (it opens the same popover as the transcript), and plain text
 * otherwise. The three states of a name are told by the shape and not only by the color (`chipState`): solid, dashed with
 * a "?", and dim with a soft pulse.
 */

export type PeopleData = {
  /** The names that were given or confirmed, by voice. */
  names: ReadonlyMap<string, string>;
  /** The names that wait for a yes. */
  proposals: ReadonlyMap<string, Pick<LiveProposal, "name">>;
  /** Each voice merged into another points to the one that owns its lines. */
  merged?: Readonly<Record<string, string>>;
  /** The voices whose speaker is still a first guess. */
  tentative?: ReadonlySet<string>;
};

export type PeopleHost = {
  translate(key: Message): string;
  /** A press on a chip names its voice (the popover of the transcript). Without it chips are not buttons. */
  open?(voice: string, from: HTMLElement): void;
};

export type People = ReturnType<typeof createPeople>;

/** What a voice is, by voice: the words of its chip, its color, and its state. */
export function createPeople(host: PeopleHost) {
  const t = host.translate;
  let data: PeopleData = { names: new Map(), proposals: new Map() };
  const chips = new Map<HTMLElement, string>();

  const canon = (voice: string) => canonVoice(voice, data.merged);
  const proposal = (voice: string): string | undefined => {
    const own = canon(voice);
    return data.names.has(own) ? undefined : data.proposals.get(own)?.name;
  };
  const state = (voice: string): ChipState => {
    const own = canon(voice);
    return chipState({ voice: own, named: data.names.has(own), proposed: proposal(own) !== undefined, tentative: data.tentative?.has(own) ?? false });
  };
  /** The name to show: the confirmed one, else the one that waits for a yes, else "Persona n". */
  const label = (voice: string): string => {
    const own = canon(voice);
    return proposal(own) ?? speakerName(own, t, data.names);
  };
  const note = (voice: string, pressable = host.open !== undefined): string => {
    const now = state(voice);
    const name = label(voice);
    if (now === "suggested") return fill(t("voicePendingName"), { name });
    if (now === "progress") return t("chipProgress");
    return pressable && canon(voice) !== "you" ? `${name} · ${t("voiceRename")}` : name;
  };

  function draw(chip: HTMLElement, voice: string): void {
    const own = canon(voice);
    const now = state(own);
    chip.dataset.state = now;
    chip.dataset.voice = own;
    chip.style.setProperty("--speaker", speakerColor(own));
    setText(chip.querySelector<HTMLElement>(".speaker-chip-name")!, label(own));
    chip.setAttribute("aria-label", note(own, chip.tagName === "BUTTON"));
    // The tip says what the dashed outline or the pulse means; a settled name needs none.
    const tipped = now === "suggested" || now === "progress";
    setTip(chip, tipped);
    if (tipped) chip.dataset.tip = now === "progress" ? t("chipProgress") : t("voicePending");
    else delete chip.dataset.tip;
  }

  /** A chip for a voice. It stays current: `update` draws it again. `plain` makes it a word with no press (inside a button or a card). */
  function chip(voice: string, plain = false): HTMLElement {
    const own = canon(voice);
    const press = !plain && host.open !== undefined && own !== "you";
    const element = h(press ? "button" : "span", { class: "speaker-chip", ...(press ? { type: "button" } : {}), contenteditable: "false" },
      h("span", { class: "speaker-chip-dot", "aria-hidden": "true" }), h("span", { class: "speaker-chip-name" }), h("span", { class: "speaker-chip-mark", "aria-hidden": "true" }, "?"));
    if (press) element.addEventListener("click", event => {
      event.preventDefault();
      event.stopPropagation();
      host.open?.(canon(chips.get(element) ?? voice), element);
    });
    chips.set(element, voice);
    draw(element, voice);
    return element;
  }

  return {
    chip, label, state, note, proposal, canon,
    color: (voice: string) => speakerColor(canon(voice)),
    /** The words of the voice for a place that cannot hold a chip (a label, a tip). */
    name: label,
    /** Sets `into` to the text with its speakers as chips, in place. A legacy text finds the old labels and the names too. */
    text(into: HTMLElement, text: string, options: Omit<SplitOptions, "names"> = {}): void {
      const parts = splitSpeakers(text, { ...options, names: options.legacy ? data.names : undefined });
      into.replaceChildren(...parts.map(part => (part.kind === "text" ? document.createTextNode(part.text) : chip(part.voice))));
    },
    /** The voices changed (a name, a yes, a merge): every chip that is still on the page says it. */
    update(next: PeopleData): void {
      data = next;
      for (const [element, voice] of chips) {
        if (!element.isConnected) chips.delete(element);
        else draw(element, voice);
      }
    },
    /** Draws every chip again with what is known (the language changed). */
    refresh(): void {
      this.update(data);
    },
  };
}
