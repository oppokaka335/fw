# SPEC: реализация `hunter` (этап A — локально, до первого живого ключа)

Ты — исполнитель. Работаешь строго по этому документу, шаг за шагом, без самодеятельности. Босс (координатор) принимает каждый шаг и говорит «дальше» или «переделай». Один отчёт — один шаг. Вопросы задаёшь до начала работы, а не посреди.

## 0. Что строим

Локальный Rust-инструмент, который находит в публичном интернете утёкшие API-ключи **только DeepSeek и Zhipu GLM**, проверяет их и складывает в пул, отдаваемый через OpenAI-совместимый шлюз. Всё для личного пользования, без перепродажи.

Цель этапа A: **один живой рабочий ключ, пойманный автоматически и успешно использованный через шлюз.** Всё остальное на этом этапе — обвязка.

Рабочий каталог: `C:\Users\MazokAkbir\Desktop\Новая папка (6)\hunter`
ОС: Windows 11, PowerShell. Rust, git, Chrome установлены. Свободно 38 ГБ — кэш не больше 10 ГБ.

Рядом лежит готовая JS-версия шлюза в `..\` — читать можно как эталон логики ротации, переписывать её на JS не нужно.

## 1. Жёсткие рамки

- Только Rust, `cargo`. Без Node, Python, Docker, WSL.
- Новые зависимости — только из списка в разделе 3. Нужна другая — стоп и запрос боссу.
- Никаких прокси на этапе A. Трафик напрямую с домашнего IP.
- Никаких Chromium, FOFA, Gitee, Telegram, Docker, npm на этапе A.
- Панель и API слушают только `127.0.0.1`.
- Никакой телеметрии, внешних CDN, шрифтов из интернета.
- Ключи в `data/keys.db`, токены в `.env`, `.env` и `data/` в `.gitignore`.
- Каждый шаг заканчивается `cargo fmt`, `cargo clippy -- -D warnings`, зелёными тестами и коммитом `A<n>: <краткое описание>`.
- Шаг не принят — дальше не идёшь.

## 2. Структура проекта (создать целиком на A0)

```
hunter/
  Cargo.toml            # workspace, package "fw", bin "fw", edition 2021
  .env.example
  .gitignore
  README.md             # как запускать, что уже умеет
  src/
    main.rs             # старт, panic hook, graceful shutdown
    config.rs           # env → Config, валидация
    error.rs            # AppError, IntoResponse
    ids.rs              # ULID-подобные id без внешних crate
    time.rs             # unix ms, форматирование
    db/
      mod.rs            # пул соединений, WAL, миграции
      schema.sql
      keys.rs           # CRUD ключей
      hits.rs             # сырые находки
      sources.rs          # состояние источников
      usage.rs            # счётчики трафика/капчи
    sources/
      mod.rs            # trait Collector, реестр
      csdn.rs
      sov2ex.rs
      pojie.rs
      pacing.rs         # токен-бакеты на источник
    extract/
      mod.rs            # извлечение, фильтры, энтропия
      patterns.rs       # регексы (lazy_static/OnceLock)
    dedupe.rs           # bloom + БД
    probe/
      mod.rs            # стейт-машина
      deepseek.rs
      zai.rs
      classify.rs
    pool/
      mod.rs            # DashMap, лизинги, FIFO, TTL
      policy.rs
    gateway/
      mod.rs            # /v1/chat/completions, /v1/messages
      openai.rs
      anthropic.rs
    web/
      mod.rs            # роутинг, auth, SSE
      admin.rs
      panel.rs
    supervisor.rs       # режимы FILL/HOLD/SERVE, бюджеты
  ui/
    index.html
    app.js
    style.css
  test/
    fixtures/           # сохранённые реальные ответы источников
    extract.rs
    classify.rs
    pool.rs
    gateway.rs
```

## 3. Разрешённые зависимости

`tokio` (full), `axum` 0.7, `tower-http` (fs, trace), `serde`, `serde_json`, `rusqlite` (bundled), `reqwest` (rustls-tls, gzip, brotli), `dashmap`, `ulid` или свой id, `once_cell`, `regex`, `rand`, `tracing`, `tracing-subscriber`, `dotenvy`, `anyhow` (только на границах), `thiserror`, `bloomfilter` или свой битовый фильтр.

Никаких ORM, никаких `openssl`, никаких `chromiumoxide` на этапе A.

## 4. Модель данных (SQLite, WAL, миграции при старте)

```sql
CREATE TABLE hits (
  id TEXT PRIMARY KEY,
  source TEXT NOT NULL,
  dork TEXT NOT NULL,
  url TEXT NOT NULL,
  title TEXT,
  snippet TEXT,
  found_at INTEGER NOT NULL,
  raw_hash TEXT NOT NULL UNIQUE,
  stage TEXT NOT NULL DEFAULT 'raw'   -- raw|extracted|probing|done|skipped
);

CREATE TABLE keys (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,             -- deepseek|zai
  host TEXT NOT NULL,                 -- api.deepseek.com|api.z.ai|open.bigmodel.cn
  secret TEXT NOT NULL,
  secret_sha TEXT NOT NULL UNIQUE,
  tier TEXT NOT NULL,                 -- rich|free|empty
  status TEXT NOT NULL,               -- ok|limited|cooling|dead
  models_json TEXT,
  balance_json TEXT,
  rpm INTEGER NOT NULL DEFAULT 1,
  concurrency INTEGER NOT NULL DEFAULT 1,
  found_at INTEGER NOT NULL,
  last_ok_at INTEGER,
  last_probe_at INTEGER,
  cool_until INTEGER NOT NULL DEFAULT 0,
  expires_at INTEGER NOT NULL,        -- found_at + 72h
  fails INTEGER NOT NULL DEFAULT 0,
  last_error TEXT,
  source TEXT,
  source_url TEXT,
  requests INTEGER NOT NULL DEFAULT 0,
  tokens INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE sources (
  id TEXT PRIMARY KEY,
  enabled INTEGER NOT NULL DEFAULT 1,
  state TEXT NOT NULL DEFAULT 'ok',   -- ok|captcha|ban|pause
  pause_until INTEGER NOT NULL DEFAULT 0,
  ok_count INTEGER NOT NULL DEFAULT 0,
  captcha_count INTEGER NOT NULL DEFAULT 0,
  raw_found INTEGER NOT NULL DEFAULT 0,
  valid_found INTEGER NOT NULL DEFAULT 0,
  last_run_at INTEGER,
  last_error TEXT
);

CREATE TABLE traffic (
  day TEXT PRIMARY KEY,
  requests INTEGER NOT NULL DEFAULT 0,
  bytes INTEGER NOT NULL DEFAULT 0
);
```

Индексы: `keys(status, tier, found_at)`, `hits(stage)`, `hits(found_at)`.

## 5. Извлечение

Паттерны (компилировать один раз):
- DeepSeek: `\bsk-[0-9a-f]{32}\b`
- Z.ai / bigmodel: `\b[0-9a-f]{32}\.[A-Za-z0-9]{16,32}\b`

Фильтры мусора (отбрасывать находку):
- энтропия Шеннона < 3.2;
- в радиусе 40 символов есть `your`, `xxx`, `changeme`, `example`, `placeholder`, `****`, `<`, `${`, `TODO`, `填入`, `你的`;
- ключ состоит из одного символа или монотонного ряда (`abcdef`, `0123456789`);
- URL содержит `.env.example`, `/docs/`, `/README`, `/fixtures/`, `/template`.

Разрешённый штраф, а не отказ: путь `.env.example`, `readme`, `docs` — сохранять с `score -1`, но не выбрасывать, если проба проходится.

Провайдер определять **по форме ключа**, не по окружению. Хост пробовать оба для zai-формы, `api.deepseek.com` — только для `sk-`.

## 6. Источники, этап A

Все три — HTTP, HTML/JSON, без рендера.

**CSDN**
`GET https://so.csdn.net/api/v3/search?q=<urlencoded>&t=blog&p=<1..2>`
Заголовки: браузерный `User-Agent`, `Referer: https://so.csdn.net/`, `Accept: application/json`.
Из `result_vos[]` брать `url_location`, `title`, `description`. Затем `GET` по `url_location`, тело обрезать до 2 МБ, гнать в extract.
Пейсинг: 1 запрос / 2 с. Дневной потолок 800.

**sov2ex (V2EX)**
`GET https://www.sov2ex.com/api/search?q=<urlencoded>&size=20&from=<0|20>`
Читать `hits[]._source.content` — текст поста уже внутри, второй запрос не нужен. `url` собирать как `https://www.v2ex.com/t/<id>`.
Пейсинг: 1 / 1.5 с. Потолок 800.

**52pojie**
`GET https://www.52pojie.cn/search.php?mod=forum&srchtxt=<urlencoded>`
Из HTML вытащить ссылки `thread-\d+-\d+-\d+\.html`, склеить с `https://www.52pojie.cn/`, скачать первые 5 тем.
Пейсинг: 1 / 4 с. Потолок 400.

Дорки (URL-кодировать):
`"sk-" deepseek`, `"DEEPSEEK_API_KEY"`, `"api.deepseek.com" "sk-"`, `"ZHIPU_API_KEY"`, `"api.z.ai"`, `glm api key`.

Ротация: дорк × источник, круговая, с записью в `hits.dork`. Один и тот же дорк на источник — не чаще раза в 10 минут.

**Детект капчи**: тело содержит `antispider`, `wappass`, `验证`, `captcha`, `安全验证` → `sources.state='captcha'`, пауза 15 минут, авто-переключение на другой источник. Три капчи подряд с источника → пауза 2 часа.

## 7. Пробы

Стейт-машина на ключ: `raw → models → balance → tier → done`, с сохранением сырых ответов (обрезать 1 КБ) в `last_error`/`balance_json`.

**DeepSeek**
1. `GET https://api.deepseek.com/models`, `Authorization: Bearer <key>`, таймаут connect 1.2 с, ответ 4 с.
2. 401/403 или текст `Authentication Fails` / `invalid api key` / `token expired` → `dead`.
3. 200 → `GET https://api.deepseek.com/user/balance`.
4. `is_available=false` или `total_balance=0` → `tier=empty`, `dead` не ставить.
5. Иначе `tier=rich`.

**Z.ai / bigmodel**
1. `GET <host>/api/paas/v4/models` на `api.z.ai` и `open.bigmodel.cn` по очереди.
2. 401/403 → мёртв на этом хосте, пробовать второй; мёртв на обоих → `dead`.
3. 200 → один вызов `POST <host>/api/paas/v4/chat/completions` с `{"model":"glm-4.7-flash","max_tokens":1,"messages":[{"role":"user","content":"1"}]}`.
4. 200 → `tier=free`, `status=ok`.
5. Текст `1113` / `Insufficient balance` / `no resource package` → `tier=rich`, `status=ok` (значит платные доступны).
6. `429`/`1302` → `status=limited`, не мёртв.

Параллельность проб: 8. Интервал между пробами одного ключа 5 минут. Прокси нет — значит не больше 600 проб в час суммарно, иначе домашний IP начнут резать.

## 8. Пул и политика

- В памяти `DashMap<id, KeyState>`, из БД поднимается при старте.
- Выдача: сначала `rich`-DeepSeek только если запрошен `deepseek` или `reasoner`, иначе сначала `free` zai, потом `rich`, потом `empty` не выдаётся.
- Внутри тира — FIFO по `found_at` (сначала старые).
- rpm 1, concurrency 1, никаких всплесков.
- TTL: `expires_at` 72 ч. При выдаче проверяется; истёк — в `dead`.
- 429 → `cooling` 5 минут, +1 fail, 3 фейла → `dead`.
- 402 → `empty` (для DeepSeek), для zai — проверить `1113`, иначе `free`.
- Фоновой свип раз в 60 с: чистит истёкшие, снимает истёкшие кулдауны.

## 9. Шлюз

`POST /v1/chat/completions` и `POST /v1/messages` (Anthropic → OpenAI, включая SSE).
Авторизация: `Authorization: Bearer <GATEWAY_TOKEN>`.
Модели-алиасы: `deepseek`, `deepseek-reasoner`, `glm`, `glm-flash`, `smart` (сначала zai free, потом deepseek rich).
Стриминг — сквозной, без буферизации. Учёт `usage.total_tokens`, инкремент `keys.requests`/`tokens`.
Нет живых ключей → 503 с `{"error":{"type":"no_keys"}}`, ключи есть но все в кулдауне → 429 с `retry_after`.
Ответ помечать `_route: {provider, key_id, ms}`.

## 10. Панель (русский, vanilla JS, тёмная, без CDN)

Экраны:
1. Шапка: состояние (STOPPED/FILL/HOLD/SERVE), кнопки ПУСК/СТОП/ЗАЛИВКА 2Ч, счётчики `живых`, `rich`, `free`, `empty`, `ГБ за сутки`, `капчи за час`.
2. Источники: таблица `источник | состояние | найдено | валидных | капчи | пауза | вкл/выкл`.
3. Ключи: `провайдер | маска | тир | статус | модели | баланс | найдено | сработало | TTL | кнопки (оживить, убить, скопировать)`.
4. Дорки: редактор списка, счётчик по каждому.
5. Лог SSE: `найдено → извлечено → проба 200/401/402 → в пул → выдан → ответ/отказ`.
6. Настройки: дневной потолок запросов, потолок ГБ, цели пула, паузы источников.

Обновление раз в 2 с по fetch. Всё только с `127.0.0.1`, токен админки в `.env`.

## 11. Конфиг `.env.example`

`GATEWAY_TOKEN`, `ADMIN_TOKEN`, `PORT=8080`, `DAILY_REQUEST_CAP=2500`, `DAILY_MB_CAP=250`, `PROBE_CONCURRENCY=8`, `KEY_TTL_HOURS=72`, `TARGET_ZAI=60`, `TARGET_DEEPSEEK=15`, `LOG_LEVEL=info`.
Старт без токенов — падать с понятным сообщением, а не работать открытым.

## 12. Лестница приёмки

Один шаг — один отчёт.

**A0. Каркас.**
DoD: `cargo run` поднимает сервер, `/health` → `{"ok":true}`, панель открывается по адресу с токеном, миграции применяются, `data/keys.db` создаётся, создаётся `.env` из примера.
Проверка босса: `cargo run`, `curl /health`, скрин панели, `cargo clippy`.

**A1. Источник CSDN.**
DoD: дорк `"DEEPSEEK_API_KEY"` → ≥ 5 записей в `hits` со `stage='raw'` и рабочими URL; в логе видно пейсинг; повторный запуск не дублирует (raw_hash).
Проверка: `sqlite3 data/keys.db "select count(*), min(url) from hits"`, лог 30 секунд.

**A2. Извлечение.**
DoD: из сохранённых hits извлечено ≥ 1 кандидат формата `sk-` + 32 hex либо zai-формата; мусорные примеры (`sk-xxxx`, `your-key`) отброшены; unit-тест на 10 позитивных и 10 негативных строках из фикстур.
Проверка: таблица кандидатов в панели, тест.

**A3. Пробы DeepSeek + Z.ai.**
DoD: реальная проба по сохранённым ключам, корректная классификация 200/401/402/1113 на мок-сервере и на живом ключе; сырой ответ сохранён; ключи не вылетают из базы при отказе.
Проверка: `last_error` по мёртвому и по пустому ключу, таблица статусов.

**A4. ПЕРВЫЙ ЖИВОЙ КЛЮЧ.**
DoD: прогон 10 минут по всем трём источникам; в пуле ≥ 1 `ok` с `tier=free` или `rich`; панель показывает зелёным, TTL, источник со ссылкой.
Проверка босса: скрин карточки ключа, `select provider,tier,status,source_url from keys`.

**A5. Шлюз.**
DoD: `curl /v1/chat/completions` с пойманным ключом возвращает ответ модели и `_route`; `/v1/messages` работает в обычном и стриминговом режиме; 401 без токена; 503 при пустом пуле.
Проверка: три curl, скрин.

**A6. Автономность.**
DoD: второй и третий источник, режимы FILL/HOLD/SERVE, счётчики трафика, авто-пауза по капче, автозапуск FILL при падении пула ниже цели.
Проверка: прогон 20 минут без вмешательства, лог показывает смену режимов.

## 13. Тесты

Unit: extract (позитив/негатив/шум), classify (все коды), pool (FIFO, TTL, кулдаун, лимиты), anthropic-конвертер.
Integration: мок-апстрим на axum, проверка фейловера и стриминга.
Фикстуры: реальные ответы трёх источников и трёх типов ошибок провайдера, сохранённые с этапа A1.
Порог: `cargo test` зелёный, покрытие извлечения и классификатора — все ветки.

## 14. Протокол отчёта (строго)

```
ШАГ: A<n>
СТАТУС: готово / блокер
СДЕЛАНО: 3–6 пунктов
ФАЙЛЫ: список
КОМАНДЫ И ВЫВОД: как проверить, реальный вывод
EVIDENCE: цифры/скрины/строки из БД
ЧТО НЕ СДЕЛАНО И ПОЧЕМУ:
ВОПРОСЫ: (если есть)
КЛИППИ ИЗМЕНЕНИЙ: кратко
```

Отчёт без реального вывода команд не принимается. «Работает» без доказательства — не работает.

## 15. Правила для исполнителя

- Не трогай файлы вне `hunter/`.
- Не рефактори то, что не входит в шаг.
- Не добавляй зависимость без запроса.
- Не меняй схему БД без запроса.
- Не «улучшай» лимиты и пейсинг по своему вкусу.
- `unwrap()` допустим только в тестах и на старте; в обработчиках — `?` или явная ветка.
- Блокирующий IO (rusqlite) — только через `spawn_blocking` или короткие критическая секции.
- Регексы компилировать один раз.
- Тело ответа всегда обрезать до лимита.
- Не логировать полный ключ (маска `sk-abcd…wxyz`).
- Любой неожиданный ответ провайдера сохранять целиком (до 1 КБ) — не переизобретать поведение по памяти.
- Упал трижды на одном шаге — стоп и запрос боссу, а не четвёртая попытка наугад.

## 16. Запрещённые антипаттерны

`sleep` внутри обработчика запроса, неограниченные очереди и каналы, `String` вместо `&str` в горячем пути, логирование каждого заголовка, блокирующий `reqwest` в async, свой велосипед HTTP поверх TCP, паника в панели при отсутствии ключей, панель больше 200 КБ ассетов.

## 17. Бюджеты

Старт < 1 с, потребление RAM < 300 МБ, извлечение < 5 мс на документ, проба p95 < 900 мс, отдача панели < 200 мс, дневной расход < 250 МБ и 2 500 запросов.

## 18. Чеклист босса на приёмке

1. Все команды из отчёта воспроизводятся у меня.
2. DoD шага выполнен буквально, а не «в целом».
3. `cargo clippy -- -D warnings` и `cargo test` зелёные.
4. Нет правок вне шага, нет новых зависимостей без согласования.
5. Нет секретов в логах и в коде.
6. Лимиты и пейсинг соответствуют документу.
7. Ключ/источник не выдуман, ответ провайдера подтверждён сохранённым сырым телом.

Любой провал — шаг возвращается с конкретным списком замечаний, дальше не идём.

---

# PROMPT: этап B (VPS), выдаётся после приёмки A6

**B1.** Перенос: сборка `x86_64-unknown-linux-musl` на VPS, systemd-юнит `fw.service` (`Restart=always`, `MemoryMax=6G`, `ProtectSystem=strict`, `NoNewPrivileges=yes`), `ufw` только SSH, панель через `ssh -L 8080:127.0.0.1:8080`. Кэш 30 ГБ на 60 ГБ диска, при росте — 100 ГБ. DoD: сервис жив после `reboot`, панель доступна по туннелю, ключи с этапа A перенесены.

**B2.** Прокси-слой: Webshare free (10 DC) на пробы, DataImpulse/Asocks (2.5 ГБ) на скрейп, sticky только для `/api/setup`-цепочек. Счётчик ГБ, автостоп скрейпа при лимите, счётчик капчи по провайдеру с автопереключением. DoD: проба идёт через DC-пул, скрейп через резидентный, лимит срабатывает.

**B3.** Chromium: пул 2 контекста, блокировка всех субресурсов кроме документа, `--disable-images --disable-gpu`, профили в `/var/lib/fw/chrome`, при OOM — перезапуск контекста. DoD: Gitee-поиск и Zhihu читаются, трафик на страницу < 150 КБ.

**B4.** FOFA/Hunter/Quake: учётные данные в панели, дорки панелей (`title="One API"`, `header="X-New-Api-Version"`, `title="LiteLLM"`), краулер найденных IP по `/api/status`, `/api/setup`, `/v1/models`, дефолт `root/123456`. DoD: найден и отработан хотя бы один открытый инстанс.

**B5.** Остальные источники: Gitee (токен + клон-скан `--filter=blob:none`, лимит 4 клона), GitCode, CNB, Coding, HuggingFace, Docker Hub, npm, PyPI, Pastebin-архив, Telegram `t.me/s/*`.

**B6.** Эксплуатация: retention 30 дней, `VACUUM` по расписанию, ротация логов, алерты в панель при падении пула ниже половины цели, бэкап `.env` и базы.
