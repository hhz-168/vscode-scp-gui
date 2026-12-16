/** Thin request/response + event layer over either the VS Code webview channel or a dev WebSocket. */

export class RpcError extends Error {
  code: string;
  data?: any;
  constructor(e: { code?: string; message?: string; data?: any }) {
    super(e.message ?? 'Unknown error');
    this.code = e.code ?? 'internal';
    this.data = e.data;
  }
}

export interface Transport {
  post(msg: unknown): void;
  onMessage(cb: (msg: any) => void): void;
  /** Resolves when messages can be sent. */
  ready: Promise<void>;
}

declare function acquireVsCodeApi(): { postMessage(m: unknown): void };

export function createTransport(): Transport {
  if (typeof acquireVsCodeApi === 'function') {
    const api = acquireVsCodeApi();
    return {
      post: (m) => api.postMessage(m),
      onMessage: (cb) => window.addEventListener('message', (e) => cb(e.data)),
      ready: Promise.resolve(),
    };
  }
  const params = new URLSearchParams(location.search);
  const url = params.get('bridge') ?? (location.protocol.startsWith('http') ? `ws://${location.host}` : 'ws://127.0.0.1:5199');
  const ws = new WebSocket(url);
  const listeners: ((m: any) => void)[] = [];
  const ready = new Promise<void>((resolve, reject) => {
    ws.onopen = () => resolve();
    ws.onerror = () => reject(new Error(`Cannot reach dev bridge at ${url}`));
  });
  ws.onmessage = (e) => {
    const msg = JSON.parse(String(e.data));
    listeners.forEach((l) => l(msg));
  };
  return {
    post: (m) => ws.send(JSON.stringify(m)),
    onMessage: (cb) => listeners.push(cb),
    ready,
  };
}

type Pending = { resolve: (v: any) => void; reject: (e: unknown) => void };

export class Rpc {
  private seq = 1;
  private pending = new Map<number, Pending>();
  private handlers = new Map<string, Set<(data: any) => void>>();

  constructor(private transport: Transport) {
    transport.onMessage((msg) => this.dispatch(msg));
  }

  private dispatch(msg: any) {
    if (msg && typeof msg.event === 'string') {
      this.handlers.get(msg.event)?.forEach((h) => h(msg.data));
      this.handlers.get('*')?.forEach((h) => h({ event: msg.event, data: msg.data }));
      return;
    }
    if (msg && typeof msg.id === 'number') {
      const p = this.pending.get(msg.id);
      if (!p) return;
      this.pending.delete(msg.id);
      if (msg.error) p.reject(new RpcError(msg.error));
      else p.resolve(msg.result);
    }
  }

  async call<T = any>(method: string, params: unknown = {}): Promise<T> {
    await this.transport.ready;
    const id = this.seq++;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.transport.post({ id, method, params });
    });
  }

  on(event: string, cb: (data: any) => void): () => void {
    let set = this.handlers.get(event);
    if (!set) this.handlers.set(event, (set = new Set()));
    set.add(cb);
    return () => set!.delete(cb);
  }

  /** Fail every outstanding call (sidecar died). */
  failAll(message: string) {
    for (const p of this.pending.values()) p.reject(new RpcError({ code: 'connection', message }));
    this.pending.clear();
  }
}

