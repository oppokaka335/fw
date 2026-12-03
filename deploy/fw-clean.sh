#!/usr/bin/env bash
# Ежедневная уборка: старые журналы и отчёты, контроль размера базы.
set -uo pipefail

DATA=/var/lib/fw/data

find "$DATA/journal" -type f -name '*.log' -mtime +14 -delete 2>/dev/null || true
find "$DATA/reports" -type f -name '*.md' -mtime +30 ! -name latest.md -delete 2>/dev/null || true

DB="$DATA/keys.db"
if [[ -f "$DB" ]]; then
    size_mb=$(( $(stat -c %s "$DB") / 1024 / 1024 ))
    if (( size_mb > 500 )); then
        echo "база $size_mb МБ — чистка старых мёртвых ключей"
        sqlite3 "$DB" "DELETE FROM keys WHERE status='dead' AND found_at < strftime('%s','now','-7 day')*1000;" 2>/dev/null || true
        sqlite3 "$DB" "VACUUM;" 2>/dev/null || true
    fi
fi

find "$DATA" -maxdepth 1 -type f -name '*.log' -delete 2>/dev/null || true
