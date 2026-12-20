$ErrorActionPreference = "SilentlyContinue"; docker rm -f scpgui-test-sshd scpgui-test-sshd-nosftp scpgui-test-alpine scpgui-test-debian *> $null; Write-Host "test containers removed"
