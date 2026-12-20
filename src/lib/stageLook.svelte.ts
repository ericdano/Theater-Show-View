// Stage view display settings: colours, text size and running-cue times, chosen by each crew
// member for their own screen and saved on this device only.

export interface Colours {
  /** Behind the panels. */
  bg: string;
  /** Panel background. */
  panel: string;
  /** Main text: cue names. */
  text: string;
  /** Labels and times. */
  dim: string;
  /** Cue numbers. */
  num: string;
  /** Highlights: the note in effect, the standby cue. */
  accent: string;
  /** Background of a running cue. */
  running: string;
  /** Stage Crew note text. */
  note: string;
}

export const COLOUR_LABELS: { key: keyof Colours; label: string }[] = [
  { key: 'bg', label: 'Background' },
  { key: 'panel', label: 'Panels' },
  { key: 'text', label: 'Text' },
  { key: 'dim', label: 'Labels and times' },
  { key: 'num', label: 'Cue numbers' },
  { key: 'accent', label: 'Highlight' },
  { key: 'running', label: 'Running cue' },
  { key: 'note', label: 'Note text' },
];

export const PRESETS: { id: string; label: string; colours: Colours }[] = [
  {
    id: 'dark',
    label: 'Dark',
    colours: { bg: '#000000', panel: '#050506', text: '#dcdcdc', dim: '#8a888c', num: '#e6b13c', accent: '#4a9eff', running: '#0f2a14', note: '#f0f0f0' },
  },
  {
    id: 'contrast',
    label: 'High contrast',
    colours: { bg: '#000000', panel: '#000000', text: '#ffffff', dim: '#cfcfcf', num: '#ffd400', accent: '#3fb0ff', running: '#0b5a1a', note: '#ffffff' },
  },
  {
    id: 'red',
    label: 'Backstage red',
    colours: { bg: '#000000', panel: '#000000', text: '#e0302a', dim: '#8c2420', num: '#ff5a36', accent: '#ff2d2d', running: '#3a0b08', note: '#f0443a' },
  },
  {
    id: 'blue',
    label: 'Backstage blue',
    colours: { bg: '#000000', panel: '#02030a', text: '#7fa4ff', dim: '#4a5f94', num: '#9fc0ff', accent: '#5b8cff', running: '#0b1a3e', note: '#a9c2ff' },
  },
  {
    id: 'light',
    label: 'Light',
    colours: { bg: '#d9d9de', panel: '#ffffff', text: '#141414', dim: '#5a5a60', num: '#a35a00', accent: '#0a63d1', running: '#cdeccf', note: '#141414' },
  },
];

export interface Look {
  /** A preset id, or 'custom' once a colour has been changed. */
  preset: string;
  colours: Colours;
  /** Text size, 1 = as designed. */
  scale: number;
  /** Running cues: time left, time played, or both. A tap shows the other for a moment. */
  time: TimeMode;
}

export type TimeMode = 'left' | 'played' | 'both';

export const TIME_MODES: { mode: TimeMode; label: string }[] = [
  { mode: 'left', label: 'Time left' },
  { mode: 'played', label: 'Time played' },
  { mode: 'both', label: 'Both' },
];

const KEY = 'cueview.stageLook';

const isColour = (v: unknown): v is string => typeof v === 'string' && /^#[0-9a-f]{6}$/i.test(v);

/** A look from saved JSON, with anything missing or invalid set to the default. */
export function parseLook(s: unknown): Look {
  const base: Look = { preset: 'dark', colours: { ...PRESETS[0].colours }, scale: 1, time: 'left' };
  if (!s || typeof s !== 'object') return base;
  const o = s as Partial<Record<keyof Look, unknown>> & { colours?: Record<string, unknown> };
  const colours = { ...base.colours };
  for (const { key } of COLOUR_LABELS) if (isColour(o.colours?.[key])) colours[key] = o.colours[key] as string;
  const scale = typeof o.scale === 'number' && o.scale >= 0.6 && o.scale <= 2 ? o.scale : 1;
  const time: TimeMode = TIME_MODES.some((t) => t.mode === o.time) ? (o.time as TimeMode) : 'left';
  return { preset: typeof o.preset === 'string' ? o.preset : 'custom', colours, scale, time };
}

function load(): Look {
  try {
    return parseLook(JSON.parse(localStorage.getItem(KEY) ?? 'null'));
  } catch {
    return parseLook(null);
  }
}

export const look = $state<Look>(load());

export function saveLook() {
  localStorage.setItem(KEY, JSON.stringify(look));
}

/** Show a look (a TV screen's board, or one opened to change it). */
export function useLook(l: Look) {
  look.preset = l.preset;
  look.colours = { ...l.colours };
  look.scale = l.scale;
  look.time = l.time;
}

export function usePreset(id: string) {
  const p = PRESETS.find((o) => o.id === id);
  if (!p) return;
  look.preset = id;
  look.colours = { ...p.colours };
}

export function setColour(key: keyof Colours, value: string) {
  look.colours[key] = value;
  look.preset = 'custom';
}

export function resetLook() {
  usePreset('dark');
  look.scale = 1;
  look.time = 'left';
}

/**
 * The CSS custom properties for the board. The app-wide names (--text,
 * --warn, ...) are overridden inside the board, so the panels follow along;
 * the --s-* ones are Stage view's own.
 */
export function lookStyle(l: Look): string {
  const c = l.colours;
  return [
    `--s-bg:${c.bg}`,
    `--s-panel:${c.panel}`,
    `--text:${c.text}`,
    `--dim:${c.dim}`,
    `--warn:${c.num}`,
    `--accent:${c.accent}`,
    `--running:${c.running}`,
    `--playhead:color-mix(in srgb, ${c.accent} 22%, ${c.panel})`,
    `--s-note:${c.note}`,
    `--s-card:color-mix(in srgb, ${c.text} 5%, ${c.panel})`,
    `--s-line:color-mix(in srgb, ${c.text} 14%, ${c.panel})`,
    `--s-scale:${l.scale}`,
  ].join(';');
}
