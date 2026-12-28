<!--
  Talk in the device list: the show's intercom, built into the Theater Show
  View server. Everyone sees the channels and who is on them (and who is
  talking); this computer can join, hold to talk (the button, or the talk key
  set in Settings), move between channels, listen to other channels too, and
  send messages, and flash someone's screen (the call light). With the edit passcode: the all call (every channel at once),
  add, rename and remove channels, and mute or remove people.
  TheaterTalk and other Mumble apps join the same channels.
-->
<script lang="ts">
  import {
    accelName, allCall, app, callLight, openPanel, joinTalk, talkListen, keyName, pushToTalk, talkGlobalKey, talkAction, talkAddChannel, talkKey, talkKickUser, talkMuteUser, talkRemoveChannel,
    talkRenameChannel, confirmAction, talkPerson, setTalkPerson,
  } from './store.svelte';
  import type { IntercomUser } from './types';

  let { manage }: { manage: boolean } = $props();

  let shut = $state(localStorage.getItem('cueview.talkShut') === '1');
  let message = $state('');
  let newChannel = $state('');
  let renaming = $state<number | null>(null);
  let renameTo = $state('');

  const ic = $derived(app.intercom);
  const t = $derived(app.talk);
  const on = $derived(t.state === 'connected' || t.state === 'reconnecting');
  const top = $derived(ic?.channels.find((c) => c.parent == null));
  const channels = $derived(ic?.channels.filter((c) => c.parent != null) ?? []);
  const inChannel = (id: number) => (ic?.users ?? []).filter((u) => u.channel === id);
  const mine = (u: IntercomUser) => on && u.session === t.ownSession;
  const hearing = (id: number) => on && (t.listening ?? []).includes(id);

  function toggle() {
    shut = !shut;
    localStorage.setItem('cueview.talkShut', shut ? '1' : '0');
  }

  function join(id: number) {
    if (on && t.ownChannel !== id) void talkAction('join', { channel: id });
  }

  async function send(e: Event) {
    e.preventDefault();
    const text = message.trim();
    if (!text) return;
    message = '';
    await talkAction('message', { text });
  }

  async function addChannel(e: Event) {
    e.preventDefault();
    if (!newChannel.trim()) return;
    await talkAddChannel(newChannel.trim());
    newChannel = '';
  }

  async function rename(e: Event) {
    e.preventDefault();
    if (renaming != null && renameTo.trim()) await talkRenameChannel(renaming, renameTo.trim());
    renaming = null;
  }

  async function removeChannel(id: number, name: string) {
    if (await confirmAction(`Remove the talk channel “${name}”? Anyone in it moves to ${top?.name ?? 'the top channel'}.`, 'Remove')) {
      await talkRemoveChannel(id);
    }
  }

  async function kick(u: IntercomUser) {
    if (await confirmAction(`Remove ${u.name} from talk? They can join again.`, 'Remove')) await talkKickUser(u.session);
  }

  const since = (at: number) => new Date(at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
</script>

{#if ic || app.status?.talk}
  <h4>
    <button class="fold" onclick={toggle} aria-expanded={!shut}>{shut ? '▸' : '▾'} Talk</button>
    {#if ic?.running}
      <button
        class="big"
        class:on={app.panel?.kind === 'talk' && !app.scriptOpen}
        title="Show talk in the middle"
        aria-label="Show talk in the middle"
        onclick={() => openPanel({ kind: 'talk' })}>⤢</button
      >
    {/if}
    <span class="grow"></span>
    {#if on}
      <span class="live" class:tx={t.transmitting}>{t.transmitting ? 'talking' : t.state === 'reconnecting' ? 'reconnecting…' : 'on'}</span>
    {/if}
  </h4>

  {#if !shut}
    {#if !ic}
      <p class="hint dim">This server doesn't have talk: it needs Theater Show View 2.7 or later.</p>
    {:else if !ic.running}
      <p class="hint dim">
        {#if ic.error}<span class="err">{ic.error}</span>{:else if app.status?.settings.mode === 'standalone'}Talk runs while this computer shares: Settings ▸ Share.{:else}Talk is off on the server.{/if}
      </p>
    {:else}
      {#snippet person(u: IntercomUser)}
        <li class="user" class:me={mine(u)}>
          <span class="dot" class:talking={u.talking} title={u.talking ? 'Talking' : ''}></span>
          <span class="uname" title={u.client}>{u.name}{mine(u) ? ' (you)' : ''}</span>
          {#if u.serverMuted}<span class="flag" title="Muted by the show's operator">muted</span>
          {:else if u.deafened}<span class="flag" title="Not listening">deaf</span>
          {:else if u.muted}<span class="flag" title="Muted">muted</span>{/if}
          {#if on && !mine(u)}
            <button class="icon call" title="Call light: flash {u.name}'s screen" aria-label="Call light for {u.name}" onclick={() => callLight({ session: u.session })}>💡</button>
          {/if}
          {#if manage && !mine(u)}
            <span class="actions">
              <button class="icon" title={u.serverMuted ? `Let ${u.name} talk` : `Mute ${u.name}`} aria-label={u.serverMuted ? `Let ${u.name} talk` : `Mute ${u.name}`} onclick={() => talkMuteUser(u.session, !u.serverMuted)}>{u.serverMuted ? '🔇' : '🔈'}</button>
              <button class="icon" title="Remove {u.name} from talk" aria-label="Remove {u.name} from talk" onclick={() => kick(u)}>✕</button>
            </span>
          {/if}
        </li>
      {/snippet}

      {#snippet channel(id: number, name: string, editable: boolean)}
        <li class="chan" class:here={on && t.ownChannel === id}>
          {#if renaming === id}
            <form class="rename" onsubmit={rename}>
              <!-- svelte-ignore a11y_autofocus -->
              <input bind:value={renameTo} autofocus aria-label="Channel name" onblur={rename} />
            </form>
          {:else}
            <button class="cname" disabled={!on} onclick={() => join(id)} title={on ? (t.ownChannel === id ? "You're here" : `Move to ${name}`) : ''}>
              {name}
            </button>
            {#if on && t.ownChannel !== id}
              <button
                class="icon ear"
                class:hearing={hearing(id)}
                aria-pressed={hearing(id)}
                title={hearing(id) ? `Stop listening to ${name}` : `Listen to ${name} too`}
                aria-label={hearing(id) ? `Stop listening to ${name}` : `Listen to ${name} too`}
                onclick={() => talkListen(id, !hearing(id))}>👂</button
              >
            {/if}
            {#if manage && editable}
              <span class="actions">
                <button class="icon" title="Rename {name}" aria-label="Rename {name}" onclick={() => ((renaming = id), (renameTo = name))}>✎</button>
                <button class="icon" title="Remove {name}" aria-label="Remove {name}" onclick={() => removeChannel(id, name)}>✕</button>
              </span>
            {/if}
          {/if}
        </li>
        {#each inChannel(id) as u (u.session)}{@render person(u)}{/each}
      {/snippet}

      <ul>
        {#if top}{@render channel(top.id, top.name, false)}{/if}
        {#each channels as c (c.id)}{@render channel(c.id, c.name, true)}{/each}
      </ul>

      {#if manage}
        <form class="add" onsubmit={addChannel}>
          <input bind:value={newChannel} placeholder="New channel" aria-label="New talk channel" />
          <button disabled={!newChannel.trim()}>Add</button>
        </form>
      {/if}

      {#if app.status?.talk}
        {#if on}
          <button
            class="ptt"
            class:tx={t.transmitting && !t.allCall}
            disabled={t.selfMute || t.selfDeaf || t.serverMuted || t.state !== 'connected'}
            onpointerdown={(e) => (e.currentTarget.setPointerCapture(e.pointerId), pushToTalk(true))}
            onpointerup={() => pushToTalk(false)}
            onpointercancel={() => pushToTalk(false)}
            onlostpointercapture={() => pushToTalk(false)}
            onkeydown={(e) => (e.key === ' ' || e.key === 'Enter') && !e.repeat && (e.preventDefault(), pushToTalk(true))}
            onkeyup={(e) => (e.key === ' ' || e.key === 'Enter') && pushToTalk(false)}
          >
            {t.serverMuted ? 'Muted by the operator' : t.transmitting && !t.allCall ? 'Talking…' : 'Hold to talk'}
            {#if !t.serverMuted && app.status?.globalKeys}<span class="key">or hold {keyName(talkKey.key)}{#if talkGlobalKey.key} ({accelName(talkGlobalKey.key)} anywhere){/if}</span>{/if}
          </button>
          {#if manage}
            <button
              class="allcall"
              class:tx={t.allCall && t.transmitting}
              disabled={t.selfMute || t.selfDeaf || t.serverMuted || t.state !== 'connected'}
              title="Hold to talk to every channel at once"
              onpointerdown={(e) => (e.currentTarget.setPointerCapture(e.pointerId), allCall(true))}
              onpointerup={() => allCall(false)}
              onpointercancel={() => allCall(false)}
              onlostpointercapture={() => allCall(false)}
              onkeydown={(e) => (e.key === ' ' || e.key === 'Enter') && !e.repeat && (e.preventDefault(), allCall(true))}
              onkeyup={(e) => (e.key === ' ' || e.key === 'Enter') && allCall(false)}
            >
              {t.allCall && t.transmitting ? 'All call…' : 'Hold for all call'}
            </button>
          {/if}
          <div class="row">
            <button class:on={t.selfMute} onclick={() => talkAction('mute', { on: !t.selfMute })} title="Stop sending (you still hear)">{t.selfMute ? 'Unmute' : 'Mute'}</button>
            <button class:on={t.selfDeaf} onclick={() => talkAction('deaf', { on: !t.selfDeaf })} title="Stop hearing talk">{t.selfDeaf ? 'Listen' : 'Deafen'}</button>
            <button onclick={() => talkAction('disconnect')}>Leave</button>
          </div>
          {#if t.state === 'reconnecting'}<p class="hint err">Reconnecting: {t.error}</p>{/if}
          {#if t.notice}<p class="hint warn">{t.notice}</p>{/if}

          <div class="msgs" aria-live="polite">
            {#each app.talkMessages.slice(-8) as m (m.at + m.sender + m.text)}
              <p><span class="dim">{since(m.at)}</span> <b>{m.sender}</b>{m.private ? ' (to you)' : ''}: {m.text}</p>
            {/each}
          </div>
          <form class="add" onsubmit={send}>
            <input bind:value={message} placeholder="Message this channel" aria-label="Message this channel" />
            <button disabled={!message.trim()}>Send</button>
          </form>
        {:else}
          <label class="person">Your name <input value={talkPerson.name} oninput={(e) => setTalkPerson(e.currentTarget.value)} placeholder="e.g. Eric" autocomplete="name" /></label>
          <button class="join" onclick={joinTalk} disabled={t.state === 'connecting'}>{t.state === 'connecting' ? 'Joining…' : 'Join talk'}</button>
          {#if t.error}<p class="hint err">{t.error}</p>{/if}
        {/if}
      {:else}
        <p class="hint dim">To talk from a phone or tablet, use TheaterTalk (or any Mumble app): it finds this server on the network.</p>
      {/if}
    {/if}
  {/if}
{/if}

<style>
  h4 { display: flex; justify-content: space-between; align-items: center; margin: 18px 12px 4px; color: var(--dim); font-weight: 500; font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em; }
  .big { background: none; border: none; padding: 0 6px; color: inherit; font-size: 14px; cursor: pointer; }
  .big:hover, .big.on { color: var(--accent); }
  .grow { flex: 1; }
  .fold { background: none; border: none; padding: 0; color: inherit; font: inherit; text-transform: inherit; letter-spacing: inherit; cursor: pointer; }
  .live { text-transform: none; letter-spacing: 0; color: #5cc46a; }
  .live.tx { color: #ff6b5a; font-weight: 600; }
  ul { list-style: none; margin: 0; padding: 0 6px; }
  .chan { display: flex; align-items: center; }
  .cname { flex: 1; text-align: left; background: none; border: none; padding: 5px 8px; font-weight: 600; font-size: 13px; color: var(--text); border-radius: 4px; cursor: pointer; }
  .cname:disabled { cursor: default; opacity: 1; }
  .chan.here .cname { background: rgba(74, 158, 255, 0.18); }
  .cname:not(:disabled):hover { background: rgba(255, 255, 255, 0.06); }
  .user { display: flex; align-items: center; gap: 6px; padding: 2px 8px 2px 20px; font-size: 13px; }
  .user.me .uname { font-weight: 600; }
  .uname { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .dot { flex: none; width: 8px; height: 8px; border-radius: 50%; background: rgba(255, 255, 255, 0.2); }
  .dot.talking { background: #5cc46a; box-shadow: 0 0 6px #5cc46a; }
  .flag { font-size: 11px; color: var(--dim); }
  .actions { display: flex; flex: none; }
  .actions .icon { padding: 2px 6px; font-size: 13px; color: var(--dim); }
  .actions .icon:hover { color: var(--text); }
  .add, .rename { display: flex; gap: 4px; padding: 4px 8px; }
  .add input, .rename input { flex: 1; min-width: 0; }
  .ptt { display: flex; flex-direction: column; align-items: center; gap: 2px; width: calc(100% - 16px); margin: 8px 8px 4px; padding: 14px 8px; font-size: 16px; font-weight: 600; border-radius: 10px; user-select: none; touch-action: none; -webkit-user-select: none; }
  .ptt.tx { background: #b3261e; border-color: #ff6b5a; color: #fff; }
  .allcall { width: calc(100% - 16px); margin: 0 8px 6px; padding: 8px; font-weight: 600; border-radius: 8px; user-select: none; touch-action: none; -webkit-user-select: none; }
  .allcall.tx { background: #b36b00; border-color: #ffb13c; color: #fff; }
  .call { flex: none; padding: 2px 4px; font-size: 12px; opacity: 0.35; background: none; border: none; cursor: pointer; }
  .call:hover { opacity: 1; }
  .ear { flex: none; padding: 2px 6px; font-size: 12px; opacity: 0.35; background: none; border: none; cursor: pointer; }
  .ear:hover, .ear.hearing { opacity: 1; }
  .ptt .key { font-size: 11px; font-weight: 400; opacity: 0.7; }
  .join { width: calc(100% - 16px); margin: 6px 8px; }
  .person { display: flex; align-items: center; gap: 6px; margin: 6px 8px 0; font-size: 12px; color: var(--dim); }
  .person input { flex: 1; min-width: 0; }
  .row { display: flex; gap: 4px; padding: 0 8px; }
  .row button { flex: 1; }
  .row button.on { background: rgba(255, 107, 90, 0.25); }
  .msgs { padding: 4px 8px; font-size: 12px; }
  .msgs p { margin: 2px 0; overflow-wrap: anywhere; }
  .hint { padding: 4px 8px; font-size: 12px; margin: 0; }
  .err { color: var(--bad); }
  .warn { color: #e6b13c; }
</style>
