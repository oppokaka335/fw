# Loads deploy/local.env into process environment variables.
# Secrets live only here and in local.env - they are not in git.
$envFile = Join-Path $PSScriptRoot "local.env"
if (-not (Test-Path $envFile)) {
    throw "deploy/local.env not found: copy deploy/local.env.example and fill it"
}
Get-Content $envFile -Encoding UTF8 | ForEach-Object {
    if ($_ -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$') {
        Set-Item -Path ("env:" + $matches[1]) -Value $matches[2].Trim()
    }
}
