<template>
  <div
    ref="containerRef"
    class="relative inline-flex"
    :class="[sizeClasses.container, fullWidth ? 'w-full min-w-0' : '']"
  >
    <button
      type="button"
      class="flex items-center gap-1.5 rounded border cursor-pointer transition-colors text-left min-w-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
      :class="[sizeClasses.button, buttonColorClass, fullWidth ? 'w-full' : '']"
      :aria-label="ariaLabel ? `${ariaLabel}: ${displayLabel}` : undefined"
      :title="displayLabel"
      @click="toggle"
      @keydown.escape="onButtonEscape"
      @keydown.enter.prevent="toggle"
      @keydown.space.prevent="toggle"
      @keydown.up.prevent="selectPrev"
      @keydown.down.prevent="selectNext"
    >
      <span class="truncate flex-1">{{ displayLabel }}</span>
      <svg
        class="shrink-0 transition-transform"
        :class="[open ? 'rotate-180' : '', sizeClasses.chevron]"
        viewBox="0 0 12 12"
        fill="currentColor"
      >
        <path d="M2 4l4 4 4-4z" />
      </svg>
    </button>

    <Teleport to="body">
      <div v-if="open" class="fixed inset-0 z-50" @click="close" />
      <div
        v-if="open"
        ref="dropdownRef"
        class="fixed z-50 rounded border border-border-default bg-surface-elevated shadow-lg flex flex-col"
        :style="dropdownStyle"
        :class="sizeClasses.dropdown"
      >
        <input
          v-if="showSearch"
          ref="searchRef"
          v-model="searchQuery"
          type="text"
          :placeholder="searchPlaceholder"
          class="shrink-0 w-full bg-surface border-b border-border-default text-text-primary placeholder:text-text-muted focus:outline-none"
          :class="sizeClasses.option"
          @keydown.enter.prevent="selectFirstFiltered"
          @keydown.escape.stop.prevent="close"
          @keydown.down.prevent="focusFirstOption"
        />
        <div
          class="overflow-y-auto min-h-0"
          @keydown.escape.stop.prevent="closeAndRefocus"
        >
          <button
            v-for="option in filteredOptions"
            :key="option.value"
            type="button"
            class="w-full text-left cursor-pointer transition-colors truncate focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent-gold/60"
            :title="option.label"
            :class="[
              sizeClasses.option,
              option.value === modelValue
                ? 'bg-accent-gold/15 text-accent-gold font-medium'
                : 'text-text-primary hover:bg-surface-hover',
            ]"
            @click="select(option.value)"
          >
            {{ option.label }}
          </button>
          <div
            v-if="showSearch && filteredOptions.length === 0"
            class="text-text-muted"
            :class="sizeClasses.option"
          >
            No matches
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, nextTick, onBeforeUnmount, watch } from "vue";
import { registerOverlayEscape } from "../../composables/useOverlayEscape";

export interface SelectOption {
  value: string;
  label: string;
}

const props = withDefaults(
  defineProps<{
    options: SelectOption[];
    modelValue: string;
    ariaLabel?: string;
    placeholder?: string;
    size?: "xs" | "sm" | "md";
    colorClass?: string;
    fullWidth?: boolean;
    /**
     * Type-to-search filter box atop the dropdown.
     * - 'auto' (default): shown automatically once the list is long enough
     *   (see AUTO_SEARCH_THRESHOLD) so every big dropdown app-wide gets it for free.
     * - true / false: force it on or off regardless of list length.
     */
    searchable?: boolean | "auto";
    searchPlaceholder?: string;
  }>(),
  {
    placeholder: "Select...",
    size: "sm",
    colorClass: "",
    fullWidth: false,
    searchable: "auto",
    searchPlaceholder: "Type to search...",
  },
);

const emit = defineEmits<{
  "update:modelValue": [value: string];
}>();

// Lists at or above this many options auto-gain a search box when searchable === 'auto'.
const AUTO_SEARCH_THRESHOLD = 8;

const containerRef = ref<HTMLElement>();
const dropdownRef = ref<HTMLElement>();
const searchRef = ref<HTMLInputElement>();
const open = ref(false);
const searchQuery = ref("");
const dropdownStyle = ref<Record<string, string>>({});

const showSearch = computed(() => {
  if (props.searchable === "auto")
    return props.options.length >= AUTO_SEARCH_THRESHOLD;
  return props.searchable;
});

const filteredOptions = computed(() => {
  if (!showSearch.value) return props.options;
  const q = searchQuery.value.trim().toLowerCase();
  if (!q) return props.options;
  return props.options.filter((o) => o.label.toLowerCase().includes(q));
});

const sizeClasses = computed(() => {
  switch (props.size) {
    case "xs":
      return {
        container: "",
        button: "px-1.5 py-0.5 text-xs",
        chevron: "w-2.5 h-2.5",
        dropdown: "max-h-48",
        option: "px-2 py-1 text-xs",
      };
    case "md":
      return {
        container: "",
        button: "px-3 py-1.5 text-sm",
        chevron: "w-3 h-3",
        dropdown: "max-h-64",
        option: "px-3 py-1.5 text-sm",
      };
    default:
      return {
        container: "",
        button: "px-2 py-1 text-xs",
        chevron: "w-2.5 h-2.5",
        dropdown: "max-h-56",
        option: "px-2.5 py-1 text-xs",
      };
  }
});

const buttonColorClass = computed(() => {
  if (props.colorClass) {
    return `bg-surface-elevated border-border-default ${props.colorClass}`;
  }
  return "bg-surface-elevated border-border-default text-text-primary hover:border-border-default/80";
});

const displayLabel = computed(() => {
  const selected = props.options.find((o) => o.value === props.modelValue);
  return selected?.label ?? props.placeholder;
});

function positionDropdown() {
  if (!containerRef.value) return;
  const rect = containerRef.value.getBoundingClientRect();
  const spaceBelow = window.innerHeight - rect.bottom;
  const openAbove = spaceBelow < 200 && rect.top > spaceBelow;

  const width = Math.min(
    Math.max(rect.width, 160),
    Math.max(160, window.innerWidth - 8),
  );
  dropdownStyle.value = {
    left: `${Math.max(4, Math.min(rect.left, window.innerWidth - width - 4))}px`,
    width: `${width}px`,
    ...(openAbove
      ? { bottom: `${window.innerHeight - rect.top + 2}px` }
      : { top: `${rect.bottom + 2}px` }),
  };
}

function toggle() {
  if (open.value) {
    close();
  } else {
    open.value = true;
    searchQuery.value = "";
    nextTick(() => {
      positionDropdown();
      if (showSearch.value) searchRef.value?.focus();
    });
  }
}

function close() {
  open.value = false;
}

// Esc ordering vs parent overlays: while the dropdown is open it registers
// `close` on the shared overlay Esc stack, so the topmost entry is the
// dropdown — not the dialog underneath. The stack's window capture-phase
// listener fires before any in-component (bubble) handler, so without this
// the dialog would close first and the dropdown's own Esc would never run.
// Registration order keeps stacking semantics: the dropdown opened after
// (above) its dialog, so it sits on top.
let unregisterDropdownEscape: (() => void) | null = null;
watch(open, (isOpen) => {
  unregisterDropdownEscape?.();
  // Refocus only when an option button holds focus (arrow-key navigation):
  // the stack fires at window capture phase, before the option handler's
  // own Esc can run `closeAndRefocus`. Esc from anywhere else (search input,
  // toggle) must not yank focus — bare `close` keeps it where it is.
  unregisterDropdownEscape = isOpen
    ? registerOverlayEscape(() => {
        const focused = document.activeElement;
        if (
          focused instanceof HTMLButtonElement &&
          dropdownRef.value?.contains(focused)
        ) {
          closeAndRefocus();
        } else {
          close();
        }
      })
    : null;
});

// Esc from an option button: contain the dropdown (don't bubble to a
// parent dialog's window-level Esc) and return focus to the toggle.
function closeAndRefocus() {
  close();
  const btn = containerRef.value?.querySelector<HTMLButtonElement>("button");
  btn?.focus();
}

// Closed-toggle Esc must bubble to a parent dialog (e.g. Import Equipped's
// window-level Esc); only contain the key when the dropdown is actually open.
function onButtonEscape(e: KeyboardEvent) {
  if (!open.value) return;
  e.stopPropagation();
  close();
}

function selectFirstFiltered() {
  const first = filteredOptions.value[0];
  if (first) select(first.value);
}

function focusFirstOption() {
  const btn = dropdownRef.value?.querySelector<HTMLButtonElement>("button");
  btn?.focus();
}

function select(value: string) {
  emit("update:modelValue", value);
  close();
}

function selectPrev() {
  const idx = props.options.findIndex((o) => o.value === props.modelValue);
  if (idx > 0) {
    emit("update:modelValue", props.options[idx - 1].value);
  }
}

function selectNext() {
  const idx = props.options.findIndex((o) => o.value === props.modelValue);
  if (idx < props.options.length - 1) {
    emit("update:modelValue", props.options[idx + 1].value);
  }
}

onBeforeUnmount(() => {
  unregisterDropdownEscape?.();
  unregisterDropdownEscape = null;
  close();
});
</script>
