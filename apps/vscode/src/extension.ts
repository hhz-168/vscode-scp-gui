import * as vscode from 'vscode';
import { existsSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { Host, type HostEnv } from './host';

const EXE = process.platform === 'win32' ? 'scpgui-core.exe' : 'scpgui-core';

function findBinary(ctx: vscode.ExtensionContext): string {
  const candidates = [
    ctx.asAbsolutePath(join('bin', EXE)),
    // running from the repository (F5 development)
    ctx.asAbsolutePath(join('..', '..', 'target', 'release', EXE)),
    ctx.asAbsolutePath(join('..', '..', 'target', 'debug', EXE)),
  ];
  return candidates.find((c) => existsSync(c)) ?? candidates[0];
}

function html(webview: vscode.Webview, ctx: vscode.ExtensionContext): string {
  const media = vscode.Uri.joinPath(ctx.extensionUri, 'media');
  const js = webview.asWebviewUri(vscode.Uri.joinPath(media, 'app.js'));
  const css = webview.asWebviewUri(vscode.Uri.joinPath(media, 'app.css'));
  const nonce = randomBytes(16).toString('base64');
  // Svelte writes inline style attributes, hence 'unsafe-inline' for styles only.
  const csp = [
    `default-src 'none'`,
    `style-src ${webview.cspSource} 'unsafe-inline'`,
    `script-src ${webview.cspSource} 'nonce-${nonce}'`,
    `font-src ${webview.cspSource}`,
  ].join('; ');
  return `<!doctype html>
<html lang="en"><head><meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="${csp}">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<link rel="stylesheet" href="${css}">
<title>SCP GUI</title></head>
<body><div id="app"></div><script type="module" nonce="${nonce}" src="${js}"></script></body></html>`;
}

class Hosts {
  readonly view: { host?: Host; webview?: vscode.WebviewView } = {};
  panel?: { host: Host; panel: vscode.WebviewPanel };
}

export function activate(ctx: vscode.ExtensionContext) {
  const hosts = new Hosts();

  const env = (): HostEnv => ({
    store: {
      get: (k, d) => ctx.globalState.get(k, d),
      set: (k, v) => Promise.resolve(ctx.globalState.update(k, v)),
    },
    secrets: {
      get: async (k) => ctx.secrets.get(k),
      set: async (k, v) => ctx.secrets.store(k, v),
      delete: async (k) => ctx.secrets.delete(k),
    },
    language: vscode.env.language,
    platform: process.platform,
    binary: findBinary(ctx),
    warn: (message) => void vscode.window.showWarningMessage(message),
    openEditor: async (path, onEvent) => {
      const key = vscode.Uri.file(path).toString();
      const doc = await vscode.workspace.openTextDocument(vscode.Uri.file(path));
      await vscode.window.showTextDocument(doc, { preview: false });
      const subs = [
        vscode.workspace.onDidSaveTextDocument((d) => d.uri.toString() === key && onEvent('saved')),
        vscode.workspace.onDidCloseTextDocument((d) => d.uri.toString() === key && onEvent('closed')),
      ];
      return () => subs.forEach((s) => s.dispose());
    },
    pickFile: async (title) => {
      const ssh = vscode.Uri.file(join(homedir(), '.ssh'));
      const r = await vscode.window.showOpenDialog({
        canSelectMany: false,
        canSelectFiles: true,
        canSelectFolders: false,
        openLabel: 'Select',
        title,
        defaultUri: existsSync(ssh.fsPath) ? ssh : undefined,
      });
      return r?.[0]?.fsPath;
    },
  });

  /** Connect a webview to a new engine instance; returns a disposable that tears both down. */
  function attach(webview: vscode.Webview): Host {
    const host = new Host(env(), (m) => void webview.postMessage(m));
    webview.onDidReceiveMessage((m) => host.fromUi(m));
    return host;
  }

  // Sidebar
  ctx.subscriptions.push(
    vscode.window.registerWebviewViewProvider(
      'scpgui.view',
      {
        resolveWebviewView(view) {
          view.webview.options = { enableScripts: true, localResourceRoots: [vscode.Uri.joinPath(ctx.extensionUri, 'media')] };
          view.webview.html = html(view.webview, ctx);
          const host = attach(view.webview);
          hosts.view.host = host;
          hosts.view.webview = view;
          view.onDidDispose(() => {
            host.dispose();
            if (hosts.view.host === host) hosts.view.host = undefined;
          });
        },
      },
      { webviewOptions: { retainContextWhenHidden: true } },
    ),
  );

  function openPanel(): Host {
    if (hosts.panel) {
      hosts.panel.panel.reveal(undefined, false);
      return hosts.panel.host;
    }
    const panel = vscode.window.createWebviewPanel('scpgui.panel', 'SCP GUI', vscode.ViewColumn.Active, {
      enableScripts: true,
      retainContextWhenHidden: true,
      localResourceRoots: [vscode.Uri.joinPath(ctx.extensionUri, 'media')],
    });
    panel.iconPath = vscode.Uri.joinPath(ctx.extensionUri, 'resources', 'remote.svg');
    panel.webview.html = html(panel.webview, ctx);
    const host = attach(panel.webview);
    hosts.panel = { host, panel };
    panel.onDidDispose(() => {
      host.dispose();
      hosts.panel = undefined;
    });
    return host;
  }

  ctx.subscriptions.push(
    vscode.commands.registerCommand('scpgui.open', () => void openPanel()),
    vscode.commands.registerCommand('scpgui.send', async (uri?: vscode.Uri, all?: vscode.Uri[]) => {
      const uris = all?.length ? all : uri ? [uri] : vscode.window.activeTextEditor ? [vscode.window.activeTextEditor.document.uri] : [];
      const paths = uris.filter((u) => u.scheme === 'file').map((u) => u.fsPath);
      if (!paths.length) {
        void vscode.window.showWarningMessage('SCP GUI: select a local file or folder first.');
        return;
      }
      // Use the editor tab when it is open, otherwise the sidebar.
      let host = hosts.panel?.host;
      if (!host) {
        await vscode.commands.executeCommand('scpgui.view.focus');
        for (let i = 0; i < 50 && !hosts.view.host; i++) await new Promise((r) => setTimeout(r, 100));
        host = hosts.view.host;
      } else hosts.panel!.panel.reveal();
      host?.sendPaths(paths);
    }),
    { dispose: () => { hosts.panel?.panel.dispose(); hosts.view.host?.dispose(); } },
  );
}

export function deactivate() {}

