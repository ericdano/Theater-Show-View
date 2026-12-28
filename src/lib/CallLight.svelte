<!--
  A call light from someone on talk: the whole window flashes, like the cue
  light on a headset station, until clicked or answered.
-->
<script lang="ts">
  import { app } from './store.svelte';

  const call = $derived(app.callLight);
  const since = $derived(call ? new Date(call.at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit', second: '2-digit' }) : '');

  // It stops by itself after a while, in case nobody is at this screen.
  $effect(() => {
    if (!call) return;
    const at = call.at;
    const t = setTimeout(() => app.callLight?.at === at && (app.callLight = null), 30_000);
    return () => clearTimeout(t);
  });
</script>

{#if call}
  <button class="call" onclick={() => (app.callLight = null)} aria-live="assertive">
    <span class="bulb">💡</span>
    <span class="who">Call light from {call.sender}</span>
    <span class="hint">{since} · click to answer</span>
  </button>
{/if}

<style>
  .call {
    position: fixed; inset: 0; z-index: 1000; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px;
    border: 14px solid #ffb13c; border-radius: 0; background: rgba(40, 24, 0, 0.55); color: #fff; cursor: pointer;
    animation: flash 0.8s steps(1, end) infinite;
  }
  .bulb { font-size: 72px; }
  .who { font-size: 32px; font-weight: 700; text-shadow: 0 2px 8px #000; }
  .hint { font-size: 14px; opacity: 0.8; }
  @keyframes flash {
    0% { background: rgba(255, 177, 60, 0.55); border-color: #fff3c4; }
    50% { background: rgba(40, 24, 0, 0.45); border-color: #ffb13c; }
  }
  @media (prefers-reduced-motion: reduce) {
    .call { animation: none; background: rgba(255, 177, 60, 0.45); }
  }
</style>
