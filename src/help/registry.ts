import { dashboardHelp } from "./dashboard";
import type { ScreenHelp } from "./types";

// Keys match PaneLayout's helpKey prop. Sub-tab screens use "screen.tab" keys
// so each tab can later register its own content without changing the lookup.
const HELP_CONTENT: Record<string, ScreenHelp> = {
  dashboard: dashboardHelp,
};

export function getScreenHelp(helpKey?: string | null): ScreenHelp | null {
  if (!helpKey) return null;
  return HELP_CONTENT[helpKey] ?? null;
}
