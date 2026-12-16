# Runs every test layer. Needs Rust, Node and (for the end-to-end layers) Docker.
$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Set-Location (Split-Path $PSScriptRoot)

& tests\env\up.ps1
try {
  Write-Host '== Rust: unit + e2e (real sshd and containers)'
  $env:SCPGUI_E2E_REQUIRED = '1'
  cargo test --workspace -- --test-threads=1
  if ($LASTEXITCODE) { throw 'cargo test failed' }
  cargo clippy --workspace --all-targets -- -D warnings
  if ($LASTEXITCODE) { throw 'clippy failed' }
  cargo build --release -p scpgui-server

  Write-Host '== UI: unit tests, type check, build'
  npm test -w apps/ui; if ($LASTEXITCODE) { throw 'vitest failed' }
  npm run check -w apps/ui; if ($LASTEXITCODE) { throw 'svelte-check failed' }
  npm run build -w apps/ui; if ($LASTEXITCODE) { throw 'ui build failed' }

  Write-Host '== Extension: host tests, build'
  npm run build -w apps/vscode; if ($LASTEXITCODE) { throw 'extension build failed' }
  npm test -w apps/vscode; if ($LASTEXITCODE) { throw 'host tests failed' }

  Write-Host '== Browser e2e (UI + engine + containers)'
  npm run e2e -w apps/ui; if ($LASTEXITCODE) { throw 'playwright failed' }

  Write-Host '== VS Code e2e (real VS Code, extension loaded)'
  npm run test:vscode -w apps/vscode; if ($LASTEXITCODE) { throw 'vscode e2e failed' }
  Write-Host 'ALL GREEN'
} finally {
  Remove-Item Env:SCPGUI_E2E_REQUIRED -ErrorAction SilentlyContinue
}
