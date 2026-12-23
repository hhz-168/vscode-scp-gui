# VS Code SFTP / SCP & Docker GUI

> **GitHub**: [hhz-168/vscode-scp-gui](https://github.com/hhz-168/vscode-scp-gui) · [Releases](https://github.com/hhz-168/vscode-scp-gui/releases) · [Report an Issue](https://github.com/hhz-168/vscode-scp-gui/issues)

Dual-pane file transfer inside VS Code between **your computer**, **SSH servers (SFTP with automatic SCP fallback)** and **Docker containers** — and between any two of them (server ⇄ container without touching your disk).

Version 1.0 is a ground-up rewrite that unifies [`vscode-scp-gui`](https://github.com/hhz-168/vscode-scp-gui) and [`container-file-gui`](https://github.com/hhz-168/container-file-gui) into a single extension: the transfer engine is written in **Rust**, the UI in **Svelte**.

## Screenshots

### Dual-Pane File Transfer (Local ⇄ SSH / Docker)
![Dual-Pane File Transfer](https://raw.githubusercontent.com/hhz-168/vscode-scp-gui/main/docs/screenshots/dual-pane.png)

### Quick Connect (Saved Profiles, SSH & Docker Containers)
![Quick Connect](https://raw.githubusercontent.com/hhz-168/vscode-scp-gui/main/docs/screenshots/quick-connect.png)

### Context Menu (Edit in VS Code, Permissions, Properties)
![Context Menu](https://raw.githubusercontent.com/hhz-168/vscode-scp-gui/main/docs/screenshots/context-menu.png)

## Features

- **One UI, three kinds of places** – local disk, SSH (SFTP / automatic SCP fallback), and Docker containers; every combination works as source and destination.
- **Fast** – pipelined SFTP reads/writes and several files in flight at once; thousands of small files are no longer one-by-one round trips.
- **Double-click to edit** – double-click (or press `Enter` on) a remote file to open it in a VS Code editor tab; every save uploads back automatically with remote-change detection.
- **Safe** – no shell strings on SFTP/Docker archive paths: file names with spaces, quotes or `$(…)` are handled as plain data. Host keys are verified against `~/.ssh/known_hosts` with an explicit trust prompt (and a hard stop when a key changes). Passwords and passphrases are kept in VS Code's secret storage.
- **Authentication** – password, private key (with passphrase), ssh-agent / Pageant / Windows OpenSSH agent. Import hosts from `~/.ssh/config`.
- **Docker without agents in the container** – works in minimal / distroless containers too (files are moved through the Docker archive API).
- **Transfers you can trust** – folders are merged, conflict dialog (overwrite / skip / keep both), progress with speed and ETA, cancel at any time (partial files are removed), per-file error report.
- **Comfortable file manager** – virtual lists for huge folders, multi-select, drag & drop between panes (also onto folders), permissions (`chmod`), properties, rename / delete / new folder, filter, sort, hidden files, keyboard shortcuts, right click menu.
- **Sidebar or editor tab** – the layout adapts to a narrow sidebar (panes stack) and a wide editor tab (side by side).
- **Explorer integration** – right click a file or folder → *Send to SCP GUI*.
- English and 繁體中文.

## Keyboard

| Key | Action |
| --- | --- |
| ↑ ↓ PgUp PgDn Home End | move selection (with Shift: extend) |
| Enter / Backspace | open folder or edit file / parent folder |
| Alt+Enter | properties |
| F2 / Delete / F5 | rename / delete / refresh |
| Ctrl+A | select all |
| Ctrl+L | edit the path |
| Ctrl+→ / Ctrl+← | transfer the selection to the other pane |

## Migrating from 0.x & `container-file-gui`

- **From `vscode-scp-gui` 0.x**: saved connections are imported automatically on first start; their plaintext passwords are moved into VS Code's secret storage and removed from the old location. SFTP is used by default and automatically falls back to SCP when a server has no SFTP subsystem.
- **From `container-file-gui`**: Docker container browsing and file transfer are now built directly into this extension — you can uninstall `container-file-gui` and use this single extension for both SSH and Docker.

## Building from source

```
cargo build --release -p scpgui-server      # the engine
npm install
npm run build:ui && npm run build:ext       # UI + extension
npm run package -w apps/vscode              # platform specific .vsix in ./dist
```

Tests: `cargo test --workspace`, `npm test -w apps/ui`, `npm test -w apps/vscode`, `npm run e2e -w apps/ui`. The end-to-end tests use throw-away containers, start them with `tests/env/up.ps1` (they are skipped when Docker is not available).

---

# 中文說明

在 VS Code 內以雙窗格方式，在「本機」、「SSH 伺服器（SFTP）」、「Docker 容器」之間互相傳檔，任兩者之間都可以直接傳送（例如伺服器 → 容器，不經過本機硬碟）。1.0 版以 Rust（傳輸引擎）與 Svelte（介面）重寫，速度與穩定度大幅提升；舊版儲存的連線會自動匯入，密碼改存於 VS Code 的安全儲存區。
