<script lang="ts">
  import { dialogs, toasts, menu } from '../lib/dialogs.svelte';
  import Icon from './Icon.svelte';

  function place(el: HTMLElement, pos: { x: number; y: number }) {
    const r = el.getBoundingClientRect();
    el.style.left = `${Math.max(2, Math.min(pos.x, innerWidth - r.width - 4))}px`;
    el.style.top = `${Math.max(2, Math.min(pos.y, innerHeight - r.height - 4))}px`;
    const restore = document.activeElement as HTMLElement | null;
    el.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus();
    return {
      destroy() {
        if (restore && document.contains(restore)) restore.focus();
      },
    };
  }

  function onMenuKey(e: KeyboardEvent) {
    const items = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    let next = -1;
    if (e.key === 'ArrowDown') next = (i + 1) % items.length;
    else if (e.key === 'ArrowUp') next = (i - 1 + items.length) % items.length;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = items.length - 1;
    else if (e.key === 'Escape' || e.key === 'Tab') {
      e.preventDefault();
      menu.hide();
      return;
    } else return;
    e.preventDefault();
    items[next]?.focus();
  }
</script>

{#each dialogs.stack as d (d.id)}
  <d.component {...d.props} close={(v: unknown) => dialogs.close(d.id, v)} />
{/each}

{#if menu.state}
  {@const m = menu.state}
  <div class="menu-backdrop" role="presentation" onmousedown={() => menu.hide()} oncontextmenu={(e) => (e.preventDefault(), menu.hide())}></div>
  <!-- svelte-ignore a11y_interactive_supports_focus -->
  <div class="menu" role="menu" tabindex="-1" use:place={m} style:left="{m.x}px" style:top="{m.y}px" onkeydown={onMenuKey}>
    {#each m.items as it}
      {#if it.separator}
        <hr />
      {:else if it.header}
        <div class="header">{it.label}</div>
      {:else}
        <button role="menuitem" class:danger-item={it.danger} disabled={it.disabled} onclick={() => (menu.hide(), it.action?.())}>
          <span class="mi" aria-hidden="true">
            {#if it.checked}<Icon name="check" size={13} />{:else if it.icon}<Icon name={it.icon} size={14} />{/if}
          </span>
          <span class="ml ellipsis">{it.label}{#if it.detail}<span class="md">{it.detail}</span>{/if}</span>
          {#if it.shortcut}<kbd aria-hidden="true">{it.shortcut}</kbd>{/if}
        </button>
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
    min-width: 200px;
    max-width: min(360px, 92vw);
    max-height: 80vh;
    overflow-y: auto;
    background: var(--widget);
    border: 1px solid var(--border);
    box-shadow: 0 2px 10px var(--shadow);
    border-radius: 4px;
    padding: 4px 0;
    display: flex;
    flex-direction: column;
    outline: none;
  }
  .menu button {
    display: flex;
    align-items: center;
    gap: 6px;
    background: none;
    text-align: left;
    border-radius: 0;
    padding: 4px 12px 4px 6px;
    color: var(--fg);
  }
  .menu button:hover:not(:disabled),
  .menu button:focus-visible {
    background: var(--sel);
    color: var(--sel-fg);
    outline: none;
  }
  .menu .danger-item {
    color: var(--danger);
  }
  .mi {
    width: 16px;
    display: inline-flex;
    justify-content: center;
    flex: none;
    opacity: 0.85;
  }
  .ml {
    flex: 1;
    min-width: 0;
  }
  .md {
    margin-left: 8px;
    opacity: 0.6;
    font-size: 0.92em;
  }
  kbd {
    flex: none;
    margin-left: 16px;
    font-family: inherit;
    font-size: 0.9em;
    opacity: 0.6;
  }
  .header {
    padding: 4px 12px 2px 28px;
    font-size: 0.85em;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    opacity: 0.6;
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
