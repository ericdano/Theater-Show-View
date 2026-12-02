<!--
  Drag handle between two panes. `vertical` handles resize widths (a bar you
  drag left/right); otherwise heights. `invert` when the resized pane is on the
  far side (right or bottom), so dragging toward it shrinks it.
  With `fraction`, `value` is a share (0–1) of the parent's size, so panes keep
  their proportions when the window is resized; otherwise it is in pixels.
-->
<script lang="ts">
  let {
    value = $bindable(),
    vertical = true,
    invert = false,
    min = 160,
    maxFraction = 0.75,
    fraction = false,
    reset,
    label = 'Drag to resize, double-click to reset',
  }: {
    value: number;
    vertical?: boolean;
    invert?: boolean;
    min?: number;
    maxFraction?: number;
    fraction?: boolean;
    reset?: number;
    label?: string;
  } = $props();

  let bar: HTMLElement;
  let dragging = $state(false);

  function down(e: PointerEvent) {
    e.preventDefault();
    const start = vertical ? e.clientX : e.clientY;
    const startValue = value;
    const parent = bar.parentElement!.getBoundingClientRect();
    const size = vertical ? parent.width : parent.height;
    dragging = true;
    bar.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      const delta = (vertical ? ev.clientX : ev.clientY) - start;
      const signed = invert ? -delta : delta;
      value = fraction
        ? clamp(startValue + signed / size)
        : Math.round(Math.min(size * maxFraction, Math.max(min, startValue + signed)));
    };
    const up = () => {
      dragging = false;
      bar.removeEventListener('pointermove', move);
      bar.removeEventListener('pointerup', up);
      bar.removeEventListener('pointercancel', up);
    };
    bar.addEventListener('pointermove', move);
    bar.addEventListener('pointerup', up);
    bar.addEventListener('pointercancel', up);
  }

  /** Fraction mode: `min` is the smallest share, `maxFraction` the largest. */
  function clamp(v: number) {
    return Math.min(maxFraction, Math.max(min, Math.round(v * 1000) / 1000));
  }

  function key(e: KeyboardEvent) {
    const step = fraction ? (e.shiftKey ? 0.1 : 0.02) : e.shiftKey ? 40 : 10;
    const grow = vertical ? (invert ? 'ArrowLeft' : 'ArrowRight') : invert ? 'ArrowUp' : 'ArrowDown';
    const shrink = vertical ? (invert ? 'ArrowRight' : 'ArrowLeft') : invert ? 'ArrowDown' : 'ArrowUp';
    if (e.key === grow) value = fraction ? clamp(value + step) : value + step;
    else if (e.key === shrink) value = fraction ? clamp(value - step) : Math.max(min, value - step);
    else return;
    e.preventDefault();
  }
</script>

<!-- A focusable separator is the ARIA "window splitter" pattern (arrow keys resize). -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  bind:this={bar}
  class="split"
  class:vertical
  class:dragging
  role="separator"
  aria-orientation={vertical ? 'vertical' : 'horizontal'}
  aria-valuenow={value}
  aria-valuemin={min}
  aria-label={label}
  tabindex="0"
  title={label}
  onpointerdown={down}
  ondblclick={() => reset != null && (value = reset)}
  onkeydown={key}
></div>

<style>
  .split { flex: none; background: var(--line); position: relative; z-index: 2; touch-action: none; }
  .split.vertical { width: 1px; cursor: col-resize; }
  .split:not(.vertical) { height: 1px; cursor: row-resize; }
  /* Wider invisible grab area around the 1px line. */
  .split::after { content: ''; position: absolute; inset: 0; }
  .split.vertical::after { left: -4px; right: -4px; }
  .split:not(.vertical)::after { top: -4px; bottom: -4px; }
  .split:hover, .split.dragging, .split:focus-visible { background: var(--accent); outline: none; }
</style>
