import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { en, zhTW } from './messages';

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    if (statSync(p).isDirectory()) return sources(p);
    return /\.(svelte|ts)$/.test(f) && !/(messages|test)\./.test(f) ? [p] : [];
  });
}

describe('messages', () => {
  it('every translation has the same placeholders as English', () => {
    for (const k of Object.keys(en) as (keyof typeof en)[]) {
      const ph = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
      expect(ph(zhTW[k]), k).toEqual(ph(en[k]));
    }
  });

  it('every key used in the UI exists', () => {
    const used = new Set<string>();
    for (const f of sources(join(__dirname, '..'))) {
      for (const m of readFileSync(f, 'utf8').matchAll(/\bt\('([a-zA-Z.]+)'/g)) used.add(m[1]);
    }
    expect(used.size).toBeGreaterThan(50);
    for (const k of used) expect(Object.keys(en), k).toContain(k);
  });

  it('no unused keys', () => {
    const text = sources(join(__dirname, '..')).map((f) => readFileSync(f, 'utf8')).join('\n');
    for (const k of Object.keys(en)) expect(text.includes(`'${k}'`), k).toBe(true);
  });
});
