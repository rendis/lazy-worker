import { desktop } from "../bridge/desktop";
import type { FilesMode, FilesScope, FilesUntil } from "../bridge/files";
import type { Language, Message } from "../i18n/messages";
import { fill, h, icon, setAttribute, setText } from "../ui/dom";
import { openContextMenu, type MenuChoice } from "../ui/menus";
import { fadeThrough, spotlight } from "../ui/motion";
import { chip, switchControl, textLink } from "../ui/ui";
import { formatClock, isToday } from "../ui/time";
import { isRecord } from "./device-context";
import { type DurationKind, durationKinds, endsToday, kindOf, minutesFor, sensibleHour } from "./durations";

export { type DurationKind, durationKinds, kindOf, minutesFor };

// The two sensitive permissions, Files and Terminal: one row each, the same in the permissions window and in pairing.
// Each has its own switch, its own duration, and its own state. Only the person at this device turns them on.

export type SensitiveId = "files" | "shell";
/** What Files reaches: where, and whether it may change files. */
export type FilesConfig = { scope: FilesScope; folders: string[]; mode: FilesMode };
/** What a row shows. `until` is the end the app keeps while it is on; `kind` the choice before the app has one (pairing). */
export type SensitiveState = {
  on: boolean;
  until?: FilesUntil;
  kind?: DurationKind;
  /** When the last grant ended by itself, while it is off. */
  expiredAt?: number;
  files?: FilesConfig;
  /** While a change is on its way, the switch waits. */
  busy?: boolean;
};

/** The ones that this system can give. */
export const sensitiveIds: SensitiveId[] = desktop.system.can.remoteFiles ? ["files", "shell"] : ["shell"];
const sensitiveText: Record<SensitiveId, { icon: string; label: Message; off: Message }> = {
  files: { icon: "folder", label: "permFiles", off: "sensFilesOff" },
  shell: { icon: "terminal", label: "permShell", off: "sensShellOff" },
};
export const sensitiveIcon = (id: SensitiveId): string => sensitiveText[id].icon;
export const sensitiveLabel = (id: SensitiveId): Message => sensitiveText[id].label;

/** The words of a duration as a choice: `1 hour`, `For today`, `Until 18:00`, `No limit`. */
export function kindText(t: (key: Message) => string, language: Language, kind: DurationKind, now = new Date()): string {
  if (kind === "hour") return t("shellOneHour");
  if (kind === "today") return t("durToday");
  if (kind === "off") return t("shellUntilOff");
  const end = sensibleHour(now);
  return end ? fill(t("durAt"), { time: formatClock(end.getTime() / 1000, language, now) }) : t("durToday");
}

/** The words of an end the app keeps: `No limit`, `For today`, `Until 18:00`, or the date with the time. */
export function untilText(t: (key: Message) => string, language: Language, until: FilesUntil, now = new Date()): string {
  if (until === "untilOff") return t("shellUntilOff");
  if (endsToday(until, now)) return t("durToday");
  return fill(t(isToday(until, now) ? "durAt" : "durAtDay"), { time: formatClock(until, language, now) });
}

// ---- What this device remembers ----

/** A grant as this device saw it: when it was given here, its end, and whether its end was told. */
type GrantRecord = { since?: number; end: FilesUntil; kind?: DurationKind; told?: boolean };
type Stored = {
  /** The last duration chosen for each permission, which the next switch on uses. */
  last: Partial<Record<SensitiveId, DurationKind>>;
  /** What Files reached last, which turning it on again shares. */
  files?: FilesConfig;
  /** What the last pairing window turned on, which the next one starts with. */
  pairing: Partial<Record<SensitiveId, DurationKind>>;
  grants: Record<string, Partial<Record<SensitiveId, GrantRecord>>>;
};
const storeKey = "lazy-worker-sensitive";
const kinds = new Set<unknown>(["hour", "today", "at", "off"]);
const isKind = (value: unknown): value is DurationKind => kinds.has(value);
const isUntil = (value: unknown): value is FilesUntil => value === "untilOff" || (typeof value === "number" && Number.isFinite(value));

function kindMap(value: unknown): Partial<Record<SensitiveId, DurationKind>> {
  if (!isRecord(value)) return {};
  return Object.fromEntries(sensitiveIds.filter(id => isKind(value[id])).map(id => [id, value[id]])) as Partial<Record<SensitiveId, DurationKind>>;
}

function filesConfig(value: unknown): FilesConfig | undefined {
  if (!isRecord(value)) return undefined;
  const { scope, folders, mode } = value;
  if (scope !== "folders" && scope !== "home" && scope !== "disk") return undefined;
  if (mode !== "read" && mode !== "readWrite") return undefined;
  if (!Array.isArray(folders) || folders.length > 16 || !folders.every(folder => typeof folder === "string")) return undefined;
  if (scope === "folders" && folders.length === 0) return undefined;
  return { scope, folders: [...folders] as string[], mode };
}

/**
 * Reads what this device remembers. It is a convenience of this device only: the app keeps the grants themselves, so
 * anything here that cannot be read is dropped.
 */
function read(): Stored {
  const empty: Stored = { last: {}, pairing: {}, grants: {} };
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(storeKey) ?? "{}");
    if (!isRecord(stored)) return empty;
    const grants: Stored["grants"] = {};
    if (isRecord(stored.grants)) {
      for (const [peer, value] of Object.entries(stored.grants)) {
        if (!isRecord(value)) continue;
        const entry: Partial<Record<SensitiveId, GrantRecord>> = {};
        for (const id of sensitiveIds) {
          const record = value[id];
          if (!isRecord(record) || !isUntil(record.end)) continue;
          entry[id] = {
            end: record.end,
            since: typeof record.since === "number" ? record.since : undefined,
            kind: isKind(record.kind) ? record.kind : undefined,
            told: record.told === true,
          };
        }
        grants[peer] = entry;
      }
    }
    return { last: kindMap(stored.last), pairing: kindMap(stored.pairing), files: filesConfig(stored.files), grants };
  } catch {
    return empty;
  }
}

/** What this device remembers of the sensitive permissions: the last choices, and each grant it saw. */
export function sensitiveStore() {
  let data = read();
  const save = (): void => {
    try {
      localStorage.setItem(storeKey, JSON.stringify(data));
    } catch {
      // Without storage, the next switch on starts from the defaults.
    }
  };
  return {
    /** The duration the next switch on uses: the last one chosen, or until the end of today the first time. */
    lastKind(id: SensitiveId): DurationKind {
      const kind = data.last[id] ?? "today";
      return minutesFor(kind) === undefined ? "today" : kind;
    },
    setLastKind(id: SensitiveId, kind: DurationKind): void {
      data.last[id] = kind;
      save();
    },
    lastFiles: (): FilesConfig | undefined => data.files,
    setLastFiles(config: FilesConfig): void {
      data.files = { scope: config.scope, folders: [...config.folders], mode: config.mode };
      save();
    },
    pairing: (): Partial<Record<SensitiveId, DurationKind>> => ({ ...data.pairing }),
    setPairing(choice: Partial<Record<SensitiveId, DurationKind>>): void {
      data.pairing = { ...choice };
      save();
    },
    record: (peer: string, id: SensitiveId): GrantRecord | undefined => data.grants[peer]?.[id],
    /** Notes a grant given here now: its end, the duration it came from, and since when it lasts. */
    granted(peer: string, id: SensitiveId, end: FilesUntil, kind: DurationKind | undefined, keepSince: boolean): void {
      const before = data.grants[peer]?.[id];
      const since = keepSince && before?.since !== undefined ? before.since : Math.floor(Date.now() / 1000);
      data.grants[peer] = { ...data.grants[peer], [id]: { since, end, kind } };
      save();
    },
    /** Notes a grant this device saw, keeping since when it lasts when its end is the same. */
    seen(peer: string, id: SensitiveId, end: FilesUntil): void {
      const before = data.grants[peer]?.[id];
      if (before && before.end === end) return;
      // A grant given here a moment ago ends where the app put it, a few seconds from what this device worked out.
      const close = before !== undefined && typeof before.end === "number" && typeof end === "number" && Math.abs(before.end - end) <= 120;
      data.grants[peer] = { ...data.grants[peer], [id]: { since: before?.since, end, kind: close ? before.kind : undefined } };
      save();
    },
    told(peer: string, id: SensitiveId): void {
      const before = data.grants[peer]?.[id];
      if (!before) return;
      data.grants[peer] = { ...data.grants[peer], [id]: { ...before, told: true } };
      save();
    },
    forget(peer: string, id?: SensitiveId): void {
      if (!data.grants[peer]) return;
      if (id) {
        const rest = { ...data.grants[peer] };
        delete rest[id];
        data.grants[peer] = rest;
      } else {
        delete data.grants[peer];
      }
      save();
    },
    peers: (): string[] => Object.keys(data.grants),
    reload(): void {
      data = read();
    },
  };
}
export type SensitiveStore = ReturnType<typeof sensitiveStore>;

// ---- The row ----

type RowHost = {
  translate(key: Message): string;
  language(): Language;
  refreshIcons(): void;
  fail(error: unknown): void;
};

/** The words of a shared place: the last part of each folder, or the whole home folder or disk. */
export function filesPlace(t: (key: Message) => string, config: FilesConfig): string {
  if (config.scope === "home") return t("filesScopeHome");
  if (config.scope === "disk") return t("filesScopeDisk");
  return config.folders.map(folder => folder.replace(/\/+$/, "").split("/").pop() || folder).join(", ");
}

/**
 * One sensitive permission: its icon, name, a line under it, its duration while it is on, and its switch. Turning the
 * switch applies at once through `onSwitch`; the duration enters beside the switch, sliding and fading in, and is a menu
 * (`onDuration`) that changes the end without turning it off. Files offers to change its folders (`onFolders`).
 */
export function sensitiveRow(host: RowHost, id: SensitiveId, actions: {
  onSwitch(on: boolean, input: HTMLInputElement): void;
  onDuration(kind: DurationKind, from: HTMLElement): void;
  onFolders?(from: HTMLElement): void;
}) {
  const t = host.translate;
  const text = sensitiveText[id];
  const toggle = switchControl({ attributes: { "data-sensitive": id } });
  const name = h("span", { class: "setting-label" });
  const lineText = h("span", { class: "sensitive-line-text" });
  const folders = actions.onFolders ? textLink({ label: h("span"), class: "sensitive-folders", onClick: () => actions.onFolders?.(folders!) }) : undefined;
  const line = h("span", { class: "setting-note sensitive-line" }, lineText, folders);
  const durationWords = h("span");
  const duration = chip({ label: durationWords, icon: "clock", trailing: "chevron-down", class: "sensitive-duration", attributes: { "aria-haspopup": "menu" } });
  // The chip takes no room while it is out: it grows, fades and slides in beside the switch (`.sensitive-slide`).
  const slide = h("span", { class: "sensitive-slide", inert: true }, h("span", {}, duration));
  const root = h("div", { class: "sensitive-row", "data-sensitive": id },
    icon(text.icon), h("label", { class: "sensitive-text" }, name, line), slide, toggle.root);
  // The label holds the words only, so a click on a link in the line does not reach the switch.
  root.querySelector("label")!.addEventListener("click", event => {
    if ((event.target as HTMLElement).closest(".text-link")) return;
    event.preventDefault();
    if (!toggle.input.disabled) toggle.input.click();
  });
  let state: SensitiveState = { on: false };
  /** The text of the line now, so a render that repeats does not fade it. */
  let lineKey = "";

  toggle.input.addEventListener("change", () => actions.onSwitch(toggle.input.checked, toggle.input));
  duration.addEventListener("click", () => {
    const box = duration.getBoundingClientRect();
    const current = state.kind ?? (state.until !== undefined ? kindOf(state.until) : undefined);
    const now = new Date();
    const choices: MenuChoice[] = durationKinds(now).map(kind => ({
      glyph: kind === current ? "check" : kind === "hour" ? "timer" : kind === "today" ? "sun" : kind === "at" ? "clock" : "infinity",
      label: kindText(t, host.language(), kind, now),
      run: () => actions.onDuration(kind, duration),
    }));
    openContextMenu({
      at: { x: box.left, y: box.bottom + 6 }, from: duration, label: fill(t("sensDurationLabel"), { permission: t(text.label), value: durationWords.textContent ?? "" }),
      choices, fail: host.fail, refreshIcons: host.refreshIcons,
    });
  });

  function durationWord(): string {
    if (state.until !== undefined) return untilText(t, host.language(), state.until);
    return kindText(t, host.language(), state.kind ?? "today");
  }

  function render(): void {
    setText(name, t(text.label));
    if (toggle.input.checked !== state.on) toggle.input.checked = state.on;
    if (toggle.input.disabled !== Boolean(state.busy)) toggle.input.disabled = Boolean(state.busy);
    setAttribute(toggle.input, "aria-label", t(text.label));
    root.toggleAttribute("data-on", state.on);
    slide.toggleAttribute("data-open", state.on);
    slide.inert = !state.on;
    if (state.on) {
      setText(durationWords, durationWord());
      setAttribute(duration, "aria-label", fill(t("sensDurationLabel"), { permission: t(text.label), value: durationWord() }));
    }
    // The line says what is on, or that the last grant ended; it crossfades when it changes.
    const expired = !state.on && state.expiredAt !== undefined;
    let words: string;
    let link = false;
    let warn = false;
    if (expired) {
      words = fill(t(isToday(state.expiredAt!) ? "sensExpiredToday" : "sensExpiredDay"), { time: formatClock(state.expiredAt!, host.language()) });
    } else if (!state.on) {
      words = t(text.off);
    } else if (id === "shell") {
      words = t("sensShellOn");
      warn = true;
    } else {
      const config = state.files;
      words = config ? `${filesPlace(t, config)} · ${t(config.mode === "readWrite" ? "sensFilesWrite" : "sensFilesRead")} ·` : t(text.off);
      link = config !== undefined && folders !== undefined;
    }
    const key = JSON.stringify([words, link, warn]);
    if (key === lineKey) return;
    const first = lineKey === "";
    lineKey = key;
    const apply = (): void => {
      setText(lineText, words);
      line.toggleAttribute("data-warning", warn);
      if (folders) {
        setText(folders.querySelector("span")!, t("sensFilesChange"));
        folders.toggleAttribute("data-absent", !link);
        folders.inert = !link;
      }
    };
    if (first) apply();
    else fadeThrough(line, apply);
  }

  return {
    root,
    input: toggle.input,
    duration,
    set(next: SensitiveState): void {
      state = next;
      render();
    },
    /** Puts the words in the language of the interface again. */
    retranslate(): void {
      lineKey = "";
      render();
    },
    /** Scrolls the row into view and lights it for a moment, for a mark that led here. */
    highlight(): void {
      spotlight(root);
      toggle.input.focus({ preventScroll: true });
    },
  };
}
export type SensitiveRow = ReturnType<typeof sensitiveRow>;

/** The group of sensitive permissions: its amber heading, and its rows in one box. */
export function sensitiveGroup(t: (key: Message) => string, rows: SensitiveRow[]) {
  const heading = h("span", { class: "sensitive-heading" }, icon("triangle-alert"), h("span"));
  const root = h("section", { class: "sensitive-group" }, heading, h("div", { class: "sensitive-box" }, ...rows.map(row => row.root)));
  const render = (): void => setText(heading.querySelector("span")!, t("sensitiveHeading"));
  render();
  return { root, retranslate: render };
}
