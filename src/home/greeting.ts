import type { Message } from "../i18n/messages";
import { setText } from "../ui/dom";
import { formatHomeDay } from "../ui/time";

export function refreshGreeting(t: (key: Message) => string): void {
  const now = new Date();
  const hour = now.getHours();
  const key = hour < 5 || hour >= 20 ? "homeEvening" : hour < 12 ? "homeMorning" : "homeAfternoon";
  setText(document.getElementById("home-day")!, formatHomeDay(now, document.documentElement.lang || "en"));
  setText(document.getElementById("tools-heading")!, t(key));
}
