# VS Code SFTP / SCP & Docker GUI

[![Visual Studio Marketplace](https://img.shields.io/visual-studio-marketplace/v/houzin.vscode-scp-gui?label=VS%20Code%20Marketplace)](https://marketplace.visualstudio.com/items?itemName=houzin.vscode-scp-gui)
[![Installs](https://img.shields.io/visual-studio-marketplace/i/houzin.vscode-scp-gui)](https://marketplace.visualstudio.com/items?itemName=houzin.vscode-scp-gui)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

> **Install from VS Code Marketplace**: [VS Code SFTP / SCP & Docker GUI (`houzin.vscode-scp-gui`)](https://marketplace.visualstudio.com/items?itemName=houzin.vscode-scp-gui)

Dual-pane file transfer inside VS Code between **your computer**, **SSH servers (SFTP with automatic SCP fallback)**, and **Docker containers** — including direct server ⇄ container transfers without staging files on your local disk.

Version 1.0 is a ground-up rewrite that unifies [`vscode-scp-gui`](https://github.com/hhz-168/vscode-scp-gui) and [`container-file-gui`](https://github.com/hhz-168/container-file-gui) into a single extension powered by **Rust** and **Svelte 5**.

## Screenshots

### Dual-Pane File Transfer (Local ⇄ SSH / Docker)
![Dual-Pane File Transfer](docs/screenshots/dual-pane.png)

### Quick Connect (Saved Profiles, SSH & Docker Containers)
![Quick Connect](docs/screenshots/quick-connect.png)

### Context Menu (Edit in VS Code, Permissions, Properties)
![Context Menu](docs/screenshots/context-menu.png)

## Features

- **One UI, three kinds of places** – Local disk, SSH servers (SFTP with automatic SCP fallback), and Docker containers; any two can be source and destination.
- **Fast & streaming** – Rust engine with pipelined SFTP I/O and parallel transfers; files stream directly between backends without temporary staging.
- **Double-click to edit** – Double-click (or press `Enter` on) a remote file to open it in a VS Code editor tab; every save uploads back automatically with remote-change detection.
- **Docker without container tools** – Uses the Docker archive API, so transfers work even in minimal / distroless containers.
- **Safe credentials & host keys** – Host keys are verified against `~/.ssh/known_hosts` with explicit trust prompts; passwords and passphrases are stored in VS Code's SecretStorage.
- **Full file manager** – Virtualized lists, multi-select, drag & drop between panes, `chmod` permissions, file properties, filter, sort, hidden files toggle, and Explorer context menu (*Send to SCP GUI*).
- **i18n** – English and 繁體中文.

## Keyboard Shortcuts

| Key | Action |
| --- | --- |
| `↑` `↓` `PgUp` `PgDn` `Home` `End` | Move selection (`Shift` to extend) |
| `Enter` / `Backspace` | Open folder or edit file / Parent folder |
| `Alt+Enter` | File properties |
| `Ctrl+→` / `Ctrl+←` | Copy selection to the other pane |
| `Tab` | Switch active pane |
| `F2` / `Delete` / `F5` / `F7` | Rename / Delete / Refresh / New folder |
| `Ctrl+A` / `Ctrl+L` | Select all / Edit path |

## Architecture

```
 Svelte 5 Webview ──postMessage──▶ Extension Host (TS) ──stdio JSON-RPC──▶ scpgui-core (Rust)
        ▲                                  │  host.* (profiles, secrets, editor)     │
        └──────────────────────────────────┴────── events: progress / done / lost ◀──┘
```

```
crates/core     Backend trait, local FS, transfer engine (conflicts, progress, cancel), ssh_config parser
crates/sftp     SSH backend (russh + russh-sftp + automatic SCP fallback)
crates/docker   Docker backend (bollard): archive API streaming, argv-only exec helpers
crates/server   `scpgui-core` binary: newline-delimited JSON-RPC over stdio
apps/ui         Svelte 5 UI (adaptive for sidebar and editor tab)
apps/vscode     VS Code extension host + dev bridge for browser testing
tests/env       Throw-away sshd / alpine / debian containers for integration tests
```

## Building & Testing

```bash
cargo build --release -p scpgui-server      # Rust engine
npm install
npm run build -w apps/ui                    # Svelte UI
npm run build -w apps/vscode                # Extension host
npm run package -w apps/vscode              # Platform-specific .vsix in ./dist
```

| Layer | Command |
| --- | --- |
| Rust unit + protocol e2e | `cargo test --workspace -- --test-threads=1` |
| UI type check & unit tests | `npm run check -w apps/ui && npm test -w apps/ui` |
| Extension host tests | `npm test -w apps/vscode` |
| Browser e2e (Playwright) | `npm run e2e -w apps/ui` |
| Real VS Code e2e | `npm run test:vscode -w apps/vscode` |

---

## 中文說明

在 VS Code 內以雙窗格方式，在 **本機**、**SSH 伺服器（SFTP，無 SFTP 時自動降級 SCP）**、**Docker 容器** 之間互相傳檔，任兩者之間都能直接串流傳送（不經過本機硬碟中轉）。

1.0 版整合了原本的 `vscode-scp-gui` 與 `container-file-gui`，以 **Rust（傳輸引擎）+ Svelte 5（介面）** 全面重寫：
- 支援**雙擊 / Enter 直接在 VS Code 開啟遠端檔案編輯**，儲存時自動回傳並檢查遠端是否被其他人修改。
- 支援**權限設定（chmod）**、**檔案屬性**、**拖放傳輸**、**衝突處理**、**進度與取消**。
- 舊版 `0.x` 儲存的連線會自動匯入，密碼改存於 VS Code 的安全儲存區。
