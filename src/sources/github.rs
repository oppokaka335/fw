//! ÃËœÃ‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº github: ÃÂ¾Ã‘â€žÃÂ¸Ã‘â€ ÃÂ¸ÃÂ°ÃÂ»Ã‘Å’ÃÂ½Ã‘â€¹ÃÂ¹ code search API Ã‘Â Ã‘â€šÃÂ¾ÃÂºÃÂµÃÂ½ÃÂ¾ÃÂ¼ ÃÂ±ÃÂ¾Ã‘ÂÃ‘ÂÃÂ°.
//!
//! ÃÂ¢ÃÂ¾ÃÂºÃÂµÃÂ½ ÃÂ¸ÃÂ· `cfg.github_token` (GITHUB_TOKEN). Ãâ€ºÃÂ¸ÃÂ¼ÃÂ¸Ã‘â€š ÃÂ¿ÃÂ¾ÃÂ¸Ã‘ÂÃÂºÃÂ° ÃÂºÃÂ¾ÃÂ´ÃÂ° Ã¢â‚¬â€ 10/ÃÂ¼ÃÂ¸ÃÂ½,
//! ÃÂ¿ÃÂ¾Ã‘ÂÃ‘â€šÃÂ¾ÃÂ¼Ã‘Æ’ ÃÂ¿ÃÂµÃÂ¹Ã‘ÂÃÂ¸ÃÂ½ÃÂ³ 6.5 Ã‘Â; ÃÂ¿ÃÂµÃ‘â‚¬ÃÂµÃÂ´ ÃÂºÃ‘â‚¬Ã‘Æ’ÃÂ³ÃÂ¾ÃÂ¼ Ã‘â€¡ÃÂ¸Ã‘â€šÃÂ°ÃÂµÃ‘â€šÃ‘ÂÃ‘Â `/rate_limit` ÃÂ¸ ÃÂ¿Ã‘â‚¬ÃÂ¸
//! `resources.code_search.remaining < 5` ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ³ÃÂ¾ÃÂ½ ÃÂ½ÃÂµ ÃÂ½ÃÂ°Ã‘â€¡ÃÂ¸ÃÂ½ÃÂ°ÃÂµÃ‘â€šÃ‘ÂÃ‘Â.
//! ÃÂÃÂ° 403/429 ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº Ã‘ÂÃ‘â€šÃÂ°ÃÂ²ÃÂ¸Ã‘â€šÃ‘ÂÃ‘Â ÃÂ½ÃÂ° ÃÂ¿ÃÂ°Ã‘Æ’ÃÂ·Ã‘Æ’ ÃÂ´ÃÂ¾ `x-ratelimit-reset`.
//! ÃÂ¡Ã‘â€¹Ã‘â‚¬Ã‘Å’Ã‘â€˜ Ã¢â‚¬â€ raw.githubusercontent, Ã‘â€šÃÂµÃÂ»ÃÂ¾ ÃÂ´ÃÂ¾ 1 ÃÅ“Ãâ€˜, Ã‘â€šÃÂ°ÃÂ¹ÃÂ¼ÃÂ°Ã‘Æ’Ã‘â€š 8 Ã‘Â.

use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::pacing::{record_traffic, Pacing};
use super::{pause_source, BoxFuture, Collector, RawHit, SourceCtx};
use crate::error::AppError;

/// ÃÅ¸ÃÂµÃÂ¹Ã‘ÂÃÂ¸ÃÂ½ÃÂ³ ÃÂ¿ÃÂ¾ÃÂ¸Ã‘ÂÃÂºÃÂ¾ÃÂ²: 10/ÃÂ¼ÃÂ¸ÃÂ½ Ã‘Æ’ GitHub Ã¢â‚¬â€ ÃÂ´ÃÂµÃ‘â‚¬ÃÂ¶ÃÂ¸ÃÂ¼ ÃÂ¾ÃÂ´ÃÂ¸ÃÂ½ ÃÂ·ÃÂ°ÃÂ¿Ã‘â‚¬ÃÂ¾Ã‘Â / 6.5 Ã‘Â, ÃÂºÃÂ°ÃÂ¿ 500/Ã‘ÂÃ‘Æ’Ã‘â€šÃÂºÃÂ¸.
const SEARCH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(6500);
const SEARCH_CAP: u64 = 500;
/// ÃÂ¤ÃÂ°ÃÂ¹ÃÂ»Ã‘â€¹: 1 / 1.2 Ã‘Â, ÃÂºÃÂ°ÃÂ¿ 1200/Ã‘ÂÃ‘Æ’Ã‘â€šÃÂºÃÂ¸ (Ã‘ÂÃÂ²ÃÂ¾ÃÂ¹ ÃÂ¿ÃÂµÃÂ¹Ã‘ÂÃÂ¸ÃÂ½ÃÂ³, ÃÂºÃÂ°ÃÂº Ã‘Æ’ ÃÂ¾Ã‘ÂÃ‘â€šÃÂ°ÃÂ»Ã‘Å’ÃÂ½Ã‘â€¹Ã‘â€¦ ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂºÃÂ¾ÃÂ²).
const RAW_INTERVAL: std::time::Duration = std::time::Duration::from_millis(1200);
const RAW_CAP: u64 = 1200;
/// Ãâ€ÃÂ¾ 3 Ã‘ÂÃ‘â€šÃ‘â‚¬ÃÂ°ÃÂ½ÃÂ¸Ã‘â€  ÃÂ²Ã‘â€¹ÃÂ´ÃÂ°Ã‘â€¡ÃÂ¸ ÃÂ½ÃÂ° ÃÂ´ÃÂ¾Ã‘â‚¬ÃÂº.
const MAX_PAGES: u32 = 3;
const PER_PAGE: u32 = 50;
/// Raw-Ã‘â€žÃÂ°ÃÂ¹ÃÂ»: Ã‘â€šÃÂ°ÃÂ¹ÃÂ¼ÃÂ°Ã‘Æ’Ã‘â€š 8 Ã‘Â, Ã‘â€šÃÂµÃÂ»ÃÂ¾ ÃÂ´ÃÂ¾ 1 ÃÅ“Ãâ€˜.
const RAW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);
const RAW_MAX: usize = 1024 * 1024;

/// Ãâ€ÃÂ¾Ã‘â‚¬ÃÂºÃÂ¸ Ã‘Â ÃÂºÃÂ²ÃÂ°ÃÂ»ÃÂ¸Ã‘â€žÃÂ¸ÃÂºÃÂ°Ã‘â€šÃÂ¾Ã‘â‚¬ÃÂ¾ÃÂ¼ filename: Ã‘â€žÃÂ°ÃÂ¹ÃÂ»Ã‘â€¹ ÃÂ¶ÃÂ¸ÃÂ²Ã‘â€¹Ã‘â€¦ ÃÂºÃÂ¾ÃÂ½Ã‘â€žÃÂ¸ÃÂ³ÃÂ¾ÃÂ² Ã‘Â ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ÃÂ°ÃÂ¼ÃÂ¸.
pub const DORKS: [&str; 8] = [
    "\"DEEPSEEK_API_KEY=sk-\"",
    "\"ZHIPU_API_KEY=\" filename:.env",
    "\"DEEPSEEK_API_KEY=\" filename:.env",
    "\"api.z.ai\" filename:.env",
    "\"bigmodel.cn\" filename:.env",
    "sk- filename:.env -filename:.env.example",
    "DEEPSEEK_API_KEY filename:.env.local",
    "ZHIPU_API_KEY filename:.env.local",
];

static DORK_IDX: AtomicUsize = AtomicUsize::new(0);

/// ÃÂ¡ÃÂ»ÃÂµÃÂ´Ã‘Æ’Ã‘Å½Ã‘â€°ÃÂ¸ÃÂ¹ ÃÂ´ÃÂ¾Ã‘â‚¬ÃÂº ÃÂ¿ÃÂ¾ ÃÂºÃ‘â‚¬Ã‘Æ’ÃÂ³Ã‘Æ’ (ÃÂ´ÃÂ»Ã‘Â Ã‘â€ ÃÂ¸ÃÂºÃÂ»ÃÂ° ÃÂ¸ /admin/run ÃÂ±ÃÂµÃÂ· Ã‘â€šÃÂµÃÂ»ÃÂ°).
pub fn next_dork() -> &'static str {
    let i = DORK_IDX.fetch_add(1, Ordering::Relaxed);
    DORKS[i % DORKS.len()]
}

/// Ãâ€”ÃÂ°ÃÂ³ÃÂ¾ÃÂ»ÃÂ¾ÃÂ²ÃÂºÃÂ¸ API GitHub ÃÂ¿ÃÂ¾ Ã‘â€¡ÃÂµÃÂº-ÃÂ»ÃÂ¸Ã‘ÂÃ‘â€šÃ‘Æ’ ÃÂ±ÃÂ¾Ã‘ÂÃ‘ÂÃÂ°.
fn api_headers() -> [(&'static str, String); 2] {
    [
        (
            "Accept",
            "application/vnd.github.text-match+json".to_string(),
        ),
        ("User-Agent", "fw-hunter".to_string()),
    ]
}

/// Item ÃÂ²Ã‘â€¹ÃÂ´ÃÂ°Ã‘â€¡ÃÂ¸ code search.
pub struct SearchItem {
    pub html_url: String,
    pub repo: String,
    pub path: String,
    /// ÃÂ¡ÃÂ½ÃÂ¸ÃÂ¿ÃÂ¿ÃÂµÃ‘â€š ÃÂ¸ÃÂ· text_matches[0].fragment Ã¢â‚¬â€ ÃÂ¾ÃÂ±Ã‘â‚¬ÃÂµÃÂ·ÃÂ°ÃÂ½ÃÂ½Ã‘â€¹ÃÂ¹, Ã‘â€šÃÂ¾ÃÂ»Ã‘Å’ÃÂºÃÂ¾ ÃÂ´ÃÂ»Ã‘Â ÃÂ¶Ã‘Æ’Ã‘â‚¬ÃÂ½ÃÂ°ÃÂ»ÃÂ°/Ã‘ÂÃÂ½ÃÂ¸ÃÂ¿ÃÂ¿ÃÂµÃ‘â€šÃÂ° hit'ÃÂ°.
    pub fragment: Option<String>,
}

/// ÃÂ ÃÂ°ÃÂ·ÃÂ±ÃÂ¾Ã‘â‚¬ JSON ÃÂ²Ã‘â€¹ÃÂ´ÃÂ°Ã‘â€¡ÃÂ¸: item ÃÂ±ÃÂµÃÂ· html_url ÃÂ¾Ã‘â€šÃÂ±Ã‘â‚¬ÃÂ°Ã‘ÂÃ‘â€¹ÃÂ²ÃÂ°ÃÂµÃ‘â€šÃ‘ÂÃ‘Â.
pub fn parse_items(v: &Value) -> Vec<SearchItem> {
    let Some(items) = v.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|it| {
            let html_url = it.get("html_url")?.as_str()?.to_string();
            if html_url.is_empty() {
                return None;
            }
            // ÃÅ¸ÃÂ¾ÃÂ»ÃÂ½ÃÂ¾ÃÂµ ÃÂ¸ÃÂ¼Ã‘Â Ã‘â‚¬ÃÂµÃÂ¿ÃÂ¾ÃÂ·ÃÂ¸Ã‘â€šÃÂ¾Ã‘â‚¬ÃÂ¸Ã‘Â ÃÂ»ÃÂµÃÂ¶ÃÂ¸Ã‘â€š ÃÂ² repository.full_name ÃÂ¸ÃÂ»ÃÂ¸ ÃÂ²ÃÂ½Ã‘Æ’Ã‘â€šÃ‘â‚¬ÃÂ¸ html_url.
            let repo = it
                .pointer("/repository/full_name")
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| {
                    it.get("repository")
                        .and_then(|r| r.as_str())
                        .map(String::from)
                })
                .unwrap_or_default();
            let path = it
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let fragment = it
                .pointer("/text_matches/0/fragment")
                .and_then(Value::as_str)
                .map(String::from);
            Some(SearchItem {
                html_url,
                repo,
                path,
                fragment,
            })
        })
        .collect()
}

/// html_url ÃÂ²ÃÂ¸ÃÂ´ÃÂ° https://github.com/<repo>/blob/<ref>/<path> Ã¢â€ â€™ raw-url.
pub fn raw_from_html(html_url: &str) -> Option<String> {
    crate::sources::grepapp::convert_blob_url(html_url)
}

pub struct Github {
    search_pacing: std::sync::Arc<Pacing>,
    raw_pacing: std::sync::Arc<Pacing>,
}

impl Github {
    pub fn new() -> Self {
        Self {
            search_pacing: std::sync::Arc::new(Pacing::new(SEARCH_INTERVAL, SEARCH_CAP)),
            raw_pacing: std::sync::Arc::new(Pacing::new(RAW_INTERVAL, RAW_CAP)),
        }
    }

    fn client(&self) -> Result<reqwest::Client, AppError> {
        reqwest::Client::builder()
            .timeout(RAW_TIMEOUT)
            .build()
            .map_err(|e| AppError::Internal(e.into()))
    }

    /// ÐžÐ´Ð¸Ð½ Ð·Ð°Ð¿Ñ€Ð¾Ñ ÑÑ‚Ñ€Ð°Ð½Ð¸Ñ†Ñ‹ Ð²Ñ‹Ð´Ð°Ñ‡Ð¸ code search. Ð’Ð¾Ð·Ð²Ñ€Ð°Ñ‰Ð°ÐµÑ‚ Ñ€Ð°ÑÐ¿Ð°Ñ€ÑÐµÐ½Ð½Ñ‹Ð¹ JSON.
    async fn search_page(
        &self,
        ctx: &SourceCtx,
        client: &reqwest::Client,
        auth: &str,
        q_enc: &str,
        page: u32,
    ) -> Result<Value, AppError> {
        self.search_pacing.acquire().await.map_err(|e| {
            tracing::warn!("github: {}", e);
            e
        })?;
        let url =
            format!("https://api.github.com/search/code?q={q_enc}&per_page={PER_PAGE}&page={page}");
        let mut req = client.get(&url).header("Authorization", auth);
        for (k, v) in api_headers() {
            req = req.header(k, v);
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => return Err(AppError::Internal(anyhow::anyhow!("search GET: {e}"))),
        };
        let status = resp.status().as_u16();

        // 403/429: Ð¿Ð°ÑƒÐ·Ð° Ð¸ÑÑ‚Ð¾Ñ‡Ð½Ð¸ÐºÐ° Ð´Ð¾ x-ratelimit-reset.
        if matches!(status, 403 | 429) {
            let reset_hdr = resp
                .headers()
                .get("x-ratelimit-reset")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<i64>().ok());
            let until_ms = reset_hdr
                .map(|s| s.saturating_mul(1000))
                .unwrap_or_else(|| crate::time::now_ms() as i64 + 600_000);
            let msg = format!("GitHub HTTP {status}, reset={}", reset_hdr.unwrap_or(0));
            pause_source(&ctx.db, "github", &msg, until_ms);
            crate::journal::event(
                "github_ratelimit",
                &[
                    ("reset", reset_hdr.unwrap_or(0).to_string()),
                    ("until_ms", until_ms.to_string()),
                ],
            );
            return Err(AppError::Budget(msg));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("search Ñ‚ÐµÐ»Ð¾: {e}")))?;
        {
            let conn = ctx.db.lock().expect("Ð±Ð»Ð¾ÐºÐ¸Ñ€Ð¾Ð²ÐºÐ° Ð‘Ð”");
            record_traffic(&conn, bytes.len() as u64);
        }
        if !matches!(status, 200..=299) {
            return Err(AppError::Internal(anyhow::anyhow!(
                "github search HTTP {status}: {}",
                String::from_utf8_lossy(&bytes[..bytes.len().min(1024)])
            )));
        }
        serde_json::from_slice(&bytes)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("github json: {e}")))
    }

    async fn fetch_raw(
        &self,
        ctx: &SourceCtx,
        client: &reqwest::Client,
        item: &SearchItem,
        dropped: &mut u32,
    ) -> Option<RawHit> {
        self.raw_pacing
            .acquire()
            .await
            .map_err(|e| {
                tracing::warn!("github raw: {}", e);
                e
            })
            .ok()?;
        let Some(raw_url) = raw_from_html(&item.html_url) else {
            tracing::warn!("github: ÃÂ½ÃÂµÃ‘â€š raw ÃÂ´ÃÂ»Ã‘Â {}", item.html_url);
            return None;
        };
        let mut req = client.get(&raw_url);
        for (k, v) in api_headers() {
            req = req.header(k, v);
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("github raw {raw_url}: {e}");
                return None;
            }
        };
        let status = resp.status().as_u16();
        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("github raw Ã‘â€šÃÂµÃÂ»ÃÂ¾ {raw_url}: {e}");
                return None;
            }
        };
        {
            let conn = ctx
                .db
                .lock()
                .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
            record_traffic(&conn, bytes.len() as u64);
        }
        if !matches!(status, 200..=299) || bytes.is_empty() {
            tracing::info!("github raw {status} {raw_url} {}b", bytes.len());
            return None;
        }
        let body = if bytes.len() > RAW_MAX {
            &bytes[..RAW_MAX]
        } else {
            &bytes[..]
        };
        let text = String::from_utf8_lossy(body).into_owned();
        if text.trim().is_empty() {
            return None;
        }
        // ÐŸÑ€ÐµÐ´Ñ„Ð¸Ð»ÑŒÑ‚Ñ€ A8 (Ð´Ð¾ Ð·Ð°Ð¿Ð¸ÑÐ¸ hit'Ð°): Ñ‚ÐµÐ»Ð¾ ÐºÐ¾Ñ€Ð¾Ñ‡Ðµ 40 Ð±Ð°Ð¹Ñ‚ Ð¸Ð»Ð¸ Ð±ÐµÐ· Ñ„Ð¾Ñ€Ð¼Ñ‹
        // ÐºÐ»ÑŽÑ‡Ð° â€” Ð¼ÑƒÑÐ¾Ñ€ (ÑˆÐ°Ð±Ð»Ð¾Ð½Ñ‹ .env), Ð² Ð‘Ð” Ð½Ðµ Ð¿Ð¸ÑˆÐµÐ¼, ÑÑ‡Ð¸Ñ‚Ð°ÐµÐ¼ dropped.
        if !crate::extract::patterns::has_key_shape(&text) {
            *dropped += 1;
            tracing::info!(
                "github raw dropped: {}b Ð±ÐµÐ· Ñ„Ð¾Ñ€Ð¼Ñ‹ ÐºÐ»ÑŽÑ‡Ð° {}",
                text.len(),
                item.html_url
            );
            return None;
        }
        Some(RawHit {
            url: item.html_url.clone(),
            title: Some(format!("{}/{}", item.repo, item.path)),
            snippet: item
                .fragment
                .as_ref()
                .map(|f| f.chars().take(300).collect()),
            text: Some(text),
        })
    }
}

impl Default for Github {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for Github {
    fn id(&self) -> &'static str {
        "github"
    }

    fn run_once<'a>(&'a self, ctx: &'a SourceCtx) -> BoxFuture<'a, Result<Vec<RawHit>, AppError>> {
        Box::pin(async move { self.collect(ctx).await })
    }
}

impl Github {
    async fn collect(&self, ctx: &SourceCtx) -> Result<Vec<RawHit>, AppError> {
        // ÃÂÃÂµÃ‘â€š Ã‘â€šÃÂ¾ÃÂºÃÂµÃÂ½ÃÂ° Ã¢â‚¬â€ ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº ÃÂ² ÃÂ¿ÃÂ°Ã‘Æ’ÃÂ·Ã‘Æ’, ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ³ÃÂ¾ÃÂ½ ÃÂ½ÃÂµ ÃÂ¿ÃÂ°ÃÂ´ÃÂ°ÃÂµÃ‘â€š.
        if ctx.github_token.trim().is_empty() {
            pause_source(
                &ctx.db,
                "github",
                "ÃÂ½ÃÂµÃ‘â€š GITHUB_TOKEN",
                crate::time::now_ms() as i64 + 3_600_000,
            );
            crate::journal::event(
                "ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº_ÃÂ¿ÃÂ°Ã‘Æ’ÃÂ·ÃÂ°",
                &[
                    ("source", "github".into()),
                    ("reason", "ÃÂ½ÃÂµÃ‘â€š GITHUB_TOKEN".into()),
                ],
            );
            return Ok(Vec::new());
        }
        let token = ctx.github_token.trim().to_string();
        let client = self.client()?;
        let auth = format!("Bearer {token}");

        // ÃÅ¸ÃÂµÃ‘â‚¬ÃÂµÃÂ´ ÃÂºÃ‘â‚¬Ã‘Æ’ÃÂ³ÃÂ¾ÃÂ¼: ÃÂ¾Ã‘ÂÃ‘â€šÃÂ°Ã‘â€šÃÂ¾ÃÂº ÃÂ»ÃÂ¸ÃÂ¼ÃÂ¸Ã‘â€šÃÂ° code_search.
        let rate_url = "https://api.github.com/rate_limit";
        let mut req = client.get(rate_url).header("Authorization", &auth);
        for (k, v) in api_headers() {
            req = req.header(k, v);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("rate_limit GET: {e}")))?;
        let body_bytes = resp.bytes().await.map_err(|e| {
            AppError::Internal(anyhow::anyhow!("rate_limit Ã‘â€šÃÂµÃÂ»ÃÂ¾: {e}"))
        })?;
        let body: Value = serde_json::from_slice(&body_bytes)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("rate_limit json: {e}")))?;
        let remaining = body
            .pointer("/resources/code_search/remaining")
            .and_then(Value::as_i64)
            .unwrap_or(-1);
        let limit = body
            .pointer("/resources/code_search/limit")
            .and_then(Value::as_i64)
            .unwrap_or(-1);
        tracing::info!("github rate_limit: remaining={remaining} limit={limit}");
        crate::journal::event(
            "github_rate_limit",
            &[
                ("remaining", remaining.to_string()),
                ("limit", limit.to_string()),
            ],
        );
        if (0..5).contains(&remaining) {
            return Err(AppError::Budget(format!(
                "github code_search remaining={remaining} (<5), ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ³ÃÂ¾ÃÂ½ ÃÂ¾Ã‘â€šÃÂ¼ÃÂµÃÂ½Ã‘â€˜ÃÂ½"
            )));
        }

        let dork = ctx.dork.clone();
        let mut q_enc = super::csdn::urlencode(&dork);
        let mut out: Vec<RawHit> = Vec::new();
        let mut searches = 0u32;
        let mut items_seen = 0u32;
        let mut dropped = 0u32;
        // A8: pushed: legacy code search silently returns an empty result set
        // (verified live: same query without pushed gives 494 results, with it - 0).
        // One-shot fallback: page 1 empty and dork has pushed: -> one retry
        // without the qualifier.
        let mut fallback_done = false;

        let mut page = 1u32;
        while page <= MAX_PAGES {
            let v = self.search_page(ctx, &client, &auth, &q_enc, page).await?;
            searches += 1;
            let items = parse_items(&v);
            if items.is_empty() && page == 1 && !fallback_done && dork.contains("pushed:") {
                let q_plain = dork
                    .split_whitespace()
                    .filter(|t| !t.starts_with("pushed:"))
                    .collect::<Vec<_>>()
                    .join(" ");
                crate::journal::event(
                    "github_pushed_fallback",
                    &[("dork", dork.clone()), ("without_pushed", q_plain.clone())],
                );
                tracing::info!("github pushed empty, retry without pushed: {q_plain:?}");
                q_enc = super::csdn::urlencode(&q_plain);
                fallback_done = true;
                continue; // same page=1, now without pushed:
            }
            items_seen += items.len() as u32;
            if items.is_empty() {
                // A8: zero results is not an error - log and stop paging.
                crate::journal::event(
                    "github_empty",
                    &[("dork", dork.clone()), ("page", page.to_string())],
                );
                break;
            }
            for item in &items {
                if let Some(hit) = self.fetch_raw(ctx, &client, item, &mut dropped).await {
                    out.push(hit);
                }
            }
            if items.len() < PER_PAGE as usize {
                break;
            }
            page += 1;
        }
        crate::journal::event(
            "github_ÃÂ¸Ã‘â€šÃÂ¾ÃÂ³",
            &[
                ("dork", dork),
                ("searches", searches.to_string()),
                ("items", items_seen.to_string()),
                ("files", out.len().to_string()),
                ("dropped", dropped.to_string()),
            ],
        );
        Ok(out)
    }
}
