<!--
  What the music player on the show computer is playing (the Music device):
  title, artist, a progress bar and the time left. Used in Stage view panels
  (and so on TV screens) and as the Music device's own view. The server sends
  the position once a second; between updates it counts on here.
-->
<script lang="ts">
  import type { Device, MusicLive } from './types';

  let { device, big = false }: { device: Device; big?: boolean } = $props();

  const live = $derived(device.live as MusicLive | null);
  const playing = $derived(live?.state === 'playing');
  const hasTrack = $derived(!!live && (live.state === 'playing' || live.state === 'paused') && !!(live.title || live.artist));

  // When the last position arrived, to count on from it.
  let receivedAt = $state(performance.now());
  let now = $state(performance.now());
  $effect(() => {
    void live;
    receivedAt = performance.now();
    now = receivedAt;
  });
  $effect(() => {
    if (!playing) return;
    const t = setInterval(() => (now = performance.now()), 250);
    return () => clearInterval(t);
  });

  const position = $derived.by(() => {
    const p = live?.position ?? 0;
    const on = playing ? (now - receivedAt) / 1000 : 0;
    const d = live?.duration;
    return d ? Math.min(d, p + on) : p + on;
  });
  const left = $derived(live?.duration ? Math.max(0, live.duration - position) : undefined);

  const clock = (secs: number) => {
    const s = Math.floor(secs);
    const h = Math.floor(s / 3600);
    const m = Math.floor(s / 60) % 60;
    const p2 = (n: number) => String(n).padStart(2, '0');
    return h ? `${h}:${p2(m)}:${p2(s % 60)}` : `${m}:${p2(s % 60)}`;
  };

  const idle = $derived.by(() => {
    switch (live?.state) {
      case undefined:
        return 'Waiting for the music player…';
      case 'closed':
        return 'Music isn’t open.';
      case 'stopped':
        return 'Nothing playing.';
      case 'denied':
      case 'unavailable':
      case 'error':
        return live.detail || 'Can’t read the music player.';
      default:
        return 'Nothing playing.';
    }
  });
</script>

<div class="np" class:big class:paused={live?.state === 'paused'}>
  {#if hasTrack && live}
    <div class="label">
      {live.state === 'paused' ? 'Paused' : 'Now playing'}{live.player ? ` · ${live.player}` : ''}
    </div>
    <div class="title">{live.title || 'Untitled'}</div>
    {#if live.artist || live.album}
      <div class="artist">{[live.artist, live.album].filter(Boolean).join(' · ')}</div>
    {/if}
    {#if live.duration}
      <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax={Math.round(live.duration)} aria-valuenow={Math.round(position)} aria-label="Track progress">
        <div style:width="{Math.min(100, (position / live.duration) * 100)}%"></div>
      </div>
      <div class="times">
        <span>{clock(position)}</span>
        <span class="left">−{clock(left ?? 0)}</span>
      </div>
    {:else}
      <div class="times"><span>{clock(position)}</span></div>
    {/if}
  {:else}
    <p class="idle" class:warn={live?.state === 'denied' || live?.state === 'error'}>{idle}</p>
  {/if}
</div>

<style>
  /* Sizes follow the panel (container query units), as in the other Stage view panels. */
  .np { height: 100%; container-type: size; display: flex; flex-direction: column; justify-content: center; gap: 1.2cqh; padding: 2cqh 4cqw; min-height: 0; overflow: hidden; }
  .label { font-size: calc(var(--s-scale, 1) * clamp(11px, min(2.4cqw, 5cqh), 18px)); text-transform: uppercase; letter-spacing: 0.08em; color: var(--live); }
  .paused .label { color: var(--warn); }
  .title { font-size: calc(var(--s-scale, 1) * clamp(18px, min(7cqw, 16cqh), 64px)); font-weight: 600; line-height: 1.15; overflow: hidden; text-overflow: ellipsis; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; }
  .artist { font-size: calc(var(--s-scale, 1) * clamp(13px, min(4cqw, 9cqh), 32px)); color: var(--dim); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .bar { height: max(4px, 2cqh); background: var(--s-line, rgba(255, 255, 255, 0.1)); border-radius: 99px; overflow: hidden; margin-top: 1cqh; }
  .bar div { height: 100%; background: var(--live); }
  .paused .bar div { background: var(--warn); }
  .times { display: flex; justify-content: space-between; font-variant-numeric: tabular-nums; font-size: calc(var(--s-scale, 1) * clamp(14px, min(5cqw, 11cqh), 44px)); color: var(--dim); }
  .times .left { color: var(--text); font-weight: 600; }
  .idle { margin: 0; color: var(--dim); font-size: calc(var(--s-scale, 1) * clamp(14px, min(3.6cqw, 8cqh), 28px)); }
  .idle.warn { color: var(--warn); }
  /* The Music device's own view: a fixed, roomy size. */
  .big { padding: 32px 40px; justify-content: flex-start; gap: 10px; container-type: normal; max-width: 900px; }
  .big .label { font-size: 14px; }
  .big .title { font-size: 40px; }
  .big .artist { font-size: 22px; }
  .big .bar { height: 8px; margin-top: 12px; }
  .big .times { font-size: 22px; }
  .big .idle { font-size: 18px; }
</style>
