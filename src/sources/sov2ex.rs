//! sov2ex / V2EX: JSON-поиск, контент поста отдаётся сразу (_source.content).

use serde_json::Value;

use super::pacing::Pacing;
use super::{BoxFuture, Collector, RawHit, SourceCtx};
use crate::error::AppError;

/// Пейсинг sov2ex: 1 запрос / 1.5 с, дневной потолок 800.
const INTERVAL: std::time::Duration = std::time::Duration::from_millis(1500);
const DAILY_CAP: u64 = 800;
const PAGE_SIZE: u32 = 20;
/// До 2 страниц на дорк.
const MAX_PAGES: u32 = 2;

static USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct Sov2ex {
    pacing: std::sync::Arc<Pacing>,
}

impl Sov2ex {
    pub fn new() -> Self {
        Self {
            pacing: std::sync::Arc::new(Pacing::new(INTERVAL, DAILY_CAP)),
        }
    }
}

impl Default for Sov2ex {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for Sov2ex {
    fn id(&self) -> &'static str {
        "sov2ex"
    }

    fn run_once<'a>(&'a self, ctx: &'a SourceCtx) -> BoxFuture<'a, Result<Vec<RawHit>, AppError>> {
        Box::pin(async move {
            let mut all: Vec<RawHit> = Vec::new();
            for page in 0..MAX_PAGES {
                self.pacing.acquire().await.map_err(|e| {
                    tracing::warn!("sov2ex: {}", e);
                    e
                })?;
                let from = page * PAGE_SIZE;
                let url = format!(
                    "https://www.sov2ex.com/api/search?q={}&size={PAGE_SIZE}&from={from}",
                    super::csdn::urlencode(&ctx.dork)
                );
                let started = std::time::Instant::now();
                let resp = ctx
                    .http
                    .get(&url)
                    .header("User-Agent", USER_AGENT)
                    .header("Accept", "application/json")
                    .send()
                    .await
                    .map_err(|e| AppError::Internal(anyhow::anyhow!("sov2ex GET: {e}")))?;
                let status = resp.status().as_u16();
                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|e| AppError::Internal(anyhow::anyhow!("sov2ex тело: {e}")))?;
                tracing::info!(
                    "GET {url} {status} {}b (pacing {}ms), {} мс",
                    bytes.len(),
                    self.pacing.interval_ms(),
                    started.elapsed().as_millis()
                );
                if !matches!(status, 200..=299) {
                    return Err(AppError::Internal(anyhow::anyhow!(
                        "sov2ex HTTP {status}: {}",
                        String::from_utf8_lossy(&bytes[..bytes.len().min(1024)])
                    )));
                }
                let text = std::str::from_utf8(&bytes)
                    .map_err(|e| AppError::Internal(anyhow::anyhow!("sov2ex utf8: {e}")))?;
                let body: Value = serde_json::from_str(text)
                    .map_err(|e| AppError::Internal(anyhow::anyhow!("sov2ex json: {e}")))?;
                let hits = parse_sov2ex(&body);
                let count = hits.len();
                all.extend(hits);
                if count < PAGE_SIZE as usize {
                    break; // последняя страница
                }
            }
            Ok(all)
        })
    }
}

/// Разбор ответа sov2ex: hits[]._id → v2ex url, _source.content → text.
pub fn parse_sov2ex(body: &Value) -> Vec<RawHit> {
    let Some(items) = body.get("hits").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|h| {
            // _id приходит строкой; принимаем оба варианта.
            let id = match h.get("_id") {
                Some(Value::String(s)) => s.clone(),
                Some(v) => v.to_string().trim_matches('"').to_string(),
                None => return None,
            };
            if id.is_empty() {
                return None;
            }
            let src = h.get("_source")?;
            let mut hit = RawHit::new(format!("https://www.v2ex.com/t/{id}"));
            hit.title = src.get("title").and_then(Value::as_str).map(String::from);
            // Контент — готовый текст документа, скачивание не нужно.
            hit.text = src
                .get("content")
                .and_then(Value::as_str)
                .filter(|c| !c.is_empty())
                .map(String::from);
            hit.snippet = hit.text.as_ref().map(|t| t.chars().take(300).collect());
            Some(hit)
        })
        .collect()
}
