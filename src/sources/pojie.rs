//! 52pojie: Discuz-поиск. Для гостей search.php отвечает 302 → Bing (site:52pojie.cn),
//! поэтому коллектор следует за редиректом и ищет thread-\d+-\d+-\d+\.html в финальном теле.

use once_cell::sync::Lazy;
use regex::Regex;

use super::pacing::Pacing;
use super::{BoxFuture, Collector, RawHit, SourceCtx};
use crate::error::AppError;

/// Пейсинг 52pojie: 1 запрос / 4 с, дневной потолок 400.
const INTERVAL: std::time::Duration = std::time::Duration::from_secs(4);
const DAILY_CAP: u64 = 400;
/// Первые 5 тем с выдачи.
pub const MAX_TOPICS: usize = 5;

pub static THREAD_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"thread-(\d+)-\d+-\d+\.html").unwrap());

static USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct Pojie {
    pacing: std::sync::Arc<Pacing>,
}

impl Pojie {
    pub fn new() -> Self {
        Self {
            pacing: std::sync::Arc::new(Pacing::new(INTERVAL, DAILY_CAP)),
        }
    }
}

impl Default for Pojie {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for Pojie {
    fn id(&self) -> &'static str {
        "pojie"
    }

    fn run_once<'a>(&'a self, ctx: &'a SourceCtx) -> BoxFuture<'a, Result<Vec<RawHit>, AppError>> {
        Box::pin(async move {
            self.pacing.acquire().await.map_err(|e| {
                tracing::warn!("pojie: {}", e);
                e
            })?;
            let url = format!(
                "https://www.52pojie.cn/search.php?mod=forum&srchtxt={}&searchsubmit=yes",
                super::csdn::urlencode(&ctx.dork)
            );
            let started = std::time::Instant::now();
            // reqwest следует за 302 (Bing) по умолчанию — берём финальное тело.
            let resp = ctx
                .http
                .get(&url)
                .header("User-Agent", USER_AGENT)
                .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
                .header("Referer", "https://www.52pojie.cn/forum.php")
                .send()
                .await
                .map_err(|e| AppError::Internal(anyhow::anyhow!("pojie GET: {e}")))?;
            let status = resp.status().as_u16();
            let final_url = resp.url().clone();
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| AppError::Internal(anyhow::anyhow!("pojie тело: {e}")))?;
            let len = bytes.len();
            {
                let conn = ctx.db.lock().expect("блокировка БД");
                super::pacing::record_traffic(&conn, len as u64);
            }
            tracing::info!(
                "GET {url} {status} {len}b final={} (pacing {}ms), {} мс",
                final_url.as_str(),
                self.pacing.interval_ms(),
                started.elapsed().as_millis()
            );
            let body = String::from_utf8_lossy(&bytes[..len.min(super::csdn::MAX_BODY)]);
            let topics = extract_thread_ids(&body, MAX_TOPICS);
            if topics.is_empty() {
                // Не падаем: логируем фрагмент и возвращаем пусто.
                tracing::info!(
                    "pojie: thread-ссылок нет, финал {}, тело(1К): {}",
                    final_url.as_str(),
                    crate::probe::truncate(&body, 1024)
                );
                return Ok(Vec::new());
            }
            Ok(topics
                .into_iter()
                .map(|tid| RawHit::new(format!("https://www.52pojie.cn/thread-{tid}-1-1.html")))
                .collect())
        })
    }
}

/// Уникальные tid из выдачи (первые `max`).
pub fn extract_thread_ids(html: &str, max: usize) -> Vec<u64> {
    let mut seen = std::collections::HashSet::new();
    for cap in THREAD_RE.captures_iter(html) {
        if let Ok(tid) = cap[1].parse::<u64>() {
            if seen.insert(tid) && seen.len() >= max {
                break;
            }
        }
    }
    seen.into_iter().collect()
}
