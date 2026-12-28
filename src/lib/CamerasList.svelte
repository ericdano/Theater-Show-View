<!--
  Cameras in the device list: add, edit and remove RTSP cameras and USB
  cameras on the computer running the show (edit passcode), and preview one.
  Crew put cameras on their Stage view with Arrange › Add panel.
-->
<script lang="ts">
  import { addCamera, app, cameraName, openPanel, confirmRemoveCamera, listUsbCameras, setCameraAudio, updateCamera } from './store.svelte';
  import type { Camera, UsbCameras } from './types';
  import CameraView from './CameraView.svelte';

  let { manage }: { manage: boolean } = $props();

  /** Form open: '' adds a camera, an id edits that one, null is closed. */
  let editing = $state<string | null>(null);
  let name = $state('');
  let url = $state('');
  let username = $state('');
  let password = $state('');
  /** RTSP address, or a USB camera on the computer running the show. */
  let kind = $state<'rtsp' | 'usb'>('rtsp');
  let device = $state('');
  let height = $state(1080);
  let usbList = $state<UsbCameras | null>(null);
  let listing = $state(false);
  let previewing = $state<string | null>(null);
  /** Audio source heard with the camera ('' = none). */
  let audio = $state('');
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
    kind = c?.usb ? 'usb' : 'rtsp';
    device = c?.usb?.device ?? '';
    height = c?.usb?.height === 720 ? 720 : 1080;
    audio = c?.audio ?? '';
    if (kind === 'usb') void refreshUsb();
  }

  async function refreshUsb() {
    listing = true;
    const list = await listUsbCameras();
    listing = false;
    if (!list) return;
    usbList = list;
    if (!device || !list.devices.some((d) => d.id === device)) {
      // Keep a saved camera that's unplugged right now; otherwise pick the first.
      const saved = app.cameras.find((c) => c.id === editing)?.usb?.device;
      device = saved && saved === device ? device : (list.devices[0]?.id ?? '');
    }
  }

  function chooseKind(k: 'rtsp' | 'usb') {
    kind = k;
    if (k === 'usb' && !usbList) void refreshUsb();
  }

  /** Every camera plugged in, plus the one being edited if it's unplugged. */
  const usbChoices = $derived.by(() => {
    const list = usbList?.devices ?? [];
    const saved = app.cameras.find((c) => c.id === editing)?.usb;
    return saved && !list.some((d) => d.id === saved.device)
      ? [...list, { id: saved.device, name: `${saved.deviceName} (not plugged in)` }]
      : list;
  });

  async function submit(e: Event) {
    e.preventDefault();
    busy = true;
    const usb =
      kind === 'usb'
        ? {
            device,
            deviceName: usbChoices.find((d) => d.id === device)?.name.replace(/ \(not plugged in\)$/, '') ?? '',
            width: height === 720 ? 1280 : 1920,
            height,
            fps: 30,
          }
        : null;
    let id = editing;
    if (editing) await updateCamera(editing, name, url, username, password || null, usb);
    else {
      const c = await addCamera(name, url, username, password, usb);
      if (c) previewing = id = c.id;
    }
    if (id && !app.error && audio !== (app.cameras.find((c) => c.id === id)?.audio ?? '')) await setCameraAudio(id, audio);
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
    {#if manage}<button class="icon" title="Add a camera" aria-label="Add a camera" onclick={() => open()}>＋</button>{/if}
  </h4>

  {#if editing === ''}
    {@render form()}
  {/if}

  <ul>
    {#each app.cameras as c (c.id)}
      <li class="cam-row">
        <div class="cam">
          <span class="dot {dotClass(c)}"></span>
          <button
            class="text"
            class:on={app.panel?.kind === 'camera' && app.panel.id === c.id && !app.scriptOpen}
            title="Show {cameraName(c)} in the middle"
            onclick={() => openPanel({ kind: 'camera', id: c.id })}
          >
            <span class="name">{cameraName(c)}</span>
            <span class="sub">{c.usb ? `USB · ${c.usb.deviceName}` : c.url.replace(/^rtsp:\/\//, '')} · {statusText(c)}</span>
            {#if c.status.state !== 'live' && c.status.detail}<span class="sub err">{c.status.detail}</span>{/if}
          </button>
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
    <div class="kinds" role="radiogroup" aria-label="Kind of camera">
      <button type="button" role="radio" aria-checked={kind === 'rtsp'} class:on={kind === 'rtsp'} onclick={() => chooseKind('rtsp')}>Network (RTSP)</button>
      <button type="button" role="radio" aria-checked={kind === 'usb'} class:on={kind === 'usb'} onclick={() => chooseKind('usb')}>USB</button>
    </div>
    <input placeholder="Name, e.g. Stage wide" bind:value={name} />
    {#if kind === 'rtsp'}
      <input placeholder="rtsp://camera-address/path" bind:value={url} required autocapitalize="off" autocorrect="off" spellcheck="false" />
      <input placeholder="User name (if the camera needs one)" bind:value={username} autocapitalize="off" autocorrect="off" spellcheck="false" />
      <input type="password" placeholder={editedHasPassword ? 'Password: saved, leave blank to keep' : 'Password (if the camera needs one)'} bind:value={password} />
      <p class="dim small">The camera's RTSP address, from its settings or app. The camera must send H.264 video. A key frame every second or two makes the picture start quickly.</p>
    {:else if usbList && !usbList.supported}
      <p class="small err">USB cameras work when the show runs on a Mac or Windows computer. This one can't use them.</p>
    {:else}
      <div class="usb">
        <select bind:value={device} required aria-label="USB camera" disabled={listing && !usbChoices.length}>
          {#if !usbChoices.length}<option value="">{listing ? 'Looking for cameras…' : 'No USB cameras found'}</option>{/if}
          {#each usbChoices as d (d.id)}<option value={d.id}>{d.name}</option>{/each}
        </select>
        <button type="button" class="icon" title="Look for cameras again" aria-label="Look for cameras again" onclick={refreshUsb} disabled={listing}>↻</button>
      </div>
      <select bind:value={height} aria-label="Picture size">
        <option value={1080}>1080p, 30 frames a second</option>
        <option value={720}>720p: lighter on the network</option>
      </select>
      <p class="dim small">
        A webcam plugged into {app.status?.settings.mode === 'client' ? 'the server computer' : 'this computer'}. It turns on only while
        someone watches. The first time, the Mac asks to allow camera access.
      </p>
    {/if}
    {#if app.audio.length}
      <select bind:value={audio} aria-label="Sound heard with this camera">
        <option value="">No sound</option>
        {#each app.audio as a (a.id)}<option value={a.id}>Sound: {a.name}</option>{/each}
      </select>
    {/if}
    <div class="row">
      <button type="button" onclick={() => (editing = null)}>Cancel</button>
      <button class="primary" type="submit" disabled={busy || (kind === 'usb' && (!device || usbList?.supported === false))}>{editing ? 'Save' : 'Add'}</button>
    </div>
  </form>
{/snippet}

<style>
  h4 { display: flex; justify-content: space-between; align-items: center; margin: 18px 12px 4px; color: var(--dim); font-weight: 500; font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em; }
  h4 .icon { font-size: 15px; }
  ul { list-style: none; margin: 0; padding: 0 6px; }
  form { display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; padding: 4px 6px 12px; }
  form select { width: 100%; min-width: 0; }
  .row { display: flex; justify-content: flex-end; gap: 6px; }
  .small { font-size: 12px; margin: 0; }
  .cam { display: flex; gap: 10px; align-items: baseline; padding: 8px; }
  .text { display: flex; flex-direction: column; min-width: 0; flex: 1; background: none; border: none; padding: 2px 4px; margin: -2px -4px; text-align: left; color: inherit; font: inherit; border-radius: 4px; cursor: pointer; }
  .text:hover { background: rgba(255, 255, 255, 0.06); }
  .text.on { background: rgba(74, 158, 255, 0.18); }
  .name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { font-size: 12px; color: var(--dim); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .err { color: var(--bad); white-space: normal; }
  .actions { display: flex; flex: none; }
  .actions .icon { padding: 2px 6px; font-size: 13px; color: var(--dim); }
  .actions .icon:hover, .actions .icon.on { color: var(--text); }
  .preview { margin: 0 8px 8px; aspect-ratio: 16 / 9; border-radius: 6px; overflow: hidden; }
  .hint { padding: 6px 8px; font-size: 13px; }
  .kinds { display: flex; gap: 0; }
  .kinds button { flex: 1; border-radius: 0; font-size: 12px; padding: 4px 6px; }
  .kinds button:first-child { border-radius: 6px 0 0 6px; }
  .kinds button:last-child { border-radius: 0 6px 6px 0; margin-left: -1px; }
  .kinds button.on { background: var(--accent); color: white; border-color: var(--accent); }
  .usb { display: flex; gap: 4px; align-items: center; }
  .usb select { flex: 1; min-width: 0; }
</style>
