<!--
  Cameras in the device list: add, edit and remove RTSP cameras (edit
  passcode), and preview one. Crew put cameras on their Stage view with
  Arrange › Add panel.
-->
<script lang="ts">
  import { addCamera, app, cameraName, confirmRemoveCamera, updateCamera } from './store.svelte';
  import type { Camera } from './types';
  import CameraView from './CameraView.svelte';

  let { manage }: { manage: boolean } = $props();

  /** Form open: '' adds a camera, an id edits that one, null is closed. */
  let editing = $state<string | null>(null);
  let name = $state('');
  let url = $state('');
  let username = $state('');
  let password = $state('');
  let previewing = $state<string | null>(null);
  let busy = $state(false);

  const editedHasPassword = $derived(!!editing && !!app.cameras.find((c) => c.id === editing)?.hasPassword);

  function open(c?: Camera) {
    if (c && editing === c.id) {
      editing = null;
      return;
    }
    editing = c?.id ?? '';
    name = c?.name ?? '';
    url = c?.url ?? '';
    username = c?.username ?? '';
    password = '';
  }

  async function submit(e: Event) {
    e.preventDefault();
    busy = true;
    if (editing) await updateCamera(editing, name, url, username, password || null);
    else {
      const c = await addCamera(name, url, username, password);
      if (c) previewing = c.id;
    }
    busy = false;
    if (!app.error) editing = null;
  }

  function statusText(c: Camera) {
    const s = c.status;
    if (s.state === 'live') return s.viewers === 1 ? 'Live · 1 watching' : `Live · ${s.viewers} watching`;
    if (s.state === 'connecting') return 'Connecting';
    if (s.state === 'waiting') return 'Retrying';
    return 'Not in use';
  }
  const dotClass = (c: Camera) =>
    ({ live: 'live', connecting: 'connecting', waiting: 'waiting', idle: 'off' })[c.status.state];
</script>

{#if manage || app.cameras.length}
  <h4>
    Cameras
    {#if manage}<button class="icon" title="Add an RTSP camera" aria-label="Add a camera" onclick={() => open()}>＋</button>{/if}
  </h4>

  {#if editing === ''}
    {@render form()}
  {/if}

  <ul>
    {#each app.cameras as c (c.id)}
      <li class="cam-row">
        <div class="cam">
          <span class="dot {dotClass(c)}"></span>
          <span class="text">
            <span class="name">{cameraName(c)}</span>
            <span class="sub">{c.url.replace(/^rtsp:\/\//, '')} · {statusText(c)}</span>
            {#if c.status.state !== 'live' && c.status.detail}<span class="sub err">{c.status.detail}</span>{/if}
          </span>
          <span class="actions">
            <button class="icon" class:on={previewing === c.id} title={previewing === c.id ? 'Hide the preview' : 'Preview'} aria-label="Preview {cameraName(c)}" onclick={() => (previewing = previewing === c.id ? null : c.id)}>▶</button>
            {#if manage}
              <button class="icon" title="Edit {cameraName(c)}" aria-label="Edit {cameraName(c)}" onclick={() => open(c)}>✎</button>
              <button class="icon" title="Remove {cameraName(c)}" aria-label="Remove {cameraName(c)}" onclick={() => confirmRemoveCamera(c)}>✕</button>
            {/if}
          </span>
        </div>
        {#if editing === c.id}{@render form()}{/if}
        {#if previewing === c.id}
          <div class="preview" style:aspect-ratio={c.status.width ? `${c.status.width} / ${c.status.height}` : null}><CameraView cameraId={c.id} /></div>
        {/if}
      </li>
    {:else}
      {#if editing !== ''}<li class="dim hint">No cameras. Add one with ＋ to show live video in Stage view.</li>{/if}
    {/each}
  </ul>
{/if}

{#snippet form()}
  <form onsubmit={submit}>
    <input placeholder="Name, e.g. Stage wide" bind:value={name} />
    <input placeholder="rtsp://camera-address/path" bind:value={url} required autocapitalize="off" autocorrect="off" spellcheck="false" />
    <input placeholder="User name (if the camera needs one)" bind:value={username} autocapitalize="off" autocorrect="off" spellcheck="false" />
    <input type="password" placeholder={editedHasPassword ? 'Password: saved, leave blank to keep' : 'Password (if the camera needs one)'} bind:value={password} />
    <p class="dim small">The camera's RTSP address, from its settings or app. The camera must send H.264 video. A key frame every second or two makes the picture start quickly.</p>
    <div class="row">
      <button type="button" onclick={() => (editing = null)}>Cancel</button>
      <button class="primary" type="submit" disabled={busy}>{editing ? 'Save' : 'Add'}</button>
    </div>
  </form>
{/snippet}

<style>
  h4 { display: flex; justify-content: space-between; align-items: center; margin: 18px 12px 4px; color: var(--dim); font-weight: 500; font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em; }
  h4 .icon { font-size: 15px; }
  ul { list-style: none; margin: 0; padding: 0 6px; }
  form { display: grid; gap: 6px; padding: 4px 6px 12px; }
  .row { display: flex; justify-content: flex-end; gap: 6px; }
  .small { font-size: 12px; margin: 0; }
  .cam { display: flex; gap: 10px; align-items: baseline; padding: 8px; }
  .text { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { font-size: 12px; color: var(--dim); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .err { color: var(--bad); white-space: normal; }
  .actions { display: flex; flex: none; }
  .actions .icon { padding: 2px 6px; font-size: 13px; color: var(--dim); }
  .actions .icon:hover, .actions .icon.on { color: var(--text); }
  .preview { margin: 0 8px 8px; aspect-ratio: 16 / 9; border-radius: 6px; overflow: hidden; }
  .hint { padding: 6px 8px; font-size: 13px; }
</style>
