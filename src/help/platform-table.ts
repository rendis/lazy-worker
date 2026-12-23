import type { Message } from "../i18n/messages";
import { h, icon } from "../ui/dom";
import { fill } from "../ui/fill";
import { setHidden } from "../ui/motion";
import { segments, tip } from "../ui/ui";
import { topics } from "./articles";
import { system } from "../bridge/system";
import { cells, effortBetween, efforts, features, missing, onDevice, platforms, shared, works, type Effort, type PlatformName, type Support } from "./platforms";

/** The table of `platforms.ts`: one row per feature, under its tool, with a column for each system. */
export function platformTable(translate: (message: Message) => string): HTMLElement {
  const mark = (cell: Support): HTMLElement => h("span", { class: "platform-mark", "data-state": cell, "aria-hidden": "true" }, icon(cells[cell].icon));
  const answer = (cell: Support, effort?: Effort): Node[] => {
    const said = translate(cells[cell].label);
    return [tip({ text: said }, mark(cell), h("span", { class: "visually-hidden" }, said)),
      ...cell === "todo" && effort ? [h("small", {}, translate(efforts[effort]))] : []];
  };

  const groups = topics.map(topic => ({ topic, own: features.filter(feature => feature.topic === topic.id) }))
    .filter(group => group.own.length > 0)
    .map(({ topic, own }) => {
      const rows = own.map(feature => ({
        pending: platforms.some(platform => feature[platform.id] === "todo"),
        root: h("tr", {},
          h("th", { scope: "row" }, translate(feature.name), feature.note ? h("small", {}, translate(feature.note)) : ""),
          ...platforms.map(platform => h("td", {}, ...answer(feature[platform.id], feature.pending && missing[feature.pending].effort)))),
      }));
      const root = h("tbody", {},
        h("tr", { class: "platform-group" }, h("th", { scope: "rowgroup", colspan: String(platforms.length + 1) }, translate(topic.title))),
        ...rows.map(row => row.root));
      return { root, rows };
    });

  const filter = segments({
    name: "platform-filter", label: translate("platformFilter"), fit: true, class: "platform-filter", attributes: { "data-selection": "all" },
    choices: [{ value: "all", label: translate("platformAll") }, { value: "todo", label: translate("platformMissing") }],
  });
  const options = [...filter.querySelectorAll<HTMLButtonElement>("[data-platform-filter]")];
  const show = (value: string): void => {
    for (const option of options) option.setAttribute("aria-pressed", String(option.dataset.platformFilter === value));
    delete filter.dataset.selection;
    for (const group of groups) {
      for (const row of group.rows) setHidden(row.root, value === "todo" && !row.pending);
      setHidden(group.root, value === "todo" && !group.rows.some(row => row.pending));
    }
  };
  for (const option of options) option.addEventListener("click", () => show(option.dataset.platformFilter!));
  show("all");

  return h("section", { class: "platforms" },
    h("div", { class: "platform-head" },
      h("ul", { class: "platform-legend", role: "list" }, ...(Object.keys(cells) as Support[]).map(cell => h("li", {}, mark(cell), translate(cells[cell].label)))),
      filter),
    h("table", { class: "platform-table" },
      h("thead", {}, h("tr", {},
        h("th", { scope: "col" }, translate("platformFeature")),
        ...platforms.map(platform => h("th", { scope: "col" }, platform.label,
          h("small", {}, fill(translate("platformCount"), { count: features.filter(feature => works(feature[platform.id])).length, total: features.length })))))),
      ...groups.map(group => group.root)),
    pairTable(translate, answer),
    pendingList(translate));
}

/** What is still to do, with how much work each part is. */
function pendingList(translate: (message: Message) => string): HTMLElement {
  return h("section", { class: "platform-pairs", "aria-labelledby": "platform-pending-title" },
    h("h3", { id: "platform-pending-title" }, translate("platformPendingTitle")),
    h("p", { class: "setting-note" }, translate("platformPendingText")),
    h("table", { class: "platform-table" },
      h("tbody", {}, ...Object.values(missing).map(({ name, takes, effort }) => h("tr", {},
        h("th", { scope: "row" }, translate(name), h("small", {}, translate(takes))),
        h("td", {}, translate(efforts[effort])))))));
}

/** What two devices do together: the one that controls is chosen, and each column is one that it controls. */
function pairTable(translate: (message: Message) => string, answer: (cell: Support, effort?: Effort) => Node[]): HTMLElement {
  const from = segments({
    name: "platform-from", label: translate("platformFrom"), fit: true, attributes: { "data-selection": "all" },
    choices: platforms.map(({ id, label }) => ({ value: id, label })),
  });
  const options = [...from.querySelectorAll<HTMLButtonElement>("[data-platform-from]")];
  const body = h("tbody", {});
  const show = (own: PlatformName): void => {
    for (const option of options) option.setAttribute("aria-pressed", String(option.dataset.platformFrom === own));
    delete from.dataset.selection;
    body.replaceChildren(...shared.map(feature => h("tr", {}, h("th", { scope: "row" }, translate(feature.name)),
      ...platforms.map(({ id }) => h("td", {}, ...answer(onDevice(feature, own, id), effortBetween(feature, own, id)))))));
  };
  for (const option of options) option.addEventListener("click", () => show(option.dataset.platformFrom as PlatformName));
  show(system.name === "other" ? "macos" : system.name);

  return h("section", { class: "platform-pairs", "aria-labelledby": "platform-pairs-title" },
    h("h3", { id: "platform-pairs-title" }, translate("platformBetweenTitle")),
    h("p", { class: "setting-note" }, translate("platformBetweenText")),
    h("div", { class: "platform-from" }, h("span", {}, translate("platformFrom")), from),
    h("table", { class: "platform-table" },
      h("thead", {}, h("tr", {}, h("th", { scope: "col" }, translate("platformTo")), ...platforms.map(({ label }) => h("th", { scope: "col" }, label)))),
      body));
}
