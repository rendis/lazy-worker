import "./float-notes.css";
import { Editor, Extension, Mark, type JSONContent } from "@tiptap/core";
import { EditorState } from "@tiptap/pm/state";
import { Slice } from "@tiptap/pm/model";
import StarterKit from "@tiptap/starter-kit";
import type { Message } from "../i18n/messages";
import { h, icon } from "../ui/dom";

// Notes are plain text in the vault, the main window and exports. Each line is one paragraph,
// including blank lines. Render only paired marks we can write back without changing the line.
function writeLine(line: JSONContent): string {
  let result = line.attrs?.bullet ? "- " : "";
  let bold = false;
  let highlight = false;
  for (const part of line.content ?? []) {
    const nextBold = !!part.marks?.some(mark => mark.type === "bold");
    const nextHighlight = !!part.marks?.some(mark => mark.type === "highlight");
    if (highlight && !nextHighlight) result += "==";
    if (bold !== nextBold) result += "**";
    if (!highlight && nextHighlight) result += "==";
    result += part.text;
    bold = nextBold;
    highlight = nextHighlight;
  }
  return result + (highlight ? "==" : "") + (bold ? "**" : "");
}

function readLine(line: string): JSONContent {
  const bullet = line.startsWith("- ");
  const text = bullet ? line.slice(2) : line;
  const content: JSONContent[] = [];
  const active = new Set<string>();
  for (const token of text.split(/(\*\*|==)/)) {
    if (!token) continue;
    if (token === "**" || token === "==") {
      const type = token === "**" ? "bold" : "highlight";
      if (!active.delete(type)) active.add(type);
    } else content.push({ type: "text", text: token, marks: Array.from(active, type => ({ type })) });
  }
  const block = { type: "paragraph", attrs: { bullet }, content };
  if (!active.size && writeLine(block) === line) return block;
  return { ...block, content: [{ type: "text", text }] };
}

function readNotes(value: string): JSONContent {
  return { type: "doc", content: value.split("\n").map(readLine) };
}

const Highlight = Mark.create({
  name: "highlight",
  parseHTML: () => [{ tag: "mark" }],
  renderHTML: () => ["mark", 0],
});

const isList = (editor: Editor) => editor.isActive("paragraph", { bullet: true });
const toggleList = (editor: Editor) => editor.commands.updateAttributes("paragraph", { bullet: !isList(editor) });

// A flat list continues on Enter. Enter on an empty bullet or Backspace at its start exits it.
const Notes = Extension.create({
  name: "notes",
  addGlobalAttributes: () => [{
    types: ["paragraph"], attributes: { bullet: {
      default: false,
      renderHTML: attrs => attrs.bullet ? { "data-bullet": "true" } : {},
    } },
  }],
  addKeyboardShortcuts() {
    const editor = this.editor;
    const atStart = () => isList(editor) && editor.state.selection.empty && !editor.state.selection.$from.parentOffset;
    return {
      "Mod-Shift-h": () => editor.commands.toggleMark("highlight"),
      "Mod-Shift-8": () => toggleList(editor),
      Enter: () => atStart() && !editor.state.selection.$from.parent.content.size && toggleList(editor),
      Backspace: () => atStart() && toggleList(editor),
      "Shift-Enter": () => editor.commands.splitBlock(),
    };
  },
});

export function floatNotes(t: (key: Message) => string, onEdit: (value: string) => void) {
  const tools = h("div", { class: "float-note-tools", role: "group", "aria-label": t("liveNotes") });
  const paper = h("div", { class: "float-note-paper float-scroll" });
  const root = h("div", { class: "float-note-editor" }, tools, paper);
  let current = "";
  const editor = new Editor({
    element: paper, injectCSS: false, content: readNotes(""),
    extensions: [StarterKit.configure({
      blockquote: false, bulletList: false, code: false, codeBlock: false, hardBreak: false, heading: false,
      horizontalRule: false, italic: false, link: false, listItem: false, listKeymap: false,
      orderedList: false, strike: false, trailingNode: false, underline: false,
    }), Highlight, Notes],
    editorProps: {
      attributes: {
        role: "textbox", "aria-multiline": "true", "aria-label": t("liveNotes"), "data-placeholder": t("liveNotesPlaceholder"),
        spellcheck: "false", autocorrect: "off", autocomplete: "off",
      },
      // The floating window never puts meeting text on the system pasteboard or accepts rich HTML.
      handleDOMEvents: {
        copy: block, cut: block, dragstart: block, drop: block,
        paste(view, event) {
          event.preventDefault();
          const text = event.clipboardData?.getData("text/plain");
          if (text && view.editable) {
            const content = view.state.schema.nodeFromJSON(readNotes(text.replace(/\r\n?/g, "\n"))).content;
            view.dispatch(view.state.tr.replaceSelection(new Slice(content, content.firstChild?.attrs.bullet ? 0 : 1, 1)).scrollIntoView());
          }
          return true;
        },
      },
    },
    onUpdate({ editor }) {
      current = (editor.getJSON().content ?? []).map(writeLine).join("\n");
      onEdit(current);
    },
  });

  function block(_view: unknown, event: Event): boolean {
    event.preventDefault();
    return true;
  }

  function tool(name: string, key: Message, shortcut: string, active: () => boolean, run: () => void) {
    const label = t(key);
    const button = h("button", { type: "button", class: "float-button", "aria-label": label, "data-tip": label + "  " + shortcut }, icon(name));
    button.addEventListener("mousedown", event => event.preventDefault());
    button.addEventListener("click", () => {
      editor.commands.focus();
      run();
    });
    tools.append(button);
    return () => {
      button.disabled = !editor.isEditable;
      button.setAttribute("aria-pressed", String(active()));
    };
  }

  const buttons = [
    tool("bold", "floatNoteBold", "⌘B", () => editor.isActive("bold"), () => editor.commands.toggleBold()),
    tool("highlighter", "floatNoteHighlight", "⇧⌘H", () => editor.isActive("highlight"), () => editor.commands.toggleMark("highlight")),
    tool("list", "floatNoteList", "⇧⌘8", () => isList(editor), () => toggleList(editor)),
  ];
  const refresh = () => {
    for (const update of buttons) update();
    paper.toggleAttribute("data-empty", editor.state.doc.childCount === 1 && editor.isEmpty && !isList(editor));
  };
  editor.on("transaction", refresh);
  refresh();

  return {
    root,
    set(value: string) {
      if (value === current) return;
      current = value;
      // Loading another draft must also reset undo history so it cannot reveal a previous meeting.
      const doc = editor.schema.nodeFromJSON(readNotes(value));
      editor.view.updateState(EditorState.create({ doc, plugins: editor.state.plugins }));
      refresh();
    },
    setEditable(editable: boolean) {
      if (editable !== editor.isEditable) editor.setEditable(editable, false);
      refresh();
    },
    blur() { editor.view.dom.blur(); },
  };
}
