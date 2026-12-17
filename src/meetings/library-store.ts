/** What this viewer remembers of the library between visits (a convenience of the viewer, never a setting of the vault). */
export function stored<T>(key: string, fallback: T): T {
  try {
    const value = localStorage.getItem(key);
    return value === null ? fallback : (JSON.parse(value) as T);
  } catch {
    return fallback;
  }
}

export function store(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // A viewer that cannot keep it only loses the convenience.
  }
}
