<script lang="ts">
  // Windows: offers a newer version found by the hourly check.
  import { app } from './store.svelte';
  import { installUpdate, updates } from './updates.svelte';

  const clients = $derived(app.status?.share?.running ? app.status.share.clients : 0);
  const percent = $derived(updates.total ? Math.round((updates.done / updates.total) * 100) : null);
</script>

{#if updates.available && (!updates.dismissed || updates.installing)}
  <div class="banner" role="status">
    {#if updates.installing}
      <span>Downloading Theater Show View {updates.available.version}{percent !== null ? `… ${percent}%` : '…'} The app restarts when it's installed.</span>
    {:else}
      <span>
        <b>Theater Show View {updates.available.version} is available.</b>
        {#if clients}Installing restarts the app and disconnects the {clients} app{clients === 1 ? '' : 's'} connected to it.{/if}
        {#if updates.error}<span class="err">{updates.error}</span>{/if}
      </span>
      <span class="grow"></span>
      <button onclick={() => (updates.dismissed = true)}>Later</button>
      <button class="primary" onclick={installUpdate}>Install and restart</button>
    {/if}
  </div>
{/if}

<style>
  .banner {
    position: fixed; top: 12px; left: 50%; transform: translateX(-50%); z-index: 18;
    display: flex; gap: 10px; align-items: center; width: min(720px, 94vw);
    background: var(--bg2); border: 1px solid var(--accent); border-radius: 10px; padding: 10px 14px;
    box-shadow: 0 6px 24px rgba(0, 0, 0, 0.5); font-size: 14px;
  }
  .err { display: block; color: var(--warn); font-size: 13px; }
  .grow { flex: 1; }
</style>
