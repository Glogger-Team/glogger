<template>
  <div class="h-full flex flex-col overflow-hidden">
    <!-- Startup phases -->
    <StartupSplash v-if="startup.phase === 'splash'" />

    <StartupLayout
      v-else-if="startup.isSetupWizard"
      :current-step="startup.setupStepIndex"
    >
      <SetupPathStep v-if="startup.phase === 'setup-path'" />
      <SetupWatchersStep v-else-if="startup.phase === 'setup-watchers'" />
      <SetupCharacterStep v-else-if="startup.phase === 'setup-character'" />
    </StartupLayout>

    <CharacterSelect v-else-if="startup.phase === 'select-character'" />

    <StartupProgress
      v-else-if="startup.phase === 'loading'"
      :tasks="startup.startupTasks"
      :error-message="startup.error"
    />

    <!-- Main app -->
    <template v-else-if="startup.phase === 'ready'">
      <div class="flex-1 flex flex-col min-h-0 overflow-hidden">
        <MenuBar
          ref="menuBarRef"
          :currentView="currentView"
          :helpOpen="showHelp"
          @navigate="navigateToView"
          @update:sub-tab="onSubTabChange"
          @toggleHelp="showHelp = !showHelp"
        />

        <div
          class="flex-1 flex flex-col p-4 min-h-0 transition-[padding] duration-250 ease-out"
          :style="{ paddingTop: `${menuHeight}px` }"
        >
          <!-- Inside the menu-padded content: the fixed opaque MenuBar would
               cover an in-flow banner placed before it. -->
          <div
            v-if="settingsSaveErrors.length"
            class="mb-2 text-[11px] text-amber-400"
            role="alert"
          >
            <div v-for="message in settingsSaveErrors" :key="message">
              {{ message }}
            </div>
          </div>
          <div class="flex-1 min-h-0">
            <div
              v-if="visited.has('dashboard')"
              v-show="currentView === 'dashboard'"
              class="h-full"
            >
              <DashboardView />
            </div>
            <div
              v-if="visited.has('character')"
              v-show="currentView === 'character'"
              class="h-full"
            >
              <CharacterView :active-tab="activeSubTab" />
            </div>
            <div
              v-if="visited.has('combat')"
              v-show="currentView === 'combat'"
              class="h-full"
            >
              <CombatView :active="currentView === 'combat'" />
            </div>
            <div
              v-if="visited.has('inventory')"
              v-show="currentView === 'inventory'"
              class="h-full"
            >
              <InventoryWrapper :active-tab="activeSubTab" />
            </div>
            <div
              v-if="visited.has('crafting')"
              v-show="currentView === 'crafting'"
              class="h-full"
            >
              <CraftingView
                :active-tab="activeSubTab"
                :active="currentView === 'crafting'"
              />
            </div>
            <div
              v-if="visited.has('economics')"
              v-show="currentView === 'economics'"
              class="h-full"
            >
              <EconomicsView
                :active-tab="activeSubTab"
                :active="currentView === 'economics'"
              />
            </div>
            <div
              v-if="visited.has('chat')"
              v-show="currentView === 'chat'"
              class="h-full"
            >
              <ChatView :active-tab="activeSubTab" />
            </div>
            <!-- Data browser is now an overlay, not a view -->
            <div
              v-if="visited.has('search')"
              v-show="currentView === 'search'"
              class="h-full"
            >
              <SearchView @navigate="handleSearchNavigate" />
            </div>
            <div
              v-if="visited.has('settings')"
              v-show="currentView === 'settings'"
              class="h-full"
            >
              <Settings />
            </div>
          </div>
        </div>
      </div>

      <!-- Reference Shelf -->
      <ReferenceShelf />

      <!-- Bottom bar -->
      <div
        class="shrink-0 h-6 bg-surface-base border-t border-border-default flex items-center justify-between px-3"
      >
        <span class="text-text-dim text-[10px]"
          >Glogger by Zenith of Dreva -- fork maintained by TwinkleofToes, built
          on the oddio fork -- Some portions copyright 2026 Elder Game,
          LLC.</span
        >
        <div
          v-if="updateStore.updateAvailable && !updateStore.dismissed"
          class="flex items-center gap-1.5 text-[10px]"
        >
          <template v-if="updateStore.installing">
            <span class="text-accent-blue">
              Updating... {{ updateStore.downloadProgress }}%
            </span>
          </template>
          <template v-else>
            <button
              class="flex items-center gap-1.5 text-accent-blue hover:text-accent-blue-bright transition-colors cursor-pointer"
              @click="updateStore.downloadAndInstall()"
            >
              <span
                class="inline-block w-1.5 h-1.5 rounded-full bg-accent-blue animate-pulse"
              />
              Update to v{{ updateStore.latestVersion }}
            </button>
            <button
              class="text-text-dim hover:text-text-default transition-colors cursor-pointer"
              title="Dismiss"
              @click="updateStore.dismiss()"
            >
              &#10005;
            </button>
          </template>
          <span v-if="updateStore.installError" class="text-accent-red">{{
            updateStore.installError
          }}</span>
        </div>
      </div>

      <DataBrowserOverlay ref="dataBrowserOverlayRef" />
      <HelpOverlay
        :show="showHelp"
        @update:show="showHelp = $event"
        @navigate="
          showHelp = false;
          navigateToView($event as AppView);
        "
      />
      <ToastContainer />
      <CdnUpdateModal
        :show="gameDataStore.cdnUpdateAvailable && !gameDataStore.cdnDismissed"
        :current-version="gameDataStore.cdnCurrentVersion"
        :remote-version="gameDataStore.cdnRemoteVersion"
        :restarting="cdnRestarting"
        @dismiss="gameDataStore.dismissCdnUpdate()"
        @restart="handleCdnRestart"
      />
      <QuickSearchOverlay
        :show="showQuickSearch"
        @update:show="showQuickSearch = $event"
        @navigate="handleSearchNavigate"
      />
    </template>
  </div>
</template>

<script setup lang="ts">
import {
  ref,
  reactive,
  computed,
  watch,
  onMounted,
  onBeforeUnmount,
} from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useStartupStore } from "./stores/startupStore";
import { useUpdateStore } from "./stores/updateStore";
import { useGameDataStore } from "./stores/gameDataStore";
import { relaunch } from "@tauri-apps/plugin-process";
import { provideEntityNavigation } from "./composables/useEntityNavigation";
import {
  useDataBrowserStore,
  entityTypeToTab,
} from "./stores/dataBrowserStore";
import {
  provideViewNavigation,
  pendingSkillSelection,
} from "./composables/useViewNavigation";
import MenuBar, { type AppView } from "./components/MenuBar.vue";
import DashboardView from "./components/Dashboard/DashboardView.vue";
import CharacterView from "./components/Character/CharacterView.vue";
import InventoryWrapper from "./components/Inventory/InventoryWrapper.vue";
import CraftingView from "./components/Crafting/CraftingView.vue";
import EconomicsView from "./components/Economics/EconomicsView.vue";
import ChatView from "./components/Chat/ChatView.vue";
import CombatView from "./components/Combat/CombatView.vue";
import DataBrowserOverlay from "./components/DataBrowser/DataBrowserOverlay.vue";
import SearchView from "./components/Search/SearchView.vue";
import HelpOverlay from "./components/Help/HelpOverlay.vue";
import Settings from "./components/Settings.vue";
import StartupSplash from "./components/Startup/StartupSplash.vue";
import StartupLayout from "./components/Startup/StartupLayout.vue";
import StartupProgress from "./components/Startup/StartupProgress.vue";
import SetupPathStep from "./components/Startup/SetupPathStep.vue";
import SetupWatchersStep from "./components/Startup/SetupWatchersStep.vue";
import SetupCharacterStep from "./components/Startup/SetupCharacterStep.vue";
import CharacterSelect from "./components/Startup/CharacterSelect.vue";
import ToastContainer from "./components/Shared/ToastContainer.vue";
import QuickSearchOverlay from "./components/Search/QuickSearchOverlay.vue";
import ReferenceShelf from "./components/Shared/ReferenceShelf/ReferenceShelf.vue";
import CdnUpdateModal from "./components/Shared/CdnUpdateModal.vue";
import { useToast } from "./composables/useToast";
import { useViewPrefs } from "./composables/useViewPrefs";
import { useSettingsStore } from "./stores/settingsStore";
import type { SearchResult } from "./composables/unifiedSearchLogic";

const toast = useToast();
const settingsStore = useSettingsStore();
const settingsSaveErrors = computed(() => [
  ...new Set(Object.values(settingsStore.saveErrors)),
]);
const startup = useStartupStore();
const updateStore = useUpdateStore();
const gameDataStore = useGameDataStore();
const dataBrowserStore = useDataBrowserStore();
const dataBrowserOverlayRef = ref<InstanceType<
  typeof DataBrowserOverlay
> | null>(null);

const cdnRestarting = ref(false);

async function handleCdnRestart() {
  cdnRestarting.value = true;
  try {
    await gameDataStore.forceRefreshCdn();
    await relaunch();
  } catch (e: any) {
    cdnRestarting.value = false;
    toast.error(`CDN update failed: ${e}`);
  }
}

const { prefs: appPrefs, update: updateAppPrefs } = useViewPrefs("app", {
  currentView: "dashboard" as string,
});
const APP_VIEWS: AppView[] = [
  "dashboard",
  "character",
  "combat",
  "inventory",
  "crafting",
  "economics",
  "chat",
  "search",
  "settings",
];

function validView(value: unknown): AppView {
  return APP_VIEWS.includes(value as AppView)
    ? (value as AppView)
    : "dashboard";
}

const currentView = ref<AppView>(validView(appPrefs.value.currentView));
const visited = reactive(new Set<AppView>([currentView.value]));

// useViewPrefs re-seeds "app" prefs after settings load; mirror that into the
// plain view refs so the restored currentView (and its visited card) is shown.
watch(
  () => appPrefs.value.currentView,
  (restored) => {
    const view = validView(restored);
    if (view === currentView.value) return;
    currentView.value = view;
    visited.add(view);
  },
);

const menuBarRef = ref<InstanceType<typeof MenuBar> | null>(null);
const activeSubTab = ref("");

// The menu bar is fixed and wraps on narrow windows, so its height is
// measured (rows + animated sub-tab flyout) and the content pane is offset by
// it instead of a fixed pt-20/pt-28.
const menuHeight = ref(80);
let menuObserver: ResizeObserver | null = null;
watch(menuBarRef, (bar) => {
  menuObserver?.disconnect();
  menuObserver = null;
  if (!bar) return;
  const el = bar.$el as HTMLElement;
  menuObserver = new ResizeObserver(() => {
    menuHeight.value = el.offsetHeight;
  });
  menuObserver.observe(el);
  menuHeight.value = el.offsetHeight;
});

const showQuickSearch = ref(false);
const showHelp = ref(false);

function onSubTabChange(tab: string) {
  activeSubTab.value = tab;
}

// Global Ctrl+F / Ctrl+K to open quick search
function handleGlobalKeydown(event: KeyboardEvent) {
  if (
    (event.ctrlKey || event.metaKey) &&
    (event.key === "f" || event.key === "k")
  ) {
    event.preventDefault();
    showQuickSearch.value = true;
  }
}
onMounted(() => {
  window.addEventListener("keydown", handleGlobalKeydown);
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", handleGlobalKeydown);
  menuObserver?.disconnect();
});

function handleSearchNavigate(result: SearchResult) {
  // If the result has an entity type, open the data browser overlay
  if (result.navigation.entityType && result.navigation.entityId) {
    dataBrowserOverlayRef.value?.navigateToEntity({
      type: result.navigation.entityType as any,
      id: result.navigation.entityId,
    });
    dataBrowserStore.open(entityTypeToTab[result.navigation.entityType]);
    return;
  }

  // Otherwise navigate to the view + sub-tab. Resolve through MenuBar's
  // `resolveSubTab` so a stale/invalid id (e.g. pre-rename pref) falls back
  // to the view's first tab instead of rendering a blank pane.
  navigateToView(result.navigation.view);
  if (result.navigation.subTab && menuBarRef.value) {
    const resolved = menuBarRef.value.resolveSubTab(
      result.navigation.view,
      result.navigation.subTab,
    );
    menuBarRef.value.activeSubTabs[result.navigation.view] = resolved;
    activeSubTab.value = resolved;
  }
  if (result.navigation.view === "character" && result.navigation.skillName) {
    pendingSkillSelection.value = result.navigation.skillName;
  }
}

provideViewNavigation((target) => {
  const view = target.view as AppView;
  visited.add(view);
  currentView.value = view;
  if (target.subTab && menuBarRef.value) {
    const resolved = menuBarRef.value.resolveSubTab(view, target.subTab);
    menuBarRef.value.activeSubTabs[view] = resolved;
    activeSubTab.value = resolved;
  }
});

provideEntityNavigation((target) => {
  dataBrowserOverlayRef.value?.navigateToEntity(target);
  const tab = entityTypeToTab[target.type];
  if (tab) dataBrowserStore.open(tab);
});

let unlistenDevToast: UnlistenFn | null = null;

onMounted(async () => {
  try {
    await startup.initialize();
  } catch (e) {
    // A startup throw must still land on the loading view with an error,
    // never a silent splash (the settings-failure shape).
    console.error("Startup failed:", e);
    startup.error = `Startup failed: ${e instanceof Error ? e.message : String(e)}`;
    startup.phase = "loading";
  }
  updateStore.startPolling();

  // Listen for toast events from the dev panel window
  unlistenDevToast = await listen<{ type: string; message: string }>(
    "dev-toast",
    (event) => {
      const { type, message } = event.payload;
      if (type === "success") toast.success(message);
      else if (type === "warning") toast.warn(message);
      else if (type === "error") toast.error(message);
      else toast.info(message);
    },
  );
});

onBeforeUnmount(() => {
  unlistenDevToast?.();
});

function navigateToView(view: AppView) {
  visited.add(view);
  currentView.value = view;
  updateAppPrefs({ currentView: view });
}
</script>
