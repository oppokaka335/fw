#!/usr/bin/env bash
# Сборка релизного бандла под Ubuntu 24.04. Запускать ВНУТРИ WSL из этого каталога:
#   bash build-release.sh "/mnt/c/.../hunter"
set -euo pipefail

SRC="${1:-}"
if [[ -z "$SRC" || ! -f "$SRC/Cargo.toml" ]]; then
    echo "usage: $0 <путь к репозиторию hunter>" >&2
    exit 2
fi

WORK="$HOME/fwbuild"
DIST="$HOME/fwdist"
VER="$(sed -n 's/^version = "\(.*\)"/\1/p' "$SRC/Cargo.toml" | head -1)"
OUT="$HOME/fw-$VER-linux-x86_64.tar.gz"

export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="$HOME/fwtarget"

rm -rf "$WORK" "$DIST"
mkdir -p "$WORK" "$DIST"
rsync -a --delete \
    --exclude target --exclude target-sandbox --exclude data --exclude .git \
    "$SRC"/ "$WORK"/

cd "$WORK"
cargo build --release --locked
strip target/release/fw 2>/dev/null || strip "$CARGO_TARGET_DIR/release/fw" 2>/dev/null || true

cp "$CARGO_TARGET_DIR/release/fw" "$DIST/fw"
chmod 0755 "$DIST/fw"
cp deploy/README-deploy.md deploy/install.sh deploy/fw-hunter.service \
   deploy/fw-gateway.service deploy/fw-all.service \
   deploy/fw.env.hunter.example deploy/fw.env.gateway.example deploy/fw.env.all.example \
   deploy/fw-check.sh deploy/fw-check@.service deploy/fw-check@.timer \
   deploy/fw-clean.sh deploy/fw-clean@.service deploy/fw-clean@.timer "$DIST/"

( cd "$DIST" && sha256sum fw > fw.sha256 )
tar -czf "$OUT" -C "$DIST" .
echo "готово: $OUT"
sha256sum "$OUT"
