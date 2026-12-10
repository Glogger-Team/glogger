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

      <div class="flex-1 min-w-0">
        <label class="text-[0.6rem] text-text-dim uppercase tracking-wide">To</label>
        <div class="flex items-center gap-1">
          <select
            v-model="endZone"
            class="flex-1 min-w-0 px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary">
            <option v-for="z in ZONES" :key="z.key" :value="z.key">{{ z.name }}</option>
          </select>
          <button
            class="px-2 py-1 rounded text-xs bg-accent-gold/15 border border-accent-gold/30 text-accent-gold hover:bg-accent-gold/25 cursor-pointer transition-colors disabled:opacity-40 shrink-0"
            title="Plan a point-to-point travel route to this zone"
            :disabled="!startZone || !endZone || startZone === endZone || planning"
            @click="planRoute">
            Route
          </button>
        </div>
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

    <details v-if="useTeleports" class="text-[0.6rem] text-text-dim">
      <summary class="cursor-pointer">Travel binds</summary>
      <div class="flex flex-wrap gap-x-3 gap-y-0.5 mt-0.5">
        <span v-if="config.primaryBind">Bind 1: <span class="text-text-secondary">{{ config.primaryBind }}</span></span>
        <span v-if="config.secondaryBind">Bind 2: <span class="text-text-secondary">{{ config.secondaryBind }}</span></span>
        <span v-if="config.mushroomCircle">Circle: <span class="text-text-secondary">{{ config.mushroomCircle }}</span></span>
        <span v-if="!config.primaryBind && !config.secondaryBind && !config.mushroomCircle" class="italic">
          No binds configured — use settings gear
        </span>
      </div>
    </details>
    <!-- Turn-in scope and mode selectors -->
    <div class="flex items-center gap-1">
      <span class="text-xs text-text-secondary shrink-0">Turn in</span>
      <select
        v-model="includeProduction"
        aria-label="Turn-in mode"
        class="px-1 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60">
        <option :value="false">Ready</option>
        <option :value="true">May craft</option>
      </select>
      <button
        v-for="s in scopes"
        :key="s.key"
        class="px-1.5 py-1 rounded text-xs border cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        :class="turnInScope === s.key
          ? 'bg-accent-gold/20 border-accent-gold/50 text-accent-gold'
          : 'bg-surface-elevated border-border-light text-text-secondary hover:text-text-primary'"
        :aria-pressed="turnInScope === s.key"
        :title="s.title"
        @click="turnInScope = s.key">
        {{ s.label }}
      </button>
    </div>
    <button
      class="w-full px-2 py-1.5 rounded text-xs font-medium bg-surface-elevated border border-border-light text-text-secondary hover:text-text-primary cursor-pointer transition-colors disabled:opacity-40"
      :disabled="!startZone || batchPlanning"
      @click="planTurnIns">
      {{ batchPlanning ? 'Planning...' : `Plan ${scopeLabel} turn-ins` }}
    </button>
    <div v-if="batchError" class="text-accent-red text-xs">{{ batchError }}</div>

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
import { loadTurnInCandidates, keysForMode, planTurnInBatch as invokeTurnInBatch } from '../../../composables/useTurnInBatch'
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

const batchPlanning = ref(false)
const skillLevelsForRouter = computed(() => {
  const levels: Record<string, number> = {}
  for (const [name, skill] of Object.entries(gameState.skillsByName)) levels[name] = skill.level
  return levels
})
const batchError = ref('')
const includeProduction = ref(false)
const turnInScope = ref<TurnInScope>('both')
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


// Clear route when zones change
watch([startZone, endZone], () => {
  route.value = null

})

type TurnInScope = 'quests' | 'orders' | 'both'

const scopes: { key: TurnInScope; label: string; title: string }[] = [
  { key: 'quests', label: 'Quests', title: 'Plan ordinary quest turn-ins only' },
  { key: 'orders', label: 'Orders', title: 'Plan work-order turn-ins only' },
  { key: 'both', label: 'Both', title: 'Plan ordinary quests and work orders together' },
]
const scopeLabel = computed(() => scopes.find(s => s.key === turnInScope.value)?.label ?? 'Both')

async function planTurnIns() {
  if (!startZone.value) return
  const scope = turnInScope.value
  batchPlanning.value = true
  batchError.value = ''
  error.value = ''
  route.value = null
  try {
    const allQuests = characterStore.activeQuests
      .filter(q => q.category === 'active')
      .map(q => q.quest_key)
    const allOrders = (await craftingStore.getWorkOrders())
      .filter(o => o.is_active)
      .map(o => ({ questKey: o.quest_key, quantity: o.quantity }))
    const quests = scope === 'orders' ? [] : allQuests
    const orders = scope === 'quests' ? [] : allOrders
    const scopeName = scope === 'quests' ? 'quests'
      : scope === 'orders' ? 'work orders' : 'quests or work orders'
    const selection = await loadTurnInCandidates({
      questKeys: quests,
      workOrders: orders,
      ownedStock: gameState.ownedItemStock,
      skills: skillLevelsForRouter.value,
    })
    const wanted = keysForMode(
      selection.candidates,
      includeProduction.value ? 'craftable' : 'ready',
    )
    if (wanted.length === 0) {
      batchError.value = includeProduction.value
        ? `No active ${scopeName} can be made with your skills and materials.`
        : `No ${scopeName} are turn-in-ready.`
      return
    }
    route.value = await invokeTurnInBatch({
      wantedKeys: wanted,
      workOrders: orders,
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
