import type { Entry } from './types';

export function formatSize(n: number): string {
  if (!Number.isFinite(n) || n < 0) return '';
  if (n < 1024) return `${n} B`;
  const units = ['KB', 'MB', 'GB', 'TB', 'PB'];
  let v = n;
  let i = -1;
  do {
    v /= 1024;
    i++;
  } while (v >= 1024 && i < units.length - 1);
  return `${v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2)} ${units[i]}`;
}

export function formatSpeed(bytesPerSec: number): string {
  return bytesPerSec > 0 ? `${formatSize(bytesPerSec)}/s` : '';
}

const pad = (n: number) => String(n).padStart(2, '0');

export function formatTime(unixSeconds?: number): string {
  if (unixSeconds === undefined || unixSeconds === null) return '';
  const d = new Date(unixSeconds * 1000);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function formatDuration(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s < 60) return `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${pad(s % 60)}s`;
  return `${Math.floor(m / 60)}h ${pad(m % 60)}m`;
}

export function formatEta(remainingBytes: number, speed: number): string {
  if (speed <= 0 || remainingBytes <= 0) return '';
  return formatDuration((remainingBytes / speed) * 1000);
}

/** `rwxr-xr-x` style permissions. */
export function formatMode(mode?: number): string {
  if (mode === undefined || mode === null) return '';
  const chars = 'rwxrwxrwx';
  let out = '';
  for (let i = 0; i < 9; i++) out += mode & (1 << (8 - i)) ? chars[i] : '-';
  return out;
}

export type SortKey = 'name' | 'size' | 'mtime';

export function isDir(e: Entry): boolean {
  return e.kind === 'dir' || (e.kind === 'symlink' && e.target_kind === 'dir');
}

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/** Folders first, then by the chosen key. Stable and locale / number aware for names. */
export function sortEntries(entries: Entry[], key: SortKey, asc: boolean): Entry[] {
  const dir = asc ? 1 : -1;
  return [...entries].sort((a, b) => {
    const da = isDir(a);
    const db = isDir(b);
    if (da !== db) return da ? -1 : 1;
    let c = 0;
    if (key === 'size') c = a.size - b.size;
    else if (key === 'mtime') c = (a.mtime ?? 0) - (b.mtime ?? 0);
    if (c === 0) c = collator.compare(a.name, b.name);
    return c * dir;
  });
}

export function filterEntries(entries: Entry[], text: string, showHidden: boolean): Entry[] {
  const q = text.trim().toLowerCase();
  return entries.filter((e) => (showHidden || !e.name.startsWith('.')) && (!q || e.name.toLowerCase().includes(q)));
}

/** Join a directory and a file name using the backend's separator. */
export function joinPath(dir: string, name: string, sep: string): string {
  if (dir === '') return name;
  return dir.endsWith(sep) ? dir + name : dir + sep + name;
}

/** Breadcrumb segments with the path that each one navigates to. */
export function breadcrumbs(path: string, sep: string): { label: string; path: string }[] {
  if (sep === '/') {
    const parts = path.split('/').filter(Boolean);
    const out = [{ label: '/', path: '/' }];
    let acc = '';
    for (const p of parts) {
      acc += '/' + p;
      out.push({ label: p, path: acc });
    }
    return out;
  }
  // Windows: "C:\a\b" -> This PC (""), "C:\", "C:\a", ...
  const out: { label: string; path: string }[] = [{ label: '\u{1F5A5}', path: '' }];
  const parts = path.split('\\').filter(Boolean);
  let acc = '';
  parts.forEach((p, i) => {
    acc = i === 0 ? p + '\\' : acc.endsWith('\\') ? acc + p : acc + '\\' + p;
    out.push({ label: p, path: acc });
  });
  return out;
}

/** Name of a path's last segment (either separator). */
export function baseName(path: string): string {
  const t = path.replace(/[\\/]+$/, '');
  const i = Math.max(t.lastIndexOf('/'), t.lastIndexOf('\\'));
  return i >= 0 ? t.slice(i + 1) : t;
}

export function dirName(path: string): string {
  const t = path.replace(/[\\/]+$/, '');
  const i = Math.max(t.lastIndexOf('/'), t.lastIndexOf('\\'));
  if (i < 0) return '';
  if (i === 0) return t[0];
  const d = t.slice(0, i);
  return /^[A-Za-z]:$/.test(d) ? d + '\\' : d;
}

/** `file:///c%3A/a%20b` -> `c:\a b` (Windows) or `/a b` (POSIX). Returns null for non-file URIs. */
export function fileUriToPath(uri: string, windows: boolean): string | null {
  const u = uri.trim();
  if (!u.toLowerCase().startsWith('file://')) return null;
  let rest = u.slice('file://'.length);
  let host = '';
  if (!rest.startsWith('/')) {
    const i = rest.indexOf('/');
    host = i < 0 ? rest : rest.slice(0, i);
    rest = i < 0 ? '/' : rest.slice(i);
  }
  let p: string;
  try {
    p = decodeURIComponent(rest);
  } catch {
    return null;
  }
  if (!windows) return host ? `//${host}${p}` : p;
  if (host) return `\\\\${host}${p.replace(/\//g, '\\')}`;
  if (/^\/[A-Za-z]:/.test(p)) p = p.slice(1);
  return p.replace(/\//g, '\\');
}

/** Characters that no backend can have in one file name segment. */
export function validName(name: string): boolean {
  return name.length > 0 && name !== '.' && name !== '..' && !/[\\/\0]/.test(name);
}
