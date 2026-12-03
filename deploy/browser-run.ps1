# Прогон источников с браузером (grepapp, gitee) + просмотр журнала.
$ErrorActionPreference = "Stop"
Import-Module Posh-SSH
. (Join-Path $PSScriptRoot "_env.ps1")
$Ip=$env:FW_HOST; $User=$env:FW_USER; $Plain=$env:FW_PASS
$pw=ConvertTo-SecureString $Plain -AsPlainText -Force
$cred=New-Object System.Management.Automation.PSCredential($User,$pw)
$s=New-SSHSession -ComputerName $Ip -Credential $cred -AcceptKey -ConnectionTimeout 30
function Remote($cmd,$t=300){ (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut $t).Output }

$admin = Remote "sed -n 's/^ADMIN_TOKEN=//p' /etc/fw/fw.env"; $admin=$admin.Trim()

foreach ($src in @("grepapp","gitee")) {
    Write-Host "== ${src}:"
    Remote ("curl -s -m 900 -X POST 'http://127.0.0.1:8080/admin/run/$src?token=$admin'") 950
    Write-Host ""
}
Write-Host "== журнал:"
Remote "tail -20 /var/lib/fw/data/journal/*.log | tail -20"
Write-Host "== память:"
Remote "free -m | head -2"
Remove-SSHSession -SessionId $s.SessionId | Out-Null
