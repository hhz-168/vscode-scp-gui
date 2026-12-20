import { randomUUID } from 'node:crypto';
import { mkdtempSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { Sidecar, type Message } from './sidecar';

export interface KeyValueStore {
  get<T>(key: string, fallback: T): T;
  set(key: string, value: unknown): Promise<void>;
}

export interface SecretStore {
  get(key: string): Promise<string | undefined>;
  set(key: string, value: string): Promise<void>;
  delete(key: string): Promise<void>;
}

export interface HostEnv {
  store: KeyValueStore;
  secrets: SecretStore;
  language: string;
  platform: string;
  pickFile(title: string): Promise<string | undefined>;
  /**
   * Open a local file in a code editor. `onEvent` is called with `saved` after each save and
   * `closed` once the editor tab is gone. Returns a disposer. Absent where no editor exists.
   */
  openEditor?(path: string, onEvent: (event: 'saved' | 'closed') => void): Promise<() => void>;
  /** Show a warning to the user (used when the UI goes away while files are still being edited). */
  warn?(message: string): void;
  /** Absolute path of the scpgui-core executable. */
  binary: string;
  /** Extra environment for the engine (tests). */
  engineEnv?: NodeJS.ProcessEnv;
}

type Profile = {
  id: string;
  name: string;
  kind: 'ssh' | 'docker';
  [k: string]: unknown;
};

const PROFILES = 'scpgui.profiles';
const UI_STATE = 'scpgui.uiState';
const secretKey = (id: string) => `scpgui.secret.${id}`;

class HostError extends Error {
  constructor(
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

/**
 * Everything between a UI (webview or browser) and the Rust engine:
 * `host.*` requests are answered here, everything else is forwarded verbatim.
 * Plain Node, no `vscode` import, so it can run under the dev bridge and in tests.
 */
export class Host {
  private sidecar: Sidecar;
  private disposed = false;
  private ready = false;
  private queued: string[][] = [];
  /** open editor sessions: session id -> disposer of its save watcher */
  private editors = new Map<string, () => void>();

  constructor(
    private env: HostEnv,
    private toUi: (msg: Message) => void,
  ) {
    this.sidecar = new Sidecar(
      env.binary,
      (m) => this.toUi(m),
      (message) => {
        if (!this.disposed) this.toUi({ event: 'sidecar.exit', data: { message } });
      },
      env.engineEnv,
    );
  }

  /** Send an event to the UI. */
  emit(event: string, data: unknown) {
    this.toUi({ event, data });
  }

  /** Ask the UI to show these local paths (explorer context menu). Delivered once the UI is ready. */
  sendPaths(paths: string[]) {
    if (this.ready) this.emit('host.send', { paths });
    else this.queued.push(paths);
  }

  fromUi(msg: Message) {
    const method = typeof msg.method === 'string' ? msg.method : '';
    if (!method.startsWith('host.')) {
      this.sidecar.send(msg);
      return;
    }
    this.handle(method, msg.params ?? {}).then(
      (result) => this.toUi({ id: msg.id, result: result ?? null }),
      (e: unknown) => {
        const err = e instanceof HostError ? e : new HostError('internal', e instanceof Error ? e.message : String(e));
        this.toUi({ id: msg.id, error: { code: err.code, message: err.message } });
      },
    );
  }

  dispose() {
    this.disposed = true;
    this.sidecar.dispose();
    if (this.editors.size) {
      // Saves can no longer be uploaded once the UI is gone; say so instead of failing silently.
      const zh = this.env.language.toLowerCase().startsWith('zh');
      this.env.warn?.(
        zh
          ? 'SCP GUI 已关闭：仍在编辑器中打开的远端文件，保存时不会再传回服务器。请重新从 SCP GUI 双击该文件以继续编辑。'
          : 'SCP GUI was closed: remote files still open in the editor will no longer be uploaded on save. Double-click the file in SCP GUI again to keep editing it.',
      );
      for (const d of this.editors.values()) d();
      this.editors.clear();
    }
  }

  /* ------------------------------------------------------------------ host.* */

  private async handle(method: string, p: any): Promise<unknown> {
    switch (method) {
      case 'host.init':
        await this.migrateLegacy();
        return { lang: this.env.language, platform: this.env.platform };

      case 'host.ready':
        this.ready = true;
        for (const paths of this.queued.splice(0)) this.emit('host.send', { paths });
        return null;

      case 'host.profiles.list': {
        const list = this.profiles();
        return Promise.all(
          list.map(async (pr) => (pr.kind === 'ssh' ? { ...pr, hasSecret: !!(await this.env.secrets.get(secretKey(pr.id))) } : pr)),
        );
      }

      case 'host.profiles.save': {
        const profile = this.validate(p.profile);
        const list = this.profiles().filter((x) => x.id !== profile.id);
        // keep the user's ordering when editing
        const old = this.profiles().findIndex((x) => x.id === profile.id);
        if (old >= 0) list.splice(old, 0, profile);
        else list.push(profile);
        await this.env.store.set(PROFILES, list);
        if (typeof p.secret === 'string' && p.secret) await this.env.secrets.set(secretKey(profile.id), p.secret);
        else if (p.secret === null) await this.env.secrets.delete(secretKey(profile.id));
        return null;
      }

      case 'host.profiles.delete': {
        const id = String(p.id);
        await this.env.store.set(
          PROFILES,
          this.profiles().filter((x) => x.id !== id),
        );
        await this.env.secrets.delete(secretKey(id));
        return null;
      }

      case 'host.profiles.resolve':
        return this.resolve(String(p.id));

      case 'host.state.get':
        return this.env.store.get<unknown>(UI_STATE, null);

      case 'host.state.set':
        await this.env.store.set(UI_STATE, p.state ?? null);
        return null;

      case 'host.pickFile':
        return (await this.env.pickFile(String(p.title ?? ''))) ?? null;

      case 'host.tempDir':
        // a fresh, empty directory for one edited file
        return mkdtempSync(join(tmpdir(), 'scpgui-edit-'));

      case 'host.editor.open': {
        if (!this.env.openEditor) throw new HostError('unsupported', 'Editing files needs VS Code.');
        const path = String(p.path ?? '');
        if (!path) throw new HostError('invalid_argument', 'Path is required');
        const session = randomUUID();
        const dispose = await this.env.openEditor(path, (event) => {
          if (this.disposed) return;
          if (event === 'closed') {
            this.editors.get(session)?.();
            this.editors.delete(session);
          }
          this.emit(`host.editor.${event}`, { session, path });
        });
        this.editors.set(session, dispose);
        return { session };
      }

      default:
        throw new HostError('unsupported', `Unknown method: ${method}`);
    }
  }

  private profiles(): Profile[] {
    return this.env.store.get<Profile[]>(PROFILES, []);
  }

  private validate(raw: any): Profile {
    if (!raw || typeof raw.id !== 'string' || !raw.id || typeof raw.name !== 'string') throw new HostError('invalid_argument', 'Bad profile');
    if (raw.kind === 'ssh') {
      if (!raw.host || !raw.username) throw new HostError('invalid_argument', 'Host and username are required');
      const { hasSecret: _ignored, ...rest } = raw;
      return { ...rest, port: Number(raw.port) || 22 };
    }
    if (raw.kind === 'docker') {
      if (!raw.container) throw new HostError('invalid_argument', 'Container is required');
      return raw;
    }
    throw new HostError('invalid_argument', 'Unknown profile kind');
  }

  private async resolve(id: string) {
    const p = this.profiles().find((x) => x.id === id);
    if (!p) throw new HostError('not_found', 'Connection profile no longer exists');
    if (p.kind === 'docker') {
      return { kind: 'docker', container: p.container, host: p.host || undefined, user: p.user || undefined };
    }
    const secret = await this.env.secrets.get(secretKey(id));
    let auth: unknown;
    if (p.auth === 'key') {
      auth = { method: 'key', path: expandHome(String(p.keyPath ?? '')), passphrase: secret };
    } else if (p.auth === 'agent') {
      auth = { method: 'agent' };
    } else {
      auth = { method: 'password', password: secret ?? '' };
    }
    return { kind: 'ssh', host: p.host, port: p.port, username: p.username, auth };
  }

  /** Move connections of the 0.x extensions (plaintext passwords in globalState) into the new layout. */
  private async migrateLegacy() {
    const legacy = this.env.store.get<any[]>('savedConnections', []);
    if (!Array.isArray(legacy) || !legacy.length) return;
    const list = this.profiles();
    for (const c of legacy) {
      if (!c?.id || list.some((x) => x.id === c.id)) continue;
      const key = c.authType === 'key';
      list.push({
        id: String(c.id),
        name: String(c.name || `${c.username}@${c.host}`),
        kind: 'ssh',
        host: String(c.host),
        port: Number(c.port) || 22,
        username: String(c.username),
        auth: key ? 'key' : 'password',
        keyPath: key ? c.privateKeyPath : undefined,
      });
      const secret = key ? c.passphrase : c.password;
      if (secret) await this.env.secrets.set(secretKey(String(c.id)), String(secret));
    }
    await this.env.store.set(PROFILES, list);
    await this.env.store.set('savedConnections', undefined); // never keep plaintext passwords around
  }
}

export function expandHome(p: string): string {
  if (p === '~') return homedir();
  if (p.startsWith('~/') || p.startsWith('~\\')) return homedir() + p.slice(1);
  return p;
}

