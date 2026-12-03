import { noClientModels, type ProxyApp } from "../bridge/desktop";
import { setHidden } from "../ui/motion";
import { setTip } from "../ui/ui";
import { anyIcon, brandMarks } from "../ui/cards";
import { h } from "../ui/dom";
import type { ProxyContext } from "./proxy-context";
import { element } from "./proxy-model";

// The form that adds a client tool of the user's own: a name, a command, and an icon.

/** Brands the icon picker offers, with the name each one shows. */
const brandNames: Record<string, string> = {
  claude: "Claude", openai: "OpenAI", googlegemini: "Gemini", deepseek: "DeepSeek", kimi: "Kimi", qwen: "Qwen",
  mistralai: "Mistral", minimax: "MiniMax", meta: "Meta", perplexity: "Perplexity", ollama: "Ollama",
  lmstudio: "LM Studio", openrouter: "OpenRouter", huggingface: "Hugging Face", githubcopilot: "GitHub Copilot",
  cursor: "Cursor", windsurf: "Windsurf", cline: "Cline", opencode: "OpenCode", zedindustries: "Zed",
};
const customIcons = [
  "terminal", "sparkles", "bot", "brain", "code", "globe", "cloud", "message-square", "cpu", "rocket", "box",
];

/** The add form of the app window. `escape` closes its icon list first, and `reset` empties the form each time it opens. */
export function mountAddForm(ctx: ProxyContext) {
  const addButton = element<HTMLButtonElement>("proxy-add-button");
  const addForm = element<HTMLFormElement>("proxy-add-form");
  const addIconButton = element<HTMLButtonElement>("proxy-add-icon");
  const addIcons = element("proxy-add-icons");
  const addName = element<HTMLInputElement>("proxy-add-name");
  const addCommand = element<HTMLInputElement>("proxy-add-command");
  let addIcon = customIcons[0];

  /** The add form starts empty each time its modal opens, so input left in it earlier does not come back. */
  function resetAdding(): void {
    addName.value = "";
    addCommand.value = "";
    chooseIcon(customIcons[0]);
  }

  function chooseIcon(name: string): void {
    addIcon = name;
    addIconButton.replaceChildren(anyIcon(name));
    for (const option of addIcons.querySelectorAll("button")) {
      option.setAttribute("aria-pressed", String(option.dataset.icon === name));
    }
    ctx.host.refreshIcons();
  }

  addIcons.replaceChildren(...[...customIcons, ...Object.keys(brandNames).filter(name => name in brandMarks)].map(name =>
    {
      const button = h("button", {
        type: "button", "data-icon": name, "data-tip": brandNames[name], "aria-label": brandNames[name] ?? name, "aria-pressed": "false",
      }, anyIcon(name));
      setTip(button, Boolean(brandNames[name]));
      return button;
    }));
  document.addEventListener("pointerdown", event => {
    if (addIconButton.getAttribute("aria-expanded") !== "true" || (event.target instanceof Node && addIconButton.parentElement!.contains(event.target))) return;
    setHidden(addIcons, true);
    addIconButton.setAttribute("aria-expanded", "false");
  });
  addButton.addEventListener("click", () => ctx.calls.setModal({ kind: "add" }, addButton));
  addIconButton.addEventListener("click", () => {
    // aria-expanded holds the target; `hidden` still reads the old state while a fade runs.
    const open = addIconButton.getAttribute("aria-expanded") !== "true";
    setHidden(addIcons, !open);
    addIconButton.setAttribute("aria-expanded", String(open));
  });
  addIcons.addEventListener("click", event => {
    const name = (event.target as Element).closest<HTMLElement>("[data-icon]")?.dataset.icon;
    if (!name) return;
    chooseIcon(name);
    setHidden(addIcons, true);
    addIconButton.setAttribute("aria-expanded", "false");
  });
  addForm.addEventListener("submit", event => {
    event.preventDefault();
    const name = addName.value.trim();
    const entered = addCommand.value.trim();
    if (!name || !entered) return;
    const app: ProxyApp = {
      id: `custom-${Date.now().toString(36)}`,
      name,
      icon: addIcon,
      command: entered,
      quickStart: false,
      route: { kind: "plan" },
      models: noClientModels,
    };
    ctx.host.update(current => ({ ...current, apps: [...current.apps, app] }));
    ctx.calls.setModal(undefined);
  });
  /** Folds the icon list away. */
  function closeIcons(): void {
    setHidden(addIcons, true);
    addIconButton.setAttribute("aria-expanded", "false");
  }

  return {
    button: addButton,
    form: addForm,
    name: addName,
    command: addCommand,
    reset: resetAdding,
    closeIcons,
    /** Escape closes the icon list before the window. Returns whether it did. */
    escape(): boolean {
      if (addIconButton.getAttribute("aria-expanded") !== "true") return false;
      closeIcons();
      addIconButton.focus();
      return true;
    },
  };
}
