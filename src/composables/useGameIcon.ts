import { ref } from "vue";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useGameDataStore } from "../stores/gameDataStore";

export function useGameIcon() {
  const store = useGameDataStore();
  const iconSrc = ref<string | null>(null);
  const iconLoading = ref(false);
  let loadedIconId: number | null = null;
  let loadGen = 0;

  async function loadIcon(iconId: number | null | undefined) {
    if (iconId == null) {
      // Invalidate any in-flight load and clear the display.
      loadGen++;
      loadedIconId = null;
      iconSrc.value = null;
      iconLoading.value = false;
      return;
    }
    if (iconId === loadedIconId) return;
    const gen = ++loadGen;
    loadedIconId = iconId;

    iconLoading.value = true;
    try {
      const path = await store.getIconPath(iconId);
      if (gen === loadGen) iconSrc.value = convertFileSrc(path);
    } catch (e) {
      console.warn(`Icon load failed for id ${iconId}:`, e);
      if (gen === loadGen) iconSrc.value = null;
    } finally {
      if (gen === loadGen) iconLoading.value = false;
    }
  }

  return { iconSrc, iconLoading, loadIcon };
}
