<script lang="ts">
  import { app, type Pane } from './lib/state.svelte';
  import { t } from './lib/i18n.svelte';
  import PaneView from './components/PaneView.svelte';
  import TransferPanel from './components/TransferPanel.svelte';
  import Dialogs from './components/Dialogs.svelte';
  import Icon from './components/Icon.svelte';

  function verb(from: Pane, to: Pane) {
    if (from.conn.kind === 'local' && to.conn.kind !== 'local') return t('transfer.upload');
    if (from.conn.kind !== 'local' && to.conn.kind === 'local') return t('transfer.download');
    return t('transfer.copy');
  }

  const [a, b] = app.panes;
  const aToB = $derived(`${verb(a, b)} \u2192 ${b.conn.name}${a.selected.size ? ` (${a.selected.size})` : ''}`);
  const bToA = $derived(`${verb(b, a)} \u2192 ${a.conn.name}${b.selected.size ? ` (${b.selected.size})` : ''}`);
</script>

<main>
  {#if app.fatal}
    <div class="fatal" role="alert" data-testid="fatal">
      <Icon name="alert" size={20} />
      <div>
        <strong>{t('fatal.title')}</strong>
        <p>{app.fatal}</p>
        <p class="muted">{t('fatal.hint')}</p>
      </div>
    </div>
  {:else if !app.ready}
    <div class="loading muted">{t('common.loading')}</div>
  {:else}
    <div class="panes">
      <PaneView pane={a} />
      <div class="mid" role="toolbar" aria-label={t('transfer.title')}>
        <button class="primary" title={aToB} aria-label={aToB} disabled={!a.selected.size} onclick={() => app.transfer(a, b, [...a.selected])} data-testid="to-right">
          <span class="arrow r"><Icon name="right" /></span>
          {#if a.selected.size}<span class="n">{a.selected.size}</span>{/if}
        </button>
        <button class="primary" title={bToA} aria-label={bToA} disabled={!b.selected.size} onclick={() => app.transfer(b, a, [...b.selected])} data-testid="to-left">
          <span class="arrow l"><Icon name="left" /></span>
          {#if b.selected.size}<span class="n">{b.selected.size}</span>{/if}
        </button>
      </div>
      <PaneView pane={b} />
    </div>
    <TransferPanel />
  {/if}
  <Dialogs />
</main>

<style>
  main {
    container-type: inline-size;
    height: 100%;
    display: flex;
    flex-direction: column;
    padding: 4px;
    gap: 0;
  }
  .panes {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: row;
    gap: 4px;
  }
  .mid {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 6px;
    flex: none;
  }
  .mid button {
    padding: 6px 4px;
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    min-width: 26px;
  }
  .mid .n {
    font-size: 0.8em;
    line-height: 1;
  }
  @container (max-width: 760px) {
    .mid button {
      flex-direction: row;
      padding: 3px 10px;
    }
  }
  /* sidebar / narrow: stack panes vertically */
  @container (max-width: 760px) {
    .panes {
      flex-direction: column;
    }
    .mid {
      flex-direction: row;
      justify-content: center;
    }
    .arrow.r,
    .arrow.l {
      display: inline-flex;
      transform: rotate(90deg);
    }
    .arrow.l {
      transform: rotate(-90deg);
    }
  }
  .fatal {
    margin: 24px;
    display: flex;
    gap: 12px;
    color: var(--danger);
    user-select: text;
  }
  .fatal p {
    margin: 4px 0;
    white-space: pre-wrap;
  }
  .loading {
    margin: 24px;
  }
</style>


