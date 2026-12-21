import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// Builds a platform specific .vsix that carries the Rust engine in ./bin
const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '..', '..');
const exe = process.platform === 'win32' ? 'scpgui-core.exe' : 'scpgui-core';
const target = `${process.platform}-${process.arch}`; // e.g. win32-x64, linux-x64, darwin-arm64
const run = (cmd, args, cwd = repo) => execFileSync(cmd, args, { cwd, stdio: 'inherit', shell: process.platform === 'win32' });

run('cargo', ['build', '--release', '-p', 'scpgui-server']);
run('npm', ['run', 'build', '-w', 'apps/ui']);

const targetDir = process.env.CARGO_TARGET_DIR || join(repo, 'target');
const built = join(targetDir, 'release', exe);
if (!existsSync(built)) throw new Error(`Engine not found: ${built}`);
mkdirSync(join(root, 'bin'), { recursive: true });
const dest = join(root, 'bin', exe);
copyFileSync(built, dest);
if (process.platform !== 'win32') chmodSync(dest, 0o755);

run('node', ['scripts/build.mjs', '--production'], root);
mkdirSync(join(repo, 'dist'), { recursive: true });
run('npx', ['vsce', 'package', '--target', target, '--no-dependencies', '--out', join(repo, 'dist')], root);
