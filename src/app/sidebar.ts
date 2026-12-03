import type { Message } from "../i18n/messages";
import { reducedMotion, setHidden } from "../ui/motion";

/** The sidebar width a person can choose by dragging its edge, in pixels. */
const MIN_WIDTH = 180;
const MAX_WIDTH = 260;
/** A drag that leaves the sidebar narrower than this folds it into the rail. */
const FOLD_WIDTH = 130;
const KEY_STEP = 10;

/** The width and the folded state, kept in this browser only, as a convenience. */
function saved(): { width: number; collapsed: boolean } {
  try {
    const width = Number(localStorage.getItem("sidebar-width"));
    return {
      width: Number.isFinite(width) && width >= MIN_WIDTH && width <= MAX_WIDTH ? Math.round(width) : MIN_WIDTH,
      collapsed: localStorage.getItem("sidebar-collapsed") === "true",
    };
  } catch {
    return { width: MIN_WIDTH, collapsed: false };
  }
}

function remember(width: number, collapsed: boolean): void {
  try {
    localStorage.setItem("sidebar-width", String(width));
    localStorage.setItem("sidebar-collapsed", String(collapsed));
  } catch {
    // The sidebar then opens at its usual width.
  }
}

/**
 * The sidebar can be wider, by dragging its edge or with the arrow keys on that edge, and folds into a rail of
 * icons. In the rail each entry shows its name as a tip. Returns the function that translates its labels.
 */
export function mountSidebar(): (translate: (message: Message) => string) => void {
  const workspace = document.querySelector<HTMLElement>(".workspace")!;
  const sidebar = workspace.querySelector<HTMLElement>(".sidebar")!;
  const toggle = document.getElementById("sidebar-toggle") as HTMLButtonElement;
  const toggleTip = document.getElementById("sidebar-toggle-tip")!;
  const resizer = document.getElementById("sidebar-resizer")!;
  const tip = document.getElementById("rail-tip")!;
  let { width, collapsed } = saved();
  let translate: ((message: Message) => string) | undefined;
  let tipFor: HTMLElement | undefined;

  function render(): void {
    document.documentElement.style.setProperty("--sidebar-user-width", `${width}px`);
    workspace.dataset.sidebar = collapsed ? "collapsed" : "expanded";
    toggle.setAttribute("aria-expanded", String(!collapsed));
    resizer.setAttribute("aria-valuemin", String(MIN_WIDTH));
    resizer.setAttribute("aria-valuemax", String(MAX_WIDTH));
    resizer.setAttribute("aria-valuenow", String(collapsed ? MIN_WIDTH : width));
    if (translate) {
      const action = translate(collapsed ? "expandSidebar" : "collapseSidebar");
      toggle.setAttribute("aria-label", action);
      toggleTip.dataset.tip = action;
      resizer.setAttribute("aria-label", translate("sidebarWidth"));
    }
    if (tipFor) showTip(tipFor);
  }

  function set(nextWidth: number, nextCollapsed: boolean, save = true): void {
    width = Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, Math.round(nextWidth)));
    collapsed = nextCollapsed;
    render();
    if (save) remember(width, collapsed);
  }

  function showTip(target: HTMLElement): void {
    // The entries show their names in the wide sidebar, so only the rail needs tips.
    if (!collapsed) return hideTip();
    tipFor = target;
    tip.textContent = target.querySelector("span")?.textContent ?? "";
    const box = target.getBoundingClientRect();
    const origin = workspace.getBoundingClientRect();
    tip.style.top = `${box.top - origin.top + box.height / 2}px`;
    tip.style.left = `${box.right - origin.left + 16}px`;
    setHidden(tip, false);
    tip.toggleAttribute("data-visible", true);
  }

  function hideTip(): void {
    tipFor = undefined;
    tip.removeAttribute("data-visible");
  }

  // Every entry, also those that the tools add later, through the sidebar itself.
  const entryOf = (event: Event) => (event.target as Element | null)?.closest?.<HTMLElement>(".nav-button") ?? undefined;
  sidebar.addEventListener("pointerover", event => {
    const target = entryOf(event);
    if (target) showTip(target);
  });
  sidebar.addEventListener("pointerout", event => {
    const target = entryOf(event);
    if (target && !target.contains(event.relatedTarget as Node | null)) hideTip();
  });
  sidebar.addEventListener("focusin", event => {
    const target = entryOf(event);
    if (target?.matches(":focus-visible")) showTip(target);
  });
  sidebar.addEventListener("focusout", hideTip);
  // A click never leaves the tip open.
  sidebar.addEventListener("pointerdown", hideTip);

  toggle.addEventListener("click", () => set(width, !collapsed));
  // A tip that shows while the sidebar folds or opens moves with its entry.
  workspace.addEventListener("transitionend", event => {
    if (event.target === workspace && tipFor) showTip(tipFor);
  });

  // Dragging the edge follows the pointer. Releasing it saves the width.
  resizer.addEventListener("pointerdown", event => {
    if (event.button !== 0) return;
    event.preventDefault();
    resizer.setPointerCapture(event.pointerId);
    workspace.toggleAttribute("data-resizing", true);
    const left = sidebar.getBoundingClientRect().left;
    const move = (moved: PointerEvent) => {
      const wanted = moved.clientX - left;
      set(collapsed ? Math.max(wanted, MIN_WIDTH) : wanted, wanted < FOLD_WIDTH, false);
    };
    const end = () => {
      workspace.removeAttribute("data-resizing");
      resizer.removeEventListener("pointermove", move);
      remember(width, collapsed);
    };
    resizer.addEventListener("pointermove", move);
    resizer.addEventListener("lostpointercapture", end, { once: true });
  });
  resizer.addEventListener("keydown", event => {
    const step = { ArrowLeft: -KEY_STEP, ArrowRight: KEY_STEP }[event.key];
    if (step !== undefined) {
      event.preventDefault();
      // Narrower than the smallest width folds the sidebar, and wider opens it again.
      if (collapsed) set(width, step < 0);
      else if (step < 0 && width === MIN_WIDTH) set(width, true);
      else set(width + step, false);
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      set(event.key === "Home" ? MIN_WIDTH : MAX_WIDTH, false);
    } else if (event.key === "Enter") {
      event.preventDefault();
      set(width, !collapsed);
    }
  });
  resizer.addEventListener("dblclick", () => set(width, !collapsed));

  // The selection is one ink pill that slides from entry to entry, also to those that the tools add later.
  const indicator = document.createElement("span");
  indicator.className = "nav-indicator";
  indicator.setAttribute("aria-hidden", "true");
  sidebar.prepend(indicator);
  function place(still: boolean): void {
    const current = sidebar.querySelector<HTMLElement>('.nav-button[aria-current="page"]');
    if (!current || !current.getClientRects().length) {
      indicator.removeAttribute("data-visible");
      return;
    }
    const box = current.getBoundingClientRect();
    const origin = sidebar.getBoundingClientRect();
    // The first placement, and a move that only follows its entry (a fold, a resize), do not slide.
    indicator.toggleAttribute("data-still", still || !indicator.hasAttribute("data-visible"));
    indicator.style.width = `${box.width}px`;
    indicator.style.height = `${box.height}px`;
    indicator.style.transform = `translate(${box.left - origin.left - sidebar.clientLeft}px, ${box.top - origin.top - sidebar.clientTop}px)`;
    indicator.toggleAttribute("data-visible", true);
  }
  new MutationObserver(records => {
    const moved = records.some(record => record.type === "attributes");
    place(!moved);
  }).observe(sidebar, { subtree: true, childList: true, attributes: true, attributeFilter: ["aria-current", "hidden"] });
  // While the sidebar folds, opens, is dragged, or the window changes size, the pill follows its entry frame by frame.
  new ResizeObserver(() => place(true)).observe(sidebar);

  // In the rail, the icon under the pointer grows, and its neighbors a little, as in the Dock.
  const glyphs = () => [...sidebar.querySelectorAll<SVGElement>(".nav-button > .lucide:first-child")];
  sidebar.addEventListener("pointermove", event => {
    if (!collapsed || reducedMotion.matches) return;
    for (const glyph of glyphs()) {
      const box = glyph.getBoundingClientRect();
      const distance = Math.abs(event.clientY - (box.top + box.height / 2));
      glyph.style.transform = `scale(${1 + 0.36 * Math.max(0, 1 - distance / 80)})`;
    }
  });
  sidebar.addEventListener("pointerleave", () => {
    for (const glyph of glyphs()) glyph.style.transform = "";
  });

  render();
  return next => {
    translate = next;
    render();
  };
}
