<script lang="ts">
  import { app, type Job } from '../lib/state.svelte';
  import { t } from '../lib/i18n.svelte';
  import { formatDuration, formatEta, formatSize, formatSpeed } from '../lib/util';
  import Icon from './Icon.svelte';

  let collapsed = $state(false);
  let expanded = $state<Record<string, boolean>>({});

  const running = $derived(app.jobs.filter((j) => j.phase !== 'done').length);
  const finished = $derived(app.jobs.length - running);
  const overall = $derived.by(() => {
    const live = app.jobs.filter((j) => j.phase === 'running' && j.bytesTotal > 0);
    const total = live.reduce((s, j) => s + j.bytesTotal, 0);
    return total ? Math.floor((live.reduce((s, j) => s + j.bytesDone, 0) / total) * 100) : null;
  });

  function pct(j: Job) {
    if (j.phase === 'done') return j.summary && !j.summary.cancelled && !j.summary.failed.length ? 100 : j.bytesTotal ? (j.bytesDone / j.bytesTotal) * 100 : 0;
    return j.bytesTotal ? Math.min(100, (j.bytesDone / j.bytesTotal) * 100) : 0;
  }

  function status(j: Job): string {
    if (j.phase === 'starting') return t('transfer.starting');
    if (j.phase === 'scanning') return t('transfer.scanning', { n: j.scanned });
    if (j.phase === 'running') {
      const eta = formatEta(j.bytesTotal - j.bytesDone, j.speed);
      return [
        t('transfer.files', { done: j.filesDone, total: j.filesTotal }),
        `${formatSize(j.bytesDone)} / ${formatSize(j.bytesTotal)}`,
        formatSpeed(j.speed),
        eta && t('transfer.eta', { eta }),
      ]
        .filter(Boolean)
        .join(' \u00B7 ');
    }
    const s = j.summary!;
    if (s.cancelled) return t('transfer.cancelled');
    if (s.failed.length) return t('transfer.failed', { n: s.failed.length });
    const parts = [t('transfer.completed', { n: s.files_done }), formatSize(s.bytes), formatDuration(s.elapsed_ms)];
    if (s.files_skipped) parts.push(t('transfer.skipped', { n: s.files_skipped }));
    return parts.join(' \u00B7 ');
  }
</script>

{#if app.jobs.length}
  <section class="panel" aria-label={t('transfer.title')}>
    <header>
      <button class="icon" onclick={() => (collapsed = !collapsed)} aria-label="toggle" aria-expanded={!collapsed}>
        <span class:rot={collapsed}><Icon name="chevron" size={14} /></span>
      </button>
      <strong>{t('transfer.title')}</strong>
      <span class="muted">{t('transfer.counts', { running, done: finished })}</span>
      {#if running && overall !== null}<span class="muted">{overall}%</span>{/if}
      <span class="grow"></span>
      {#if finished}<button onclick={() => app.clearFinished()}>{t('transfer.clear')}</button>{/if}
    </header>
    {#if !collapsed}
      <div class="jobs">
        {#each app.jobs as j (j.id)}
          {@const failed = j.phase === 'done' && !!j.summary && (j.summary.failed.length > 0 || j.summary.warnings.length > 0)}
          <div class="job" data-phase={j.phase} data-testid="job">
            <div class="line">
              <span class="title ellipsis" title={j.title}>{j.title || j.id}</span>
              {#if j.route}<span class="route ellipsis" title="{j.route}: {j.destDir}">{j.route}</span>{/if}
              <span class="status ellipsis" class:bad={j.summary?.failed.length} title={status(j)}>{status(j)}</span>
              {#if j.phase !== 'done'}
                <button class="icon" title={t('common.cancel')} onclick={() => app.cancel(j)}><Icon name="cancel" /></button>
              {:else if failed}
                <button class="icon" title={t('transfer.details')} onclick={() => (expanded[j.id] = !expanded[j.id])}><Icon name="alert" /></button>
              {:else}
                <span class="okmark"><Icon name={j.summary?.cancelled ? 'cancel' : 'check'} /></span>
              {/if}
              {#if j.phase === 'done' && app.conns.some((c) => c.id === j.toConn)}
                <button class="icon" title={t('transfer.reveal')} aria-label={t('transfer.reveal')} onclick={() => app.revealJob(j)}><Icon name="open" /></button>
              {/if}
            </div>
            <div class="bar" class:indeterminate={j.phase === 'scanning' || j.phase === 'starting'} class:err={j.summary?.failed.length}>
              <div class="fill" style:width="{pct(j)}%"></div>
            </div>
            {#if j.phase === 'running' && j.current.length}
              <div class="cur ellipsis muted" title={j.current.join('\n')}>{j.current[0]}</div>
            {/if}
            {#if expanded[j.id] && j.summary}
              <ul class="fails">
                {#each j.summary.failed as f}<li><span class="mono">{f.path}</span>: {f.error.message}</li>{/each}
                {#each j.summary.warnings as w}<li class="warn">{w}</li>{/each}
              </ul>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </section>
{/if}

<style>
  .panel {
    border-top: 1px solid var(--border);
    background: var(--bg-pane);
    flex: none;
    max-height: 38%;
    display: flex;
    flex-direction: column;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 6px;
  }
  .grow {
    flex: 1;
  }
  .rot {
    display: inline-flex;
    transform: rotate(-90deg);
  }
  .jobs {
    overflow: auto;
    padding: 0 8px 6px;
  }
  .job {
    padding: 4px 0;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .title {
    font-weight: 600;
    flex: 0 1 auto;
    max-width: 40%;
  }
  .route {
    flex: 0 1 auto;
    max-width: 30%;
    font-size: 0.9em;
    opacity: 0.65;
  }
  .status {
    flex: 1;
    color: var(--muted);
    text-align: right;
  }
  .status.bad {
    color: var(--danger);
  }
  .okmark {
    color: var(--ok);
    display: inline-flex;
    padding: 3px;
  }
  .bar {
    height: 4px;
    background: var(--input-bg);
    border-radius: 2px;
    overflow: hidden;
    margin-top: 2px;
  }
  .fill {
    height: 100%;
    background: var(--accent);
    transition: width 0.15s linear;
  }
  .bar.err .fill {
    background: var(--danger);
  }
  .job[data-phase='done'] .fill {
    background: var(--ok);
  }
  .job[data-phase='done'] .bar.err .fill {
    background: var(--danger);
  }
  .bar.indeterminate .fill {
    width: 30% !important;
    animation: slide 1.1s ease-in-out infinite;
  }
  @keyframes slide {
    from {
      margin-left: -30%;
    }
    to {
      margin-left: 100%;
    }
  }
  .cur {
    font-size: 0.9em;
    margin-top: 2px;
  }
  .fails {
    margin: 4px 0 0;
    padding-left: 18px;
    color: var(--danger);
    user-select: text;
    word-break: break-all;
  }
  .fails .warn {
    color: var(--warn);
  }
</style>
