// Window arrangement: sidebar and Stage Crew notes panel. Saved on this device
// (localStorage), so each computer or iPad keeps its own arrangement.

export type Dock = 'right' | 'left' | 'bottom' | 'top';

export interface Layout {
  sidebarCollapsed: boolean;
  sidebarWidth: number;
  notesVisible: boolean;
  notesDock: Dock;
  /** Share of the window the notes panel takes: width (left/right) or height (top/bottom). */
  notesFraction: number;
  /** Inside the notes panel: share taken by "Now" (current + next) vs "All notes". */
  notesInnerSplit: number;
  /** Stage view: share taken by "Now" vs "Up next". */
  stageSplit: number;
  /** Device-list groups folded shut. */
  collapsedGroups: string[];
}

export const DEFAULT_LAYOUT: Layout = {
  sidebarCollapsed: false,
  sidebarWidth: 260,
  notesVisible: true,
  notesDock: 'right',
  notesFraction: 0.3,
  notesInnerSplit: 0.45,
  stageSplit: 0.6,
  collapsedGroups: [],
};

/** Default notes share when docked above or below the cues. */
export const DEFAULT_WIDE_FRACTION = 0.35;

const KEY = 'cueview.layout';

function load(): Layout {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? '{}');
    delete saved.notesSize; // older versions stored pixels
    return { ...DEFAULT_LAYOUT, ...saved };
  } catch {
    return { ...DEFAULT_LAYOUT };
  }
}

export const layout = $state<Layout>(load());

export function saveLayout() {
  localStorage.setItem(KEY, JSON.stringify(layout));
}

export function dockNotes(dock: Dock) {
  if (layout.notesDock === dock) return;
  // Switching between side and top/bottom: start from a size that suits it.
  const wasSide = layout.notesDock === 'left' || layout.notesDock === 'right';
  const isSide = dock === 'left' || dock === 'right';
  if (wasSide !== isSide) layout.notesFraction = isSide ? DEFAULT_LAYOUT.notesFraction : DEFAULT_WIDE_FRACTION;
  layout.notesDock = dock;
  layout.notesVisible = true;
}
