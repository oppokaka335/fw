#!/usr/bin/env bash
# Установка fw на Ubuntu 24.04. Запуск: sudo ./install.sh hunter|gateway
set -euo pipefail

ROLE="${1:-}"
if [[ "$ROLE" != "hunter" && "$ROLE" != "gateway" && "$ROLE" != "all" ]]; then
    echo "usage: $0 hunter|gateway|all" >&2
    exit 2
fi

if [[ $EUID -ne 0 ]]; then
    echo "нужен root" >&2
    exit 1
fi

SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
UNIT="fw-$ROLE.service"

getent passwd fw >/dev/null || useradd --system --home /var/lib/fw --shell /usr/sbin/nologin fw

install -d -o fw -g fw -m 750 /var/lib/fw /var/lib/fw/data
install -d -o root -g fw -m 750 /etc/fw /opt/fw
install -m 0755 "$SRC/fw" /opt/fw/fw
install -m 0755 "$SRC/fw-check.sh" /opt/fw/check.sh
install -m 0755 "$SRC/fw-clean.sh" /opt/fw/clean.sh
install -m 0644 "$SRC/README-deploy.md" /opt/fw/README-deploy.md 2>/dev/null || true
install -m 0644 "$SRC/fw-hunter.service" "$SRC/fw-gateway.service" "$SRC/fw-all.service" \
    /etc/systemd/system/
install -m 0644 "$SRC/fw-check@.service" "$SRC/fw-check@.timer" \
    "$SRC/fw-clean@.service" "$SRC/fw-clean@.timer" /etc/systemd/system/

if [[ ! -f /etc/fw/fw.env ]]; then
    install -o root -g fw -m 0640 "$SRC/fw.env.$ROLE.example" /etc/fw/fw.env
    # токены генерируем на месте, чтобы не тащить одинаковые на два хоста
    for key in ADMIN_TOKEN GATEWAY_TOKEN SYNC_TOKEN; do
        val="$(openssl rand -hex 24)"
        sed -i "s|^$key=.*|$key=$val|" /etc/fw/fw.env
    done
    echo "== /etc/fw/fw.env создан, токены сгенерированы (сохрани их)"
else
    echo "== /etc/fw/fw.env уже есть, не трогаю"
fi

chown root:fw /etc/fw/fw.env
chmod 0640 /etc/fw/fw.env

systemctl daemon-reload
systemctl enable --now "$UNIT"

# сторож и уборка — там, где крутится добыча; порт шлюза — там, где он есть
if [[ "$ROLE" == "hunter" || "$ROLE" == "all" ]]; then
    systemctl enable --now "fw-check@$ROLE.timer"
    systemctl enable --now fw-clean@.timer
fi
if [[ "$ROLE" == "gateway" || "$ROLE" == "all" ]]; then
    PORT="$(sed -n 's/^GATEWAY_PORT=//p' /etc/fw/fw.env)"
    PORT="${PORT:-8790}"
    if command -v ufw >/dev/null && ufw status | grep -q "Status: active"; then
        ufw allow "$PORT/tcp" >/dev/null
        echo "== ufw: открыт $PORT/tcp"
    fi
    echo "== шлюз слушает 0.0.0.0:$PORT, панель только 127.0.0.1"
fi

systemctl --no-pager status "$UNIT" --lines=5 || true
echo
echo "Дальше: systemctl status $UNIT · journalctl -u $UNIT -f · cat /etc/fw/fw.env"
