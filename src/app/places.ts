import { choicesOf } from "../ui/menus";
import { spotlight } from "../ui/motion";

/** A place the search leads to: its name as the view shows it, where it is, and the way there. */
export type Place = { name: string; glyph: string; location: string; open(): void };

const normalize = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
/** The words of an element as the person reads them, without a part that is hidden now. */
const read = (node: Node): string => node instanceof Text ? node.data
  : node instanceof HTMLElement && (node.hidden || node.dataset.missing !== undefined) ? "" : [...node.childNodes].map(read).join("");
const words = (node: Element | null | undefined) => (node ? [...node.childNodes].map(read).join("") : "").replace(/\s+/g, " ").trim();

/**
 * The rows of a view: a setting, a line of a list, a way into a folded part. The applications of a device are what a
 * list holds, not functions, so their rows are left out.
 */
const ROWS = ".setting-row, .settings-row, .disclosure-row, .device-row:not(.app-row)";
/** A row that folds a part of its view away, which the search opens when it leads to it. */
const FOLDS = ':is(.disclosure-row, .disclosure-link)[aria-controls][aria-expanded="false"]';
/** The most results that one choice of the More menus gives, one for each row that has it. */
const PER_CHOICE = 4;
/** A button that is no function by itself: an answer to a question, a way to close, a piece of another control. */
const NOT_ACTIONS = ".confirm-yes, .confirm-no, .device-toggle, .help-clip, .more-menu *, .segments *, .menu *, .app-row *, [role=tab], [role=option], [role=switch]";
/** What hides a place until the person goes there. Anything else that is hidden is not offered now, so it is left out. */
const DOORS = "[data-module-view], [role=tabpanel], .device-detail, .device-pane, .meetings-settings";

/** The way back from a device that, in a narrow view, takes the place of the view's own header. */
function wayBack(part: Element): HTMLElement | null {
  const view = part.parentElement;
  if (!part.matches(".module-header") || !view?.matches("[data-module-view]")) return null;
  return view.querySelector<HTMLElement>(".device-detail:not([hidden]) > button");
}
/** One step of the way to a place takes this long to fade in. */
const STEP = 340;

function nameOf(row: HTMLElement): string {
  if (row.matches("[role=tab]")) return words(row.querySelector("[data-text]") ?? row.querySelector("span") ?? row);
  if (row.matches(ROWS)) return words(row.querySelector(".setting-label [data-text], .setting-label, .settings-text > :first-child, strong, [data-text]"));
  return words(row) || row.getAttribute("aria-label")?.trim() || "";
}

function glyphOf(row: Element): string {
  const drawn = row.querySelector(".lucide, [data-lucide]");
  const waiting = drawn?.getAttribute("data-lucide");
  if (waiting) return waiting;
  const named = [...drawn?.classList ?? []].find(name => name.startsWith("lucide-"));
  return named ? named.slice(7) : "arrow-right";
}

/** The tab that opens a panel. */
function tabOf(panel: Element): HTMLElement | null {
  const id = panel.getAttribute("aria-labelledby");
  return id ? document.getElementById(id) : null;
}

/**
 * The window an element is in, and the controls of a view that open it on that element: `data-door` on the window, or
 * on the part of it that one control opens. Null when something else hides the element, which is then not offered now.
 */
function windowOf(row: HTMLElement): { shell: HTMLElement; doors: HTMLElement[] } | null {
  const shell = row.closest<HTMLElement>(".log-overlay");
  if (!shell) return null;
  let door: string | undefined;
  for (let node: HTMLElement | null = row; node && node !== shell; node = node.parentElement) {
    door ??= node.dataset.door;
    if (node.hidden && !node.dataset.door) return null;
  }
  // With no door named, the controls that say they open this window (`aria-controls`) are its doors.
  door ??= shell.dataset.door ?? (shell.id ? `[aria-controls="${shell.id}"]` : undefined);
  const doors = door ? [...document.querySelectorAll<HTMLElement>(door)].filter(node => !node.closest(".log-overlay")) : [];
  return doors.length ? { shell, doors } : null;
}

/** View, device and tab of a place, as the person reads them. Null for a place that is not offered now. */
function locate(row: HTMLElement): string | null {
  const parts: string[] = [];
  for (let node = row.parentElement; node; node = node.parentElement) {
    if (node.matches(".log-overlay, [data-onboarding], #onboarding")) return null;
    if (node.matches("[role=tabpanel]")) {
      const name = words(tabOf(node)?.querySelector("[data-text]") ?? tabOf(node)?.querySelector("span"));
      if (name) parts.unshift(name);
    } else if (node.matches(".device-pane")) {
      // This device reads as "This device", any other by its name, so two places with one name are told apart.
      parts.unshift(words(node.querySelector(".device-badge") ?? node.querySelector("h1")));
    } else if (node.matches("[data-module-view]")) {
      // The name of the view is the name of its entry in the sidebar; a view inside a section has its own title.
      const entry = document.querySelector(`.sidebar [data-view="${node.dataset.moduleView}"] [data-text]`);
      parts.unshift(words(entry ?? node.querySelector("h1")));
      return parts.filter(Boolean).join(" › ");
    } else if (node.hidden && !node.matches(DOORS) && !wayBack(node)) {
      return null;
    } else if (node.matches(".collapse:not([data-open])") && !(node.id && document.querySelector(`[aria-controls="${node.id}"]`))) {
      // Folded away with nothing to open it: the view itself shows it when it applies.
      return null;
    }
  }
  return null;
}

/**
 * Every place whose name or words have what was typed. The page itself is the index: a row, a tab, a button, a choice
 * of a More menu, and a row of a window that names its door are found by the words they show, so a new one needs no
 * entry anywhere.
 */
export function findPlaces(term: string, openPlace: (view: string) => void, limit = 30): Place[] {
  const found: Place[] = [];
  const seen = new Set<string>();
  const add = (anchor: HTMLElement, name: string, location: string | null, glyph: string, run: () => void, key = location): void => {
    // What is hidden now, or what this system lacks, leads nowhere.
    if ((anchor.hidden && !anchor.dataset.door) || anchor.closest("[data-missing]")) return;
    if (!/\p{L}/u.test(name) || name.length > 80 || location === null || seen.has(`${name}\n${key}`) || found.length >= limit) return;
    seen.add(`${name}\n${key}`);
    found.push({
      name, glyph, location,
      open() {
        if (anchor.isConnected) return run();
        // The view drew its list again since the search: the same place is looked up in what shows now.
        findPlaces(term, openPlace, limit).find(place => place.name === name && place.location === location)?.open();
      },
    });
  };
  const has = (text: string) => normalize(text).includes(term);

  for (const view of document.querySelectorAll<HTMLElement>("[data-module-view]")) {
    for (const row of view.querySelectorAll<HTMLElement>(`${ROWS}, [role=tab], button`)) {
      if (found.length >= limit) return found;
      const isRow = row.matches(ROWS);
      // A button inside a row is reached through its row, which is also found by the names of its buttons.
      if (!isRow && !row.matches("[role=tab]") && (row.matches(NOT_ACTIONS) || row.closest(ROWS))) continue;
      const name = nameOf(row);
      if (!name) continue;
      const about = isRow ? words(row).slice(0, 240) : row.getAttribute("aria-label") ?? "";
      if (has(`${name} ${about}`)) {
        add(row, name, locate(row), glyphOf(row), () => void reach(row, openPlace));
      } else if (isRow) {
        // An icon button of the row is found by its own name ("Schedule …"), and leads to its row.
        for (const button of row.querySelectorAll<HTMLElement>("button[aria-label]")) {
          const label = button.getAttribute("aria-label")!.trim();
          if (!button.matches(NOT_ACTIONS) && has(label)) add(row, label, locate(row), glyphOf(button), () => void reach(row, openPlace));
        }
      }
    }
    // What a More menu holds: its choices are made when it opens, so each menu is asked for them. A result says
    // whose menu it is. The menus of a list whose lines have no name of their own (a meeting, an application) are
    // left out: a choice there, such as Delete, would land on a line that nobody chose.
    const perChoice = new Map<string, number>();
    const menus = [...view.querySelectorAll<HTMLElement>(".more-menu")];
    // How many menus with no row of their own each place has, counted once, and only when a choice matches.
    let unnamed: Map<string | null, number> | undefined;
    const countUnnamed = (): Map<string | null, number> => {
      const counts = new Map<string | null, number>();
      for (const other of menus) {
        if (other.closest(ROWS)) continue;
        const at = locate(other);
        counts.set(at, (counts.get(at) ?? 0) + 1);
      }
      return counts;
    };
    for (const menu of menus) {
      if (found.length >= limit) return found;
      const choices = choicesOf(menu).filter(choice => has(choice.label));
      if (!choices.length) continue;
      const place = locate(menu);
      if (place === null) continue;
      const owner = menu.closest<HTMLElement>(ROWS);
      const of = owner ? nameOf(owner) : "";
      if (!of && (owner || (unnamed ??= countUnnamed()).get(place) !== 1)) continue;
      for (const choice of choices) {
        const count = perChoice.get(choice.label) ?? 0;
        if (count >= PER_CHOICE) continue;
        perChoice.set(choice.label, count + 1);
        add(menu, choice.label, [place, of].filter(Boolean).join(" › "), choice.glyph, () => void reach(menu, openPlace, choice.label));
      }
    }
  }
  // The rows of a window, for a window that names the control that opens it.
  for (const row of document.querySelectorAll<HTMLElement>(`.log-overlay :is(${ROWS})`)) {
    if (found.length >= limit) return found;
    const name = nameOf(row);
    if (!name || !has(`${name} ${words(row).slice(0, 240)}`)) continue;
    const inside = windowOf(row);
    if (!inside) continue;
    // Several controls may open one window, each on its own part: the place is what their places share.
    const from = inside.doors.map(locate).filter((place): place is string => place !== null).map(place => place.split(" › "));
    if (!from.length) continue;
    const shared = from[0].filter((part, index) => from.every(parts => parts[index] === part));
    add(row, name, shared.join(" › "), glyphOf(row), () => void enter(row, inside.shell, inside.doors, openPlace));
  }
  return found;
}

const wait = (ms: number) => new Promise<void>(resolve => window.setTimeout(resolve, ms));
const shows = (node: Element) => node.getClientRects().length > 0;
/** Whether nothing above an element folds it away. */
const unfolded = (node: Element) => !node.closest(".collapse:not([data-open])");

/** Goes to a place: its view, its device, its tabs and what folds it away, from the outside in. */
async function go(row: HTMLElement, openPlace: (view: string) => void): Promise<void> {
  const doors: HTMLElement[] = [];
  for (let node = row.parentElement; node; node = node.parentElement) {
    if (node.matches(`${DOORS}, .collapse`) || (node.hidden && wayBack(node))) doors.unshift(node);
  }
  for (const door of doors) {
    if (!door.isConnected) return;
    if (door.matches("[data-module-view]")) {
      if (!door.hidden) continue;
      openPlace(door.dataset.moduleView!);
    } else if (door.matches(".meetings-settings")) {
      if (shows(door)) continue;
      document.querySelector<HTMLElement>(".meetings-gear")?.click();
    } else if (door.matches(".device-pane")) {
      if (door.hasAttribute("data-open")) continue;
      document.querySelector<HTMLElement>(`[aria-controls="${door.id}"]`)?.click();
    } else if (door.matches(".device-detail")) {
      // It shows with the device that is opened next.
      continue;
    } else if (door.hidden && wayBack(door)) {
      // A device in a narrow view takes the place of the view's own header: its way back shows it again.
      wayBack(door)!.click();
    } else if (door.matches("[role=tabpanel]")) {
      const tab = tabOf(door);
      if (!door.hidden || !tab || tab.getAttribute("aria-selected") === "true") continue;
      tab.click();
    } else {
      if (door.hasAttribute("data-open") || !door.id) continue;
      const trigger = document.querySelector<HTMLElement>(`[aria-controls="${door.id}"][aria-expanded="false"]`);
      if (!trigger) continue;
      trigger.click();
    }
    await wait(STEP);
  }
}

/** Lights a place, or the nearest thing that shows when a choice keeps it folded away. */
function light(row: HTMLElement): void {
  let target: HTMLElement | null = row;
  while (target && !(shows(target) && unfolded(target))) target = target.parentElement;
  if (!target || target === document.body) return;
  // In the middle of its scroll area, where the eye lands, not against its edge.
  target.scrollIntoView({ block: "center" });
  spotlight(target);
}

/** Goes to a place and lights it. With `choice`, the place is a More menu: it opens and that choice is lit. */
async function reach(row: HTMLElement, openPlace: (view: string) => void, choice?: string): Promise<void> {
  await go(row, openPlace);
  if (choice === undefined) {
    // A row that folds a part away opens it, so what was looked for shows under it.
    if (row.matches(FOLDS)) row.click();
    return light(row);
  }
  const button = row.querySelector<HTMLButtonElement>(":scope > * button, :scope > button");
  if (!button || button.disabled || !shows(button)) return light(row);
  button.scrollIntoView({ block: "nearest" });
  button.click();
  await wait(STEP / 2);
  const item = [...row.querySelectorAll<HTMLElement>(".menu-item")].find(node => words(node) === choice);
  if (item) spotlight(item.closest<HTMLElement>(".menu-row") ?? item);
}

/** Opens a window through the control that opens it, trying each one until the row shows, and lights the row. */
async function enter(row: HTMLElement, shell: HTMLElement, doors: HTMLElement[], openPlace: (view: string) => void): Promise<void> {
  for (const door of doors.filter(node => locate(node) !== null).slice(0, 8)) {
    await go(door, openPlace);
    if (!shows(door) || (door as HTMLButtonElement).disabled) continue;
    door.click();
    await wait(STEP);
    if (shows(row)) {
      await go(row, openPlace);
      if (row.matches(FOLDS)) row.click();
      return light(row);
    }
    // Another control opens this window on another part: this one is closed, and the next is tried.
    if (shell.hasAttribute("data-open")) shell.querySelector<HTMLElement>("[id$='-close']")?.click();
    await wait(STEP / 2);
  }
  const door = doors.find(shows);
  if (door) spotlight(door);
}
