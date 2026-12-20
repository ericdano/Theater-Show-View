<!--
  Server mode (sharing on): where other apps connect, shown quietly in the
  sidebar. Clicking shows every address, the passcodes and the apps connected
  (each can be disconnected); it hides again by itself after a while, so the
  passcodes don't stay on a screen others can see.
-->
<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { ago, app, confirmAction } from './store.svelte';

  const HIDE_AFTER_MS = 30_000;

  interface Session { id: number; name: string; address: string; role: 'view' | 'edit'; since: number }
  interface Blocked { address: string; name: string }

  let open = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let sessions = $state<Session[]>([]);
  let blocked = $state<Blocked[]>([]);
  let now = $state(Date.now());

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

  /** (Re)start the countdown to hiding: opening, and anything done in the panel. */
  function keepOpen() {
    clearTimeout(timer);
    timer = setTimeout(() => (open = false), HIDE_AFTER_MS);
  }

  function toggle() {
    open = !open;
    if (open) keepOpen();
    else clearTimeout(timer);
  }

  $effect(() => () => clearTimeout(timer));

  async function refresh() {
    try {
      const r = await invoke<{ sessions: Session[]; blocked: Blocked[] }>('server_sessions');
      sessions = r.sessions;
      blocked = r.blocked;
    } catch (e) {
      app.error = String(e);
    }
  }

  // While open: the list follows apps joining and leaving, and "connected for" ticks.
  $effect(() => {
    if (!open) return;
    void app.serverClientsChanged;
    refresh();
    const t = setInterval(() => (now = Date.now()), 5000);
    return () => clearInterval(t);
  });

  const label = (x: { name: string }) => x.name || 'Unnamed app';

  async function disconnect(s: Session) {
    keepOpen();
    const ok = await confirmAction(
      `Disconnect “${label(s)}” (${s.address})? It stays disconnected, even if it tries again, until you allow it or the server restarts.`,
      'Disconnect',
    );
    if (!ok) return;
    await invoke('server_disconnect', { id: s.id }).catch((e) => (app.error = String(e)));
    await refresh();
  }

  async function allow(b: Blocked) {
    keepOpen();
    await invoke('server_allow', { blocked: b }).catch((e) => (app.error = String(e)));
    await refresh();
  }

  /** "12m" rather than "12m ago": how long it has been connected. */
  const forHow = (since: number) => ago(since, now).replace(' ago', '');
</script>

<div class="info">
  <button class="line" onclick={toggle} aria-expanded={open} title={open ? 'Hide the passcodes' : 'Show the addresses, passcodes and connected apps'}>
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
      {#if addresses[0]}
        <div class="row"><span class="k">TV screens</span>
          <span class="v"><span class="ip">http://{addresses[0].address}:{st.share?.port ?? 47100}/</span> <span class="dim">in a browser; boards in Stage view ▸ TV screens</span></span>
        </div>
      {/if}
      <div class="row"><span class="k">View passcode</span><span class="v pw">{share.viewPasscode || 'none: anyone can watch'}</span></div>
      <div class="row"><span class="k">Edit passcode</span><span class="v pw">{share.editPasscode || 'none: anyone can edit'}</span></div>
      <div class="apps">
        <div class="k">Connected apps</div>
        {#each sessions as s (s.id)}
          <div class="app">
            <span class="aname" title={s.address}>{label(s)}</span>
            <span class="role {s.role}">{s.role === 'edit' ? 'edit' : 'view'}</span>
            <span class="dim meta">{s.address} · {forHow(s.since)}</span>
            <button class="kick" title="Disconnect {label(s)}" onclick={() => disconnect(s)}>Disconnect</button>
          </div>
        {:else}
          <div class="dim">None right now.</div>
        {/each}
        {#if blocked.length}
          <div class="k gap">Disconnected</div>
          {#each blocked as b (b.address + '|' + b.name)}
            <div class="app">
              <span class="aname">{label(b)}</span>
              <span class="dim meta">{b.address}</span>
              <button class="kick" onclick={() => allow(b)}>Allow again</button>
            </div>
          {/each}
        {/if}
      </div>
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
  .apps { display: grid; gap: 4px; border-top: 1px solid #2c2c30; padding-top: 6px; }
  .app { display: grid; grid-template-columns: 1fr auto; grid-template-rows: auto auto; column-gap: 8px; align-items: center; padding: 4px 0; }
  .aname { font-weight: 500; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { grid-column: 1; font-size: 12px; font-variant-numeric: tabular-nums; }
  .app .role { justify-self: end; font-size: 11px; text-transform: uppercase; letter-spacing: 0.05em; border-radius: 4px; padding: 0 5px; border: 1px solid #3a3a3e; color: var(--dim); }
  .app .role.edit { color: var(--warn); border-color: color-mix(in srgb, var(--warn) 50%, transparent); }
  .kick { grid-column: 2; grid-row: 2; justify-self: end; font-size: 12px; padding: 1px 8px; }
  .gap { margin-top: 6px; }
  .foot { display: flex; align-items: center; justify-content: space-between; font-size: 12px; }
  .linkish { background: none; border: none; padding: 0; color: var(--accent); font-size: 12px; cursor: pointer; }
</style>
