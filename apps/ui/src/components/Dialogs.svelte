<script lang="ts">
  import { dialogs, toasts, menu } from '../lib/dialogs.svelte';
  import Icon from './Icon.svelte';

  function place(el: HTMLElement, pos: { x: number; y: number }) {
    const r = el.getBoundingClientRect();
    el.style.left = `${Math.max(2, Math.min(pos.x, innerWidth - r.width - 4))}px`;
    el.style.top = `${Math.max(2, Math.min(pos.y, innerHeight - r.height - 4))}px`;
  }
</script>

{#each dialogs.stack as d (d.id)}
  <d.component {...d.props} close={(v: unknown) => dialogs.close(d.id, v)} />
{/each}

{#if menu.state}
  {@const m = menu.state}
  <div class="menu-backdrop" role="presentation" onmousedown={() => menu.hide()} oncontextmenu={(e) => (e.preventDefault(), menu.hide())}></div>
  <div class="menu" role="menu" use:place={m} style:left="{m.x}px" style:top="{m.y}px">
    {#each m.items as it}
      {#if it.separator}
        <hr />
      {:else}
        <button
          role="menuitem"
          class:danger-item={it.danger}
          disabled={it.disabled}
          onclick={() => (menu.hide(), it.action?.())}>{it.label}</button
        >
      {/if}
    {/each}
  </div>
{/if}

<div class="toasts" aria-live="polite">
  {#each toasts.items as tst (tst.id)}
    <div class="toast {tst.kind}" role="status">
      <span class="ico"><Icon name={tst.kind === 'error' ? 'alert' : tst.kind === 'success' ? 'check' : 'refresh'} size={14} /></span>
      <span class="txt">{tst.text}</span>
      <button class="icon" aria-label="close" onclick={() => toasts.dismiss(tst.id)}><Icon name="x" size={12} /></button>
    </div>
  {/each}
</div>

<style>
  .menu-backdrop {
    position: fixed;
    inset: 0;
    z-index: 200;
  }
  .menu {
    position: fixed;
    z-index: 201;
    min-width: 170px;
    background: var(--widget);
    border: 1px solid var(--border);
    box-shadow: 0 2px 10px var(--shadow);
    border-radius: 4px;
    padding: 4px 0;
    display: flex;
    flex-direction: column;
  }
  .menu button {
    background: none;
    text-align: left;
    border-radius: 0;
    padding: 4px 16px;
    color: var(--fg);
  }
  .menu button:hover:not(:disabled) {
    background: var(--sel);
    color: var(--sel-fg);
  }
  .menu .danger-item {
    color: var(--danger);
  }
  hr {
    border: 0;
    border-top: 1px solid var(--border);
    margin: 4px 0;
    width: 100%;
  }
  .toasts {
    position: fixed;
    right: 10px;
    bottom: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    z-index: 300;
    max-width: min(420px, 92vw);
  }
  .toast {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 4px;
    background: var(--widget);
    border: 1px solid var(--border);
    border-left: 3px solid var(--link);
    box-shadow: 0 2px 8px var(--shadow);
  }
  .toast.error {
    border-left-color: var(--danger);
  }
  .toast.success {
    border-left-color: var(--ok);
  }
  .txt {
    flex: 1;
    word-break: break-word;
    user-select: text;
  }
  .ico {
    padding-top: 2px;
  }
</style>
