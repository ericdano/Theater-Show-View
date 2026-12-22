<!--
  A TV screen: the app's pages in a browser, served by a Theater Show View
  server. It shows one Stage view board saved on the server, full screen and
  watch-only, and follows every change made to that board from the apps.
  Address: http://<server>:47100/?board=<name>[&passcode=<view passcode>][&name=<shown to the server>]
-->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app } from './store.svelte';
  import { connectKiosk, kioskParams } from './kiosk';
  import { parseBoardLayout, resetBoard, useBoardLayout } from './stage.svelte';
  import { parseLook, useLook } from './stageLook.svelte';
  import StageView from './StageView.svelte';

  const params = kioskParams();
  /** `?auto`: one panel per device, no saved board. */
  const auto = new URLSearchParams(location.search).has('auto');

  onMount(() => {
    // Nothing on a TV screen is kept: the board comes from the server.
    resetBoard();
    useLook(parseLook(null));
    connectKiosk(params);
  });

  const wanted = $derived(
    params.board ? app.boards.find((b) => b.name.trim().toLowerCase() === params.board.toLowerCase()) : undefined,
  );
  /** The board has been shown at least once (so a lost connection keeps it on screen). */
  let shown = $state(false);

  // Show the board, and again whenever someone saves a change to it.
  let applied = 0;
  $effect(() => {
    const b = wanted;
    if (!b || b.updatedAt === applied) return;
    const layout = parseBoardLayout(b.layout);
    if (!layout) return;
    applied = b.updatedAt;
    useBoardLayout(layout);
    useLook(layout.look);
    shown = true;
  });
  $effect(() => {
    if (auto && app.kiosk?.live) shown = true;
  });

  const link = (name: string) => {
    const q = new URLSearchParams(location.search);
    q.delete('auto');
    q.set('board', name);
    return `?${q}`;
  };
  const autoLink = $derived.by(() => {
    const q = new URLSearchParams(location.search);
    q.delete('board');
    return `?${q}${q.size ? '&' : ''}auto`;
  });

  // The pointer only gets in the way on a TV: hide it when it stops moving.
  let idle = $state(true);
  let idleTimer: ReturnType<typeof setTimeout> | undefined;
  function moved() {
    idle = false;
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => (idle = true), 3000);
  }
</script>

<svelte:window onpointermove={moved} />

<div class="kiosk" class:idle>
  {#if shown}
    <StageView kiosk />
    {#if !app.kiosk?.live}
      <div class="banner">{app.kiosk?.error || 'Connecting to the server…'}</div>
    {:else if params.board && !wanted && !auto}
      <div class="banner">The board “{params.board}” was removed from the server. Showing it as it was.</div>
    {/if}
  {:else}
    <div class="message">
      <h1>Theater Show View</h1>
      {#if !app.kiosk?.live}
        <p class="big">{app.kiosk?.error || 'Connecting to the server…'}</p>
        <p class="dim">{location.host}</p>
      {:else if params.board}
        <p class="big">There is no board called “{params.board}” on this server.</p>
        {#if app.boards.length}
          <p>Boards on this server:</p>
          <ul>{#each app.boards as b (b.name)}<li><a href={link(b.name)}>{b.name}</a></li>{/each}</ul>
        {:else}
          <p class="dim">Save one from the Theater Show View app on a Mac or PC: Stage view ▸ TV screens.</p>
        {/if}
      {:else}
        <p class="big">Choose what this screen shows</p>
        {#if app.boards.length}
          <ul>{#each app.boards as b (b.name)}<li><a href={link(b.name)}>{b.name}</a></li>{/each}</ul>
        {:else}
          <p class="dim">No boards saved on this server yet. Arrange Stage view in the Theater Show View app on a Mac or PC, then save it with TV screens ▸ Save as a new board.</p>
        {/if}
        <p><a href={autoLink}>Automatic layout</a> <span class="dim">(one panel per device)</span></p>
        <p class="dim small">Then use this page's address for the TV. Its board follows every change saved from the app.</p>
      {/if}
    </div>
  {/if}
</div>

<style>
  .kiosk { position: fixed; inset: 0; background: #000; }
  /* Idle: no pointer anywhere on the TV, even over buttons and panel edges that set their own. */
  .kiosk.idle, .kiosk.idle :global(*) { cursor: none !important; }
  .message { max-width: 900px; margin: 10vh auto; padding: 0 40px; color: #dcdcdc; font-size: 22px; }
  h1 { font-weight: 500; font-size: 28px; color: #8a888c; }
  .big { font-size: 34px; color: #fff; }
  ul { padding-left: 1.2em; line-height: 1.8; }
  a { color: #4a9eff; }
  .dim { color: #8a888c; }
  .small { font-size: 16px; }
  .banner {
    position: fixed; left: 50%; bottom: 16px; transform: translateX(-50%); z-index: 2000;
    background: #5a2420; color: #ffd0cb; padding: 10px 18px; border-radius: 8px; font-size: 20px; max-width: 90vw;
  }
</style>
