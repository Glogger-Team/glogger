/**
 * Tracks which power-label keys failed to load, scoped to the picker's
 * currently displayed slots/report. Stale failures from a previous report are
 * pruned away so the "Power labels unavailable" notice never sticks once the
 * displayed slots have valid labels.
 */
export class PowerLabelFailureState {
  private readonly keys = new Set<string>();

  /** Clear all tracked failures when the picker seeds a new report/open. */
  reset(): void {
    this.keys.clear();
  }

  recordFailure(keys: Iterable<string>): void {
    for (const key of keys) this.keys.add(key);
  }

  /**
   * Remove successfully loaded keys, prune failures no longer reachable from
   * the displayed slots, and report whether any visible failure remains.
   */
  recordSuccess(
    loadedKeys: Iterable<string>,
    reachableKeys: ReadonlySet<string>,
  ): boolean {
    for (const key of loadedKeys) this.keys.delete(key);
    return this.prune(reachableKeys);
  }

  /**
   * Prune failures outside the current displayed slots or already present in
   * the power-info cache, and return whether any visible failure remains.
   */
  prune(
    reachableKeys: ReadonlySet<string>,
    cachedKeys: ReadonlySet<string> = new Set(),
  ): boolean {
    for (const key of [...this.keys]) {
      if (!reachableKeys.has(key) || cachedKeys.has(key)) {
        this.keys.delete(key);
      }
    }
    return this.keys.size > 0;
  }
}
