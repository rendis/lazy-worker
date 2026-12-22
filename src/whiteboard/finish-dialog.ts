import { Monitor, Trash2, X, createElement } from "lucide";
import { desktop } from "../bridge/desktop";
import { dismissCaptureDialog } from "./engine/capture-preview";

type LucideNode = Parameters<typeof createElement>[0];
const t = (en: string, es: string): string => (document.documentElement.lang?.startsWith("es") ? es : en);

function svgIcon(def: LucideNode): SVGElement {
  const el = createElement(def);
  el.setAttribute("aria-hidden", "true");
  return el;
}

export function openFinishConfirmDialog(fromBoard = false): void {
  const existing = document.querySelector<HTMLDialogElement>("dialog.wb-finish-dialog");
  existing?.close();
  existing?.remove();

  const dialog = document.createElement("dialog");
  dialog.className = "wb-capture-dialog wb-finish-dialog";

  const iconBadge = document.createElement("div");
  iconBadge.className = "wb-finish-icon-badge";
  iconBadge.append(svgIcon(Trash2));

  const heading = document.createElement("h2");
  heading.textContent = t("Finish Screen annotation?", "¿Terminar la anotación sobre pantalla?");

  const detail = document.createElement("p");
  detail.className = "wb-capture-notice";
  detail.textContent = t(
    "Screen marks are temporary and will be cleared unless you capture them first.",
    "Las marcas en pantalla son temporales y se descartarán salvo que las captures antes.",
  );

  const footer = document.createElement("div");
  footer.className = "wb-capture-footer";

  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "wb-capture-btn wb-capture-ghost";
  cancelBtn.append(svgIcon(X), document.createTextNode(t("Cancel", "Cancelar")));
  cancelBtn.onclick = () => dismissCaptureDialog(dialog);

  footer.append(cancelBtn);
  if (fromBoard) {
    const screen = document.createElement("button");
    screen.type = "button";
    screen.className = "wb-capture-btn";
    screen.append(svgIcon(Monitor), document.createTextNode(t("Go to Screen", "Ir a Pantalla")));
    screen.onclick = () => dismissCaptureDialog(dialog, () => void desktop.switchWhiteboardSurface("screen"));
    footer.append(screen);
  }

  const doneBtn = document.createElement("button");
  doneBtn.type = "button";
  doneBtn.className = "wb-capture-btn wb-capture-danger";
  doneBtn.append(svgIcon(Trash2), document.createTextNode(t("Discard", "Descartar")));
  doneBtn.onclick = () => dismissCaptureDialog(dialog, () => {
    if (fromBoard) void desktop.finishWhiteboardAll();
    else void desktop.finishWhiteboardScreen();
  });

  footer.append(doneBtn);
  dialog.append(iconBadge, heading, detail, footer);
  dialog.addEventListener("close", () => dialog.remove());
  dialog.addEventListener("cancel", event => {
    event.preventDefault();
    dismissCaptureDialog(dialog);
  });
  dialog.addEventListener("keydown", ev => ev.stopPropagation());
  dialog.tabIndex = -1;
  document.body.append(dialog);
  dialog.showModal();
  dialog.focus({ preventScroll: true });
}
