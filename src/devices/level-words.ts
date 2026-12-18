import type { AccessLevel, CapabilityId } from "../bridge/desktop";
import type { Message } from "../i18n/messages";
import { fill } from "../ui/fill";

// The words and the reading of access levels, apart from the window that shows them so they can be tested without a page.

export type LevelKind = AccessLevel["kind"];

/** The three levels, from the most to the least, with their icon, word, and plain hint. */
export const levels: { kind: LevelKind; icon: string; label: Message; hint: Message }[] = [
  { kind: "full", icon: "shield-check", label: "levelFull", hint: "levelFullHint" },
  { kind: "custom", icon: "sliders-horizontal", label: "levelCustom", hint: "levelCustomHint" },
  { kind: "paired", icon: "link", label: "levelPaired", hint: "levelPairedHint" },
];
export const levelOf = (kind: LevelKind) => levels.find(item => item.kind === kind)!;

/**
 * The word of a level. Custom says how many capabilities its list grants, also while another level is on: `custom` is
 * the list it brings back.
 */
export function levelWord(t: (key: Message) => string, level: AccessLevel | undefined, kind: LevelKind, total: number,
  custom?: readonly CapabilityId[], recommended?: readonly CapabilityId[]): string {
  if (kind === "custom") {
    const list = level?.kind === "custom" ? level.capabilities : custom;
    // The list that the app recommends for a device of the person's own has its own name; any other list is Custom.
    if (list) return fill(t(recommended && sameList(list, recommended) ? "levelRecommendedCount" : "levelCustomCount"), { n: list.length, m: total });
  }
  return t(levelOf(kind).label);
}

/** Whether two capability lists hold the same capabilities, in any order. */
export function sameList(a: readonly CapabilityId[], b: readonly CapabilityId[]): boolean {
  return a.length === b.length && a.every(id => b.includes(id));
}

/** Who a device is for: the person's own (`mine`), which the app offers its recommended level for, or another person's. */
export type Owner = "mine" | "other";
/** The two levels the owner question picks between, as the app offers them. Neither is ever chosen by another device. */
export type OwnerLevels = { recommended: AccessLevel; other: AccessLevel };

/** The answer that the level in force reads as, or nothing for a level that is neither of the two. */
export function ownerOf(level: AccessLevel, offered: OwnerLevels): Owner | undefined {
  const same = (other: AccessLevel): boolean => level.kind === "custom" && other.kind === "custom" && sameList(level.capabilities, other.capabilities);
  return same(offered.recommended) ? "mine" : same(offered.other) ? "other" : undefined;
}

