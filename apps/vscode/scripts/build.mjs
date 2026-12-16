import { build } from 'esbuild';
import { cpSync, existsSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const bridgeOnly = process.argv.includes('--bridge-only');
const production = process.argv.includes('--production');

const common = { bundle: true, platform: 'node', target: 'node20', format: 'cjs', sourcemap: !production, minify: production, logLevel: 'info' };

await build({ ...common, entryPoints: [join(root, 'src/devbridge.ts')], outfile: join(root, 'out/devbridge.js') });
await build({ ...common, entryPoints: [join(root, 'src/host.ts')], outfile: join(root, 'out/host.js') });
if (!bridgeOnly) {
  await build({ ...common, entryPoints: [join(root, 'src/extension.ts')], outfile: join(root, 'out/extension.js'), external: ['vscode'] });
  const ui = join(root, '..', 'ui', 'dist');
  if (!existsSync(join(ui, 'app.js'))) throw new Error('Build the UI first: npm run build -w apps/ui');
  rmSync(join(root, 'media'), { recursive: true, force: true });
  mkdirSync(join(root, 'media'), { recursive: true });
  cpSync(join(ui, 'app.js'), join(root, 'media', 'app.js'));
  cpSync(join(ui, 'app.css'), join(root, 'media', 'app.css'));
}

