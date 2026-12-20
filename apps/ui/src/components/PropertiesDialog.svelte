<script lang="ts">
  import Modal from './Modal.svelte';
  import { t } from '../lib/i18n.svelte';
  import { formatMode, formatSize, formatTime } from '../lib/util';
  import type { Entry, Kind } from '../lib/types';

  let {
    entry,
    fullPath,
    connName,
    canChmod = false,
    onChmod,
    close,
  }: {
    entry: Entry;
    fullPath: string;
    connName: string;
    canChmod?: boolean;
    onChmod?: () => void;
    close: (v: unknown) => void;
  } = $props();

  function kindLabel(k: Kind): string {
    if (k === 'dir') return t('props.kindDir');
    if (k === 'file') return t('props.kindFile');
    if (k === 'symlink') return t('props.kindSymlink');
    return t('props.kindOther');
  }

  const typeText = $derived(
    entry.kind === 'symlink' && entry.target_kind
      ? `${kindLabel('symlink')} → ${kindLabel(entry.target_kind)}`
      : kindLabel(entry.kind),
  );

  const modeText = $derived(
    entry.mode !== undefined && entry.mode !== null
      ? `${formatMode(entry.mode)} (0${(entry.mode & 0o7777).toString(8).padStart(3, '0')})`
      : '—',
  );
</script>

<Modal title={t('props.title')} onclose={() => close(null)} width={480}>
  <dl class="props">
    <dt>{t('col.name')}</dt>
    <dd class="sel">{entry.name}</dd>

    <dt>{t('props.location')}</dt>
    <dd class="mono sel">{connName}: {fullPath}</dd>

    <dt>{t('props.type')}</dt>
    <dd>{typeText}</dd>

    <dt>{t('col.size')}</dt>
    <dd>
      {#if entry.kind === 'dir'}
        —
      {:else}
        {formatSize(entry.size)} <span class="muted">({entry.size.toLocaleString()} B)</span>
      {/if}
    </dd>

    <dt>{t('col.modified')}</dt>
    <dd>{formatTime(entry.mtime) || '—'}</dd>

    <dt>{t('col.mode')}</dt>
    <dd class="mono">{modeText}</dd>
  </dl>

  {#snippet footer()}
    {#if canChmod && onChmod}
      <button onclick={() => (close(null), onChmod())}>{t('op.chmod')}</button>
    {/if}
    <button class="primary" onclick={() => close(null)}>{t('common.close')}</button>
  {/snippet}
</Modal>

<style>
  .props {
    display: grid;
    grid-template-columns: 96px 1fr;
    gap: 8px 12px;
    margin: 0;
    align-items: baseline;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    word-break: break-all;
  }
  .sel {
    user-select: text;
  }
</style>
