<script lang="ts">
  import Modal from './Modal.svelte';
  import { t } from '../lib/i18n.svelte';
  import { formatMode } from '../lib/util';

  let {
    target,
    initialMode = 0o644,
    hasDir = false,
    close,
  }: {
    target: string;
    initialMode?: number;
    hasDir?: boolean;
    close: (v: { mode: number; recursive: boolean } | null) => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let mode = $state(initialMode & 0o777);
  // svelte-ignore state_referenced_locally
  let octal = $state((initialMode & 0o777).toString(8).padStart(3, '0'));
  let recursive = $state(false);

  const validOctal = $derived(/^[0-7]{3,4}$/.test(octal.trim()));

  function toggle(bit: number) {
    mode = mode ^ bit;
    octal = mode.toString(8).padStart(3, '0');
  }

  function onOctalInput(v: string) {
    octal = v;
    if (/^[0-7]{3,4}$/.test(v.trim())) {
      mode = parseInt(v.trim(), 8) & 0o7777;
    }
  }

  function submit() {
    if (!validOctal) return;
    close({ mode: parseInt(octal.trim(), 8) & 0o7777, recursive });
  }

  const groups = [
    { labelKey: 'chmod.owner' as const, shift: 6 },
    { labelKey: 'chmod.group' as const, shift: 3 },
    { labelKey: 'chmod.others' as const, shift: 0 },
  ];
</script>

<Modal title={t('chmod.title')} onclose={() => close(null)} width={400}>
  <form onsubmit={(e) => (e.preventDefault(), submit())}>
    <p class="target ellipsis" title={target}>{target}</p>
    <table class="grid">
      <thead>
        <tr>
          <th></th>
          <th>{t('chmod.read')}</th>
          <th>{t('chmod.write')}</th>
          <th>{t('chmod.exec')}</th>
        </tr>
      </thead>
      <tbody>
        {#each groups as g}
          <tr>
            <td class="lbl">{t(g.labelKey)}</td>
            <td><input type="checkbox" checked={!!(mode & (4 << g.shift))} onchange={() => toggle(4 << g.shift)} /></td>
            <td><input type="checkbox" checked={!!(mode & (2 << g.shift))} onchange={() => toggle(2 << g.shift)} /></td>
            <td><input type="checkbox" checked={!!(mode & (1 << g.shift))} onchange={() => toggle(1 << g.shift)} /></td>
          </tr>
        {/each}
      </tbody>
    </table>

    <div class="octal-row">
      <label class="field inline-field">
        <span>{t('chmod.octal')}</span>
        <input
          type="text"
          class="mono octal-input"
          value={octal}
          oninput={(e) => onOctalInput((e.currentTarget as HTMLInputElement).value)}
          maxlength="4"
        />
      </label>
      <span class="mono sym">{formatMode(mode)}</span>
    </div>

    {#if hasDir}
      <label class="rec">
        <input type="checkbox" bind:checked={recursive} />
        <span>{t('chmod.recursive')}</span>
      </label>
    {/if}
    <button type="submit" hidden aria-label="submit"></button>
  </form>

  {#snippet footer()}
    <button onclick={() => close(null)}>{t('common.cancel')}</button>
    <button class="primary" disabled={!validOctal} onclick={submit}>{t('common.ok')}</button>
  {/snippet}
</Modal>

<style>
  .target {
    margin: 0 0 10px;
    font-weight: 600;
  }
  .grid {
    width: 100%;
    border-collapse: collapse;
    margin-bottom: 12px;
  }
  .grid th,
  .grid td {
    text-align: center;
    padding: 4px 6px;
  }
  .grid th {
    color: var(--muted);
    font-weight: normal;
  }
  .grid .lbl {
    text-align: left;
    color: var(--fg);
  }
  .octal-row {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 8px;
  }
  .inline-field {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
  }
  .octal-input {
    width: 64px;
    text-align: center;
  }
  .sym {
    color: var(--muted);
  }
  .rec {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-top: 4px;
  }
</style>
