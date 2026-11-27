/**
 * The pill of every segmented choice (`.segments` with a `.segment-indicator`) slides to the chosen option. Its
 * options are the shown `button` and `label` children. The chosen one is the option that `data-selection` names (the
 * value of its radio, or its `data-tab`), or else the one that is pressed, selected, or checked. This sets
 * `--segment-count` and `--segment-position` on the group for any number of options, and follows every change, so a
 * new choice only needs its markup.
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

function place(group: HTMLElement): void {
  const options = [...group.children].filter(isOption);
  const at = options.findIndex(option => chosen(option, group.dataset.selection));
  const count = String(Math.max(options.length, 1));
  const position = String(Math.max(at, 0));
  if (group.style.getPropertyValue("--segment-count") !== count) group.style.setProperty("--segment-count", count);
  if (group.style.getPropertyValue("--segment-position") !== position) group.style.setProperty("--segment-position", position);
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
