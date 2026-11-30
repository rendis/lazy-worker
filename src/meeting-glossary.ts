import { desktop } from "./desktop";
import { fill, h, icon, labels, note as makeNote, tipped } from "./dom";
import { messages, type Message } from "./messages";
import { durations, reducedMotion, still } from "./motion";

/**
 * "Palabras de tus reuniones" (Ajustes > General): the words that the person adds (names, products, terms) which their
 * meetings say and a model often hears wrong. One list of chips, kept encrypted in the vault. The transcript uses it as a
 * hint to spell them, and the AI uses it only to fix a misheard term when the context makes it clear. Every word is text
 * the person typed, shown as text only. A chip stays as the element it is and fades in and out.
 */
type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  fail(error: unknown): void;
  enabled(): boolean;
};

/** As `glossary::MAX_WORDS` and `MAX_WORD_CHARS` of the app. */
const MAX_WORDS = 60;
const MAX_WORD_CHARS = 40;

export function mountGlossary(host: Host) {
  const t = host.translate;
  const { bind, retranslate } = labels(t);
  /** The list as the app keeps it, or `undefined` while it cannot be read (the vault is locked). */
  let words: string[] | undefined;
  /** The message key of why the list cannot be read. */
  let blocked: string | undefined;
  let saving = false;

  const label = bind(h("span", { class: "setting-label", id: "meetings-glossary-label" }), "meetingsGlossary");
  const note = bind(h("span", { class: "setting-note" }), "meetingsGlossaryNote");
  const input = h("input", { type: "text", class: "meetings-glossary-input", maxlength: String(MAX_WORD_CHARS), spellcheck: "false", autocomplete: "off", "aria-labelledby": "meetings-glossary-label" });
  const add = h("button", { type: "button", class: "access-action outline" }, icon("plus"), bind(h("span"), "meetingsGlossaryAddButton"));
  const row = h("div", { class: "setting-row meetings-row meetings-glossary-row" }, icon("message-square-text"),
    h("span", { class: "option-text" }, label, note), h("span", { class: "meetings-end" }, input, add));
  const chips = h("div", { class: "meetings-glossary-chips", role: "list" });
  const empty = makeNote();
  const root = h("div", { class: "meetings-glossary" }, row, h("div", { class: "meetings-glossary-body" }, chips, empty.root));

  const shown = new Map<string, HTMLElement>();

  function chip(word: string): HTMLElement {
    const remove = h("button", { type: "button", class: "icon-button" }, icon("x"));
    const name = h("span", { class: "meetings-glossary-word", title: word }, word);
    const node = h("span", { class: "meetings-glossary-chip", role: "listitem" }, name, tipped(remove, fill(t("meetingsGlossaryRemove"), { word })));
    remove.addEventListener("click", () => void save((words ?? []).filter(known => known !== word)));
    // A chip fades in where it is added.
    if (!still(chips)) node.animate([{ opacity: 0 }, { opacity: 1 }], { duration: durations.fadeIn });
    return node;
  }

  /** Makes the chips match the list: new ones are added, gone ones fade out, the others stay as they are. */
  function draw(): void {
    const list = words ?? [];
    for (const [word, node] of shown) {
      if (list.includes(word)) continue;
      shown.delete(word);
      if (reducedMotion.matches || still(node)) node.remove();
      else {
        const fade = node.animate([{ opacity: 1 }, { opacity: 0 }], { duration: durations.fadeOut, fill: "forwards" });
        const end = () => node.remove();
        void fade.finished.then(end, end);
        window.setTimeout(end, durations.fadeOut + 60);
      }
    }
    for (const word of list) {
      let node = shown.get(word);
      if (!node) {
        node = chip(word);
        shown.set(word, node);
      }
      if (node.parentElement !== chips) chips.append(node);
    }
    host.refreshIcons();
    const message = blocked !== undefined ? t(blocked in messages.en ? blocked as Message : "meetingsLocked") : list.length === 0 ? t("meetingsGlossaryEmpty") : "";
    empty.set(message);
  }

  function render(): void {
    const ready = host.enabled() && words !== undefined && !saving;
    const full = (words?.length ?? 0) >= MAX_WORDS;
    input.disabled = !ready || full;
    add.disabled = !ready || full || input.value.trim() === "";
    input.placeholder = full ? fill(t("meetingsGlossaryFull"), { n: MAX_WORDS }) : t("meetingsGlossaryAdd");
    for (const button of chips.querySelectorAll("button")) button.disabled = !ready;
    draw();
  }

  async function save(next: string[]): Promise<void> {
    saving = true;
    render();
    try {
      words = await desktop.saveMeetingGlossary(next);
    } catch (error) {
      host.fail(error);
    } finally {
      saving = false;
      render();
    }
  }

  function submit(): void {
    const word = input.value.trim().split(/\s+/).join(" ");
    if (word === "" || !words) return;
    input.value = "";
    void save([...words, word]);
  }
  add.addEventListener("click", submit);
  input.addEventListener("input", render);
  input.addEventListener("keydown", event => {
    if (event.key === "Enter") {
      event.preventDefault();
      submit();
    }
  });

  return {
    root,
    render,
    /** Reads the list. A vault that is locked answers an error: the list says so and waits for the next read. */
    async load(): Promise<void> {
      try {
        words = await desktop.getMeetingGlossary();
        blocked = undefined;
      } catch (error) {
        blocked = typeof error === "string" ? error : "meetingsLocked";
      }
      render();
    },
    retranslate(): void {
      retranslate();
      render();
    },
  };
}
