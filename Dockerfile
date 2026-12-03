# Шлюз fw: готовый Linux-бинарь из репозитория, сборки Rust на платформе нет —
# воркеру с 1 ГБ она не по зубам.

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl && rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 10001 --home /app fw

WORKDIR /app
COPY bin/fw-linux-x86_64 /usr/local/bin/fw
RUN chmod 0755 /usr/local/bin/fw && mkdir -p /app/data && chown -R fw:fw /app
USER fw

ENV ROLE=gateway \
    PORT=3000 \
    PUBLIC_BIND=1 \
    BROWSER=0 \
    AUTO_START=0 \
    LOG_LEVEL=info

EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=5s --start-period=15s \
    CMD sh -c 'curl -fsS "http://127.0.0.1:${PORT:-3000}/health" || exit 1'

CMD ["/usr/local/bin/fw"]
