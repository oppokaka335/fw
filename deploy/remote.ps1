# Деплой fw на VDS 178.83.122.67. Запуск: powershell -ExecutionPolicy Bypass -File deploy\remote.ps1
$ErrorActionPreference = "Stop"
Import-Module Posh-SSH

. (Join-Path $PSScriptRoot "_env.ps1")
$Ip     = $env:FW_HOST
$User   = $env:FW_USER
$Plain  = $env:FW_PASS
$Bundle = Join-Path (Split-Path -Parent $PSScriptRoot) "fw-deploy.tar.gz"

$pw   = ConvertTo-SecureString $Plain -AsPlainText -Force
$cred = New-Object System.Management.Automation.PSCredential($User, $pw)
$s    = New-SSHSession -ComputerName $Ip -Credential $cred -AcceptKey -ConnectionTimeout 30
Write-Host "подключено, сессия $($s.SessionId)"

function Remote($cmd) {
    (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut 300).Output
}

Write-Host "== сервер:"
Remote "cat /etc/os-release | head -2; nproc; free -m | head -2; df -h / | tail -1; command -v curl tar openssl"

Write-Host "== грузим бандл:"
Set-SCPItem -ComputerName $Ip -Credential $cred -AcceptKey `
    -Path $Bundle -Destination "/root/" -Force

Write-Host "== распаковка и установка:"
Remote "rm -rf /root/fw; mkdir -p /root/fw; tar -xzf /root/fw-deploy.tar.gz -C /root/fw; chmod +x /root/fw/install.sh /root/fw/fw /root/fw/check.sh /root/fw/clean.sh; cd /root/fw && sha256sum fw && bash ./install.sh all 2>&1 | tail -30"

Write-Host "== токены и состояние:"
Remote "systemctl is-active fw-all; grep -E '^(ROLE|PORT|GATEWAY_PORT|GATEWAY_TOKEN|SYNC_TOKEN|ADMIN_TOKEN|AUTO_START|BROWSER)=' /etc/fw/fw.env"

Write-Host "== диагностика:"
Remote "systemctl status fw-all --no-pager -l | head -15; echo ---; journalctl -u fw-all -n 30 --no-pager | tail -30; echo ---; ls -la /opt/fw /etc/fw 2>&1 | head -20"

Remove-SSHSession -SessionId $s.SessionId | Out-Null
Write-Host "готово"
