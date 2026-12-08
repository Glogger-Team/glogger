/** One keyboard shortcut shown in a screen's help panel. */
export interface HelpShortcut {
  /** Display form, e.g. "Ctrl+K". */
  keys: string;
  description: string;
}

export interface HelpSection {
  heading: string;
  /** Plain text; the panel handles wrapping and spacing. */
  body: string;
  tips?: string[];
}

export interface ScreenHelp {
  title: string;
  /** One-sentence purpose of the screen. */
  summary: string;
  sections: HelpSection[];
  shortcuts?: HelpShortcut[];
}
