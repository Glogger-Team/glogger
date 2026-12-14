import { onBeforeUnmount, onMounted, ref, type Ref } from "vue";
import { isOverlayEscapeStackEmpty } from "./useOverlayEscape";

function isInputElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
}

/**
 * Visibility for a PaneLayout's help panel, plus the global F1 toggle and
 * Escape closer. `enabled` is false for panes with no registered helpKey, so
 * they never swallow F1. `container` is the PaneLayout root: App.vue keeps
 * visited views mounted behind v-show, so hidden panes must not consume
 * shortcuts either.
 */
export function useScreenHelp(
  container: Ref<HTMLElement | null>,
  enabled: () => boolean,
) {
  const isOpen = ref(false);

  function close() {
    isOpen.value = false;
  }

  function toggle() {
    isOpen.value = !isOpen.value;
  }

  function handleKeydown(event: KeyboardEvent) {
    if (
      !enabled() ||
      !container.value ||
      container.value.getClientRects().length === 0
    )
      return;

    if (
      event.key === "F1" &&
      !event.repeat &&
      !event.shiftKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey &&
      isOverlayEscapeStackEmpty() &&
      !isInputElement(event.target)
    ) {
      event.preventDefault();
      toggle();
      return;
    }

    // The shared overlay Esc stack is installed at module load, so it gets
    // first refusal: one Escape closes a modal above this panel, not both.
    if (event.key === "Escape" && isOpen.value && isOverlayEscapeStackEmpty()) {
      event.preventDefault();
      event.stopImmediatePropagation();
      close();
    }
  }

  // Capture phase preempts screen-level keyboard handlers while help is open.
  onMounted(() => window.addEventListener("keydown", handleKeydown, true));
  onBeforeUnmount(() => {
    window.removeEventListener("keydown", handleKeydown, true);
    close();
  });

  return { isOpen, toggle, close };
}
