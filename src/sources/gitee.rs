//! Ð˜ÑÑ‚Ð¾Ñ‡Ð½Ð¸Ðº gitee: Ð¿Ð¾Ð¸ÑÐº Ñ‡ÐµÑ€ÐµÐ· ÑÑ‚Ñ€Ð°Ð½Ð¸Ñ†Ñƒ so.gitee.com (headless Chrome),
//! Ð´ÐµÑ€ÐµÐ²ÑŒÑ Ñ€ÐµÐ¿Ð¾Ð·Ð¸Ñ‚Ð¾Ñ€Ð¸ÐµÐ² â€” Ð¿Ð¾ Ð¾Ñ„Ð¸Ñ†Ð¸Ð°Ð»ÑŒÐ½Ð¾Ð¼Ñƒ API v5 Ñ Ñ‚Ð¾ÐºÐµÐ½Ð¾Ð¼ Ð±Ð¾ÑÑÐ°.
//!
//! API Ð¿Ð¾Ð¸ÑÐºÐ° ÐºÐ¾Ð´Ð° Ñƒ Gitee Ð½ÐµÑ‚: JS-Ð²Ñ‹Ð´Ð°Ñ‡Ð° so.gitee.com ÑÐ¾Ð´ÐµÑ€Ð¶Ð¸Ñ‚ ÐºÐ°Ñ€Ñ‚Ð¾Ñ‡ÐºÐ¸
//! `<a class="title" href="https://gitee.com/<owner>/<repo>">`. ÐŸÐ¾ Ñ‚Ð¾ÐºÐµÐ½Ñƒ
//! Ð¾Ñ‚Ð´Ð°ÑŽÑ‚ÑÑ /api/v5/repos/{o}/{r} Ð¸ .../git/trees/{branch}?recursive=1,
//! ÑÑ‹Ñ€ÑŒÑ‘ â€” gitee.com/{o}/{r}/raw/{branch}/{path}.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::pacing::{record_traffic, Pacing};
use super::{pause_source, BoxFuture, Collector, RawHit, SourceCtx};
use crate::browser;
use crate::error::AppError;

/// ÐŸÐµÐ¹ÑÐ¸Ð½Ð³ Ð²Ñ‹Ð´Ð°Ñ‡Ð¸: 1 Ð·Ð°Ð¿Ñ€Ð¾Ñ / 5 Ñ, ÐºÐ°Ð¿ 300/ÑÑƒÑ‚ÐºÐ¸.
const SEARCH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);
const SEARCH_CAP: u64 = 300;
/// ÐŸÐµÐ¹ÑÐ¸Ð½Ð³ Ñ„Ð°Ð¹Ð»Ð¾Ð²/API: 1 Ð·Ð°Ð¿Ñ€Ð¾Ñ / 1.2 Ñ, ÐºÐ°Ð¿ 600/ÑÑƒÑ‚ÐºÐ¸.
const FILE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(1200);
const FILE_CAP: u64 = 600;
/// Ð”Ð¾ 3 ÑƒÐ½Ð¸ÐºÐ°Ð»ÑŒÐ½Ñ‹Ñ… Ñ€ÐµÐ¿Ð¾Ð·Ð¸Ñ‚Ð¾Ñ€Ð¸ÐµÐ² Ð½Ð° Ð²Ñ‹Ð´Ð°Ñ‡Ñƒ, Ð´Ð¾ 6 ÐºÐ¾Ð½Ñ„Ð¸Ð³-Ð¿ÑƒÑ‚ÐµÐ¹ Ð½Ð° Ñ€ÐµÐ¿Ð¾.
const MAX_REPOS: usize = 3;
const MAX_PATHS: usize = 6;
/// Ð¢Ð°Ð¹Ð¼Ð°ÑƒÑ‚ Ð¸ Ð»Ð¸Ð¼Ð¸Ñ‚ Ñ‚ÐµÐ»Ð° ÑÑ‹Ñ€Ñ‹Ñ… Ñ„Ð°Ð¹Ð»Ð¾Ð².
const RAW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);
const RAW_MAX: usize = 1024 * 1024;

/// Ð—Ð°Ð¿Ñ€Ð¾ÑÑ‹ Ð´Ð»Ñ so.gitee.com â€” Ñ€Ð¾Ñ‚Ð°Ñ†Ð¸Ñ Ð¿Ð¾ ÐºÑ€ÑƒÐ³Ñƒ.
pub const QUERIES: [&str; 5] = [
    "DEEPSEEK_API_KEY",
    "ZHIPU_API_KEY",
    "sk-",
    "api.z.ai",
    "bigmodel",
];

static QUERY_IDX: AtomicUsize = AtomicUsize::new(0);

/// Ð¡Ð»ÐµÐ´ÑƒÑŽÑ‰Ð¸Ð¹ Ð·Ð°Ð¿Ñ€Ð¾Ñ Ð¿Ð¾ ÐºÑ€ÑƒÐ³Ñƒ (Ð´Ð»Ñ Ñ†Ð¸ÐºÐ»Ð° Ð¸ /admin/run Ð±ÐµÐ· Ñ‚ÐµÐ»Ð°).
pub fn next_dork() -> &'static str {
    let i = QUERY_IDX.fetch_add(1, Ordering::Relaxed);
    QUERIES[i % QUERIES.len()]
}

/// ÐšÐ°Ñ€Ñ‚Ð¾Ñ‡ÐºÐ° Ñ€ÐµÐ¿Ð¾Ð·Ð¸Ñ‚Ð¾Ñ€Ð¸Ñ Ð² DOM so.gitee.com.
static TITLE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"<a[^>]+class="title"[^>]+href="https://gitee\.com/([\w.\-]+)/([\w.\-]+)""#)
        .unwrap()
});

/// Ð Ð°Ð·Ð±Ð¾Ñ€ DOM Ð²Ñ‹Ð´Ð°Ñ‡Ð¸ so.gitee.com: Ð´Ð¾ `max` ÑƒÐ½Ð¸ÐºÐ°Ð»ÑŒÐ½Ñ‹Ñ… owner/repo.
/// ÐžÑ‚Ð±Ñ€Ð°ÑÑ‹Ð²Ð°ÑŽÑ‚ÑÑ oschina/ Ð¸ Ð·ÐµÑ€ÐºÐ°Ð»Ð° ÐºÑ€ÑƒÐ¿Ð½Ñ‹Ñ… Ð¿Ñ€Ð¾ÐµÐºÑ‚Ð¾Ð².
pub fn parse_repos(html: &str, max: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for c in TITLE_RE.captures_iter(html) {
        let owner = c[1].to_string();
        let repo = c[2].to_string();
        // ÐžÑ„Ð¸Ñ†Ð¸Ð°Ð»ÑŒÐ½Ñ‹Ð¹ Ð°ÐºÐºÐ°ÑƒÐ½Ñ‚ oschina Ð¸ Ð·ÐµÑ€ÐºÐ°Ð»Ð° ÐºÑ€ÑƒÐ¿Ð½Ñ‹Ñ… Ð¿Ñ€Ð¾ÐµÐºÑ‚Ð¾Ð² Ð½Ðµ Ð´Ð°Ñ‘Ð¼.
        if owner == "oschina" || repo.to_lowercase().contains("mirror") {
            continue;
        }
        if seen.insert(format!("{owner}/{repo}")) {
            out.push(format!("{owner}/{repo}"));
            if out.len() >= max {
                break;
            }
        }
    }
    out
}

/// Ð‘Ð¸Ð½Ð°Ñ€Ð½Ñ‹Ðµ Ñ€Ð°ÑÑˆÐ¸Ñ€ÐµÐ½Ð¸Ñ; Ð²ÑÑ‘ Ð¿Ñ€Ð¾Ñ‡ÐµÐµ ÑÑ‡Ð¸Ñ‚Ð°ÐµÐ¼ Ñ‚ÐµÐºÑÑ‚Ð¾Ð²Ñ‹Ð¼.
static BINARY_EXT: [&str; 32] = [
    "png", "jpg", "jpeg", "gif", "ico", "bmp", "webp", "svg", "pdf", "zip", "gz", "tar", "bz2",
    "7z", "rar", "mp3", "mp4", "avi", "mov", "wav", "woff", "woff2", "ttf", "otf", "eot", "bin",
    "exe", "dll", "so", "dylib", "jar", "class",
];

fn is_text_ext(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    !path.contains('.') || !BINARY_EXT.contains(&ext.as_str())
}

/// ÐŸÑ€Ð¸Ð·Ð½Ð°Ðº ÐºÐ¾Ð½Ñ„Ð¸Ð³Ð° Ñ Ð²ÐµÑ€Ð¾ÑÑ‚Ð½Ñ‹Ð¼ ÐºÐ»ÑŽÑ‡Ð¾Ð¼. `.env`, `config.yaml` Ð¿Ñ€Ð¾Ñ…Ð¾Ð´ÑÑ‚;
/// `logo.png`, `main.rs` â€” Ð½ÐµÑ‚.
pub fn is_config_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    if !is_text_ext(&name) {
        return false;
    }
    // Проходят конфиги-признаки; расширение не бинарное.
    // A8: добавлены .env.local/.production/.development (через префикс .env),
    // settings.json и application.properties.
    name.starts_with(".env")
        || name.starts_with("env.example")
        || (name.starts_with("application")
            && (name.ends_with(".yml") || name.ends_with(".yaml") || name.ends_with(".properties")))
        || ((name.starts_with("config") && name.ends_with(".json"))
            || (name.starts_with("config")
                && (name.ends_with(".py") || name.ends_with(".ts") || name.ends_with(".js"))))
        || (name.starts_with("settings") && name.ends_with(".json"))
        || name.starts_with("docker-compose")
        || name == "dockerfile"
        || path.to_lowercase().contains("/config/")
}

/// Ð Ð°ÑÐ¿Ð°ÐºÐ¾Ð²Ð°Ð½Ð½Ñ‹Ðµ Ð¿ÑƒÑ‚Ð¸ Ð¸Ð· Ð¾Ñ‚Ð²ÐµÑ‚Ð° git/trees: Ñ‚Ð¾Ð»ÑŒÐºÐ¾ blob'Ð¸.
pub fn parse_tree_paths(v: &Value) -> Vec<String> {
    v.get("tree")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|t| t.get("type").and_then(Value::as_str) == Some("blob"))
                .filter_map(|t| t.get("path").and_then(Value::as_str))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

pub struct Gitee {
    search_pacing: std::sync::Arc<Pacing>,
    file_pacing: std::sync::Arc<Pacing>,
}

impl Gitee {
    pub fn new() -> Self {
        Self {
            search_pacing: std::sync::Arc::new(Pacing::new(SEARCH_INTERVAL, SEARCH_CAP)),
            file_pacing: std::sync::Arc::new(Pacing::new(FILE_INTERVAL, FILE_CAP)),
        }
    }

    fn client(&self) -> Result<reqwest::Client, AppError> {
        reqwest::Client::builder()
            .timeout(RAW_TIMEOUT)
            .build()
            .map_err(|e| AppError::Internal(e.into()))
    }

    /// GET API/ÑÑ‹Ñ€ÑŒÑ. ÐÐ° 401/403 â€” Ð¿Ð°ÑƒÐ·Ð° Ð¸ÑÑ‚Ð¾Ñ‡Ð½Ð¸ÐºÐ° Ñ Ñ‚ÐµÐºÑÑ‚Ð¾Ð¼ Ð¾ÑˆÐ¸Ð±ÐºÐ¸.
    async fn api_get(
        &self,
        ctx: &SourceCtx,
        client: &reqwest::Client,
        url: &str,
    ) -> Result<Option<Value>, AppError> {
        self.file_pacing.acquire().await.map_err(|e| {
            tracing::warn!("gitee api: {}", e);
            e
        })?;
        let resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("gitee GET {url}: {e}")))?;
        let status = resp.status().as_u16();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("gitee Ñ‚ÐµÐ»Ð¾ {url}: {e}")))?;
        {
            let conn = ctx.db.lock().expect("Ð±Ð»Ð¾ÐºÐ¸Ñ€Ð¾Ð²ÐºÐ° Ð‘Ð”");
            record_traffic(&conn, bytes.len() as u64);
        }
        match status {
            200..=299 => Ok(serde_json::from_slice(&bytes).ok()),
            401 | 403 => {
                let msg = format!(
                    "Gitee HTTP {status}: {}",
                    String::from_utf8_lossy(&bytes[..bytes.len().min(300)])
                );
                pause_source(
                    &ctx.db,
                    "gitee",
                    &msg,
                    crate::time::now_ms() as i64 + 3_600_000,
                );
                Err(AppError::Budget(msg))
            }
            _ => {
                tracing::info!("gitee GET {url} â†’ {status}");
                Ok(None)
            }
        }
    }

    async fn collect_repo(
        &self,
        ctx: &SourceCtx,
        client: &reqwest::Client,
        token: &str,
        repo_full: &str,
    ) -> Result<(Vec<RawHit>, u32), AppError> {
        let t_enc = super::csdn::urlencode(token);
        // 1) default_branch
        let info_url = format!("https://gitee.com/api/v5/repos/{repo_full}?access_token={t_enc}");
        let Some(info) = self.api_get(ctx, client, &info_url).await? else {
            return Ok((Vec::new(), 0));
        };
        let branch = info
            .get("default_branch")
            .and_then(Value::as_str)
            .unwrap_or("master")
            .to_string();

        // 2) Ð´ÐµÑ€ÐµÐ²Ð¾ Ñ„Ð°Ð¹Ð»Ð¾Ð²
        let tree_url = format!(
            "https://gitee.com/api/v5/repos/{repo_full}/git/trees/{branch}?recursive=1&access_token={t_enc}"
        );
        let Some(tree) = self.api_get(ctx, client, &tree_url).await? else {
            return Ok((Vec::new(), 0));
        };
        let paths: Vec<String> = parse_tree_paths(&tree)
            .into_iter()
            .filter(|p| is_config_path(p))
            .take(MAX_PATHS)
            .collect();
        tracing::info!(
            "gitee {repo_full}@{branch}: {} ÐºÐ¾Ð½Ñ„Ð¸Ð³-Ð¿ÑƒÑ‚ÐµÐ¹",
            paths.len()
        );
        if paths.is_empty() {
            return Ok((Vec::new(), 0));
        }

        // 3) сырьё каждого файла
        let mut out = Vec::new();
        let mut dropped = 0u32;
        for p in &paths {
            self.file_pacing.acquire().await.map_err(|e| {
                tracing::warn!("gitee raw: {}", e);
                e
            })?;
            let raw_url =
                format!("https://gitee.com/{repo_full}/raw/{branch}/{p}?access_token={t_enc}");
            let resp = match client.get(&raw_url).send().await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("gitee raw {raw_url}: {e}");
                    continue;
                }
            };
            let status = resp.status().as_u16();
            let bytes = match resp.bytes().await {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!("gitee raw Ñ‚ÐµÐ»Ð¾ {raw_url}: {e}");
                    continue;
                }
            };
            {
                let conn = ctx.db.lock().expect("Ð±Ð»Ð¾ÐºÐ¸Ñ€Ð¾Ð²ÐºÐ° Ð‘Ð”");
                record_traffic(&conn, bytes.len() as u64);
            }
            if !matches!(status, 200..=299) {
                continue;
            }
            let body = if bytes.len() > RAW_MAX {
                &bytes[..RAW_MAX]
            } else {
                &bytes[..]
            };
            let text = String::from_utf8_lossy(body).into_owned();
            if text.trim().is_empty() {
                continue;
            }
            // Предфильтр A8: без формы ключа или короче 40 байт — не сохраняем.
            if !crate::extract::patterns::has_key_shape(&text) {
                dropped += 1;
                tracing::info!(
                    "gitee raw dropped: {}b без формы ключа {raw_url}",
                    text.len()
                );
                continue;
            }
            let hit = RawHit {
                url: format!("https://gitee.com/{repo_full}/blob/{branch}/{p}"),
                title: Some(format!("{repo_full}/{p}")),
                snippet: None,
                text: Some(text),
            };
            out.push(hit);
        }
        if dropped > 0 {
            tracing::info!("gitee {repo_full}: dropped={dropped}");
        }
        Ok((out, dropped))
    }
}

impl Default for Gitee {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector for Gitee {
    fn id(&self) -> &'static str {
        "gitee"
    }

    fn run_once<'a>(&'a self, ctx: &'a SourceCtx) -> BoxFuture<'a, Result<Vec<RawHit>, AppError>> {
        Box::pin(async move { self.collect(ctx).await })
    }
}

impl Gitee {
    async fn collect(&self, ctx: &SourceCtx) -> Result<Vec<RawHit>, AppError> {
        if ctx.gitee_token.trim().is_empty() {
            pause_source(
                &ctx.db,
                "gitee",
                "Ð½ÐµÑ‚ GITEE_TOKEN",
                crate::time::now_ms() as i64 + 3_600_000,
            );
            crate::journal::event(
                "Ð¸ÑÑ‚Ð¾Ñ‡Ð½Ð¸Ðº_Ð¿Ð°ÑƒÐ·Ð°",
                &[
                    ("source", "gitee".into()),
                    ("reason", "Ð½ÐµÑ‚ GITEE_TOKEN".into()),
                ],
            );
            return Ok(Vec::new());
        }
        let token = ctx.gitee_token.trim().to_string();
        let client = self.client()?;
        let q_enc = super::csdn::urlencode(&ctx.dork);

        // Ð’Ñ‹Ð´Ð°Ñ‡Ð° Ñ‚Ð°Ðº.gitee.com Ñ‡ÐµÑ€ÐµÐ· headless Chrome (Semaphore Ð²Ð½ÑƒÑ‚Ñ€Ð¸ Ð¼Ð¾Ð´ÑƒÐ»Ñ).
        let search_url = format!("https://so.gitee.com/?q={q_enc}");
        self.search_pacing.acquire().await.map_err(|e| {
            tracing::warn!("gitee: {}", e);
            e
        })?;
        let page = browser::dump_dom(&search_url)
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("{e:#}")))?;
        {
            let conn = ctx.db.lock().expect("Ð±Ð»Ð¾ÐºÐ¸Ñ€Ð¾Ð²ÐºÐ° Ð‘Ð”");
            record_traffic(&conn, page.bytes);
        }
        let repos = parse_repos(&page.html, MAX_REPOS);
        tracing::info!(
            "gitee Ð¿Ð¾Ð¸ÑÐº {:?}: {} Ñ€ÐµÐ¿Ð¾Ð·Ð¸Ñ‚Ð¾Ñ€Ð¸ÐµÐ²",
            ctx.dork,
            repos.len()
        );
        crate::journal::event(
            "gitee_search",
            &[("dork", ctx.dork.clone()), ("repos", repos.join(","))],
        );

        let mut out: Vec<RawHit> = Vec::new();
        let mut dropped = 0u32;
        for r in &repos {
            match self.collect_repo(ctx, &client, &token, r).await {
                Ok((mut hits, d)) => {
                    out.append(&mut hits);
                    dropped += d;
                }
                Err(e @ AppError::Budget(_)) => return Err(e),
                Err(e) => {
                    tracing::warn!("gitee repo {r}: {e}");
                    continue;
                }
            }
        }
        crate::journal::event(
            "gitee_Ð¸Ñ‚Ð¾Ð³",
            &[
                ("dork", ctx.dork.clone()),
                ("files", out.len().to_string()),
                ("dropped", dropped.to_string()),
            ],
        );
        Ok(out)
    }
}
