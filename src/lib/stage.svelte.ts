// Stage view board: panels crew arrange for themselves. Each panel shows one
// device in one way, and sits on a COLS x ROWS grid (positions in grid units,
// so the board scales with the window). Saved on this device only.
import type { Device } from './types';

export type PanelKind = 'crew' | 'cues' | 'notes';

export const PANEL_KINDS: { kind: PanelKind; label: string; hint: string }[] = [
  { kind: 'crew', label: 'Now & next', hint: 'Running cues with time left, the current note, the cue on standby and the next note' },
  { kind: 'cues', label: 'Cue list', hint: 'The cue list, following the cue on standby' },
  { kind: 'notes', label: 'Notes', hint: 'All Stage Crew notes for the show, current one highlighted' },
];

export interface Panel {
  id: string;
  deviceId: string;
  kind: PanelKind;
  x: number;
  y: number;
  w: number;
  h: number;
  /** Crew panels: share taken by "Now" vs "Up next". */
  split: number;
}

export const COLS = 24;
export const ROWS = 24;
export const MIN_W = 4;
export const MIN_H = 4;

const KEY = 'cueview.stageBoard';

function load(): Panel[] | null {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    return Array.isArray(saved?.panels) ? saved.panels : null;
  } catch {
    return null;
  }
}

/** `panels` is null until the crew member arranges something; until then a default layout is shown. */
export const board = $state<{ panels: Panel[] | null; arranging: boolean }>({ panels: load(), arranging: false });

export function saveBoard() {
  localStorage.setItem(KEY, JSON.stringify({ panels: board.panels }));
}

const newId = () => Math.random().toString(36).slice(2, 10);

/** One "Now & next" panel per device, side by side, full height. */
export function defaultPanels(devices: Device[]): Panel[] {
  const n = Math.max(1, devices.length);
  const w = Math.max(MIN_W, Math.floor(COLS / n));
  return devices.slice(0, Math.floor(COLS / MIN_W)).map((d, i) => ({
    id: `auto-${d.config.id}`, // stable, so panels aren't redrawn when devices update
    deviceId: d.config.id,
    kind: 'crew',
    x: i * w,
    y: 0,
    w: i === n - 1 ? COLS - i * w : w,
    h: ROWS,
    split: 0.6,
  }));
}

const overlaps = (a: { x: number; y: number; w: number; h: number }, b: Panel) =>
  a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

/** First free spot for a w x h panel, scanning rows top to bottom; top-left if the board is full. */
function findSpot(panels: Panel[], w: number, h: number) {
  for (let y = 0; y + h <= ROWS; y++)
    for (let x = 0; x + w <= COLS; x++) if (!panels.some((p) => overlaps({ x, y, w, h }, p))) return { x, y };
  return { x: 0, y: 0 };
}

/** Start arranging from what is on screen (the default layout if nothing is saved yet). */
export function ensurePanels(devices: Device[]): Panel[] {
  if (!board.panels) board.panels = defaultPanels(devices);
  return board.panels;
}

export function addPanel(devices: Device[], deviceId: string, kind: PanelKind) {
  const panels = ensurePanels(devices);
  // Try a generous size first, then smaller ones, so it lands in free space.
  for (const [w, h] of [[12, 12], [8, 8], [MIN_W, MIN_H]] as const) {
    const spot = findSpot(panels, w, h);
    if (!panels.some((p) => overlaps({ ...spot, w, h }, p)) || (w === MIN_W && h === MIN_H)) {
      panels.push({ id: newId(), deviceId, kind, ...spot, w, h, split: 0.6 });
      return;
    }
  }
}

export function removePanel(id: string) {
  if (!board.panels) return;
  const i = board.panels.findIndex((p) => p.id === id);
  if (i >= 0) board.panels.splice(i, 1);
}

/** Drop the saved arrangement and go back to one panel per device. */
export function resetBoard() {
  board.panels = null;
}

/** Bring a panel to the front (later panels draw on top). */
export function raise(id: string) {
  if (!board.panels) return;
  const i = board.panels.findIndex((p) => p.id === id);
  if (i >= 0 && i < board.panels.length - 1) board.panels.push(...board.panels.splice(i, 1));
}
