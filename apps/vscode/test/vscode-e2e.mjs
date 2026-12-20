// Drives a real VS Code (downloaded by @vscode/test-electron) with the extension loaded from this folder.
//   node test/vscode-e2e.mjs      (build first: npm run build -w apps/ui && npm run build -w apps/vscode)
import { _electron as electron, expect } from '@playwright/test';
import { downloadAndUnzipVSCode } from '@vscode/test-electron';
import { mkdirSync, mkdtempSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const shots = join(root, '.vscode-test', 'shots');
mkdirSync(shots, { recursive: true });

const exe = await downloadAndUnzipVSCode({ cachePath: join(root, '.vscode-test') });
const work = mkdtempSync(join(tmpdir(), 'scpgui-vsc-'));
const workspace = join(work, 'workspace');
mkdirSync(workspace);
writeFileSync(join(workspace, 'hello.txt'), 'hello from vscode');
mkdirSync(join(workspace, 'folder'));
writeFileSync(join(workspace, 'folder', 'inner.txt'), 'inner');
const userData = join(work, 'user');
mkdirSync(join(userData, 'User'), { recursive: true });
writeFileSync(
  join(userData, 'User', 'settings.json'),
  JSON.stringify({
    'workbench.startupEditor': 'none',
    'telemetry.telemetryLevel': 'off',
    'update.mode': 'none',
    'extensions.autoUpdate': false,
    'security.workspace.trust.enabled': false,
    'workbench.tips.enabled': false,
    'window.restoreWindows': 'none',
  }),
);

const app = await electron.launch({
  executablePath: exe,
  args: [
    `--extensionDevelopmentPath=${root}`,
    `--user-data-dir=${userData}`,
    `--extensions-dir=${join(work, 'ext')}`,
    '--skip-welcome',
    '--skip-release-notes',
    '--disable-gpu',
    '--no-sandbox',
    workspace,
  ],
  env: { ...process.env, SCPGUI_E2E: '1' },
});

let failed = false;
const step = async (name, fn) => {
  try {
    await fn();
    console.log('  ok  ', name);
  } catch (e) {
    failed = true;
    console.log('  FAIL', name, '\n', e.message.split('\n').slice(0, 8).join('\n'));
    throw e;
  }
};

try {
  const page = await app.firstWindow();
  page.setDefaultTimeout(30_000);
  await page.waitForSelector('.monaco-workbench');
  await page.setViewportSize({ width: 1400, height: 900 }).catch(() => {});

  const palette = async (text) => {
    await page.keyboard.press('F1');
    const input = page.locator('.quick-input-widget input');
    await input.fill('>' + text);
    await page.waitForTimeout(600);
    await page.keyboard.press('Enter');
  };
  const webview = () => page.frameLocator('iframe.webview.ready').last().frameLocator('iframe');

  await step('open the transfer panel from the command palette', async () => {
    await palette('SCP GUI: Open File Transfer in Editor');
    await expect(webview().locator('section.pane')).toHaveCount(2);
    await expect(webview().locator('section.pane').first().locator('.status')).toContainText('items');
  });

  await step('local pane lists the workspace, folders first', async () => {
    const left = webview().locator('section.pane').first();
    await left.locator('.crumbs .fill').click();
    await left.locator('.pathinput').fill(workspace);
    await page.keyboard.press('Enter');
    await expect(left.locator('.row[data-name="hello.txt"]')).toBeVisible();
    await expect(left.locator('.row').first()).toHaveAttribute('data-name', 'folder');
  });

  await step('local to local copy works inside VS Code', async () => {
    const dest = join(work, 'dest');
    mkdirSync(dest);
    const w = webview();
    const right = w.locator('section.pane').nth(1);
    await right.locator('.crumbs .fill').click();
    await right.locator('.pathinput').fill(dest);
    await page.keyboard.press('Enter');
    await expect(right.locator('.status')).toContainText('0 items');
    await w.locator('section.pane').first().locator('.row[data-name="folder"]').click();
    await w.getByTestId('to-right').click();
    await expect(w.locator('[data-testid=job][data-phase=done]')).toHaveCount(1);
    expect(readFileSync(join(dest, 'folder', 'inner.txt'), 'utf8')).toBe('inner');
  });

  await step('double-clicking a local file opens it in a VS Code editor tab', async () => {
    await webview().locator('section.pane').first().locator('.row[data-name="hello.txt"]').dblclick();
    await expect(page.getByRole('tab', { name: /hello\.txt/ }).first()).toBeVisible();
    await expect(page.locator('.monaco-editor').first()).toContainText('hello from vscode');
  });

  await step('theme colours come from VS Code', async () => {
    const color = await webview().locator('body').evaluate((b) => getComputedStyle(b).backgroundColor);
    // default dark+ editor/sidebar colours, not our fallback palette lookups failing to transparent
    expect(color).not.toBe('rgba(0, 0, 0, 0)');
  });

  await page.screenshot({ path: join(shots, 'panel.png') });

  await step('"Send to SCP GUI" selects the file in the local pane', async () => {
    // open hello.txt in an editor then run the command
    await page.keyboard.press('Control+p');
    await page.locator('.quick-input-widget input').fill('hello.txt');
    await page.waitForTimeout(600);
    await page.keyboard.press('Enter');
    await page.waitForTimeout(800);
    await palette('SCP GUI: Send to SCP GUI');
    const left = webview().locator('section.pane').first();
    await expect(left.locator('.row[data-name="hello.txt"].selected')).toBeVisible();
    await expect(webview().getByRole('status').filter({ hasText: 'selected from the explorer' })).toBeVisible();
  });

  await step('sidebar view loads as well', async () => {
    await palette('View: Show SCP GUI');
    await page.waitForTimeout(500);
    await page.waitForTimeout(1500);
    await page.screenshot({ path: join(shots, 'sidebar.png') });
    const frames = page.locator('iframe.webview.ready');
    await expect.poll(async () => frames.count()).toBeGreaterThanOrEqual(2);
  });
} catch (e) {
  failed = true;
  try {
    const p = await app.firstWindow();
    await p.screenshot({ path: join(shots, 'failure.png') });
  } catch {}
} finally {
  await app.close().catch(() => {});
  rmSync(work, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);



