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
import { filterEntries, joinPath, sortEntries, type SortKey } from './util';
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
  }

  async setConn(conn: Conn, path?: string) {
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
  private jobMap = new Map<string, Job>();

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

      this.ready = true;
      await Promise.all([this.panes[0].setConn(this.local), this.panes[1].setConn(this.local)]);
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
    const sources = names.map((n) => from.pathOf(n));
    const fromConn = from.conn;
    const toConn = to.conn;
    if (fromConn.lost || toConn.lost) {
      toasts.show(t('err.connLost'), 'error');
      return;
    }
    let conflict: ConflictPolicy = 'overwrite';
    try {
      const conflicts = await rpc.call<ConflictInfo[]>('transfer.preflight', {
        from: fromConn.id,
        to: toConn.id,
        sources,
        dest_dir: destDir,
      });
      if (conflicts.length) {
        const choice = await dialogs.open<ConflictPolicy | null>(ConflictDialog, { conflicts, total: names.length });
        if (!choice) return;
        conflict = choice;
      }
      const r = await rpc.call<{ job: string }>('transfer.start', {
        from: fromConn.id,
        to: toConn.id,
        sources,
        dest_dir: destDir,
        conflict,
      });
      const job = this.job(r.job);
      job.title = names.length === 1 ? names[0] : t('transfer.nItems', { n: names.length });
      job.fromConn = fromConn.id;
      job.toConn = toConn.id;
      job.destDir = destDir;
      this.commit(job);
      if (job.phase === 'done') for (const p of this.panes) if (p.conn.id === job.toConn && p.path === destDir) void p.refresh();
    } catch (e) {
      toasts.show(errMsg(e), 'error');
    }
  }

  private job(id: string): Job {
    let j = this.jobMap.get(id);
    if (!j) {
      j = {
        id,
        title: '',
        fromConn: '',
        toConn: '',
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


