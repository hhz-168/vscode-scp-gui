import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// Builds a platform specific .vsix that carries the Rust engine in ./bin.
// Cross builds: SCPGUI_VSCE_TARGET (e.g. linux-armhf), SCPGUI_CARGO_TARGET (e.g. armv7-unknown-linux-gnueabihf.2.28)
// and SCPGUI_CARGO_CMD (`build`, or `zigbuild` to pin the glibc version given after the triple).
const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '..', '..');
const target = process.env.SCPGUI_VSCE_TARGET || `${process.platform}-${process.arch}`; // e.g. win32-x64, linux-x64, darwin-arm64
const cargoTarget = process.env.SCPGUI_CARGO_TARGET || '';
const cargoCmd = process.env.SCPGUI_CARGO_CMD || 'build';
const exe = target.startsWith('win32') ? 'scpgui-core.exe' : 'scpgui-core';
const run = (cmd, args, cwd = repo) => execFileSync(cmd, args, { cwd, stdio: 'inherit', shell: process.platform === 'win32' });

run('cargo', [cargoCmd, '--release', '-p', 'scpgui-server', ...(cargoTarget ? ['--target', cargoTarget] : [])]);
run('npm', ['run', 'build', '-w', 'apps/ui']);

const targetDir = process.env.CARGO_TARGET_DIR || join(repo, 'target');
// zigbuild's `<triple>.<glibc>` form still writes to target/<triple>
const built = join(targetDir, ...(cargoTarget ? [cargoTarget.replace(/\.\d+(\.\d+)*$/, '')] : []), 'release', exe);
if (!existsSync(built)) throw new Error(`Engine not found: ${built}`);
rmSync(join(root, 'bin'), { recursive: true, force: true });
mkdirSync(join(root, 'bin'), { recursive: true });
const dest = join(root, 'bin', exe);
copyFileSync(built, dest);
if (!target.startsWith('win32')) chmodSync(dest, 0o755);

run('node', ['scripts/build.mjs', '--production'], root);
mkdirSync(join(repo, 'dist'), { recursive: true });
run('npx', ['vsce', 'package', '--target', target, '--no-dependencies', '--out', join(repo, 'dist')], root);
