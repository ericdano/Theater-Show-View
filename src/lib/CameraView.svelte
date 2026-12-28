<!--
  Live video from one camera. The server (or this app, standalone) pulls the
  camera's RTSP stream and sends it here over WebRTC; this component asks for
  it, plays it, and asks again if the connection drops. The picture keeps its
  shape: it is fitted inside the panel, with black bars where the panel's
  shape differs.
-->
<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { app, cameraName, stopWatching, watchCamera } from './store.svelte';

  let { cameraId: idProp }: { cameraId: string } = $props();
  // A derived string only changes when the id does. A parent may pass the id
  // from an object that is replaced on every status update; reading the prop
  // directly would restart the video each time.
  const cameraId = $derived(idProp);

  const camera = $derived(app.cameras.find((c) => c.id === cameraId));
  // Status updates replace the camera object; only its coming and going restarts the video.
  const exists = $derived(!!camera);

  let video: HTMLVideoElement | undefined = $state();
  /** The camera's paired audio source (sound is off until tapped, except on TV screens). */
  const audioId = $derived(camera?.audio && app.audio.some((a) => a.id === camera.audio) ? camera.audio : '');
  let muted = $state(!app.kiosk);
  /** Frames are arriving. */
  let playing = $state(false);
  /** Why there is no picture, from this side (the camera's own problems come from its status). */
  let problem = $state('');

  let pc: RTCPeerConnection | null = null;
  let session = '';
  let retry: ReturnType<typeof setTimeout> | undefined;
  let attempt = 0;
  let stopped = false;
  /** Bumped on each connection, so callbacks from an old one are ignored. */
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
    if (stopped) return;
    problem = why;
    clearTimeout(retry);
    attempt++;
    retry = setTimeout(start, Math.min(10000, 1000 * 2 ** Math.min(attempt - 1, 4)));
  }

  async function start() {
    close();
    if (stopped || !untrack(() => exists)) return;
    const gen = generation;
    const conn = new RTCPeerConnection({ iceServers: [] });
    pc = conn;
    conn.addTransceiver('video', { direction: 'recvonly' });
    if (untrack(() => audioId)) conn.addTransceiver('audio', { direction: 'recvonly' });
    conn.ontrack = (e) => {
      if (gen !== generation || !video) return;
      // Video and sound arrive as separate tracks: play them together.
      const cur = video.srcObject instanceof MediaStream ? video.srcObject : null;
      if (cur && cur.getTracks().some((t) => t.readyState === 'live')) cur.addTrack(e.track);
      else video.srcObject = new MediaStream([e.track]);
      video.play().catch(() => {
        // A TV screen whose browser doesn't allow sound on its own: play silently.
        if (video && !video.muted) {
          muted = true;
          video.muted = true;
          video.play().catch(() => {});
        }
      });
    };
    let lostTimer: ReturnType<typeof setTimeout> | undefined;
    conn.onconnectionstatechange = () => {
      if (gen !== generation) return;
      const s = conn.connectionState;
      clearTimeout(lostTimer);
      if (s === 'failed') again("Can't receive video from the server. A firewall may be blocking UDP.");
      // "disconnected" can recover by itself; give it a moment.
      else if (s === 'disconnected') lostTimer = setTimeout(() => gen === generation && again('Video connection lost.'), 3000);
    };
    try {
      const offer = await conn.createOffer();
      await conn.setLocalDescription(offer);
      const r = await watchCamera(cameraId, offer.sdp ?? '');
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

  function onFrame() {
    playing = true;
    problem = '';
    attempt = 0;
  }

  // (Re)connect when the panel switches camera or the server connection comes back.
  const live = $derived(
    app.kiosk ? app.kiosk.live : app.status?.settings.mode !== 'client' || app.status?.remote?.state === 'live',
  );
  $effect(() => {
    void cameraId;
    void audioId;
    if (!live || !exists) {
      untrack(close);
      return;
    }
    untrack(() => {
      attempt = 0;
      start();
    });
  });

  // Coming back to the app (iPad woken, app switched back): the video was likely dropped.
  $effect(() => {
    const vis = () => {
      if (document.visibilityState === 'visible' && pc && pc.connectionState !== 'connected') {
        attempt = 0;
        start();
      }
    };
    document.addEventListener('visibilitychange', vis);
    return () => document.removeEventListener('visibilitychange', vis);
  });

  $effect(() => {
    if (video) video.muted = muted;
  });

  function toggleSound() {
    muted = !muted;
    if (video) {
      video.muted = muted;
      video.play().catch(() => {});
    }
  }

  onDestroy(() => {
    stopped = true;
    clearTimeout(retry);
    close();
  });

  const message = $derived.by(() => {
    if (!camera) return 'This camera was removed.';
    if (!live) return 'Not connected to the server.';
    const st = camera.status;
    if (st.state === 'waiting') return `Camera problem: ${st.detail || 'retrying'}`;
    if (st.state === 'connecting') return st.detail ? `Camera problem: ${st.detail} Retrying…` : 'Connecting to the camera…';
    if (problem) return problem;
    if (st.state === 'live') return 'Waiting for the picture…';
    return 'Starting…';
  });
</script>

<div class="cam">
  <!-- svelte-ignore a11y_media_has_caption -->
  <video
    bind:this={video}
    {muted}
    autoplay
    playsinline
    disablepictureinpicture
    onplaying={onFrame}
    onloadeddata={onFrame}
    class:hidden={!playing}
    aria-label={camera ? `Live video: ${cameraName(camera)}` : 'Live video'}
  ></video>
  {#if !playing}
    <div class="msg"><span>{message}</span></div>
  {/if}
  {#if audioId && playing}
    <button class="sound" class:off={muted} onclick={toggleSound} aria-pressed={!muted} title={muted ? 'Turn the sound on' : 'Turn the sound off'} aria-label={muted ? 'Turn the sound on' : 'Turn the sound off'}>
      {muted ? '🔇' : '🔊'}
    </button>
  {/if}
</div>

<style>
  .cam { position: relative; width: 100%; height: 100%; background: #000; overflow: hidden; }
  /* contain: the whole picture, in its own shape, as large as the panel allows. */
  video { width: 100%; height: 100%; object-fit: contain; display: block; background: #000; }
  video.hidden { visibility: hidden; }
  .sound { position: absolute; right: 8px; bottom: 8px; width: 36px; height: 36px; padding: 0; border-radius: 50%; background: rgba(0, 0, 0, 0.55); border: 1px solid rgba(255, 255, 255, 0.25); font-size: 16px; }
  .sound.off { opacity: 0.85; }
  .msg { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; padding: 12px; text-align: center; color: #a8a8ac; font-size: 13px; }
</style>
