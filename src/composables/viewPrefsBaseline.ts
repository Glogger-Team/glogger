/** Detached copy of a persisted view-pref value, safe for absent/null values. */
export function deepCopy<T>(value: T): T {
  if (value === undefined || value === null) return value;
  return JSON.parse(JSON.stringify(value)) as T;
}

/** Baseline for one key: undefined when neither source holds the key. */
export function baselineFor<T>(
  source: Record<string, unknown> | undefined,
  key: string,
): T | undefined {
  if (!source || !(key in source)) return undefined;
  return deepCopy(source[key]) as T;
}
