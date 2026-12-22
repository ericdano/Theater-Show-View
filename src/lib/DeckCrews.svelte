<!--
  The show's Deck Crews: the crews who take Deck Crew cues in the script
  (A, B…), each with an optional name ("SL deck", "Fly rail") and a colour
  used for its cues in the script and its card in Stage view. Saved with the
  show. A crew that still has cues in the script can't be removed.
-->
<script lang="ts">
  import { untrack } from 'svelte';
  import { app, saveCrews } from './store.svelte';
  import type { Crew } from './types';

  let { onclose }: { onclose: () => void } = $props();

  let crews = $state<Crew[]>(untrack(() => app.crews.map((c) => ({ ...c }))));
  let problem = $state('');
  let busy = $state(false);

  const COLOURS = ['#4aa3ff', '#f0a03c', '#5cc46a', '#d070d0', '#e8d44a', '#4ad0c8', '#ff6f61', '#a68cff'];
  const used = (letter: string) => app.marks.filter((m) => m.deviceKind === 'crew' && (m.crew || 'A') === letter).length;

  function add() {
    const letter = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').find((l) => !crews.some((c) => c.letter === l));
    if (!letter) return;
    const colour = COLOURS.find((k) => !crews.some((c) => c.colour === k)) ?? COLOURS[crews.length % COLOURS.length];
    crews.push({ letter, name: '', colour });
  }

  async function save() {
    problem = '';
    busy = true;
    const r = await saveCrews($state.snapshot(crews));
    busy = false;
    if (!r) return void (problem = app.error || 'Not saved: try again.');
    onclose();
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') onclose();
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="veil" onclick={onclose}></div>
<div class="pop" role="dialog" aria-label="Deck Crews" tabindex="-1" onkeydown={key}>
  <header>
    <strong>Deck Crews</strong>
    <button class="icon" aria-label="Close" onclick={onclose}>✕</button>
  </header>
  <p class="dim small">Who takes the Deck Crew cues. Each crew's cues and notes show in its colour; a Stage view notes panel can show just some crews.</p>
  <div class="rows">
    {#each crews as c, i (c.letter)}
      <div class="row">
        <input type="color" bind:value={c.colour} aria-label="Crew {c.letter} colour" title="Colour" />
        <b style:color={c.colour}>{c.letter}</b>
        <input bind:value={c.name} maxlength="30" placeholder="Name, e.g. SL deck" aria-label="Crew {c.letter} name" />
        <button
          class="icon"
          disabled={crews.length === 1 || used(c.letter) > 0}
          title={used(c.letter) ? `Crew ${c.letter} has ${used(c.letter)} cue${used(c.letter) === 1 ? '' : 's'} in the script` : 'Remove this crew'}
          aria-label="Remove crew {c.letter}"
          onclick={() => crews.splice(i, 1)}>✕</button
        >
      </div>
    {/each}
  </div>
  {#if crews.length < 26}<button class="add" onclick={add}>＋ Add a crew</button>{/if}
  {#if problem}<p class="problem">{problem}</p>{/if}
  <footer>
    <span class="grow"></span>
    <button onclick={onclose}>Cancel</button>
    <button class="primary" disabled={busy} onclick={save}>Save</button>
  </footer>
</div>

<style>
  .veil { position: fixed; inset: 0; z-index: 30; background: rgba(0, 0, 0, 0.35); }
  .pop {
    position: fixed; z-index: 31; left: 50%; top: 12vh; transform: translateX(-50%); width: min(380px, calc(100vw - 24px)); max-height: 76vh;
    overflow-y: auto; display: flex; flex-direction: column; gap: 10px; padding: 12px 14px; background: var(--bg2); border: 1px solid #3a3a3e;
    border-radius: 10px; box-shadow: 0 12px 32px rgba(0, 0, 0, 0.6);
  }
  header, footer { display: flex; align-items: center; gap: 6px; }
  header strong { flex: 1; }
  .rows { display: flex; flex-direction: column; gap: 6px; }
  .row { display: flex; align-items: center; gap: 8px; }
  .row b { width: 1.2em; text-align: center; font-size: 16px; }
  .row input:not([type='color']) { flex: 1; min-width: 0; }
  input[type='color'] { width: 32px; height: 28px; padding: 0; border: none; background: none; cursor: pointer; }
  .add { align-self: flex-start; background: none; border: none; color: var(--accent); padding: 2px 0; }
  .small { font-size: 12px; margin: 0; }
  .grow { flex: 1; }
  .problem { color: var(--bad); font-size: 13px; margin: 0; }
</style>
