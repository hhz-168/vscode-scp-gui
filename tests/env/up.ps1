# Starts the throw-away containers used by the integration tests:
#   scpgui-test-sshd    sshd on 127.0.0.1:2222  (tester / pass123, keys in tests/env/keys)
#   scpgui-test-alpine  busybox userland (docker backend, minimal tools)
#   scpgui-test-debian  GNU userland     (docker backend)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$keys = Join-Path $here "keys"
New-Item -ItemType Directory -Force $keys | Out-Null
if (-not (Test-Path "$keys\id_plain")) {
    ssh-keygen -q -t ed25519 -N '""' -f "$keys\id_plain" -C plain
    ssh-keygen -q -t rsa -b 2048 -N "secret" -f "$keys\id_enc" -C enc
}
Get-Content "$keys\id_plain.pub","$keys\id_enc.pub" | Set-Content "$here\authorized_keys"
docker build -q -t scpgui-test-sshd $here | Out-Null
$ErrorActionPreference = "SilentlyContinue"; docker rm -f scpgui-test-sshd scpgui-test-sshd-nosftp scpgui-test-alpine scpgui-test-debian *> $null; $ErrorActionPreference = "Stop"
docker run -d --name scpgui-test-sshd -p 127.0.0.1:2222:22 scpgui-test-sshd | Out-Null
docker run -d --name scpgui-test-sshd-nosftp -p 127.0.0.1:2223:22 scpgui-test-sshd sh -c "sed -i '/Subsystem/d' /etc/ssh/sshd_config && exec /usr/sbin/sshd -D -e" | Out-Null
docker run -d --name scpgui-test-alpine alpine:3.20 sleep 86400 | Out-Null
docker run -d --name scpgui-test-debian debian:12-slim sleep 86400 | Out-Null
Start-Sleep -Seconds 2
docker ps --filter "name=scpgui-test" --format "{{.Names}}  {{.Status}}"

