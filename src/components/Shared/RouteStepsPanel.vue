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
    <div
      v-if="production.length"
      class="flex flex-col gap-0.5 mb-1 px-2 py-1 rounded border border-accent-gold/20 bg-accent-gold/5"
    >
      <div class="text-xs text-text-secondary">Production summary</div>
      <div
        v-for="(line, i) in production"
        :key="i"
        class="flex items-baseline gap-2 text-xs"
      >
        <span
          class="shrink-0 px-1 rounded bg-surface-elevated/60 text-text-secondary"
        >
          {{ line.action === "craft" ? "Craft" : "Gather" }}
        </span>
        <span class="text-text-primary"
          >{{ line.quantity }}x {{ line.itemName }}</span
        >
        <span v-if="line.station" class="text-text-secondary"
          >[{{ line.station }}]</span
        >
      </div>
      <div class="text-[0.65rem] text-text-secondary italic">
        Assumes you can craft or gather these; skill and ingredients are not
        checked.
      </div>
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

interface ProductionLine {
  action: string;
  itemName: string;
  quantity: number;
  station?: string | null;
  quests: string[];
}

interface RouteShape {
  steps: RouteStep[];
  total_hops: number;
  production?: ProductionLine[];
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
const production = computed(() => props.route.production ?? []);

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
