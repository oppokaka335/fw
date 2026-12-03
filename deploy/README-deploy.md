# Развёртывание fw на VDS (Ubuntu 24.04)

**Один хост делает всё (самый частый случай):** установи роль `all` — добыча,
пробы, панель и шлюз в одном процессе. Наружу смотрит только порт шлюза `8790`,
панель живёт на `127.0.0.1`.

```bash
scp fw-*-linux-x86_64.tar.gz root@IP_СЕРВЕРА:/root/
ssh root@IP_СЕРВЕРА
mkdir -p /root/fw && tar -xzf /root/fw-*-linux-x86_64.tar.gz -C /root/fw
cd /root/fw && sha256sum -c fw.sha256
./install.sh all
cat /etc/fw/fw.env          # токены сгенерированы при установке
```

Проверка: `systemctl status fw-all`, `curl -s localhost:8790/v1/models -H "Authorization: Bearer $(sed -n 's/^GATEWAY_TOKEN=//p' /etc/fw/fw.env)"` — список моделей.

Панель с ПК: `ssh -N -L 8080:127.0.0.1:8080 root@IP_СЕРВЕРА` → `http://127.0.0.1:8080`.

Клиент (Cline/Continue и т.п.): базовый URL `http://IP_СЕРВЕРА:8790/v1`, ключ — `GATEWAY_TOKEN` из `/etc/fw/fw.env`.

Дальше — варианты на два хоста (роль `hunter` + роль `gateway`).

---

Схема: **VDS-1 hunter** только ищет и проверяет, **VDS-2 gateway** только раздаёт `/v1`
по токену. Наружу открыт ровно один порт — шлюзовой. Панели обоих живут на `127.0.0.1`
и смотрятся через SSH-туннель.

`fw` — один бинарь: роль определяется `ROLE` в `/etc/fw/fw.env`, оба хоста ставятся
одним и тем же бандлом.

## 0. Что нужно заранее

- оба хоста: Ubuntu 24.04, root-доступ, 2 ГБ RAM;
- на VDS-1 исходящая сеть без ограничений, на VDS-2 — открытый `GATEWAY_PORT`;
- Chromium на серверах **не** ставим: `BROWSER=0`, источники `grepapp` и `gitee`
  остаются за ПК (на 2 ГБ они дают больше проблем, чем ключей);
- DeepSeek и Z.ai ключи добываются на VDS-1, на VDS-2 только хранятся и тратятся.

## 1. Подготовка на своём ПК

```bash
# внутри WSL Ubuntu 24.04, из каталога hunter
bash deploy/build-release.sh "/mnt/c/путь/к/hunter"
```

Получится `~/fw-0.1.0-linux-x86_64.tar.gz` рядом с `fw.sha256`. Внутри: бинарь,
юниты, шаблоны env, скрипты сторожа и уборки, этот файл.

Перенос на хост (подставь свои данные):

```bash
scp ~/fw-0.1.0-linux-x86_64.tar.gz root@HOST:/root/
```

## 2. Установка VDS-1 (hunter)

```bash
ssh root@HOST1
mkdir -p /root/fw && tar -xzf /root/fw-0.1.0-linux-x86_64.tar.gz -C /root/fw
cd /root/fw && sha256sum -c fw.sha256
./install.sh hunter
nano /etc/fw/fw.env      # GITHUB_TOKEN, GITEE_TOKEN, GATEWAY_URL, ADMIN_TOKEN
systemctl restart fw-hunter
```

Проверка:

```bash
systemctl status fw-hunter --no-pager
journalctl -u fw-hunter -f        # видно старт цикла, источники, пробы
ss -lntp | grep 8080              # только 127.0.0.1
```

Смотреть панель с ПК:

```bash
ssh -N -L 8080:127.0.0.1:8080 root@HOST1
# затем http://127.0.0.1:8080 и ADMIN_TOKEN из /etc/fw/fw.env
```

## 3. Установка VDS-2 (gateway)

```bash
ssh root@HOST2
mkdir -p /root/fw && tar -xzf /root/fw-0.1.0-linux-x86_64.tar.gz -C /root/fw
cd /root/fw && sha256sum -c fw.sha256
./install.sh gateway
nano /etc/fw/fw.env      # GATEWAY_TOKEN, SYNC_TOKEN, GATEWAY_PORT
systemctl restart fw-gateway
```

Проверка с ПК:

```bash
curl -s http://HOST2:8790/v1/models -H "Authorization: Bearer $GATEWAY_TOKEN"
curl -s http://HOST2:8790/v1/chat/completions \
  -H "Authorization: Bearer $GATEWAY_TOKEN" -H "Content-Type: application/json" \
  -d '{"model":"glm-flash","max_tokens":8,"messages":[{"role":"user","content":"2+2"}]}'
```

## 4. Связка хостов

На VDS-2 взять `SYNC_TOKEN` из `/etc/fw/fw.env`.

На VDS-1 в `/etc/fw/fw.env`:

```
GATEWAY_URL=http://IP_ВТОРОГО:8790
SYNC_TOKEN=<тот же самый>
```

`systemctl restart fw-hunter`. Новые живые ключи уходят на шлюз автоматически;
недоступный шлюз не ломает добычу — отправка повторяется следующим кругом.

## 5. Обновление

```bash
# на ПК
scp новый-бандл root@HOST:/root/ && ssh root@HOST 'cd /root/fw && tar -xzf /root/новый-бандл -C /root/fw && ./install.sh hunter'
```

`install.sh` не перезаписывает `/etc/fw/fw.env`, токены и база остаются.

## 6. Откат и аварии

- сервис лежит: `systemctl restart fw-hunter` (сторож делает это сам, если `/health`
  три проверки подряд не ответил);
- шлюз не отвечает снаружи: `ufw status`, `ss -lntp | grep 8790`, затем `journalctl`;
- ключи кончились: `/v1` отвечает `503 no_keys`, панель VDS-1 показывает пул и воронку;
- диск: `fw-clean.timer` чистит журналы (14 дней) и отчёты (30 дней), при базе >500 МБ
  вычищает мёртвые ключи старше недели и делает `VACUUM`.

## 7. Что где лежит

| путь | что |
|---|---|
| `/opt/fw/fw` | бинарь |
| `/etc/fw/fw.env` | конфиг и токены, `0640 root:fw` |
| `/var/lib/fw/data/keys.db` | база ключей и hits |
| `/var/lib/fw/data/reports/latest.md` | актуальный отчёт с ключами |
| `/var/lib/fw/data/journal/` | журнал действий |

Ключи в отчётах полные, поэтому каталог живёт только на хосте и в резервных копиях.

## 8. Chrome на VDS (grep.app и gitee)

Без браузера эти два источника молчат (`chrome spawn: No such file`). На 2 CPU / 4 ГБ
headless Chrome живёт нормально: одновременный запуск ограничен одним процессом,
картинки отключены, профиль во временной папке и удаляется после каждого запуска.
Пик памяти ~300-400 МБ, диск ~350 МБ.

Установка (Ubuntu 24.04+/26.04, от root):

```bash
curl -fsSL https://dl.google.com/linux/linux_signing_key.pub \
  | gpg --dearmor --yes -o /usr/share/keyrings/google-chrome.gpg
echo 'deb [arch=amd64 signed-by=/usr/share/keyrings/google-chrome.gpg] https://dl.google.com/linux/chrome/deb/ stable main' \
  > /etc/apt/sources.list.d/google-chrome.list
apt-get update && apt-get install -y google-chrome-stable
```

В `/etc/fw/fw.env`: `CHROME_PATH=/usr/bin/google-chrome`. Флаг `--no-sandbox` уже
внутри (сервис работает под `fw` с `NoNewPrivileges`, песочница всё равно не поднимется).

## 9. Telegram-уведомления о живом ключе

1. В Telegram напиши `@BotFather` → `/newbot` → получи токен вида `123456:AA...`.
2. Напиши своему боту любое сообщение (иначе он не имеет права писать первым).
3. Узнай свой chat_id: `curl -s "https://api.telegram.org/bot<ТОКЕН>/getUpdates"` →
   поле `message.chat.id`.
4. Впиши в `/etc/fw/fw.env`:

```
TELEGRAM_BOT_TOKEN=123456:AA...
TELEGRAM_CHAT_ID=123456789
```

5. `systemctl restart fw-all`. При старте придёт «fw запущен», дальше — сообщение на
   каждый новый ключ с тиром `rich`/`free` (один раз на переход, без спама).

В сообщении: провайдер, тир, полный ключ, доказательство (ответ API) и URL источника.
Ключ с балансом сразу попадает в пул шлюза и выдаётся первым — отдельно активировать
ничего не нужно.
