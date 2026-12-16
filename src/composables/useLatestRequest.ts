import { ref, type Ref } from "vue";

export interface RequestGuard {
  /** True while no newer request has started for this controller. */
  isCurrent(): boolean;
  /** Assign `value` to `target` only when this request is still latest. */
  install<T>(target: Ref<T>, value: T): boolean;
}

export interface LatestRequestRunOptions {
  /**
   * When false, joins the current generation without invalidating an
   * in-flight request (default true).
   */
  supersede?: boolean;
  /** Label logged with console.warn when the request fails. */
  logLabel?: string;
  /** Prefix for the owned error ref text (default "Request failed"). */
  errorPrefix?: string;
  /** Override the owned error ref text for this run. */
  formatError?: (error: unknown) => string;
  /** Latest-request-only cleanup when the request rejects. */
  onError?: (error: unknown) => void;
}

/**
 * Shared latest-request guard for async loaders that assign view state.
 *
 * Every `run` supersedes earlier requests unless `supersede: false`, owns a
 * loading flag and error text, and exposes guarded state installs. A stale
 * response can never overwrite loading/error or install its payload.
 */
export function useLatestRequest() {
  let generation = 0;
  const loading = ref(false);
  const error = ref("");

  /** Supersede in-flight requests and clear loading/error state. */
  function invalidate(options?: { clearLoading?: boolean }): void {
    generation += 1;
    if (options?.clearLoading !== false) loading.value = false;
    error.value = "";
  }

  async function run(
    task: (request: RequestGuard) => Promise<void> | void,
    options: LatestRequestRunOptions = {},
  ): Promise<void> {
    const gen = options.supersede === false ? generation : ++generation;
    loading.value = true;
    error.value = "";

    const request: RequestGuard = {
      isCurrent: () => gen === generation,
      install<T>(target: Ref<T>, value: T): boolean {
        if (gen !== generation) return false;
        target.value = value;
        return true;
      },
    };

    try {
      await task(request);
      if (gen === generation) error.value = "";
    } catch (e) {
      if (options.logLabel) console.warn(options.logLabel, e);
      if (gen !== generation) return;
      error.value = options.formatError
        ? options.formatError(e)
        : `${options.errorPrefix ?? "Request failed"}: ${
            e instanceof Error ? e.message : String(e)
          }`;
      options.onError?.(e);
    } finally {
      if (gen === generation) loading.value = false;
    }
  }

  return { loading, error, run, invalidate };
}
