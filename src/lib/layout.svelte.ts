// Window arrangement: sidebar and stagehand-notes panel. Saved on this device
// (localStorage), so each computer or iPad keeps its own arrangement.

export type Dock = 'right' | 'left' | 'bottom' | 'top';

export interface Layout {
  sidebarCollapsed: boolean;
  sidebarWidth: number;
  notesVisible: boolean;
  notesDock: Dock;
  /** Width (left/right) or height (top/bottom) of the notes panel, in px. */
  notesSize: number;
}

export const DEFAULT_LAYOUT: Layout = {
  sidebarCollapsed: false,
  sidebarWidth: 260,
  notesVisible: true,
  notesDock: 'right',
  notesSize: 340,
};

const KEY = 'cueview.layout';

function load(): Layout {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? '{}');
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
  if (wasSide !== isSide) layout.notesSize = isSide ? DEFAULT_LAYOUT.notesSize : 260;
  layout.notesDock = dock;
  layout.notesVisible = true;
}
