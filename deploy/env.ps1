$ErrorActionPreference = "Stop"
Import-Module Posh-SSH
. (Join-Path $PSScriptRoot "_env.ps1")
$pw=ConvertTo-SecureString $env:FW_PASS -AsPlainText -Force
$cred=New-Object System.Management.Automation.PSCredential('root',$pw)
$s=New-SSHSession -ComputerName $env:FW_HOST -Credential $cred -AcceptKey -ConnectionTimeout 30
function Remote($cmd,$t=180){ (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut $t).Output }
Remote "command -v snap; command -v chromium; command -v chromium-browser; command -v google-chrome; apt-cache policy chromium-browser 2>/dev/null | head -4; echo ---; apt-cache policy google-chrome-stable 2>/dev/null | head -3; echo ---; free -m | head -2; df -h / | tail -1; echo ---; cat /etc/os-release | grep -E 'VERSION_ID|ID='"
Remove-SSHSession -SessionId $s.SessionId | Out-Null
