import { nextTick, type Ref } from "vue";

/**
 * Roving-tabindex keyboard navigation for one vertical list.
 *
 * The keydown handler binds to the list container, not `window`: glogger
 * keeps screens mounted with `v-show` (keep-alive), so a window-level
 * listener would keep moving a hidden screen's selection while the user
 * types in another view. `useKeyboard`'s listNavigation is window-level and
 * stays the right tool for overlays; this is the scoped variant for
 * always-mounted screens.
 *
 * Rows opt in with `data-roving-row` in DOM order matching `keys()`; exactly
 * one row is tabbable (the selected one), the rest are `-1`.
 */
export function useRovingList(opts: {
  containerRef: Ref<HTMLElement | null>;
  keys: () => string[];
  selectedKey: () => string | null;
  onSelect: (key: string) => void;
}) {
  function rowTabindex(key: string): number {
    const keys = opts.keys();
    const selected = opts.selectedKey();
    // No (or stale) selection still leaves exactly one tab stop: the first row.
    const active =
      selected !== null && keys.includes(selected) ? selected : keys[0];
    return active === key ? 0 : -1;
  }

  function onKeydown(event: KeyboardEvent) {
    const { key } = event;
    if (
      key !== "ArrowDown" &&
      key !== "ArrowUp" &&
      key !== "Home" &&
      key !== "End"
    )
      return;
    const keys = opts.keys();
    if (keys.length === 0) return;
    event.preventDefault();
    const current = keys.indexOf(opts.selectedKey() ?? "");
    const next =
      key === "Home"
        ? 0
        : key === "End"
          ? keys.length - 1
          : key === "ArrowDown"
            ? Math.min(keys.length - 1, current + 1)
            : Math.max(0, current - 1);
    opts.onSelect(keys[next]);
    nextTick(() => {
      const rows =
        opts.containerRef.value?.querySelectorAll<HTMLElement>(
          "[data-roving-row]",
        );
      rows?.item(next)?.focus();
    });
  }

  return { onKeydown, rowTabindex };
}
