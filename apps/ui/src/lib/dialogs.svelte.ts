import type { Component } from 'svelte';
import type { IconName } from '../components/Icon.svelte';

interface Entry {
  id: number;
  component: Component<any>;
  props: Record<string, unknown>;
  resolve: (v: any) => void;
}

class Dialogs {
  stack = $state.raw<Entry[]>([]);
  private seq = 1;

  open<T>(component: Component<any>, props: Record<string, unknown> = {}): Promise<T> {
    return new Promise<T>((resolve) => {
      const entry: Entry = { id: this.seq++, component, props, resolve };
      this.stack = [...this.stack, entry];
    });
  }

  close(id: number, value: unknown) {
    const e = this.stack.find((x) => x.id === id);
    if (!e) return;
    this.stack = this.stack.filter((x) => x.id !== id);
    e.resolve(value);
  }
}

export const dialogs = new Dialogs();

export interface Toast {
  id: number;
  kind: 'info' | 'error' | 'success';
  text: string;
}

class Toasts {
  items = $state.raw<Toast[]>([]);
  private seq = 1;
  show(text: string, kind: Toast['kind'] = 'info', ms = kind === 'error' ? 8000 : 3500) {
    const id = this.seq++;
    this.items = [...this.items, { id, kind, text }];
    setTimeout(() => this.dismiss(id), ms);
  }
  dismiss(id: number) {
    this.items = this.items.filter((t) => t.id !== id);
  }
}

export const toasts = new Toasts();

export interface MenuItem {
  label: string;
  action?: () => void;
  disabled?: boolean;
  danger?: boolean;
  separator?: boolean;
  /** non-clickable group caption */
  header?: boolean;
  icon?: IconName;
  shortcut?: string;
  checked?: boolean;
  /** muted secondary text after the label */
  detail?: string;
}

class ContextMenu {
  state = $state.raw<{ x: number; y: number; items: MenuItem[] } | null>(null);
  show(x: number, y: number, items: MenuItem[]) {
    this.state = { x, y, items };
  }
  hide() {
    this.state = null;
  }
}

export const menu = new ContextMenu();
