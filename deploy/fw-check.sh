#!/usr/bin/env bash
# Сторож: если /health не отвечает 3 проверки подряд — перезапуск юнита.
set -uo pipefail

ROLE="${1:-hunter}"
UNIT="fw-$ROLE.service"
ENVF=/etc/fw/fw.env
PORT="$(sed -n 's/^PORT=//p' "$ENVF" 2>/dev/null || true)"
PORT="${PORT:-8080}"
MARK="/run/fw-check-$ROLE.fails"

if curl -fsS -m 5 "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then
    echo 0 >"$MARK"
    exit 0
fi

n="$(cat "$MARK" 2>/dev/null || echo 0)"
n=$((n + 1))
echo "$n" >"$MARK"

if (( n >= 3 )); then
    echo "health не отвечает $n раз — перезапуск $UNIT"
    systemctl restart "$UNIT"
    echo 0 >"$MARK"
fi
