# Включает Telegram-уведомления.
# powershell -ExecutionPolicy Bypass -File deploy\telegram.ps1 -Token "123:AA..."
# Chat можно не указывать: возьмём из getUpdates (боту надо написать первым).
param(
    [Parameter(Mandatory = $true)][string]$Token,
    [string]$Chat = ""
)
$ErrorActionPreference = "Stop"
Import-Module Posh-SSH
. (Join-Path $PSScriptRoot "_env.ps1")
$Ip=$env:FW_HOST; $User=$env:FW_USER; $Plain=$env:FW_PASS
$pw=ConvertTo-SecureString $Plain -AsPlainText -Force
$cred=New-Object System.Management.Automation.PSCredential($User,$pw)
$s=New-SSHSession -ComputerName $Ip -Credential $cred -AcceptKey -ConnectionTimeout 30
function Remote($cmd,$t=120){ (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut $t).Output }

$me = Remote "curl -s -m 15 'https://api.telegram.org/bot$Token/getMe'"
Write-Host "== бот: $me"

if (-not $Chat) {
    $raw = Remote "curl -s -m 15 'https://api.telegram.org/bot$Token/getUpdates'"
    try {
        $j = ($raw -join "") | ConvertFrom-Json
        $Chat = [string]$j.result[-1].message.chat.id
    } catch { }
    if (-not $Chat -or $Chat -eq "") {
        throw "chat_id не найден: напиши своему боту любое сообщение и повтори, либо передай -Chat"
    }
}
Write-Host "== chat_id: $Chat"

Write-Host "== тестовое сообщение:"
Remote @"
curl -s -m 15 -X POST "https://api.telegram.org/bot$Token/sendMessage" -d chat_id=$Chat --data-urlencode "text=fw: связь есть. Сюда будут приходить живые ключи." | head -c 200
echo
"@

Write-Host "== пишем в /etc/fw/fw.env и перезапускаем:"
Remote @"
set -e
sed -i 's|^TELEGRAM_BOT_TOKEN=.*|TELEGRAM_BOT_TOKEN=$Token|' /etc/fw/fw.env
sed -i 's|^TELEGRAM_CHAT_ID=.*|TELEGRAM_CHAT_ID=$Chat|' /etc/fw/fw.env
grep -q '^TELEGRAM_BOT_TOKEN=' /etc/fw/fw.env || echo 'TELEGRAM_BOT_TOKEN=$Token' >> /etc/fw/fw.env
systemctl restart fw-all
sleep 3
systemctl is-active fw-all
"@
Remove-SSHSession -SessionId $s.SessionId | Out-Null
Write-Host "готово: проверь сообщение в Telegram"
