//! ÃËœÃ‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº grep.app: ÃÂ¸ÃÂ½ÃÂ´ÃÂµÃÂºÃ‘Â GitHub Ã‘â€¡ÃÂµÃ‘â‚¬ÃÂµÃÂ· headless Chrome.
//!
//! grep.app ÃÂ¾Ã‘â€šÃÂ´ÃÂ°Ã‘â€˜Ã‘â€š API-JSON Ã‘â€šÃÂ¾ÃÂ»Ã‘Å’ÃÂºÃÂ¾ ÃÂ±Ã‘â‚¬ÃÂ°Ã‘Æ’ÃÂ·ÃÂµÃ‘â‚¬ÃÂ½ÃÂ¾ÃÂ¼Ã‘Æ’ Ã‘ÂÃ‘â€šÃÂµÃÂºÃ‘Æ’ (reqwest Ã¢â€ â€™ 429, chrome Ã¢â€ â€™ 200).
//! ÃÂ ÃÂµÃÂ¶ÃÂ¸ÃÂ¼Ã‘â€¹: regexp (Ã‘ÂÃÂºÃ‘â‚¬Ã‘â€¹Ã‘â€šÃ‘â€¹ÃÂµ ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ÃÂ¸ ÃÂ¿Ã‘â‚¬Ã‘ÂÃÂ¼ÃÂ¾ ÃÂ² Ã‘ÂÃÂ½ÃÂ¸ÃÂ¿ÃÂ¿ÃÂµÃ‘â€šÃÂ°Ã‘â€¦) ÃÂ¸ ÃÂ¾ÃÂ±Ã‘â€¹Ã‘â€¡ÃÂ½Ã‘â€¹ÃÂµ ÃÂ·ÃÂ°ÃÂ¿Ã‘â‚¬ÃÂ¾Ã‘ÂÃ‘â€¹
//! (Ã‘ÂÃÂ¾ÃÂ²ÃÂ¿ÃÂ°ÃÂ´ÃÂµÃÂ½ÃÂ¸Ã‘Â ÃÂ² Ã‘ÂÃÂ¾ÃÂ´ÃÂµÃ‘â‚¬ÃÂ¶ÃÂ¸ÃÂ¼ÃÂ¾ÃÂ¼ Ã‘â€žÃÂ°ÃÂ¹ÃÂ»ÃÂ¾ÃÂ² Ã¢â‚¬â€ ÃÂºÃÂ°Ã‘â€¡ÃÂ°ÃÂµÃÂ¼ raw.githubusercontent).

use once_cell::sync::Lazy;
use regex::Regex;

use super::pacing::{record_traffic, Pacing};
use super::{BoxFuture, Collector, RawHit, SourceCtx};
use crate::browser;
use crate::error::AppError;
use crate::extract::patterns::find_keys;

/// ÃÅ¸ÃÂµÃÂ¹Ã‘ÂÃÂ¸ÃÂ½ÃÂ³ ÃÂ²Ã‘â€¹ÃÂ´ÃÂ°Ã‘â€¡ÃÂ¸: 1 ÃÂ·ÃÂ°ÃÂ¿Ã‘â‚¬ÃÂ¾Ã‘Â / 5 Ã‘Â, ÃÂ¿ÃÂ¾Ã‘â€šÃÂ¾ÃÂ»ÃÂ¾ÃÂº 300/Ã‘ÂÃ‘Æ’Ã‘â€šÃÂºÃÂ¸.
const SEARCH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);
const SEARCH_CAP: u64 = 300;
/// ÃÅ¸ÃÂµÃÂ¹Ã‘ÂÃÂ¸ÃÂ½ÃÂ³ raw-Ã‘â€žÃÂ°ÃÂ¹ÃÂ»ÃÂ¾ÃÂ²: 1 / 1.2 Ã‘Â, ÃÂ¿ÃÂ¾Ã‘â€šÃÂ¾ÃÂ»ÃÂ¾ÃÂº 600/Ã‘ÂÃ‘Æ’Ã‘â€šÃÂºÃÂ¸.
const RAW_INTERVAL: std::time::Duration = std::time::Duration::from_millis(1200);
const RAW_CAP: u64 = 600;
/// ÃÂ¡Ã‘â€šÃ‘â‚¬ÃÂ°ÃÂ½ÃÂ¸Ã‘â€ Ã‘â€¹ ÃÂ¿ÃÂ°ÃÂ³ÃÂ¸ÃÂ½ÃÂ°Ã‘â€ ÃÂ¸ÃÂ¸ 1..3, Ã‘ÂÃ‘â€šÃÂ¾ÃÂ¿ ÃÂ½ÃÂ° ÃÂ¿Ã‘Æ’Ã‘ÂÃ‘â€šÃÂ¾ÃÂ¹.
const MAX_PAGES: u32 = 3;
/// Raw-Ã‘â€žÃÂ°ÃÂ¹ÃÂ»: Ã‘â€šÃÂ°ÃÂ¹ÃÂ¼ÃÂ°Ã‘Æ’Ã‘â€š 8 Ã‘Â, Ã‘â€šÃÂµÃÂ»ÃÂ¾ ÃÂ´ÃÂ¾ 1 ÃÅ“Ãâ€˜.
const RAW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);
const RAW_MAX: usize = 1024 * 1024;

/// JSON ÃÂ¾Ã‘â€šÃÂ²ÃÂµÃ‘â€šÃÂ° ÃÂ»ÃÂµÃÂ¶ÃÂ¸Ã‘â€š ÃÂ²ÃÂ½Ã‘Æ’Ã‘â€šÃ‘â‚¬ÃÂ¸ <pre>Ã¢â‚¬Â¦</pre> DOM-ÃÂ´ÃÂ°ÃÂ¼ÃÂ¿ÃÂ°.
static PRE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)<pre>(.*?)</pre>").unwrap());
/// ÃÂ¡Ã‘ÂÃ‘â€¹ÃÂ»ÃÂºÃÂ¸ ÃÂ½ÃÂ° blob ÃÂ¸ÃÂ· ÃÂ»Ã‘Å½ÃÂ±ÃÂ¾ÃÂ³ÃÂ¾ HTML/DOM (ÃÂ½ÃÂ° ÃÂ±Ã‘Æ’ÃÂ´Ã‘Æ’Ã‘â€°ÃÂµÃÂµ; API-Ã‘â‚¬ÃÂµÃÂ¶ÃÂ¸ÃÂ¼ ÃÂ´ÃÂ°Ã‘â€˜Ã‘â€š repo/branch/path).
pub static BLOB_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"github\.com/([\w.\-]+)/([\w.\-]+)/blob/([^/\s"<>]+)((?:/[^\s"<>]*)?)"#).unwrap()
});

static TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]*>").unwrap());

fn unescape_html(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

fn strip_tags(s: &str) -> String {
    strip_tags_pub(s)
}

/// ÃÅ¸Ã‘Æ’ÃÂ±ÃÂ»ÃÂ¸Ã‘â€¡ÃÂ½ÃÂ°Ã‘Â ÃÂ¾ÃÂ±Ã‘â€˜Ã‘â‚¬Ã‘â€šÃÂºÃÂ° ÃÂ´ÃÂ»Ã‘Â Ã‘â€šÃÂµÃ‘ÂÃ‘â€šÃÂ¾ÃÂ²: Ã‘ÂÃÂ½Ã‘ÂÃ‘â€šÃ‘Å’ Ã‘â€šÃÂµÃÂ³ÃÂ¸ ÃÂ¸ Ã‘ÂÃÂºÃÂ»ÃÂµÃÂ¸Ã‘â€šÃ‘Å’ Ã‘ÂÃ‘â€šÃ‘â‚¬ÃÂ¾ÃÂºÃÂ¸.
pub fn strip_tags_pub(s: &str) -> String {
    let t = TAG_RE.replace_all(s, "");
    let mut out = String::with_capacity(t.len());
    for line in t.lines() {
        out.push_str(line.trim());
    }
    out
}

/// ÃÂ ÃÂµÃÂ¶ÃÂ¸ÃÂ¼ Ã‘â‚¬ÃÂ°ÃÂ±ÃÂ¾Ã‘â€šÃ‘â€¹: ÃÂ·ÃÂ°ÃÂ¿Ã‘â‚¬ÃÂ¾Ã‘Â + regexp? ÃÅ¡Ã‘â‚¬Ã‘Æ’Ã‘â€šÃÂ¸Ã‘â€šÃ‘ÂÃ‘Â ÃÂ¿ÃÂ¾ ÃÂºÃ‘â‚¬Ã‘Æ’ÃÂ³Ã‘Æ’.
pub struct GrepMode {
    pub query: &'static str,
    pub regexp: bool,
}

pub const MODES: [GrepMode; 6] = [
    GrepMode {
        query: r"sk-[0-9a-f]{32}",
        regexp: true,
    },
    GrepMode {
        query: r"[0-9a-f]{32}\.",
        regexp: true,
    },
    GrepMode {
        query: "DEEPSEEK_API_KEY=sk-",
        regexp: false,
    },
    GrepMode {
        query: "ZHIPU_API_KEY=",
        regexp: false,
    },
    GrepMode {
        query: "bigmodel.cn",
        regexp: false,
    },
    GrepMode {
        query: "open.bigmodel.cn",
        regexp: false,
    },
];

/// ÃÂ¥ÃÂ¸Ã‘â€š ÃÂ²Ã‘â€¹ÃÂ´ÃÂ°Ã‘â€¡ÃÂ¸ grep.app: repo/branch/path + snippet.
pub struct ApiHit {
    pub repo: String,
    pub branch: String,
    pub path: String,
    /// HTML-Ã‘ÂÃÂ½ÃÂ¸ÃÂ¿ÃÂ¿ÃÂµÃ‘â€š Ã‘Â <mark>-ÃÂ¿ÃÂ¾ÃÂ´Ã‘ÂÃÂ²ÃÂµÃ‘â€šÃÂºÃÂ¾ÃÂ¹ Ã‘ÂÃÂ¾ÃÂ²ÃÂ¿ÃÂ°ÃÂ´ÃÂµÃÂ½ÃÂ¸Ã‘Â.
    pub snippet: String,
}

/// ÃÂ ÃÂ°ÃÂ·ÃÂ±ÃÂ¾Ã‘â‚¬ JSON-ÃÂ¾Ã‘â€šÃÂ²ÃÂµÃ‘â€šÃÂ° API (ÃÂ¸ÃÂ· <pre> DOM-ÃÂ´ÃÂ°ÃÂ¼ÃÂ¿ÃÂ° ÃÂ¸ÃÂ»ÃÂ¸ Ã‘â€¡ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾ÃÂ³ÃÂ¾ Ã‘â€šÃÂµÃÂ»ÃÂ°).
pub fn parse_api_body(page_dom: &str) -> Result<(Vec<ApiHit>, bool), anyhow::Error> {
    let json_str = match PRE_RE.captures(page_dom) {
        Some(c) => c[1].to_string(),
        None => page_dom.to_string(), // Ã‘â€¡ÃÂ¸Ã‘ÂÃ‘â€šÃ‘â€¹ÃÂ¹ JSON ÃÂ±ÃÂµÃÂ· ÃÂ¾ÃÂ±Ã‘â€˜Ã‘â‚¬Ã‘â€šÃÂºÃÂ¸
    };
    let unescaped = unescape_html(&json_str);
    let v: serde_json::Value = serde_json::from_str(unescaped.trim())?;
    let mut hits = Vec::new();
    if let Some(arr) = v
        .pointer("/hits/hits")
        .and_then(serde_json::Value::as_array)
    {
        for h in arr {
            let repo = h
                .get("repo")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let branch = h
                .get("branch")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("main");
            let path = h
                .get("path")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if repo.is_empty() || path.is_empty() {
                continue;
            }
            let snippet = h
                .pointer("/content/snippet")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            hits.push(ApiHit {
                repo: repo.into(),
                branch: branch.into(),
                path: path.into(),
                snippet,
            });
        }
    }
    // ÃÅ¸Ã‘Æ’Ã‘ÂÃ‘â€šÃÂ°Ã‘Â ÃÂ²Ã‘â€¹ÃÂ´ÃÂ°Ã‘â€¡ÃÂ° Ã¢â‚¬â€ ÃÂºÃÂ¾ÃÂ½ÃÂµÃ‘â€  ÃÂ¿ÃÂ°ÃÂ³ÃÂ¸ÃÂ½ÃÂ°Ã‘â€ ÃÂ¸ÃÂ¸.
    let empty = hits.is_empty();
    Ok((hits, empty))
}

/// blob-url Ã¢â€ â€™ raw-url Ã‘â€šÃÂ¾ÃÂ³ÃÂ¾ ÃÂ¶ÃÂµ Ã‘â€žÃÂ°ÃÂ¹ÃÂ»ÃÂ°.
pub fn blob_to_raw_url(repo: &str, branch: &str, path: &str) -> String {
    format!("https://raw.githubusercontent.com/{repo}/{branch}/{path}")
}

/// blob-url Ã¢â€ â€™ raw-url ÃÂ¿ÃÂ¾ Ã‘ÂÃ‘ÂÃ‘â€¹ÃÂ»ÃÂºÃÂµ Ã‘â€ ÃÂµÃÂ»ÃÂ¸ÃÂºÃÂ¾ÃÂ¼ (ÃÂ´ÃÂ»Ã‘Â Ã‘â€šÃÂµÃ‘ÂÃ‘â€šÃÂ¾ÃÂ²).
pub fn convert_blob_url(blob: &str) -> Option<String> {
    let c = BLOB_RE.captures(blob)?;
    Some(blob_to_raw_url(
        &c[1],
        &c[2],
        &format!("{}{}", &c[3], &c[4]),
    ))
}

pub struct Grepapp {
    search_pacing: std::sync::Arc<Pacing>,
    raw_pacing: std::sync::Arc<Pacing>,
}

impl Grepapp {
    pub fn new() -> Self {
        Self {
            search_pacing: std::sync::Arc::new(Pacing::new(SEARCH_INTERVAL, SEARCH_CAP)),
            raw_pacing: std::sync::Arc::new(Pacing::new(RAW_INTERVAL, RAW_CAP)),
        }
    }
}

impl Default for Grepapp {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for Grepapp {
    fn id(&self) -> &'static str {
        "grepapp"
    }

    fn run_once<'a>(&'a self, ctx: &'a SourceCtx) -> BoxFuture<'a, Result<Vec<RawHit>, AppError>> {
        Box::pin(async move { self.collect(ctx).await })
    }
}

impl Grepapp {
    async fn collect(&self, ctx: &SourceCtx) -> Result<Vec<RawHit>, AppError> {
        // Ãâ€ÃÂ¾Ã‘â‚¬ÃÂº ÃÂ¸ÃÂ³ÃÂ½ÃÂ¾Ã‘â‚¬ÃÂ¸Ã‘â‚¬Ã‘Æ’ÃÂµÃÂ¼ Ã¢â‚¬â€ Ã‘â‚¬ÃÂµÃÂ¶ÃÂ¸ÃÂ¼ ÃÂºÃ‘â‚¬Ã‘Æ’Ã‘â€šÃÂ¸ÃÂ¼ Ã‘ÂÃÂ°ÃÂ¼ÃÂ¸ ÃÂ¿ÃÂ¾ ÃÂºÃ‘â‚¬Ã‘Æ’ÃÂ³Ã‘Æ’ (Ã‘â‚¬ÃÂ¾Ã‘â€šÃÂ°Ã‘â€ ÃÂ¸Ã‘Â ÃÂ² caller).
        let mode_idx = crate::web::next_grep_mode();
        let mode = &MODES[mode_idx % MODES.len()];
        tracing::info!(
            "grepapp: Ã‘â‚¬ÃÂµÃÂ¶ÃÂ¸ÃÂ¼ {:?} regexp={}",
            mode.query,
            mode.regexp
        );

        let mut out: Vec<RawHit> = Vec::new();
        let mut seen_files: std::collections::HashSet<String> = std::collections::HashSet::new();

        for page in 1..=MAX_PAGES {
            self.search_pacing.acquire().await.map_err(|e| {
                tracing::warn!("grepapp: {}", e);
                e
            })?;
            let url = format!(
                "https://grep.app/api/search?q={}&page={page}{}",
                super::csdn::urlencode(mode.query),
                if mode.regexp { "&regexp=true" } else { "" }
            );
            let page_dom = browser::dump_dom(&url)
                .await
                .map_err(|e| AppError::Internal(anyhow::anyhow!("{e:#}")))?;
            {
                let conn = ctx
                    .db
                    .lock()
                    .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
                record_traffic(&conn, page_dom.bytes);
            }

            let (hits, empty_page) = parse_api_body(&page_dom.html)
                .map_err(|e| AppError::Internal(anyhow::anyhow!("grepapp json: {e}")))?;
            tracing::info!(
                "grepapp Ã‘ÂÃ‘â€šÃ‘â‚¬ÃÂ°ÃÂ½ÃÂ¸Ã‘â€ ÃÂ° {page}: {} Ã‘â€žÃÂ°ÃÂ¹ÃÂ»ÃÂ¾ÃÂ², ÃÂ¿Ã‘Æ’Ã‘ÂÃ‘â€šÃÂ¾={empty_page}",
                hits.len()
            );

            for h in &hits {
                // 1) ÃÂ¡ÃÂ¾ÃÂ²ÃÂ¿ÃÂ°ÃÂ´ÃÂµÃÂ½ÃÂ¸Ã‘Â ÃÂ¿Ã‘â‚¬Ã‘ÂÃÂ¼ÃÂ¾ ÃÂ² Ã‘ÂÃÂ½ÃÂ¸ÃÂ¿ÃÂ¿ÃÂµÃ‘â€šÃÂµ (ÃÂ³ÃÂ»ÃÂ°ÃÂ²ÃÂ½Ã‘â€¹ÃÂ¹ ÃÂ¿Ã‘Æ’Ã‘â€šÃ‘Å’ ÃÂ´ÃÂ»Ã‘Â regexp-Ã‘â‚¬ÃÂµÃÂ¶ÃÂ¸ÃÂ¼ÃÂ°):
                //    <mark> Ã‘ÂÃÂ½ÃÂ¸ÃÂ¼ÃÂ°ÃÂµÃ‘â€šÃ‘ÂÃ‘Â, ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ ÃÂ¾Ã‘ÂÃ‘â€šÃÂ°Ã‘â€˜Ã‘â€šÃ‘ÂÃ‘Â Ã‘â€ ÃÂµÃÂ»Ã‘Å’ÃÂ½Ã‘â€¹ÃÂ¼.
                let text = strip_tags(&h.snippet);
                if !text.is_empty() && !find_keys(&text).is_empty() {
                    let mut rh = RawHit::new(url.clone());
                    rh.title = Some(format!("{}/{}", h.repo, h.path));
                    rh.text = Some(text.clone());
                    out.push(rh);
                }
                // 2) ÃÅ¡ÃÂ°Ã‘â€¡ÃÂ°ÃÂµÃÂ¼ Ã‘â€žÃÂ°ÃÂ¹ÃÂ» Ã‘â€ ÃÂµÃÂ»ÃÂ¸ÃÂºÃÂ¾ÃÂ¼ (ÃÂ»ÃÂ¸ÃÂ¼ÃÂ¸Ã‘â€š ÃÂ½ÃÂ° ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ³ÃÂ¾ÃÂ½ Ã¢â‚¬â€ Ã‘Æ’ÃÂ½ÃÂ¸ÃÂºÃÂ°ÃÂ»Ã‘Å’ÃÂ½Ã‘â€¹ÃÂµ Ã‘â€žÃÂ°ÃÂ¹ÃÂ»Ã‘â€¹).
                let key = format!("{}/{}@{}", h.repo, h.path, h.branch);
                if seen_files.insert(key) {
                    if let Some(hit) = self.fetch_raw(ctx, h).await? {
                        out.push(hit);
                    }
                }
            }
            if empty_page || hits.len() < 10 {
                break;
            }
        }
        tracing::info!(
            "grepapp: Ã‘ÂÃÂ¾ÃÂ±Ã‘â‚¬ÃÂ°ÃÂ½ÃÂ¾ {} hit'ÃÂ¾ÃÂ² (Ã‘ÂÃÂ½ÃÂ¸ÃÂ¿ÃÂ¿ÃÂµÃ‘â€šÃ‘â€¹ + Ã‘â€žÃÂ°ÃÂ¹ÃÂ»Ã‘â€¹)",
            out.len()
        );
        Ok(out)
    }

    async fn fetch_raw(&self, ctx: &SourceCtx, h: &ApiHit) -> Result<Option<RawHit>, AppError> {
        self.raw_pacing.acquire().await.map_err(|e| {
            tracing::warn!("grepapp raw: {}", e);
            e
        })?;
        let raw_url = blob_to_raw_url(&h.repo, &h.branch, &h.path);
        let blob_url = format!("https://github.com/{}/{}/blob/{}", h.repo, h.branch, h.path);
        let client = reqwest::Client::builder()
            .timeout(RAW_TIMEOUT)
            .build()
            .map_err(|e| AppError::Internal(e.into()))?;
        let resp = match client.get(&raw_url).send().await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("grepapp raw ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ¿Ã‘Æ’Ã‘ÂÃÂº {raw_url}: {e}");
                return Ok(None);
            }
        };
        let status = resp.status().as_u16();
        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("grepapp raw Ã‘â€šÃÂµÃÂ»ÃÂ¾ {raw_url}: {e}");
                return Ok(None);
            }
        };
        {
            let conn = ctx
                .db
                .lock()
                .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
            record_traffic(&conn, bytes.len() as u64);
        }
        if !matches!(status, 200..=299) {
            return Ok(None);
        }
        let body = if bytes.len() > RAW_MAX {
            &bytes[..RAW_MAX]
        } else {
            &bytes[..]
        };
        let text = String::from_utf8_lossy(body).into_owned();
        Ok(Some(RawHit {
            url: blob_url,
            title: None,
            snippet: None,
            text: Some(text),
        }))
    }
}
