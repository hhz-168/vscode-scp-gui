import { createServer } from 'node:http';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { extname, join, normalize } from 'node:path';
import { tmpdir } from 'node:os';
import { WebSocketServer } from 'ws';
import { Host, type HostEnv } from './host';

/**
 * Development / test harness: serves the built UI and bridges every browser tab to its own
 * engine instance, exactly like the VS Code extension does for a webview.
 *   node out/devbridge.js            (env: SCPGUI_BIN, SCPGUI_UI_DIR, SCPGUI_PORT, SCPGUI_STATE)
 */
const port = Number(process.env.SCPGUI_PORT ?? 5199);
const root = process.cwd();
const binary = process.env.SCPGUI_BIN ?? join(root, '..', '..', 'target', 'release', process.platform === 'win32' ? 'scpgui-core.exe' : 'scpgui-core');
const uiDir = process.env.SCPGUI_UI_DIR ?? join(root, '..', 'ui', 'dist');
const stateFile = process.env.SCPGUI_STATE ?? join(tmpdir(), 'scpgui-dev-state.json');

type State = { kv: Record<string, unknown>; secrets: Record<string, string> };
const state: State = existsSync(stateFile) ? JSON.parse(readFileSync(stateFile, 'utf8')) : { kv: {}, secrets: {} };
const save = () => writeFileSync(stateFile, JSON.stringify(state, null, 2));

const env = (): HostEnv => ({
  store: {
    get: <T>(k: string, d: T) => (k in state.kv ? (state.kv[k] as T) : d),
    set: async (k, v) => {
      if (v === undefined) delete state.kv[k];
      else state.kv[k] = v;
      save();
    },
  },
  secrets: {
    get: async (k) => state.secrets[k],
    set: async (k, v) => {
      state.secrets[k] = v;
      save();
    },
    delete: async (k) => {
      delete state.secrets[k];
      save();
    },
  },
  language: process.env.SCPGUI_LANG ?? 'en',
  platform: process.platform,
  binary,
  pickFile: async () => process.env.SCPGUI_PICKFILE,
});

const types: Record<string, string> = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml' };
const server = createServer((req, res) => {
  const url = new URL(req.url ?? '/', 'http://x');
  const rel = normalize(url.pathname === '/' ? '/index.html' : url.pathname).replace(/^([/\\])+/, '');
  const file = join(uiDir, rel);
  if (rel.includes('..') || !existsSync(file)) {
    res.writeHead(404).end('not found');
    return;
  }
  res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
});

const wss = new WebSocketServer({ server });
wss.on('connection', (ws) => {
  const host = new Host(env(), (m) => ws.readyState === ws.OPEN && ws.send(JSON.stringify(m)));
  ws.on('message', (data) => {
    try {
      host.fromUi(JSON.parse(String(data)));
    } catch {
      /* ignore */
    }
  });
  ws.on('close', () => host.dispose());
});

server.listen(port, '127.0.0.1', () => console.log(`scpgui dev bridge: http://127.0.0.1:${port}/  (engine: ${binary})`));
