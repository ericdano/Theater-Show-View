<!--
  Server mode (sharing on): where other apps connect, shown quietly in the
  sidebar. Clicking shows every address and the passcodes; they hide again by
  themselves after a while, so they don't stay on a screen others can see.
-->
<script lang="ts">
  import { app } from './store.svelte';

  const HIDE_AFTER_MS = 30_000;

  let open = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const st = $derived(app.status!);
  const share = $derived(st.settings.share);
  const port = $derived(st.share?.port ?? 47100);
  const suffix = $derived(port !== 47100 ? `:${port}` : '');
  /** Addresses apps can use: the one sharing is limited to, else all; link-local last. */
  const addresses = $derived(
    (st.addresses ?? [])
      .filter((a) => !share.listen || a.address === share.listen)
      .sort((a, b) => Number(a.address.startsWith('169.254.')) - Number(b.address.startsWith('169.254.'))),
  );
  const clients = $derived(st.share?.clients ?? 0);

  function toggle() {
    open = !open;
    clearTimeout(timer);
    if (open) timer = setTimeout(() => (open = false), HIDE_AFTER_MS);
  }

  $effect(() => () => clearTimeout(timer));
</script>

<div class="info">
  <button class="line" onclick={toggle} aria-expanded={open} title={open ? 'Hide the passcodes' : 'Show the addresses and passcodes'}>
    <span class="dot live"></span>
    <span class="addr">{addresses[0] ? addresses[0].address + suffix : 'Sharing'}</span>
    {#if addresses.length > 1}<span class="more">+{addresses.length - 1}</span>{/if}
    <span class="grow"></span>
    <span class="n" title="Apps connected">{clients} app{clients === 1 ? '' : 's'}</span>
  </button>
  {#if open}
    <div class="details">
      <div class="row"><span class="k">Connect to</span>
        <span class="v">{#each addresses as a (a.address)}<span class="ip" title={a.interface}>{a.address}{suffix}</span>{:else}<span class="dim">no network</span>{/each}</span>
      </div>
      <div class="row"><span class="k">View passcode</span><span class="v pw">{share.viewPasscode || 'none: anyone can watch'}</span></div>
      <div class="row"><span class="k">Edit passcode</span><span class="v pw">{share.editPasscode || 'none: anyone can edit'}</span></div>
      <div class="foot">
        <span class="dim">Hides by itself in 30 seconds.</span>
        <button class="linkish" onclick={() => (app.settingsOpen = true)}>Settings…</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .info { margin: 0 8px 8px; }
  .line { display: flex; gap: 8px; align-items: center; width: 100%; text-align: left; font-size: 13px; border-radius: 8px; background: #1a2a1c; border-color: #26402a; }
  .line:hover { background: #1f3a22; }
  .addr { font-variant-numeric: tabular-nums; }
  .more, .n { color: var(--dim); font-size: 12px; }
  .grow { flex: 1; }
  .details { margin-top: 4px; padding: 8px 10px; border-radius: 8px; background: #141416; border: 1px solid #2c2c30; display: grid; gap: 6px; font-size: 13px; }
  .row { display: grid; grid-template-columns: 7.5em 1fr; gap: 8px; align-items: baseline; }
  .k { color: var(--dim); font-size: 12px; }
  .v { display: flex; flex-wrap: wrap; gap: 2px 10px; min-width: 0; overflow-wrap: anywhere; }
  .ip { font-variant-numeric: tabular-nums; -webkit-user-select: text; user-select: text; }
  .pw { font-family: ui-monospace, Menlo, Consolas, monospace; -webkit-user-select: text; user-select: text; }
  .foot { display: flex; align-items: center; justify-content: space-between; font-size: 12px; }
  .linkish { background: none; border: none; padding: 0; color: var(--accent); font-size: 12px; cursor: pointer; }
</style>
