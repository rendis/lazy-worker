// One writer per window. A newer snapshot supersedes an older unsaved one,
// including when more edits arrive during a failed write.
export class Autosave<T> {
  private pending: T | undefined;
  private saving: Promise<void> | undefined;

  private readonly write: (value: T) => Promise<void>;

  constructor(write: (value: T) => Promise<void>) {
    this.write = write;
  }

  queue(value: T): void {
    this.pending = value;
  }

  /** Drops what was not written, for a board that no longer exists. */
  discard(): void {
    this.pending = undefined;
  }

  // A write to the title can still be pending when a fresh canvas edit arrives,
  // or vice versa. Do not change the active board until both queues are idle.
  static async drain<T, U>(a: Autosave<T>, b: Autosave<U>): Promise<void> {
    do {
      await Promise.all([a.flush(), b.flush()]);
    } while (a.pending !== undefined || b.pending !== undefined || a.saving || b.saving);
  }

  async flush(): Promise<void> {
    while (this.saving || this.pending !== undefined) {
      if (!this.saving) {
        const next = this.pending!;
        this.pending = undefined;
        this.saving = Promise.resolve()
          .then(() => this.write(next))
          .catch(error => {
            this.pending ??= next;
            throw error;
          })
          .finally(() => { this.saving = undefined; });
      }
      await this.saving;
    }
  }
}
