import { Check, Type, X } from "lucide";
import { hideNow } from "../../ui/motion";
import { tr } from "../words";
import { cmdLabel } from "./commands";
import { hasHandwritingInk } from "./context-menu";
import type { Editor } from "./editor";
import { recognizeHandwriting, type RecognizeInk } from "./handwriting";
import { button, el, openQuestionDialog } from "./panel-parts";
import { bounds } from "./selection";
import type { BoardObject, TextObject } from "./types";
import { fitText } from "./writing";

/** Asks for the words that the strokes say, lets the person fix them, and puts one text in place of the strokes. */
export async function transcribe(e: Editor, items: BoardObject[], read: RecognizeInk): Promise<void> {
  if (!hasHandwritingInk(items)) return;
  const original = e.objects;
  const box = bounds(items);
  if (!box) return;
  const dialog = openQuestionDialog(cmdLabel("transcribe"), Type);
  const status = el("p", tr("wbHandwritingReading"));
  status.setAttribute("role", "status");
  const field = el("textarea");
  field.setAttribute("aria-label", tr("wbHandwritingText"));
  field.setAttribute("autocorrect", "off");
  field.spellcheck = false;
  field.maxLength = 65536;
  hideNow(field, true);
  const accept = button(cmdLabel("convert"), Check, () => {
    const text = field.value.trim();
    if (!text) return;
    if (original !== e.objects) {
      status.textContent = tr("wbHandwritingChanged");
      return;
    }
    const { id, createdSeq } = items[0];
    const label: TextObject = { ...e.styles.text, ...box, type: "text", id, createdSeq, angle: 0, text };
    const fit = fitText(label);
    label.w = Math.max(box.w, fit.w ?? 0);
    label.h = Math.max(box.h, fit.h ?? 0);
    const ids = new Set(items.map(o => o.id));
    e.select([label]);
    e.commit(original.filter(o => o.id === id || !ids.has(o.id)).map(o => o.id === id ? label : o));
    dialog.close();
  }, true);
  accept.className = "active";
  accept.disabled = true;
  field.oninput = () => { accept.disabled = !field.value.trim(); };
  const footer = el("footer");
  footer.append(button(tr("cancel"), X, () => dialog.close(), true), accept);
  dialog.append(status, field, footer);
  dialog.showModal();
  try {
    const text = (await recognizeHandwriting(items, read)).trim();
    if (!dialog.open) return;
    status.textContent = text
      ? tr("wbHandwritingReview")
      : tr("wbHandwritingEmpty");
    field.value = text;
    accept.disabled = !text;
  } catch {
    if (!dialog.open) return;
    status.textContent = tr("wbHandwritingUnavailable");
  }
  hideNow(field, false);
  field.focus();
}
