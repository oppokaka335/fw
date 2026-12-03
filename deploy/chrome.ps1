# Ставит Google Chrome на VDS, включает источник grep.app/gitee, проверяет dump-dom.
$ErrorActionPreference = "Stop"
Import-Module Posh-SSH
. (Join-Path $PSScriptRoot "_env.ps1")
$Ip=$env:FW_HOST; $User=$env:FW_USER; $Plain=$env:FW_PASS
$pw=ConvertTo-SecureString $Plain -AsPlainText -Force
$cred=New-Object System.Management.Automation.PSCredential($User,$pw)
$s=New-SSHSession -ComputerName $Ip -Credential $cred -AcceptKey -ConnectionTimeout 30
function Remote($cmd,$t=600){ (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut $t).Output }

Write-Host "== apt update + зависимости:"
Remote @"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq ca-certificates curl gnupg fonts-liberation libasound2t64 libatk-bridge2.0-0t64 libatk1.0-0t64 libatspi2.0-0t64 libcups2t64 libdbus-1-3 libdrm2 libgbm1 libglib2.0-0t64 libgtk-3-0t64 libnspr4 libnss3 libx11-6 libxcb1 libxcomposite1 libxdamage1 libxext6 libxfixes3 libxkbcommon0 libxrandr2 xdg-utils 2>&1 | tail -3
echo deps-ok
"@

Write-Host "== репозиторий Google Chrome:"
Remote @"
set -e
curl -fsSL https://dl.google.com/linux/linux_signing_key.pub | gpg --dearmor --yes -o /usr/share/keyrings/google-chrome.gpg
echo 'deb [arch=amd64 signed-by=/usr/share/keyrings/google-chrome.gpg] https://dl.google.com/linux/chrome/deb/ stable main' > /etc/apt/sources.list.d/google-chrome.list
apt-get update -qq
apt-get install -y -qq google-chrome-stable 2>&1 | tail -3
google-chrome --version
"@

Write-Host "== тест headless (как fw, без sandbox):"
Remote @"
set -e
su -s /bin/sh fw -c "HOME=/var/lib/fw google-chrome --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --dump-dom https://example.com 2>/dev/null | head -c 120"
echo
"@

Write-Host "== CHROME_PATH + Telegram-заглушки в /etc/fw/fw.env:"
Remote @"
set -e
grep -q '^CHROME_PATH=' /etc/fw/fw.env && sed -i 's|^CHROME_PATH=.*|CHROME_PATH=/usr/bin/google-chrome|' /etc/fw/fw.env || echo 'CHROME_PATH=/usr/bin/google-chrome' >> /etc/fw/fw.env
grep -q '^TELEGRAM_BOT_TOKEN=' /etc/fw/fw.env || echo 'TELEGRAM_BOT_TOKEN=' >> /etc/fw/fw.env
grep -q '^TELEGRAM_CHAT_ID=' /etc/fw/fw.env || echo 'TELEGRAM_CHAT_ID=' >> /etc/fw/fw.env
sed -i 's|^BROWSER=.*|BROWSER=1|' /etc/fw/fw.env
grep -E '^(CHROME_PATH|BROWSER|TELEGRAM_)' /etc/fw/fw.env
systemctl restart fw-all
sleep 3
systemctl is-active fw-all
"@

Write-Host "== память после старта:"
Remote "free -m | head -2; df -h / | tail -1"
Remove-SSHSession -SessionId $s.SessionId | Out-Null
