<!--
  Talk on a Stage view board: who is on each channel, lit while they talk,
  and (in the app) a big button to hold to talk, and a call light for each
  person, to flash their screen. TV screens
  show who is talking; to hear a channel there, add a Listen panel for it.
-->
<script lang="ts">
  import { app, callLight, joinTalk, pushToTalk, setTalkPerson, talkPerson } from './store.svelte';

  let { kiosk = false }: { kiosk?: boolean } = $props();

  const ic = $derived(app.intercom);
  const t = $derived(app.talk);
  const on = $derived(t.state === 'connected' || t.state === 'reconnecting');
  const canTalk = $derived(!kiosk && !!app.status?.talk);
  const channels = $derived((ic?.channels ?? []).filter((c) => c.parent != null || (ic?.users ?? []).some((u) => u.channel === c.id)));
  const people = (id: number) => (ic?.users ?? []).filter((u) => u.channel === id);
  const here = $derived(on ? ic?.channels.find((c) => c.id === t.ownChannel)?.name : undefined);
</script>

<div class="talk">
  {#if !ic?.running}
    <p class="dim empty">{ic ? 'Talk is off on the server.' : "This server doesn't have talk."}</p>
  {:else}
    <ul class="chans">
      {#each channels as c (c.id)}
        {@const ps = people(c.id)}
        <li class:busy={ps.some((u) => u.talking)} class:mine={on && t.ownChannel === c.id}>
          <span class="cname">{c.name}</span>
          <span class="who">
            {#each ps as u (u.session)}
              <span class="person" class:talking={u.talking} class:quiet={u.muted || u.deafened || u.serverMuted}
                >{u.name}{#if canTalk && on && u.session !== t.ownSession}<button
                    class="call"
                    title="Call light: flash {u.name}'s screen"
                    aria-label="Call light for {u.name}"
                    onclick={() => callLight({ session: u.session })}>💡</button
                  >{/if}</span
              >
            {:else}
              <span class="dim">—</span>
            {/each}
          </span>
        </li>
      {/each}
    </ul>
    {#if canTalk}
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
          {t.serverMuted ? 'Muted by the operator' : t.selfMute ? 'Muted' : t.transmitting && !t.allCall ? 'Talking…' : 'Hold to talk'}
          {#if here}<span class="sub">{here}</span>{/if}
        </button>
      {:else}
        <label class="me">Your name <input value={talkPerson.name} oninput={(e) => setTalkPerson(e.currentTarget.value)} placeholder="e.g. Eric" autocomplete="name" /></label>
        <button class="ptt" onclick={joinTalk} disabled={t.state === 'connecting'}>{t.state === 'connecting' ? 'Joining…' : 'Join talk'}</button>
        {#if t.error}<p class="err">{t.error}</p>{/if}
      {/if}
    {/if}
  {/if}
</div>

<style>
  .talk { display: flex; flex-direction: column; gap: 8px; height: 100%; min-height: 0; padding: 6px; box-sizing: border-box; }
  .chans { flex: 1; min-height: 0; overflow: auto; list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  li { display: flex; align-items: baseline; gap: 10px; padding: 4px 8px; border-radius: 6px; font-size: 1.05em; }
  li.mine { background: rgba(74, 158, 255, 0.15); }
  li.busy { background: rgba(92, 196, 106, 0.18); }
  .cname { flex: none; min-width: 7em; font-weight: 700; }
  .who { display: flex; flex-wrap: wrap; gap: 4px 12px; min-width: 0; }
  .person.talking { color: #5cc46a; font-weight: 700; text-shadow: 0 0 8px rgba(92, 196, 106, 0.6); }
  .person.quiet { opacity: 0.55; }
  .person { display: inline-flex; align-items: baseline; gap: 2px; }
  .call { padding: 0 4px; margin: 0; background: none; border: none; font-size: 0.9em; line-height: 1; cursor: pointer; text-shadow: none; }
  .me { display: flex; align-items: center; gap: 8px; color: var(--dim); }
  .me input { flex: 1; min-width: 0; }
  .ptt { flex: none; display: flex; flex-direction: column; align-items: center; gap: 2px; padding: 16px 8px; font-size: 1.3em; font-weight: 700; border-radius: 12px; user-select: none; touch-action: none; -webkit-user-select: none; }
  .ptt.tx { background: #b3261e; border-color: #ff6b5a; color: #fff; }
  .ptt .sub { font-size: 0.6em; font-weight: 400; opacity: 0.75; }
  .empty { margin: auto; text-align: center; }
  .err { margin: 0; color: var(--bad); font-size: 0.85em; }
</style>
