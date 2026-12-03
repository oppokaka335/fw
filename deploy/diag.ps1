# Диагностика низкой выдачи GitHub с сервера + добить пробы.
$ErrorActionPreference = "Stop"
Import-Module Posh-SSH
. (Join-Path $PSScriptRoot "_env.ps1")
$Ip=$env:FW_HOST; $User=$env:FW_USER; $Plain=$env:FW_PASS
$pw=ConvertTo-SecureString $Plain -AsPlainText -Force
$cred=New-Object System.Management.Automation.PSCredential($User,$pw)
$s=New-SSHSession -ComputerName $Ip -Credential $cred -AcceptKey -ConnectionTimeout 30
function Remote($cmd,$t=300){ (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut $t).Output }

$gh = Remote "sed -n 's/^GITHUB_TOKEN=//p' /etc/fw/fw.env"; $gh=$gh.Trim()
$admin = Remote "sed -n 's/^ADMIN_TOKEN=//p' /etc/fw/fw.env"; $admin=$admin.Trim()

Write-Host "== GitHub API с сервера (total_count по двум запросам):"
$q1=[uri]::EscapeDataString('DEEPSEEK_API_KEY filename:.env')
Remote "curl -s -m 20 -H 'Authorization: Bearer $gh' -H 'Accept: application/vnd.github+json' -A 'fw-hunter' 'https://api.github.com/search/code?q=$q1&per_page=10' | head -c 300; echo"
Start-Sleep 7
Remote "curl -s -m 20 -H 'Authorization: Bearer $gh' -A 'fw-hunter' 'https://api.github.com/rate_limit' | tr ',' '\n' | grep -A2 code_search | head -6"

Write-Host "== добиваем пробы по pending:"
$p='{"all_pending":true}'
Remote ('curl -s -m 240 -X POST -H "Content-Type: application/json" --data-binary ' + "'" + $p + "'" + " 'http://127.0.0.1:8080/admin/probe?token=$admin'")

Write-Host "== статус и журнал:"
Remote "curl -s 'http://127.0.0.1:8080/admin/status?token=$admin'"
Remote "tail -8 /var/lib/fw/data/journal/*.log | tail -8"
Remove-SSHSession -SessionId $s.SessionId | Out-Null
