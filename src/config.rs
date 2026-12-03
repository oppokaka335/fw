//! Чтение конфигурации из окружения (`.env` через dotenvy) и её валидация.

use std::env;

/// Роль процесса: `all` (по умолчанию), `hunter` — только поиск, `gateway` — только шлюз.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role(pub String);

impl Role {
    pub fn is_gateway_enabled(&self) -> bool {
        self.0 == "all" || self.0 == "gateway"
    }
    pub fn is_hunter_enabled(&self) -> bool {
        self.0 == "all" || self.0 == "hunter"
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Роль работы (ROLE): all | hunter | gateway.
    pub role: Role,
    /// Единый публичный порт для PaaS (PUBLIC_BIND=1): один слушатель 0.0.0.0:PORT,
    /// шлюз и панель merged-роутером, GATEWAY_PORT не открывается.
    pub public_bind: bool,
    pub gateway_token: String,
    /// Порт публичного шлюза (GATEWAY_PORT, по умолчанию 8790).
    pub gateway_port: u16,
    /// Токен импорта ключей (SYNC_TOKEN) для POST /admin/import.
    pub sync_token: String,
    /// Адрес шлюза для роли hunter (GATEWAY_URL), используется на A10.
    pub gateway_url: String,
    pub admin_token: String,
    pub port: u16,
    pub daily_request_cap: i64,
    pub daily_mb_cap: i64,
    pub probe_concurrency: usize,
    pub key_ttl_hours: i64,
    pub target_zai: i64,
    pub target_deepseek: i64,
    pub log_level: String,
    /// Пауза между кругами цикла (CYCLE_PAUSE_SECS).
    pub cycle_pause_secs: u64,
    /// Токен GitHub (GITHUB_TOKEN). Пустое = источник github в паузе.
    pub github_token: String,
    /// Автозапуск цикла добычи при старте процесса (AUTO_START).
    pub auto_start: bool,
    /// Токен Gitee (GITEE_TOKEN). Пустое = источник gitee в паузе.
    pub gitee_token: String,
    /// Telegram-бот для мгновенных уведомлений (TELEGRAM_BOT_TOKEN).
    pub telegram_bot_token: String,
    /// Кому слать уведомления (TELEGRAM_CHAT_ID). Оба поля пустые = уведомления выключены.
    pub telegram_chat_id: String,
}

/// 48 hex-символов из системного генератора.
fn random_token() -> String {
    use rand::Rng;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut rng = rand::thread_rng();
    (0..48).map(|_| HEX[rng.gen_range(0..16)] as char).collect()
}

impl Config {
    /// Загружает конфиг. На PaaS (PUBLIC_BIND/role=gateway) пустые токены
    /// не роняют процесс: генерируются временные и печатаются в лог.
    #[allow(clippy::too_many_lines)]
    pub fn from_env() -> anyhow::Result<Self> {
        let role = Role(
            env::var("ROLE")
                .unwrap_or_else(|_| "all".into())
                .trim()
                .to_lowercase(),
        );
        if !matches!(role.0.as_str(), "all" | "hunter" | "gateway") {
            anyhow::bail!(
                "ROLE={:?} не поддерживается: all | hunter | gateway",
                role.0
            );
        }

        let mut gateway_token = env::var("GATEWAY_TOKEN")
            .unwrap_or_default()
            .trim()
            .to_string();
        let mut admin_token = env::var("ADMIN_TOKEN")
            .unwrap_or_default()
            .trim()
            .to_string();
        let mut sync_token = env::var("SYNC_TOKEN")
            .unwrap_or_default()
            .trim()
            .to_string();

        // Единый публичный порт (PaaS): PUBLIC_BIND=1.
        let public_bind = matches!(
            env::var("PUBLIC_BIND").unwrap_or_default().trim(),
            "1" | "true" | "TRUE" | "yes"
        );
        // На PaaS переменные могут не задать: не роняем контейнер, генерируем токены
        // и печатаем их в лог — владелец заберёт их оттуда и заменит своими.
        if gateway_token.is_empty() || gateway_token == "change_me" {
            if role.0 != "all" && role.0 != "hunter" || public_bind || role.0 == "gateway" {
                gateway_token = random_token();
                eprintln!(
                    "GATEWAY_TOKEN не задан — сгенерирован временный, скопируй из лога и замени: \
                     {gateway_token}"
                );
            } else {
                anyhow::bail!(
                    "Не задан GATEWAY_TOKEN. Скопируйте .env.example в .env и заполните токены."
                );
            }
        }
        if admin_token.is_empty() || admin_token == "change_me" {
            if role.0 != "all" && role.0 != "hunter" || public_bind || role.0 == "gateway" {
                admin_token = random_token();
                eprintln!(
                    "ADMIN_TOKEN не задан — сгенерирован временный, скопируй из лога и замени: \
                     {admin_token}"
                );
            } else {
                anyhow::bail!(
                    "Не задан ADMIN_TOKEN. Скопируйте .env.example в .env и заполните токены."
                );
            }
        }
        if (sync_token.is_empty() || sync_token == "change_me")
            && (role.0 == "gateway" || public_bind)
        {
            sync_token = random_token();
            eprintln!(
                "SYNC_TOKEN не задан — сгенерирован временный, скопируй из лога и замени: \
                 {sync_token}"
            );
        }

        Ok(Self {
            role,
            public_bind,
            gateway_token,
            gateway_port: parse_env("GATEWAY_PORT", 8790u16)?,
            sync_token,
            gateway_url: env::var("GATEWAY_URL")
                .unwrap_or_default()
                .trim()
                .to_string(),
            admin_token,
            port: parse_env("PORT", 8080)?,
            daily_request_cap: parse_env("DAILY_REQUEST_CAP", 2500)?,
            daily_mb_cap: parse_env("DAILY_MB_CAP", 250)?,
            probe_concurrency: parse_env("PROBE_CONCURRENCY", 8)?,
            key_ttl_hours: parse_env("KEY_TTL_HOURS", 72)?,
            target_zai: parse_env("TARGET_ZAI", 60)?,
            target_deepseek: parse_env("TARGET_DEEPSEEK", 15)?,
            log_level: env::var("LOG_LEVEL").unwrap_or_else(|_| "info".into()),
            cycle_pause_secs: parse_env("CYCLE_PAUSE_SECS", 900u64)?,
            auto_start: matches!(
                env::var("AUTO_START").unwrap_or_default().trim(),
                "1" | "true" | "TRUE" | "yes"
            ),
            github_token: env::var("GITHUB_TOKEN")
                .unwrap_or_default()
                .trim()
                .to_string(),
            gitee_token: env::var("GITEE_TOKEN")
                .unwrap_or_default()
                .trim()
                .to_string(),
            telegram_bot_token: env::var("TELEGRAM_BOT_TOKEN")
                .unwrap_or_default()
                .trim()
                .to_string(),
            telegram_chat_id: env::var("TELEGRAM_CHAT_ID")
                .unwrap_or_default()
                .trim()
                .to_string(),
        })
    }

    pub fn db_path(&self) -> &'static str {
        "data/keys.db"
    }
}

fn parse_env<T: std::str::FromStr>(name: &str, default: T) -> anyhow::Result<T> {
    match env::var(name) {
        Ok(v) if !v.trim().is_empty() => v
            .trim()
            .parse::<T>()
            .map_err(|_| anyhow::anyhow!("Переменная {name} имеет некорректное значение: {v:?}")),
        _ => Ok(default),
    }
}
