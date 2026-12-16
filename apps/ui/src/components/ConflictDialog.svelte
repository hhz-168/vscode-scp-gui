<script lang="ts">
  import Modal from './Modal.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { ConflictInfo, ConflictPolicy } from '../lib/types';

  let {
    conflicts,
    total,
    close,
  }: { conflicts: ConflictInfo[]; total: number; close: (v: ConflictPolicy | null) => void } = $props();

  const shown = $derived(conflicts.slice(0, 6));
</script>

<Modal title={t('conflict.title')} onclose={() => close(null)}>
  <p>{t('conflict.message', { n: conflicts.length, total })}</p>
  <ul>
    {#each shown as c (c.name)}
      <li class="ellipsis" title={c.name}>{c.name}{c.src_kind === 'dir' ? '/' : ''}</li>
    {/each}
    {#if conflicts.length > shown.length}<li class="muted">{t('conflict.more', { n: conflicts.length - shown.length })}</li>{/if}
  </ul>
  {#snippet footer()}
    <button onclick={() => close(null)}>{t('common.cancel')}</button>
    <button onclick={() => close('skip')}>{t('conflict.skip')}</button>
    <button onclick={() => close('rename')}>{t('conflict.rename')}</button>
    <button class="primary" onclick={() => close('overwrite')}>{t('conflict.overwrite')}</button>
  {/snippet}
</Modal>

<style>
  ul {
    margin: 0;
    padding-left: 18px;
    font-family: var(--mono);
  }
  p {
    margin-top: 0;
  }
</style>
