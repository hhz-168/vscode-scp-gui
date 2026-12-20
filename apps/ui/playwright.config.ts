import { defineConfig } from '@playwright/test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

// A throw-away state dir keeps the user's profiles and ~/.ssh/known_hosts untouched.
const state = mkdtempSync(join(tmpdir(), 'scpgui-e2e-'));
process.on('exit', () => rmSync(state, { recursive: true, force: true }));
const exe = process.platform === 'win32' ? 'scpgui-core.exe' : 'scpgui-core';
const port = Number(process.env.SCPGUI_PORT ?? 5199);
// Stands in for VS Code's editor: the dev bridge logs every opened file here (see devbridge.ts).
// Derived from the port, not from the state dir, because Playwright evaluates this file again in
// every worker and the server must write where the tests read.
process.env.SCPGUI_FAKE_EDITOR = join(tmpdir(), `scpgui-e2e-editor-${port}.log`);

export default defineConfig({
  testDir: './e2e',
  timeout: 90_000,
  expect: { timeout: 10_000 },
  workers: 1,
  fullyParallel: false,
  reporter: [['list']],
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    channel: process.env.PW_CHANNEL ?? (process.platform === 'win32' ? 'msedge' : undefined),
    viewport: { width: 1280, height: 800 },
    screenshot: 'only-on-failure',
    trace: 'retain-on-failure',
  },
  outputDir: './test-results',
  webServer: {
    command: 'node ../vscode/out/devbridge.js',
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    env: {
      SCPGUI_PORT: String(port),
      SCPGUI_BIN: resolve('../../target/release', exe),
      SCPGUI_UI_DIR: resolve('dist'),
      SCPGUI_STATE: join(state, 'state.json'),
      SCPGUI_KNOWN_HOSTS: join(state, 'known_hosts'),
      SCPGUI_FAKE_EDITOR: process.env.SCPGUI_FAKE_EDITOR,
    },
  },
});
