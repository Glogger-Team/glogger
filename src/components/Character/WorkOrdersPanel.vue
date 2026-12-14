<template>
  <div class="flex flex-col gap-4 h-full">
    <!-- Header -->
    <div class="flex items-center justify-between">
      <h3 class="dialog-title m-0">Work Orders</h3>
      <div class="flex items-center gap-3">
        <label
          class="flex items-center gap-2 text-text-dim text-xs cursor-pointer"
        >
          <input
            v-model="includeInventoryScrolls"
            type="checkbox"
            class="accent-accent-gold"
          />
          Include inventory scrolls
        </label>
        <label class="flex items-center gap-2 text-text-dim text-xs">
          Group:
          <select
            v-model="groupBy"
            class="bg-surface-base border border-border-light rounded px-1.5 py-0.5 text-text-primary text-xs"
          >
            <option value="board">By Board</option>
            <option value="none">No Grouping</option>
          </select>
        </label>
        <button
          class="text-text-muted text-xs cursor-pointer bg-transparent border border-border-light rounded px-2.5 py-1 hover:text-text-primary"
          :disabled="loading"
          @click="loadWorkOrders"
        >
          {{ loading ? "Loading..." : "Refresh" }}
        </button>
      </div>
    </div>

    <!-- Status filter -->
    <div class="flex items-center gap-2 flex-wrap">
      <button
        v-for="option in statusOptions"
        :key="option.value"
        :class="[
          'text-[0.65rem] px-2 py-0.5 rounded border cursor-pointer transition-colors',
          statusFilter === option.value
            ? 'bg-accent-gold/20 border-accent-gold/40 text-accent-gold'
            : 'bg-transparent border-border-light text-text-muted hover:text-text-primary',
        ]"
        @click="statusFilter = option.value"
      >
        {{ option.label }} ({{ statusCounts[option.value] }})
      </button>
    </div>

    <!-- Skill filter -->
    <div
      v-if="availableSkills.length > 0"
      class="flex items-center gap-2 flex-wrap"
    >
      <button
        :class="[
          'text-[0.65rem] px-2 py-0.5 rounded border cursor-pointer transition-colors',
          !selectedSkill
            ? 'bg-accent-gold/20 border-accent-gold/40 text-accent-gold'
            : 'bg-transparent border-border-light text-text-muted hover:text-text-primary',
        ]"
        @click="selectedSkill = null"
      >
        All ({{ statusFilteredOrders.length }})
      </button>
      <button
        v-for="skill in availableSkills"
        :key="skill.name"
        :class="[
          'text-[0.65rem] px-2 py-0.5 rounded border cursor-pointer transition-colors',
          selectedSkill === skill.name
            ? 'bg-accent-gold/20 border-accent-gold/40 text-accent-gold'
            : 'bg-transparent border-border-light text-text-muted hover:text-text-primary',
        ]"
        @click="selectedSkill = skill.name"
      >
        {{ skill.name }} ({{ skill.count }})
      </button>
    </div>

    <!-- Content -->
    <div class="flex-1 overflow-y-auto">
      <div v-if="loading" class="px-2 py-4">
        <SkeletonLoader variant="text" :lines="6" />
      </div>

      <EmptyState
        v-else-if="workOrders.length === 0"
        variant="panel"
        primary="No work orders found"
        secondary="Import a Character report first."
      />
      <EmptyState
        v-else-if="filteredOrders.length === 0"
        variant="panel"
        primary="No work orders match these filters"
        secondary="Try another status or skill filter."
      />

      <div v-else class="flex flex-col gap-1.5">
        <!-- Select all for project creation -->
        <div
          v-if="filteredOrders.length > 0"
          class="flex items-center justify-between mb-1"
        >
          <label
            class="flex items-center gap-2 text-text-dim text-xs cursor-pointer"
          >
            <input
              type="checkbox"
              :checked="allSelected"
              :indeterminate="someSelected && !allSelected"
              class="accent-accent-gold"
              @change="toggleSelectAll"
            />
            Select all ({{ selectedCount }}/{{ filteredOrders.length }})
          </label>
          <button
            v-if="selectedCount > 0"
            class="text-accent-gold text-xs cursor-pointer bg-transparent border border-accent-gold/30 rounded px-2.5 py-1 hover:bg-accent-gold/10 transition-colors"
            :disabled="creatingProject"
            @click="createProjectFromSelected"
          >
            {{
              creatingProject
                ? "Creating..."
                : `Create Project (${selectedCount})`
            }}
          </button>
        </div>

        <!-- Work order rows, grouped by board, or left flat -->
        <template v-for="group in groupedOrders" :key="group.label || 'all'">
          <div
            v-if="group.label"
            class="sticky top-0 z-10 bg-surface-base text-text-dim text-[0.65rem] font-semibold px-3 py-1 border-b border-border-light"
          >
            {{ group.label }} ({{ group.orders.length }})
          </div>
          <div
            v-for="wo in group.orders"
            :key="wo.quest_key"
            class="cv-row flex items-center gap-3 px-3 py-2 bg-surface-base border border-surface-elevated rounded text-xs group"
            :class="{
              'border-l-2 border-l-green-500/50': wo.is_active,
              'border-l-2 border-l-blue-500/50':
                wo.is_in_inventory && !wo.is_active,
            }"
          >
            <!-- Checkbox -->
            <input
              v-model="selectedKeys"
              type="checkbox"
              :value="wo.quest_key"
              class="accent-accent-gold shrink-0"
              :disabled="!wo.recipe_id"
            />

            <!-- Status badge -->
            <span
              v-if="wo.is_active"
              class="text-green-400 text-[0.6rem] font-semibold shrink-0 w-14"
            >
              ACTIVE
            </span>
            <span
              v-else-if="wo.is_in_inventory"
              class="text-blue-400 text-[0.6rem] font-semibold shrink-0 w-14"
            >
              SCROLL
            </span>
            <span
              v-else-if="wo.is_completed"
              class="text-text-muted text-[0.6rem] shrink-0 w-14"
            >
              done
            </span>
            <span v-else class="w-14 shrink-0" />

            <!-- Item & quantity -->
            <div class="flex items-center gap-1.5 min-w-0 flex-1">
              <ItemInline v-if="wo.item_name" :reference="wo.item_name" />
              <span v-else class="text-text-dim">{{ wo.name }}</span>
              <span class="text-text-primary font-mono shrink-0"
                >×{{ wo.quantity }}</span
              >
            </div>

            <!-- Craft skill -->
            <span
              v-if="workOrderSkillLabel(wo.craft_skill) === 'Gathering'"
              class="shrink-0 text-[0.65rem] text-text-secondary"
            >
              Gathering
            </span>
            <SkillInline
              v-else-if="wo.craft_skill"
              :reference="wo.craft_skill"
              :show-icon="true"
              class="shrink-0 text-[0.65rem]"
            />

            <!-- Turn-in board -->
            <div
              class="w-24 shrink-0 truncate text-text-dim text-[0.65rem]"
              :title="
                [wo.board_location, wo.board_npc].filter(Boolean).join(' — ') ||
                undefined
              "
            >
              {{ wo.board_location }}
            </div>

            <!-- Rewards -->
            <div class="flex items-center gap-2 shrink-0 ml-auto">
              <span
                v-if="wo.industry_xp > 0"
                class="text-accent-gold text-[0.65rem]"
              >
                {{ wo.industry_xp.toLocaleString() }} XP
              </span>
              <span
                v-if="wo.gold_reward > 0"
                class="text-yellow-400 text-[0.65rem]"
              >
                {{ wo.gold_reward.toLocaleString() }}g
              </span>
            </div>

            <!-- Recipe link -->
            <div class="shrink-0 w-5">
              <span
                v-if="!wo.recipe_id"
                class="text-text-muted/50 text-[0.6rem]"
                title="No matching recipe found"
              >
                ?
              </span>
            </div>
          </div>
        </template>

        <!-- Industry totals -->
        <div
          v-if="filteredOrders.length > 0"
          class="flex items-center gap-4 mt-2 px-3 py-2 bg-surface-elevated rounded text-xs border border-border-light"
        >
          <span class="text-text-dim">
            {{ filteredOrders.length }} work order{{
              filteredOrders.length !== 1 ? "s" : ""
            }}
          </span>
          <span v-if="totalIndustryXp > 0" class="text-accent-gold">
            {{ totalIndustryXp.toLocaleString() }} Industry XP
          </span>
          <span v-if="totalGold > 0" class="text-yellow-400">
            {{ totalGold.toLocaleString() }}g
          </span>
        </div>
      </div>
    </div>

    <div v-if="error" class="text-accent-red text-xs">{{ error }}</div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, watch } from "vue";
import { useSettingsStore } from "../../stores/settingsStore";
import { useCraftingStore } from "../../stores/craftingStore";
import type { EnrichedWorkOrder } from "../../types/crafting";
import EmptyState from "../Shared/EmptyState.vue";
import SkeletonLoader from "../Shared/SkeletonLoader.vue";
import ItemInline from "../Shared/Item/ItemInline.vue";
import SkillInline from "../Shared/Skill/SkillInline.vue";
import { workOrderSkillLabel } from "../../utils/questDisplay";

const settingsStore = useSettingsStore();
const craftingStore = useCraftingStore();

const workOrders = ref<EnrichedWorkOrder[]>([]);
const loading = ref(false);
const error = ref("");
const includeInventoryScrolls = ref(false);
const selectedSkill = ref<string | null>(null);
const selectedKeys = ref<string[]>([]);
const creatingProject = ref(false);
const groupBy = ref<"board" | "none">("board");
const statusFilter = ref<"open" | "completed" | "all">("open");
const statusOptions: { value: "open" | "completed" | "all"; label: string }[] =
  [
    { value: "open", label: "Open" },
    { value: "completed", label: "Completed" },
    { value: "all", label: "All" },
  ];

function isOpenOrder(wo: EnrichedWorkOrder): boolean {
  return wo.is_in_inventory || !wo.is_completed;
}

const statusFilteredOrders = computed(() => {
  if (statusFilter.value === "open")
    return workOrders.value.filter(isOpenOrder);
  if (statusFilter.value === "completed")
    return workOrders.value.filter((wo) => !isOpenOrder(wo));
  return workOrders.value;
});
const skillFilteredOrders = computed(() => {
  if (!selectedSkill.value) return workOrders.value;
  return workOrders.value.filter(
    (wo) => workOrderSkillLabel(wo.craft_skill) === selectedSkill.value,
  );
});

const statusCounts = computed(() => ({
  open: skillFilteredOrders.value.filter(isOpenOrder).length,
  completed: skillFilteredOrders.value.filter((wo) => !isOpenOrder(wo)).length,
  all: skillFilteredOrders.value.length,
}));

const availableSkills = computed(() => {
  const counts = new Map<string, number>();
  for (const wo of statusFilteredOrders.value) {
    const skill = workOrderSkillLabel(wo.craft_skill);
    counts.set(skill, (counts.get(skill) ?? 0) + 1);
  }
  return [...counts.entries()]
    .map(([name, count]) => ({ name, count }))
    .sort((a, b) => a.name.localeCompare(b.name));
});

const filteredOrders = computed(() => {
  if (!selectedSkill.value) return statusFilteredOrders.value;
  return statusFilteredOrders.value.filter(
    (wo) => workOrderSkillLabel(wo.craft_skill) === selectedSkill.value,
  );
});

const groupedOrders = computed<
  { label: string; orders: EnrichedWorkOrder[] }[]
>(() => {
  const rows = filteredOrders.value;
  if (groupBy.value === "none") return [{ label: "", orders: rows }];

  const groupMap = new Map<string, EnrichedWorkOrder[]>();
  for (const wo of rows) {
    const key = wo.board_location ?? "No Board";
    if (!groupMap.has(key)) groupMap.set(key, []);
    groupMap.get(key)!.push(wo);
  }

  // Catch-all bucket ("No Board") always sorts to the bottom.
  return [...groupMap.entries()]
    .sort(([a], [b]) => {
      const aCatch =
        a.startsWith("Unknown") || a.startsWith("No ") || a === "Other";
      const bCatch =
        b.startsWith("Unknown") || b.startsWith("No ") || b === "Other";
      if (aCatch !== bCatch) return aCatch ? 1 : -1;
      return a.localeCompare(b);
    })
    .map(([label, orders]) => ({ label, orders }));
});

const selectedCount = computed(() => selectedKeys.value.length);
const allSelected = computed(
  () =>
    filteredOrders.value.length > 0 &&
    filteredOrders.value
      .filter((wo) => wo.recipe_id)
      .every((wo) => selectedKeys.value.includes(wo.quest_key)),
);
const someSelected = computed(() => selectedKeys.value.length > 0);

const totalIndustryXp = computed(() =>
  filteredOrders.value.reduce((sum, wo) => sum + wo.industry_xp, 0),
);
const totalGold = computed(() =>
  filteredOrders.value.reduce((sum, wo) => sum + wo.gold_reward, 0),
);

function toggleSelectAll() {
  if (allSelected.value) {
    selectedKeys.value = [];
  } else {
    selectedKeys.value = filteredOrders.value
      .filter((wo) => wo.recipe_id)
      .map((wo) => wo.quest_key);
  }
}

async function loadWorkOrders() {
  const characterName = settingsStore.settings.activeCharacterName;
  const serverName = settingsStore.settings.activeServerName;
  loading.value = true;
  error.value = "";

  try {
    const rows = await craftingStore.getWorkOrders(
      includeInventoryScrolls.value,
    );
    // Rapid character switch: a newer load is in flight (or done). Drop the
    // stale rows instead of flashing another character's work orders here.
    if (
      settingsStore.settings.activeCharacterName !== characterName ||
      settingsStore.settings.activeServerName !== serverName
    )
      return;
    workOrders.value = rows;
    selectedKeys.value = [];
    selectedSkill.value = null;
    statusFilter.value = "open";
  } catch (e) {
    error.value = String(e);
    console.error("[crafting] Failed to load work orders:", e);
  } finally {
    // A stale load must not clear the spinner owned by the newer load
    // started for the current identity.
    if (
      settingsStore.settings.activeCharacterName === characterName &&
      settingsStore.settings.activeServerName === serverName
    )
      loading.value = false;
  }
}

async function createProjectFromSelected() {
  if (selectedKeys.value.length === 0) return;
  creatingProject.value = true;
  error.value = "";

  try {
    const selectedOrders = workOrders.value.filter(
      (wo) => selectedKeys.value.includes(wo.quest_key) && wo.recipe_id,
    );

    if (selectedOrders.length === 0) return;

    const skillName = selectedSkill.value ?? "Mixed";
    const projectName = `Work Orders — ${skillName}`;
    const notes = `Auto-generated from ${selectedOrders.length} work order${selectedOrders.length !== 1 ? "s" : ""}`;

    const projectId = await craftingStore.createProject(projectName, notes);

    for (const wo of selectedOrders) {
      if (wo.recipe_id && wo.recipe_name) {
        await craftingStore.addEntry(
          projectId,
          wo.recipe_id,
          wo.recipe_name,
          wo.quantity,
        );
      }
    }

    selectedKeys.value = [];
  } catch (e) {
    error.value = String(e);
    console.error("[crafting] Failed to create project from work orders:", e);
  } finally {
    creatingProject.value = false;
  }
}

watch(includeInventoryScrolls, () => {
  loadWorkOrders();
});

watch(statusFilter, () => {
  selectedKeys.value = [];
});

// Character switch: clear synchronously under the new identity so the previous
// character's rows never render, then reload. An in-flight load for the old
// identity drops its result via the post-await check inside loadWorkOrders().
watch(
  [
    () => settingsStore.settings.activeCharacterName,
    () => settingsStore.settings.activeServerName,
  ],
  () => {
    workOrders.value = [];
    selectedKeys.value = [];
    selectedSkill.value = null;
    statusFilter.value = "open";
    void loadWorkOrders();
  },
);

onMounted(() => {
  loadWorkOrders();
});
</script>
