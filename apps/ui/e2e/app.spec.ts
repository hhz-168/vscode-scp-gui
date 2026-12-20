import { expect, test, type Locator, type Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, truncateSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';

/* ---------------------------------------------------------------- helpers */

const pane = (page: Page, i: number) => page.locator('section.pane').nth(i);
const row = (p: Locator, name: string) => p.locator(`.row[data-name="${name}"]`);

/** every path the (fake) editor was asked to open, in order */
const editorOpened = (): string[] => {
  const log = process.env.SCPGUI_FAKE_EDITOR!;
  return existsSync(log) ? readFileSync(log, 'utf8').split('\n').filter(Boolean) : [];
};

async function goTo(page: Page, i: number, path: string) {
  const p = pane(page, i);
  await p.locator('.crumbs').dblclick({ position: { x: 5, y: 5 } }).catch(async () => p.locator('.crumbs .fill').click());
  const input = p.locator('.pathinput');
  await input.fill(path);
  await input.press('Enter');
  await expect(p.locator('.crumbs')).toHaveAttribute('title', new RegExp(path.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + '$'));
}

async function select(p: Locator, ...names: string[]) {
  for (let i = 0; i < names.length; i++) await row(p, names[i]).click({ modifiers: i ? ['Control'] : [] });
}

async function waitJobs(page: Page, count = 1) {
  const jobs = page.getByTestId('job');
  await expect(jobs).toHaveCount(count);
  await expect(page.locator('[data-testid=job][data-phase=done]')).toHaveCount(count, { timeout: 60_000 });
}

function tmp(prefix = 'scpgui-ui-') {
  return mkdtempSync(join(tmpdir(), prefix));
}

function tree(root: string, prefix = ''): Record<string, string> {
  const out: Record<string, string> = {};
  for (const n of readdirSync(root)) {
    const p = join(root, n);
    if (statSync(p).isDirectory()) Object.assign(out, tree(p, prefix + n + '/'));
    else out[prefix + n] = readFileSync(p).toString('base64');
  }
  return out;
}

const docker = (...args: string[]) => execFileSync('docker', args, { encoding: 'utf8' }).trim();
const hasDocker = () => {
  try {
    return docker('inspect', '-f', '{{.State.Running}}', 'scpgui-test-debian') === 'true';
  } catch {
    return false;
  }
};
const hasSsh = () => {
  try {
    return docker('inspect', '-f', '{{.State.Running}}', 'scpgui-test-sshd') === 'true';
  } catch {
    return false;
  }
};

async function boot(page: Page) {
  await page.goto('/');
  await expect(page.locator('section.pane')).toHaveCount(2);
  await expect(pane(page, 0).locator('.status')).toContainText(/items/);
}

async function openManager(page: Page, i: number) {
  await page.getByTestId(`conn-picker-${i}`).click();
  await page.getByRole('menuitem', { name: 'Connections…' }).click();
  await expect(page.getByRole('dialog')).toBeVisible();
}

async function connectSsh(page: Page, i: number, name = 'e2e-ssh') {
  await openManager(page, i);
  await page.getByTestId('new-ssh').click();
  await page.getByTestId('f-name').fill(name);
  await page.getByTestId('f-host').fill('127.0.0.1');
  await page.getByTestId('f-port').fill('2222');
  await page.getByTestId('f-user').fill('tester');
  await page.getByTestId('f-secret').fill('pass123');
  await page.getByTestId('connect').click();
  // first contact: the host key has to be confirmed
  const dlg = page.getByRole('dialog', { name: 'Unknown host' });
  await expect(dlg).toContainText('fingerprint');
  await expect(dlg).toContainText('SHA256:');
  await dlg.getByRole('button', { name: 'Trust and connect' }).click();
  await expect(page.getByTestId(`conn-picker-${i}`)).toContainText(name);
  await expect(page.getByRole('dialog')).toHaveCount(0);
}

/* ---------------------------------------------------------------- tests */

test('local to local copy with all conflict policies', async ({ page }) => {
  const src = tmp('src-');
  const dst = tmp('dst-');
  writeFileSync(join(src, 'a.txt'), 'first');
  mkdirSync(join(src, 'sub'));
  writeFileSync(join(src, 'sub', 'b.txt'), 'second');
  writeFileSync(join(src, 'with space & ünï.txt'), 'unicode');

  await boot(page);
  await goTo(page, 0, src);
  await goTo(page, 1, dst);
  const left = pane(page, 0);
  const right = pane(page, 1);

  await select(left, 'a.txt', 'sub', 'with space & ünï.txt');
  await expect(left.locator('.status')).toContainText('3 selected');
  await page.getByTestId('to-right').click();
  await waitJobs(page, 1);
  await expect(row(right, 'a.txt')).toBeVisible();
  expect(tree(dst)).toEqual(tree(src));

  // change the source, copy again -> conflict dialog
  writeFileSync(join(src, 'a.txt'), 'CHANGED');
  await select(left, 'a.txt', 'sub');
  await page.getByTestId('to-right').click();
  let dlg = page.getByRole('dialog');
  await expect(dlg).toContainText('2 of 2 items already exist');
  await dlg.getByRole('button', { name: 'Skip existing' }).click();
  await waitJobs(page, 2);
  expect(readFileSync(join(dst, 'a.txt'), 'utf8')).toBe('first');

  await select(left, 'a.txt');
  await page.getByTestId('to-right').click();
  dlg = page.getByRole('dialog');
  await dlg.getByRole('button', { name: 'Keep both' }).click();
  await waitJobs(page, 3);
  expect(readFileSync(join(dst, 'a (1).txt'), 'utf8')).toBe('CHANGED');
  expect(readFileSync(join(dst, 'a.txt'), 'utf8')).toBe('first');

  await select(left, 'a.txt');
  await page.getByTestId('to-right').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Overwrite' }).click();
  await waitJobs(page, 4);
  expect(readFileSync(join(dst, 'a.txt'), 'utf8')).toBe('CHANGED');

  // cancelling the conflict dialog starts nothing
  await select(left, 'a.txt');
  await page.getByTestId('to-right').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
  await expect(page.getByTestId('job')).toHaveCount(4);

  await page.getByRole('button', { name: 'Clear finished' }).click();
  await expect(page.getByTestId('job')).toHaveCount(0);
  rmSync(src, { recursive: true, force: true });
  rmSync(dst, { recursive: true, force: true });
});

test('file operations, keyboard navigation and filtering', async ({ page }) => {
  const dir = tmp('ops-');
  for (const n of ['alpha.txt', 'beta.txt', 'Gamma.md', '.hidden']) writeFileSync(join(dir, n), n);
  mkdirSync(join(dir, 'zdir'));
  writeFileSync(join(dir, 'zdir', 'inner.txt'), 'x');

  await boot(page);
  await goTo(page, 0, dir);
  const p = pane(page, 0);
  await expect(p.locator('.row')).toHaveCount(5);
  // folders first
  await expect(p.locator('.row').first()).toHaveAttribute('data-name', 'zdir');

  // hidden toggle
  await p.getByTitle('Show hidden files').click();
  await expect(row(p, '.hidden')).toHaveCount(0);
  await p.getByTitle('Show hidden files').click();
  await expect(row(p, '.hidden')).toHaveCount(1);

  // filter
  await p.getByRole('searchbox', { name: 'Filter…' }).fill('ta');
  await expect(p.locator('.row')).toHaveCount(1);
  await expect(row(p, 'beta.txt')).toBeVisible();
  await p.getByRole('searchbox', { name: 'Filter…' }).fill('');

  // keyboard: arrows, Enter to open a folder, Backspace to go up
  await row(p, 'zdir').click();
  await p.getByRole('listbox').focus();
  await page.keyboard.press('Enter');
  await expect(p.locator('.crumbs')).toHaveAttribute('title', /zdir$/);
  await expect(row(p, 'inner.txt')).toBeVisible();
  await page.keyboard.press('Backspace');
  await expect(row(p, 'alpha.txt')).toBeVisible();

  // new folder (+ invalid name rejected)
  await p.getByTitle('New folder').click();
  let dlg = page.getByRole('dialog');
  await dlg.getByRole('textbox').fill('bad/name');
  await expect(dlg.getByRole('button', { name: 'Create' })).toBeDisabled();
  await dlg.getByRole('textbox').fill('made folder');
  await dlg.getByRole('button', { name: 'Create' }).click();
  await expect(row(p, 'made folder')).toBeVisible();
  expect(existsSync(join(dir, 'made folder'))).toBe(true);

  // rename with F2
  await row(p, 'alpha.txt').click();
  await page.keyboard.press('F2');
  dlg = page.getByRole('dialog');
  await dlg.getByRole('textbox').fill('omega.txt');
  await page.keyboard.press('Enter');
  await expect(row(p, 'omega.txt')).toBeVisible();
  expect(existsSync(join(dir, 'omega.txt'))).toBe(true);

  // rename onto an existing name must fail, not clobber
  await row(p, 'omega.txt').click();
  await page.keyboard.press('F2');
  await page.getByRole('dialog').getByRole('textbox').fill('beta.txt');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('status')).toContainText(/exist/i);
  expect(readFileSync(join(dir, 'beta.txt'), 'utf8')).toBe('beta.txt');

  // delete two with confirmation (Cancel first)
  await select(p, 'omega.txt', 'beta.txt');
  await page.keyboard.press('Delete');
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
  expect(existsSync(join(dir, 'beta.txt'))).toBe(true);
  await page.keyboard.press('Delete');
  await expect(page.getByRole('dialog')).toContainText('Delete 2 items');
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  await expect(row(p, 'beta.txt')).toHaveCount(0);
  expect(existsSync(join(dir, 'beta.txt'))).toBe(false);
  expect(existsSync(join(dir, 'omega.txt'))).toBe(false);

  // ctrl+A, shift ranges
  await page.getByRole('listbox').first().focus();
  await page.keyboard.press('Control+a');
  await expect(p.locator('.status')).toContainText('selected');
  rmSync(dir, { recursive: true, force: true });
});

test('virtual list stays light with thousands of entries', async ({ page }) => {
  const dir = tmp('many-');
  for (let i = 0; i < 6000; i++) writeFileSync(join(dir, `file-${String(i).padStart(5, '0')}.txt`), '');
  await boot(page);
  await goTo(page, 0, dir);
  const p = pane(page, 0);
  await expect(p.locator('.status')).toContainText('6000 items');
  expect(await p.locator('.row').count()).toBeLessThan(120);
  // scroll to the very bottom
  await p.getByRole('listbox').focus();
  await page.keyboard.press('End');
  await expect(row(p, 'file-05999.txt')).toBeVisible();
  await page.keyboard.press('Home');
  await expect(row(p, 'file-00000.txt')).toBeVisible();
  // filter narrows quickly
  await p.getByRole('searchbox', { name: 'Filter…' }).fill('05999');
  await expect(p.locator('.row')).toHaveCount(1);
  rmSync(dir, { recursive: true, force: true });
});

test('drag and drop between panes, also onto a folder row', async ({ page }) => {
  const src = tmp('dnd-src-');
  const dst = tmp('dnd-dst-');
  writeFileSync(join(src, 'drag.txt'), 'dragged');
  mkdirSync(join(dst, 'target'));
  await boot(page);
  await goTo(page, 0, src);
  await goTo(page, 1, dst);
  await row(pane(page, 0), 'drag.txt').dragTo(row(pane(page, 1), 'target'));
  await waitJobs(page, 1);
  expect(readFileSync(join(dst, 'target', 'drag.txt'), 'utf8')).toBe('dragged');
  await row(pane(page, 0), 'drag.txt').dragTo(pane(page, 1).locator('.listwrap'), { targetPosition: { x: 100, y: 150 } });
  await expect(page.locator('[data-testid=job][data-phase=done]')).toHaveCount(2);
  expect(readFileSync(join(dst, 'drag.txt'), 'utf8')).toBe('dragged');
  rmSync(src, { recursive: true, force: true });
  rmSync(dst, { recursive: true, force: true });
});

test('keyboard conveniences: type-ahead, Tab, Enter edits, Ctrl+arrow copies, menus show shortcuts', async ({ page }) => {
  const src = tmp('kb-src-');
  const dst = tmp('kb-dst-');
  for (const n of ['apple.txt', 'banana.txt', 'blueberry.txt', 'cherry.txt']) writeFileSync(join(src, n), n);
  mkdirSync(join(src, 'box'));
  await boot(page);
  await goTo(page, 0, src);
  await goTo(page, 1, dst);
  const left = pane(page, 0);
  const right = pane(page, 1);

  await left.getByRole('listbox').focus();
  // typing jumps; repeating a letter cycles through matches
  await page.keyboard.type('ch');
  await expect(row(left, 'cherry.txt')).toHaveAttribute('aria-selected', 'true');
  await page.waitForTimeout(900);
  await page.keyboard.press('b');
  await expect(row(left, 'box')).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('b');
  await expect(row(left, 'banana.txt')).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('b');
  await expect(row(left, 'blueberry.txt')).toHaveAttribute('aria-selected', 'true');

  // Ctrl+arrow copies the selection to the other pane
  await page.keyboard.press('Control+ArrowRight');
  await waitJobs(page, 1);
  expect(readFileSync(join(dst, 'blueberry.txt'), 'utf8')).toBe('blueberry.txt');
  await expect(page.getByTestId('job')).toContainText('This computer → This computer');

  // Enter and double-click open a local file in the editor instead (no transfer)
  const opened = editorOpened().length;
  await page.keyboard.press('Enter');
  await expect.poll(() => editorOpened().length).toBe(opened + 1);
  expect(editorOpened().at(-1)).toContain('blueberry.txt');
  await row(left, 'apple.txt').dblclick();
  await expect.poll(() => editorOpened().length).toBe(opened + 2);
  expect(editorOpened().at(-1)).toContain('apple.txt');
  await expect(page.getByTestId('job')).toHaveCount(1);

  // Escape clears the selection, Tab moves to the other pane
  await left.getByRole('listbox').focus();
  await page.keyboard.press('Escape');
  await expect(left.locator('.row[aria-selected=true]')).toHaveCount(0);
  await page.keyboard.press('Tab');
  await expect(right).toHaveClass(/active/);
  await expect(right.getByRole('listbox')).toBeFocused();

  // context menu: multi-selection label, shortcuts, F7 new folder
  await select(left, 'banana.txt', 'cherry.txt');
  await row(left, 'cherry.txt').click({ button: 'right' });
  const m = page.getByRole('menu');
  await expect(m.getByRole('menuitem', { name: /Copy 2 items to/ })).toBeVisible();
  await expect(m.getByRole('menuitem', { name: 'Rename' })).toContainText('F2');
  await page.keyboard.press('Escape');
  await expect(m).toHaveCount(0);
  await left.getByRole('listbox').focus();
  await page.keyboard.press('F7');
  await page.getByRole('dialog').getByRole('textbox').fill('via-f7');
  await page.keyboard.press('Enter');
  await expect(row(left, 'via-f7')).toBeVisible();

  // the transfer panel can jump to the destination
  await goTo(page, 1, src);
  await page.getByTestId('job').first().getByTitle('Show destination folder').click();
  await expect(right.locator('.crumbs')).toHaveAttribute('title', new RegExp(dst.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));
  rmSync(src, { recursive: true, force: true });
  rmSync(dst, { recursive: true, force: true });
});

test('dropping files from the VS Code explorer uploads them', async ({ page }) => {
  const src = tmp('drop-src-');
  const dst = tmp('drop-dst-');
  writeFileSync(join(src, 'from explorer.txt'), 'dropped');
  await boot(page);
  await goTo(page, 1, dst);
  const uri = pathToFileURL(join(src, 'from explorer.txt')).href;
  await pane(page, 1)
    .locator('.listwrap')
    .evaluate((el, u) => {
      const dt = new DataTransfer();
      dt.setData('application/vnd.code.uri-list', u);
      for (const type of ['dragover', 'drop']) el.dispatchEvent(new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true }));
    }, uri);
  await waitJobs(page, 1);
  expect(readFileSync(join(dst, 'from explorer.txt'), 'utf8')).toBe('dropped');
  rmSync(src, { recursive: true, force: true });
  rmSync(dst, { recursive: true, force: true });
});

test('folders, sorting and hidden-file setting survive a reload', async ({ page }) => {
  const dir = tmp('persist-');
  writeFileSync(join(dir, '.secret'), '');
  writeFileSync(join(dir, 'b.txt'), 'bb');
  writeFileSync(join(dir, 'a.txt'), 'a');
  await boot(page);
  await goTo(page, 0, dir);
  const p = pane(page, 0);
  await p.getByTitle('Show hidden files').click();
  await p.getByRole('button', { name: /^Size/ }).click();
  await expect(row(p, '.secret')).toHaveCount(0);
  await page.waitForTimeout(700); // state is saved debounced

  await page.reload();
  await expect(p.locator('.crumbs')).toHaveAttribute('title', new RegExp(dir.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));
  await expect(row(p, '.secret')).toHaveCount(0);
  await expect(p.locator('.row').first()).toHaveAttribute('data-name', 'a.txt');
  await expect(p.getByRole('button', { name: /^Size/ })).toContainText('▲');

  // restore defaults for the following tests
  await p.getByTitle('Show hidden files').click();
  await p.getByRole('button', { name: /^Name/ }).click();
  await page.waitForTimeout(700);
  rmSync(dir, { recursive: true, force: true });
});

test.describe('ssh', () => {
  test.skip(!hasSsh(), 'test sshd container is not running (tests/env/up.ps1)');

  test('connect, browse, upload, download, manage files, profile persistence', async ({ page }) => {
    const local = tmp('ssh-local-');
    const back = tmp('ssh-back-');
    writeFileSync(join(local, 'up.txt'), 'uploaded via ui');
    mkdirSync(join(local, 'proj'));
    mkdirSync(join(local, 'proj', 'deep'));
    writeFileSync(join(local, 'proj', 'deep', 'x.bin'), Buffer.from([0, 1, 2, 3, 255, 254]));
    writeFileSync(join(local, 'proj', 'it\'s $(touch pwned).txt'), 'hostile');

    await boot(page);
    await goTo(page, 0, local);
    await connectSsh(page, 1);
    const remote = pane(page, 1);
    await expect(remote.locator('.crumbs')).toHaveAttribute('title', '/home/tester');

    // upload via the arrow button
    await select(pane(page, 0), 'up.txt', 'proj');
    await page.getByTestId('to-right').click();
    await waitJobs(page, 1);
    await expect(row(remote, 'proj')).toBeVisible();
    await expect(row(remote, 'up.txt')).toBeVisible();
    await expect(page.getByTestId('job')).toContainText('2 items');

    // look inside
    await row(remote, 'proj').dblclick();
    await expect(row(remote, 'deep')).toBeVisible();
    await expect(row(remote, "it's $(touch pwned).txt")).toBeVisible();
    await remote.getByTitle('Parent folder').click();

    // remote file ops
    await remote.getByTitle('New folder').click();
    await page.getByRole('dialog').getByRole('textbox').fill('made-remotely');
    await page.keyboard.press('Enter');
    await expect(row(remote, 'made-remotely')).toBeVisible();
    await row(remote, 'made-remotely').click();
    await page.keyboard.press('F2');
    await page.getByRole('dialog').getByRole('textbox').fill('renamed');
    await page.keyboard.press('Enter');
    await expect(row(remote, 'renamed')).toBeVisible();
    await row(remote, 'renamed').click();
    await page.keyboard.press('Delete');
    await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
    await expect(row(remote, 'renamed')).toHaveCount(0);

    // download everything back and compare
    await goTo(page, 0, back);
    await select(remote, 'proj', 'up.txt');
    await page.getByTestId('to-left').click();
    await waitJobs(page, 2);
    expect(tree(back)).toEqual(tree(local));

    // transfer panel details
    await expect(page.getByTestId('job').first()).toContainText('file(s)');

    // reload: the pane offers to go back where it was; the saved password means no prompts at all
    await remote.locator('.crumbs').dblclick({ position: { x: 5, y: 5 } });
    await remote.locator('.pathinput').fill('/home/tester/proj');
    await remote.locator('.pathinput').press('Enter');
    await expect(row(remote, 'deep')).toBeVisible();
    await page.waitForTimeout(700);
    await page.reload();
    await expect(page.locator('section.pane')).toHaveCount(2);
    const resume = page.getByTestId('resume-1');
    await expect(resume).toContainText('e2e-ssh');
    await expect(resume).toContainText('/home/tester/proj');
    await resume.getByRole('button', { name: 'Reconnect' }).click();
    await expect(page.getByTestId('conn-picker-1')).toContainText('e2e-ssh');
    await expect(row(pane(page, 1), 'deep')).toBeVisible();

    // disconnect, then reconnect with one click from the connection picker
    await page.getByTestId('conn-picker-1').click();
    await page.getByRole('menuitem', { name: /Disconnect/ }).click();
    await expect(page.getByTestId('conn-picker-1')).toContainText('This computer');
    await page.getByTestId('conn-picker-1').click();
    await page.getByRole('menuitem', { name: /e2e-ssh.*tester@127\.0\.0\.1:2222/ }).click();
    await expect(page.getByTestId('conn-picker-1')).toContainText('e2e-ssh');
    await expect(row(pane(page, 1), 'proj')).toBeVisible();
    await page.getByTestId('conn-picker-1').click();
    await page.getByRole('menuitem', { name: /Disconnect/ }).click();

    await openManager(page, 1);
    await expect(page.getByRole('dialog').getByRole('button', { name: 'e2e-ssh' })).toBeVisible();
    await page.getByRole('dialog').getByRole('button', { name: 'e2e-ssh' }).click();
    await expect(page.getByTestId('f-secret')).toHaveAttribute('placeholder', /saved/);
    await page.getByTestId('connect').click();
    await expect(page.getByTestId('conn-picker-1')).toContainText('e2e-ssh');
    await expect(row(pane(page, 1), 'proj')).toBeVisible();

    // cleanup the remote side
    await select(pane(page, 1), 'proj', 'up.txt');
    await page.keyboard.press('Delete');
    await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
    await expect(row(pane(page, 1), 'proj')).toHaveCount(0);
    rmSync(local, { recursive: true, force: true });
    rmSync(back, { recursive: true, force: true });
  });

  test('wrong password is reported and can be corrected', async ({ page }) => {
    await boot(page);
    await openManager(page, 1);
    await page.getByTestId('new-ssh').click();
    await page.getByTestId('f-name').fill('bad-pass');
    await page.getByTestId('f-host').fill('127.0.0.1');
    await page.getByTestId('f-port').fill('2222');
    await page.getByTestId('f-user').fill('tester');
    await page.getByTestId('f-secret').fill('nope');
    await page.getByTestId('connect').click();
    // the key is already trusted from the previous test (shared known_hosts)
    const dlg = page.getByRole('dialog', { name: 'Authentication required' });
    await expect(dlg).toContainText('Password');
    await dlg.getByRole('textbox').fill('pass123');
    await dlg.getByRole('button', { name: 'Connect' }).click();
    await expect(page.getByTestId('conn-picker-1')).toContainText('bad-pass');
  });
});

test.describe('docker', () => {
  test.skip(!hasDocker(), 'test containers are not running (tests/env/up.ps1)');

  test('pick a container, upload and download a tree', async ({ page }) => {
    const local = tmp('dk-local-');
    const back = tmp('dk-back-');
    mkdirSync(join(local, 'site', 'css'), { recursive: true });
    writeFileSync(join(local, 'site', 'index.html'), '<h1>hi</h1>');
    writeFileSync(join(local, 'site', 'css', 'a b.css'), 'body{}');
    docker('exec', 'scpgui-test-debian', 'sh', '-c', 'rm -rf /tmp/ui-e2e && mkdir -p /tmp/ui-e2e');

    await boot(page);
    await goTo(page, 0, local);
    await openManager(page, 1);
    await page.getByTestId('new-docker').click();
    // running containers are offered as chips
    await page.getByRole('button', { name: 'scpgui-test-debian' }).click();
    await expect(page.getByTestId('f-container')).toHaveValue('scpgui-test-debian');
    await page.getByTestId('connect').click();
    await expect(page.getByTestId('conn-picker-1')).toContainText('scpgui-test-debian');

    await goTo(page, 1, '/tmp/ui-e2e');
    await select(pane(page, 0), 'site');
    await page.getByTestId('to-right').click();
    await waitJobs(page, 1);
    await expect(row(pane(page, 1), 'site')).toBeVisible();
    expect(docker('exec', 'scpgui-test-debian', 'cat', '/tmp/ui-e2e/site/css/a b.css')).toBe('body{}');

    await goTo(page, 0, back);
    await select(pane(page, 1), 'site');
    await page.getByTestId('to-left').click();
    await waitJobs(page, 2);
    expect(tree(back)).toEqual(tree(local));

    docker('exec', 'scpgui-test-debian', 'rm', '-rf', '/tmp/ui-e2e');
    rmSync(local, { recursive: true, force: true });
    rmSync(back, { recursive: true, force: true });
  });

  test('double-click a remote file edits it: every save goes back, changes on the server are asked about', async ({ page }) => {
    docker('exec', 'scpgui-test-debian', 'sh', '-c', 'rm -rf /tmp/ui-edit && mkdir -p /tmp/ui-edit && echo original > /tmp/ui-edit/note.txt');

    await boot(page);
    await openManager(page, 1);
    await page.getByTestId('new-docker').click();
    await page.getByTestId('f-container').fill('scpgui-test-debian');
    await page.getByTestId('connect').click();
    await expect(page.getByTestId('conn-picker-1')).toContainText('scpgui-test-debian');
    await goTo(page, 1, '/tmp/ui-edit');
    const remote = pane(page, 1);

    // double-click downloads a copy to a temp folder and opens it
    const before = editorOpened().length;
    await row(remote, 'note.txt').dblclick();
    await expect.poll(() => editorOpened().length).toBe(before + 1);
    const local = editorOpened().at(-1)!;
    expect(local).toContain('scpgui-edit-');
    expect(readFileSync(local, 'utf8')).toBe('original\n');
    await waitJobs(page, 1);

    // saving in the editor uploads the new content
    writeFileSync(local, 'edited in the editor\n');
    await waitJobs(page, 2);
    expect(docker('exec', 'scpgui-test-debian', 'cat', '/tmp/ui-edit/note.txt')).toBe('edited in the editor');

    // someone changes the file on the server meanwhile: asked before overwriting
    await new Promise((r) => setTimeout(r, 1100)); // mtimes have one-second resolution
    docker('exec', 'scpgui-test-debian', 'sh', '-c', 'echo from-server > /tmp/ui-edit/note.txt');
    writeFileSync(local, 'second edit\n');
    const dlg = page.getByRole('dialog', { name: 'File changed on the server' });
    await expect(dlg).toContainText('note.txt');
    await dlg.getByRole('button', { name: 'Cancel' }).click();
    await expect(page.getByRole('status').filter({ hasText: 'Not uploaded' })).toBeVisible();
    expect(docker('exec', 'scpgui-test-debian', 'cat', '/tmp/ui-edit/note.txt')).toBe('from-server');

    // saving again asks again; overwriting goes through
    writeFileSync(local, 'third\n');
    await page.getByRole('dialog', { name: 'File changed on the server' }).getByRole('button', { name: 'Overwrite' }).click();
    await waitJobs(page, 3);
    expect(docker('exec', 'scpgui-test-debian', 'cat', '/tmp/ui-edit/note.txt')).toBe('third');

    // closing the editor tab removes the local copy
    writeFileSync(local + '.close', '');
    await expect.poll(() => existsSync(dirname(local))).toBe(false);

    docker('exec', 'scpgui-test-debian', 'rm', '-rf', '/tmp/ui-edit');
  });

  test('a running transfer can be cancelled and leaves no partial file', async ({ page }) => {
    const local = tmp('dk-big-');
    const big = join(local, 'big.bin');
    writeFileSync(big, '');
    truncateSync(big, 900 * 1024 * 1024);
    docker('exec', 'scpgui-test-alpine', 'sh', '-c', 'rm -rf /tmp/cancel && mkdir -p /tmp/cancel');

    await boot(page);
    await goTo(page, 0, local);
    // reuse the profile from the previous test or make one
    await openManager(page, 1);
    await page.getByTestId('new-docker').click();
    await page.getByTestId('f-container').fill('scpgui-test-alpine');
    await page.getByTestId('connect').click();
    await expect(page.getByTestId('conn-picker-1')).toContainText('scpgui-test-alpine');
    await goTo(page, 1, '/tmp/cancel');

    await select(pane(page, 0), 'big.bin');
    await page.getByTestId('to-right').click();
    const job = page.getByTestId('job');
    await expect(job).toContainText('MB', { timeout: 20_000 });
    await job.getByTitle('Cancel', { exact: true }).click();
    await expect(page.locator('[data-testid=job][data-phase=done]')).toHaveCount(1, { timeout: 20_000 });
    await expect(job).toContainText('Cancelled');
    await page.waitForTimeout(500);
    expect(docker('exec', 'scpgui-test-alpine', 'sh', '-c', 'ls /tmp/cancel | wc -l')).toBe('0');
    docker('exec', 'scpgui-test-alpine', 'rm', '-rf', '/tmp/cancel');
    rmSync(local, { recursive: true, force: true });
  });
});

test('unreachable host gives a readable error, not a hang', async ({ page }) => {
  await boot(page);
  await openManager(page, 1);
  await page.getByTestId('new-ssh').click();
  await page.getByTestId('f-host').fill('127.0.0.1');
  await page.getByTestId('f-port').fill('1');
  await page.getByTestId('f-user').fill('nobody');
  await page.getByTestId('f-secret').fill('x');
  await page.getByTestId('connect').click();
  await expect(page.getByRole('status').first()).toContainText(/127\.0\.0\.1|refused|connect/i, { timeout: 30_000 });
  // still usable
  await expect(page.getByTestId('conn-picker-1')).toContainText('This computer');
});

