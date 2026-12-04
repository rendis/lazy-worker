// The versions of What's new, apart from the page so a unit test reads them.

/** Compares the stable part of two versions: a beta (`1.1.0-beta.2`) counts as the release it leads to (`1.1.0`). */
export function compareRelease(a: string, b: string): number {
  const left = a.split("-")[0].split(".").map(Number);
  const right = b.split("-")[0].split(".").map(Number);
  for (let part = 0; part < 3; part++) {
    const difference = (left[part] || 0) - (right[part] || 0);
    if (difference) return difference;
  }
  return 0;
}

/**
 * Whether the changelog entry `version` is news to a person who saw `seen` and runs `current`. With no seen version,
 * only the running one counts. A beta shows the entry of the release it leads to, which grows with each beta, so a new
 * beta shows it again.
 */
export function isNews(version: string, seen: string | null, current: string): boolean {
  if (compareRelease(version, current) > 0) return false;
  if (seen === null) return compareRelease(version, current) === 0;
  // `seen` was a beta of the running release: its entry has grown since.
  const sameRelease = seen !== current && compareRelease(seen, current) === 0 && compareRelease(version, current) === 0;
  return compareRelease(version, seen) > 0 || sameRelease;
}
