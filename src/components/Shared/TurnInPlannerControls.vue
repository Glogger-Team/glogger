<template>
  <div class="flex flex-col gap-1">
    <div class="flex items-center gap-1 flex-wrap">
      <span class="text-xs text-text-secondary shrink-0">From</span>
      <select
        :value="startZone"
        aria-label="Turn-in start zone"
        class="px-1.5 py-0.5 rounded bg-surface-elevated border border-border-light text-xs text-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        @change="onZoneChange">
        <option v-for="z in ZONES" :key="z.key" :value="z.key">{{ z.name }}</option>
        <option v-if="startZone && !ZONES.some(z => z.key === startZone)" :value="startZone">{{ zoneName(startZone) || startZone }}</option>
      </select>
      <button
        type="button"
        class="px-2 py-0.5 rounded text-xs bg-surface-elevated border border-border-light text-text-secondary hover:text-text-primary cursor-pointer shrink-0 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        title="Use current zone"
        @click="useCurrentZone">
        Current
      </button>
    </div>

    <div class="flex items-center gap-1 flex-wrap">
      <span class="text-xs text-text-secondary shrink-0">Mode</span>
      <div class="flex rounded overflow-hidden border border-border-light" role="group" aria-label="Turn-in mode">
        <button
          type="button"
          :aria-pressed="!includeProduction"
          class="px-2 py-0.5 text-xs cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          :class="includeProduction ? 'bg-surface-base text-text-secondary' : 'bg-accent-gold/20 text-accent-gold'"
          @click="emit('update:includeProduction', false)">
          Turn in now
        </button>
        <button
          type="button"
          :aria-pressed="includeProduction"
          class="px-2 py-0.5 text-xs cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          :class="includeProduction ? 'bg-accent-gold/20 text-accent-gold' : 'bg-surface-base text-text-secondary'"
          @click="emit('update:includeProduction', true)">
          Include production
        </button>
      </div>
      <div v-if="includeProduction" class="flex rounded overflow-hidden border border-border-light" role="group" aria-label="Production scope">
        <button
          type="button"
          :aria-pressed="productionScope === 'recipes'"
          class="px-2 py-0.5 text-xs cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          :class="productionScope === 'recipes' ? 'bg-accent-gold/20 text-accent-gold' : 'bg-surface-base text-text-secondary'"
          @click="emit('update:productionScope', 'recipes')">
          Known recipes
        </button>
        <button
          type="button"
          :aria-pressed="productionScope === 'anything'"
          class="px-2 py-0.5 text-xs cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          :class="productionScope === 'anything' ? 'bg-accent-gold/20 text-accent-gold' : 'bg-surface-base text-text-secondary'"
          @click="emit('update:productionScope', 'anything')">
          Anything routable
        </button>
      </div>
      <div v-if="scope" class="flex items-center gap-1" role="group" aria-label="Turn-in scope">
        <button
          v-for="s in scopes"
          :key="s.key"
          type="button"
          class="px-1.5 py-0.5 rounded text-xs border cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          :class="scope === s.key
            ? 'bg-accent-gold/20 border-accent-gold/50 text-accent-gold'
            : 'bg-surface-elevated border-border-light text-text-secondary hover:text-text-primary'"
          :aria-pressed="scope === s.key"
          :title="s.title"
          @click="emit('update:scope', s.key)">
          {{ s.label }}
        </button>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { onMounted } from 'vue'
import { ZONES, zoneName, resolveZoneKey } from '../../composables/useZoneKeys'
import { useGameStateStore } from '../../stores/gameStateStore'

export type TurnInScope = 'quests' | 'orders' | 'both'

const props = defineProps<{
  startZone: string
  includeProduction: boolean
  productionScope: 'recipes' | 'anything'
  scope?: TurnInScope
}>()

const emit = defineEmits<{
  'update:startZone': [value: string]
  'update:includeProduction': [value: boolean]
  'update:productionScope': [value: 'recipes' | 'anything']
  'update:scope': [value: TurnInScope]
}>()

const gameState = useGameStateStore()

const scopes: { key: TurnInScope; label: string; title: string }[] = [
  { key: 'quests', label: 'Quests', title: 'Plan ordinary quest turn-ins only' },
  { key: 'orders', label: 'Orders', title: 'Plan work-order turn-ins only' },
  { key: 'both', label: 'Both', title: 'Plan ordinary quests and work orders together' },
]

function onZoneChange(event: Event) {
  emit('update:startZone', (event.target as HTMLSelectElement).value)
}

function useCurrentZone() {
  const areaName = gameState.world.area?.area_name
  if (!areaName) return
  const key = resolveZoneKey(areaName)
  if (key) emit('update:startZone', key)
}

// The select has no empty option: seed the persisted start zone on first use
// so the shown value is the one planning uses.
onMounted(() => {
  if (!props.startZone) {
    const areaName = gameState.world.area?.area_name
    emit('update:startZone', (areaName && resolveZoneKey(areaName)) || 'AreaSerbule')
  }
})
</script>
