<template>
  <div ref="containerRef" class="flex h-full min-h-0 overflow-hidden">
    <SidePane
      v-if="leftPane"
      side="left"
      :title="leftPane.title"
      :screen-key="screenKey"
      :default-width="leftPane.defaultWidth ?? 320"
      :min-width="leftPane.minWidth ?? 200"
      :max-width="leftPane.maxWidth ?? 700"
      :default-collapsed="leftPane.defaultCollapsed ?? false"
      :fixed-width="leftPane.fixedWidth"
    >
      <slot name="left" />
    </SidePane>

    <div
      class="flex-1 min-w-0 overflow-hidden min-h-0"
      :class="{ relative: help }"
    >
      <slot />
      <template v-if="help">
        <button
          type="button"
          data-screen-help-toggle
          class="absolute top-2 right-2 z-30 flex size-6 items-center justify-center rounded border border-border-default bg-surface-base/90 text-xs text-text-muted transition-colors hover:bg-surface-elevated hover:text-text-primary"
          :title="isOpen ? 'Close help (F1)' : 'Screen help (F1)'"
          :aria-label="isOpen ? 'Close help' : 'Screen help'"
          :aria-expanded="isOpen"
          @click="toggle"
        >
          {{ isOpen ? "×" : "?" }}
        </button>
        <ScreenHelpPanel :help="help" :open="isOpen" @close="close" />
      </template>
    </div>

    <SidePane
      v-if="rightPane"
      side="right"
      :title="rightPane.title"
      :screen-key="screenKey"
      :default-width="rightPane.defaultWidth ?? 320"
      :min-width="rightPane.minWidth ?? 200"
      :max-width="rightPane.maxWidth ?? 700"
      :default-collapsed="rightPane.defaultCollapsed ?? false"
      :fixed-width="rightPane.fixedWidth"
    >
      <slot name="right" />
    </SidePane>
  </div>
</template>

<script setup lang="ts">
import { computed, ref } from "vue";
import ScreenHelpPanel from "./ScreenHelpPanel.vue";
import SidePane from "./SidePane.vue";
import { useScreenHelp } from "../../composables/useScreenHelp";
import { getScreenHelp } from "../../help/registry";

export interface PaneConfig {
  title: string;
  defaultWidth?: number;
  minWidth?: number;
  maxWidth?: number;
  defaultCollapsed?: boolean;
  /** When set, the pane is locked to this exact width with no resize or collapse. */
  fixedWidth?: number;
}

const props = defineProps<{
  screenKey: string;
  leftPane?: PaneConfig;
  rightPane?: PaneConfig;
  helpKey?: string;
}>();

const containerRef = ref<HTMLElement | null>(null);
const help = computed(() => getScreenHelp(props.helpKey));
const { isOpen, toggle, close } = useScreenHelp(
  containerRef,
  () => help.value != null,
);
</script>
