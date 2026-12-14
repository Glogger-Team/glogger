import type { ScreenHelp } from "./types";

export const dashboardHelp: ScreenHelp = {
  title: "Dashboard",
  summary:
    "A live overview of your character, with cards you can rearrange and resize.",
  sections: [
    {
      heading: "Getting started",
      body: "Each card summarizes one part of the game glogger is tracking. Cards refresh automatically as new log entries arrive; nothing needs to be reloaded by hand.",
    },
    {
      heading: "Arranging cards",
      body: "Drag a card by its title bar to change the order. Drag the slim handle on its right edge to make it wider, or double-click that handle to restore its default width.",
      tips: [
        "Use the Widgets pane on the right to show or hide individual cards.",
        "The gear icon on a card opens options for that widget.",
      ],
    },
    {
      heading: "Keeping your layout",
      body: "Card order, widths, and hidden widgets are saved between sessions.",
    },
  ],
  shortcuts: [
    { keys: "F1", description: "Open or close this help panel." },
    { keys: "Esc", description: "Close this help panel." },
  ],
};
