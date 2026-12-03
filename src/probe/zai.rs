//! Проба Z.ai / bigmodel: models → дорогая модель (деньги) → дешёвая (живость).
//!
//! 200 на дешёвой модели ничего не значит: список моделей у Z.ai бесплатный,
//! а доступ к нему ≠ баланс. Деньги проверяются только вызовом дорогой модели.

use crate::error::AppError;
use crate::probe::classify::{classify, ProbeVerdict};
use crate::probe::{truncate, ProbeResult};

/// Дешёвая модель: проверяет, что ключ живой и вообще ходит в chat.
const LIVE_MODEL: &str = "glm-4.7-flash";
/// Дорогая модель: успех здесь означает деньги или оплаченную подписку.
const PAID_MODEL: &str = "glm-5.1";

/// Один вызов chat/completions. Возвращает вердикт и сырое тело.
async fn chat(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
    model: &str,
) -> (ProbeVerdict, u16, String) {
    let payload = serde_json::json!({
        "model": model,
        "max_tokens": 1,
        "messages": [{"role": "user", "content": "1"}],
    });
    let body = match serde_json::to_vec(&payload) {
        Ok(b) => b,
        Err(_) => return (ProbeVerdict::Dead, 0, String::new()),
    };
    match http
        .post(format!("{base}/api/paas/v4/chat/completions"))
        .bearer_auth(secret)
        .body(body)
        .header("Content-Type", "application/json")
        .send()
        .await
    {
        Ok(r) => {
            let s = r.status().as_u16();
            let text = r.text().await.unwrap_or_default();
            (classify(s, &text), s, text)
        }
        Err(e) => (ProbeVerdict::Dead, 0, format!("сеть: {e}")),
    }
}

/// Проверить zai-ключ по `bases` (сначала api.z.ai, потом open.bigmodel.cn).
pub async fn probe(
    http: &reqwest::Client,
    bases: &[&str],
    secret: &str,
) -> Result<ProbeResult, AppError> {
    // 1. /models — дешёвая проверка формата, выбираем живой хост.
    let mut chosen: Option<&str> = None;
    let mut last_body = String::new();
    let mut last_status = 0u16;
    for base in bases {
        let resp = http
            .get(format!("{base}/api/paas/v4/models"))
            .bearer_auth(secret)
            .send()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("models {base}: {e}")))?;
        last_status = resp.status().as_u16();
        last_body = resp.text().await.unwrap_or_default();
        match last_status {
            200 => {
                chosen = Some(base);
                break;
            }
            // Оба хоста живы и смотрят в один аккаунт — идём на второй.
            _ => continue,
        }
    }
    let Some(base) = chosen else {
        return Ok(ProbeResult::dead(format!(
            "models не отдали ни на одном хосте (последний HTTP {last_status}): {last_body}"
        )));
    };

    // 2. Дорогая модель: успех = есть деньги или активная подписка.
    let (paid_verdict, paid_status, paid_body) = chat(http, base, secret, PAID_MODEL).await;
    if paid_verdict == ProbeVerdict::Ok {
        let mut r = ProbeResult::ok("rich");
        r.balance_json = Some(truncate(&format!("{PAID_MODEL}: {paid_body}"), 1024));
        return Ok(r);
    }
    if paid_verdict == ProbeVerdict::Dead && paid_status != 0 {
        return Ok(ProbeResult::dead(format!(
            "{PAID_MODEL} HTTP {paid_status}: {paid_body}"
        )));
    }

    // 3. Деньги не подтвердились — проверяем живость на дешёвой модели.
    let (live_verdict, live_status, live_body) = chat(http, base, secret, LIVE_MODEL).await;
    let both = truncate(
        &format!("{PAID_MODEL}: {paid_body} | {LIVE_MODEL}: {live_body}"),
        1024,
    );
    match live_verdict {
        // Ключ работает, но бесплатно.
        ProbeVerdict::Ok => {
            let mut r = ProbeResult::ok("free");
            r.balance_json = Some(both);
            Ok(r)
        }
        ProbeVerdict::Dead => {
            if live_status == 0 && paid_status == 0 {
                return Ok(ProbeResult::net_err(both));
            }
            Ok(ProbeResult::dead(both))
        }
        // Ни на дорогой, ни на дешёвой денег нет.
        ProbeVerdict::Empty if paid_verdict == ProbeVerdict::Empty => {
            Ok(ProbeResult::empty(Some(both)))
        }
        ProbeVerdict::Empty | ProbeVerdict::Limited => Ok(ProbeResult::limited(both)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paid_success_is_money_and_free_success_is_not() {
        assert_eq!(classify(200, r#"{"choices":[]}"#), ProbeVerdict::Ok);
        assert_eq!(
            classify(200, r#"{"error":{"code":"1113"}}"#),
            ProbeVerdict::Empty
        );
    }
}
