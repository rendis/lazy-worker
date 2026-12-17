import "./speaker-chips.css";
import { fill, h, setText } from "../ui/dom";
import { setTip } from "../ui/ui";
import type { Message } from "../i18n/messages";
import type { LiveProposal } from "./meeting-live";
import { speakerColor, speakerName } from "./meeting-live";
import { canonVoice, chipState, splitSpeakers, voiceOfToken, type ChipState, type SplitOptions } from "./speaker-tokens";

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
  /** The voices that a known voice of an earlier meeting named: the name is there, but it still waits for a yes. */
  pending?: ReadonlySet<string>;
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
  /** The plain names and the avatars on the page, by the person they show (a token or a name), so a rename reaches them. */
  const plain = new Map<HTMLElement, { person: string; draw: (element: HTMLElement, person: string) => void }>();

  const canon = (voice: string) => canonVoice(voice, data.merged);
  const proposal = (voice: string): string | undefined => {
    const own = canon(voice);
    return data.names.has(own) ? undefined : data.proposals.get(own)?.name;
  };
  const state = (voice: string): ChipState => {
    const own = canon(voice);
    return chipState({ voice: own, named: data.names.has(own) && !(data.pending?.has(own) ?? false), proposed: proposal(own) !== undefined || (data.pending?.has(own) ?? false), tentative: data.tentative?.has(own) ?? false });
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

  /** A person (a voice `v3`, a token `@{v3}`, or the name a meeting that kept only its summary holds) as a voice, when it is one. */
  const voiceOf = (person: string): string | undefined => voiceOfToken(person) ?? (/^(v\d+|you)$/.test(person) ? person : undefined);
  /** The whole name of a person of a list, for a tip or a heading. */
  const full = (person: string): string => {
    const voice = voiceOf(person);
    return voice ? label(voice) : person.trim();
  };

  /**
   * How a sentence names a person: the first word of the name, unless another person of the meeting has a name that starts
   * with it; "Tú" and "Persona n" as they are. `person` is a voice, a token, or a plain name.
   */
  const short = (person: string): string => {
    const voice = voiceOf(person);
    const whole = full(person);
    const own = voice ? canon(voice) : undefined;
    if (own === "you" || (own && !data.names.has(own) && proposal(own) === undefined)) return whole;
    const first = (name: string) => name.trim().split(/\s+/)[0] ?? "";
    const mine = first(whole).toLowerCase();
    const others = new Set<string>();
    for (const other of [...data.names.keys(), ...data.proposals.keys()].map(canon)) if (other !== own && other !== "you") others.add(label(other));
    const shared = [...others].some(other => first(other).toLowerCase() === mine && other.toLowerCase() !== whole.toLowerCase());
    return shared ? whole : first(whole);
  };
  function draw(chip: HTMLElement, voice: string): void {
    const own = canon(voice);
    const now = state(own);
    chip.dataset.state = now;
    chip.dataset.voice = own;
    chip.style.setProperty("--speaker", speakerColor(own));
    // A short chip shows the first name and says the whole one in its tip.
    const brief = chip.hasAttribute("data-brief");
    setText(chip.querySelector<HTMLElement>(".speaker-chip-name")!, brief ? short(own) : label(own));
    chip.setAttribute("aria-label", note(own, chip.tagName === "BUTTON"));
    // The tip says what the dashed outline or the pulse means; a settled name needs none (a short chip says its whole name).
    const tipped = now === "suggested" || now === "progress" || brief;
    setTip(chip, tipped);
    if (tipped) chip.dataset.tip = now === "progress" ? t("chipProgress") : now === "suggested" ? t("voicePending") : label(own);
    else delete chip.dataset.tip;
  }

  /** A chip for a voice. It stays current: `update` draws it again. `plain` makes it a word with no press (inside a button or a card); `brief` shows the first name. */
  function chip(voice: string, plain = false, brief = false): HTMLElement {
    const own = canon(voice);
    const press = !plain && host.open !== undefined && own !== "you";
    const element = h(press ? "button" : "span", { class: "speaker-chip", ...(press ? { type: "button" } : {}), contenteditable: "false" },
      h("span", { class: "speaker-chip-dot", "aria-hidden": "true" }), h("span", { class: "speaker-chip-name" }), h("span", { class: "speaker-chip-mark", "aria-hidden": "true" }, "?"));
    if (press) element.addEventListener("click", event => {
      event.preventDefault();
      event.stopPropagation();
      host.open?.(canon(chips.get(element) ?? voice), element);
    });
    if (brief) element.setAttribute("data-brief", "");
    chips.set(element, voice);
    draw(element, voice);
    return element;
  }

  /** Keeps `element` saying what `person` is called now: `paint` runs now and at each `update`. */
  function keep(element: HTMLElement, person: string, paint: (element: HTMLElement, person: string) => void): HTMLElement {
    plain.set(element, { person, draw: paint });
    paint(element, person);
    return element;
  }

  const paintAvatar = (element: HTMLElement, person: string): void => {
    const voice = voiceOf(person);
    element.style.setProperty("--speaker", voice ? speakerColor(canon(voice)) : "var(--speaker-none)");
    const name = full(person);
    setText(element, voice && canon(voice) === "you" ? name : (name.match(/[\p{L}\p{N}]/u)?.[0] ?? "?").toUpperCase());
    element.dataset.tip = name;
    element.setAttribute("aria-label", name);
  };

  /** A person as a small round mark of their color with the first letter ("Tú" whole), and the name as a tip. */
  function avatar(person: string): HTMLElement {
    const element = h("span", { class: "speaker-avatar", role: "img", contenteditable: "false" });
    setTip(element, true);
    return keep(element, person, paintAvatar);
  }

  return {
    chip, label, state, note, proposal, canon, short, full, avatar,
    /** A person inside a sentence, as plain words with the short name (`short`), kept current. */
    word(person: string): HTMLElement {
      return keep(h("span", { class: "speaker-word", contenteditable: "false" }), person, (element, who) => setText(element, short(who)));
    },
    /** A person's whole name as plain words, kept current (the heading of a person of a daily). */
    whole(person: string): HTMLElement {
      return keep(h("span", { class: "speaker-whole" }), person, (element, who) => setText(element, full(who)));
    },
    /** The people of a topic as overlapping avatars, most lines first. */
    avatars(people: readonly string[]): HTMLElement {
      return h("span", { class: "speaker-avatars", contenteditable: "false" }, ...people.map(avatar));
    },
    /** "Esteban y Tú", "Ana, Luis y Tú": the short names, the last two joined by `and`. */
    joined(people: readonly string[], and: string): string {
      const names = people.map(short);
      return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} ${and} ${names[names.length - 1]}`;
    },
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
      for (const [element, { person, draw: paint }] of plain) {
        if (!element.isConnected) plain.delete(element);
        else paint(element, person);
      }
    },
    /** Draws every chip again with what is known (the language changed). */
    refresh(): void {
      this.update(data);
    },
  };
}
