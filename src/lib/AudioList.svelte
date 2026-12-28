<!--
  Audio sources in the device list: a feed from the booth (an aux send into
  an audio interface, say) on the computer running the show. Add, edit and
  remove them (edit passcode), see their level, and listen. Crew hear them
  in Stage view (a Listen panel, or a camera paired with one), and, when a
  source is sent into TheaterTalk, in the TheaterTalk app with the phone locked.
-->
<script lang="ts">
  import { addAudioSource, app, audioLevels, confirmRemoveAudioSource, listAudioInputs, updateAudioSource } from './store.svelte';
  import type { AudioInputs, AudioSource } from './types';
  import ListenView from './ListenView.svelte';

  let { manage }: { manage: boolean } = $props();

  const QUALITIES = [
    { bitrate: 24000, label: 'Speech: lightest on Wi-Fi (24 kbit/s)' },
    { bitrate: 40000, label: 'Show relay (40 kbit/s)' },
    { bitrate: 64000, label: 'Music (64 kbit/s)' },
    { bitrate: 96000, label: 'Music, best (96 kbit/s)' },
  ];

  /** Form open: '' adds a source, an id edits that one, null is closed. */
  let editing = $state<string | null>(null);
  let name = $state('');
  let device = $state('');
  /** '' = every channel mixed; otherwise the channel number from 0. */
  let channel = $state('');
  let bitrate = $state(40000);
  let talkOn = $state(false);
  let talkHost = $state('');
  let talkPort = $state(64738);
  let talkChannel = $state('');
  let talkPassword = $state('');
  let inputs = $state<AudioInputs | null>(null);
  let listing = $state(false);
  let listening = $state<string | null>(null);
  let busy = $state(false);

  const edited = $derived(editing ? app.audio.find((a) => a.id === editing) : undefined);

  function open(a?: AudioSource) {
    if (a && editing === a.id) {
      editing = null;
      return;
    }
    editing = a?.id ?? '';
    name = a?.name ?? '';
    device = a?.input.device ?? '';
    channel = a?.input.channel == null ? '' : String(a.input.channel);
    bitrate = a?.bitrate ?? 40000;
    talkOn = !!a?.talk;
    talkHost = a?.talk?.host ?? '';
    talkPort = a?.talk?.port ?? 64738;
    talkChannel = a?.talk?.channel ?? '';
    talkPassword = '';
    void refreshInputs();
  }

  async function refreshInputs() {
    listing = true;
    const list = await listAudioInputs();
    listing = false;
    if (list) inputs = list;
  }

  /** Every input plugged in, plus the one being edited if it's unplugged. */
  const choices = $derived.by(() => {
    const list = inputs?.devices ?? [];
    const saved = edited?.input;
    return saved && saved.device && !list.some((d) => d.id === saved.device)
      ? [...list, { id: saved.device, name: `${saved.deviceName} (${{ app: 'not open', talk: 'removed' }[kindOf(saved.device) as string] ?? 'not plugged in'})`, channels: 2, default: false }]
      : list;
  });
  const chosen = $derived(device ? choices.find((d) => d.id === device) : choices.find((d) => d.default));
  const channelCount = $derived(chosen?.channels ?? 2);

  /** An input (audio interface), an app's sound, everything on an output (Windows), a talk channel, or the test tone. */
  function kindOf(id: string): 'input' | 'app' | 'output' | 'talk' | 'tone' {
    if (id.startsWith('app:')) return 'app';
    if (id.startsWith('talk:')) return 'talk';
    if (id.startsWith('out:')) return 'output';
    if (id === 'tone') return 'tone';
    return 'input';
  }
  const kind = $derived(kindOf(device));
  const where = $derived(app.status?.settings.mode === 'client' ? 'the server computer' : 'this computer');
  const groups = $derived(
    (
      [
        ['Inputs', 'input'],
        ['Apps', 'app'],
        ['Outputs', 'output'],
        ['Talk channels', 'talk'],
        ['Test', 'tone'],
      ] as const
    )
      .map(([label, k]) => ({ label, list: choices.filter((d) => kindOf(d.id) === k) }))
      .filter((g) => g.list.length),
  );

  async function submit(e: Event) {
    e.preventDefault();
    busy = true;
    const input = {
      device,
      deviceName: device ? (chosen?.name.replace(/ \((not plugged in|not open)\)$/, '') ?? '') : '',
      channel: channel === '' || kind !== 'input' ? null : Number(channel),
    };
    const talk = talkOn && kind !== 'talk' ? { host: talkHost, port: Number(talkPort) || 64738, channel: talkChannel, password: talkPassword || (edited?.talk?.hasPassword ? null : '') } : null;
    if (editing) await updateAudioSource(editing, name, input, bitrate, talk);
    else {
      const a = await addAudioSource(name, input, bitrate, talk);
      if (a) listening = a.id;
    }
    busy = false;
    if (!app.error) editing = null;
  }

  function statusText(a: AudioSource) {
    const s = a.status;
    if (s.state === 'live') return s.listeners === 1 ? 'Live · 1 listening' : `Live · ${s.listeners} listening`;
    if (s.state === 'starting') return 'Starting';
    if (s.state === 'waiting') return 'Retrying';
    if (s.state === 'unavailable') return 'Not available here';
    return 'Not in use';
  }
  function talkText(a: AudioSource) {
    if (!a.talk) return '';
    const where = `TheaterTalk “${a.talk.channel}”`;
    return { live: `→ ${where}`, connecting: `Connecting to ${where}`, waiting: `${where}: retrying`, off: `${where}: off` }[a.status.talk];
  }
  const dotClass = (a: AudioSource) =>
    ({ live: 'live', starting: 'connecting', waiting: 'waiting', idle: 'off', unavailable: 'off' })[a.status.state];
  const levelPct = (id: string) => {
    const l = audioLevels[id];
    return l && Date.now() - l.at < 1500 ? Math.max(0, ((l.db + 60) / 60) * 100) : 0;
  };
</script>

{#if (manage && app.audioSupported) || app.audio.length}
  <h4>
    Audio
    {#if manage}<button class="icon" title="Add an audio source" aria-label="Add an audio source" onclick={() => open()}>＋</button>{/if}
  </h4>

  {#if editing === ''}
    {@render form()}
  {/if}

  <ul>
    {#each app.audio as a (a.id)}
      <li>
        <div class="src">
          <span class="dot {dotClass(a)}"></span>
          <span class="text">
            <span class="name">{a.name}</span>
            <span class="sub">{(a.input.deviceName || 'Default input').replace(/^App: /, '')}{a.input.channel != null ? ` · input ${a.input.channel + 1}` : ''} · {statusText(a)}</span>
            {#if a.talk}<span class="sub" class:err={a.status.talk === 'waiting'}>{talkText(a)}</span>{/if}
            {#if a.status.state === 'waiting' && a.status.detail}<span class="sub err">{a.status.detail}</span>{/if}
            {#if a.status.talk === 'waiting' && a.status.talkDetail}<span class="sub err">{a.status.talkDetail}</span>{/if}
            {#if a.status.state === 'live'}<span class="meter" aria-hidden="true"><span style:width="{levelPct(a.id)}%"></span></span>{/if}
          </span>
          <span class="actions">
            <button class="icon" class:on={listening === a.id} title={listening === a.id ? 'Close' : 'Listen'} aria-label="Listen to {a.name}" onclick={() => (listening = listening === a.id ? null : a.id)}>🎧</button>
            {#if manage}
              <button class="icon" title="Edit {a.name}" aria-label="Edit {a.name}" onclick={() => open(a)}>✎</button>
              <button class="icon" title="Remove {a.name}" aria-label="Remove {a.name}" onclick={() => confirmRemoveAudioSource(a)}>✕</button>
            {/if}
          </span>
        </div>
        {#if editing === a.id}{@render form()}{/if}
        {#if listening === a.id}<div class="player"><ListenView audioId={a.id} /></div>{/if}
      </li>
    {:else}
      {#if editing !== ''}<li class="dim hint">No audio sources. Add one with ＋ to send a feed from the booth to the crew.</li>{/if}
    {/each}
  </ul>
{/if}

{#snippet form()}
  <form onsubmit={submit}>
    <input placeholder="Name, e.g. Booth feed" bind:value={name} required />
    {#if inputs && !inputs.supported}
      <p class="small err">Audio sources work when the show runs on a Mac or Windows computer. This one can't capture sound.</p>
    {:else}
      <div class="dev">
        <select bind:value={device} aria-label="Audio input" disabled={listing && !choices.length}>
          <option value="">Default input{choices.find((d) => d.default) ? ` (${choices.find((d) => d.default)?.name})` : ''}</option>
          {#each groups as g (g.label)}
            <optgroup label={g.label}>
              {#each g.list as d (d.id)}<option value={d.id}>{d.name.replace(/^(App|Talk): /, '')}</option>{/each}
            </optgroup>
          {/each}
        </select>
        <button type="button" class="icon" title="Look for inputs again" aria-label="Look for inputs again" onclick={refreshInputs} disabled={listing}>↻</button>
      </div>
      {#if kind === 'input'}
        <select bind:value={channel} aria-label="Which input channel">
          <option value="">{channelCount > 1 ? `All ${channelCount} inputs, mixed` : 'Input 1'}</option>
          {#if channelCount > 1}
            {#each Array.from({ length: channelCount }, (_, i) => i) as i (i)}<option value={String(i)}>Input {i + 1} only</option>{/each}
          {/if}
        </select>
      {/if}
      <select bind:value={bitrate} aria-label="Sound quality">
        {#each QUALITIES as q (q.bitrate)}<option value={q.bitrate}>{q.label}</option>{/each}
      </select>
      {#if kind !== 'talk'}<label class="check"><input type="checkbox" bind:checked={talkOn} /> Also send it into TheaterTalk</label>{/if}
      {#if talkOn && kind !== 'talk'}
        <div class="talk">
          <input placeholder="TheaterTalk server address" bind:value={talkHost} required autocapitalize="off" autocorrect="off" spellcheck="false" />
          <input class="port" type="number" min="1" max="65535" bind:value={talkPort} aria-label="Port" />
        </div>
        <input placeholder="Channel, e.g. Booth feed" bind:value={talkChannel} required />
        <input type="password" placeholder={edited?.talk?.hasPassword ? 'Server password: saved, leave blank to keep' : 'Server password (if it has one)'} bind:value={talkPassword} />
        <p class="dim small">
          The feed joins that channel as “{name || 'the source name'}”. Anyone in the channel hears it in the TheaterTalk app, even with the phone
          locked, or in any Mumble app. Make the channel on the TheaterTalk server first. Sending to TheaterTalk keeps the input on all the time.
        </p>
      {/if}
      <p class="dim small">
        {#if kind === 'app'}
          What {chosen?.name.replace(/^App: /, '').replace(/ \(not open\)$/, '') ?? 'the app'} plays on {where}, while it keeps playing to its speakers as usual. The app's own volume sets the level.
          It works while the app is open. Needs macOS 14.2 (the first time, the Mac asks to allow recording system audio) or Windows 10 version 2004.
        {:else if kind === 'output'}
          Everything {where} plays on that output: QLab, music and system sounds together.
        {:else if kind === 'talk'}
          What's said in that talk channel, for TV screens and Listen panels (they listen; they can't talk). The server joins the channel as
          “{name || 'the source name'} (listening)”, muted.
        {:else if kind === 'tone'}
          A beep each second, to check that listening works.
        {:else}
          An input on {where}: an audio interface fed from the sound desk, for example. The first time, the Mac asks to allow microphone access.
        {/if}
        It turns on only while someone listens.
      </p>
    {/if}
    <div class="row">
      <button type="button" onclick={() => (editing = null)}>Cancel</button>
      <button class="primary" type="submit" disabled={busy || inputs?.supported === false}>{editing ? 'Save' : 'Add'}</button>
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
  .src { display: flex; gap: 10px; align-items: baseline; padding: 8px; }
  .text { display: flex; flex-direction: column; min-width: 0; flex: 1; gap: 1px; }
  .name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { font-size: 12px; color: var(--dim); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .err { color: var(--bad); white-space: normal; }
  .actions { display: flex; flex: none; }
  .actions .icon { padding: 2px 6px; font-size: 13px; color: var(--dim); }
  .actions .icon:hover, .actions .icon.on { color: var(--text); }
  .meter { display: block; height: 4px; margin-top: 4px; border-radius: 2px; background: rgba(255, 255, 255, 0.1); overflow: hidden; }
  .meter span { display: block; height: 100%; background: #3c8a2e; transition: width 0.2s; }
  .player { margin: 0 8px 8px; border: 1px solid #2c2c30; border-radius: 6px; }
  .hint { padding: 6px 8px; font-size: 13px; }
  .dev, .talk { display: flex; gap: 4px; align-items: center; }
  .dev select, .talk input:first-child { flex: 1; min-width: 0; }
  .port { width: 80px; }
  .check { display: flex; gap: 6px; align-items: center; font-size: 13px; }
</style>
