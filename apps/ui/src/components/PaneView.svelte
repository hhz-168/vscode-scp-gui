<script lang="ts">
  import { app, type Pane } from '../lib/state.svelte';
  import { t } from '../lib/i18n.svelte';
  import { menu, toasts, dialogs } from '../lib/dialogs.svelte';
  import { breadcrumbs, formatMode, formatSize, formatTime, isDir } from '../lib/util';
  import type { Entry } from '../lib/types';
  import Icon from './Icon.svelte';
  import VirtualList from './VirtualList.svelte';
  import ConnectionsDialog from './ConnectionsDialog.svelte';

  let { pane }: { pane: Pane } = $props();

  const ROW = 24;
  let list: VirtualList<Entry>;
  let editing = $state(false);
  let pathText = $state('');
  let dropTarget = $state<string | null>(null); // entry name, or '.' for the whole pane
  let pathInput = $state<HTMLInputElement>();
  let connMenuOpen = $state(false);

  const isActive = $derived(app.active === pane.index);
  const crumbs = $derived(breadcrumbs(pane.path, pane.conn.sep));
  const other = $derived(app.panes[1 - pane.index]);
  const totalSelectedSize = $derived(pane.selectedEntries.reduce((s, e) => s + (isDir(e) ? 0 : e.size), 0));
  const connIcon = $derived(pane.conn.kind === 'docker' ? 'box' : pane.conn.kind === 'sftp' || pane.conn.kind === 'scp' ? 'server' : 'computer');

  $effect(() => {
    if (editing && pathInput) {
      pathInput.focus();
      pathInput.select();
    }
  });

  function startEdit() {
    pathText = pane.path;
    editing = true;
  }
  async function commitEdit() {
    editing = false;
    const p = pathText.trim();
    if (p && p !== pane.path) await pane.open(p);
  }

  /* ----------------------------------------------------------- selection */
  function onRowClick(e: MouseEvent, entry: Entry, index: number) {
    app.active = pane.index;
    if (e.ctrlKey || e.metaKey) {
      const s = new Set(pane.selected);
      if (!s.delete(entry.name)) s.add(entry.name);
      pane.select(s, entry.name);
    } else if (e.shiftKey && pane.anchor) {
      const a = pane.view.findIndex((x) => x.name === pane.anchor);
      const [lo, hi] = a < 0 ? [index, index] : [Math.min(a, index), Math.max(a, index)];
      pane.select(pane.view.slice(lo, hi + 1).map((x) => x.name));
    } else {
      pane.select([entry.name], entry.name);
    }
  }

  function openEntry(entry: Entry) {
    if (isDir(entry)) void pane.open(pane.pathOf(entry.name));
  }

  function moveSelection(delta: number, extend: boolean) {
    const v = pane.view;
    if (!v.length) return;
    const cur = pane.anchor ? v.findIndex((x) => x.name === pane.anchor) : -1;
    const next = Math.max(0, Math.min(v.length - 1, cur < 0 ? (delta > 0 ? 0 : v.length - 1) : cur + delta));
    if (extend && cur >= 0) {
      const lo = Math.min(cur, next);
      const hi = Math.max(cur, next);
      const s = new Set(pane.selected);
      for (let i = lo; i <= hi; i++) s.add(v[i].name);
      pane.select(s, v[next].name);
    } else pane.select([v[next].name], v[next].name);
    list?.scrollToIndex(next);
  }

  function onKey(e: KeyboardEvent) {
    if ((e.target as HTMLElement).tagName === 'INPUT') return;
    const mod = e.ctrlKey || e.metaKey;
    switch (e.key) {
      case 'ArrowDown':
        moveSelection(1, e.shiftKey);
        break;
      case 'ArrowUp':
        moveSelection(-1, e.shiftKey);
        break;
      case 'PageDown':
        moveSelection(10, e.shiftKey);
        break;
      case 'PageUp':
        moveSelection(-10, e.shiftKey);
        break;
      case 'Home':
        pane.select(pane.view.slice(0, 1).map((x) => x.name), pane.view[0]?.name ?? null);
        list?.scrollToIndex(0);
        break;
      case 'End':
        pane.select(pane.view.slice(-1).map((x) => x.name), pane.view.at(-1)?.name ?? null);
        list?.scrollToIndex(pane.view.length - 1);
        break;
      case 'Enter': {
        const e1 = pane.selectedEntries;
        if (e1.length === 1) openEntry(e1[0]);
        break;
      }
      case 'Backspace':
        void pane.up();
        break;
      case 'Delete':
        void app.remove(pane);
        break;
      case 'F2':
        void app.rename(pane);
        break;
      case 'F5':
        void pane.refresh();
        break;
      case 'a':
        if (!mod) return;
        pane.select(pane.view.map((x) => x.name));
        break;
      case 'l':
        if (!mod) return;
        startEdit();
        break;
      case 'ArrowRight':
        if (mod) void app.transfer(pane, other, [...pane.selected]);
        else return;
        break;
      default:
        return;
    }
    e.preventDefault();
  }

  /* ----------------------------------------------------------- menus */
  function rowMenu(e: MouseEvent, entry: Entry) {
    e.preventDefault();
    app.active = pane.index;
    if (!pane.selected.has(entry.name)) pane.select([entry.name], entry.name);
    const n = pane.selected.size;
    menu.show(e.clientX, e.clientY, [
      {
        label: t('menu.copyTo', { target: other.conn.name }),
        action: () => app.transfer(pane, other, [...pane.selected]),
      },
      { separator: true, label: '' },
      { label: t('op.rename'), disabled: n !== 1, action: () => app.rename(pane) },
      { label: t('op.chmod'), disabled: !app.canChmod(pane), action: () => app.chmod(pane) },
      { label: t('op.delete'), danger: true, action: () => app.remove(pane) },
      { separator: true, label: '' },
      { label: t('menu.copyPath'), action: () => copyPath(pane.pathOf(entry.name)) },
      { label: t('op.properties'), disabled: n !== 1, action: () => app.properties(pane, entry) },
      { label: t('op.newFolder'), action: () => app.newFolder(pane) },
      { label: t('op.refresh'), action: () => pane.refresh() },
    ]);
  }
  function blankMenu(e: MouseEvent) {
    e.preventDefault();
    app.active = pane.index;
    menu.show(e.clientX, e.clientY, [
      { label: t('op.newFolder'), action: () => app.newFolder(pane) },
      { label: t('op.refresh'), action: () => pane.refresh() },
      { label: t('menu.copyPath'), action: () => copyPath(pane.path) },
    ]);
  }
  async function copyPath(p: string) {
    try {
      await navigator.clipboard.writeText(p);
      toasts.show(t('toast.copied'), 'info', 1500);
    } catch {
      toasts.show(p, 'info');
    }
  }

  /* ----------------------------------------------------------- drag & drop */
  const MIME = 'application/x-scpgui';
  function onDragStart(e: DragEvent, entry: Entry) {
    if (!pane.selected.has(entry.name)) pane.select([entry.name], entry.name);
    e.dataTransfer?.setData(MIME, JSON.stringify({ pane: pane.index, names: [...pane.selected] }));
    if (e.dataTransfer) e.dataTransfer.effectAllowed = 'copy';
  }
  function accepts(e: DragEvent) {
    return !!e.dataTransfer?.types.includes(MIME);
  }
  function onDragOver(e: DragEvent, target: string) {
    if (!accepts(e)) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    dropTarget = target;
  }
  async function onDrop(e: DragEvent, folder: Entry | null) {
    if (!accepts(e)) return;
    e.preventDefault();
    e.stopPropagation();
    dropTarget = null;
    let payload: { pane: number; names: string[] };
    try {
      payload = JSON.parse(e.dataTransfer!.getData(MIME));
    } catch {
      return;
    }
    const from = app.panes[payload.pane];
    if (!from) return;
    if (from === pane && !folder) return; // dropping into the same folder is a no-op
    const names = from === pane && folder ? payload.names.filter((n) => n !== folder.name) : payload.names;
    await app.transfer(from, pane, names, folder ? pane.pathOf(folder.name) : pane.path);
  }

  /* ----------------------------------------------------------- connection picker */
  function openConnMenu(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    menu.show(r.left, r.bottom + 2, [
      ...app.conns.map((c) => ({
        label: `${c === pane.conn ? '\u2713 ' : '    '}${c.name}${c.lost ? ' (' + t('conn.lost') + ')' : ''}`,
        action: () => void pane.setConn(c),
      })),
      { separator: true, label: '' },
      { label: t('conn.manage'), action: () => void dialogs.open(ConnectionsDialog, { pane }) },
      ...(pane.conn !== app.local
        ? [{ label: t('conn.disconnect', { name: pane.conn.name }), danger: true, action: () => void app.disconnect(pane.conn) }]
        : []),
    ]);
  }

  function sortMark(key: string) {
    return pane.sortKey === key ? (pane.asc ? ' \u25B2' : ' \u25BC') : '';
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  class="pane"
  class:active={isActive}
  class:drop={dropTarget === '.'}
  aria-label={t('pane.label', { n: pane.index + 1 })}
  onmousedown={() => (app.active = pane.index)}
  ondragover={(e) => onDragOver(e, '.')}
  ondragleave={(e) => {
    if (e.currentTarget === e.target) dropTarget = null;
  }}
  ondrop={(e) => onDrop(e, null)}
>
  <div class="bar">
    <button class="conn" onclick={openConnMenu} title={t('conn.switch')} data-testid="conn-picker-{pane.index}">
      <Icon name={connIcon} />
      <span class="ellipsis">{pane.conn.name}</span>
      {#if pane.conn.lost}<span class="lostdot" title={t('conn.lost')}></span>{/if}
      <Icon name="chevron" size={12} />
    </button>
    <span class="grow"></span>
    <button class="icon" title={t('op.back')} disabled={!pane.history.length} onclick={() => pane.back()}><Icon name="back" /></button>
    <button class="icon" title={t('op.up')} disabled={pane.parent === null} onclick={() => pane.up()}><Icon name="up" /></button>
    <button class="icon" title="{t('op.refresh')} (F5)" onclick={() => pane.refresh()}><Icon name="refresh" /></button>
    <button class="icon" title={t('op.newFolder')} onclick={() => app.newFolder(pane)}><Icon name="newfolder" /></button>
    <button class="icon opt" title={t('op.rename')} disabled={pane.selected.size !== 1} onclick={() => app.rename(pane)}><Icon name="edit" /></button>
    <button class="icon" title="{t('op.delete')} (Del)" disabled={!pane.selected.size} onclick={() => app.remove(pane)}><Icon name="trash" /></button>
    <button class="icon opt" class:on={pane.showHidden} title={t('op.hidden')} onclick={() => (pane.showHidden = !pane.showHidden)}>
      <Icon name={pane.showHidden ? 'eye' : 'eyeoff'} />
    </button>
  </div>

  <div class="pathrow">
    {#if editing}
      <input
        class="pathinput mono"
        bind:this={pathInput}
        bind:value={pathText}
        onblur={() => (editing = false)}
        onkeydown={(e) => {
          if (e.key === 'Enter') void commitEdit();
          else if (e.key === 'Escape') editing = false;
        }}
        aria-label={t('pane.path')}
      />
    {:else}
      <div class="crumbs" role="presentation" ondblclick={startEdit} title={pane.path}>
        {#each crumbs as c, i (c.path + i)}
          <button class="crumb" onclick={() => pane.open(c.path)}>{c.label}</button>{#if i < crumbs.length - 1}<span class="sepx">&rsaquo;</span>{/if}
        {/each}
        <span class="fill" role="presentation" onclick={startEdit}></span>
      </div>
    {/if}
    <input class="filter" type="text" placeholder={t('pane.filter')} bind:value={pane.filter} aria-label={t('pane.filter')} />
  </div>

  {#if pane.conn.lost}
    <div class="banner err">
      <Icon name="alert" size={14} />
      <span class="grow">{t('conn.lostMsg', { name: pane.conn.name })}</span>
      {#if pane.conn.profileId}<button class="primary" onclick={() => app.reconnect(pane.conn)}>{t('conn.reconnect')}</button>{/if}
      <button onclick={() => app.disconnect(pane.conn)}>{t('conn.close')}</button>
    </div>
  {:else if pane.error}
    <div class="banner err">
      <Icon name="alert" size={14} />
      <span class="grow">{pane.error}</span>
      <button onclick={() => pane.refresh()}>{t('common.retry')}</button>
      {#if pane.parent !== null}<button onclick={() => pane.up()}>{t('op.up')}</button>{/if}
    </div>
  {/if}

  <div class="head">
    <button class="c-name" onclick={() => pane.setSort('name')}>{t('col.name')}{sortMark('name')}</button>
    <button class="c-size" onclick={() => pane.setSort('size')}>{t('col.size')}{sortMark('size')}</button>
    <button class="c-time" onclick={() => pane.setSort('mtime')}>{t('col.modified')}{sortMark('mtime')}</button>
    <span class="c-mode">{t('col.mode')}</span>
  </div>

  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div
    class="listwrap"
    tabindex="0"
    role="listbox"
    aria-multiselectable="true"
    aria-label={t('pane.files')}
    onkeydown={onKey}
    oncontextmenu={blankMenu}
    onmousedown={(e) => e.currentTarget === e.target && pane.select([])}
  >
    <VirtualList bind:this={list} items={pane.view} rowHeight={ROW} key={(e) => e.name}>
      {#snippet row(entry: Entry, index: number)}
        {@const selected = pane.selected.has(entry.name)}
        <div
          class="row"
          class:selected
          class:inactive={!isActive}
          class:droptarget={dropTarget === entry.name}
          style:height="{ROW}px"
          role="option"
          aria-selected={selected}
          tabindex="-1"
          draggable="true"
          data-name={entry.name}
          onclick={(e) => onRowClick(e, entry, index)}
          ondblclick={() => openEntry(entry)}
          onkeydown={() => {}}
          oncontextmenu={(e) => (e.stopPropagation(), rowMenu(e, entry))}
          ondragstart={(e) => onDragStart(e, entry)}
          ondragover={(e) => isDir(entry) && onDragOver(e, entry.name)}
          ondragleave={() => dropTarget === entry.name && (dropTarget = null)}
          ondrop={(e) => (isDir(entry) ? onDrop(e, entry) : undefined)}
        >
          <span class="c-name">
            <span class="ico" class:dir={isDir(entry)}>
              <Icon name={isDir(entry) ? 'folder' : entry.kind === 'symlink' ? 'link' : 'file'} size={15} />
            </span>
            <span class="ellipsis" title={entry.name}>{entry.name}</span>
          </span>
          <span class="c-size">{isDir(entry) ? '' : formatSize(entry.size)}</span>
          <span class="c-time">{formatTime(entry.mtime)}</span>
          <span class="c-mode mono">{formatMode(entry.mode)}</span>
        </div>
      {/snippet}
    </VirtualList>
    {#if pane.loading && !pane.entries.length}
      <div class="empty">{t('common.loading')}</div>
    {:else if !pane.view.length && !pane.error}
      <div class="empty">{pane.entries.length ? t('pane.noMatch') : t('pane.empty')}</div>
    {/if}
  </div>

  <div class="status">
    <span>{t('pane.items', { n: pane.view.length })}</span>
    {#if pane.selected.size}<span>{t('pane.selected', { n: pane.selected.size, size: formatSize(totalSelectedSize) })}</span>{/if}
    {#if pane.loading}<span class="muted">{t('common.loading')}</span>{/if}
  </div>
</section>

<style>
  .pane {
    container-type: inline-size;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
    background: var(--bg-pane);
    border: 1px solid var(--border);
    outline: 1px solid transparent;
  }
  .pane.active {
    border-color: var(--focus);
  }
  .pane.drop {
    outline: 2px dashed var(--focus);
    outline-offset: -3px;
  }
  .bar,
  .pathrow {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 3px 4px;
  }
  .pathrow {
    gap: 6px;
    border-bottom: 1px solid var(--border);
  }
  .grow {
    flex: 1;
  }
  .conn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    background: transparent;
    color: var(--fg);
    padding: 3px 6px;
    max-width: 55%;
    font-weight: 600;
  }
  .conn:hover:not(:disabled) {
    background: var(--hover);
  }
  .lostdot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--danger);
    flex: none;
  }
  .crumbs {
    flex: 1 1 60%;
    min-width: 0;
    display: flex;
    align-items: center;
    overflow: hidden;
    white-space: nowrap;
    background: var(--input-bg);
    border-radius: 2px;
    height: 24px;
  }
  .crumb {
    background: transparent;
    padding: 1px 4px;
    color: var(--fg);
    flex: none;
  }
  .crumb:hover {
    background: var(--hover);
  }
  .sepx {
    color: var(--muted);
  }
  .fill {
    flex: 1;
    align-self: stretch;
    cursor: text;
  }
  .pathinput {
    flex: 1 1 60%;
    height: 24px;
  }
  .filter {
    flex: 1 1 30%;
    min-width: 60px;
    height: 24px;
  }
  .banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 8px;
    border-bottom: 1px solid var(--border);
  }
  .banner.err {
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--fg);
  }
  .head,
  .row {
    display: grid;
    grid-template-columns: minmax(80px, 1fr) 80px 130px 84px;
    align-items: center;
  }
  .head {
    border-bottom: 1px solid var(--border);
    color: var(--muted);
  }
  .head button {
    background: transparent;
    text-align: left;
    border-radius: 0;
    color: var(--muted);
    padding: 2px 8px;
  }
  .head .c-size,
  .row .c-size {
    text-align: right;
  }
  .head span.c-mode {
    padding: 2px 8px;
  }
  .listwrap {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
    outline: none;
  }
  .row {
    cursor: default;
    white-space: nowrap;
  }
  .row > span {
    padding: 0 8px;
    overflow: hidden;
  }
  .row:hover {
    background: var(--hover);
  }
  .row.selected {
    background: var(--sel);
    color: var(--sel-fg);
  }
  .row.selected.inactive {
    background: var(--sel-inactive);
    color: var(--fg);
  }
  .row.droptarget {
    outline: 1px dashed var(--focus);
    outline-offset: -2px;
    background: var(--hover);
  }
  .c-name {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .ico {
    display: inline-flex;
    flex: none;
    color: var(--muted);
  }
  .ico.dir {
    color: var(--vscode-symbolIcon-folderForeground, #dcb67a);
  }
  .c-time,
  .c-mode,
  .c-size {
    color: inherit;
    opacity: 0.85;
  }
  .empty {
    position: absolute;
    inset: 40px 0 auto 0;
    text-align: center;
    color: var(--muted);
    pointer-events: none;
  }
  .status {
    display: flex;
    gap: 14px;
    padding: 2px 8px;
    border-top: 1px solid var(--border);
    color: var(--muted);
    font-size: 0.92em;
  }
  /* narrow panes (sidebar): drop the less important columns */
  @container (max-width: 520px) {
    .head,
    .row {
      grid-template-columns: minmax(80px, 1fr) 76px 120px;
    }
    .c-mode {
      display: none;
    }
  }
  @container (max-width: 330px) {
    .bar .opt {
      display: none;
    }
  }
  @container (max-width: 340px) {
    .head,
    .row {
      grid-template-columns: minmax(80px, 1fr) 72px;
    }
    .c-time {
      display: none;
    }
  }
</style>



