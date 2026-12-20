import { describe, expect, it } from 'vitest';
import {
  baseName,
  breadcrumbs,
  dirName,
  fileUriToPath,
  filterEntries,
  formatDuration,
  formatMode,
  formatSize,
  joinPath,
  sortEntries,
  validName,
} from './util';
import type { Entry } from './types';

const e = (name: string, kind: Entry['kind'] = 'file', size = 0, mtime?: number): Entry => ({ name, kind, size, mtime });

describe('format', () => {
  it('sizes', () => {
    expect(formatSize(0)).toBe('0 B');
    expect(formatSize(1023)).toBe('1023 B');
    expect(formatSize(1024)).toBe('1.00 KB');
    expect(formatSize(1536)).toBe('1.50 KB');
    expect(formatSize(10 * 1024 * 1024)).toBe('10.0 MB');
    expect(formatSize(300 * 1024 ** 3)).toBe('300 GB');
  });
  it('modes', () => {
    expect(formatMode(0o755)).toBe('rwxr-xr-x');
    expect(formatMode(0o640)).toBe('rw-r-----');
    expect(formatMode(undefined)).toBe('');
  });
  it('durations', () => {
    expect(formatDuration(1500)).toBe('1.5s');
    expect(formatDuration(65_000)).toBe('1m 05s');
    expect(formatDuration(3_700_000)).toBe('1h 01m');
  });
});

describe('sorting and filtering', () => {
  const list = [e('b.txt', 'file', 5), e('a.txt', 'file', 50), e('z', 'dir'), e('10.txt'), e('2.txt'), e('.hidden'), e('link', 'symlink')];
  it('puts folders first and sorts naturally', () => {
    const names = sortEntries(list, 'name', true).map((x) => x.name);
    expect(names[0]).toBe('z');
    expect(names.indexOf('2.txt')).toBeLessThan(names.indexOf('10.txt'));
  });
  it('descending keeps folders on top', () => {
    const names = sortEntries(list, 'name', false).map((x) => x.name);
    expect(names[0]).toBe('z');
    expect(names[names.length - 1]).toBe('.hidden');
  });
  it('sorts by size', () => {
    const names = sortEntries(list.filter((x) => x.size > 0), 'size', false).map((x) => x.name);
    expect(names).toEqual(['a.txt', 'b.txt']);
  });
  it('treats symlinks to dirs as folders', () => {
    const l: Entry = { name: 'ld', kind: 'symlink', target_kind: 'dir', size: 0 };
    expect(sortEntries([e('a'), l], 'name', true)[0].name).toBe('ld');
  });
  it('filters by text and hidden', () => {
    expect(filterEntries(list, 'TXT', true).length).toBe(4);
    expect(filterEntries(list, '', false).some((x) => x.name === '.hidden')).toBe(false);
  });
});

describe('paths', () => {
  it('joins', () => {
    expect(joinPath('/a', 'b', '/')).toBe('/a/b');
    expect(joinPath('/', 'b', '/')).toBe('/b');
    expect(joinPath('C:\\', 'x', '\\')).toBe('C:\\x');
    expect(joinPath('C:\\a', 'x', '\\')).toBe('C:\\a\\x');
    expect(joinPath('', 'C:\\', '\\')).toBe('C:\\');
  });
  it('breadcrumbs for posix and windows', () => {
    expect(breadcrumbs('/a/b', '/')).toEqual([
      { label: '/', path: '/' },
      { label: 'a', path: '/a' },
      { label: 'b', path: '/a/b' },
    ]);
    const w = breadcrumbs('C:\\Users\\me', '\\');
    expect(w.map((x) => x.path)).toEqual(['', 'C:\\', 'C:\\Users', 'C:\\Users\\me']);
  });
  it('base and dir names', () => {
    expect(baseName('/a/b/c.txt')).toBe('c.txt');
    expect(baseName('C:\\a\\b\\')).toBe('b');
    expect(dirName('/a/b')).toBe('/a');
    expect(dirName('/a')).toBe('/');
    expect(dirName('C:\\a')).toBe('C:\\');
  });
  it('converts file URIs from the VS Code explorer', () => {
    expect(fileUriToPath('file:///c%3A/Users/me/a%20b.txt', true)).toBe('c:\\Users\\me\\a b.txt');
    expect(fileUriToPath('file:///C:/x', true)).toBe('C:\\x');
    expect(fileUriToPath('file://server/share/f.txt', true)).toBe('\\\\server\\share\\f.txt');
    expect(fileUriToPath('file:///home/me/%E4%B8%AD.txt', false)).toBe('/home/me/中.txt');
    expect(fileUriToPath('vscode-remote://x/y', false)).toBeNull();
  });
  it('validates names', () => {
    expect(validName('ok name.txt')).toBe(true);
    for (const bad of ['', '.', '..', 'a/b', 'a\\b']) expect(validName(bad)).toBe(false);
  });
});
