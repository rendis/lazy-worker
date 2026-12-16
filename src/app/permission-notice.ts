import type { Message } from "../i18n/messages";
import { setAttribute, setText } from "../ui/dom";
import { setHidden } from "../ui/motion";

export type PermissionNoticeHost = {
  main: HTMLElement;
  region: HTMLElement;
  title: HTMLElement;
  accessibilityButton: HTMLButtonElement;
  dismissButton: HTMLButtonElement;
  warnings: Iterable<HTMLButtonElement>;
  translate(key: Message): string;
  activeView(): HTMLElement;
  needsAccessibility(): boolean;
  accessibilityOpening(): boolean;
  setNoticeOpen(region: HTMLElement, open: boolean): void;
  openAccessibility(): void;
};

/** Anchors the Accessibility permission popover to its warning icon outside scrolling content. */
export function mountPermissionNotice(host: PermissionNoticeHost) {
  let state: { trigger: HTMLButtonElement; pinned: boolean } | undefined;
  let dismissal: number | undefined;

  function render(view = host.activeView()): void {
    const missingPermission = host.needsAccessibility();
    if (!missingPermission || state?.trigger.closest("[data-module-view]") !== view) {
      state = undefined;
    }
    const trigger = state?.trigger;
    if (trigger) {
      setText(host.title, host.translate(trigger.dataset.permissionWarning as Message));
    } else if (host.region.contains(document.activeElement)) {
      view.querySelector("h1")?.focus({ preventScroll: true });
    }
    host.setNoticeOpen(host.region, Boolean(trigger));
    setAttribute(host.accessibilityButton, "aria-disabled", String(host.accessibilityOpening()));
    for (const button of host.warnings) {
      setHidden(button, !missingPermission);
      setAttribute(button, "aria-expanded", String(trigger === button));
    }
    position();
  }

  function position(): void {
    const anchor = state?.trigger;
    if (!anchor) return;
    const bounds = anchor.getBoundingClientRect();
    const viewport = document.documentElement;
    const gutter = 8;
    const gap = 6;
    const topEdge = Math.max(0, host.main.getBoundingClientRect().top);
    if (bounds.bottom <= topEdge || bounds.top >= viewport.clientHeight) {
      dismiss();
      return;
    }

    const below = viewport.clientHeight - bounds.bottom - gap - gutter;
    const above = bounds.top - gap - topEdge - gutter;
    const height = host.region.scrollHeight + host.region.offsetHeight - host.region.clientHeight;
    const placeBelow = height <= below || below >= above;
    const available = Math.max(0, placeBelow ? below : above);
    const top = placeBelow ? bounds.bottom + gap : bounds.top - gap - Math.min(height, available);
    const left = Math.max(gutter, Math.min(bounds.left, viewport.clientWidth - host.region.offsetWidth - gutter));
    host.region.style.setProperty("--anchor-top", `${top}px`);
    host.region.style.setProperty("--anchor-left", `${left}px`);
    host.region.style.setProperty("--anchor-height", `${available}px`);
  }

  function show(trigger: HTMLButtonElement, pinned = false): void {
    if (!host.needsAccessibility()) return;
    window.clearTimeout(dismissal);
    if (state?.trigger === trigger && !pinned) {
      position();
      return;
    }
    state = { trigger, pinned };
    render();
    if (pinned && state) host.accessibilityButton.focus({ preventScroll: true });
  }

  function scheduleDismissal(): void {
    window.clearTimeout(dismissal);
    dismissal = window.setTimeout(() => {
      if (!state || state.pinned ||
        state.trigger.matches(":hover, :focus") || host.region.matches(":hover, :focus-within")) return;
      dismiss();
    }, 300);
  }

  function dismiss(restoreFocus = false): void {
    const trigger = state?.trigger;
    if (!trigger) return;
    if (host.region.contains(document.activeElement)) {
      if (restoreFocus) trigger.focus({ preventScroll: true });
      else (document.activeElement as HTMLElement).blur();
    }
    window.clearTimeout(dismissal);
    state = undefined;
    render();
  }

  function dismissOutside(event: Event): void {
    const trigger = state?.trigger;
    const target = event.target;
    if (trigger && target instanceof Node && !trigger.contains(target) && !host.region.contains(target)) {
      dismiss();
    }
  }

  for (const button of host.warnings) {
    button.addEventListener("pointerenter", event => {
      if (event.pointerType !== "touch") show(button);
    });
    button.addEventListener("focus", () => show(button));
    button.addEventListener("click", () => show(button, true));
    button.addEventListener("pointerleave", scheduleDismissal);
    button.addEventListener("blur", scheduleDismissal);
    button.addEventListener("keydown", event => {
      if (event.key !== "Tab" || event.shiftKey || button.getAttribute("aria-expanded") !== "true") return;
      event.preventDefault();
      host.accessibilityButton.focus({ preventScroll: true });
    });
  }

  host.region.addEventListener("pointerenter", () => window.clearTimeout(dismissal));
  host.region.addEventListener("pointerleave", scheduleDismissal);
  host.region.addEventListener("focusout", scheduleDismissal);
  window.addEventListener("resize", position);
  window.addEventListener("scroll", position, { capture: true, passive: true });
  document.addEventListener("click", dismissOutside, true);
  document.addEventListener("focusin", dismissOutside);
  document.addEventListener("keydown", event => {
    if (event.key === "Escape") dismiss(true);
  });
  host.dismissButton.addEventListener("click", () => dismiss(true));
  host.accessibilityButton.addEventListener("click", () => {
    dismiss(true);
    host.openAccessibility();
  });

  return { render, show, dismiss };
}
