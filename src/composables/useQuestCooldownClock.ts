import { ref, type Ref } from "vue";

/** Shared 60-second tick for quest cooldown countdowns.
 *
 * Module-scope with globalThis guards so QuestsScreen and QuestDetailPanel
 * share one interval and HMR re-execution cannot stack timers. */
const clockGlobal = globalThis as typeof globalThis & {
  __gloggerQuestCooldownNow?: Ref<number>;
  __gloggerQuestCooldownTick?: number;
};
const questCooldownNow =
  clockGlobal.__gloggerQuestCooldownNow ??
  (clockGlobal.__gloggerQuestCooldownNow = ref(Date.now()));
if (!clockGlobal.__gloggerQuestCooldownTick) {
  clockGlobal.__gloggerQuestCooldownTick = window.setInterval(() => {
    questCooldownNow.value = Date.now();
  }, 60_000);
}

export function useQuestCooldownNow(): Ref<number> {
  return questCooldownNow;
}
