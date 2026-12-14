<template>
  <div class="flex flex-col gap-1">
    <div class="flex items-center gap-1 flex-wrap">
      <span class="text-xs text-text-secondary shrink-0">From</span>
      <select
        :value="startZone"
        aria-label="Turn-in start zone"
        class="px-1.5 py-0.5 rounded bg-surface-elevated border border-border-light text-xs text-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        @change="onZoneChange"
      >
        <option v-for="z in ZONES" :key="z.key" :value="z.key">
          {{ z.name }}
        </option>
        <option
          v-if="startZone && !ZONES.some((z) => z.key === startZone)"
          :value="startZone"
        >
          {{ zoneName(startZone) || startZone }}
        </option>
      </select>
      <button
        type="button"
        class="px-2 py-0.5 rounded text-xs bg-surface-elevated border border-border-light text-text-secondary hover:text-text-primary cursor-pointer shrink-0 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        title="Use current zone"
        @click="useCurrentZone"
      >
        Current
      </button>
    </div>

    <div class="flex items-center gap-1 flex-wrap">
      <span class="text-xs text-text-secondary shrink-0">Mode</span>
      <div
        class="flex rounded overflow-hidden border border-border-light"
        role="group"
        aria-label="Turn-in mode"
      >
        <button
          v-for="m in modes"
          :key="m.key"
          type="button"
          :aria-pressed="mode === m.key"
          class="px-2 py-0.5 text-xs cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          :class="
            mode === m.key
              ? 'bg-accent-gold/20 text-accent-gold'
              : 'bg-surface-base text-text-secondary'
          "
          @click="emit('update:mode', m.key)"
        >
          {{ m.label
          }}<span v-if="modeCounts" class="text-text-secondary">
            ({{ modeCounts[m.key] }})</span
          >
        </button>
      </div>
      <div
        v-if="scope"
        class="flex items-center gap-1"
        role="group"
        aria-label="Turn-in scope"
      >
        <button
          v-for="s in scopes"
          :key="s.key"
          type="button"
          class="px-1.5 py-0.5 rounded text-xs border cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          :class="
            scope === s.key
              ? 'bg-accent-gold/20 border-accent-gold/50 text-accent-gold'
              : 'bg-surface-elevated border-border-light text-text-secondary hover:text-text-primary'
          "
          :aria-pressed="scope === s.key"
          :title="s.title"
          @click="emit('update:scope', s.key)"
        >
          {{ s.label }}
        </button>
      </div>
      <label
        v-if="mode !== 'ready'"
        class="flex items-center gap-1 text-xs text-text-secondary cursor-pointer"
        title="Keeps Craft stops and turn-ins but drops Gather stops for items with no known recipe"
      >
        <input
          type="checkbox"
          :checked="excludeGather"
          class="accent-accent-gold focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          @change="onExcludeGatherChange"
        />
        Skip gather stops
      </label>
    </div>
  </div>
</template>

<script setup lang="ts">
import { onMounted } from "vue";
import { ZONES, zoneName, resolveZoneKey } from "../../composables/useZoneKeys";
import { useGameStateStore } from "../../stores/gameStateStore";
import type { TurnInMode } from "../../composables/useTurnInBatch";

export type TurnInScope = "quests" | "orders" | "both";

const props = defineProps<{
  startZone: string;
  mode: TurnInMode;
  modeCounts?: Record<TurnInMode, number>;
  excludeGather?: boolean;
  scope?: TurnInScope;
}>();

const emit = defineEmits<{
  "update:startZone": [value: string];
  "update:mode": [value: TurnInMode];
  "update:excludeGather": [value: boolean];
  "update:scope": [value: TurnInScope];
}>();

const gameState = useGameStateStore();

const modes: { key: TurnInMode; label: string }[] = [
  { key: "ready", label: "Turn in now" },
  { key: "recipe", label: "Add craftable" },
  { key: "anything", label: "Plan anything" },
];

const scopes: { key: TurnInScope; label: string; title: string }[] = [
  {
    key: "quests",
    label: "Quests",
    title: "Plan ordinary quest turn-ins only",
  },
  { key: "orders", label: "Orders", title: "Plan work-order turn-ins only" },
  {
    key: "both",
    label: "Both",
    title: "Plan ordinary quests and work orders together",
  },
];

function onZoneChange(event: Event) {
  emit("update:startZone", (event.target as HTMLSelectElement).value);
}

function onExcludeGatherChange(event: Event) {
  emit("update:excludeGather", (event.target as HTMLInputElement).checked);
}

function useCurrentZone() {
  const areaName = gameState.world.area?.area_name;
  if (!areaName) return;
  const key = resolveZoneKey(areaName);
  if (key) emit("update:startZone", key);
}

// The select has no empty option: seed the persisted start zone on first use
// so the shown value is the one planning uses.
onMounted(() => {
  if (!props.startZone) {
    const areaName = gameState.world.area?.area_name;
    emit(
      "update:startZone",
      (areaName && resolveZoneKey(areaName)) || "AreaSerbule",
    );
  }
});
</script>
