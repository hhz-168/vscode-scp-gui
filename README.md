# SCP GUI 1.0 — Rust + Svelte rewrite

A VS Code extension for dual-pane file transfer between the local machine, SSH servers (SFTP) and Docker containers.

```
crates/core     Backend trait, local FS, transfer engine (conflicts, progress, cancel), ssh_config parser
crates/sftp     SFTP backend (russh + russh-sftp): host-key TOFU, password / key / agent auth, pipelined I/O
crates/docker   Docker backend (bollard): archive API streaming, argv-only exec helpers, works in minimal images
crates/server   `scpgui-core` binary: newline-delimited JSON RPC over stdio (+ events)
apps/ui         Svelte 5 UI (one bundle for the sidebar and the editor tab)
apps/vscode     Extension host (profiles, secrets, sidecar management) + dev bridge for browser testing
tests/env       Throw-away sshd / alpine / debian containers for the integration tests
```

## Architecture

```
 Svelte webview ──postMessage──▶ extension host (TS) ──stdio JSON lines──▶ scpgui-core (Rust)
        ▲                          │  host.* (profiles, secrets, file picker) answered locally       │
        └──────────────────────────┴───────────── events: transfer.progress / done, conn.lost ◀─────┘
```

* Every place is a `Backend` (local, SFTP, Docker). The transfer engine copies between *any* two of them, streaming — nothing is staged on disk.
* The UI never sees secrets from storage except when a connection is opened; the Rust side never touches VS Code APIs, so the same core can later power a Tauri app or a CLI.

## Test layers

| Layer | Command |
| --- | --- |
| Rust unit + protocol e2e against real sshd / containers | `cargo test --workspace -- --test-threads=1` (set `SCPGUI_E2E_REQUIRED=1` to fail instead of skip) |
| UI unit tests, type check | `npm test -w apps/ui`, `npm run check -w apps/ui` |
| Extension host tests (profiles, secrets, migration, engine crash) | `npm test -w apps/vscode` |
| Browser e2e (UI + engine + containers) | `npm run e2e -w apps/ui` |
| Real VS Code e2e (extension loaded in VS Code) | `npm run test:vscode -w apps/vscode` |
| Everything | `pwsh scripts/test-all.ps1` |

Start the containers once with `tests/env/up.ps1` (stop them with `down.ps1`).
