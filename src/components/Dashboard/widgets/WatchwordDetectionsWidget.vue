<template>
  <div class="flex flex-col h-full">
    <div v-if="alerts.length === 0" class="text-xs text-text-dim italic">
      No alerts yet this session. Matches appear here as watch rules fire.
    </div>

    <template v-else>
      <div class="flex flex-col gap-0.5 overflow-y-auto max-h-52 pr-1">
        <div
          v-for="alert in alerts"
          :key="alert.id"
          class="flex items-start gap-2 py-1 px-2 rounded text-xs hover:bg-surface-elevated/50 cursor-pointer"
          @click="goToAlert(alert.id)"
        >
          <span class="text-text-dim shrink-0">{{
            formatTs(alert.timestamp)
          }}</span>
          <span
            class="px-1.5 py-0.5 rounded text-[10px] font-bold uppercase tracking-wide bg-accent-gold/15 text-accent-gold border border-accent-gold/20 shrink-0 leading-none"
            >{{ alert.ruleName }}</span
          >
          <span class="text-text-primary truncate min-w-0">
            <span v-if="alert.sender" class="text-text-secondary"
              >{{ alert.sender }}:</span
            >
            <MessageWithItemLinks
              :message="alert.message"
              :item-links="itemLinksFor(alert.message)"
            />
          </span>
        </div>
      </div>

      <div
        class="mt-auto pt-2 border-t border-border-default text-xs text-text-muted"
      >
        {{ sessionAlertCount }} alert{{
          sessionAlertCount === 1 ? "" : "s"
        }}
        this session
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { computed } from "vue";
import { useWatchwordAlertStore } from "../../../stores/watchwordAlertStore";
import { formatAnyTimestamp } from "../../../composables/useTimestamp";
import {
  useViewNavigation,
  pendingWatchwordAlertId,
} from "../../../composables/useViewNavigation";
import { watchAlertItemLinks } from "../../../utils/watchAlerts";
import MessageWithItemLinks from "../../Chat/MessageWithItemLinks.vue";

const { navigateToView } = useViewNavigation();
const alertStore = useWatchwordAlertStore();

const alerts = computed(() => alertStore.recentAlerts.slice(0, 15));
const sessionAlertCount = computed(() => alertStore.sessionAlertCount);

function itemLinksFor(message: string) {
  return watchAlertItemLinks(message);
}

function goToAlert(id: number) {
  pendingWatchwordAlertId.value = id;
  navigateToView({ view: "chat", subTab: "watchwords" });
}

function formatTs(ts: string): string {
  return formatAnyTimestamp(ts);
}
</script>
