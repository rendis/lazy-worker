import "./help.css";
import { messages, type Message } from "../i18n/messages";
import { type Child, disclosure, h, icon } from "../ui/dom";
import { fadeThrough, setHidden } from "../ui/motion";
import { actionButton, searchField, textLink } from "../ui/ui";
import { mountViewHeader } from "../app/modules";
import { system } from "../bridge/system";
import { articles } from "./here";
import { features } from "./platforms";
import { platformTable } from "./platform-table";
import { shotName, topics, troubleLine, type HelpArticle, type HelpPlace } from "./articles";

// The pictures of the steps, made by scripts/capture-help.mjs. Vite gives each file its address in the app.
const pictureFiles = import.meta.glob<string>("../assets/help/*.webp", { eager: true, import: "default", query: "?url" });
const pictures: Record<string, string> = Object.fromEntries(Object.entries(pictureFiles)
  .map(([path, url]) => [path.slice(path.lastIndexOf("/") + 1, -".webp".length), url]));

/** The article that Help opened last, kept on this device, so Help opens where the person left it. */
const LAST = "lazy-worker-help-article";

/** Words compared without case or accents, so "camara" finds "Cámara". */
const plain = (text: string): string => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** The article with this id, if there is one. */
export function helpArticle(id: string | undefined): HelpArticle | undefined {
  return articles.find(article => article.id === id);
}

/**
 * Help: every task of the toolbox as an article, in a view of its own. At the start, the search and the topics, one
 * group for each tool; beside them the article: where it sits, its title, what it is for, its numbered steps, each with
 * a picture of the app where its place is ringed, a tip, what to do if something fails, related articles, and a button
 * that goes to that part of the app. Any button with `data-help-article` (the "?" of each view header, "Read more" in
 * the guide) opens its article here.
 */
export function mountHelp({ translate, refreshIcons, openView, follow }: {
  translate: (message: Message) => string;
  refreshIcons: () => void;
  /** Shows the view of Help. */
  openView: () => void;
  /** Opens the place an article leads to and lights it. */
  follow: (place: HelpPlace) => void;
}) {
  const view = document.querySelector<HTMLElement>('[data-module-view="help"]')!;
  const body = view.querySelector<HTMLElement>(".module-body")!;
  mountViewHeader("help", { title: "help", description: "helpDescription" });
  const english = (key: Message): string => messages.en[key];
  const words = (key: Message, tag: "span" | "strong" | "h3" | "p" = "span"): HTMLElement => h(tag, { "data-text": key }, english(key));

  let current: HelpArticle = helpArticle(stored()) ?? articles[0];

  // The list: search, then one group of articles for each topic.
  const search = searchField({ placeholder: translate("helpSearch"), clearLabel: translate("helpSearchClear"), class: "help-search" });
  const items = new Map<string, HTMLButtonElement>();
  const foldedTopics = new Set<string>();
  const groups = topics.filter(topic => articles.some(article => article.topic === topic.id)).map(topic => {
    const own = articles.filter(article => article.topic === topic.id);
    const list = h("ul", { role: "list" }, ...own.map(article => {
      const item = h("button", { type: "button", class: "help-nav-item", "data-article": article.id }, words(article.title));
      item.addEventListener("click", () => select(article, true));
      items.set(article.id, item);
      return h("li", {}, item);
    }));
    const headingId = `help-topic-${topic.id}`;
    const fold = disclosure({
      class: "help-fold", chevron: "end", label: [words(topic.title)],
      onChange: open => {
        if (search.input.value.trim()) return;
        if (open) foldedTopics.delete(topic.id);
        else foldedTopics.add(topic.id);
      },
    }, list);
    fold.set(true);
    return { topic, own, fold, root: h("section", { class: "help-nav-group", "aria-labelledby": headingId },
      h("h2", { id: headingId }, fold.trigger), fold.root) };
  });
  const empty = h("p", { class: "help-empty", role: "status", hidden: true });
  const nav = h("nav", { class: "help-nav", "data-label": "helpTopics", "aria-label": english("helpTopics") },
    search.root, h("div", { class: "help-nav-list" }, ...groups.map(group => group.root), empty));
  const article = h("article", { class: "help-article", "aria-live": "polite" });
  const pane = h("div", { class: "help-article-pane", tabindex: "-1" }, article);
  body.append(nav, pane);

  /** A text of an article: `[[id]]` becomes a link to that article. */
  function rich(key: Message): Child[] {
    return translate(key).split(/(\[\[[a-z-]+\]\])/).map(part => {
      const target = /^\[\[([a-z-]+)\]\]$/.exec(part)?.[1];
      const linked = helpArticle(target);
      return linked ? textLink({ label: translate(linked.title), class: "help-inline-link", onClick: () => select(linked, true) }) : part;
    });
  }

  const language = (): "es" | "en" => document.documentElement.lang === "es" ? "es" : "en";
  const theme = (): "light" | "dark" => document.documentElement.dataset.theme === "light" ? "light" : "dark";
  /** The picture of this system, or the one of macOS where both look the same. */
  const pictureOf = (owner: HelpArticle, step: number): string | undefined =>
    pictures[`${shotName(owner, step, system.name)}-${language()}-${theme()}`] ?? pictures[`${shotName(owner, step)}-${language()}-${theme()}`];

  const folded = new Set<string>();
  function section(key: string, title: Message, ...children: Child[]): HTMLElement[] {
    const id = `help-${key}-title`;
    const fold = disclosure({
      class: "help-fold", chevron: "end", label: [translate(title)],
      onChange: open => { if (open) folded.delete(id); else folded.add(id); },
    }, ...children);
    fold.set(!folded.has(id));
    return [h("h3", { id }, fold.trigger), fold.root];
  }

  function render(): void {
    const owner = current;
    const topic = topics.find(entry => entry.id === owner.topic)!;
    const steps = owner.steps.map((step, index) => {
      const source = step.shot && pictureOf(owner, index);
      let picture: HTMLElement | undefined;
      if (step.shot && source) {
        const image = h("img", { src: source, alt: translate(step.shot.alt), decoding: "async", "data-step": String(index) });
        image.addEventListener("load", () => { image.style.maxWidth = `${image.naturalWidth / 2}px`; });
        picture = h("figure", { class: "help-shot" }, image);
      }
      return h("li", { class: "help-step" },
        h("span", { class: "help-step-number", "aria-hidden": "true" }, String(index + 1)),
        h("div", { class: "help-step-words" },
          ...section(`step-${index}`, step.title, h("p", {}, ...rich(step.text)), picture)));
    });
    const related = owner.related.map(id => helpArticle(id)!).map(other =>
      h("li", {}, textLink({ label: translate(other.title), onClick: () => select(other, true) })));
    const go = actionButton({
      icon: "arrow-right", tone: "secondary", class: "help-go",
      label: h("span", {}, translate("helpGo").replace("{place}", translate(owner.go.label))),
      onClick: () => follow(owner.go.place),
    });
    article.replaceChildren(
      h("p", { class: "help-crumbs" }, h("span", {}, translate("help")), icon("chevron-right"), h("span", {}, translate(topic.title))),
      h("h2", { class: "help-title", id: "help-article-title", tabindex: "-1" }, translate(owner.title)),
      h("p", { class: "help-summary" }, translate(owner.summary)),
      owner.table ? platformTable(translate) : h("ol", { class: "help-steps", "aria-label": translate("helpSteps") }, ...steps),
      h("p", { class: "help-tip" }, icon("lightbulb"), h("span", {}, h("strong", {}, translate("helpTip")), " ", ...rich(owner.tip))),
      owner.trouble.length ? h("section", { class: "help-trouble", "aria-labelledby": "help-trouble-title" },
        ...section("trouble", "helpTrouble", h("ul", {}, ...owner.trouble.map(line => h("li", {}, ...rich(troubleLine(line))))))) : "",
      h("div", { class: "help-end" },
        h("section", { class: "help-related", "aria-labelledby": "help-related-title" },
          ...section("related", "helpRelated", h("ul", {}, ...related))),
        go),
    );
    article.setAttribute("aria-labelledby", "help-article-title");
    for (const [id, item] of items) {
      if (id === owner.id) item.setAttribute("aria-current", "page");
      else item.removeAttribute("aria-current");
    }
    refreshIcons();
  }

  /** Shows an article. `focus` moves the focus to its title, for a person who chose it. */
  function select(next: HelpArticle, focus: boolean): void {
    const changed = next !== current;
    if (!search.input.value.trim()) foldedTopics.delete(next.topic);
    groups.find(group => group.topic.id === next.topic)?.fold.set(true);
    current = next;
    remember(next.id);
    const apply = (): void => {
      // The outgoing article can still receive a click while it fades out.
      if (changed) folded.clear();
      render();
      pane.scrollTop = 0;
      if (focus) article.querySelector<HTMLElement>(".help-title")?.focus({ preventScroll: true });
    };
    if (changed) fadeThrough(article, apply);
    else apply();
  }

  // The search keeps the articles whose title, summary or steps hold every word typed.
  function filter(): void {
    const wanted = plain(search.input.value.trim()).split(/\s+/).filter(Boolean);
    setHidden(search.clear, wanted.length === 0);
    let shown = 0;
    for (const group of groups) {
      let inGroup = 0;
      for (const owned of group.own) {
        const text = plain([owned.title, owned.summary, ...owned.steps.map(step => step.title), ...(owned.table ? features.map(feature => feature.name) : [])].map(key => translate(key)).join(" "));
        const match = wanted.every(word => text.includes(word));
        setHidden(items.get(owned.id)!.parentElement!, !match);
        if (match) inGroup += 1;
      }
      group.fold.set(wanted.length > 0 || !foldedTopics.has(group.topic.id));
      setHidden(group.root, inGroup === 0);
      shown += inGroup;
    }
    empty.textContent = translate("helpNoResults").replace("{query}", search.input.value.trim());
    setHidden(empty, shown > 0);
  }
  search.input.addEventListener("input", filter);
  search.input.addEventListener("keydown", event => {
    if (event.key === "Escape" && search.input.value) {
      event.stopPropagation();
      search.input.value = "";
      filter();
    } else if (event.key === "ArrowDown" || event.key === "Enter") {
      // Down, or Return, goes to the first article left.
      const first = visibleItems()[0];
      if (!first) return;
      event.preventDefault();
      if (event.key === "Enter") first.click();
      else first.focus();
    }
  });
  search.clearButton.addEventListener("click", () => {
    search.input.value = "";
    filter();
    search.input.focus();
  });

  const visibleItems = (): HTMLButtonElement[] => [...items.values()].filter(item => !item.closest("[hidden], [inert]"));
  // The arrows move between the articles of the list; Home and End go to its ends, and up from the first goes to the search.
  nav.addEventListener("keydown", event => {
    const item = (event.target as HTMLElement).closest<HTMLButtonElement>(".help-nav-item");
    if (!item) return;
    const list = visibleItems();
    const at = list.indexOf(item);
    const to = event.key === "ArrowDown" ? list[at + 1] : event.key === "ArrowUp" ? list[at - 1] ?? search.input
      : event.key === "Home" ? list[0] : event.key === "End" ? list[list.length - 1] : undefined;
    if (!to) return;
    event.preventDefault();
    to.focus();
  });

  // A picture follows the theme: the light picture in the light theme.
  new MutationObserver(() => {
    for (const image of article.querySelectorAll<HTMLImageElement>("img[data-step]")) {
      const source = pictureOf(current, Number(image.dataset.step));
      if (source && image.getAttribute("src") !== source) image.src = source;
    }
  }).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });

  // Any "?" of a view, and "Read more" in the guide, opens its article.
  document.addEventListener("click", event => {
    const opener = (event.target as HTMLElement | null)?.closest<HTMLElement>("[data-help-article]");
    if (opener) open(opener.dataset.helpArticle);
  });

  /** Opens Help, at this article, or where the person left it. */
  function open(id?: string): void {
    // The "?" of a tool that this system does not have opens the article that says so.
    const wanted = helpArticle(id) ?? (id ? helpArticle("windows-limits") ?? helpArticle("platforms") : undefined);
    if (wanted) {
      search.input.value = "";
      filter();
      select(wanted, false);
    }
    openView();
    // A hidden pane keeps no scroll of its own: the article starts at its top once the view shows.
    if (wanted) window.setTimeout(() => {
      pane.scrollTop = 0;
      article.querySelector<HTMLElement>(".help-title")?.focus({ preventScroll: true });
    }, 260);
  }

  render();
  return {
    open,
    /** Every article, for the search of the panel (⌘K): it finds them by their title and summary. */
    places: () => articles.map(owned => ({
      glyph: "book-open", name: translate(owned.title), about: translate(owned.summary),
      location: `${translate("help")} › ${translate(topics.find(topic => topic.id === owned.topic)!.title)}`,
      open: () => open(owned.id),
    })),
    retranslate(): void {
      search.setWords(translate("helpSearch"), translate("helpSearchClear"));
      render();
      if (search.input.value) filter();
    },
  };
}

function stored(): string | undefined {
  try {
    return localStorage.getItem(LAST) ?? undefined;
  } catch {
    return undefined;
  }
}

function remember(id: string): void {
  try {
    localStorage.setItem(LAST, id);
  } catch {
    // Help then opens on its first article.
  }
}
