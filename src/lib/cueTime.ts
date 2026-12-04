// Times into a cue, for timed Stage Crew notes. No app state here, so the CSV
// reader (and its tests) can use it on their own.

/**
 * A time into a cue, as typed: "83", "83.5", "1:23", "1:23.5", "1:02:03".
 * `null` for blank, `undefined` when it can't be read.
 */
export function parseCueTime(text: string): number | null | undefined {
  const t = text.trim();
  if (!t) return null;
  if (!/^\d+(:\d+){0,2}(\.\d+)?$/.test(t)) return undefined;
  const parts = t.split(':').map(Number);
  if (parts.slice(1).some((p) => p >= 60)) return undefined;
  return parts.reduce((acc, p) => acc * 60 + p, 0);
}

/** "1:23", "1:23.5", "1:02:03": how a time into a cue is shown and typed. */
export function formatCueTime(secs: number | null | undefined): string {
  if (secs == null || !(secs > 0)) return '';
  const tenths = Math.round(secs * 10);
  const h = Math.floor(tenths / 36000);
  const m = Math.floor(tenths / 600) % 60;
  const s = Math.floor(tenths / 10) % 60;
  const f = tenths % 10;
  const p2 = (n: number) => String(n).padStart(2, '0');
  return `${h ? `${h}:${p2(m)}` : m}:${p2(s)}${f ? `.${f}` : ''}`;
}

