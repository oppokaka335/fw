//! Проба DeepSeek: /models → /user/balance.

use crate::error::AppError;
use crate::probe::ProbeResult;

const MODEL_MARKERS: [&str; 3] = ["Authentication Fails", "invalid api key", "token expired"];

/// Полная проба одного DeepSeek-ключа против `base` (для моков и для боевого хоста).
pub async fn probe(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
) -> Result<ProbeResult, AppError> {
    // 1. /models
    let resp = http
        .get(format!("{base}/models"))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("models: {e}")))?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();

    match status {
        200 => {}
        401 | 403 => return Ok(ProbeResult::dead(format!("HTTP {status}: {body}"))),
        _ => {
            if MODEL_MARKERS.iter().any(|m| body.contains(m)) {
                return Ok(ProbeResult::dead(format!("HTTP {status}: {body}")));
            }
            return Ok(ProbeResult::net_err(format!(
                "models HTTP {status}: {body}"
            )));
        }
    }

    // 2. /user/balance
    let resp = http
        .get(format!("{base}/user/balance"))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("balance: {e}")))?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();

    match status {
        200 => {}
        402 => {
            // 402 — пустой баланс, не отказ: tier=empty, НЕ dead.
            return Ok(ProbeResult::empty(Some(crate::probe::truncate(
                &body, 1024,
            ))));
        }
        _ => {
            return Ok(ProbeResult::net_err(format!(
                "balance HTTP {status}: {body}"
            )))
        }
    }

    let v: serde_json::Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            // Мусорный JSON: сохранить сырое тело, ключ не объявляем мёртвым.
            return Ok(ProbeResult {
                tier: "unknown",
                status: "cooling",
                last_error: Some(format!(
                    "balance json: {e}; {}",
                    crate::probe::truncate(&body, 1024)
                )),
                balance_json: None,
                fail: true,
            });
        }
    };
    let available = v.get("is_available").and_then(serde_json::Value::as_bool);
    let total = v
        .get("total_balance")
        .cloned()
        .map(|t| t.as_f64().unwrap_or(0.0))
        .unwrap_or(0.0);

    if available == Some(false) || total <= 0.0 {
        Ok(ProbeResult::empty(Some(crate::probe::truncate(
            &body, 1024,
        ))))
    } else {
        let mut r = ProbeResult::ok("rich");
        r.balance_json = Some(crate::probe::truncate(&body, 1024));
        Ok(r)
    }
}
