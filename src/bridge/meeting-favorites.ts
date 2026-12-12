import { desktop, type MeetingItem } from "./desktop";

/** Only the shortcuts needed by this window live here. Persistent data belongs to the encrypted library. */
type Shortcut = Pick<MeetingItem, "id" | "title" | "titleAuto" | "app">;
const changes = new Set<() => void>();
let favorites = new Map<string, Shortcut>();
let pending: number | undefined;
let generation = 0;
const writing = new Set<string>();

export const meetingShortcuts = () => [...favorites.values()];
export const isMeetingFavorite = (id: string) => favorites.has(id);
export const meetingTaskCount = () => pending;
export const meetingGeneration = () => generation;
export function onMeetingFavoritesChanged(listener: () => void): void {
  changes.add(listener);
}

function notify(): void {
  for (const listener of changes) listener();
}

/** Forget titles and task counts immediately on lock, even when a read or edit is still in flight. */
export function clearMeetingFavorites(): void {
  generation++;
  if (pending === undefined && favorites.size === 0) return;
  favorites.clear();
  pending = undefined;
  notify();
}

/** Called only with a full, unfiltered, unlocked library. A partial search is never a new set of favorites. */
export function syncMeetingFavorites(items: readonly MeetingItem[], readAt = generation): void {
  if (readAt !== generation) return;
  const next = new Map<string, Shortcut>();
  let count = 0;
  for (const { id, title, titleAuto, app, favorite, tasks } of items) {
    if (favorite) next.set(id, { id, title, titleAuto, app });
    for (const task of tasks) if (!task.done) count++;
  }
  if (count === pending && JSON.stringify([...next]) === JSON.stringify([...favorites])) return;
  favorites = next;
  pending = count;
  notify();
}

export async function toggleMeetingFavorite(id: string): Promise<void> {
  if (writing.has(id)) return;
  writing.add(id);
  const readAt = generation;
  try {
    await desktop.updateMeeting(id, { favorite: !favorites.has(id) });
    if (readAt !== generation) return;
    const library = await desktop.listMeetings();
    syncMeetingFavorites(library.meetings, readAt);
  } catch (error) {
    if (error === "meetingsLocked" || error === "vaultKeyMissing") clearMeetingFavorites();
    throw error;
  } finally {
    writing.delete(id);
  }
}
