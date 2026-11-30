import "./meeting-voices.css";
import { desktop, type MeetingVoices } from "./desktop";
import { collapse, fill, h, icon, setText, tipped } from "./dom";
import type { LivePicture, LiveProposal, Turn } from "./meeting-live";
import { clock } from "./meeting-live";
import type { Message } from "./messages";
import { mountWindow } from "./windows";

/**
 * Naming voices (storytelling section 8, mockup 03) and looking at the pictures of shared screens (section 5).
 *
 * A voice that the app does not know shows as "Persona n" with a dashed outline. A press on it opens a small popover. When the
 * app read a name on the meeting window while the voice spoke, the popover asks "¿Es Laura Méndez?" and gives the proof
 * as text: how often the name was seen, and two things the voice said. "Sí" names the voice, "No" stops that name for it,
 * and "Otro nombre" lets the person type. Two voices given one name become one. Without a proposal (Teams, or a voice that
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

/** The popover over `frame`, which is `position: relative` and holds the transcript. One is open at a time. */
export function mountVoicePopover(host: Host, frame: HTMLElement) {
  const t = host.translate;
  const panel = h("div", { class: "voice-popover popover", role: "dialog", inert: true, "aria-label": t("voiceRename") });
  frame.append(panel);
  let current: HTMLElement | null = null;

  function close(): void {
    if (!panel.hasAttribute("data-open")) return;
    panel.removeAttribute("data-open");
    panel.inert = true;
    document.removeEventListener("pointerdown", outside, true);
    frame.removeEventListener("scroll", close, true);
    current?.focus({ preventScroll: true });
    current = null;
  }
  const outside = (event: PointerEvent) => {
    const target = event.target as Node;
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
    const proposal = voice.name === null ? voice.proposal : null;
    const typing = proposal === null;
    const heading = h("div", { class: "voice-head" }, icon("user-round"), h("strong", {}, voice.label));
    const title = h("p", { class: "voice-title" }, proposal ? fill(t("voiceAsk"), { name: proposal.name }) : t(voice.name === null ? "voiceWho" : "voiceRename"));
    const evidence = proposal ? h("p", { class: "voice-evidence" }, fill(t("voiceEvidence"), { app: programName(proposal.program), votes: proposal.votes, of: proposal.of })) : false;
    const said = voice.quotes.length > 0
      ? h("div", { class: "voice-said" }, h("strong", {}, t("voiceSaid")), ...voice.quotes.map(quote => h("p", { class: "voice-quote" }, `«${quote}»`)))
      : false;

    const input = h("input", { class: "voice-input", type: "text", maxlength: "60", autocomplete: "off", spellcheck: "false", placeholder: t("voiceNamePlaceholder"), "aria-label": t("voiceNamePlaceholder"), value: voice.name ?? "" });
    const save = h("button", { type: "button", class: "access-action voice-save" }, icon("check"), h("span", {}, t("voiceSave")));
    const typed = collapse(h("div", { class: "voice-typed" }, input, save, h("p", { class: "voice-hint setting-note" }, t("voiceMerge"))));
    typed.set(typing);

    const run = (change: Promise<MeetingVoices>) => {
      change.then(voices => {
        voice.applied(voices);
        close();
      }).catch(error => host.fail(error));
    };
    const yes = h("button", { type: "button", class: "access-action voice-yes" }, icon("check"), h("span", {}, proposal ? fill(t("voiceYes"), { name: proposal.name.split(" ")[0] }) : ""));
    const no = h("button", { type: "button", class: "access-action outline voice-no" }, icon("x"), h("span", {}, t("voiceNo")));
    const other = h("button", { type: "button", class: "voice-other" }, icon("pencil"), h("span", {}, t("voiceOther")));
    yes.addEventListener("click", () => proposal && run(desktop.nameMeetingSpeaker(voice.meeting, voice.voice, proposal.name)));
    no.addEventListener("click", () => run(desktop.rejectMeetingName(voice.meeting, voice.voice)));
    other.addEventListener("click", () => {
      typed.set(true);
      input.focus({ preventScroll: true });
    });
    const submit = () => {
      const name = input.value.trim();
      if (name !== "" && name !== voice.name) run(desktop.nameMeetingSpeaker(voice.meeting, voice.voice, name));
    };
    save.addEventListener("click", submit);
    input.addEventListener("keydown", event => {
      if (event.key === "Enter") {
        event.preventDefault();
        submit();
      }
    });
    const choices = proposal ? h("div", { class: "voice-choices" }, yes, no, other) : false;
    const privacy = h("p", { class: "voice-privacy" }, icon("lock"), h("span", {}, t("voicePrivacy")));
    panel.replaceChildren(...([heading, title, evidence, said, choices, typed.root, privacy] as (HTMLElement | false)[]).filter((part): part is HTMLElement => part !== false));
    host.refreshIcons();

    const box = anchor.getBoundingClientRect();
    const around = frame.getBoundingClientRect();
    panel.style.top = `${box.bottom - around.top + frame.scrollTop + 8}px`;
    panel.style.left = `${Math.max(8, Math.min(box.left - around.left + frame.scrollLeft - 6, around.width - 340))}px`;
    panel.setAttribute("data-open", "");
    panel.inert = false;
    document.addEventListener("pointerdown", outside, true);
    frame.addEventListener("scroll", close, true);
    (proposal ? yes : input).focus({ preventScroll: true });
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
  const previous = h("button", { type: "button", class: "icon-button" }, icon("chevron-left"));
  const next = h("button", { type: "button", class: "icon-button" }, icon("chevron-right"));
  const previousTip = tipped(previous, t("picturePrevious"));
  const nextTip = tipped(next, t("pictureNext"));
  const count = h("span", { class: "picture-count", "aria-live": "polite" });
  closeButton?.before(previousTip, count, nextTip);

  function draw(): void {
    const picture = pictures[at];
    image.alt = t("pictureAlt");
    image.src = picture.url;
    setText(caption, picture.words);
    previous.disabled = at === 0;
    next.disabled = at === pictures.length - 1;
    count.hidden = previousTip.hidden = nextTip.hidden = pictures.length < 2;
    setText(count, `${at + 1} / ${pictures.length}`);
    previous.setAttribute("aria-label", t("picturePrevious"));
    next.setAttribute("aria-label", t("pictureNext"));
    previousTip.dataset.tip = t("picturePrevious");
    nextTip.dataset.tip = t("pictureNext");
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
