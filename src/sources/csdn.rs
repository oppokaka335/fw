//! ÃËœÃ‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº CSDN: JSON-ÃÂ¿ÃÂ¾ÃÂ¸Ã‘ÂÃÂº so.csdn.net, ÃÂ±ÃÂµÃÂ· Ã‘â‚¬ÃÂµÃÂ½ÃÂ´ÃÂµÃ‘â‚¬ÃÂ°.

use std::sync::Arc;
use std::time::Duration;

use once_cell::sync::Lazy;
use serde_json::Value;

use super::pacing::{record_traffic, Pacing};
use super::{BoxFuture, Collector, RawHit, SourceCtx};
use crate::error::AppError;

const SEARCH_URL: &str = "https://so.csdn.net/api/v3/search";
/// ÃÂ¢ÃÂµÃÂ»ÃÂ¾ ÃÂ¾Ã‘â€šÃÂ²ÃÂµÃ‘â€šÃÂ° ÃÂ¾ÃÂ±Ã‘â‚¬ÃÂµÃÂ·ÃÂ°Ã‘â€šÃ‘Å’ ÃÂ´ÃÂ¾ 2 ÃÅ“Ãâ€˜ (SPEC Ã‘â‚¬ÃÂ°ÃÂ·ÃÂ´ÃÂµÃÂ» 6).
pub const MAX_BODY: usize = 2 * 1024 * 1024;
/// ÃÅ¸ÃÂµÃÂ¹Ã‘ÂÃÂ¸ÃÂ½ÃÂ³ CSDN: 1 ÃÂ·ÃÂ°ÃÂ¿Ã‘â‚¬ÃÂ¾Ã‘Â / 2 Ã‘Â, ÃÂ´ÃÂ½ÃÂµÃÂ²ÃÂ½ÃÂ¾ÃÂ¹ ÃÂ¿ÃÂ¾Ã‘â€šÃÂ¾ÃÂ»ÃÂ¾ÃÂº 800.
const INTERVAL: Duration = Duration::from_secs(2);
const DAILY_CAP: u64 = 800;

/// ÃÂ ÃÂµÃÂ°ÃÂ»ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¸Ã‘â€¡ÃÂ½Ã‘â€¹ÃÂ¹ ÃÂ±Ã‘â‚¬ÃÂ°Ã‘Æ’ÃÂ·ÃÂµÃ‘â‚¬ÃÂ½Ã‘â€¹ÃÂ¹ User-Agent (Windows Chrome).
static USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// ÃÂ ÃÂµÃÂ³ÃÂµÃÂºÃ‘Â ÃÂ¾Ã‘â€¡ÃÂ¸Ã‘ÂÃ‘â€šÃÂºÃÂ¸ HTML-Ã‘â€šÃÂµÃÂ³ÃÂ¾ÃÂ² ÃÂ¸ÃÂ· title/description (`<em>` ÃÂ¸ ÃÂ¿Ã‘â‚¬.).
static TAG_RE: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new(r"<[^>]+>").unwrap());

fn clean(s: &str) -> String {
    html_escape(&TAG_RE.replace_all(s, ""))
}

fn html_escape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
}

/// ÃÅ¡ÃÂ¾ÃÂ»ÃÂ»ÃÂµÃÂºÃ‘â€šÃÂ¾Ã‘â‚¬ CSDN Ã‘ÂÃÂ¾ Ã‘ÂÃÂ²ÃÂ¾ÃÂ¸ÃÂ¼ ÃÂ¿ÃÂµÃÂ¹Ã‘ÂÃÂ¸ÃÂ½ÃÂ³ÃÂ¾ÃÂ¼.
pub struct Csdn {
    pacing: Arc<Pacing>,
}

impl Csdn {
    pub fn new() -> Self {
        Self {
            pacing: Arc::new(Pacing::new(INTERVAL, DAILY_CAP)),
        }
    }
}

impl Default for Csdn {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for Csdn {
    fn id(&self) -> &'static str {
        "csdn"
    }

    fn run_once<'a>(&'a self, ctx: &'a SourceCtx) -> BoxFuture<'a, Result<Vec<RawHit>, AppError>> {
        Box::pin(async move { self.collect_pages(ctx).await })
    }
}

impl Csdn {
    async fn collect_pages(&self, ctx: &SourceCtx) -> Result<Vec<RawHit>, AppError> {
        let mut all = Vec::new();
        for page in 1..=ctx.max_pages.min(2) {
            let hits = self.collect_page(ctx, page).await?;
            all.extend(hits);
        }
        Ok(all)
    }

    async fn collect_page(&self, ctx: &SourceCtx, page: u32) -> Result<Vec<RawHit>, AppError> {
        // ÃÅ¸ÃÂµÃÂ¹Ã‘ÂÃÂ¸ÃÂ½ÃÂ³ Ã‘ÂÃ‘â€šÃ‘â‚¬ÃÂ¾ÃÂ³ÃÂ¾ Ãâ€ÃÅ¾ ÃÂºÃÂ°ÃÂ¶ÃÂ´ÃÂ¾ÃÂ³ÃÂ¾ ÃÂ·ÃÂ°ÃÂ¿Ã‘â‚¬ÃÂ¾Ã‘ÂÃÂ°.
        self.pacing.acquire().await.map_err(|e| {
            tracing::warn!("csdn: {}", e);
            e
        })?;

        let url = format!("{SEARCH_URL}?q={}&t=blog&p={page}", urlencode(&ctx.dork));
        let started = std::time::Instant::now();
        let resp = ctx
            .http
            .get(&url)
            .header("User-Agent", USER_AGENT)
            .header("Referer", "https://so.csdn.net/")
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("csdn GET p={page}: {e}")))?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(|e| {
            AppError::Internal(anyhow::anyhow!(
                "csdn Ã‘â€¡Ã‘â€šÃÂµÃÂ½ÃÂ¸ÃÂµ Ã‘â€šÃÂµÃÂ»ÃÂ° p={page}: {e}"
            ))
        })?;
        let len = bytes.len();

        if !matches!(status, 200..=299) {
            let head = String::from_utf8_lossy(&bytes[..len.min(1024)]).into_owned();
            return Err(AppError::Internal(anyhow::anyhow!(
                "csdn p={page}: HTTP {status}, Ã‘â€šÃÂµÃÂ»ÃÂ¾(1ÃÅ¡): {head}"
            )));
        }
        let body = if len > MAX_BODY {
            &bytes[..MAX_BODY]
        } else {
            &bytes[..]
        };

        let (hits, missing_body) = parse_search_json(std::str::from_utf8(body).map_err(|e| {
            AppError::Internal(anyhow::anyhow!(
                "csdn p={page}: Ã‘â€šÃÂµÃÂ»ÃÂ¾ ÃÂ½ÃÂµ UTF-8: {e}"
            ))
        })?);

        {
            // ÃÅ¡ÃÂ¾Ã‘â‚¬ÃÂ¾Ã‘â€šÃÂºÃÂ°Ã‘Â ÃÂºÃ‘â‚¬ÃÂ¸Ã‘â€šÃÂ¸Ã‘â€¡ÃÂµÃ‘ÂÃÂºÃÂ°Ã‘Â Ã‘ÂÃÂµÃÂºÃ‘â€ ÃÂ¸Ã‘Â ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬Ã‘Æ’Ã‘Å½Ã‘â€°ÃÂµÃÂ³ÃÂ¾ IO (SPEC Ã‚Â§15).
            let conn = ctx
                .db
                .lock()
                .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
            record_traffic(&conn, len as u64);
        }

        tracing::info!(
            "GET p={page} q={:?} {status} {len}b {} hits (pacing {}ms), {} ÃÂ¼Ã‘Â",
            ctx.dork,
            hits.len(),
            self.pacing.interval_ms(),
            started.elapsed().as_millis(),
        );
        if !missing_body.is_empty() {
            // result_vos ÃÂ½ÃÂµÃ‘â€š Ã¢â‚¬â€ ÃÂ½ÃÂµ ÃÂ¿ÃÂ°ÃÂ´ÃÂ°ÃÂµÃÂ¼, ÃÂ½ÃÂ¾ Ã‘â€šÃÂµÃÂ»ÃÂ¾ Ã‘ÂÃÂ¾Ã‘â€¦Ã‘â‚¬ÃÂ°ÃÂ½Ã‘ÂÃÂµÃÂ¼ ÃÂ² ÃÂ»ÃÂ¾ÃÂ³.
            tracing::info!("result_vos ÃÂ¾Ã‘â€šÃ‘ÂÃ‘Æ’Ã‘â€šÃ‘ÂÃ‘â€šÃÂ²Ã‘Æ’ÃÂµÃ‘â€š, Ã‘â€šÃÂµÃÂ»ÃÂ¾(1ÃÅ¡): {missing_body}");
        }
        Ok(hits)
    }
}

/// ÃÂ ÃÂ°ÃÂ·ÃÂ±ÃÂ¾Ã‘â‚¬ ÃÂ¾Ã‘â€šÃÂ²ÃÂµÃ‘â€šÃÂ° ÃÂ¿ÃÂ¾ÃÂ¸Ã‘ÂÃÂºÃÂ°: `result_vos[].{url_location,title,description}`.
/// Ãâ€™ÃÂ¾ÃÂ·ÃÂ²Ã‘â‚¬ÃÂ°Ã‘â€°ÃÂ°ÃÂµÃ‘â€š (Ã‘â€¦ÃÂ¸Ã‘â€šÃ‘â€¹, Ã‘â€šÃÂµÃÂ»ÃÂ¾-ÃÂ´ÃÂ¾-1ÃÅ¡-ÃÂµÃ‘ÂÃÂ»ÃÂ¸-result_vos-ÃÂ½ÃÂµÃ‘â€š).
pub fn parse_search_json(body: &str) -> (Vec<RawHit>, String) {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return (Vec::new(), body.chars().take(1024).collect());
    };
    let Some(items) = v.get("result_vos").and_then(Value::as_array) else {
        return (Vec::new(), body.chars().take(1024).collect());
    };
    let hits = items
        .iter()
        .filter_map(|it| {
            let raw_url = it.get("url_location")?.as_str()?;
            if raw_url.is_empty() {
                return None;
            }
            // ÐšÐ°Ð½Ð¾Ð½Ð¸Ð·Ð°Ñ†Ð¸Ñ: CSDN Ð²ÐºÐ»ÐµÐ¸Ð²Ð°ÐµÑ‚ Ñ‚Ñ€ÐµÐºÐ¸Ð½Ð³-Ð¿Ð°Ñ€Ð°Ð¼ÐµÑ‚Ñ€Ñ‹ (request_id, utm_*),
            // ÑƒÐ½Ð¸ÐºÐ°Ð»ÑŒÐ½Ñ‹Ðµ Ð´Ð»Ñ ÐºÐ°Ð¶Ð´Ð¾Ð³Ð¾ Ð·Ð°Ð¿Ñ€Ð¾ÑÐ° â€” Ð±ÐµÐ· Ð¾Ð±Ñ€ÐµÐ·ÐºÐ¸ Ð»Ð¾Ð¼Ð°ÐµÑ‚ÑÑ Ð´ÐµÐ´ÑƒÐ¿Ð»Ð¸ÐºÐ°Ñ†Ð¸Ñ.
            let url = raw_url.split('?').next().unwrap_or(raw_url).to_string();
            Some(RawHit {
                url,
                title: it
                    .get("title")
                    .and_then(Value::as_str)
                    .map(clean)
                    .filter(|s| !s.is_empty()),
                snippet: it
                    .get("description")
                    .and_then(Value::as_str)
                    .map(clean)
                    .filter(|s| !s.is_empty()),
                text: None,
            })
        })
        .collect();
    (hits, String::new())
}

/// ÃÅ“ÃÂ¸ÃÂ½ÃÂ¸ÃÂ¼ÃÂ°ÃÂ»Ã‘Å’ÃÂ½Ã‘â€¹ÃÂ¹ percent-encoding ÃÂ´ÃÂ»Ã‘Â query-ÃÂ¿ÃÂ°Ã‘â‚¬ÃÂ°ÃÂ¼ÃÂµÃ‘â€šÃ‘â‚¬ÃÂ¾ÃÂ² (ÃÂ±ÃÂµÃÂ· ÃÂ½ÃÂ¾ÃÂ²Ã‘â€¹Ã‘â€¦ ÃÂºÃ‘â‚¬ÃÂµÃÂ¹Ã‘â€šÃÂ¾ÃÂ²).
pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
