//! Уведомления в Telegram: живой ключ — сообщение владельцу в ту же минуту.
//! Ошибка доставки только логируется: охота важнее нотификации.

use crate::config::Config;

/// Отправить текст в Telegram, если заданы TELEGRAM_BOT_TOKEN и TELEGRAM_CHAT_ID.
/// Не блокирует вызывающий поток: сеть уходит в фон.
pub fn fire(cfg: &Config, text: impl Into<String>) {
    let token = cfg.telegram_bot_token.trim();
    let chat = cfg.telegram_chat_id.trim();
    if token.is_empty() || chat.is_empty() {
        return;
    }
    let url = format!("https://api.telegram.org/bot{token}/sendMessage");
    let body = serde_json::json!({
        "chat_id": chat,
        "text": text.into(),
        "disable_web_page_preview": true,
    });
    tokio::spawn(async move {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build();
        let Ok(client) = client else { return };
        match client.post(&url).json(&body).send().await {
            Ok(r) if !r.status().is_success() => {
                tracing::warn!("telegram: HTTP {}", r.status());
            }
            Err(e) => tracing::warn!("telegram: {e}"),
            _ => {}
        }
    });
}

/// Текст о живом ключе: полный секрет, тир и доказательство.
pub fn key_message(
    provider: &str,
    tier: &str,
    secret: &str,
    evidence: &str,
    source: &str,
) -> String {
    format!(
        "🐟 ЖИВОЙ КЛЮЧ\nпровайдер: {provider}\nтир: {tier} (rich = есть баланс)\nключ: {secret}\n\
         доказательство: {}\nисточник: {source}\n\n\
         ключ уже в пуле шлюза: запросы к /v1 идут через него первым",
        crate::probe::truncate(evidence, 220)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_contains_secret_and_tier() {
        let m = key_message("zai", "rich", "abc.def", "200 OK", "https://x");
        assert!(m.contains("abc.def"));
        assert!(m.contains("rich"));
        assert!(m.contains("https://x"));
    }
}
