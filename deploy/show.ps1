# Токены сервера + свежий отчёт. powershell -ExecutionPolicy Bypass -File deploy\show.ps1
$ErrorActionPreference = "Stop"
Import-Module Posh-SSH
. (Join-Path $PSScriptRoot "_env.ps1")
$Ip=$env:FW_HOST; $User=$env:FW_USER; $Plain=$env:FW_PASS
$pw=ConvertTo-SecureString $Plain -AsPlainText -Force
$cred=New-Object System.Management.Automation.PSCredential($User,$pw)
$s=New-SSHSession -ComputerName $Ip -Credential $cred -AcceptKey -ConnectionTimeout 30
function Remote($cmd,$t=120){ (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut $t).Output }

Write-Host "== токены (для клиента и панели):"
Remote "grep -E '^(GATEWAY_TOKEN|ADMIN_TOKEN|SYNC_TOKEN)=' /etc/fw/fw.env"

Write-Host "== свежий отчёт:"
$admin = Remote "sed -n 's/^ADMIN_TOKEN=//p' /etc/fw/fw.env"; $admin=$admin.Trim()
Remote ('curl -s -X POST "http://127.0.0.1:8080/admin/report?token=' + $admin + '"')
Remote ('curl -s "http://127.0.0.1:8080/admin/report/latest?token=' + $admin + '" | head -40')

Write-Host "== ключи (маски):"
Remote ('curl -s "http://127.0.0.1:8080/admin/keys?token=' + $admin + '" | head -c 1200')
Remove-SSHSession -SessionId $s.SessionId | Out-Null
