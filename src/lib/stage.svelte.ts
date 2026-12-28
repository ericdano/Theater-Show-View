// Stage view board: panels crew arrange for themselves. Device panels show
// cues only; Deck Crew notes from every device are gathered in the notes
// panel; camera panels show live video. Panels sit on a COLS x ROWS grid (positions in grid units,
// so the board scales with the window). Saved on this device; a board can
// also be saved on the server by name, for TV screens (see `boardLayout`).
import type { Device } from './types';
import { look, parseLook, type Look } from './stageLook.svelte';

/** 'notes' (one device's notes) is no longer offered; saved ones become 'crewnotes'. */
export type PanelKind = 'crew' | 'cues' | 'crewnotes' | 'notes' | 'camera' | 'script' | 'listen' | 'talk';

export const PANEL_KINDS: { kind: PanelKind; label: string; hint: string; allDevices?: boolean; camera?: boolean; script?: boolean; audio?: boolean; talk?: boolean }[] = [
  { kind: 'crew', label: 'Now & next', hint: 'What is running with time left, the cue on standby and the cues after it' },
  { kind: 'cues', label: 'Cue list', hint: 'The cue list, following the cue on standby' },
  {
    kind: 'crewnotes',
    label: 'Deck Crew notes',
    hint: 'Deck Crew notes from every device in one place: the note in effect and the next one',
    allDevices: true,
  },
  { kind: 'camera', label: 'Camera', hint: 'Live video from a camera', camera: true },
  { kind: 'script', label: 'Script', hint: 'The script, following the show', script: true },
  { kind: 'listen', label: 'Listen', hint: 'Sound from an audio source, such as the booth feed', audio: true },
  { kind: 'talk', label: 'Talk', hint: 'Who is on each talk channel, lit while they talk, with a button to hold to talk', talk: true },
];

/** Panel kinds that aren't tied to one device. */
export const coversDevices = (k: PanelKind) => PANEL_KINDS.some((o) => o.kind === k && o.allDevices);
/** Camera panels show a camera instead of a device. */
export const isCamera = (k: PanelKind) => k === 'camera';
/** Script panels show the show's script, scrolled to the last cue that fired. */
export const isScript = (k: PanelKind) => k === 'script';
/** Listen panels play an audio source. */
export const isListen = (k: PanelKind) => k === 'listen';
/** Talk panels show the intercom. */
export const isTalk = (k: PanelKind) => k === 'talk';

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
  /** Stacking order; higher draws on top. */
  z?: number;
  /** Crew notes panels: devices shown; absent = every device, including ones added later. */
  include?: string[];
  /** Crew notes panels: leave out the script's Deck Crew cues. */
  hideCrewCues?: boolean;
  /** Crew notes panels: the Deck Crews shown (letters); absent = every crew. */
  crews?: string[];
  /** Crew notes panels: 'now' = current and next note per device; 'all' = every note. */
  notesMode?: 'now' | 'all';
  /** "Now & next" panels: how many cues to list under Up next, the standby cue included. */
  upcoming?: number;
  /** Phone (stacked) layout: panel height in % of the screen height, set by dragging its bottom edge. */
  stackH?: number;
  /** Camera panels: the camera shown. */
  cameraId?: string;
  /** Listen panels: the audio source played. */
  audioId?: string;
}

export const DEFAULT_UPCOMING = 5;

export const COLS = 24;
export const ROWS = 24;
export const MIN_W = 4;
export const MIN_H = 4;

const KEY = 'cueview.stageBoard';

interface Saved {
  panels: Panel[] | null;
  /** The crew removed the notes panel on purpose: don't add it back. */
  notesRemoved?: boolean;
  /** Devices the arrangement already accounts for. Any other device gets a panel automatically. */
  known: string[];
  /** The server board this arrangement was opened from, to save changes back to it. */
  from?: string;
}

function load(): Saved {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    let panels: Panel[] | null = Array.isArray(saved?.panels) ? saved.panels : null;
    if (panels) {
      // One device's "Notes" panels became the single all-devices notes panel.
      let converted = panels.some((p) => p.kind === 'crewnotes');
      panels = panels.flatMap((p) => {
        if (p.kind !== 'notes') return [p];
        if (converted) return [];
        converted = true;
        return [{ ...p, kind: 'crewnotes' as const, deviceId: '' }];
      });
    }
    const known: string[] = Array.isArray(saved?.known) ? saved.known : (panels ?? []).map((p) => p.deviceId);
    const from = typeof saved?.from === 'string' ? saved.from : undefined;
    return { panels, known, notesRemoved: !!saved?.notesRemoved, from };
  } catch {
    return { panels: null, known: [] };
  }
}

/**
 * `panels` is null until the crew member arranges something; until then one
 * panel per device is shown. Once arranged, devices added later still get a
 * panel (see `includeNewDevices`); only devices whose panels were removed on
 * purpose stay off the board.
 */
export const board = $state<Saved & { arranging: boolean }>({ ...load(), arranging: false });

export function saveBoard() {
  localStorage.setItem(KEY, JSON.stringify({ panels: board.panels, known: board.known, notesRemoved: board.notesRemoved, from: board.from }));
}

/** A board as saved on the server for TV screens: the arrangement, with its colours and text size. */
export interface BoardLayout {
  panels: Panel[];
  known: string[];
  notesRemoved?: boolean;
  look: Look;
}

/** This board (the default layout if nothing is arranged yet), to save on the server. */
export function boardLayout(devices: Device[]): BoardLayout {
  const panels = $state.snapshot(board.panels) ?? defaultPanels(devices);
  const known = board.panels ? [...board.known] : devices.map((d) => d.config.id);
  // Phone heights don't apply to a TV.
  return { panels: panels.map(({ stackH: _, ...p }) => p), known, notesRemoved: board.notesRemoved, look: $state.snapshot(look) };
}

/** A saved board's arrangement, or null if it isn't one. */
export function parseBoardLayout(v: unknown): (Omit<BoardLayout, 'look'> & { look: Look }) | null {
  const o = v as Partial<BoardLayout> | null;
  if (!o || !Array.isArray(o.panels)) return null;
  const panels = o.panels.filter(
    (p): p is Panel => !!p && typeof p.id === 'string' && [p.x, p.y, p.w, p.h].every((n) => typeof n === 'number'),
  );
  return { panels, known: Array.isArray(o.known) ? o.known : [], notesRemoved: !!o.notesRemoved, look: parseLook(o.look) };
}

/** The same JSON whatever the key order (the server stores keys sorted). */
function canonical(v: unknown): string {
  return JSON.stringify(v, (_, x) =>
    x && typeof x === 'object' && !Array.isArray(x)
      ? Object.fromEntries(Object.keys(x).sort().map((k) => [k, (x as Record<string, unknown>)[k]]))
      : x,
  );
}

/** Two boards a TV would show the same way (panels, colours and text size). */
export function sameLayout(a: unknown, b: unknown): boolean {
  const pa = parseBoardLayout(a);
  const pb = parseBoardLayout(b);
  return !!pa && !!pb && canonical(pa) === canonical(pb);
}

/** Show a saved board's arrangement (its colours: see `useLook`). */
export function useBoardLayout(l: Omit<BoardLayout, 'look'>, from?: string) {
  // A snapshot: the layout may be reactive state (the server's list of boards).
  board.panels = $state.snapshot(l.panels);
  board.known = [...l.known];
  board.notesRemoved = l.notesRemoved;
  board.from = from;
}

/**
 * Boards arranged before notes moved to their own panel get one, placed in
 * free space (or across the bottom), unless the crew removed it on purpose.
 */
export function ensureNotesPanel(devices: Device[]) {
  if (!board.panels || board.notesRemoved || board.panels.some((p) => coversDevices(p.kind))) return;
  const panels = board.panels;
  const w = 8;
  const h = 6;
  const spot = findSpot(panels, w, h);
  if (!panels.some((p) => overlaps({ ...spot, w, h }, p))) {
    addPanel(devices, '', 'crewnotes');
    return;
  }
  // No room: squeeze everything into the top rows and put notes across the bottom.
  const top = ROWS - NOTES_ROWS;
  for (const p of panels) {
    const y = Math.round((p.y * top) / ROWS);
    p.h = Math.max(MIN_H, Math.round(((p.y + p.h) * top) / ROWS) - y);
    p.y = Math.min(y, top - p.h);
  }
  panels.push({ id: 'notes-' + newId(), deviceId: '', kind: 'crewnotes', x: 0, y: top, w: COLS, h: NOTES_ROWS, split: 0.6 });
}

/** Give every device not yet on the board a "Now & next" panel in free space. */
export function includeNewDevices(devices: Device[]) {
  if (!board.panels) return;
  for (const d of devices) {
    const id = d.config.id;
    if (board.known.includes(id)) continue;
    board.known.push(id);
    if (!board.panels.some((p) => p.deviceId === id)) addPanel(devices, id, 'crew');
  }
}

const newId = () => Math.random().toString(36).slice(2, 10);

/** Rows the notes panel takes in the default layout. */
const NOTES_ROWS = 10;

/** A "Now & next" panel per device side by side across the top, Deck Crew notes across the bottom. */
export function defaultPanels(devices: Device[]): Panel[] {
  const n = Math.max(1, devices.length);
  const w = Math.max(MIN_W, Math.floor(COLS / n));
  const top = devices.length ? ROWS - NOTES_ROWS : 0;
  const cuePanels: Panel[] = devices.slice(0, Math.floor(COLS / MIN_W)).map((d, i) => ({
    id: `auto-${d.config.id}`, // stable, so panels aren't redrawn when devices update
    deviceId: d.config.id,
    kind: 'crew',
    x: i * w,
    y: 0,
    w: i === n - 1 ? COLS - i * w : w,
    h: top,
    split: 0.55,
  }));
  return [...cuePanels, { id: 'auto-crewnotes', deviceId: '', kind: 'crewnotes', x: 0, y: top, w: COLS, h: ROWS - top, split: 0.6 }];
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
  if (!board.panels) {
    board.panels = defaultPanels(devices);
    board.known = devices.map((d) => d.config.id);
  }
  return board.panels;
}

/**
 * Add a panel in free space, in front of everything else (a full board puts
 * it top left, over other panels). Returns the new panel's id.
 */
export function addPanel(devices: Device[], deviceId: string, kind: PanelKind, cameraId?: string, audioId?: string): string {
  const panels = ensurePanels(devices);
  if (coversDevices(kind)) board.notesRemoved = false;
  const id = newId();
  const z = Math.max(0, ...panels.map((o) => o.z ?? 0)) + 1;
  // Try a generous size first, then smaller ones, so it lands in free space.
  // A Listen panel needs little room.
  const sizes = isListen(kind) ? ([[8, 4], [6, 4], [MIN_W, MIN_H]] as const) : ([[12, 12], [8, 8], [8, 6], [MIN_W, MIN_H]] as const);
  for (const [w, h] of sizes) {
    const spot = findSpot(panels, w, h);
    const free = !panels.some((p) => overlaps({ ...spot, w, h }, p));
    if (free || (w === MIN_W && h === MIN_H)) {
      // No free space: a usable size on top, rather than a tiny one.
      const [pw, ph] = free ? [w, h] : isListen(kind) ? [8, 4] : [8, 8];
      panels.push({ id, deviceId, kind, ...spot, w: pw, h: ph, split: 0.6, z, ...(cameraId ? { cameraId } : {}), ...(audioId ? { audioId } : {}) });
      break;
    }
  }
  return id;
}

export function removePanel(id: string) {
  if (!board.panels) return;
  const i = board.panels.findIndex((p) => p.id === id);
  if (i < 0) return;
  const [p] = board.panels.splice(i, 1);
  if (coversDevices(p.kind) && !board.panels.some((o) => coversDevices(o.kind))) board.notesRemoved = true;
}

/** Drop the saved arrangement and go back to one panel per device. */
export function resetBoard() {
  board.panels = null;
  board.known = [];
  board.notesRemoved = false;
  board.from = undefined;
}

/**
 * Bring a panel to the front. Uses z-order rather than reordering the list:
 * moving the element in the page mid-drag would cancel the touch or drop the
 * mouse.
 */
export function raise(id: string) {
  if (!board.panels) return;
  const p = board.panels.find((o) => o.id === id);
  const top = Math.max(0, ...board.panels.map((o) => o.z ?? 0));
  if (p && (p.z ?? 0) < top) p.z = top + 1;
  else if (p && p.z === undefined) p.z = top + 1;
}
