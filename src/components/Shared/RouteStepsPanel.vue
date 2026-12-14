<template>
  <component :is="listTag">
    <div
      v-if="showHeader"
      class="flex items-center justify-between text-xs text-text-secondary mb-1"
    >
      <span>{{ route.steps.length }} steps</span>
      <span
        >{{ route.total_hops }} hop{{ route.total_hops !== 1 ? "s" : "" }}</span
      >
    </div>
    <component
      :is="itemTag"
      v-for="(step, i) in route.steps"
      :key="i"
      :class="rowClass(step)"
    >
      <span :class="numberClass">{{
        variant === "list" ? `${i + 1}.` : i + 1
      }}</span>
      <span
        v-if="variant === 'list'"
        class="px-1 rounded bg-surface-elevated/50 text-text-secondary shrink-0"
      >
        {{ step.action }}
      </span>
      <span :class="detailsClass(step)">{{ step.details }}</span>
    </component>
  </component>
</template>

<script setup lang="ts">
import { computed } from "vue";

interface RouteStep {
  zone: string;
  action: string;
  details: string;
}

interface RouteShape {
  steps: RouteStep[];
  total_hops: number;
}

const props = withDefaults(
  defineProps<{
    route: RouteShape;
    /** widget: headed, tinted rows · panel: compact bordered rows · list: ordered list with action badges. */
    variant?: "widget" | "panel" | "list";
    showHeader?: boolean;
  }>(),
  {
    variant: "widget",
    showHeader: true,
  },
);

const listTag = computed(() => (props.variant === "list" ? "ol" : "div"));
const itemTag = computed(() => (props.variant === "list" ? "li" : "div"));

function rowClass(step: RouteStep): string {
  const travel = step.action === "travel";
  if (props.variant === "list") return "flex gap-2 items-baseline";
  if (props.variant === "panel") {
    return `flex items-start gap-2 py-1 px-2 text-xs border-b border-border-default/30 last:border-b-0${travel ? " bg-surface-elevated/30" : ""}`;
  }
  return `flex items-start gap-2 py-1 px-1.5 rounded text-xs ${travel ? "bg-surface-elevated/50" : "bg-accent-gold/5"}`;
}

const numberClass = computed(() => {
  if (props.variant === "list") return "text-text-secondary font-mono shrink-0";
  if (props.variant === "panel")
    return "shrink-0 w-5 text-text-secondary text-xs text-right mt-0.5";
  return "shrink-0 w-4 text-text-secondary text-xs text-right mt-0.5";
});

function detailsClass(step: RouteStep): string {
  if (props.variant === "list") return "";
  return step.action === "travel"
    ? "text-text-secondary italic"
    : "text-text-primary";
}
</script>
