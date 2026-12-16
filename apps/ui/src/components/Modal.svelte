<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title,
    onclose,
    children,
    footer,
    width = 440,
  }: { title: string; onclose: () => void; children: Snippet; footer?: Snippet; width?: number } = $props();

  let dialog: HTMLDivElement;

  $effect(() => {
    const prev = document.activeElement as HTMLElement | null;
    // focus the first field, else the dialog itself
    const target = dialog.querySelector<HTMLElement>('input:not([type=checkbox]), select, textarea') ?? dialog;
    target.focus();
    if (target instanceof HTMLInputElement) target.select();
    return () => prev?.focus?.();
  });

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      onclose();
    } else if (e.key === 'Tab') {
      const f = [...dialog.querySelectorAll<HTMLElement>('input, select, textarea, button, [tabindex="0"]')].filter(
        (x) => !(x as HTMLInputElement).disabled && x.offsetParent !== null,
      );
      if (!f.length) return;
      const first = f[0];
      const last = f[f.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }
  }
</script>

<div class="backdrop" role="presentation" onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-label={title} tabindex="-1" bind:this={dialog} {onkeydown} style:width="min({width}px, 94vw)">
    <header>{title}</header>
    <div class="body">{@render children()}</div>
    {#if footer}<footer>{@render footer()}</footer>{/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.4);
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding-top: 8vh;
    z-index: 100;
  }
  .dialog {
    background: var(--widget);
    border: 1px solid var(--border);
    box-shadow: 0 4px 24px var(--shadow);
    border-radius: 4px;
    max-height: 84vh;
    display: flex;
    flex-direction: column;
    outline: none;
  }
  header {
    padding: 10px 14px;
    font-weight: 600;
    border-bottom: 1px solid var(--border);
  }
  .body {
    padding: 12px 14px;
    overflow: auto;
    min-height: 0;
  }
  footer {
    padding: 10px 14px;
    border-top: 1px solid var(--border);
    display: flex;
    gap: 8px;
    justify-content: flex-end;
  }
</style>
