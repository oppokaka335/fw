# fw

Один бинарь на Rust: ищет публично утёкшие ключи DeepSeek и Z.ai, проверяет их
и отдаёт через собственный OpenAI-совместимый шлюз.

## Роли

`ROLE=hunter` — добыча, пробы, отчёты. `ROLE=gateway` — только `/v1`, ключи
принимает по `SYNC_TOKEN`. `PUBLIC_BIND=1` — один публичный порт для PaaS.

## Запуск на PaaS

Источник: этот репозиторий, build pack `Dockerfile`, порт `3000`.
Переменные обязательны: `GATEWAY_TOKEN`, `SYNC_TOKEN`, `ADMIN_TOKEN` (последние два — любые длинные случайные).
Health check: `/health`. Том на `/app/data`, если платформа даёт (без тома база
переживёт только до передеплоя, ключи прилетят заново с добытчика).

## Запуск на VDS

Смотри `deploy/README-deploy.md`: systemd, отдельный пользователь, сторож и уборка.

## Шлюз

`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`.
Авторизация: `Authorization: Bearer <GATEWAY_TOKEN>`. Алиасы моделей: `deepseek`,
`deepseek-reasoner`, `glm`, `glm-flash`, `smart`.
