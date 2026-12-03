# gitee + extract + probe + report. Запуск: powershell -ExecutionPolicy Bypass -File deploy\run2.ps1
$ErrorActionPreference = "Stop"
Import-Module Posh-SSH
. (Join-Path $PSScriptRoot "_env.ps1")
$pw=ConvertTo-SecureString $env:FW_PASS -AsPlainText -Force
$cred=New-Object System.Management.Automation.PSCredential('root',$pw)
$s=New-SSHSession -ComputerName $env:FW_HOST -Credential $cred -AcceptKey -ConnectionTimeout 30
function Remote($cmd,$t=300){ (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut $t).Output }

$admin = Remote "sed -n 's/^ADMIN_TOKEN=//p' /etc/fw/fw.env"
$admin = $admin.Trim()
$base = "http://127.0.0.1:8080"

Write-Host "== gitee:"
Remote "curl -s -m 900 -X POST '$base/admin/run/gitee?token=$admin'" 950
Write-Host ""
Write-Host "== extract:"
Remote "curl -s -m 300 -X POST '$base/admin/extract?token=$admin'"
Write-Host ""
Write-Host "== probe:"
Remote ('printf ''%s'' ''{"all_pending":true}'' > /tmp/p.json; curl -s -m 300 -X POST -H ''Content-Type: application/json'' --data-binary @/tmp/p.json ''' + $base + '/admin/probe?token=' + $admin + '''; rm -f /tmp/p.json')
Write-Host ""
Write-Host "== report:"
Remote "curl -s -m 60 -X POST '$base/admin/report?token=$admin'"
Write-Host ""
Write-Host "== status:"
Remote "curl -s '$base/admin/status?token=$admin'"
Write-Host ""
Write-Host "== keys:"
Remote "curl -s '$base/admin/keys?token=$admin' | head -c 1500"
Remove-SSHSession -SessionId $s.SessionId | Out-Null
