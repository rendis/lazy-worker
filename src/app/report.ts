import { desktop, type ReportKind } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { disclosure, drawIcons, h, icon, note, setDisabled, setText } from "../ui/dom";
import { errorKey } from "../ui/model-picker";
import { setHidden } from "../ui/motion";
import { copyButton, notice, segments, settingRow, switchControl, textField } from "../ui/ui";
import { mountWindow } from "../ui/windows";

/** As `MAX_TEXT` in `src-tauri/src/journal/report.rs`. */
const MAX_TEXT = 2000;

/**
 * Report a problem or an idea (Settings > About): the words of the person, and, only when they choose so, the record of what
 * the app did (`src-tauri/src/journal.rs`), which they can read here first. It opens a new issue on GitHub, filled in, and
 * the person sends it there. Nothing leaves the device from this window.
 */
export function mountReport(translate: (key: Message) => string) {
  const shell = document.getElementById("report-window")!;
  const body = document.getElementById("report-body")!;
  const send = document.getElementById("report-send") as HTMLButtonElement;
  const says = (key: Message, tag: "span" | "p" = "span") => h(tag, { "data-text": key }, translate(key));

  const kinds = segments({
    name: "report-kind", icons: true, attributes: { "data-label": "reportTitle", "aria-label": translate("reportTitle"), "data-selection": "problem" },
    choices: [
      { value: "problem", icon: "triangle-alert", label: says("reportProblem") },
      { value: "idea", icon: "lightbulb", label: says("reportIdea") },
    ],
  });
  const text = textField({ rows: 6, class: "report-text", attributes: { id: "report-text", maxlength: String(MAX_TEXT), spellcheck: "true" } }) as HTMLTextAreaElement;
  const label = h("label", { class: "setting-label", for: "report-text" });

  const include = switchControl({ attributes: { id: "report-record", "aria-describedby": "report-record-about" } });
  const record = h("pre", { class: "report-record", tabindex: "0" });
  const see = disclosure({ look: "link", label: [says("reportRecordSee")], onChange: open => { if (open) void readRecord(); } }, record);
  const recordPart = h("div", { class: "report-record-part" },
    settingRow({
      as: "label", icon: "scroll-text", label: says("reportRecord"),
      note: h("span", { class: "setting-note", id: "report-record-about", "data-text": "reportRecordAbout" }, translate("reportRecordAbout")),
      control: include.root,
    }),
    see.trigger, see.root);

  const result = note();
  result.root.setAttribute("role", "status");
  body.append(kinds, label, text, recordPart);
  // Always in view, however long the record above is.
  document.getElementById("report-foot")!.append(notice({ icon: "globe", text: says("reportPublic") }), result.root);

  const copy = copyButton({
    label: translate("reportCopy"), copied: () => translate("reportCopied"),
    copy: () => desktop.copyReport(kind(), text.value, include.input.checked),
    onError: error => result.set(translate(errorKey(error, "copyFailed"))),
  });
  send.before(copy.root);

  const dialog = mountWindow(shell, document.getElementById("report-close") ?? undefined);
  const kind = (): ReportKind => kinds.dataset.selection as ReportKind;

  async function readRecord(): Promise<void> {
    try {
      setText(record, await desktop.getReportRecord());
      // The newest is at the end.
      record.scrollTop = record.scrollHeight;
      see.root.scrollIntoView({ block: "nearest" });
    } catch (error) {
      setText(record, translate(errorKey(error, "reportRecordFailed")));
    }
  }

  function render(): void {
    const problem = kind() === "problem";
    for (const option of kinds.querySelectorAll<HTMLButtonElement>("button")) option.setAttribute("aria-pressed", String(option.dataset.reportKind === kind()));
    setText(label, translate(problem ? "reportProblemLabel" : "reportIdeaLabel"));
    text.placeholder = translate(problem ? "reportProblemHint" : "reportIdeaHint");
    copy.setLabel(translate("reportCopy"));
    setHidden(recordPart, !problem);
    const empty = text.value.trim() === "";
    setDisabled(send, empty);
    setDisabled(copy.button, empty);
  }

  kinds.addEventListener("click", event => {
    const chosen = (event.target as Element).closest<HTMLButtonElement>("button")?.dataset.reportKind;
    if (!chosen || chosen === kind()) return;
    kinds.dataset.selection = chosen;
    result.set("");
    render();
  });
  text.addEventListener("input", () => {
    result.set("");
    render();
  });
  send.addEventListener("click", () => {
    setDisabled(send, true);
    void desktop.openReport(kind(), text.value, include.input.checked)
      .then(paste => result.set(translate(paste ? "reportPaste" : "reportOpened")))
      .catch(error => result.set(translate(errorKey(error, "openLinkFailed"))))
      .finally(render);
  });

  const row = h("button", { type: "button", id: "report-row", class: "settings-row whats-new-row", "data-local-only": "", "aria-haspopup": "dialog" },
    h("span", { class: "settings-text" },
      h("span", { class: "settings-title" }, icon("message-square"), says("reportTitle")),
      h("span", { class: "settings-switch-description", "data-text": "reportRowAbout" }, translate("reportRowAbout"))),
    icon("chevron-right"));
  document.getElementById("report-entry")!.replaceWith(row);
  row.addEventListener("click", () => open(row));

  /** What the person wrote stays until it is sent, but the record is asked for each time. */
  function open(from?: HTMLElement): void {
    include.input.checked = false;
    see.set(false);
    result.set("");
    render();
    drawIcons();
    if (!dialog.isOpen()) dialog.open(from, text);
  }

  render();
  return { open, render };
}
