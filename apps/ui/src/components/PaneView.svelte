<script lang="ts">
  import { app, type Pane } from '../lib/state.svelte';
  import { t } from '../lib/i18n.svelte';
  import { menu, toasts, dialogs, type MenuItem } from '../lib/dialogs.svelte';
  import { breadcrumbs, fileUriToPath, formatMode, formatSize, formatTime, isDir } from '../lib/util';
  import type { Entry, Profile } from '../lib/types';
  import Icon, { type IconName } from './Icon.svelte';
  import VirtualList from './VirtualList.svelte';
  import ConnectionsDialog from './ConnectionsDialog.svelte';

  let { pane }: { pane: Pane } = $props();

  const ROW = 24;
  let list: VirtualList<Entry>;
  let editing = $state(false);
  let pathText = $state('');
  let dropTarget = $state<string | null>(null); // entry name, or '.' for the whole pane
  let pathInput = $state<HTMLInputElement>();
  let crumbsEl = $state<HTMLDivElement>();
  let filterEl = $state<HTMLInputElement>();
  let hintHidden = $state(false);

  const isActive = $derived(app.active === pane.index);
  const crumbs = $derived(breadcrumbs(pane.path, pane.conn.sep));
  const other = $derived(app.panes[1 - pane.index]);
  const totalSelectedSize = $derived(pane.selectedEntries.reduce((s, e) => s + (isDir(e) ? 0 : e.size), 0));
  const connIcon = $derived(kindIcon(pane.conn.kind));

  const showHint = $derived(
    !hintHidden && !pane.resume && pane.index === 1 && pane.conn === app.local && !app.conns.some((c) => c !== app.local),
  );
  const quickProfiles = $derived(app.recentProfiles.slice(0, 3));

  $effect(() => {
    if (editing && pathInput) {
      pathInput.focus();
      pathInput.select();
    }
  });

  // keep the deepest folder visible in long paths
  $effect(() => {
    void crumbs;
    if (crumbsEl) crumbsEl.scrollLeft = crumbsEl.scrollWidth;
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

  /** Folders open; files open in the editor (remote files are synced back on save). */
  function openEntry(entry: Entry) {
    if (isDir(entry)) void pane.open(pane.pathOf(entry.name));
    else void app.editFile(pane, entry);
  }

  function sendSelected() {
    const names = [...pane.selected];
    if (!names.length) return;
    if (other.conn === pane.conn && other.path === pane.path) {
      toasts.show(t('transfer.samePlace'), 'info');
      return;
    }
    void app.transfer(pane, other, names);
  }

  function focusPane(index: number) {
    app.active = index;
    document.querySelector<HTMLElement>(`[data-pane="${index}"] .listwrap`)?.focus();
  }

  /* type-ahead: typing letters jumps to the first matching name */
  let typed = '';
  let typedAt = 0;
  function typeAhead(ch: string) {
    const now = Date.now();
    typed = now - typedAt > 800 ? ch : typed + ch;
    typedAt = now;
    const v = pane.view;
    const q = typed.toLowerCase();
    const cur = pane.anchor ? v.findIndex((x) => x.name === pane.anchor) : -1;
    // repeating one letter cycles through names starting with it
    const cycling = typed.length > 1 && [...q].every((c) => c === q[0]);
    const needle = cycling ? q[0] : q;
    const start = cycling || typed.length === 1 ? cur + 1 : Math.max(cur, 0);
    for (let k = 0; k < v.length; k++) {
      const i = (start + k) % v.length;
      if (v[i].name.toLowerCase().startsWith(needle)) {
        pane.select([v[i].name], v[i].name);
        list?.scrollToIndex(i);
        return;
      }
    }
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
        const sel = pane.selectedEntries;
        if (e.altKey) {
          if (sel.length === 1) void app.properties(pane, sel[0]);
        } else if (sel.length === 1) openEntry(sel[0]);
        else for (const x of sel) if (!isDir(x)) void app.editFile(pane, x);
        break;
      }
      case 'Backspace':
        void pane.up();
        break;
      case 'Tab':
        if (mod || e.altKey) return;
        focusPane(1 - pane.index);
        break;
      case 'Escape':
        if (pane.selected.size) pane.select([]);
        else if (pane.filter) pane.filter = '';
        else return;
        break;
      case 'F7':
        void app.newFolder(pane);
        break;
      case 'f':
        if (!mod) return typeAheadKey(e);
        filterEl?.focus();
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
        if (!mod) return typeAheadKey(e);
        pane.select(pane.view.map((x) => x.name));
        break;
      case 'l':
        if (!mod) return typeAheadKey(e);
        startEdit();
        break;
      case 'ArrowRight':
      case 'ArrowLeft':
        if (mod) sendSelected();
        else if (e.altKey && e.key === 'ArrowLeft') void pane.back();
        else return;
        break;
      default:
        return typeAheadKey(e);
    }
    e.preventDefault();
  }

  function typeAheadKey(e: KeyboardEvent) {
    if (e.key.length !== 1 || e.ctrlKey || e.metaKey || e.altKey || e.key === ' ') return;
    e.preventDefault();
    typeAhead(e.key);
  }

  /* ----------------------------------------------------------- menus */
  function rowMenu(e: MouseEvent, entry: Entry) {
    e.preventDefault();
    app.active = pane.index;
    if (!pane.selected.has(entry.name)) pane.select([entry.name], entry.name);
    const n = pane.selected.size;
    menu.show(e.clientX, e.clientY, [
      ...(n === 1
        ? ([
            {
              label: isDir(entry) ? t('op.open') : t('menu.edit'),
              icon: 'open',
              shortcut: 'Enter',
              action: () => openEntry(entry),
            },
          ] as MenuItem[])
        : []),
      {
        label: n > 1 ? t('menu.copyNTo', { n, target: other.conn.name }) : t('menu.copyTo', { target: other.conn.name }),
        icon: pane.index === 0 ? 'right' : 'left',
        shortcut: pane.index === 0 ? 'Ctrl+→' : 'Ctrl+←',
        action: sendSelected,
      },
      { separator: true, label: '' },
      { label: t('op.rename'), icon: 'edit', shortcut: 'F2', disabled: n !== 1, action: () => app.rename(pane) },
      { label: t('op.chmod'), icon: 'lock', disabled: !app.canChmod(pane), action: () => app.chmod(pane) },
      { label: t('op.delete'), icon: 'trash', shortcut: 'Del', danger: true, action: () => app.remove(pane) },
      { separator: true, label: '' },
      { label: t('menu.copyPath'), icon: 'copy', action: () => copyPath(n > 1 ? pane.selectedEntries.map((x) => pane.pathOf(x.name)).join('\n') : pane.pathOf(entry.name)) },
      { label: t('op.properties'), icon: 'info', shortcut: 'Alt+Enter', disabled: n !== 1, action: () => app.properties(pane, entry) },
      { separator: true, label: '' },
      { label: t('op.newFolder'), icon: 'newfolder', shortcut: 'F7', action: () => app.newFolder(pane) },
      { label: t('op.refresh'), icon: 'refresh', shortcut: 'F5', action: () => pane.refresh() },
    ]);
  }
  function blankMenu(e: MouseEvent) {
    e.preventDefault();
    app.active = pane.index;
    pane.select([]);
    menu.show(e.clientX, e.clientY, [
      { label: t('op.newFolder'), icon: 'newfolder', shortcut: 'F7', action: () => app.newFolder(pane) },
      { label: t('op.refresh'), icon: 'refresh', shortcut: 'F5', action: () => pane.refresh() },
      { label: t('menu.copyPath'), icon: 'copy', action: () => copyPath(pane.path) },
      { separator: true, label: '' },
      { label: t('op.hidden'), checked: pane.showHidden, action: () => pane.toggleHidden() },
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
  const URI_TYPES = ['application/vnd.code.uri-list', 'text/uri-list'];
  const CODE_TYPES = ['resourceurls', 'codefiles'];
  function accepts(e: DragEvent) {
    const types = e.dataTransfer?.types ?? [];
    return (
      types.includes(MIME) ||
      types.includes('Files') ||
      URI_TYPES.some((x) => types.includes(x)) ||
      CODE_TYPES.some((x) => types.includes(x))
    );
  }
  /** Local paths from a drag out of the VS Code explorer, OS file manager, or anything offering file:// URIs. */
  function droppedLocalPaths(dt: DataTransfer): string[] {
    const windows = app.platform === 'win32';
    for (const type of URI_TYPES) {
      const raw = dt.getData(type);
      if (!raw) continue;
      const paths = raw
        .split(/\r?\n/)
        .filter((l) => l && !l.startsWith('#'))
        .map((l) => fileUriToPath(l, windows))
        .filter((p): p is string => !!p);
      if (paths.length) return paths;
    }
    const resUrls = dt.getData('resourceurls');
    if (resUrls) {
      try {
        const arr = JSON.parse(resUrls);
        if (Array.isArray(arr)) {
          const paths = arr
            .filter((x): x is string => typeof x === 'string')
            .map((u) => fileUriToPath(u, windows))
            .filter((p): p is string => !!p);
          if (paths.length) return paths;
        }
      } catch {
        // ignore malformed JSON
      }
    }
    const codeFiles = dt.getData('codefiles');
    if (codeFiles) {
      try {
        const arr = JSON.parse(codeFiles);
        if (Array.isArray(arr)) {
          const paths = arr.filter((x): x is string => typeof x === 'string' && x.length > 0);
          if (paths.length) return paths;
        }
      } catch {
        // ignore malformed JSON
      }
    }
    if (dt.files?.length) {
      const paths: string[] = [];
      for (const f of Array.from(dt.files)) {
        const p = (f as File & { path?: string }).path;
        if (typeof p === 'string' && p.length > 0) paths.push(p);
      }
      if (paths.length) return paths;
    }
    return [];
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
    app.active = pane.index;
    const dt = e.dataTransfer!;
    const dest = folder ? pane.pathOf(folder.name) : pane.path;
    if (!dt.types.includes(MIME)) {
      const paths = droppedLocalPaths(dt);
      if (paths.length) await app.uploadLocal(paths, pane, dest);
      else toasts.show(t('drop.shiftHint'), 'info', 6000);
      return;
    }
    let payload: { pane: number; names: string[] };
    try {
      payload = JSON.parse(dt.getData(MIME));
    } catch {
      return;
    }
    const from = app.panes[payload.pane];
    if (!from) return;
    if (from === pane && !folder) return; // dropping into the same folder is a no-op
    const names = from === pane && folder ? payload.names.filter((n) => n !== folder.name) : payload.names;
    await app.transfer(from, pane, names, dest);
  }

  /* ----------------------------------------------------------- connection picker */
  function openConnMenu(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const live = new Set(app.conns.map((c) => c.profileId).filter(Boolean));
    const saved = app.recentProfiles.filter((p) => !live.has(p.id));
    menu.show(r.left, r.bottom + 2, [
      { header: true, label: t('conn.open') },
      ...app.conns.map((c) => ({
        label: c.name,
        detail: c.lost ? t('conn.lost') : undefined,
        checked: c === pane.conn,
        icon: kindIcon(c.kind),
        action: () => void pane.setConn(c),
      })),
      ...(saved.length
        ? [
            { header: true, label: t('conn.saved') },
            ...saved.map(
              (p): MenuItem => ({
                label: p.name,
                detail: profileDetail(p),
                icon: p.kind === 'docker' ? 'box' : 'server',
                action: () => void app.connectProfile(p, pane),
              }),
            ),
          ]
        : []),
      { separator: true, label: '' },
      { label: t('conn.newSsh'), icon: 'plus', action: () => openConnections('ssh') },
      { label: t('conn.newDocker'), icon: 'plus', action: () => openConnections('docker') },
      { label: t('conn.manage'), icon: 'gear', action: () => openConnections() },
      ...(pane.conn !== app.local
        ? ([
            { separator: true, label: '' },
            { label: t('conn.disconnect', { name: pane.conn.name }), icon: 'plug', danger: true, action: () => void app.disconnect(pane.conn) },
          ] as MenuItem[])
        : []),
    ]);
  }

  function openConnections(start?: 'ssh' | 'docker' | 'import') {
    void dialogs.open(ConnectionsDialog, { pane, start });
  }
  function kindIcon(kind: string): IconName {
    return kind === 'docker' ? 'box' : kind === 'sftp' || kind === 'scp' ? 'server' : 'computer';
  }
  function profileDetail(p: Profile) {
    return p.kind === 'docker' ? p.container : `${p.username}@${p.host}${p.port !== 22 ? ':' + p.port : ''}`;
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
  data-pane={pane.index}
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
    <button class="icon" title="{t('op.newFolder')} (F7)" onclick={() => app.newFolder(pane)}><Icon name="newfolder" /></button>
    <button class="icon opt" title="{t('op.rename')} (F2)" disabled={pane.selected.size !== 1} onclick={() => app.rename(pane)}><Icon name="edit" /></button>
    <button class="icon" title="{t('op.delete')} (Del)" disabled={!pane.selected.size} onclick={() => app.remove(pane)}><Icon name="trash" /></button>
    <button class="icon opt" class:on={pane.showHidden} title={t('op.hidden')} onclick={() => pane.toggleHidden()}>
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
      <button class="icon home" title={t('op.home')} onclick={() => pane.open(pane.conn.info.home)}><Icon name="home" size={14} /></button>
      <div class="crumbs" role="presentation" bind:this={crumbsEl} ondblclick={startEdit} title={pane.path}>
        {#each crumbs as c, i (c.path + i)}
          <button class="crumb" onclick={() => pane.open(c.path)}>{c.label}</button>{#if i < crumbs.length - 1}<span class="sepx">&rsaquo;</span>{/if}
        {/each}
        <span class="fill" role="presentation" title={t('pane.editPathHint')} onclick={startEdit}></span>
      </div>
    {/if}
    <input
      class="filter"
      type="search"
      bind:this={filterEl}
      placeholder={t('pane.filter')}
      bind:value={pane.filter}
      aria-label={t('pane.filter')}
      onkeydown={(e) => {
        if (e.key === 'Escape') (pane.filter = ''), focusPane(pane.index);
        else if (e.key === 'Enter' || e.key === 'ArrowDown') {
          e.preventDefault();
          focusPane(pane.index);
          if (!pane.selected.size && pane.view.length) pane.select([pane.view[0].name], pane.view[0].name);
        }
      }}
    />
  </div>

  {#if pane.resume && pane.conn === app.local}
    <div class="banner info" data-testid="resume-{pane.index}">
      <Icon name="server" size={14} />
      <span class="grow ellipsis" title="{pane.resume.name}: {pane.resume.path}">
        {t('conn.lastTime')} <strong>{pane.resume.name}</strong> <span class="mono muted">{pane.resume.path}</span>
      </span>
      <button class="primary" onclick={() => app.resumePane(pane)}>{t('conn.reconnect')}</button>
      <button class="icon" title={t('common.dismiss')} aria-label={t('common.dismiss')} onclick={() => app.dismissResume(pane)}><Icon name="x" size={12} /></button>
    </div>
  {:else if showHint}
    <div class="banner info hint" data-testid="connect-hint">
      <Icon name="plug" size={14} />
      <span class="grow">{t('conn.hint')}</span>
      <button class="icon" title={t('common.dismiss')} aria-label={t('common.dismiss')} onclick={() => (hintHidden = true)}><Icon name="x" size={12} /></button>
      <div class="actions">
        {#each quickProfiles as p (p.id)}
          <button class="primary" title={profileDetail(p)} onclick={() => app.connectProfile(p, pane)}>
            <Icon name={p.kind === 'docker' ? 'box' : 'server'} size={13} />
            <span class="ellipsis">{p.name}</span>
          </button>
        {/each}
        <button class={quickProfiles.length ? '' : 'primary'} onclick={() => openConnections('ssh')}><Icon name="plus" size={12} />{t('conn.newSshShort')}</button>
        <button onclick={() => openConnections('docker')}><Icon name="plus" size={12} />{t('conn.newDockerShort')}</button>
        {#if !quickProfiles.length}<button onclick={() => openConnections('import')}>{t('profile.import')}</button>{/if}
      </div>
    </div>
  {/if}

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
    {#if pane.loading}<div class="loadbar" role="progressbar" aria-label={t('common.loading')}></div>{/if}
    {#if pane.loading && !pane.entries.length}
      <div class="empty">{t('common.loading')}</div>
    {:else if !pane.view.length && !pane.error}
      <div class="empty">
        {#if pane.entries.length}
          {t('pane.noMatch')}
          <button class="link" onclick={() => (pane.filter = '')}>{t('pane.clearFilter')}</button>
        {:else}
          {t('pane.empty')}<br /><span class="small">{t('pane.dropHere')}</span>
        {/if}
      </div>
    {/if}
  </div>

  <div class="status">
    <span>{t('pane.items', { n: pane.view.length })}</span>
    {#if pane.selected.size}<span>{t('pane.selected', { n: pane.selected.size, size: formatSize(totalSelectedSize) })}</span>{/if}
    <span class="grow"></span>
    {#if isActive}<span class="tip">{t('pane.tip')}</span>{/if}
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
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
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
  .banner.info {
    background: color-mix(in srgb, var(--focus) 12%, transparent);
    min-width: 0;
  }
  .banner.hint {
    flex-wrap: wrap;
    row-gap: 4px;
  }
  .banner.hint .actions {
    flex-basis: 100%;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding-left: 22px;
  }
  .banner button:not(.icon) {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 160px;
  }
  .home {
    flex: none;
  }
  .loadbar {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 2px;
    overflow: hidden;
    z-index: 2;
    pointer-events: none;
  }
  .loadbar::after {
    content: '';
    position: absolute;
    top: 0;
    bottom: 0;
    width: 30%;
    background: var(--focus);
    animation: slide 1s ease-in-out infinite;
  }
  @keyframes slide {
    from {
      left: -30%;
    }
    to {
      left: 100%;
    }
  }
  .empty .link {
    pointer-events: auto;
    background: none;
    color: var(--link);
    padding: 0 4px;
    text-decoration: underline;
  }
  .empty .small {
    font-size: 0.9em;
    opacity: 0.8;
  }
  .tip {
    opacity: 0.7;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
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
  @container (max-width: 560px) {
    .tip {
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



