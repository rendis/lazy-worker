/**
 * The pill of every segmented choice (`.segments` with a `.segment-indicator`) slides to the chosen option. Its
 * options are the shown `button` and `label` children. The chosen one is the option that `data-selection` names (the
 * value of its radio, or its `data-tab`), or else the one that is pressed, selected, or checked. This sets
 * `--segment-count` and `--segment-position` on the group for any number of options, and follows every change, so a
 * new choice only needs its markup.
 *
 * A group with `data-fit` sizes each option to its words and shares the room left between them, so a long option
 * keeps one line. Its pill then takes the place and width of the chosen option (`--segment-left`, `--segment-width`)
 * and follows each change of size.
 */
function isOption(node: Element): node is HTMLElement {
  return (node instanceof HTMLButtonElement || node instanceof HTMLLabelElement) && !node.hidden;
}

function chosen(option: HTMLElement, selection: string | undefined): boolean {
  if (selection !== undefined) {
    return option.dataset.tab === selection || option.querySelector<HTMLInputElement>("input")?.value === selection;
  }
  return option.getAttribute("aria-pressed") === "true" || option.getAttribute("aria-selected") === "true"
    || option.querySelector("input:checked") !== null;
}

/** The groups with `data-fit` whose size is watched. */
const watched = new WeakSet<HTMLElement>();
const resized = new ResizeObserver(entries => {
  for (const entry of entries) {
    const group = entry.target instanceof HTMLElement ? entry.target.closest<HTMLElement>(".segments") : null;
    if (group) place(group);
  }
});

/** The groups whose pill has a place on screen. One that shows for the first time takes its place at once. */
const placed = new WeakSet<HTMLElement>();

function place(group: HTMLElement): void {
  const options = [...group.children].filter(isOption);
  const at = options.findIndex(option => chosen(option, group.dataset.selection));
  // A hidden group that sizes its options has no size to measure: its pill waits, and appears on the chosen option
  // when the group shows (its size changes), never sliding there from the first one (Meetings' settings).
  if (group.hasAttribute("data-fit") && group.offsetWidth === 0) {
    placed.delete(group);
    if (!watched.has(group)) {
      watched.add(group);
      resized.observe(group);
    }
    return;
  }
  const first = !placed.has(group);
  placed.add(group);
  if (first) group.setAttribute("data-placing", "");
  if (group.hasAttribute("data-fit")) {
    if (!watched.has(group)) {
      watched.add(group);
      resized.observe(group);
      for (const option of options) resized.observe(option);
    }
    const option = options[Math.max(at, 0)];
    if (option) {
      const inset = parseFloat(getComputedStyle(group).getPropertyValue("--segment-inset")) || 0;
      group.style.setProperty("--segment-left", `${option.offsetLeft - inset}px`);
      group.style.setProperty("--segment-width", `${option.offsetWidth}px`);
    }
  }
  const count = String(Math.max(options.length, 1));
  const position = String(Math.max(at, 0));
  if (group.style.getPropertyValue("--segment-count") !== count) group.style.setProperty("--segment-count", count);
  if (group.style.getPropertyValue("--segment-position") !== position) group.style.setProperty("--segment-position", position);
  if (first) {
    // The pill takes this place with no motion, and moves again from the next change.
    void group.offsetWidth;
    requestAnimationFrame(() => group.removeAttribute("data-placing"));
  }
}

export function mountSegments(): void {
  for (const group of document.querySelectorAll<HTMLElement>(".segments")) place(group);
  new MutationObserver(records => {
    const groups = new Set<HTMLElement>();
    for (const record of records) {
      const target = record.target instanceof Element ? record.target : null;
      const group = target?.closest<HTMLElement>(".segments");
      if (group) groups.add(group);
      for (const node of record.addedNodes) {
        if (!(node instanceof Element)) continue;
        if (node.matches(".segments")) groups.add(node as HTMLElement);
        for (const inner of node.querySelectorAll<HTMLElement>(".segments")) groups.add(inner);
      }
    }
    for (const group of groups) place(group);
  }).observe(document.body, {
    subtree: true, childList: true, attributes: true,
    attributeFilter: ["aria-pressed", "aria-selected", "data-selection", "hidden"],
  });
  // A radio that the person checks changes no attribute.
  document.addEventListener("change", event => {
    const group = (event.target as Element).closest<HTMLElement>(".segments");
    if (group) place(group);
  });
}
