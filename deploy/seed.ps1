# Заливает свой резерв (farm) из локальной базы на шлюз VDS через /admin/import.
# Запуск: powershell -ExecutionPolicy Bypass -File deploy\seed.ps1
$ErrorActionPreference = "Stop"
Import-Module Posh-SSH
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "_env.ps1")
$Ip=$env:FW_HOST; $User=$env:FW_USER; $Plain=$env:FW_PASS

$mk = Join-Path $env:TEMP "mkseed.js"
@'
const { DatabaseSync } = require("node:sqlite");
const path = require("path");
const fs = require("fs");
const db = new DatabaseSync(path.join(process.argv[2], "data", "keys.db"), { readOnly: true });
const rows = db.prepare(
  "SELECT provider,secret,tier,status,found_at,expires_at,models_json,balance_json FROM keys WHERE source='farm' AND tier='rich' AND status='ok'"
).all();
const payload = { keys: rows.map(r => ({
  provider: r.provider, secret: r.secret, tier: r.tier, status: r.status,
  found_at: r.found_at, expires_at: r.expires_at, source: "farm",
  models_json: r.models_json, balance_json: r.balance_json
})) };
fs.writeFileSync(process.argv[3], JSON.stringify(payload));
console.log("keys=" + rows.length);
'@ | Set-Content $mk -Encoding UTF8
$payload = Join-Path $env:TEMP "fw-seed.json"
node $mk $root $payload

$pw=ConvertTo-SecureString $Plain -AsPlainText -Force
$cred=New-Object System.Management.Automation.PSCredential($User,$pw)
$s=New-SSHSession -ComputerName $Ip -Credential $cred -AcceptKey -ConnectionTimeout 30
function Remote($cmd,$t=120){ (Invoke-SSHCommand -SessionId $s.SessionId -Command $cmd -TimeOut $t).Output }

Set-SCPItem -ComputerName $Ip -Credential $cred -AcceptKey -Path $payload -Destination "/root/" -Force | Out-Null
$sync = Remote "sed -n 's/^SYNC_TOKEN=//p' /etc/fw/fw.env"; $sync=$sync.Trim()

Write-Host "== рестарт на новый бинарь:"
Remote "systemctl restart fw-all; sleep 3; systemctl is-active fw-all; curl -s -m 5 http://127.0.0.1:8790/health"

Write-Host "== import:"
Remote "curl -s -m 30 -X POST -H 'Content-Type: application/json' -H 'X-Sync-Token: $sync' --data-binary @/root/fw-seed.json http://127.0.0.1:8790/admin/import; echo; rm -f /root/fw-seed.json"

Write-Host "== проверка /v1 через шлюз (glm):"
Remote @"
set -e
printf '%s' '{"model":"glm","messages":[{"role":"user","content":"say ok"}],"max_tokens":20}' > /tmp/r.json
GW=`$(sed -n 's/^GATEWAY_TOKEN=//p' /etc/fw/fw.env)
curl -s -m 90 -X POST -H "Authorization: Bearer `$GW" -H 'Content-Type: application/json' --data-binary @/tmp/r.json http://127.0.0.1:8790/v1/chat/completions | head -c 600
echo
rm -f /tmp/r.json
"@

Remove-SSHSession -SessionId $s.SessionId | Out-Null
Remove-Item $payload -ErrorAction SilentlyContinue
Write-Host "готово"
