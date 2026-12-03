//! Ограниченный GET страницы: браузерный UA, таймаут 6 с, тело до 2 МБ,
//! HTML → текст (снятие тегов и entities) ДО извлечения.
//! Пейсинг отдельный от источников: 1 запрос / 1.5 с.

use std::sync::Arc;
use std::time::Duration;

use once_cell::sync::Lazy;
use regex::Regex;

use crate::error::AppError;
use crate::sources::pacing::{record_traffic, Pacing};
use crate::sources::Db;

/// Тело ответа обрезать до 2 МБ.
pub const MAX_BODY: usize = 2 * 1024 * 1024;
/// Пейсинг скачивания страниц: 1 запрос / 1.5 с, дневной потолок как у источника.
const INTERVAL: Duration = Duration::from_millis(1500);
const DAILY_CAP: u64 = 800;
const TIMEOUT: Duration = Duration::from_secs(6);

/// Реалистичный браузерный User-Agent (Windows Chrome), тот же, что у CSDN.
pub static USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

static SCRIPT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<script\b.*?</script>").unwrap());
static STYLE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<style\b.*?</style>").unwrap());
static TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]*>").unwrap());
static SPACES_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[ \t]{2,}").unwrap());

/// Снять HTML-теги и декодировать entities. Теги удаляются без замены,
/// чтобы ключи, разорванные подсветкой синтаксиса, склеивались обратно.
pub fn html_to_text(html: &str) -> String {
    let no_blocks = SCRIPT_RE.replace_all(html, "");
    let no_blocks = STYLE_RE.replace_all(&no_blocks, "");
    let no_tags = TAG_RE.replace_all(&no_blocks, "");
    let decoded = decode_entities(&no_tags);
    SPACES_RE.replace_all(&decoded, " ").into_owned()
}

fn decode_entities(s: &str) -> String {
    // Частые entities; числовые — минимально необходимое.
    s.replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

/// Загрузчик страниц со своим пейсингом.
pub struct Fetcher {
    pacing: Arc<Pacing>,
}

impl Fetcher {
    pub fn new() -> Self {
        Self {
            pacing: Arc::new(Pacing::new(INTERVAL, DAILY_CAP)),
        }
    }

    /// GET страницы → очищенный текст. Учёт трафика в `traffic`.
    pub async fn get_text(&self, db: &Db, url: &str) -> Result<String, AppError> {
        self.pacing.acquire().await.map_err(|e| {
            tracing::warn!("fetch: {}", e);
            e
        })?;

        let started = std::time::Instant::now();
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| AppError::Internal(e.into()))?;
        let mut req = client
            .get(url)
            .header("User-Agent", USER_AGENT)
            .header(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            // WAF CSDN отдаёт 521 без Accept-Language/Referer — полный набор
            // браузерных заголовков обязателен.
            .header("Accept-Language", "ru-RU,ru;q=0.9,en;q=0.8")
            .header("Sec-Fetch-Dest", "document")
            .header("Sec-Fetch-Mode", "navigate")
            .header("Sec-Fetch-Site", "cross-site");
        if url.contains("blog.csdn.net") {
            req = req.header("Referer", "https://so.csdn.net/");
        }
        let resp = req
            .send()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("GET {url}: {e}")))?;
        let status = resp.status().as_u16();
        // Accept-Encoding управляет reqwest (gzip/brotli включены фичами клиента),
        // декодирование прозрачное — как у клиента из SourceCtx.
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("GET {url}: чтение тела: {e}")))?;
        let len = bytes.len();

        {
            let conn = db.lock().expect("блокировка БД");
            record_traffic(&conn, len as u64);
        }

        if !matches!(status, 200..=299) {
            let head = String::from_utf8_lossy(&bytes[..len.min(1024)]).into_owned();
            return Err(AppError::Internal(anyhow::anyhow!(
                "GET {url}: HTTP {status}, тело(1К): {head}"
            )));
        }
        let body = if len > MAX_BODY {
            &bytes[..MAX_BODY]
        } else {
            &bytes[..]
        };
        let text = html_to_text(&String::from_utf8_lossy(body));
        tracing::info!(
            "GET {url} {status} {len}b → {} символов текста, {} мс",
            text.len(),
            started.elapsed().as_millis()
        );
        Ok(text)
    }
}

impl Default for Fetcher {
    fn default() -> Self {
        Self::new()
    }
}
