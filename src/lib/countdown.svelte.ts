// Smooth QLab elapsed times. QLab's elapsed time arrives roughly every 100 ms,
// so between readings we advance it on the local clock. Each new reading
// re-anchors it; extrapolation is capped so a stalled feed can't run ahead.
// Call during component setup (it registers effects).
import type { QlabWorkspaceLive } from './types';

const MAX_EXTRAPOLATE = 0.4;

export function smoothElapsed(source: () => QlabWorkspaceLive | undefined) {
  const anchors = new Map<string, { e: number; t: number }>();
  let clock = $state(performance.now());

  $effect(() => {
    const el = source()?.elapsed ?? {};
    const t = performance.now();
    for (const [id, e] of Object.entries(el)) {
      const a = anchors.get(id);
      if (!a || a.e !== e) anchors.set(id, { e, t });
    }
    for (const id of [...anchors.keys()]) if (!(id in el)) anchors.delete(id);
  });

  // Redraw every frame only while something is running.
  $effect(() => {
    if ((source()?.running.length ?? 0) === 0) return;
    let raf = requestAnimationFrame(function frame() {
      clock = performance.now();
      raf = requestAnimationFrame(frame);
    });
    return () => cancelAnimationFrame(raf);
  });

  /** Elapsed seconds for a cue right now, or undefined if it has none. */
  return (id: string): number | undefined => {
    const live = source();
    const e = live?.elapsed[id];
    if (e == null) return undefined;
    const a = anchors.get(id);
    if (!a || live!.paused.includes(id) || !live!.running.includes(id)) return e;
    return a.e + Math.min(Math.max(0, (clock - a.t) / 1000), MAX_EXTRAPOLATE);
  };
}
