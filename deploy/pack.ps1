# Сборка архива для VDS. Запуск из hunter: powershell -File deploy\pack.ps1
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

# tar.exe в Windows плохо переваривает кириллицу в путях — собираем в ASCII-папке.
$work = Join-Path $env:TEMP "fwdist"
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Path $work | Out-Null

Copy-Item (Join-Path $root "bin\fw-linux-x86_64") (Join-Path $work "fw")
foreach ($f in @(
    "README-deploy.md", "install.sh", "fw-hunter.service", "fw-gateway.service",
    "fw-all.service", "fw.env.hunter.example", "fw.env.gateway.example", "fw.env.all.example",
    "fw-check.sh", "fw-check@.service", "fw-check@.timer",
    "fw-clean.sh", "fw-clean@.service", "fw-clean@.timer")) {
    $src = Join-Path $PSScriptRoot $f
    $dst = Join-Path $work $f
    # CRLF ломает bash и systemd на Linux — приводим всё к LF
    $text = [IO.File]::ReadAllText($src).Replace("`r`n", "`n")
    [IO.File]::WriteAllText($dst, $text, (New-Object System.Text.UTF8Encoding($false)))
}

$tmpTar = Join-Path $env:TEMP "fw-deploy.tar.gz"
if (Test-Path $tmpTar) { Remove-Item $tmpTar }
tar -czf $tmpTar -C $work .

$out = Join-Path $root "fw-deploy.tar.gz"
Move-Item -Force $tmpTar $out
$sha = (Get-FileHash $out -Algorithm SHA256).Hash
Write-Host "готово: $out"
Write-Host ("sha256: {0}" -f $sha)
