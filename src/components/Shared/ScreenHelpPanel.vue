<template>
  <Transition name="help-panel">
    <aside
      v-if="open"
      ref="panelRef"
      class="absolute top-0 right-0 z-20 flex h-full w-80 flex-col border-l border-border-default bg-surface-base/95 shadow-2xl backdrop-blur-sm"
      role="dialog"
      aria-label="Screen help"
    >
      <header class="shrink-0 border-b border-border-default px-4 py-3 pr-10">
        <h2 class="m-0 text-sm font-semibold text-text-primary">
          {{ help.title }}
        </h2>
        <p class="mt-1 text-xs leading-relaxed text-text-muted">
          {{ help.summary }}
        </p>
      </header>

      <div
        class="flex-1 min-h-0 space-y-4 overflow-y-auto px-4 py-3 text-xs text-text-secondary"
      >
        <section v-for="section in help.sections" :key="section.heading">
          <h3 class="section-heading mb-1">{{ section.heading }}</h3>
          <p class="m-0 leading-relaxed whitespace-pre-line">
            {{ section.body }}
          </p>
          <ul
            v-if="section.tips?.length"
            class="mt-2 list-disc space-y-1 pl-4 text-text-muted"
          >
            <li v-for="tip in section.tips" :key="tip">{{ tip }}</li>
          </ul>
        </section>

        <section v-if="help.shortcuts?.length">
          <h3 class="section-heading mb-1">Shortcuts</h3>
          <dl class="m-0 space-y-1">
            <div
              v-for="shortcut in help.shortcuts"
              :key="shortcut.keys"
              class="flex gap-2"
            >
              <dt>
                <kbd
                  class="rounded border border-border-default bg-surface-elevated px-1.5 py-0.5 font-mono text-text-primary"
                >
                  {{ shortcut.keys }}
                </kbd>
              </dt>
              <dd class="m-0 text-text-muted">{{ shortcut.description }}</dd>
            </div>
          </dl>
        </section>
      </div>
    </aside>
  </Transition>
</template>

<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import type { ScreenHelp } from "../../help/types";

const props = defineProps<{
  help: ScreenHelp;
  open: boolean;
}>();

const emit = defineEmits<{
  close: [];
}>();

const panelRef = ref<HTMLElement | null>(null);

function handleOutsidePointerDown(event: PointerEvent) {
  const target = event.target;
  if (!(target instanceof Node)) return;
  if (panelRef.value?.contains(target)) return;
  // The PaneLayout toggle owns its own open/close behavior; don't close here
  // before its click handler runs and flips the state back open.
  if (target instanceof Element && target.closest("[data-screen-help-toggle]"))
    return;
  emit("close");
}

watch(
  () => props.open,
  (open) => {
    if (open) {
      document.addEventListener("pointerdown", handleOutsidePointerDown);
    } else {
      document.removeEventListener("pointerdown", handleOutsidePointerDown);
    }
  },
  { immediate: true },
);

onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", handleOutsidePointerDown);
});
</script>

<style scoped>
.help-panel-enter-active,
.help-panel-leave-active {
  transition:
    transform 0.18s ease,
    opacity 0.18s ease;
}

.help-panel-enter-from,
.help-panel-leave-to {
  transform: translateX(100%);
  opacity: 0;
}
</style>
