//! segmentfault: HTML-поиск, ссылки на статьи /a/<id>, максимум 3 → fetch.

use once_cell::sync::Lazy;
use regex::Regex;

use super::pacing::Pacing;
use super::{BoxFuture, Collector, RawHit, SourceCtx};
use crate::error::AppError;

/// Пейсинг segmentfault: 1 запрос / 3 с, дневной потолок 300.
const INTERVAL: std::time::Duration = std::time::Duration::from_secs(3);
const DAILY_CAP: u64 = 300;
/// Максимум статей за прогон.
pub const MAX_ARTICLES: usize = 3;

pub static ARTICLE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"/a/(\d{6,})"#).unwrap());

static USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct SegmentFault {
    pacing: std::sync::Arc<Pacing>,
}

impl SegmentFault {
    pub fn new() -> Self {
        Self {
            pacing: std::sync::Arc::new(Pacing::new(INTERVAL, DAILY_CAP)),
        }
    }
}

impl Default for SegmentFault {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for SegmentFault {
    fn id(&self) -> &'static str {
        "segmentfault"
    }

    fn run_once<'a>(&'a self, ctx: &'a SourceCtx) -> BoxFuture<'a, Result<Vec<RawHit>, AppError>> {
        Box::pin(async move {
            self.pacing.acquire().await.map_err(|e| {
                tracing::warn!("segmentfault: {}", e);
                e
            })?;
            let url = format!(
                "https://segmentfault.com/search?q={}",
                super::csdn::urlencode(&ctx.dork)
            );
            let started = std::time::Instant::now();
            let resp = ctx
                .http
                .get(&url)
                .header("User-Agent", USER_AGENT)
                .header("Accept-Language", "ru-RU,en;q=0.8,zh-CN;q=0.6")
                .send()
                .await
                .map_err(|e| AppError::Internal(anyhow::anyhow!("segmentfault GET: {e}")))?;
            let status = resp.status().as_u16();
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| AppError::Internal(anyhow::anyhow!("segmentfault тело: {e}")))?;
            let len = bytes.len();
            {
                let conn = ctx.db.lock().expect("блокировка БД");
                super::pacing::record_traffic(&conn, len as u64);
            }
            tracing::info!(
                "GET {url} {status} {len}b (pacing {}ms), {} мс",
                self.pacing.interval_ms(),
                started.elapsed().as_millis()
            );
            if !matches!(status, 200..=299) {
                return Err(AppError::Internal(anyhow::anyhow!(
                    "segmentfault HTTP {status}: {}",
                    String::from_utf8_lossy(&bytes[..len.min(1024)])
                )));
            }
            let body = String::from_utf8_lossy(&bytes[..len.min(super::csdn::MAX_BODY)]);
            let ids = extract_article_ids(&body, MAX_ARTICLES);
            if ids.is_empty() {
                tracing::info!(
                    "segmentfault: /a/-ссылок нет, тело(1К): {}",
                    crate::probe::truncate(&body, 1024)
                );
            }
            Ok(ids
                .into_iter()
                .map(|id| RawHit::new(format!("https://segmentfault.com/a/{id}")))
                .collect())
        })
    }
}

/// Уникальные id статей из выдачи (первые `max`).
pub fn extract_article_ids(html: &str, max: usize) -> Vec<String> {
    let mut seen = Vec::new();
    for cap in ARTICLE_RE.captures_iter(html) {
        let id = cap[1].to_string();
        if !seen.contains(&id) {
            seen.push(id);
            if seen.len() >= max {
                break;
            }
        }
    }
    seen
}
