<template>
  <div class="flex flex-col gap-2">
    <!-- Zone selection row -->
    <div class="flex items-center gap-2">
      <div class="flex-1">
        <label class="text-[0.6rem] text-text-dim uppercase tracking-wide">From</label>
        <div class="flex items-center gap-1">
          <select
            v-model="startZone"
            class="flex-1 px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary">
            <option v-for="z in ZONES" :key="z.key" :value="z.key">{{ z.name }}</option>
          </select>
          <button
            class="px-1.5 py-1 rounded text-[0.6rem] bg-surface-elevated border border-border-light text-text-muted hover:text-text-primary shrink-0"
            title="Use current zone"
            @click="useCurrentZone">
            Current
          </button>
          <button
            v-if="homeZone"
            class="px-1.5 py-1 rounded text-[0.6rem] bg-surface-elevated border border-border-light text-text-muted hover:text-text-primary shrink-0"
            title="Use home zone"
            @click="useHomeZone">
            Home
          </button>
        </div>
      </div>

      <span class="text-text-muted text-xs mt-3.5">&rarr;</span>

      <div class="flex-1">
        <label class="text-[0.6rem] text-text-dim uppercase tracking-wide">To</label>
        <select
          v-model="endZone"
          class="w-full px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary">
          <option v-for="z in ZONES" :key="z.key" :value="z.key">{{ z.name }}</option>
        </select>
      </div>
    </div>

    <!-- Travel options -->
    <div class="flex items-center gap-3 text-[0.6rem] text-text-dim">
      <label class="flex items-center gap-1 cursor-pointer">
        <input v-model="useTeleports" type="checkbox" class="accent-accent-gold" />
        Use teleports
      </label>
      <label v-if="useTeleports" class="flex items-center gap-1 cursor-pointer">
        <input v-model="useTpMachine" type="checkbox" class="accent-accent-gold" />
        TP Machine
      </label>
    </div>

    <!-- Bind summary (compact) -->
    <div v-if="useTeleports" class="flex flex-wrap gap-x-3 gap-y-0.5 text-[0.6rem] text-text-dim">
      <span v-if="config.primaryBind">
        Bind 1: <span class="text-text-secondary">{{ config.primaryBind }}</span>
      </span>
      <span v-if="config.secondaryBind">
        Bind 2: <span class="text-text-secondary">{{ config.secondaryBind }}</span>
      </span>
      <span v-if="config.mushroomCircle">
        Circle: <span class="text-text-secondary">{{ config.mushroomCircle }}</span>
      </span>
      <span
        v-if="!config.primaryBind && !config.secondaryBind && !config.mushroomCircle"
        class="italic">
        No binds configured — use settings gear
      </span>
    </div>

    <!-- Home zone indicator -->
    <div v-if="homeZone" class="flex items-center gap-1 text-[0.6rem] text-text-dim">
      <span>Home:</span>
      <span class="text-text-secondary">{{ zoneName(homeZone) }}</span>
    </div>

    <!-- Plan button -->
    <button
      class="w-full px-2 py-1.5 rounded text-xs font-medium bg-accent-gold/15 border border-accent-gold/30 text-accent-gold hover:bg-accent-gold/25 cursor-pointer transition-colors"
      :disabled="!startZone || !endZone || startZone === endZone || planning"
      @click="planRoute">
      {{ planning ? 'Planning...' : 'Plan Route' }}
    </button>

    <!-- Plan work orders button -->
    <button
      class="w-full px-2 py-1.5 rounded text-xs font-medium bg-surface-elevated border border-border-light text-text-secondary hover:text-text-primary cursor-pointer transition-colors"
      :disabled="!startZone || woPlanning"
      title="Plan pickups for owned work-order items, crafting for the rest, then turn-ins"
      @click="planWorkOrders">
      {{ woPlanning ? 'Planning work orders...' : 'Plan Work Orders' }}
    </button>
    <!-- Batch turn-ins: one action, two modes -->
    <div class="flex items-center gap-1">
      <div class="flex rounded overflow-hidden border border-border-light">
        <button
          :class="includeProduction ? 'bg-surface-base text-text-secondary' : 'bg-accent-gold/20 text-accent-gold'"
          class="px-2 py-1 text-xs cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          @click="includeProduction = false">
          Ready
        </button>
        <button
          :class="includeProduction ? 'bg-accent-gold/20 text-accent-gold' : 'bg-surface-base text-text-secondary'"
          class="px-2 py-1 text-xs cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          @click="includeProduction = true">
          May craft
        </button>
      </div>
      <button
        class="flex-1 px-2 py-1.5 rounded text-xs font-medium bg-surface-elevated border border-border-light text-text-secondary hover:text-text-primary cursor-pointer transition-colors disabled:opacity-40"
        :disabled="!startZone || batchPlanning"
        :title="includeProduction
          ? 'Pick up owned items, make missing ones, then turn in active quests and work orders'
          : 'Turn in every ready quest and work order in one trip'"
        @click="planBatchTurnIns">
        {{ batchPlanning ? 'Planning...' : 'Plan Turn-ins' }}
      </button>
    </div>
    <div v-if="batchError" class="text-accent-red text-xs">{{ batchError }}</div>
    <div v-if="woError" class="text-accent-red text-xs">{{ woError }}</div>

    <!-- Route display -->
    <RouteStepsPanel
      v-if="route"
      :route="route"
      class="flex flex-col gap-0.5 overflow-y-auto max-h-64 pr-1" />

    <div v-if="error" class="text-accent-red text-xs">{{ error }}</div>
  </div>
</template>

<script setup lang="ts">
import { ref, reactive, computed, watch, onMounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useGameStateStore } from '../../../stores/gameStateStore'
import { useSettingsStore } from '../../../stores/settingsStore'
import { useCharacterStore } from '../../../stores/characterStore'
import { useCraftingStore } from '../../../stores/craftingStore'
import { ZONES, zoneName, resolveZoneKey } from '../../../composables/useZoneKeys'
import { loadTravelConfig } from '../../../composables/useTravelConfig'
import RouteStepsPanel from '../../Shared/RouteStepsPanel.vue'

const gameState = useGameStateStore()
const settingsStore = useSettingsStore()
const craftingStore = useCraftingStore()

const characterStore = useCharacterStore()
// ── State ───────────────────────────────────────────────────────────────────

const startZone = ref(ZONES[1].key) // default: Serbule
const endZone = ref(ZONES[8].key)   // default: Rahu
const useTeleports = ref(false)
const useTpMachine = ref(false)
const planning = ref(false)
const error = ref('')
const woPlanning = ref(false)
const woError = ref('')

const batchPlanning = ref(false)
const skillLevelsForRouter = computed(() => {
  const levels: Record<string, number> = {}
  for (const [name, skill] of Object.entries(gameState.skillsByName)) levels[name] = skill.level
  return levels
})
const batchError = ref('')
const includeProduction = ref(false)
interface PlannedRoute {
  steps: { zone: string; action: string; details: string }[]
  total_hops: number
}
const route = ref<PlannedRoute | null>(null)

// ── Home Zone (per-character) ──────────────────────────────────────────────

const homeZoneKey = computed(() => {
  const char = settingsStore.settings.activeCharacterName
  const server = settingsStore.settings.activeServerName
  if (!char || !server) return null
  return `tripPlanner.homeZone.${char}.${server}`
})

const homeZone = ref<string | null>(null)

function loadHomeZone() {
  if (homeZoneKey.value) {
    homeZone.value = localStorage.getItem(homeZoneKey.value) || null
  } else {
    homeZone.value = null
  }
}

function useHomeZone() {
  if (homeZone.value) {
    startZone.value = homeZone.value
  }
}

// ── Config (persisted to localStorage, editable via config panel) ───────────

const CONFIG_KEY = 'tripPlannerWidget.config'

interface TripPlannerConfig {
  primaryBind: string | null
  secondaryBind: string | null
  mushroomCircle: string | null
}

const defaultConfig: TripPlannerConfig = {
  primaryBind: null,
  secondaryBind: null,
  mushroomCircle: null,
}

function loadConfig(): TripPlannerConfig {
  try {
    const raw = localStorage.getItem(CONFIG_KEY)
    if (raw) return { ...defaultConfig, ...JSON.parse(raw) }
  } catch { /* ignore */ }
  return { ...defaultConfig }
}

const config = reactive<TripPlannerConfig>(loadConfig())

// Listen for config changes from config panel
function onConfigChanged() {
  Object.assign(config, loadConfig())
  loadHomeZone()
}
onMounted(() => {
  window.addEventListener('tripPlannerConfigChanged', onConfigChanged)
  loadBindsFromDb()
  loadHomeZone()
})

// ── Load binds from database (auto-parsed from game) ────────────────────────

async function loadBindsFromDb() {
  const character = settingsStore.settings.activeCharacterName
  const server = settingsStore.settings.activeServerName
  if (!character || !server) return

  try {
    interface TeleportBindsResponse {
      primary_bind: string | null
      secondary_bind: string | null
      mushroom_circle_1: string | null
      mushroom_circle_2: string | null
      last_updated: string | null
    }
    const binds = await invoke<TeleportBindsResponse>(
      'get_teleportation_binds',
      { character, server }
    )
    // Only overwrite if we got data from the DB and local config is empty
    let changed = false
    if (binds.primary_bind && !config.primaryBind) {
      config.primaryBind = binds.primary_bind
      changed = true
    }
    if (binds.secondary_bind && !config.secondaryBind) {
      config.secondaryBind = binds.secondary_bind
      changed = true
    }
    if (binds.mushroom_circle_1 && !config.mushroomCircle) {
      config.mushroomCircle = binds.mushroom_circle_1
      changed = true
    }
    if (changed) {
      localStorage.setItem(CONFIG_KEY, JSON.stringify(config))
    }
  } catch {
    // DB not ready yet, that's fine
  }
}

// ── Actions ─────────────────────────────────────────────────────────────────

function useCurrentZone() {
  const areaName = gameState.world.area?.area_name
  if (!areaName) return
  const key = resolveZoneKey(areaName)
  if (key) {
    startZone.value = key
  }
}

async function buildTravelConfig() {
  const base = await loadTravelConfig()
  return {
    ...base,
    primaryBind: useTeleports.value ? base.primaryBind : null,
    secondaryBind: useTeleports.value ? base.secondaryBind : null,
    mushroomCircle1: useTeleports.value ? base.mushroomCircle1 : null,
    mushroomCircle2: null,
    useTpMachine: useTeleports.value && useTpMachine.value,
  }
}

async function planRoute() {
  if (!startZone.value || !endZone.value) return
  planning.value = true
  error.value = ''
  route.value = null

  try {
    route.value = await invoke<PlannedRoute>('plan_trip', {
      startZone: startZone.value,
      stops: [{ zone: endZone.value, purpose: 'pickup', details: `Arrive at ${zoneName(endZone.value)}` }],
      travelConfig: await buildTravelConfig(),
    })
  } catch (e) {
    error.value = String(e)
  } finally {
    planning.value = false
  }
}

async function planWorkOrders() {
  if (!startZone.value) return
  woPlanning.value = true
  woError.value = ''
  error.value = ''
  route.value = null

  try {
    const orders = await craftingStore.getWorkOrders()
    const active = orders.filter(o => o.is_active)
    if (active.length === 0) {
      woError.value = 'No active work orders.'
      return
    }
    route.value = await invoke<PlannedRoute>('plan_work_order_trip', {
      startZone: startZone.value,
      orders: active.map(o => ({ questKey: o.quest_key, quantity: o.quantity })),
      ownedStock: gameState.ownedItemStock,
      travelConfig: await buildTravelConfig(),
    })
  } catch (e) {
    woError.value = String(e)
  } finally {
    woPlanning.value = false
  }
}

// Clear route when zones change
watch([startZone, endZone], () => {
  route.value = null

})

async function planBatchTurnIns() {
  if (!startZone.value) return
  batchPlanning.value = true
  batchError.value = ''
  error.value = ''
  route.value = null
  try {
    const quests = characterStore.activeQuests
      .filter(q => q.category === 'active')
      .map(q => q.quest_key)
    const orders = (await craftingStore.getWorkOrders())
      .filter(o => o.is_active)
      .map(o => ({ questKey: o.quest_key, quantity: o.quantity }))
    const allKeys = [...new Set([...quests, ...orders.map(o => o.questKey)])]
    const statuses = await invoke<{ questKey: string; ready: boolean; turnInZone: string | null; objectives: unknown[] }[]>(
      'get_quest_turn_in_statuses',
      { questKeys: allKeys, ownedStock: gameState.ownedItemStock },
    )
    const routable = new Set(statuses
      .filter(s => s.turnInZone && s.objectives.length > 0)
      .map(s => s.questKey))
    const ready = new Set(statuses
      .filter(s => s.ready && routable.has(s.questKey))
      .map(s => s.questKey))
    const craftable = await invoke<Record<string, boolean>>('get_quest_craftable_statuses', {
      questKeys: allKeys,
      ownedStock: gameState.ownedItemStock,
      skills: skillLevelsForRouter.value,
    })
    const canMake = new Set(Object.keys(craftable).filter(k => craftable[k]))
    // May craft includes ready items too, matching the Quests tab. A ready
    // quest can be missed by the craftability hint when no recipe check is
    // needed, but it still belongs in the production route.
    const wanted = includeProduction.value
      ? new Set([...canMake, ...ready])
      : ready
    if (wanted.size === 0) {
      batchError.value = includeProduction.value
        ? 'No active quests or work orders can be routed.'
        : 'No quests or work orders are turn-in-ready.'
      return
    }
    const questKeys = quests.filter(k => wanted.has(k))
    const workOrders = orders.filter(o => wanted.has(o.questKey))
    route.value = await invoke<PlannedRoute>('plan_turn_in_batch', {
      questKeys,
      workOrders,
      ownedStock: gameState.ownedItemStock,
      startZone: startZone.value,
      travelConfig: await buildTravelConfig(),
      includeProduction: includeProduction.value,
    })
  } catch (e) {
    batchError.value = String(e)
  } finally {
    batchPlanning.value = false
  }
}
</script>
