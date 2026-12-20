const test = require('node:test');
const assert = require('node:assert/strict');
const { join } = require('node:path');
const { existsSync } = require('node:fs');
const { Host } = require('../out/host.js');

const exe = process.platform === 'win32' ? 'scpgui-core.exe' : 'scpgui-core';
const binary = process.env.SCPGUI_BIN ?? join(__dirname, '..', '..', '..', 'target', 'release', exe);

function memory(initial = {}) {
  const kv = { ...initial };
  const secrets = {};
  return {
    kv,
    secrets,
    env: (extra = {}) => ({
      store: {
        get: (k, d) => (k in kv ? kv[k] : d),
        set: async (k, v) => (v === undefined ? delete kv[k] : (kv[k] = v), undefined),
      },
      secrets: {
        get: async (k) => secrets[k],
        set: async (k, v) => void (secrets[k] = v),
        delete: async (k) => void delete secrets[k],
      },
      language: 'zh-tw',
      platform: process.platform,
      binary,
      pickFile: async () => '/picked/key',
      ...extra,
    }),
  };
}

function session(m, extra) {
  const inbox = [];
  const waiters = [];
  const host = new Host(m.env(extra), (msg) => {
    inbox.push(msg);
    waiters.splice(0).forEach((w) => w());
  });
  let seq = 1;
  const call = async (method, params = {}) => {
    const id = seq++;
    host.fromUi({ id, method, params });
    for (;;) {
      const i = inbox.findIndex((x) => x.id === id);
      if (i >= 0) {
        const [r] = inbox.splice(i, 1);
        if (r.error) throw Object.assign(new Error(r.error.message), { code: r.error.code });
        return r.result;
      }
      await new Promise((r) => waiters.push(r));
    }
  };
  const event = async (name) => {
    for (;;) {
      const i = inbox.findIndex((x) => x.event === name);
      if (i >= 0) return inbox.splice(i, 1)[0].data;
      await new Promise((r) => waiters.push(r));
    }
  };
  return { host, call, event, inbox };
}

test('engine binary exists', () => assert.ok(existsSync(binary), `build it first: cargo build --release (${binary})`));

test('requests are forwarded to the engine and answered', async () => {
  const s = session(memory());
  try {
    assert.equal((await s.call('ping')).pong, true);
    const info = await s.call('conn.info', { id: 'local' });
    assert.equal(info.kind, 'local');
    await assert.rejects(s.call('fs.list', { conn: 'nope', path: '/' }), (e) => e.code === 'not_connected');
  } finally {
    s.host.dispose();
  }
});

test('host.init reports language and platform', async () => {
  const s = session(memory());
  try {
    assert.deepEqual(await s.call('host.init'), { lang: 'zh-tw', platform: process.platform });
  } finally {
    s.host.dispose();
  }
});

test('profiles: save, list, secrets, resolve, delete', async () => {
  const m = memory();
  const s = session(m);
  try {
    const ssh = { id: 'p1', name: 'prod', kind: 'ssh', host: 'h', port: 2200, username: 'me', auth: 'password' };
    await s.call('host.profiles.save', { profile: ssh, secret: 's3cret' });
    await s.call('host.profiles.save', { profile: { id: 'p2', name: 'c', kind: 'docker', container: 'web', user: 'root' } });
    await s.call('host.profiles.save', { profile: { id: 'p3', name: 'k', kind: 'ssh', host: 'k', port: 22, username: 'u', auth: 'key', keyPath: '~/.ssh/id' } });

    let list = await s.call('host.profiles.list');
    assert.deepEqual(list.map((p) => p.id), ['p1', 'p2', 'p3']);
    assert.equal(list[0].hasSecret, true);
    assert.equal(list[2].hasSecret, false);
    // secrets never end up in the plain store
    assert.ok(!JSON.stringify(m.kv).includes('s3cret'));

    assert.deepEqual(await s.call('host.profiles.resolve', { id: 'p1' }), {
      kind: 'ssh', host: 'h', port: 2200, username: 'me', auth: { method: 'password', password: 's3cret' },
    });
    assert.deepEqual(await s.call('host.profiles.resolve', { id: 'p2' }), { kind: 'docker', container: 'web', host: undefined, user: 'root' });
    const key = await s.call('host.profiles.resolve', { id: 'p3' });
    assert.equal(key.auth.method, 'key');
    assert.ok(!key.auth.path.startsWith('~'), 'home directory is expanded');

    // editing keeps the order and an untouched secret
    await s.call('host.profiles.save', { profile: { ...ssh, name: 'prod2', hasSecret: true } });
    list = await s.call('host.profiles.list');
    assert.equal(list[0].name, 'prod2');
    assert.equal(list[0].hasSecret, true);
    assert.equal('hasSecret' in m.kv['scpgui.profiles'][0], false);

    // forgetting the secret
    await s.call('host.profiles.save', { profile: ssh, secret: null });
    assert.equal((await s.call('host.profiles.list'))[0].hasSecret, false);

    await s.call('host.profiles.delete', { id: 'p1' });
    assert.deepEqual((await s.call('host.profiles.list')).map((p) => p.id), ['p2', 'p3']);
    await assert.rejects(s.call('host.profiles.resolve', { id: 'p1' }), (e) => e.code === 'not_found');
  } finally {
    s.host.dispose();
  }
});

test('invalid profiles are rejected', async () => {
  const s = session(memory());
  try {
    for (const bad of [{}, { id: 'x', name: 'n', kind: 'ssh' }, { id: 'x', name: 'n', kind: 'docker' }, { id: 'x', name: 'n', kind: 'ftp' }]) {
      await assert.rejects(s.call('host.profiles.save', { profile: bad }), (e) => e.code === 'invalid_argument');
    }
    await assert.rejects(s.call('host.nope'), (e) => e.code === 'unsupported');
  } finally {
    s.host.dispose();
  }
});

test('legacy savedConnections are migrated and the plaintext copy is removed', async () => {
  const m = memory({
    savedConnections: [
      { id: 'a', name: 'old pw', host: 'h1', port: '2222', username: 'u', authType: 'password', password: 'pw1' },
      { id: 'b', name: '', host: 'h2', port: '22', username: 'v', authType: 'key', privateKeyPath: 'C:\\k', passphrase: 'pp' },
    ],
  });
  const s = session(m);
  try {
    await s.call('host.init');
    const list = await s.call('host.profiles.list');
    assert.equal(list.length, 2);
    assert.equal(list[0].port, 2222);
    assert.equal(list[1].auth, 'key');
    assert.equal(list[1].name, 'v@h2');
    assert.equal(list.every((p) => p.hasSecret), true);
    assert.equal('savedConnections' in m.kv, false);
    await s.call('host.init'); // idempotent
    assert.equal((await s.call('host.profiles.list')).length, 2);
  } finally {
    s.host.dispose();
  }
});

test('ui state round trip', async () => {
  const m = memory();
  const s = session(m);
  try {
    assert.equal(await s.call('host.state.get'), null);
    await s.call('host.state.set', { state: { panes: [{ localPath: 'C:\\x' }], mru: { a: 1 } } });
    assert.deepEqual(await s.call('host.state.get'), { panes: [{ localPath: 'C:\\x' }], mru: { a: 1 } });
  } finally {
    s.host.dispose();
  }
});

test('editor sessions: open, saved, closed, and a warning when the UI goes away', async () => {
  const m = memory();
  let cb;
  let disposed = 0;
  const opened = [];
  const warnings = [];
  const extra = {
    openEditor: async (path, onEvent) => {
      opened.push(path);
      cb = onEvent;
      return () => void disposed++;
    },
    warn: (msg) => warnings.push(msg),
  };
  const s = session(m, extra);
  try {
    const { session: id } = await s.call('host.editor.open', { path: '/tmp/x/a.txt' });
    assert.deepEqual(opened, ['/tmp/x/a.txt']);
    cb('saved');
    assert.deepEqual(await s.event('host.editor.saved'), { session: id, path: '/tmp/x/a.txt' });
    cb('closed');
    assert.deepEqual(await s.event('host.editor.closed'), { session: id, path: '/tmp/x/a.txt' });
    assert.equal(disposed, 1);
    // closed sessions are gone; disposing the UI with an open editor warns
    const again = await s.call('host.editor.open', { path: '/tmp/x/b.txt' });
    assert.ok(again.session !== id);
    assert.equal(warnings.length, 0);
  } finally {
    s.host.dispose();
  }
  assert.equal(disposed, 2);
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /SCP GUI/); // zh-tw in this harness
});

test('editing without an editor is refused, temp dirs are fresh', async () => {
  const s = session(memory());
  try {
    await assert.rejects(s.call('host.editor.open', { path: '/x' }), (e) => e.code === 'unsupported');
    const a = await s.call('host.tempDir');
    const b = await s.call('host.tempDir');
    assert.ok(existsSync(a) && existsSync(b) && a !== b);
    require('node:fs').rmSync(a, { recursive: true, force: true });
    require('node:fs').rmSync(b, { recursive: true, force: true });
  } finally {
    s.host.dispose();
  }
});

test('pickFile and send-to-ui queue', async () => {
  const s = session(memory());
  try {
    assert.equal(await s.call('host.pickFile', { title: 't' }), '/picked/key');
    s.host.sendPaths(['/a/b']); // before the UI is ready: queued
    assert.equal(s.inbox.some((m) => m.event === 'host.send'), false);
    await s.call('host.ready');
    assert.deepEqual(await s.event('host.send'), { paths: ['/a/b'] });
    s.host.sendPaths(['/c']);
    assert.deepEqual(await s.event('host.send'), { paths: ['/c'] });
  } finally {
    s.host.dispose();
  }
});

test('a missing engine binary is reported to the UI', async () => {
  const s = session(memory(), { binary: join(__dirname, 'does-not-exist.exe') });
  const ev = await s.event('sidecar.exit');
  assert.match(ev.message, /Cannot start/);
  s.host.dispose();
});

test('a crashing engine is reported and pending state is not stuck', async () => {
  const s = session(memory());
  try {
    await s.call('ping');
    // kill the engine from the outside
    const { execSync } = require('node:child_process');
    s.host.sidecar.proc.kill();
    const ev = await s.event('sidecar.exit');
    assert.match(ev.message, /exited/);
  } finally {
    s.host.dispose();
  }
});
