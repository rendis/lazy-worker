import "./meeting-voices.css";
import { desktop, type MeetingSpeakerTarget, type MeetingVoice, type MeetingVoices } from "../bridge/desktop";
import { collapse, fill, h, icon, setText } from "../ui/dom";
import type { LivePicture, LiveProposal, LiveVoices, Turn } from "./meeting-live";
import { clock } from "./meeting-live";
import type { Message } from "../i18n/messages";
import { durations, setHidden } from "../ui/motion";
import { actionButton, confirmCard, iconButton, textField, textLink } from "../ui/ui";
import { mountWindow } from "../ui/windows";

/**
 * Naming voices (storytelling section 8, mockup 03) and looking at the pictures of shared screens (section 5).
 *
 * A voice that the app does not know shows as "Persona n" with a dashed outline. A press on it opens a small popover. When the
 * app read a name on the meeting window while the voice spoke, the popover asks "¿Es Laura Méndez?" and gives the proof
 * as text: how often the name was seen, and two things the voice said. "Sí" names the voice, "No" stops that name for it,
 * and the search field also accepts a new name. Two voices given one name become one. Without a proposal (Teams, or a voice that
 * the window never showed) the popover asks for the name. The popover shows no picture: no frame of the window is kept
 * for it. Every name and every quote is set as text: they came from a meeting or from another device's screen.
 */
type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  fail(error: unknown): void;
};

/** What the popover needs to ask about one voice of one meeting. */
export type VoiceCase = {
  meeting: string;
  voice: string;
  /** What the voice is called now: its name, or "Persona n". */
  label: string;
  /** The voice has a name that the person gave, or that a known voice of an earlier meeting gave. */
  name: string | null;
  proposal: LiveProposal | null;
  voiceState: LiveVoices;
  /** Up to two things that the voice said. */
  quotes: string[];
  /** The names changed: the view draws them. */
  applied(voices: MeetingVoices): void;
};

const QUOTE_CHARS = 140;

/** The program whose window showed a name, as the person calls it. */
const programName = (program: string): string => (program === "meet" ? "Meet" : program === "teams" ? "Teams" : "Zoom");

/** The two longest lines that a voice said, cut to a short quote. */
export function quotesOf(turns: readonly Turn[], voice: string): string[] {
  const said = turns.filter(turn => turn.speaker === voice).flatMap(turn => turn.segments.map(segment => segment.text.trim()));
  return said
    .filter(text => text.split(/\s+/).length >= 4)
    .sort((a, b) => b.length - a.length)
    .slice(0, 2)
    .map(text => (text.length > QUOTE_CHARS ? `${text.slice(0, QUOTE_CHARS).trimEnd()}…` : text));
}

// Match naming::same_person so typing an existing name asks the same question as picking it.
const nameKey = (name: string) => name.trim().replace(/\s+/gu, " ").toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");

// A saved identity is selected by id. A new name and a suggestion go through the same merge check.
export function voicePicker(host: Host, meeting: string, id: string, label: string, read: () => LiveVoices | undefined,
  applied: (voices: MeetingVoices) => void, showProposal = true) {
  const t = host.translate;
  const input = textField({ attributes: { maxlength: "60", placeholder: t("voiceSearch"), "aria-label": t("voiceSearch"), "data-1p-ignore": "true" } });
  const results = h("div", { class: "voice-results" });
  const notice = collapse(h("p", { class: "setting-note", role: "status" }, t("voiceConfirmFirst")));
  type Choice = { name: string; target?: MeetingSpeakerTarget };
  let pending: { from: HTMLElement; target: string; choice: Choice } | undefined;
  let saved: MeetingVoice[] = [];
  let busy = false;
  const voiceDetail = h("span");
  const question = confirmCard({
    question: "", detail: voiceDetail, yes: t("voiceJoin"), yesIcon: "users",
    onNo: () => clear(),
    onYes: () => {
      const state = read();
      if (!pending || !state || (pending.target !== "you" &&
        (nameKey(state.names[pending.target] ?? "") !== nameKey(pending.choice.name) || state.known.includes(pending.target)))) {
        clear();
        draw();
        return;
      }
      apply(pending.choice);
    },
  });
  const root = h("div", { class: "voice-picker" }, h("label", { class: "voice-search" }, icon("search"), input), notice.root, results);

  function clear(): void {
    pending = undefined;
    question.close();
    notice.set(false);
  }

  function apply({ name, target }: Choice): void {
    if (busy) return;
    busy = question.yes.disabled = true;
    root.setAttribute("aria-busy", "true");
    const request = target ? desktop.assignMeetingSpeaker(meeting, id, target) : desktop.nameMeetingSpeaker(meeting, id, name);
    request.then(applied).catch(error => host.fail(error)).finally(() => {
      busy = question.yes.disabled = false;
      root.removeAttribute("aria-busy");
    });
  }

  function submit(choice: Choice, from: HTMLElement): void {
    const state = read();
    if (busy || !state || !choice.name.trim()) return;
    clear();
    const self = choice.target?.kind === "self";
    const matches = Object.keys(state.names).filter(other => other !== id && other !== "you" && nameKey(state.names[other]) === nameKey(choice.name));
    const target = self ? "you" : matches.find(other => !state.known.includes(other));
    if (target) {
      pending = { from, target, choice };
      setText(question.question, fill(t(self ? "voiceSelfAsk" : "voiceJoinAsk"), { from: label, to: choice.name }));
      setText(voiceDetail, fill(t(self ? "voiceSelfDetail" : "voiceJoinDetail"), { from: label, to: choice.name }));
      question.open(from);
    } else if (matches.length) {
      notice.set(true);
    } else {
      apply(choice);
    }
  }

  function draw(): void {
    const state = read();
    if (!state) return;
    const name = input.value.trim();
    const query = nameKey(name);
    const rows: HTMLElement[] = [];
    const inMeeting = new Set<string>();
    const exact: HTMLButtonElement[] = [];
    function add(title: string, choice: Choice, glyph?: string, hint?: string): void {
      const initials = title.split(/\s+/u).slice(0, 2).map(word => Array.from(word)[0]).join("").toUpperCase();
      const row = textLink({ class: "voice-option", attributes: { "aria-label": hint ? title + " · " + hint : title }, label: [
        h("span", { class: "voice-avatar", "aria-hidden": true }, glyph ? icon(glyph) : initials),
        h("span", { class: "voice-option-name", title }, title), hint && h("span", { class: "voice-option-hint" }, hint),
      ], onClick: () => submit(choice, row) });
      rows.push(row);
      if (nameKey(choice.name) === query || (choice.target?.kind === "self" && nameKey(title) === query)) exact.push(row);
    }
    if (!query || [t("voiceSelf"), t("liveYou")].some(text => nameKey(text).includes(query))) {
      add(t("voiceSelf"), { name: t("liveYou"), target: { kind: "self" } }, "user-round");
    }
    const proposal = state.known.includes(id) ? state.names[id] : state.proposals[id]?.name;
    if (proposal && (showProposal || state.known.includes(id)) && nameKey(proposal).includes(query)) {
      add(proposal, { name: proposal }, "check", t("voiceConfirm"));
      inMeeting.add(nameKey(proposal));
    }
    // The name came from how the voice sounds, and the window shows another one: the person decides.
    const shown = state.known.includes(id) ? state.proposals[id] : undefined;
    if (shown && nameKey(shown.name).includes(query)) {
      add(shown.name, { name: shown.name }, "monitor", fill(t("voiceShown"), { app: programName(shown.program) }));
      inMeeting.add(nameKey(shown.name));
    }
    for (const [other, person] of Object.entries(state.names)) {
      const key = nameKey(person);
      if (other === id || other === "you" || state.known.includes(other) || !key.includes(query) || inMeeting.has(key)) continue;
      add(person, { name: person }, "users", t("voiceJoin"));
      inMeeting.add(key);
    }
    const matches = saved.filter(person => nameKey(person.name).includes(query) && !inMeeting.has(nameKey(person.name)));
    if (matches.length) rows.push(h("div", { class: "voice-section" }, t("voiceSaved")));
    for (const person of matches) {
      add(person.name, { name: person.name, target: { kind: "known", id: person.id } });
    }
    if (query && !exact.length) {
      add(fill(t("voiceNew"), { name }), { name }, "plus");
    }
    input.onkeydown = event => {
      if (event.key === "Enter" && !event.isComposing) {
        event.preventDefault();
        if (exact.length === 1) exact[0].click();
        else exact[0]?.focus();
      }
    };
    results.replaceChildren(...rows);
    host.refreshIcons();
  }
  input.addEventListener("input", () => { clear(); draw(); });
  draw();
  void desktop.listMeetingVoices().then(voices => {
    if (!root.isConnected || !read()) return;
    saved = voices.sort((a, b) => a.name.localeCompare(b.name));
    draw();
  }).catch(error => { if (root.isConnected) host.fail(error); });
  return { root, input, submit };
}

/** Leave room to scroll the complete form, including a merge question, on either side of its anchor. */
export function placeVoicePanel(frame: HTMLElement, panel: HTMLElement, anchor: HTMLElement, alignEnd: boolean): void {
  const at = anchor.getBoundingClientRect();
  const box = frame.getBoundingClientRect();
  const bounds = (frame.closest(".meeting-paper-scroll") ?? frame).getBoundingClientRect();
  const below = Math.min(window.innerHeight, bounds.bottom) - at.bottom - 14;
  const above = at.top - Math.max(0, bounds.top) - 14;
  const up = below < 410 && above > below;
  panel.toggleAttribute("data-above", up);
  panel.style.setProperty("--popover-height", Math.max(0, Math.min(442, up ? above : below)) + "px");
  panel.style.top = up ? "auto" : (at.bottom - box.top + frame.scrollTop + 6) + "px";
  panel.style.bottom = up ? (box.top + frame.clientHeight - frame.scrollTop - at.top + 6) + "px" : "auto";
  const x = alignEnd ? at.right - panel.offsetWidth : at.left - 6;
  panel.style.left = Math.max(8, Math.min(frame.clientWidth - panel.offsetWidth - 8, x - box.left + frame.scrollLeft)) + "px";
}

/** The popover over `frame`, which is `position: relative` and holds the transcript. One is open at a time. */
export function mountVoicePopover(host: Host, frame: HTMLElement) {
  const t = host.translate;
  const panel = h("div", { class: "voice-popover popover", role: "dialog", inert: true, "aria-label": t("voiceRename") });
  frame.append(panel);
  let current: HTMLElement | null = null;

  function scrolled(event: Event): void {
    if (!panel.contains(event.target as Node)) close();
  }

  function close(): void {
    if (!panel.hasAttribute("data-open")) return;
    panel.removeAttribute("data-open");
    panel.inert = true;
    document.removeEventListener("pointerdown", outside, true);
    frame.removeEventListener("scroll", scrolled, true);
    current?.focus({ preventScroll: true });
    current = null;
    window.setTimeout(() => { if (panel.inert) panel.replaceChildren(); }, durations.fadeIn);
  }
  const outside = (event: PointerEvent) => {
    const target = event.target as Node;
    // The question of a name floats at its choice, outside the panel: answering it is no press outside.
    if (target instanceof Element && target.closest(".confirm-card")) return;
    if (!panel.contains(target) && !current?.contains(target)) close();
  };
  panel.addEventListener("keydown", event => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close();
  });

  function open(anchor: HTMLElement, voice: VoiceCase): void {
    current = anchor;
    panel.setAttribute("aria-label", t("voiceRename"));
    const proposal = voice.name === null ? voice.proposal : null;
    const heading = h("div", { class: "voice-head" }, icon("user-round"), h("strong", {}, voice.label));
    const title = h("p", { class: "voice-title" }, proposal ? fill(t("voiceAsk"), { name: proposal.name }) : t(voice.name === null ? "voiceWho" : "voiceRename"));
    const evidence = proposal ? h("p", { class: "voice-evidence" }, fill(t("voiceEvidence"), { app: programName(proposal.program), votes: proposal.votes, of: proposal.of })) : false;
    const said = voice.quotes.length > 0
      ? h("div", { class: "voice-said" }, h("strong", {}, t("voiceSaid")), ...voice.quotes.map(quote => h("p", { class: "voice-quote" }, `«${quote}»`)))
      : false;

    const apply = (voices: MeetingVoices) => {
      voice.applied(voices);
      if (current === anchor) close();
    };
    const naming = voicePicker(host, voice.meeting, voice.voice, voice.label, () => voice.voiceState, apply, false);
    const yes = actionButton({ icon: "check", label: proposal ? fill(t("voiceYes"), { name: proposal.name.split(" ")[0] }) : "", tone: "primary", class: "voice-yes" });
    const no = actionButton({ icon: "x", label: t("voiceNo"), class: "voice-no" });
    yes.addEventListener("click", () => proposal && naming.submit({ name: proposal.name }, yes));
    no.addEventListener("click", () => void desktop.rejectMeetingName(voice.meeting, voice.voice).then(apply).catch(error => host.fail(error)));
    const choices = proposal ? h("div", { class: "voice-choices" }, yes, no) : false;
    const privacy = h("p", { class: "voice-privacy" }, icon("lock"), h("span", {}, t("voicePrivacy")));
    panel.replaceChildren(...([heading, title, evidence, choices, naming.root, said, privacy] as (HTMLElement | false)[]).filter((part): part is HTMLElement => part !== false));
    host.refreshIcons();

    placeVoicePanel(frame, panel, anchor, false);
    panel.style.overflowY = "auto";
    panel.scrollTop = 0;
    panel.setAttribute("data-open", "");
    panel.inert = false;
    document.addEventListener("pointerdown", outside, true);
    frame.addEventListener("scroll", scrolled, true);
    (proposal ? yes : naming.input).focus({ preventScroll: true });
  }

  return { open, close, isOpen: () => panel.hasAttribute("data-open"), root: panel };
}

let viewer: ReturnType<typeof makePictureViewer> | undefined;

/** The large picture of a shared screen, in the one window of the app for it (`index.html`). Every view shares it. */
export function pictureViewer(host: Pick<Host, "translate">) {
  viewer ??= makePictureViewer(host);
  return viewer;
}

/** A picture of the viewer: where to read it, and its caption. */
export type ViewerPicture = { url: string; words: string };

function makePictureViewer(host: Pick<Host, "translate">) {
  const t = host.translate;
  const shell = document.getElementById("meetings-picture-window")!;
  const image = shell.querySelector<HTMLImageElement>("img")!;
  const caption = shell.querySelector<HTMLElement>("h2")!;
  const closeButton = document.getElementById("meetings-picture-close") ?? undefined;
  let pictures: ViewerPicture[] = [];
  let at = 0;

  // Previous and next sit in the header beside the count, so the picture keeps its room. They stop at the ends.
  const previousControl = iconButton({ icon: "chevron-left", label: t("picturePrevious") });
  const nextControl = iconButton({ icon: "chevron-right", label: t("pictureNext") });
  const previous = previousControl.button;
  const next = nextControl.button;
  const previousTip = previousControl.root;
  const nextTip = nextControl.root;
  const count = h("span", { class: "picture-count", "aria-live": "polite" });
  closeButton?.before(previousTip, count, nextTip);

  function draw(): void {
    const picture = pictures[at];
    image.alt = t("pictureAlt");
    image.src = picture.url;
    setText(caption, picture.words);
    previous.disabled = at === 0;
    next.disabled = at === pictures.length - 1;
    for (const node of [count, previousTip, nextTip]) setHidden(node, pictures.length < 2);
    setText(count, `${at + 1} / ${pictures.length}`);
    previousControl.setLabel(t("picturePrevious"));
    nextControl.setLabel(t("pictureNext"));
  }
  function step(by: number): void {
    const to = at + by;
    if (to < 0 || to >= pictures.length) return;
    at = to;
    draw();
  }
  previous.addEventListener("click", () => step(-1));
  next.addEventListener("click", () => step(1));

  const dialog = mountWindow(shell, closeButton, {
    // The picture leaves the page once the window has faded, so no broken image shows while it closes.
    onClose: () => window.setTimeout(() => { if (!shell.hasAttribute("data-open")) image.removeAttribute("src"); }, 400),
  });
  // The arrows move between pictures while the window is open, unless a field is being typed in. Escape closes it (`windows.ts`).
  document.addEventListener("keydown", event => {
    if (!dialog.isOpen() || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === "ArrowLeft") step(-1);
    else if (event.key === "ArrowRight") step(1);
    else return;
    event.preventDefault();
  });
  return {
    /** Opens the picture `index` of `list`. Closing the window gives the focus back to `from`. */
    openAt(list: ViewerPicture[], index: number, from?: HTMLElement): void {
      if (list.length === 0) return;
      pictures = list;
      at = Math.min(Math.max(index, 0), list.length - 1);
      draw();
      dialog.open(from, closeButton);
    },
    /** One picture, without a way to the others (the live view). */
    open(url: string, words: string, from?: HTMLElement): void {
      this.openAt([{ url, words }], 0, from);
    },
    close: () => dialog.close(),
  };
}

/** `Pantalla compartida · 12:38`: the picture of a moment of the meeting clock. */
export const pictureCaption = (translate: (key: Message) => string, picture: LivePicture): string =>
  fill(translate("pictureShared"), { time: clock(picture.atMs / 1000) });
