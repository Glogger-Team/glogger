<template>
  <PaneLayout
    screen-key="db-items"
    :left-pane="{
      title: 'Items',
      defaultWidth: 360,
      minWidth: 280,
      maxWidth: 500,
    }"
  >
    <template #left>
      <!-- Status banner if data not ready -->
      <div v-if="store.status !== 'ready'" class="p-4 text-sm">
        <span v-if="store.status === 'loading'" class="text-accent-gold"
          >⟳ Loading game data…</span
        >
        <span v-else-if="store.status === 'error'" class="text-accent-red"
          >✕ {{ store.errorMessage }}</span
        >
      </div>

      <template v-else>
        <div class="flex flex-col gap-2 h-full overflow-hidden">
          <div class="flex items-center gap-2 relative">
            <input
              v-model="query"
              class="input flex-1"
              placeholder="Search items… (keyword:Food, level:30-50, slot:MainHand)"
              autofocus
            />
            <span v-if="searching" class="text-accent-gold text-sm animate-spin"
              >⟳</span
            >
            <span
              v-else-if="(query || hasActiveFilters) && results.length"
              class="text-text-dim text-xs min-w-6 text-right"
            >
              {{ results.length }}
            </span>
          </div>

          <!-- Advanced filters toggle -->
          <button
            class="bg-transparent border-none text-text-dim text-[0.7rem] cursor-pointer px-0 py-0 flex items-center gap-1 hover:text-text-secondary"
            @click="showFilters = !showFilters"
          >
            <span class="text-xs">{{ showFilters ? "▾" : "▸" }}</span>
            Filters
            <span
              v-if="hasActiveFilters"
              class="text-[0.6rem] text-accent-gold ml-1"
              >● active</span
            >
          </button>

          <!-- Collapsible filter panel -->
          <div
            v-if="showFilters"
            class="flex flex-col gap-1.5 px-1 py-1.5 border border-surface-elevated bg-surface-dark text-xs"
          >
            <div class="flex items-center gap-2">
              <label class="text-text-muted min-w-14 shrink-0">Keyword</label>
              <div class="flex-1 relative" v-if="!filterKeyword">
                <input
                  v-model="keywordQuery"
                  class="input w-full text-xs py-0.5"
                  placeholder="Search keywords…"
                  @focus="keywordDropdownOpen = true"
                  @blur="onKeywordBlur"
                />
                <div
                  v-if="keywordDropdownOpen && filteredKeywords.length"
                  class="absolute z-10 top-full left-0 right-0 max-h-40 overflow-y-auto bg-surface-dark border border-surface-elevated mt-0.5"
                >
                  <div
                    v-for="kw in filteredKeywords"
                    :key="kw"
                    class="px-2 py-1 cursor-pointer text-[0.72rem] hover:bg-surface-row-hover"
                    :class="{
                      'text-[#887040]': kw.startsWith('Lint_'),
                      'text-[#7ec8e3]': !kw.startsWith('Lint_'),
                    }"
                    @mousedown.prevent="selectKeyword(kw)"
                  >
                    {{ kw }}
                  </div>
                </div>
              </div>
              <div v-else class="flex items-center gap-1 flex-1">
                <span
                  class="text-[0.72rem] px-1.5 py-0.5 border"
                  :class="
                    filterKeyword.startsWith('Lint_')
                      ? 'bg-[#1e1a10] border-[#3a3010] text-[#887040]'
                      : 'bg-surface-card border-border-subtle text-[#7ec8e3]'
                  "
                >
                  {{ filterKeyword }}
                </span>
                <button
                  class="bg-transparent border-none text-text-dim cursor-pointer text-xs hover:text-accent-red"
                  @click="
                    filterKeyword = '';
                    keywordQuery = '';
                  "
                >
                  ✕
                </button>
              </div>
            </div>
            <div class="flex items-center gap-2">
              <label class="text-text-muted min-w-14 shrink-0">Slot</label>
              <select v-model="filterSlot" class="input flex-1 text-xs py-0.5">
                <option value="">Any</option>
                <option v-for="slot in equipSlots" :key="slot" :value="slot">
                  {{ slot }}
                </option>
              </select>
            </div>
            <div class="flex items-center gap-2">
              <label class="text-text-muted min-w-14 shrink-0">Level</label>
              <input
                v-model.number="filterLevelMin"
                type="number"
                class="input w-16 text-xs py-0.5"
                placeholder="min"
                min="0"
              />
              <span class="text-text-muted">–</span>
              <input
                v-model.number="filterLevelMax"
                type="number"
                class="input w-16 text-xs py-0.5"
                placeholder="max"
                min="0"
              />
            </div>
            <button
              v-if="hasActiveFilters"
              class="bg-transparent border border-surface-elevated text-text-dim text-[0.65rem] cursor-pointer px-2 py-0.5 self-end hover:text-text-secondary hover:border-border-default"
              @click="clearFilters"
            >
              Clear filters
            </button>
          </div>

          <div
            v-if="searchError"
            class="text-accent-red text-xs py-1"
            role="alert"
          >
            {{ searchError }}
          </div>

          <div
            v-else-if="!query && !hasActiveFilters"
            class="text-text-dim text-xs italic py-1"
          >
            Start typing to search
            {{ store.cacheStatus?.item_count?.toLocaleString() ?? "…" }} items
          </div>

          <div
            v-else-if="
              results.length === 0 && !searching && (query || hasActiveFilters)
            "
            class="text-text-dim text-xs italic py-1"
          >
            No items found{{ query ? ` for "${query}"` : ""
            }}{{ hasActiveFilters ? " with current filters" : "" }}
          </div>

          <ul
            v-else
            ref="listRef"
            class="list-none m-0 p-0 overflow-y-auto flex-1 border border-surface-elevated"
          >
            <li
              v-for="(item, idx) in results"
              :key="item.id"
              class="flex items-baseline gap-2 px-2 py-1 cursor-pointer border-b border-surface-dark text-xs hover:bg-surface-row-hover"
              :class="{
                'bg-surface-card border-l-2 border-l-accent-gold':
                  selected?.id === item.id,
                'bg-surface-elevated':
                  selectedIndex === idx && selected?.id !== item.id,
              }"
              @click="selectItem(item)"
            >
              <span class="text-text-dim text-[0.72rem] min-w-12 shrink-0"
                >#{{ item.id }}</span
              >
              <span
                class="text-text-primary/75 flex-1 overflow-hidden text-ellipsis whitespace-nowrap"
                >{{ item.name }}</span
              >
              <span
                v-if="item.keywords.includes('Lint_NotObtainable')"
                class="text-[0.65rem] text-[#664] border border-[#443] px-1 shrink-0"
                >unobtainable</span
              >
            </li>
          </ul>
        </div>
      </template>
    </template>

    <!-- Right panel: item detail -->
    <div
      class="h-full border-l border-surface-elevated p-4 flex flex-col gap-3"
      :class="
        selected
          ? 'overflow-hidden'
          : 'overflow-y-auto items-center justify-center'
      "
    >
      <div v-if="!selected" class="text-border-default italic">
        Select an item to inspect
      </div>

      <template v-else>
        <!-- ═══ HEADER ═══ -->
        <div class="flex gap-3 items-start">
          <!-- Icon -->
          <div class="shrink-0">
            <img
              v-if="iconSrc"
              :src="iconSrc"
              class="w-12 h-12 [image-rendering:pixelated] border border-border-default"
              alt="item icon"
            />
            <div
              v-else-if="iconLoading"
              class="w-12 h-12 bg-surface-base border border-surface-elevated flex items-center justify-center text-[0.65rem] text-accent-gold animate-spin"
            >
              ⟳
            </div>
            <div
              v-else-if="selected.icon_id"
              class="w-12 h-12 bg-surface-base border border-surface-elevated flex items-center justify-center text-[0.65rem] text-text-dim"
            >
              {{ selected.icon_id }}
            </div>
            <div
              v-else
              class="w-12 h-12 bg-surface-base border border-surface-elevated flex items-center justify-center text-[0.65rem] text-border-default"
            >
              —
            </div>
          </div>

          <div class="flex-1 min-w-0">
            <div class="text-accent-gold text-base font-bold mb-1">
              {{ selected.name }}
            </div>
            <div
              class="text-xs text-text-dim flex flex-wrap gap-x-3 gap-y-0.5 mb-1"
            >
              <span v-if="selected.value"
                >Value:
                <span class="text-text-secondary font-mono"
                  >{{ selected.value }}c</span
                ></span
              >
              <span class="inline-flex items-center gap-1">
                <template v-if="!editingMarket">
                  Market Value:
                  <button
                    class="bg-transparent border-none p-0 cursor-pointer text-xs font-mono"
                    :class="
                      marketValue
                        ? 'text-text-secondary hover:text-text-primary'
                        : 'text-text-dim italic hover:text-text-secondary'
                    "
                    @click="startEditMarket"
                  >
                    {{
                      marketValue
                        ? `${marketValue.market_value.toLocaleString()}c`
                        : "Not Set"
                    }}
                  </button>
                  <button
                    v-if="marketValue"
                    class="bg-transparent border-none p-0 cursor-pointer text-[0.6rem] text-text-dim hover:text-accent-red"
                    title="Remove market value"
                    @click="removeMarketValue"
                  >
                    &#x2715;
                  </button>
                </template>
                <template v-else>
                  Market Value:
                  <input
                    ref="marketInput"
                    v-model="marketEditValue"
                    type="number"
                    min="0"
                    class="w-18 bg-surface-dark border border-border-default px-1 py-0 text-xs text-text-primary font-mono"
                    placeholder="Price"
                    @keydown.enter.stop="saveMarketValue"
                    @keydown.escape.stop="editingMarket = false"
                    @blur="saveMarketValue"
                  />
                  <span class="text-text-muted">c</span>
                  <button
                    class="bg-transparent border-none p-0 cursor-pointer text-[0.65rem] text-value-positive hover:text-green-400"
                    @mousedown.prevent="saveMarketValue"
                  >
                    Save
                  </button>
                  <button
                    class="bg-transparent border-none p-0 cursor-pointer text-[0.65rem] text-text-dim hover:text-text-primary"
                    @mousedown.prevent="cancelEditMarket"
                  >
                    Cancel
                  </button>
                </template>
              </span>
              <span v-if="selected.max_stack_size"
                >Stack Size:
                <span class="text-text-secondary font-mono">{{
                  selected.max_stack_size
                }}</span></span
              >
            </div>
            <div class="text-xs text-text-dim flex flex-wrap gap-x-3 gap-y-0.5">
              <span v-if="selected.equip_slot"
                >Slot:
                <span class="text-text-secondary">{{
                  selected.equip_slot
                }}</span></span
              >
              <span v-if="selected.crafting_target_level"
                >Target Level:
                <span class="text-text-secondary">{{
                  selected.crafting_target_level
                }}</span></span
              >
              <template v-if="selected.skill_reqs">
                <span class="flex items-center gap-1"
                  >Requires:
                  <span
                    v-for="(level, skill) in selected.skill_reqs"
                    :key="skill"
                    class="inline-flex items-center gap-0.5"
                  >
                    <SkillInline :reference="String(skill)" />
                    <span class="text-text-secondary">{{ level }}</span>
                  </span>
                </span>
              </template>
            </div>
          </div>

          <div class="flex flex-col items-end gap-1 shrink-0">
            <div class="flex items-center gap-1">
              <button
                class="bg-transparent border-none cursor-pointer px-1 py-0 text-sm transition-colors"
                :class="
                  isFav
                    ? 'text-accent-gold'
                    : 'text-text-dim hover:text-accent-gold'
                "
                :title="isFav ? 'Remove from favorites' : 'Add to favorites'"
                @click="
                  dataBrowserStore.toggleFavorite({
                    type: 'item',
                    reference: selected.name,
                    label: selected.name,
                  })
                "
              >
                &#x2605;
              </button>
              <button
                class="bg-transparent border-none text-text-dim cursor-pointer px-1 py-0 text-sm hover:text-accent-red"
                @click="clearSelection"
              >
                &#x2715;
              </button>
            </div>
            <span class="text-[0.65rem] text-text-dim font-mono"
              >ID: {{ selected.id }}</span
            >
          </div>
        </div>

        <!-- ═══ KEYWORDS (below header) ═══ -->
        <div v-if="selected.keywords.length" class="flex flex-col gap-1">
          <div class="text-[0.65rem] uppercase tracking-widest text-text-dim">
            Item Keywords
          </div>
          <div class="flex flex-wrap gap-1">
            <button
              v-for="kw in selected.keywords"
              :key="kw"
              class="text-[0.72rem] px-1.5 py-0.5 bg-surface-card border border-border-subtle text-[#7ec8e3] cursor-pointer hover:bg-surface-elevated transition-colors"
              :class="{
                'bg-[#1e1a10]! border-[#3a3010]! text-[#887040]! hover:bg-[#2e2a20]!':
                  kw.startsWith('Lint_'),
              }"
              :title="`Search for items with keyword: ${kw}`"
              @click="searchByKeyword(kw)"
            >
              {{ kw }}
            </button>
          </div>
        </div>

        <!-- ═══ THREE-COLUMN GRID ═══ -->
        <div
          class="grid grid-cols-3 grid-rows-[1fr] gap-3 border-t border-surface-elevated pt-3 min-h-0"
          :class="
            settingsStore.settings.showRawJsonInDataBrowser
              ? 'flex-2'
              : 'flex-1'
          "
        >
          <!-- ─── LEFT COLUMN ─── -->
          <div class="flex flex-col gap-3 overflow-y-auto min-h-0">
            <!-- Sources -->
            <div
              v-if="sourcesFetchError"
              class="text-accent-red text-xs"
              role="alert"
            >
              {{ sourcesFetchError }}
            </div>
            <SourcesPanel :sources="sources" :loading="sourcesLoading" />

            <!-- Seen Dropped From -->
            <div
              v-if="
                dropSourcesLoading || dropSources.length > 0 || dropSourcesError
              "
              class="flex flex-col gap-1.5"
            >
              <div
                class="text-[0.65rem] uppercase tracking-widest text-[#e87e7e] border-b border-surface-card pb-0.5"
              >
                Seen Dropped From
                <span
                  v-if="dropSources.length > 0"
                  class="text-text-dim font-normal ml-1"
                  >({{ dropSources.length }})</span
                >
              </div>
              <div
                v-if="dropSourcesLoading"
                class="text-text-dim text-xs italic px-2"
              >
                Loading...
              </div>
              <div
                v-else-if="dropSourcesError"
                class="text-accent-red text-xs px-2"
                role="alert"
              >
                {{ dropSourcesError }}
              </div>
              <div v-else class="flex flex-col gap-1">
                <div
                  v-for="src in dropSources"
                  :key="`${src.enemy_name}|${src.zone ?? ''}`"
                  class="grid grid-cols-[1fr_40px_45px_45px] gap-1 items-center text-xs px-2 py-1 bg-surface-inset border-l-2 border-l-[#e87e7e]"
                >
                  <span class="flex items-center gap-1.5 min-w-0">
                    <EnemyInline :reference="src.enemy_name" />
                    <AreaInline
                      v-if="src.zone"
                      :reference="src.zone"
                      class="text-[0.6rem] text-text-dim truncate"
                    />
                  </span>
                  <span class="text-right text-text-secondary font-mono"
                    >x{{ src.total_quantity }}</span
                  >
                  <span
                    class="text-right text-text-dim font-mono text-[0.65rem]"
                    >{{ src.times_dropped }}/{{ src.total_kills }}</span
                  >
                  <span
                    class="text-right font-mono font-bold"
                    :class="dropRateColor(src.drop_rate)"
                  >
                    {{ (src.drop_rate * 100).toFixed(0) }}%
                  </span>
                </div>
              </div>
            </div>

            <!-- Effects -->
            <div
              v-if="selected.effect_descs.length"
              class="flex flex-col gap-1.5"
            >
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Effects
              </div>
              <ul class="m-0 pl-4 p-0">
                <li
                  v-for="(eff, i) in selected.effect_descs"
                  :key="i"
                  class="text-xs text-[#9a9] py-0.5"
                >
                  {{ eff }}
                </li>
              </ul>
            </div>

            <!-- Crafting -->
            <div
              v-if="selected.tsys_profile || selected.craft_points"
              class="flex flex-col gap-1.5"
            >
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Crafting
              </div>
              <div class="flex flex-col gap-1">
                <div v-if="selected.tsys_profile" class="text-xs flex gap-2">
                  <span class="text-text-muted min-w-20">TSys Profile:</span>
                  <span class="text-text-secondary font-mono">{{
                    selected.tsys_profile
                  }}</span>
                </div>
                <div v-if="selected.craft_points" class="text-xs flex gap-2">
                  <span class="text-text-muted min-w-20">Craft Points:</span>
                  <span class="text-text-secondary">{{
                    selected.craft_points
                  }}</span>
                </div>
              </div>
            </div>

            <!-- Gardening Product Chain -->
            <div
              v-if="gardeningError"
              class="text-accent-red text-xs"
              role="alert"
            >
              {{ gardeningError }}
            </div>
            <div v-if="gardeningChain" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Gardening Chain
                <span
                  v-if="gardeningChain.gardening_level"
                  class="text-text-muted normal-case tracking-normal ml-1"
                  >(Gardening Lv {{ gardeningChain.gardening_level }})</span
                >
              </div>
              <div class="flex flex-col gap-1.5 px-2">
                <div class="flex items-center gap-1.5 flex-wrap text-xs">
                  <template v-if="gardeningChain.seedling">
                    <ItemInline :reference="gardeningChain.seedling.name" />
                    <span class="text-text-dim">→</span>
                  </template>
                  <template v-if="gardeningChain.plant">
                    <ItemInline :reference="gardeningChain.plant.name" />
                  </template>
                </div>
                <div
                  v-if="gardeningChain.products.length"
                  class="flex flex-col gap-1 mt-1"
                >
                  <div
                    class="text-[0.6rem] uppercase tracking-widest text-text-dim"
                  >
                    Used in {{ gardeningChain.products.length }} recipe{{
                      gardeningChain.products.length !== 1 ? "s" : ""
                    }}
                  </div>
                  <div
                    v-for="product in gardeningChain.products"
                    :key="product.recipe.id"
                    class="flex gap-2 items-center text-xs px-2 py-0.5 bg-surface-inset border-l-2 border-l-[#2a6a2a]"
                  >
                    <span
                      class="text-text-muted text-[0.72rem] min-w-14 shrink-0"
                      >[Lv {{ product.recipe.skill_level_req || 0 }}]</span
                    >
                    <RecipeInline :reference="product.recipe.name" />
                    <span class="text-text-dim mx-0.5">→</span>
                    <span class="flex items-center gap-1 flex-wrap">
                      <ItemInline
                        v-for="item in product.items"
                        :key="item.id"
                        :reference="item.name"
                      />
                    </span>
                    <span
                      v-if="product.recipe.skill"
                      class="text-text-dim text-[0.65rem] ml-auto"
                      >{{ product.recipe.skill }}</span
                    >
                  </div>
                </div>
                <div
                  v-else-if="gardeningChain.plant"
                  class="text-xs text-text-dim italic"
                >
                  No recipes found using this plant
                </div>
              </div>
            </div>
          </div>

          <!-- ─── MIDDLE COLUMN ─── -->
          <div class="flex flex-col gap-3 overflow-y-auto min-h-0">
            <!-- NPC Favor -->
            <div
              v-if="npcsFetchError"
              class="text-accent-red text-xs"
              role="alert"
            >
              {{ npcsFetchError }}
            </div>
            <div v-if="npcsWantingItem.length" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                NPC Favor ({{ npcsWantingItem.length }})
              </div>
              <div class="flex flex-col gap-1 max-h-60 overflow-y-auto">
                <div
                  v-for="entry in npcsWantingItem"
                  :key="entry.npc_key"
                  class="flex gap-2 items-center text-xs px-2 py-0.5 bg-surface-inset border-l-2"
                  :class="{
                    'border-l-[#ff69b4]': entry.desire.toLowerCase() === 'love',
                    'border-l-[#7ec8e3]': entry.desire.toLowerCase() === 'like',
                    'border-l-accent-red':
                      entry.desire.toLowerCase() === 'dislike',
                    'border-l-[#aa4444]': entry.desire.toLowerCase() === 'hate',
                  }"
                >
                  <span
                    class="text-[0.65rem] uppercase font-bold px-1 py-0.5 min-w-12 text-center shrink-0"
                    :class="{
                      'bg-[#4a1a3a] text-[#ff69b4] border border-[#6a2a5a]':
                        entry.desire.toLowerCase() === 'love',
                      'bg-[#1a3a1a] text-[#7ec8e3] border border-[#2a5a2a]':
                        entry.desire.toLowerCase() === 'like',
                      'bg-[#3a2a1a] text-accent-red border border-[#5a3a2a]':
                        entry.desire.toLowerCase() === 'dislike',
                      'bg-[#3a1a1a] text-[#aa4444] border border-[#5a2a2a]':
                        entry.desire.toLowerCase() === 'hate',
                    }"
                  >
                    {{ entry.desire }}
                  </span>
                  <NpcInline :reference="entry.npc_key" />
                  <span class="text-[#7ec8e3] font-bold ml-auto shrink-0"
                    >+{{ entry.pref.toFixed(0) }}</span
                  >
                  <span
                    v-if="entry.match_type !== 'name'"
                    class="text-text-dim text-[0.6rem] italic shrink-0"
                    >({{ entry.match_type }})</span
                  >
                </div>
              </div>
            </div>

            <!-- Used In -->
            <div v-if="recipesUsing.length" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Used In ({{ recipesUsing.length }})
              </div>
              <div class="flex flex-col gap-1">
                <div
                  v-for="recipe in recipesUsing"
                  :key="recipe.id"
                  class="flex gap-2 items-center text-xs px-2 py-0.5 bg-surface-inset border-l-2 border-l-[#4a3a1a]"
                >
                  <span class="text-text-muted text-[0.72rem] min-w-14 shrink-0"
                    >[Lv {{ recipe.skill_level_req || 0 }}]</span
                  >
                  <RecipeInline :reference="recipe.name" />
                  <span
                    v-if="recipe.skill"
                    class="text-text-dim text-[0.65rem] ml-auto"
                    >{{ recipe.skill }}</span
                  >
                </div>
              </div>
            </div>

            <!-- Keyword Recipe Uses -->
            <div
              v-if="keywordRecipesError"
              class="text-accent-red text-xs"
              role="alert"
            >
              {{ keywordRecipesError }}
            </div>
            <div v-if="keywordRecipes.length" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Can Fill Keyword Slot In ({{ keywordRecipes.length }})
              </div>
              <div class="flex flex-col gap-1">
                <div
                  v-for="recipe in keywordRecipes"
                  :key="recipe.id"
                  class="flex gap-2 items-center text-xs px-2 py-0.5 bg-surface-inset border-l-2 border-l-[#4a4a1a]"
                >
                  <span class="text-text-muted text-[0.72rem] min-w-14 shrink-0"
                    >[Lv {{ recipe.skill_level_req || 0 }}]</span
                  >
                  <RecipeInline :reference="recipe.name" />
                  <span
                    v-if="recipe.skill"
                    class="text-text-dim text-[0.65rem] ml-auto"
                    >{{ recipe.skill }}</span
                  >
                </div>
              </div>
            </div>
          </div>

          <!-- ─── RIGHT COLUMN ─── -->
          <div class="flex flex-col gap-3 overflow-y-auto min-h-0">
            <!-- Description -->
            <div v-if="selected.description" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Description
              </div>
              <div class="text-xs text-text-secondary italic px-2 py-1">
                {{ selected.description }}
              </div>
            </div>

            <!-- Food Description -->
            <div v-if="selected.food_desc" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Food
              </div>
              <div
                class="text-xs text-[#c8a86e] italic px-2 py-1 bg-surface-inset border-l-2 border-l-[#4a3a1a]"
              >
                {{ selected.food_desc }}
              </div>
            </div>

            <!-- Bestows -->
            <div
              v-if="
                selected.bestow_ability ||
                selected.bestow_quest ||
                selected.bestow_recipes?.length ||
                selected.bestow_title
              "
              class="flex flex-col gap-1.5"
            >
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Bestows
              </div>
              <div class="flex flex-col gap-1">
                <div
                  v-if="selected.bestow_ability"
                  class="text-xs flex gap-2 items-center px-2 py-0.5"
                >
                  <span class="text-text-muted min-w-16">Ability:</span>
                  <button
                    class="bg-transparent border-none text-[#e08060] cursor-pointer p-0 text-xs hover:underline"
                    @click="
                      navigateToEntity({
                        type: 'ability',
                        id: selected.bestow_ability,
                      })
                    "
                  >
                    {{ selected.bestow_ability }}
                  </button>
                </div>
                <div
                  v-if="selected.bestow_quest"
                  class="text-xs flex gap-2 items-center px-2 py-0.5"
                >
                  <span class="text-text-muted min-w-16">Quest:</span>
                  <QuestInline :reference="selected.bestow_quest" />
                </div>
                <div
                  v-if="selected.bestow_recipes?.length"
                  class="text-xs flex gap-2 items-center px-2 py-0.5 flex-wrap"
                >
                  <span class="text-text-muted min-w-16">Recipes:</span>
                  <RecipeInline
                    v-for="recipe in selected.bestow_recipes"
                    :key="String(recipe)"
                    :reference="String(recipe)"
                  />
                </div>
                <div
                  v-if="selected.bestow_title"
                  class="text-xs flex gap-2 px-2 py-0.5"
                >
                  <span class="text-text-muted min-w-16">Title ID:</span>
                  <span class="text-text-secondary">{{
                    selected.bestow_title
                  }}</span>
                </div>
              </div>
            </div>

            <!-- Usage -->
            <div v-if="selected.num_uses" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Usage
              </div>
              <div class="text-xs text-text-secondary px-2 py-1">
                {{ selected.num_uses }} use{{
                  selected.num_uses > 1 ? "s" : ""
                }}
              </div>
            </div>

            <!-- Produced By -->
            <div
              v-if="recipesFetchError"
              class="text-accent-red text-xs"
              role="alert"
            >
              {{ recipesFetchError }}
            </div>
            <div v-if="recipesProducing.length" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Produced By ({{ recipesProducing.length }})
              </div>
              <div class="flex flex-col gap-1">
                <div
                  v-for="recipe in recipesProducing"
                  :key="recipe.id"
                  class="flex gap-2 items-center text-xs px-2 py-0.5 bg-surface-inset border-l-2 border-l-[#2a4a2a]"
                >
                  <span class="text-text-muted text-[0.72rem] min-w-14 shrink-0"
                    >[Lv {{ recipe.skill_level_req || 0 }}]</span
                  >
                  <RecipeInline :reference="recipe.name" />
                  <span
                    v-if="recipe.skill"
                    class="text-text-dim text-[0.65rem] ml-auto"
                    >{{ recipe.skill }}</span
                  >
                </div>
              </div>
            </div>

            <!-- You Own -->
            <div
              v-if="vaultZonesError"
              class="text-accent-red text-xs"
              role="alert"
            >
              {{ vaultZonesError }}
            </div>
            <div
              v-if="ownershipError"
              class="text-accent-red text-xs"
              role="alert"
            >
              {{ ownershipError }}
            </div>
            <div v-if="ownershipInfo" class="flex flex-col gap-1.5">
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                You Own:
                <span
                  class="text-text-secondary normal-case tracking-normal font-mono"
                  >{{ ownershipInfo.total_count }}</span
                >
              </div>
              <div
                v-if="ownershipInfo.total_count === 0"
                class="text-text-dim text-xs italic px-2"
              >
                None in inventory or storage
              </div>
              <div v-else class="flex flex-col gap-0.5">
                <div
                  v-for="loc in ownershipInfo.locations"
                  :key="loc.location"
                  class="text-xs flex justify-between gap-2 px-2 py-0.5 bg-surface-inset"
                >
                  <span
                    class="text-text-muted min-w-0 truncate"
                    :title="loc.location"
                  >
                    {{ vaultLabel(loc.location) }}
                    <span
                      v-if="vaultArea(loc.location)"
                      class="text-text-dim text-[0.65rem]"
                      >— {{ vaultArea(loc.location) }}</span
                    >
                  </span>
                  <span class="text-text-secondary font-mono shrink-0">{{
                    loc.count
                  }}</span>
                </div>
              </div>
            </div>

            <!-- Needed For Crafting Projects -->
            <div
              v-if="projectsLoadError"
              class="text-accent-red text-xs"
              role="alert"
            >
              {{ projectsLoadError }}
            </div>
            <div
              v-if="
                projectNeedsLoading ||
                projectNeedsError ||
                projectsLoadError ||
                (projectNeeds !== null && craftingStore.projects.length > 0)
              "
              class="flex flex-col gap-1.5"
            >
              <div
                class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
              >
                Needed For Projects
                <span
                  v-if="projectNeeds?.length"
                  class="text-text-dim font-normal ml-1"
                  >({{ projectNeeds.length }})</span
                >
              </div>
              <div
                v-if="projectNeedsLoading"
                class="text-text-dim text-xs italic px-2"
              >
                Checking projects...
              </div>
              <div
                v-else-if="projectNeedsError"
                class="text-accent-red text-xs px-2"
                role="alert"
              >
                {{ projectNeedsError }}
              </div>
              <div
                v-else-if="!projectNeeds || projectNeeds.length === 0"
                class="text-text-dim text-xs italic px-2"
              >
                Not needed in any crafting project
              </div>
              <template v-else>
                <div class="flex flex-col gap-0.5">
                  <div
                    v-for="need in projectNeeds"
                    :key="need.project_id"
                    class="flex flex-col gap-0.5 px-2 py-1 bg-surface-inset border-l-2 border-l-[#4a3a6a]"
                  >
                    <div
                      class="text-xs flex items-baseline justify-between gap-2"
                    >
                      <button
                        class="bg-transparent border-none p-0 cursor-pointer text-xs text-[#b3a1d6] hover:underline text-left truncate"
                        :title="
                          need.group_name
                            ? `${need.group_name} / ${need.project_name}`
                            : need.project_name
                        "
                        @click="openProject(need.project_id)"
                      >
                        {{ need.project_name }}
                      </button>
                      <span
                        v-if="need.quantity + need.intermediate_quantity > 0"
                        class="text-text-secondary font-mono shrink-0"
                      >
                        &times;{{ need.quantity + need.intermediate_quantity }}
                      </span>
                    </div>
                    <div
                      v-if="need.intermediate_quantity > 0"
                      class="text-[0.65rem] text-text-dim"
                    >
                      crafted as an intermediate in this project
                    </div>
                    <div
                      v-for="kw in need.keyword_needs"
                      :key="kw.keyword"
                      class="text-[0.65rem] text-text-dim"
                    >
                      can fill "{{ kw.keyword }}" slot &times;{{ kw.quantity }}
                    </div>
                  </div>
                </div>
                <div
                  v-if="totalProjectNeed > 0 && ownershipInfo"
                  class="text-[0.65rem] flex justify-between px-2 py-0.5"
                >
                  <span class="text-text-muted"
                    >Own {{ ownershipInfo.total_count }} of
                    {{ totalProjectNeed }} needed</span
                  >
                  <span
                    class="font-mono font-bold"
                    :class="
                      ownershipInfo.total_count >= totalProjectNeed
                        ? 'text-value-positive'
                        : 'text-accent-red'
                    "
                  >
                    {{
                      ownershipInfo.total_count >= totalProjectNeed
                        ? "covered"
                        : `short ${totalProjectNeed - ownershipInfo.total_count}`
                    }}
                  </span>
                </div>
              </template>
            </div>
          </div>
        </div>

        <!-- ═══ RAW JSON (full width, below grid) ═══ -->
        <div
          v-if="settingsStore.settings.showRawJsonInDataBrowser"
          class="flex flex-col gap-1.5 flex-1 min-h-0 shrink-0"
        >
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5 shrink-0"
          >
            Raw JSON
          </div>
          <pre
            class="bg-surface-dark border border-surface-card p-3 text-[0.72rem] text-text-muted overflow-auto whitespace-pre m-0 leading-relaxed flex-1 min-h-0"
            >{{ JSON.stringify(selected, null, 2) }}</pre>
        </div>
      </template>
    </div>
  </PaneLayout>
</template>

<script setup lang="ts">
import PaneLayout from "../Shared/PaneLayout.vue";
import EnemyInline from "../Shared/Enemy/EnemyInline.vue";
import AreaInline from "../Shared/Area/AreaInline.vue";
import { ref, computed, watch, onMounted, nextTick } from "vue";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { useGameDataStore } from "../../stores/gameDataStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useMarketStore, type MarketValue } from "../../stores/marketStore";
import { useCraftingStore } from "../../stores/craftingStore";
import { useKeyboard } from "../../composables/useKeyboard";
import { useLatestRequest } from "../../composables/useLatestRequest";
import { useDataBrowserStore } from "../../stores/dataBrowserStore";
import { useEntityNavigation } from "../../composables/useEntityNavigation";
import { useViewNavigation } from "../../composables/useViewNavigation";
import type { ProjectItemNeed } from "../../types/crafting";
import {
  parseQuery,
  getTextQuery,
  getFilter,
  getNegatedFilters,
} from "../../utils/SearchParser";
import type { EntityNavigationTarget } from "../../composables/useEntityNavigation";
import type {
  ItemInfo,
  RecipeInfo,
  EntitySources,
  NpcFavorEntry,
  GardeningProductChain,
} from "../../types/gameData";
import SourcesPanel from "../Shared/SourcesPanel.vue";
import RecipeInline from "../Shared/Recipe/RecipeInline.vue";
import QuestInline from "../Shared/Quest/QuestInline.vue";
import SkillInline from "../Shared/Skill/SkillInline.vue";
import NpcInline from "../Shared/NPC/NpcInline.vue";
import ItemInline from "../Shared/Item/ItemInline.vue";

const props = defineProps<{
  navTarget?: EntityNavigationTarget | null;
}>();

const store = useGameDataStore();
const settingsStore = useSettingsStore();
const marketStore = useMarketStore();
const craftingStore = useCraftingStore();
const dataBrowserStore = useDataBrowserStore();
const { navigateToEntity } = useEntityNavigation();
const { navigateToView } = useViewNavigation();

const isFav = computed(() =>
  selected.value
    ? dataBrowserStore.isFavorite("item", selected.value.name)
    : false,
);

const query = ref("");
const results = ref<ItemInfo[]>([]);
const selected = ref<ItemInfo | null>(null);
const sources = ref<EntitySources | null>(null);
const sourcesLoading = ref(false);
const iconSrc = ref<string | null>(null);
const iconLoading = ref(false);
const {
  loading: searching,
  error: searchError,
  run: runSearch,
  invalidate: invalidateSearch,
} = useLatestRequest();
const selectedIndex = ref(0);
const recipesProducing = ref<RecipeInfo[]>([]);
const recipesUsing = ref<RecipeInfo[]>([]);
const npcsWantingItem = ref<NpcFavorEntry[]>([]);
const keywordRecipes = ref<RecipeInfo[]>([]);
const gardeningChain = ref<GardeningProductChain | null>(null);
const gardeningError = ref("");
const sourcesFetchError = ref("");
const recipesFetchError = ref("");
const npcsFetchError = ref("");
const keywordRecipesError = ref("");
let itemFetchGen = 0;
const listRef = ref<HTMLElement | null>(null);

interface ItemDropSource {
  enemy_name: string;
  zone: string | null;
  total_kills: number;
  times_dropped: number;
  total_quantity: number;
  drop_rate: number;
}
const dropSources = ref<ItemDropSource[]>([]);
const dropSourcesLoading = ref(false);
const dropSourcesError = ref("");

// Market value
const marketValue = ref<MarketValue | null>(null);
const editingMarket = ref(false);
const marketEditValue = ref("");
const marketInput = ref<HTMLInputElement | null>(null);

function startEditMarket() {
  marketEditValue.value = marketValue.value?.market_value?.toString() ?? "";
  editingMarket.value = true;
  nextTick(() => marketInput.value?.focus());
}

async function saveMarketValue() {
  if (!editingMarket.value || !selected.value) return;
  const item = selected.value;
  editingMarket.value = false;
  const val = parseInt(marketEditValue.value);
  if (isNaN(val) || val < 0) return;
  await marketStore.setValue(item.id, item.name, val);
  // The selection may have moved on while saving: only refresh the
  // display when it still shows the item that was saved.
  if (selected.value?.id === item.id) {
    marketValue.value = marketStore.valuesByItemId[item.id] ?? null;
  }
}

function cancelEditMarket() {
  editingMarket.value = false;
}

async function removeMarketValue() {
  if (!selected.value) return;
  const itemId = selected.value.id;
  await marketStore.deleteValue(itemId);
  // Switching items during the delete must not erase the new item's
  // displayed market value.
  if (selected.value?.id === itemId) marketValue.value = null;
}

// Ownership
interface ItemOwnershipLocation {
  location: string;
  count: number;
}
interface ItemOwnershipInfo {
  total_count: number;
  locations: ItemOwnershipLocation[];
}
const ownershipInfo = ref<ItemOwnershipInfo | null>(null);
const ownershipError = ref("");
let ownershipGen = 0;

// Friendly vault names + zones for ownership locations
const vaultZoneMap = ref(
  new Map<string, { label: string; area: string | null }>(),
);
const vaultZonesError = ref("");
const projectsLoadError = ref("");
let projectsMountGen = 0;

function vaultLabel(location: string): string {
  if (location === "Inventory") return "Inventory";
  const info = vaultZoneMap.value.get(location);
  if (info) return info.label;
  if (location.startsWith("*AccountStorage_")) {
    return `Account Storage (${location.replace("*AccountStorage_", "")})`;
  }
  return location;
}

function vaultArea(location: string): string | null {
  return vaultZoneMap.value.get(location)?.area ?? null;
}

// Crafting projects that need the selected item
const projectNeeds = ref<ProjectItemNeed[] | null>(null);
const projectNeedsLoading = ref(false);
const projectNeedsError = ref("");
let projectNeedsGen = 0;

const totalProjectNeed = computed(() =>
  (projectNeeds.value ?? []).reduce(
    (sum, n) => sum + n.quantity + n.intermediate_quantity,
    0,
  ),
);

async function openProject(projectId: number) {
  try {
    await craftingStore.loadProject(projectId);
  } catch (e) {
    console.warn("Failed to load project:", e);
  }
  navigateToView({ view: "crafting", subTab: "projects" });
  dataBrowserStore.close();
}

// Advanced filters
const showFilters = ref(false);
const filterSlot = ref("");
const filterKeyword = ref("");
const keywordQuery = ref("");
const keywordDropdownOpen = ref(false);
const allKeywords = ref<string[]>([]);
const filterLevelMin = ref<number | undefined>(undefined);
const filterLevelMax = ref<number | undefined>(undefined);
const equipSlots = ref<string[]>([]);

const filteredKeywords = computed(() => {
  const q = keywordQuery.value.toLowerCase();
  if (!q) return allKeywords.value.slice(0, 50);
  return allKeywords.value
    .filter((kw) => kw.toLowerCase().includes(q))
    .slice(0, 50);
});

function selectKeyword(kw: string) {
  filterKeyword.value = kw;
  keywordQuery.value = kw;
  keywordDropdownOpen.value = false;
}

function onKeywordBlur() {
  // Delay to allow mousedown on dropdown items
  setTimeout(() => {
    keywordDropdownOpen.value = false;
  }, 150);
}

const hasActiveFilters = computed(
  () =>
    filterSlot.value !== "" ||
    filterKeyword.value !== "" ||
    filterLevelMin.value != null ||
    filterLevelMax.value != null,
);

function clearFilters() {
  filterSlot.value = "";
  filterKeyword.value = "";
  keywordQuery.value = "";
  filterLevelMin.value = undefined;
  filterLevelMax.value = undefined;
}

onMounted(async () => {
  // Vault display names for the You Own panel
  store
    .getStorageVaultZones()
    .then((zones) => {
      const map = new Map<string, { label: string; area: string | null }>();
      for (const z of zones) {
        map.set(z.vault_key, {
          label: z.npc_friendly_name ?? z.vault_key,
          area: z.area_name,
        });
      }
      vaultZoneMap.value = map;
    })
    .catch((e) => {
      console.warn("Failed to load vault zones:", e);
      vaultZonesError.value = `Failed to load vault zones: ${
        e instanceof Error ? e.message : String(e)
      }`;
    });

  // Project list so the Needed For Projects panel knows whether any exist
  const mountGen = projectsMountGen;
  craftingStore.loadProjects().catch((e) => {
    console.warn("Failed to load projects:", e);
    // A selection made while this mount-time load was in flight supersedes
    // it (its needs fetch rebuilds the same index and clears on success);
    // a late rejection must not resurrect the banner over a good list.
    if (mountGen === projectsMountGen) {
      projectsLoadError.value = `Failed to load projects: ${
        e instanceof Error ? e.message : String(e)
      }`;
    }
  });

  try {
    const [slots, keywords] = await Promise.all([
      store.getEquipSlots(),
      store.getAllItemKeywords(),
    ]);
    equipSlots.value = slots;
    allKeywords.value = keywords;
  } catch (e) {
    console.warn("Failed to load filter data:", e);
  }
});

let debounceTimer: ReturnType<typeof setTimeout> | null = null;

// Parse structured filters from the query text
const parsedQuery = computed(() => parseQuery(query.value));

// Merge text-based filters with dropdown filters (dropdowns take priority)
const effectiveKeyword = computed(() => {
  if (filterKeyword.value) return filterKeyword.value;
  const f = getFilter(parsedQuery.value, "keyword");
  return f?.kind === "keyword" ? f.value : "";
});

const effectiveSlot = computed(() => {
  if (filterSlot.value) return filterSlot.value;
  const f = getFilter(parsedQuery.value, "slot");
  return f?.kind === "slot" ? f.value : "";
});

const effectiveLevelMin = computed(() => {
  if (filterLevelMin.value != null) return filterLevelMin.value;
  const f = getFilter(parsedQuery.value, "level");
  return f?.kind === "level" ? f.min : undefined;
});

const effectiveLevelMax = computed(() => {
  if (filterLevelMax.value != null) return filterLevelMax.value;
  const f = getFilter(parsedQuery.value, "level");
  return f?.kind === "level" ? f.max : undefined;
});

// The plain text portion of the query (without filter syntax)
const textQuery = computed(() => getTextQuery(parsedQuery.value));

// Negated keywords from query syntax (e.g. -keyword:NotObtainable)
const negatedKeywords = computed(() =>
  getNegatedFilters(parsedQuery.value, "keyword")
    .filter((f) => f.kind === "keyword")
    .map((f) => (f as { kind: "keyword"; value: string }).value),
);

watch(
  [query, filterSlot, filterKeyword, filterLevelMin, filterLevelMax],
  () => {
    if (debounceTimer) clearTimeout(debounceTimer);
    selectedIndex.value = 0;
    const q = query.value.trim();
    if (!q && !hasActiveFilters.value) {
      invalidateSearch();
      results.value = [];
      return;
    }
    // Invalidate any in-flight search now, not when the timer fires:
    // a late resolve inside the debounce window must not install.
    invalidateSearch({ clearLoading: false });
    debounceTimer = setTimeout(() => doSearch(), 250);
  },
);

useKeyboard({
  listNavigation: {
    items: results,
    selectedIndex,
    onConfirm: (idx) => {
      const item = results.value[idx];
      if (item) selectItem(item);
    },
    scrollContainerRef: listRef,
  },
});

function filterUnobtainable(items: ItemInfo[]): ItemInfo[] {
  if (settingsStore.settings.showUnobtainableItems) return items;
  return items.filter((i) => !i.keywords.includes("Lint_NotObtainable"));
}

function applyNegatedKeywords(items: ItemInfo[]): ItemInfo[] {
  if (negatedKeywords.value.length === 0) return items;
  return items.filter(
    (item) =>
      !negatedKeywords.value.some((nk) =>
        item.keywords.some((k) => k.toLowerCase() === nk),
      ),
  );
}

async function doSearch() {
  await runSearch(
    async (request) => {
      const q = textQuery.value;
      const kw = effectiveKeyword.value;
      const slot = effectiveSlot.value;
      const levelMin = effectiveLevelMin.value;
      const levelMax = effectiveLevelMax.value;

      let items: ItemInfo[];

      if (kw) {
        // Keyword filter: fetch all items with this keyword, then apply text + other filters client-side
        items = await store.getItemsByKeyword(kw);
        if (q) {
          const lower = q.toLowerCase();
          items = items.filter((i) => i.name.toLowerCase().includes(lower));
        }
        if (slot) {
          items = items.filter((i) =>
            i.equip_slot?.toLowerCase().includes(slot.toLowerCase()),
          );
        }
        if (levelMin != null) {
          items = items.filter(
            (i) =>
              i.crafting_target_level != null &&
              i.crafting_target_level >= levelMin,
          );
        }
        if (levelMax != null) {
          items = items.filter(
            (i) =>
              i.crafting_target_level != null &&
              i.crafting_target_level <= levelMax,
          );
        }
      } else {
        items = await store.searchItems(q, {
          equipSlot: slot || undefined,
          levelMin,
          levelMax,
        });
      }

      // A superseded (or cleared) search must not filter/install stale rows
      // against the current query.
      if (!request.isCurrent()) return;

      // Apply exact phrase matching from parsed query
      if (parsedQuery.value.exactPhrases.length > 0) {
        items = items.filter((item) => {
          const searchable = [
            item.name,
            item.description,
            item.food_desc,
            ...item.keywords,
            ...item.effect_descs,
          ]
            .filter(Boolean)
            .join(" ")
            .toLowerCase();
          return parsedQuery.value.exactPhrases.every((p) =>
            searchable.includes(p),
          );
        });
      }

      request.install(results, applyNegatedKeywords(filterUnobtainable(items)));
    },
    {
      logLabel: "Item search failed:",
      errorPrefix: "Search failed",
      // A failed search must not keep showing the previous query's rows
      // as this query's results.
      onError: () => {
        results.value = [];
      },
    },
  );
}

async function selectItem(item: ItemInfo) {
  selected.value = item;
  iconSrc.value = null;
  iconLoading.value = false;
  dataBrowserStore.addToHistory({
    type: "item",
    reference: item.name,
    label: item.name,
  });
  sources.value = null;
  recipesProducing.value = [];
  recipesUsing.value = [];
  npcsWantingItem.value = [];
  keywordRecipes.value = [];
  gardeningChain.value = null;
  dropSources.value = [];
  marketValue.value = null;
  editingMarket.value = false;
  ownershipInfo.value = null;
  ownershipError.value = "";
  ownershipGen++;
  projectNeeds.value = null;
  projectNeedsError.value = "";
  projectsLoadError.value = "";
  projectsMountGen++;

  // Load market value
  marketValue.value = marketStore.valuesByItemId[item.id] ?? null;

  // Load crafting-project needs (first call resolves all projects, then cached)
  const needsGen = ++projectNeedsGen;
  projectNeedsLoading.value = true;
  craftingStore
    .getProjectNeedsForItem(item)
    .then((needs) => {
      if (needsGen === projectNeedsGen) {
        projectNeeds.value = needs;
        // A resolved needs list proves the projects index loaded — clear
        // any earlier loadProjects failure so it cannot mask this panel.
        projectsLoadError.value = "";
      }
    })
    .catch((e) => {
      console.warn("Project needs fetch failed:", e);
      if (needsGen === projectNeedsGen) {
        projectNeedsError.value = `Failed to load project needs: ${
          e instanceof Error ? e.message : String(e)
        }`;
      }
    })
    .finally(() => {
      if (needsGen === projectNeedsGen) projectNeedsLoading.value = false;
    });

  // Load ownership info
  const charName = settingsStore.settings.activeCharacterName;
  const serverName = settingsStore.settings.activeServerName;
  if (charName && serverName) {
    const ownershipGenForFetch = ++ownershipGen;
    invoke<ItemOwnershipInfo>("get_item_ownership", {
      characterName: charName,
      serverName: serverName,
      itemName: item.name,
    })
      .then((info) => {
        if (ownershipGenForFetch === ownershipGen) ownershipInfo.value = info;
      })
      .catch((e) => {
        console.warn("Ownership fetch failed:", e);
        if (ownershipGenForFetch === ownershipGen) {
          ownershipError.value = `Failed to load ownership info: ${
            e instanceof Error ? e.message : String(e)
          }`;
        }
      });
  }

  // Load gardening product chain
  const fetchGen = ++itemFetchGen;
  gardeningError.value = "";
  sourcesFetchError.value = "";
  recipesFetchError.value = "";
  npcsFetchError.value = "";
  keywordRecipesError.value = "";
  store
    .getGardeningProductChain(item.id)
    .then((chain) => {
      if (fetchGen === itemFetchGen) gardeningChain.value = chain;
    })
    .catch((e) => {
      console.warn("Gardening chain fetch failed:", e);
      if (fetchGen === itemFetchGen) {
        gardeningError.value = `Failed to load gardening chain: ${
          e instanceof Error ? e.message : String(e)
        }`;
      }
    });

  // Load sources
  sourcesLoading.value = true;
  store
    .getItemSources(item.id)
    .then((s) => {
      if (fetchGen === itemFetchGen) sources.value = s;
    })
    .catch((e) => {
      console.warn("Sources fetch failed:", e);
      if (fetchGen === itemFetchGen) {
        sourcesFetchError.value = `Failed to load sources: ${
          e instanceof Error ? e.message : String(e)
        }`;
      }
    })
    .finally(() => {
      if (fetchGen === itemFetchGen) sourcesLoading.value = false;
    });

  // Load related recipes
  Promise.all([
    store.getRecipesForItem(item.id),
    store.getRecipesUsingItem(item.id),
  ])
    .then(([producing, using]) => {
      if (fetchGen !== itemFetchGen) return;
      recipesProducing.value = producing;
      recipesUsing.value = using;
    })
    .catch((e) => {
      console.warn("Recipe cross-ref fetch failed:", e);
      if (fetchGen === itemFetchGen) {
        recipesFetchError.value = `Failed to load related recipes: ${
          e instanceof Error ? e.message : String(e)
        }`;
      }
    });

  // Load NPCs wanting this item
  store
    .getNpcsWantingItem(item.id)
    .then((entries) => {
      if (fetchGen === itemFetchGen) npcsWantingItem.value = entries;
    })
    .catch((e) => {
      console.warn("NPC favor fetch failed:", e);
      if (fetchGen === itemFetchGen) {
        npcsFetchError.value = `Failed to load NPC favor entries: ${
          e instanceof Error ? e.message : String(e)
        }`;
      }
    });

  // Load kill-tracked drop sources
  dropSourcesLoading.value = true;
  dropSourcesError.value = "";
  invoke<ItemDropSource[]>("get_item_drop_sources", {
    itemName: item.name,
    internalName: item.internal_name,
    scope: "combined",
  })
    .then((sources) => {
      if (fetchGen === itemFetchGen) dropSources.value = sources;
    })
    .catch((e) => {
      console.warn("Drop source fetch failed:", e);
      if (fetchGen === itemFetchGen) {
        dropSourcesError.value = `Failed to load drop sources: ${
          e instanceof Error ? e.message : String(e)
        }`;
      }
    })
    .finally(() => {
      if (fetchGen === itemFetchGen) dropSourcesLoading.value = false;
    });

  // Load keyword-based recipe matches
  const nonLintKeywords = item.keywords.filter((kw) => !kw.startsWith("Lint_"));
  if (nonLintKeywords.length) {
    Promise.all(nonLintKeywords.map((kw) => store.getRecipesForKeyword(kw)))
      .then((results) => {
        // Deduplicate by recipe ID
        const seen = new Set<number>();
        const merged: RecipeInfo[] = [];
        for (const list of results) {
          for (const recipe of list) {
            if (!seen.has(recipe.id)) {
              seen.add(recipe.id);
              merged.push(recipe);
            }
          }
        }
        if (fetchGen === itemFetchGen) keywordRecipes.value = merged;
      })
      .catch((e) => {
        console.warn("Keyword recipe fetch failed:", e);
        if (fetchGen === itemFetchGen) {
          keywordRecipesError.value = `Failed to load keyword recipes: ${
            e instanceof Error ? e.message : String(e)
          }`;
        }
      });
  }

  if (item.icon_id) {
    iconLoading.value = true;
    try {
      const path = await store.getIconPath(item.icon_id);
      if (fetchGen === itemFetchGen) iconSrc.value = convertFileSrc(path);
    } catch (e) {
      console.warn("Icon fetch failed:", e);
    } finally {
      if (fetchGen === itemFetchGen) iconLoading.value = false;
    }
  }
}

function searchByKeyword(kw: string) {
  // Set the keyword via the dropdown filter (exact CDN casing) and clear any text query
  clearFilters();
  filterKeyword.value = kw;
  keywordQuery.value = kw;
  query.value = "";
  showFilters.value = true;
  // Full deselect (generation bumps + loading resets), not a bare
  // selected=null that leaves in-flight installs landing afterwards.
  clearSelection();
}

function clearSelection() {
  selected.value = null;
  iconSrc.value = null;
  iconLoading.value = false;
  sources.value = null;
  sourcesFetchError.value = "";
  sourcesLoading.value = false;
  recipesProducing.value = [];
  recipesUsing.value = [];
  recipesFetchError.value = "";
  npcsWantingItem.value = [];
  npcsFetchError.value = "";
  keywordRecipes.value = [];
  keywordRecipesError.value = "";
  gardeningChain.value = null;
  gardeningError.value = "";
  itemFetchGen++;
  dropSources.value = [];
  dropSourcesError.value = "";
  dropSourcesLoading.value = false;
  marketValue.value = null;
  editingMarket.value = false;
  ownershipInfo.value = null;
  ownershipError.value = "";
  ownershipGen++;
  projectNeedsGen++;
  projectNeeds.value = null;
  projectNeedsError.value = "";
  projectsLoadError.value = "";
  projectsMountGen++;
  projectNeedsLoading.value = false;
}

function dropRateColor(rate: number): string {
  if (rate >= 0.9) return "text-value-positive";
  if (rate >= 0.5) return "text-value-neutral-warm";
  if (rate >= 0.1) return "text-text-secondary";
  return "text-text-dim";
}

// Navigate to a specific item when navTarget changes
watch(
  () => props.navTarget,
  async (target) => {
    if (!target || target.type !== "item") return;
    const name = String(target.id);

    // If already selected, nothing to do
    if (selected.value?.name === name) return;
    const selectedAtStart = selected.value?.name ?? null;

    const item = await store.resolveItem(name);
    // A newer navigation (or a manual selection) superseded this one
    // while resolving: installing now would overwrite the newer intent.
    const current = props.navTarget;
    if (!current || current.type !== "item" || String(current.id) !== name)
      return;
    if ((selected.value?.name ?? null) !== selectedAtStart) return;
    if (item) {
      query.value = item.name;
      selectItem(item);
    }
  },
  { immediate: true },
);
</script>
