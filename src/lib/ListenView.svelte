<!--
  Listen to an audio source (a feed from the booth). The computer running the
  show encodes it to Opus and sends it here over WebRTC, like camera video.
  Browsers only play sound after a tap, so it starts with a Listen button,
  except on TV screens (`autostart`), whose browser is set up to allow it.
-->
<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { app, audioLevels, listenAudio, stopWatching } from './store.svelte';

  let { audioId, big = false, autostart = false }: { audioId: string; big?: boolean; autostart?: boolean } = $props();

  const source = $derived(app.audio.find((a) => a.id === audioId));
  const exists = $derived(!!source);

  let el: HTMLAudioElement | undefined = $state();
  /** The listener asked for sound. */
  let on = $state(untrack(() => autostart));
  /** Sound is arriving. */
  let playing = $state(false);
  let problem = $state('');
  /** The browser refused to start playing without a tap. */
  let needsTap = $state(false);
  let volume = $state(1);

  let pc: RTCPeerConnection | null = null;
  let session = '';
  let retry: ReturnType<typeof setTimeout> | undefined;
  let attempt = 0;
  let stopped = false;
  let generation = 0;

  function close() {
    generation++;
    if (session) stopWatching(session);
    session = '';
    pc?.close();
    pc = null;
    playing = false;
  }

  function again(why: string) {
    close();
    if (stopped || !on) return;
    problem = why;
    clearTimeout(retry);
    attempt++;
    retry = setTimeout(start, Math.min(10000, 1000 * 2 ** Math.min(attempt - 1, 4)));
  }

  async function start() {
    close();
    if (stopped || !on || !untrack(() => exists)) return;
    const gen = generation;
    const conn = new RTCPeerConnection({ iceServers: [] });
    pc = conn;
    conn.addTransceiver('audio', { direction: 'recvonly' });
    conn.ontrack = (e) => {
      if (gen !== generation || !el) return;
      el.srcObject = e.streams[0] ?? new MediaStream([e.track]);
      el.play().then(
        () => (needsTap = false),
        () => (needsTap = true),
      );
    };
    let lostTimer: ReturnType<typeof setTimeout> | undefined;
    conn.onconnectionstatechange = () => {
      if (gen !== generation) return;
      const s = conn.connectionState;
      clearTimeout(lostTimer);
      if (s === 'connected') {
        playing = true;
        problem = '';
        attempt = 0;
      } else if (s === 'failed') again("Can't receive sound from the server. A firewall may be blocking UDP.");
      else if (s === 'disconnected') lostTimer = setTimeout(() => gen === generation && again('Sound connection lost.'), 3000);
    };
    try {
      const offer = await conn.createOffer();
      await conn.setLocalDescription(offer);
      const r = await listenAudio(audioId, offer.sdp ?? '');
      if (gen !== generation) {
        stopWatching(r.session);
        return;
      }
      session = r.session;
      await conn.setRemoteDescription({ type: 'answer', sdp: r.answer });
    } catch (e) {
      if (gen === generation) again(String(e));
    }
  }

  const live = $derived(
    app.kiosk ? app.kiosk.live : app.status?.settings.mode !== 'client' || app.status?.remote?.state === 'live',
  );
  $effect(() => {
    void audioId;
    if (!on || !live || !exists) {
      untrack(close);
      return;
    }
    untrack(() => {
      attempt = 0;
      start();
    });
  });

  $effect(() => {
    if (el) el.volume = volume;
  });

  function toggle() {
    on = !on;
    needsTap = false;
    // Started from the tap itself, so the browser lets it play.
    if (on && el) el.play().catch(() => {});
  }

  function tapToPlay() {
    el?.play().then(() => (needsTap = false), () => {});
  }

  onDestroy(() => {
    stopped = true;
    clearTimeout(retry);
    close();
  });

  /** The level meter: the source's input level, fresh within the last second. */
  const level = $derived.by(() => {
    const l = audioLevels[audioId];
    return l && Date.now() - l.at < 1500 ? l.db : -60;
  });

  const message = $derived.by(() => {
    if (!source) return 'This audio source was removed.';
    if (!live) return 'Not connected to the server.';
    if (!on) return 'Tap Listen to hear it.';
    const st = source.status;
    if (st.state === 'unavailable') return st.detail;
    if (st.state === 'waiting') return `Audio problem: ${st.detail || 'retrying'}`;
    if (problem) return problem;
    if (needsTap) return 'Tap ▶ to start the sound.';
    if (playing && st.state === 'live') return 'Listening';
    return 'Starting…';
  });
</script>

<div class="listen" class:big>
  <audio bind:this={el} autoplay playsinline></audio>
  <div class="top">
    {#if needsTap}
      <button class="primary go" onclick={tapToPlay} aria-label="Start the sound">▶</button>
    {:else}
      <button class:primary={!on} class="go" onclick={toggle} aria-pressed={on} aria-label={on ? `Stop listening to ${source?.name ?? 'audio'}` : `Listen to ${source?.name ?? 'audio'}`}>
        {on ? '■' : '▶'}
      </button>
    {/if}
    <div class="text">
      {#if big}<div class="name">{source?.name ?? 'Audio'}</div>{/if}
      <div class="msg" class:err={source?.status.state === 'waiting'}>{message}</div>
    </div>
  </div>
  {#if on}
    <!-- Colours fixed to the scale (green to -12 dB, yellow, red near 0); the unlit part covers the rest. -->
    <div class="meter" title="Level at the source" aria-hidden="true"><span style:width="{100 - Math.max(0, ((level + 60) / 60) * 100)}%"></span></div>
    <label class="vol">
      <span>Volume</span>
      <input type="range" min="0" max="1" step="0.05" bind:value={volume} aria-label="Volume" />
    </label>
  {/if}
</div>

<style>
  .listen { display: flex; flex-direction: column; gap: 8px; padding: 10px; height: 100%; box-sizing: border-box; justify-content: center; }
  .top { display: flex; align-items: center; gap: 12px; }
  .go { width: 44px; height: 44px; border-radius: 50%; font-size: 18px; flex: none; padding: 0; }
  .big .go { width: 64px; height: 64px; font-size: 26px; }
  .text { min-width: 0; }
  .name { font-size: calc(20px * var(--scale, 1)); font-weight: 600; }
  .msg { color: var(--dim, #a8a8ac); font-size: 13px; }
  .msg.err { color: var(--bad, #e5534b); }
  .meter { position: relative; height: 6px; border-radius: 3px; overflow: hidden; background: linear-gradient(90deg, #3c8a2e 0%, #3c8a2e 80%, #b09a17 85%, #b09a17 95%, #a8322b 97%); }
  .meter span { position: absolute; top: 0; right: 0; bottom: 0; background: #2a2a2e; transition: width 0.2s; }
  .vol { display: flex; align-items: center; gap: 8px; font-size: 12px; color: var(--dim, #a8a8ac); }
  .vol input { flex: 1; }
</style>
