<script lang="ts">
  import { app, canEdit, exportAllNotes, followKeys, importAllNotes, keyName, saveFollowKeys, saveSettings, saveTalkKey, setZoom, talkKey, zoom, accelName, accelOf, setTalkGlobalKey, talkGlobalKey } from './store.svelte';
  import type { Settings } from './types';
  import { getVersion } from '@tauri-apps/api/app';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { checkForUpdates, installUpdate, updates } from './updates.svelte';

  const status = $derived(app.status);
  // svelte-ignore state_referenced_locally
  let s = $state<Settings>(structuredClone($state.snapshot(app.status!.settings)));
  let networks = $state(s.networks.join(', '));
  let saving = $state(false);

  async function save(e: Event) {
    e.preventDefault();
    saving = true;
    s.networks = networks.split(/[,\s]+/).filter(Boolean);
    s.share.port = Number(s.share.port) || 0;
    s.share.talkPort = Number(s.share.talkPort) || 0;
    const ok = await saveSettings($state.snapshot(s));
    saving = false;
    if (ok) app.settingsOpen = false;
  }

  const port = $derived(status?.share?.port ?? (s.share.port || 47100));
  // Notes held by the engine this app is using now (this computer, or the server).
  const noteShows = $derived(new Set(app.notes.map((n) => n.scope)).size);

  // Keys that move the script follower's line: press one to choose it.
  let capturing = $state<'next' | 'back' | 'talk' | 'anywhere' | null>(null);
  let anywhereHint = $state('');
  function captureKey(e: KeyboardEvent) {
    if (!capturing) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Escape') return void (capturing = null);
    if (capturing === 'anywhere') {
      if (['Shift', 'Control', 'Alt', 'Meta', 'CapsLock', 'Tab', 'Fn'].includes(e.key)) return; // wait for the key itself
      const plain = !e.ctrlKey && !e.altKey && !e.metaKey;
      // A plain letter or number would stop typing it in every app.
      if (plain && !/^(F\d+|Pause|ScrollLock|Insert|Help|Numpad.*|Media.*|Audio.*)$/.test(e.code)) {
        anywhereHint = `${keyName(e.key)} on its own would stop working in other apps: hold ${/Mac/.test(navigator.userAgent) ? '⌥ or ⌃' : 'Alt or Ctrl'} with it, or use a function key like F13.`;
        return;
      }
      anywhereHint = '';
      capturing = null;
      void setTalkGlobalKey(accelOf(e));
      return;
    }
    if (['Shift', 'Control', 'Alt', 'Meta', 'CapsLock', 'Tab'].includes(e.key) || e.metaKey || e.ctrlKey) return;
    if (capturing === 'talk') {
      talkKey.key = e.key;
      saveTalkKey();
      capturing = null;
      return;
    }
    const other = capturing === 'next' ? 'back' : 'next';
    if (followKeys[other] === e.key) followKeys[other] = followKeys[capturing]; // swap rather than clash
    followKeys[capturing] = e.key;
    saveFollowKeys();
    capturing = null;
  }

  let version = $state('');
  getVersion().then((v) => (version = v)).catch(() => {});
  let licenses = $state<string | null>(null);
  async function toggleLicenses() {
    if (licenses !== null) return void (licenses = null);
    try {
      licenses = await (await fetch('/licenses.txt')).text();
    } catch (e) {
      licenses = `Could not load the license list: ${e}`;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={(e) => e.target === e.currentTarget && (app.settingsOpen = false)}>
  <form onsubmit={save}>
    <h2>Settings</h2>

    <fieldset>
      <legend>This app</legend>
      <label class="radio">
        <input type="radio" bind:group={s.mode} value="client" />
        <span><b>Connect to a Theater Show View server</b> (default)<br /><span class="dim">Shows the server's devices and notes. Devices are only contacted by the server.</span></span>
      </label>
      {#if !status?.clientOnly}
      <label class="radio">
        <input type="radio" bind:group={s.mode} value="standalone" />
        <span><b>Connect to devices directly</b><br /><span class="dim">Talks to QLab and Eos itself. Can share them with other Theater Show View apps.</span></span>
      </label>
      {/if}
      <label class="radio">
        <input type="radio" bind:group={s.mode} value="demo" />
        <span><b>Demo show</b><br /><span class="dim">A simulated QLab and Eos running a short show, with Deck Crew notes. Uses no network; nothing is saved.</span></span>
      </label>
    </fieldset>

    {#if s.mode === 'client'}
      <fieldset>
        <legend>Server</legend>
        <label>Server address <input bind:value={s.serverAddress} placeholder="10.98.1.5 or 10.98.1.5:47100" required /></label>
        <label>Passcode <input bind:value={s.serverPasscode} placeholder="view or edit passcode" /></label>
        <label>This device's name <input bind:value={s.deviceName} placeholder="e.g. SL crew iPad" /></label>
        {#if status?.remote}
          <p class="state {status.remote.state}">
            {#if status.remote.state === 'live'}
              Connected to {status.remote.server || status.remote.address} ({status.remote.role === 'edit' ? 'can edit' : 'view only'})
            {:else if status.remote.state === 'rejected'}
              Refused: {status.remote.detail}
            {:else if status.remote.state === 'waiting'}
              Can't reach {status.remote.address}: {status.remote.detail}. Retrying.
            {:else}
              Connecting to {status.remote.address}…
            {/if}
          </p>
        {/if}
      </fieldset>
    {:else if s.mode === 'standalone'}
      <fieldset>
        <legend>Share with other Theater Show View apps</legend>
        <label class="check"><input type="checkbox" bind:checked={s.share.enabled} /> Act as a Theater Show View server</label>
        {#if s.share.enabled}
          <div class="grid">
            <label>Server name <input bind:value={s.share.name} placeholder="e.g. FOH Mac mini" /></label>
            <label>Port <input type="number" bind:value={s.share.port} placeholder="47100" /></label>
            <label>
              Accept apps on
              <select bind:value={s.share.listen}>
                <option value="">All networks</option>
                {#each status?.addresses ?? [] as a (a.address)}
                  <option value={a.address}>{a.address} ({a.interface})</option>
                {/each}
              </select>
            </label>
            <span></span>
            <label>View passcode <input bind:value={s.share.viewPasscode} placeholder="none: anyone may watch" /></label>
            <label>Edit passcode <input bind:value={s.share.editPasscode} placeholder="none: anyone may edit" /></label>
          </div>
          {#if status?.share?.error}
            <p class="state rejected">{status.share.error}</p>
          {:else if status?.share?.running}
            <p class="state live">
              Sharing. {status.share.clients} app{status.share.clients === 1 ? '' : 's'} connected. Apps connect to
              {#each (status.addresses ?? []).filter((a) => !s.share.listen || a.address === s.share.listen) as a, i (a.address)}{i ? ' or ' : ' '}<b>{a.address}{port !== 47100 ? `:${port}` : ''}</b>{/each}.
            </p>
          {/if}
          {#if !s.share.editPasscode}
            <p class="warn">Without an edit passcode, every app that connects can change notes and devices.</p>
          {/if}
          <label class="check"><input type="checkbox" bind:checked={() => !s.share.talkOff, (on) => (s.share.talkOff = !on)} /> Talk: the show's intercom</label>
          {#if !s.share.talkOff}
            <div class="grid">
              <label>Talk port <input type="number" bind:value={s.share.talkPort} placeholder="64738" /></label>
              <span></span>
            </div>
            <p class="dim small">
              Push-to-talk channels for the crew, in this app (Mac and Windows), TheaterTalk and any Mumble app, which find this server on the network.
              Anyone with the view passcode can talk; channels are managed with the edit passcode, in the device list. Talk uses TCP and UDP on its port.
            </p>
            {#if app.intercom && !app.intercom.running && app.intercom.error}<p class="state rejected">{app.intercom.error}</p>{/if}
          {/if}
        {/if}
      </fieldset>

      <fieldset>
        <legend>Discovery</legend>
        <label>
          Only look for devices in these networks
          <input bind:value={networks} placeholder="all networks, or e.g. 10.98.1.0/24" />
        </label>
        <p class="dim small">Bonjour and the network sweep stay inside these networks. Devices added by address are not affected.</p>
      </fieldset>
    {/if}

    {#if !status?.clientOnly && !status?.demo && (status?.settings.mode === 'standalone' || status?.remote?.state === 'live')}
      <fieldset>
        <legend>Deck Crew notes</legend>
        <p class="small">
          {status?.settings.mode === 'client' ? 'The server' : 'This computer'} holds every note, including those added from iPads and iPhones:
          {app.notes.length} note{app.notes.length === 1 ? '' : 's'} for {noteShows} show{noteShows === 1 ? '' : 's'}.
          {#if status?.settings.mode === 'standalone'}They're saved automatically as they change.{/if}
        </p>
        <div class="row">
          <button type="button" onclick={exportAllNotes} disabled={app.notes.length === 0}>Save all notes…</button>
          {#if canEdit()}<button type="button" onclick={importAllNotes}>Load all notes…</button>{/if}
        </div>
        <p class="dim small">One file with the notes for every show, for a backup or to move them to another computer. Save notes… in the notes panel saves just one show.</p>
      </fieldset>
    {/if}

    <fieldset>
      <legend>On this device</legend>
      <label>
        <span>Text size <b>{Math.round(zoom.scale * 100)}%</b></span>
        <span class="zoomrow">
          <button type="button" onclick={() => setZoom(zoom.scale - 0.05)} aria-label="Smaller">A−</button>
          <input type="range" min="0.7" max="2.5" step="0.05" value={zoom.scale} oninput={(e) => setZoom(Number(e.currentTarget.value))} aria-label="Text size" />
          <button type="button" onclick={() => setZoom(zoom.scale + 0.05)} aria-label="Bigger">A+</button>
          <button type="button" onclick={() => setZoom(1)} disabled={zoom.scale === 1}>Actual size</button>
        </span>
      </label>
      <p class="dim small">
        Everything in the window scales{status?.clientOnly ? '' : ' (also View ▸ Make Text Bigger, ⌘+ and ⌘−; Ctrl on Windows)'}. Kept on this device only.
      </p>
      <div class="keys">
        <span>Script follower keys</span>
        <span class="keyrow">
          Next line
          <button type="button" class:capturing={capturing === 'next'} onclick={() => (capturing = 'next')} onkeydown={captureKey} onblur={() => (capturing = null)}>
            {capturing === 'next' ? 'Press a key…' : keyName(followKeys.next)}
          </button>
          Back
          <button type="button" class:capturing={capturing === 'back'} onclick={() => (capturing = 'back')} onkeydown={captureKey} onblur={() => (capturing = null)}>
            {capturing === 'back' ? 'Press a key…' : keyName(followKeys.back)}
          </button>
          <button type="button" class="linkish" onclick={() => ((followKeys.next = 'ArrowDown'), (followKeys.back = 'ArrowUp'), saveFollowKeys())}>Reset</button>
        </span>
      </div>
      <p class="dim small">
        While this app follows the script (Follow the script, in the script view), these keys move the line for every app. Click a key above,
        then press the key or clicker button to use. Presentation clickers usually send Page Down and Page Up, or the arrow keys.
      </p>
      {#if status?.talk && status.globalKeys}
        <div class="keys">
          <span>Talk key</span>
          <span class="keyrow">
            Hold to talk
            <button type="button" class:capturing={capturing === 'talk'} onclick={() => (capturing = 'talk')} onkeydown={captureKey} onblur={() => (capturing = null)}>
              {capturing === 'talk' ? 'Press a key…' : keyName(talkKey.key)}
            </button>
          </span>
        </div>
        <p class="dim small">While this app is in front and on talk, hold this key to talk (a foot pedal that types a key works too).</p>
        <div class="keys">
          <span>Talk key anywhere</span>
          <span class="keyrow">
            Hold to talk
            <button
              type="button"
              class:capturing={capturing === 'anywhere'}
              onclick={() => ((capturing = 'anywhere'), (anywhereHint = ''))}
              onkeydown={captureKey}
              onblur={() => (capturing = null)}
            >
              {capturing === 'anywhere' ? 'Press a key…' : accelName(talkGlobalKey.key)}
            </button>
            {#if talkGlobalKey.key}<button type="button" class="linkish" onclick={() => setTalkGlobalKey('')}>Clear</button>{/if}
          </span>
        </div>
        {#if anywhereHint}<p class="small warn">{anywhereHint}</p>{/if}
        <p class="dim small">
          Works while another app, such as QLab or Eos, is in front. This app keeps the key, so other apps no longer see it: pick one you
          don't use, like F13 or ⌥` (Alt+` on Windows).
        </p>
      {/if}
    </fieldset>

    {#if status?.updates}
      <fieldset>
        <legend>Updates</legend>
        <label class="check">
          <input type="checkbox" bind:checked={() => !s.skipUpdateChecks, (on) => (s.skipUpdateChecks = !on)} />
          Check for new versions automatically
        </label>
        <p class="dim small">
          Checks every hour, but not while other apps are connected to this one. Nothing is installed until you choose to.
        </p>
        <div class="row">
          <button type="button" onclick={() => checkForUpdates(status.updates === 'sparkle')} disabled={updates.checking || updates.installing}>
            {updates.checking ? 'Checking…' : 'Check for Updates Now'}
          </button>
          {#if status.updates === 'windows' && updates.available}
            <button type="button" class="primary" onclick={installUpdate} disabled={updates.installing}>
              {updates.installing ? 'Installing…' : `Install ${updates.available.version} and restart`}
            </button>
          {/if}
        </div>
        {#if updates.error}
          <p class="warn">{updates.error}</p>
        {:else if status.updates === 'windows' && updates.available}
          <p class="small">Theater Show View {updates.available.version} is available (this is {version}).</p>
          {#if updates.available.notes}<pre class="notes">{updates.available.notes}</pre>{/if}
        {:else if updates.checked}
          <p class="small">{updates.checked}</p>
        {/if}
      </fieldset>
    {/if}

    <fieldset>
      <legend>About</legend>
      <p class="small">
        Theater Show View {version} · free software under the GNU General Public License v3 or later.
        Collects no data. Talk's voice chat is based on <a href="https://www.mumble.info" onclick={(e) => { e.preventDefault(); openUrl('https://www.mumble.info').catch(() => {}); }}>Mumble</a> (BSD licence); not affiliated with the Mumble project.
        <button type="button" class="linkish" onclick={toggleLicenses}>{licenses === null ? 'Open-source licenses' : 'Hide licenses'}</button>
      </p>
      {#if licenses !== null}<pre class="licenses">{licenses}</pre>{/if}
      <!-- Not on iPhone and iPad (clientOnly): App Store rules don't allow tip links. -->
      {#if !status?.clientOnly}
        <p class="small">
          <button type="button" class="linkish" onclick={() => openUrl('https://buymeacoffee.com/ericdannewitz').catch(() => {})}>☕ Support this project: buy me a coffee</button>
        </p>
      {/if}
    </fieldset>

    <div class="row">
      <span class="grow"></span>
      <button type="button" onclick={() => (app.settingsOpen = false)}>Cancel</button>
      <button class="primary" type="submit" disabled={saving}>{saving ? 'Applying…' : 'Save'}</button>
    </div>
  </form>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.6); display: grid; place-items: center; z-index: 20; }
  form { background: var(--bg2); border: 1px solid #3a3a3e; border-radius: 12px; padding: 18px 20px; width: min(640px, 96vw); max-height: 92vh; overflow-y: auto; display: grid; gap: 14px; }
  h2 { margin: 0; font-weight: 500; }
  fieldset { border: 1px solid #3a3a3e; border-radius: 10px; padding: 10px 14px 14px; display: grid; gap: 10px; }
  legend { color: var(--dim); font-size: 13px; padding: 0 6px; }
  label { display: grid; gap: 4px; }
  .radio, .check { display: flex; gap: 10px; align-items: flex-start; color: var(--text); font-size: 15px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .state { margin: 0; padding: 8px 10px; border-radius: 8px; font-size: 14px; }
  .state.live { background: #1f3a22; color: #bfe6b8; }
  .state.rejected, .state.waiting { background: #4a2420; color: #ffd0cb; }
  .state.connecting { background: #3a2a14; color: #f3d9a4; }
  .warn { margin: 0; color: var(--warn); font-size: 13px; }
  .small { font-size: 13px; margin: 0; }
  .row { display: flex; gap: 8px; }
  .linkish { background: none; border: none; padding: 0; color: var(--accent); text-decoration: underline; font-size: inherit; }
  .linkish:hover { background: none; color: var(--text); }
  .licenses { margin: 0; max-height: 40vh; overflow: auto; white-space: pre-wrap; font-size: 11px; color: var(--dim); background: #18181b; padding: 8px; border-radius: 8px; }
  .notes { margin: 0; max-height: 20vh; overflow: auto; white-space: pre-wrap; font: inherit; font-size: 13px; color: var(--dim); }
  .grow { flex: 1; }
  .zoomrow, .keyrow { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .zoomrow input { flex: 1; min-width: 120px; }
  .keys { display: grid; gap: 6px; }
  .keyrow button { min-width: 90px; }
  .keyrow button.capturing { border-color: var(--accent); color: var(--accent); }
</style>
