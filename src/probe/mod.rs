//! Пробы ключей: стейт-машина raw → models → balance → tier → done.
//! Сырые ответы (≤1 КБ) сохраняются в last_error/balance_json.
//! Ключи при отказе из базы не удаляются.

pub mod classify;
pub mod deepseek;
pub mod zai;

/// Провайдер пробы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Deepseek,
    Zai,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Deepseek => "deepseek",
            Provider::Zai => "zai",
        }
    }
}

/// Итог одной пробы: куда ставить tier/status и что сохранить.
#[derive(Debug, Clone)]
pub struct ProbeResult {
    pub tier: &'static str,
    pub status: &'static str,
    /// Причина отказа / сырой ответ (≤1 КБ).
    pub last_error: Option<String>,
    /// Сырое тело balance/chat (≤1 КБ).
    pub balance_json: Option<String>,
    /// true → инкремент fails.
    pub fail: bool,
}

impl ProbeResult {
    pub fn ok(tier: &'static str) -> Self {
        Self {
            tier,
            status: "ok",
            last_error: None,
            balance_json: None,
            fail: false,
        }
    }

    fn dead(body: impl Into<String>) -> Self {
        Self {
            tier: "unknown",
            status: "dead",
            last_error: Some(crate::probe::truncate(&body.into(), 1024)),
            balance_json: None,
            fail: true,
        }
    }

    fn limited(msg: impl Into<String>) -> Self {
        Self {
            tier: "free",
            status: "limited",
            last_error: Some(crate::probe::truncate(&msg.into(), 1024)),
            balance_json: None,
            fail: false,
        }
    }

    fn empty(balance_json: Option<String>) -> Self {
        Self {
            tier: "empty",
            status: "ok",
            last_error: None,
            balance_json,
            fail: false,
        }
    }

    fn net_err(msg: impl Into<String>) -> Self {
        Self {
            tier: "unknown",
            // Сетевая ошибка не доказывает смерть ключа — кулдаун, не dead.
            status: "cooling",
            last_error: Some(crate::probe::truncate(&msg.into(), 1024)),
            balance_json: None,
            fail: true,
        }
    }
}

/// Обрезать текст до `max` символов (не байт — границы char).
pub fn truncate(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}
