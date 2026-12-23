import "./meeting-participants.css";
import { type MeetingVoices } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill, h, icon, setAttribute, setText } from "../ui/dom";
import { mountPopover } from "../ui/menus";
import { durations, fadeThrough, hideNow, setHidden } from "../ui/motion";
import { actionButton, countBadge, iconButton, textLink } from "../ui/ui";
import { placeVoicePanel, voicePicker } from "./meeting-voices";
import { speakerColor, speakerName, type LiveVoices, type Turn } from "./meeting-live";

type Host = {
  translate(key: Message): string;
  refreshIcons(): void;
  fail(error: unknown): void;
  buttonLabelKey?: Message;
};

type Participants = {
  meeting: string;
  turns: readonly Turn[];
  voices: LiveVoices;
  /** The names in the header of the meeting, and the name of the person at the device. */
  people?: readonly string[];
  owner?: string | null;
  applied(voices: MeetingVoices): void;
};

const sameName = (name: string): string => name.trim().toLocaleLowerCase();

/**
 * Everybody of a meeting: the id of each voice that was heard, in order, and then the names that the person added and no
 * voice has. Every count of participants is the length of this list.
 */
export function participantsOf(turns: readonly Pick<Turn, "speaker">[], voices: Pick<LiveVoices, "names" | "proposals" | "merged">, people: readonly string[], owner?: string | null): string[] {
  const heard = new Set<string>();
  for (const turn of turns) if (turn.speaker) heard.add(voices.merged?.[turn.speaker] ?? turn.speaker);
  const taken = new Set([...heard].flatMap(id => [voices.names[id], voices.proposals[id]?.name, id === "you" ? owner : undefined]).filter(name => !!name).map(name => sameName(name!)));
  return [...heard, ...people.filter(name => !taken.has(sameName(name)))];
}

/** One dialog for the list, naming and merging. Only settled turns have voices the vault can name. */
export function meetingParticipants(host: Host, frame: HTMLElement) {
  const t = host.translate;
  const label = h("span", { class: "meeting-participants-label" });
  const count = countBadge("", { class: "meeting-participants-count" });
  const root = actionButton({ icon: "users", label: [label, count], class: "meeting-participants", attributes: { hidden: true } });
  const title = h("strong");
  const back = iconButton({ icon: "chevron-left", label: t("back"), tip: false, onClick: () => list(editing) });
  hideNow(back.root, true);
  const dismiss = iconButton({ icon: "x", label: t("close"), tip: false, onClick: () => {
    popover.close();
    root.focus({ preventScroll: true });
  } });
  const body = h("div", { class: "participant-body" });
  const panel = h("div", { class: "meeting-participants-panel", role: "dialog" },
    h("div", { class: "participant-top" }, back.root, title, dismiss.root), body);
  frame.append(panel);
  let data: Participants | null = null;
  let people = new Map<string, Turn>();
  /** The people that the person added and no voice has. */
  let others: string[] = [];
  let editing: string | null = null;
  const resize = new ResizeObserver(place);
  const popover = mountPopover(root, panel, {
    onClose() {
      resize.disconnect();
      frame.removeEventListener("scroll", scrolled, true);
      editing = null;
      window.setTimeout(() => { if (!popover.isOpen()) body.replaceChildren(); }, durations.fadeIn);
    },
  });
  root.setAttribute("aria-haspopup", "dialog");
  root.addEventListener("click", () => {
    if (!popover.isOpen()) return;
    place();
    resize.observe(frame);
    frame.addEventListener("scroll", scrolled, true);
    list(null, true);
  });
  panel.addEventListener("focusout", event => {
    if (event.relatedTarget instanceof Node && event.relatedTarget !== root && !panel.contains(event.relatedTarget)) popover.close();
  });

  function scrolled(event: Event): void {
    if (event.target instanceof Element && event.target.contains(root)) place();
  }

  function place(): void {
    placeVoicePanel(frame, panel, root, true);
  }

  function person(id: string): string {
    return speakerName(id, t, new Map(Object.entries(data!.voices.names)));
  }

  function description(id: string): HTMLElement {
    const dot = h("span", { class: "participant-dot" });
    dot.style.backgroundColor = speakerColor(id);
    const { names, proposals, known } = data!.voices;
    const suggested = !names[id] && proposals[id]?.name;
    // One wording for a name that waits for a yes, as the chips and the header say it.
    const name = suggested ? fill(t("voicePendingName"), { name: suggested }) :
      known.includes(id) ? fill(t("voicePendingName"), { name: person(id) }) : person(id);
    const quote = people.get(id)!.texts.join("").trim();
    return h("span", { class: "participant-description" }, dot,
      h("strong", { title: name }, name), h("span", {}, quote.length > 120 ? quote.slice(0, 119) + "…" : quote));
  }

  function list(focus: string | null, immediate = false): void {
    editing = null;
    const render = () => {
      if (!data || !popover.isOpen() || editing) return;
      if (immediate) hideNow(back.root, true);
      else setHidden(back.root, true);
      const silent = others.map(name => h("div", { class: "participant-row" }, h("span", { class: "participant-description" },
        h("span", { class: "participant-dot", "data-silent": "" }), h("strong", { title: name }, name), h("span", {}, t("voiceSilent")))));
      const rows: HTMLElement[] = Array.from(people.keys(), id => id === "you"
        ? h("div", { class: "participant-row" }, description(id))
        : textLink({ class: "participant-row", label: [description(id), icon("pencil")],
          attributes: { "data-voice": id }, onClick: () => edit(id) }));
      rows.push(...silent);
      body.replaceChildren(...(rows.length ? rows : [h("p", { class: "setting-note" }, t("voiceParticipantsEmpty"))]));
      host.refreshIcons();
      const chosen = rows.find(row => row.dataset.voice === focus) ?? body.querySelector("button") ?? dismiss.button;
      chosen.focus({ preventScroll: true });
      chosen.scrollIntoView({ block: "nearest" });
    };
    if (immediate) render();
    else fadeThrough(body, render);
  }

  function edit(id: string): void {
    editing = id;
    fadeThrough(body, () => {
      if (!data || !popover.isOpen() || editing !== id || !people.has(id)) return;
      setHidden(back.root, false);
      const { meeting } = data;
      const naming = voicePicker(host, meeting, id, person(id), () => data?.meeting === meeting && people.has(id) ? data.voices : undefined, next => {
        if (!data || data.meeting !== meeting) return;
        // The document fetches the rewritten lines asynchronously. Update the open list now.
        draw({ ...data, voices: next });
        data.applied(next);
        if (popover.isOpen() && editing === id && body.contains(naming.root)) list(id);
      });
      body.replaceChildren(description(id), naming.root);
      host.refreshIcons();
      body.scrollTop = 0;
      naming.input.focus({ preventScroll: true });
    });
  }

  function draw(next: Participants | null): void {
    if (data?.meeting !== next?.meeting) {
      popover.close();
      body.replaceChildren();
    }
    const previous = data;
    data = next;
    setHidden(root, !data);
    const old = people;
    people = new Map();
    if (!data) return;
    for (const turn of data.turns) {
      if (!turn.speaker) continue;
      const id = data.voices.merged?.[turn.speaker] ?? turn.speaker;
      if (!people.has(id)) people.set(id, turn);
    }
    setText(label, t(host.buttonLabelKey ?? "docParticipants"));
    const before = others.join("\n");
    others = participantsOf(data.turns, data.voices, data.people ?? [], data.owner).slice(people.size);
    const size = people.size + others.length;
    setText(count, String(size));
    setAttribute(root, "aria-label", label.textContent + " " + size);
    setText(title, t("docParticipants"));
    setAttribute(panel, "aria-label", t("docParticipants"));
    back.setLabel(t("back"));
    dismiss.setLabel(t("close"));
    back.button.title = t("back");
    dismiss.button.title = t("close");
    if (!popover.isOpen()) return;
    if (editing) {
      if (!people.has(editing)) list(data.voices.merged?.[editing] ?? null);
      return;
    }
    if (old.size !== people.size || before !== others.join("\n") || [...people.keys()].some(id => !old.has(id) ||
      previous?.voices.names[id] !== next?.voices.names[id] || previous?.voices.known.includes(id) !== next?.voices.known.includes(id) ||
      previous?.voices.proposals[id]?.name !== next?.voices.proposals[id]?.name)) {
      list((document.activeElement as HTMLElement | null)?.dataset.voice ?? null);
    }
  }
  return { root, draw, close: popover.close };
}
