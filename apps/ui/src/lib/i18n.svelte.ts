import { en, zhTW, type Key } from './messages';

export type { Key };

const dicts: Record<string, Record<Key, string>> = { en, 'zh-tw': zhTW, 'zh-hant': zhTW };

class I18n {
  lang = $state('en');

  set(lang: string) {
    this.lang = lang.toLowerCase();
  }

  private dict(): Record<Key, string> {
    const l = this.lang;
    return dicts[l] ?? dicts[l.split('-').slice(0, 2).join('-')] ?? (l.startsWith('zh') ? zhTW : en);
  }

  t(key: Key, params?: Record<string, string | number>): string {
    let s = this.dict()[key] ?? en[key] ?? key;
    if (params) for (const [k, v] of Object.entries(params)) s = s.replaceAll(`{${k}}`, String(v));
    return s;
  }
}

export const i18n = new I18n();
/** Reactive translate function: reads `i18n.lang`, so call it inside templates / $derived. */
export const t = (key: Key, params?: Record<string, string | number>) => i18n.t(key, params);
