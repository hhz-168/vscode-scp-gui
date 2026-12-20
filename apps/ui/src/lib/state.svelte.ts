import { Rpc, RpcError, createTransport } from './rpc';
import type {
  BackendInfo,
  ConflictInfo,
  ConflictPolicy,
  ConnSpec,
  Entry,
  Listing,
  Profile,
  Summary,
  TransferEvent,
} from './types';
import { dialogs, toasts } from './dialogs.svelte';
import { filterEntries, formatSize, isDir, joinPath, sortEntries, type SortKey } from './util';
import { i18n, t } from './i18n.svelte';
import PromptDialog from '../components/PromptDialog.svelte';
import ConfirmDialog from '../components/ConfirmDialog.svelte';
import ConflictDialog from '../components/ConflictDialog.svelte';
import ChmodDialog from '../components/ChmodDialog.svelte';
import PropertiesDialog from '../components/PropertiesDialog.svelte';

export const rpc = new Rpc(createTransport());

export function errMsg(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/* ------------------------------------------------------------------ connections */

export class Conn {
  id: string;
  info: BackendInfo;
  profileId?: string;
  name: string;
  lost = $state(false);

  constructor(id: string, info: BackendInfo, name: string, profileId?: string) {
    this.id = id;
    this.info = info;
    this.name = name;
    this.profileId = profileId;
  }
  get sep() {
    return this.info.sep;
  }
  get kind() {
    return this.info.kind;
  }
}

/* ------------------------------------------------------------------ panes */

let paneChanged: () => void = () => {};

/** A remote location this pane showed last session; offered as a one-click reconnect. */
export interface ResumeHint {
  profileId: string;
  name: string;
  path: string;
}

export class Pane {
  index: number;
  conn = $state.raw<Conn>(undefined as unknown as Conn);
  path = $state('');
  parent = $state<string | null>(null);
  entries = $state.raw<Entry[]>([]);
  selected = $state.raw<Set<string>>(new Set());
  anchor: string | null = null;
  loading = $state(false);
  error = $state<string | null>(null);
  filter = $state('');
  sortKey = $state<SortKey>('name');
  asc = $state(true);
  showHidden = $state(true);
  resume = $state<ResumeHint | null>(null);
  lastLocalPath: string | null = null;
  history: string[] = [];
  private token = 0;

  view = $derived(sortEntries(filterEntries(this.entries, this.filter, this.showHidden), this.sortKey, this.asc));

  constructor(index: number) {
    this.index = index;
  }

  get selectedEntries(): Entry[] {
    return this.entries.filter((e) => this.selected.has(e.name));
  }

  select(names: Iterable<string>, anchor?: string | null) {
    this.selected = new Set(names);
    if (anchor !== undefined) this.anchor = anchor;
  }

  setSort(key: SortKey) {
    if (this.sortKey === key) this.asc = !this.asc;
    else {
      this.sortKey = key;
      this.asc = true;
    }
    paneChanged();
  }

  toggleHidden() {
    this.showHidden = !this.showHidden;
    paneChanged();
  }

  async setConn(conn: Conn, path?: string) {
    if (conn.kind !== 'local') this.resume = null;
    this.conn = conn;
    this.history = [];
    this.entries = [];
    this.selected = new Set();
    this.filter = '';
    await this.load(path ?? conn.info.home);
  }

  async load(path: string = this.path, opts: { keepSelection?: boolean; push?: boolean } = {}) {
    const my = ++this.token;
    this.loading = true;
    const prev = this.path;
    try {
      const r = await rpc.call<Listing>('fs.list', { conn: this.conn.id, path });
      if (my !== this.token) return;
      if (opts.push && prev && prev !== r.path) this.history.push(prev);
      this.path = r.path;
      this.parent = r.parent;
      this.entries = r.entries;
      this.error = null;
      if (this.conn.kind === 'local') this.lastLocalPath = r.path;
      paneChanged();
      if (opts.keepSelection) {
        const names = new Set(r.entries.map((e) => e.name));
        this.selected = new Set([...this.selected].filter((n) => names.has(n)));
      } else this.selected = new Set();
    } catch (e) {
      if (my !== this.token) return;
      this.error = errMsg(e);
      if (e instanceof RpcError && (e.code === 'connection' || e.code === 'not_connected')) this.conn.lost = true;
    } finally {
      if (my === this.token) this.loading = false;
    }
  }

  open(path: string) {
    return this.load(path, { push: true });
  }
  refresh() {
    return this.load(this.path, { keepSelection: true });
  }
  async up() {
    if (this.parent !== null) await this.open(this.parent);
  }
  async back() {
    const p = this.history.pop();
    if (p !== undefined) await this.load(p);
  }
  pathOf(name: string) {
    return joinPath(this.path, name, this.conn.sep);
  }
}

/* ------------------------------------------------------------------ transfers */

export interface Job {
  id: string;
  title: string;
  fromConn: string;
  toConn: string;
  route: string;
  toPane: number;
  destDir: string;
  phase: 'starting' | 'scanning' | 'running' | 'done';
  scanned: number;
  bytesDone: number;
  bytesTotal: number;
  filesDone: number;
  filesTotal: number;
  speed: number;
  current: string[];
  summary?: Summary;
  startedAt: number;
}

/* ------------------------------------------------------------------ editing */

/** Files larger than this are not opened for editing (copy them instead). */
const EDIT_MAX = 20 * 1024 * 1024;

/** A remote file open in the editor; every save is uploaded back to `remotePath`. */
interface EditSession {
  conn: Conn;
  remoteDir: string;
  remotePath: string;
  name: string;
  /** private temp folder holding the local copy; removed when the editor tab closes */
  localDir: string;
  localPath: string;
  /** remote mtime as last seen; a different value on save means someone else changed the file */
  mtime: number;
  busy: boolean;
  again: boolean;
  closed: boolean;
}

/* ------------------------------------------------------------------ persisted ui state */

interface PaneState {
  localPath?: string | null;
  remote?: { profileId: string; path: string } | null;
  showHidden?: boolean;
  sortKey?: SortKey;
  asc?: boolean;
}
interface UiState {
  panes?: PaneState[];
  /** profile id -> last successful connect (ms) */
  mru?: Record<string, number>;
}

/* ------------------------------------------------------------------ app */

class App {
  ready = $state(false);
  fatal = $state<string | null>(null);
  platform = $state('win32');
  local!: Conn;
  conns = $state.raw<Conn[]>([]);
  panes: [Pane, Pane] = [new Pane(0), new Pane(1)];
  active = $state(0);
  profiles = $state.raw<Profile[]>([]);
  jobs = $state.raw<Job[]>([]);
  mru = $state.raw<Record<string, number>>({});
  private editSessions = new Map<string, EditSession>();
  private jobMap = new Map<string, Job>();
  private saveTimer: ReturnType<typeof setTimeout> | undefined;
  private restored = false;

  /** Profiles, most recently used first; never-used ones keep their saved order. */
  get recentProfiles(): Profile[] {
    const m = this.mru;
    return this.profiles
      .map((p, i) => ({ p, i }))
      .sort((a, b) => (m[b.p.id] ?? 0) - (m[a.p.id] ?? 0) || a.i - b.i)
      .map((x) => x.p);
  }

  private snapshot(): UiState {
    return {
      panes: this.panes.map((p) => ({
        localPath: p.lastLocalPath,
        remote:
          p.conn && p.conn.kind !== 'local' && p.conn.profileId
            ? { profileId: p.conn.profileId, path: p.path }
            : p.resume
              ? { profileId: p.resume.profileId, path: p.resume.path }
              : null,
        showHidden: p.showHidden,
        sortKey: p.sortKey,
        asc: p.asc,
      })),
      mru: this.mru,
    };
  }

  saveSoon() {
    if (!this.restored) return;
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => {
      rpc.call('host.state.set', { state: this.snapshot() }).catch(() => {});
    }, 400);
  }

  private async restore(): Promise<void> {
    let st: UiState | null = null;
    try {
      st = await rpc.call<UiState | null>('host.state.get');
    } catch {
      /* older host: start fresh */
    }
    this.mru = st?.mru ?? {};
    await Promise.all(
      this.panes.map(async (pane, i) => {
        const s = st?.panes?.[i];
        if (s) {
          pane.showHidden = s.showHidden ?? true;
          pane.sortKey = s.sortKey ?? 'name';
          pane.asc = s.asc ?? true;
          const prof = s.remote && this.profiles.find((p) => p.id === s.remote!.profileId);
          if (prof && s.remote) pane.resume = { profileId: prof.id, name: prof.name, path: s.remote.path };
        }
        await pane.setConn(this.local, s?.localPath ?? undefined);
        if (pane.error && s?.localPath) await pane.setConn(this.local);
      }),
    );
    this.restored = true;
  }

  /** Reconnect to the place this pane showed last session. */
  async resumePane(pane: Pane) {
    const hint = pane.resume;
    const profile = hint && this.profiles.find((p) => p.id === hint.profileId);
    if (!hint || !profile) {
      pane.resume = null;
      return;
    }
    if (await this.connectProfile(profile, pane)) {
      await pane.open(hint.path);
      if (pane.error) await pane.load(pane.conn.info.home);
    }
  }

  dismissResume(pane: Pane) {
    pane.resume = null;
    this.saveSoon();
  }

  get activePane() {
    return this.panes[this.active];
  }
  get otherPane() {
    return this.panes[1 - this.active];
  }

  async init() {
    try {
      const init = await rpc.call<{ lang: string; platform: string }>('host.init');
      i18n.set(init.lang);
      this.platform = init.platform;
      const info = await rpc.call<BackendInfo>('conn.info', { id: 'local' });
      this.local = new Conn('local', info, t('pane.local'));
      this.conns = [this.local];
      await this.refreshProfiles();

      rpc.on('transfer.progress', (e: TransferEvent) => this.onProgress(e));
      rpc.on('transfer.done', (e: { job: string; summary: Summary }) => this.onDone(e.job, e.summary));
      rpc.on('conn.lost', (e: { id: string }) => {
        const c = this.conns.find((x) => x.id === e.id);
        if (c) c.lost = true;
      });
      rpc.on('sidecar.exit', (e: { message: string }) => {
        this.fatal = e.message;
        rpc.failAll(e.message);
      });
      rpc.on('host.send', (e: { paths: string[] }) => void this.revealLocal(e.paths));
      rpc.on('host.editor.saved', (e: { session: string }) => this.onEditorSaved(e.session));
      rpc.on('host.editor.closed', (e: { session: string }) => this.onEditorClosed(e.session));

      paneChanged = () => this.saveSoon();
      for (const p of this.panes) p.conn = this.local;
      this.ready = true;
      await this.restore();
      await rpc.call('host.ready');
    } catch (e) {
      this.fatal = errMsg(e);
    }
  }

  async refreshProfiles() {
    this.profiles = await rpc.call<Profile[]>('host.profiles.list');
  }

  /** "Send to SCP GUI": show the given local paths selected in the active pane. */
  async revealLocal(paths: string[]) {
    if (!paths.length) return;
    const pane = this.activePane.conn === this.local ? this.activePane : this.panes[0].conn === this.local ? this.panes[0] : this.panes[1];
    if (pane.conn !== this.local) await pane.setConn(this.local);
    const first = paths[0];
    const sep = this.local.sep;
    const dir = first.slice(0, Math.max(first.lastIndexOf(sep), first.lastIndexOf('/')));
    await pane.open(dir.length === 2 && dir[1] === ':' ? dir + sep : dir || sep);
    const names = paths.map((p) => p.slice(Math.max(p.lastIndexOf('\\'), p.lastIndexOf('/')) + 1));
    pane.select(names.filter((n) => pane.entries.some((e) => e.name === n)));
    this.active = pane.index;
    toasts.show(t('toast.sent', { n: paths.length }), 'info');
  }

  /* ---------------------------------------------------------- connect flow */

  async connectProfile(profile: Profile, pane: Pane, oneOffSecret?: string): Promise<boolean> {
    let spec: ConnSpec;
    try {
      spec = await rpc.call<ConnSpec>('host.profiles.resolve', { id: profile.id });
    } catch (e) {
      toasts.show(errMsg(e), 'error');
      return false;
    }
    if (oneOffSecret && spec.kind === 'ssh') {
      if (spec.auth.method === 'password') spec = { ...spec, auth: { method: 'password', password: oneOffSecret } };
      else if (spec.auth.method === 'key') spec = { ...spec, auth: { ...spec.auth, passphrase: oneOffSecret } };
    }
    const existing = this.conns.find((c) => c.profileId === profile.id && !c.lost);
    if (existing) {
      await pane.setConn(existing);
      return true;
    }
    if (spec.kind === 'ssh' && spec.auth.method === 'password' && !spec.auth.password) {
      const pw = await dialogs.open<string | null>(PromptDialog, {
        title: t('prompt.authTitle'),
        label: `${t('prompt.password')} (${spec.username}@${spec.host})`,
        password: true,
        okText: t('common.connect'),
        allowEmpty: true,
      });
      if (pw === null) return false;
      spec = { ...spec, auth: { method: 'password', password: pw } };
    }
    for (let attempt = 0; attempt < 4; attempt++) {
      try {
        const r = await rpc.call<{ id: string; info: BackendInfo }>('conn.open', { spec });
        const conn = new Conn(r.id, r.info, profile.name, profile.id);
        this.conns = [...this.conns, conn];
        this.mru = { ...this.mru, [profile.id]: Date.now() };
        await pane.setConn(conn);
        return true;
      } catch (e) {
        if (!(e instanceof RpcError)) {
          toasts.show(errMsg(e), 'error');
          return false;
        }
        if (e.code === 'host_key_unknown') {
          const ok = await dialogs.open<boolean>(ConfirmDialog, {
            title: t('hostkey.title'),
            message: t('hostkey.unknown', { host: e.data?.host ?? '', fp: e.data?.fingerprint ?? '', alg: e.data?.algorithm ?? '' }),
            okText: t('hostkey.trust'),
            mono: true,
          });
          if (!ok || spec.kind !== 'ssh') return false;
          spec = { ...spec, accept_host_key: e.data?.fingerprint };
          continue;
        }
        if (e.code === 'host_key_changed') {
          await dialogs.open(ConfirmDialog, {
            title: t('hostkey.changedTitle'),
            message: t('hostkey.changed', { host: e.data?.host ?? '', fp: e.data?.fingerprint ?? '' }),
            okText: t('common.ok'),
            hideCancel: true,
            danger: true,
          });
          return false;
        }
        if (spec.kind === 'ssh' && e.code === 'auth_failed') {
          const needsPass = e.data?.needs_passphrase === true;
          if (spec.auth.method === 'key' || spec.auth.method === 'password') {
            const label = spec.auth.method === 'key' ? t('prompt.passphrase') : t('prompt.password');
            const value = await dialogs.open<string | null>(PromptDialog, {
              title: needsPass ? t('prompt.passphraseTitle') : t('prompt.authTitle'),
              label: `${label} (${spec.username}@${spec.host})`,
              hint: needsPass && attempt === 0 ? undefined : e.message,
              password: true,
              okText: t('common.connect'),
              allowEmpty: spec.auth.method === 'key',
            });
            if (value === null) return false;
            spec = {
              ...spec,
              auth: spec.auth.method === 'key' ? { ...spec.auth, passphrase: value } : { method: 'password', password: value },
            };
            continue;
          }
        }
        toasts.show(`${profile.name}: ${e.message}`, 'error');
        return false;
      }
    }
    return false;
  }

  async disconnect(conn: Conn) {
    if (conn === this.local) return;
    try {
      await rpc.call('conn.close', { id: conn.id });
    } catch {
      /* already gone */
    }
    this.conns = this.conns.filter((c) => c !== conn);
    for (const p of this.panes) if (p.conn === conn) await p.setConn(this.local);
  }

  /** Re-open a lost connection from its profile and move its panes over. */
  async reconnect(conn: Conn) {
    const profile = this.profiles.find((p) => p.id === conn.profileId);
    if (!profile) return;
    const panes = this.panes.filter((p) => p.conn === conn);
    const paths = panes.map((p) => p.path);
    this.conns = this.conns.filter((c) => c !== conn);
    try {
      await rpc.call('conn.close', { id: conn.id });
    } catch {
      /* ignore */
    }
    const target = panes[0] ?? this.activePane;
    if (await this.connectProfile(profile, target)) {
      const fresh = target.conn;
      for (let i = 0; i < panes.length; i++) {
        if (panes[i] !== target) await panes[i].setConn(fresh, paths[i]);
        else await target.open(paths[i]);
      }
    } else for (const p of panes) await p.setConn(this.local);
  }

  /* ---------------------------------------------------------- file operations */

  async newFolder(pane: Pane) {
    const name = await dialogs.open<string | null>(PromptDialog, {
      title: t('op.newFolder'),
      label: t('prompt.folderName'),
      value: '',
      okText: t('common.create'),
      validateName: true,
    });
    if (!name) return;
    try {
      await rpc.call('fs.mkdir', { conn: pane.conn.id, path: pane.pathOf(name) });
      await pane.refresh();
      pane.select([name], name);
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  async rename(pane: Pane) {
    const [entry] = pane.selectedEntries;
    if (!entry || pane.selected.size !== 1) return;
    const name = await dialogs.open<string | null>(PromptDialog, {
      title: t('op.rename'),
      label: t('prompt.newName'),
      value: entry.name,
      okText: t('op.rename'),
      validateName: true,
    });
    if (!name || name === entry.name) return;
    try {
      await rpc.call('fs.rename', { conn: pane.conn.id, from: pane.pathOf(entry.name), to: pane.pathOf(name) });
      await pane.refresh();
      pane.select([name], name);
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  async remove(pane: Pane) {
    const items = pane.selectedEntries;
    if (!items.length) return;
    const message =
      items.length === 1 ? t('confirm.deleteOne', { name: items[0].name }) : t('confirm.deleteMany', { n: items.length });
    const ok = await dialogs.open<boolean>(ConfirmDialog, {
      title: t('op.delete'),
      message: `${message}\n${pane.conn.name}: ${pane.path}`,
      okText: t('op.delete'),
      danger: true,
    });
    if (!ok) return;
    try {
      const r = await rpc.call<{ removed: number; failed: { path: string; error: { message: string } }[] }>('fs.remove', {
        conn: pane.conn.id,
        paths: items.map((e) => pane.pathOf(e.name)),
      });
      for (const f of r.failed) toasts.show(`${f.path}: ${f.error.message}`, 'error');
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
    await pane.refresh();
  }

  canChmod(pane: Pane): boolean {
    return pane.conn.kind !== 'local' || this.platform !== 'win32';
  }

  async chmod(pane: Pane) {
    const items = pane.selectedEntries;
    if (!items.length) return;
    const target = items.length === 1 ? items[0].name : t('transfer.nItems', { n: items.length });
    const initialMode = items[0].mode ?? (items[0].kind === 'dir' ? 0o755 : 0o644);
    const hasDir = items.some((e) => e.kind === 'dir');
    const choice = await dialogs.open<{ mode: number; recursive: boolean } | null>(ChmodDialog, {
      target,
      initialMode,
      hasDir,
    });
    if (!choice) return;
    try {
      const r = await rpc.call<{ updated: number; failed: { path: string; error: { message: string } }[] }>('fs.chmod', {
        conn: pane.conn.id,
        paths: items.map((e) => pane.pathOf(e.name)),
        mode: choice.mode,
        recursive: choice.recursive,
      });
      for (const f of r.failed) toasts.show(`${f.path}: ${f.error.message}`, 'error');
      if (r.updated > 0 && !r.failed.length) toasts.show(t('chmod.done'), 'success', 2000);
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
    await pane.refresh();
  }

  async properties(pane: Pane, entry?: Entry) {
    const target = entry ?? pane.selectedEntries[0];
    if (!target) return;
    const fullPath = pane.pathOf(target.name);
    let fresh = target;
    try {
      fresh = await rpc.call<Entry>('fs.stat', { conn: pane.conn.id, path: fullPath });
    } catch {
      /* fall back to listing entry */
    }
    await dialogs.open(PropertiesDialog, {
      entry: fresh,
      fullPath,
      connName: pane.conn.name,
      canChmod: this.canChmod(pane),
      onChmod: () => void this.chmod(pane),
    });
  }

  /* ---------------------------------------------------------- transfers */

  /** Copy the given entries of `from` into the current directory of `to` (or into `destDir`). */
  async transfer(from: Pane, to: Pane, names: string[], destDir: string = to.path): Promise<void> {
    if (!names.length) return;
    const title = names.length === 1 ? names[0] : t('transfer.nItems', { n: names.length });
    await this.transferPaths(from.conn, to.conn, names.map((n) => from.pathOf(n)), destDir, title, to);
  }

  /** Upload local absolute paths (e.g. dropped from the VS Code explorer) into `destDir` of `to`. */
  async uploadLocal(paths: string[], to: Pane, destDir: string = to.path): Promise<void> {
    if (!paths.length) return;
    const base = (p: string) => p.slice(Math.max(p.lastIndexOf('\\'), p.lastIndexOf('/')) + 1);
    const title = paths.length === 1 ? base(paths[0]) : t('transfer.nItems', { n: paths.length });
    await this.transferPaths(this.local, to.conn, paths, destDir, title, to);
  }

  /**
   * Start a transfer and return its job id (null when nothing started). `to` is the pane shown
   * afterwards; `silent` skips the conflict dialog and overwrites (used by edit-and-save).
   */
  private async transferPaths(
    fromConn: Conn,
    toConn: Conn,
    sources: string[],
    destDir: string,
    title: string,
    to: Pane | null,
    silent = false,
  ): Promise<string | null> {
    if (fromConn.lost || toConn.lost) {
      toasts.show(t('err.connLost'), 'error');
      return null;
    }
    let conflict: ConflictPolicy = 'overwrite';
    try {
      if (!silent) {
        const conflicts = await rpc.call<ConflictInfo[]>('transfer.preflight', {
          from: fromConn.id,
          to: toConn.id,
          sources,
          dest_dir: destDir,
        });
        if (conflicts.length) {
          const choice = await dialogs.open<ConflictPolicy | null>(ConflictDialog, { conflicts, total: sources.length });
          if (!choice) return null;
          conflict = choice;
        }
      }
      const r = await rpc.call<{ job: string }>('transfer.start', {
        from: fromConn.id,
        to: toConn.id,
        sources,
        dest_dir: destDir,
        conflict,
      });
      const job = this.job(r.job);
      job.title = title;
      job.fromConn = fromConn.id;
      job.toConn = toConn.id;
      job.route = `${fromConn.name} → ${toConn.name}`;
      job.toPane = to?.index ?? this.active;
      job.destDir = destDir;
      this.commit(job);
      if (job.phase === 'done') for (const p of this.panes) if (p.conn.id === job.toConn && p.path === destDir) void p.refresh();
      return r.job;
    } catch (e) {
      toasts.show(errMsg(e), 'error');
      return null;
    }
  }

  private doneWaiters = new Map<string, (s: Summary) => void>();

  /** Resolves with the summary once the job has finished (immediately if it already has). */
  private waitJob(id: string): Promise<Summary> {
    const j = this.jobMap.get(id);
    if (j?.phase === 'done' && j.summary) return Promise.resolve(j.summary);
    return new Promise((resolve) => this.doneWaiters.set(id, resolve));
  }

  /* ---------------------------------------------------------- editing */

  /**
   * Double-click / Enter on a file. Local files open in the editor directly. Remote files are
   * copied to a private temp folder, opened, and uploaded again on every save.
   */
  async editFile(pane: Pane, entry: Entry): Promise<void> {
    if (isDir(entry)) return;
    const path = pane.pathOf(entry.name);
    if (pane.conn === this.local) {
      await this.openEditor(path);
      return;
    }
    if (pane.conn.lost) {
      toasts.show(t('err.connLost'), 'error');
      return;
    }
    if (entry.size > EDIT_MAX) {
      toasts.show(t('edit.tooLarge', { size: formatSize(EDIT_MAX) }), 'error');
      return;
    }
    try {
      // the version we are about to copy: later saves compare against this
      const baseline = (await rpc.call<{ mtime: number }>('fs.stat', { conn: pane.conn.id, path })).mtime;
      const dir = await rpc.call<string>('host.tempDir');
      const jobId = await this.transferPaths(pane.conn, this.local, [path], dir, entry.name, null, true);
      if (!jobId) {
        void this.removeLocal(dir);
        return;
      }
      const summary = await this.waitJob(jobId);
      if (summary.failed.length || summary.cancelled) {
        void this.removeLocal(dir);
        return;
      }
      const localPath = joinPath(dir, entry.name, this.local.sep);
      const { session } = await rpc.call<{ session: string }>('host.editor.open', { path: localPath });
      this.editSessions.set(session, {
        conn: pane.conn,
        remoteDir: pane.path,
        remotePath: path,
        name: entry.name,
        localDir: dir,
        localPath,
        mtime: baseline,
        busy: false,
        again: false,
        closed: false,
      });
      toasts.show(t('edit.opened', { name: entry.name, conn: pane.conn.name }), 'info', 6000);
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  private async openEditor(path: string) {
    try {
      await rpc.call('host.editor.open', { path });
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  private onEditorSaved(session: string) {
    const s = this.editSessions.get(session);
    if (!s) return;
    if (s.busy) s.again = true; // saved again while uploading: one more pass afterwards
    else void this.syncBack(s);
  }

  private onEditorClosed(session: string) {
    const s = this.editSessions.get(session);
    if (!s) return;
    this.editSessions.delete(session);
    s.closed = true;
    // a running upload still finishes (the last save must not be lost); cleanup follows it
    if (!s.busy) void this.endEdit(s);
  }

  private async syncBack(s: EditSession) {
    s.busy = true;
    try {
      do {
        s.again = false;
        await this.uploadEdit(s);
      } while (s.again);
    } finally {
      s.busy = false;
      if (s.closed) void this.endEdit(s);
    }
  }

  private async uploadEdit(s: EditSession) {
    if (s.conn.lost) {
      toasts.show(t('edit.saveFailed', { name: s.name }), 'error', 8000);
      return;
    }
    try {
      const now = await rpc
        .call<{ mtime: number }>('fs.stat', { conn: s.conn.id, path: s.remotePath })
        .then((r) => r.mtime)
        .catch((e) => {
          if (e instanceof RpcError && e.code === 'not_found') return null; // deleted meanwhile: just recreate it
          throw e;
        });
      if (now !== null && now !== s.mtime) {
        const ok = await dialogs.open<boolean>(ConfirmDialog, {
          title: t('edit.changedTitle'),
          message: t('edit.changed', { name: s.name }),
          okText: t('edit.overwrite'),
          danger: true,
        });
        if (!ok) {
          toasts.show(t('edit.kept', { name: s.name }), 'info', 8000);
          return;
        }
      }
      const jobId = await this.transferPaths(this.local, s.conn, [s.localPath], s.remoteDir, s.name, null, true);
      if (!jobId) return;
      const summary = await this.waitJob(jobId);
      if (summary.failed.length || summary.cancelled) {
        toasts.show(t('edit.saveFailed', { name: s.name }), 'error', 8000);
        return;
      }
      s.mtime = (await rpc.call<{ mtime: number }>('fs.stat', { conn: s.conn.id, path: s.remotePath })).mtime;
      toasts.show(t('edit.saved', { name: s.name, conn: s.conn.name }), 'success', 3000);
    } catch (e) {
      toasts.show(`${t('edit.saveFailed', { name: s.name })}: ${errMsg(e)}`, 'error', 8000);
    }
  }

  private async endEdit(s: EditSession) {
    await this.removeLocal(s.localDir);
  }

  private async removeLocal(dir: string) {
    await rpc.call('fs.remove', { conn: this.local.id, paths: [dir], recursive: true }).catch(() => {});
  }

  /** Show a finished job's destination folder, preferring a pane already on that connection. */
  async revealJob(job: Job) {
    const conn = this.conns.find((c) => c.id === job.toConn);
    if (!conn) return;
    const target = this.panes[job.toPane];
    const pane = target.conn === conn ? target : (this.panes.find((p) => p.conn === conn) ?? target);
    if (pane.conn !== conn) await pane.setConn(conn, job.destDir);
    else if (pane.path !== job.destDir) await pane.open(job.destDir);
    else await pane.refresh();
    this.active = pane.index;
  }

  private job(id: string): Job {
    let j = this.jobMap.get(id);
    if (!j) {
      j = {
        id,
        title: '',
        fromConn: '',
        toConn: '',
        route: '',
        toPane: 1,
        destDir: '',
        phase: 'starting',
        scanned: 0,
        bytesDone: 0,
        bytesTotal: 0,
        filesDone: 0,
        filesTotal: 0,
        speed: 0,
        current: [],
        startedAt: Date.now(),
      };
      this.jobMap.set(id, j);
      this.jobs = [j, ...this.jobs];
    }
    return j;
  }

  /** Publish a mutated job to the reactive list. */
  private commit(job: Job) {
    const copy = { ...job };
    this.jobMap.set(job.id, copy);
    this.jobs = this.jobs.map((j) => (j.id === job.id ? copy : j));
  }

  private onProgress(e: TransferEvent) {
    const j = { ...this.job(e.job) };
    if (j.phase === 'done') return;
    if (e.type === 'scanning') {
      j.phase = 'scanning';
      j.scanned = e.files;
    } else if (e.type === 'started') {
      j.phase = 'running';
      j.filesTotal = e.files_total;
      j.bytesTotal = e.bytes_total;
    } else {
      j.phase = 'running';
      j.bytesDone = e.bytes_done;
      j.bytesTotal = e.bytes_total;
      j.filesDone = e.files_done;
      j.filesTotal = e.files_total;
      j.speed = e.speed;
      j.current = e.current;
    }
    this.commit(j);
  }

  private onDone(id: string, summary: Summary) {
    const j = { ...this.job(id) };
    j.phase = 'done';
    j.summary = summary;
    j.bytesDone = summary.bytes;
    j.filesDone = summary.files_done;
    j.filesTotal = summary.files_total;
    j.speed = 0;
    j.current = [];
    this.commit(j);
    for (const p of this.panes) if (p.conn.id === j.toConn && p.path === j.destDir) void p.refresh();
    const waiter = this.doneWaiters.get(id);
    this.doneWaiters.delete(id);
    waiter?.(summary);
    if (summary.failed.length) toasts.show(t('toast.transferFailed', { n: summary.failed.length }), 'error');
    else if (summary.cancelled) toasts.show(t('toast.transferCancelled'), 'info');
    else toasts.show(t('toast.transferDone', { name: j.title }), 'success');
  }

  async cancel(job: Job) {
    try {
      await rpc.call('transfer.cancel', { job: job.id });
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  clearFinished() {
    for (const j of this.jobs) if (j.phase === 'done') this.jobMap.delete(j.id);
    this.jobs = this.jobs.filter((j) => j.phase !== 'done');
  }

  /** Test hook / debugging helper. */
  paneFor(connId: string) {
    return this.panes.filter((p) => p.conn.id === connId);
  }
}

export const app = new App();

if (import.meta.env.DEV || new URLSearchParams(location.search).has('debug')) (window as any).__app = app;


