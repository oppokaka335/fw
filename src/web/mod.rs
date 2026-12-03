//! Ãâ€™ÃÂµÃÂ±-Ã‘ÂÃÂ»ÃÂ¾ÃÂ¹: Ã‘â‚¬ÃÂ¾Ã‘Æ’Ã‘â€šÃÂ¸ÃÂ½ÃÂ³, ÃÂ°ÃÂ²Ã‘â€šÃÂ¾Ã‘â‚¬ÃÂ¸ÃÂ·ÃÂ°Ã‘â€ ÃÂ¸Ã‘Â ÃÂ¿ÃÂ°ÃÂ½ÃÂµÃÂ»ÃÂ¸, Ã‘ÂÃ‘â€šÃÂ°Ã‘â€šÃÂ¸ÃÂºÃÂ° (include_dir-ÃÂ¿ÃÂ¾ÃÂ´ÃÂ¾ÃÂ±ÃÂ½ÃÂ¾ Ã‘â€¡ÃÂµÃ‘â‚¬ÃÂµÃÂ· include_str!).
//!
//! Auth: `?token=<ADMIN_TOKEN>` ÃÂ¿Ã‘â‚¬ÃÂ¸ ÃÂ¿ÃÂµÃ‘â‚¬ÃÂ²ÃÂ¾ÃÂ¼ ÃÂ·ÃÂ°Ã‘â€¦ÃÂ¾ÃÂ´ÃÂµ Ã¢â€ â€™ ÃÂ²Ã‘â€¹Ã‘ÂÃ‘â€šÃÂ°ÃÂ²ÃÂ»Ã‘ÂÃÂµÃ‘â€šÃ‘ÂÃ‘Â HttpOnly cookie
//! `fw_admin`. Ãâ€˜ÃÂµÃÂ· Ã‘â€šÃÂ¾ÃÂºÃÂµÃÂ½ÃÂ°/Ã‘Â ÃÂ½ÃÂµÃÂ²ÃÂµÃ‘â‚¬ÃÂ½Ã‘â€¹ÃÂ¼ Ã¢â‚¬â€ 401 Ã‘Â Ã‘â‚¬Ã‘Æ’Ã‘ÂÃ‘ÂÃÂºÃÂ¸ÃÂ¼ Ã‘â€šÃÂµÃÂºÃ‘ÂÃ‘â€šÃÂ¾ÃÂ¼.

pub mod admin;
pub mod cycle;
pub mod panel;

use std::collections::HashMap;
use std::sync::Arc;

use once_cell::sync::Lazy;

use axum::extract::{Path, Request, State};
use axum::http::header;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

use crate::config::Config;
use crate::db;
use crate::error::AppError;
use crate::sources::{Collector, Db, SourceCtx};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone)]
pub struct WebState {
    pub admin_token: String,
    pub cfg: Arc<Config>,
    pub db: Db,
    pub registry: Arc<HashMap<&'static str, Arc<dyn Collector>>>,
    /// Флаг «цикл должен работать» (ПУСК/СТОП).
    pub running: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Занят исполнитель цикла — ровно один одновременно.
    pub busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Путь последнего собранного отчёта.
    pub last_report: std::sync::Arc<std::sync::Mutex<Option<std::path::PathBuf>>>,
}

/// ÃËœÃÂ½ÃÂ´ÃÂµÃÂºÃ‘Â Ã‘â‚¬ÃÂ¾Ã‘â€šÃÂ°Ã‘â€ ÃÂ¸ÃÂ¸ ÃÂ´ÃÂ¾Ã‘â‚¬ÃÂºÃÂ¾ÃÂ² ÃÂ¼ÃÂµÃÂ¶ÃÂ´Ã‘Æ’ ÃÂ²Ã‘â€¹ÃÂ·ÃÂ¾ÃÂ²ÃÂ°ÃÂ¼ÃÂ¸ /admin/run/:id.
static DORK_IDX: AtomicUsize = AtomicUsize::new(0);
/// Индекс ротации режимов grepapp (свой список запросов).
static GREP_IDX: AtomicUsize = AtomicUsize::new(0);

/// Следующий режим grepapp по кругу.
pub fn next_grep_mode() -> usize {
    GREP_IDX.fetch_add(1, Ordering::Relaxed)
}

const COOKIE_NAME: &str = "fw_admin";

async fn health() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        r#"{"ok":true}"#,
    )
        .into_response()
}

/// ÃÅ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂµÃ‘â‚¬ÃÂºÃÂ° ÃÂ°ÃÂ´ÃÂ¼ÃÂ¸ÃÂ½-ÃÂ°ÃÂ²Ã‘â€šÃÂ¾Ã‘â‚¬ÃÂ¸ÃÂ·ÃÂ°Ã‘â€ ÃÂ¸ÃÂ¸: query `?token=` ÃÂ»ÃÂ¸ÃÂ±ÃÂ¾ cookie.
async fn auth_middleware(State(state): State<WebState>, req: Request, next: Next) -> Response {
    let uri = req.uri().clone();
    let provided = uri
        .query()
        .and_then(|q| {
            q.split('&').find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                (k == "token").then(|| v.to_string())
            })
        })
        .or_else(|| {
            req.headers()
                .get(header::COOKIE)
                .and_then(|c| c.to_str().ok())
                .and_then(|c| {
                    c.split("; ").find_map(|kv| {
                        let (k, v) = kv.split_once('=')?;
                        (k == COOKIE_NAME).then(|| v.to_string())
                    })
                })
        });

    // /health ÃÂ¿Ã‘Æ’ÃÂ±ÃÂ»ÃÂ¸Ã‘â€¡ÃÂµÃÂ½ ÃÂ¿ÃÂ¾ SPEC.
    if uri.path() == "/health" {
        return next.run(req).await;
    }

    match provided {
        Some(t) if t == state.admin_token => {
            let mut resp = next.run(req).await;
            // Ãâ€™Ã‘â€¹ÃÂ´ÃÂ°Ã‘â€šÃ‘Å’ cookie ÃÂ¿Ã‘â‚¬ÃÂ¸ ÃÂ²Ã‘â€¦ÃÂ¾ÃÂ´ÃÂµ ÃÂ¿ÃÂ¾ query-Ã‘â€šÃÂ¾ÃÂºÃÂµÃÂ½Ã‘Æ’.
            if uri.query().map(|q| q.contains("token=")).unwrap_or(false) {
                resp.headers_mut().append(
                    header::SET_COOKIE,
                    format!("{COOKIE_NAME}={t}; Path=/; HttpOnly; SameSite=Strict")
                        .parse()
                        .unwrap(),
                );
            }
            resp
        }
        _ => {
            // Страницы панели отдают форму входа, API — короткий текст.
            if uri.path() == "/" || uri.path() == "/panel" {
                return Html(login_page()).into_response();
            }
            (
                StatusCode::UNAUTHORIZED,
                "Требуется авторизация: откройте /panel и введите ADMIN_TOKEN",
            )
                .into_response()
        }
    }
}

/// ÃÅ¸ÃÂ°ÃÂ½ÃÂµÃÂ»Ã‘Å’ ÃÂ¸ ÃÂµÃ‘â€˜ ÃÂ°Ã‘ÂÃ‘ÂÃÂµÃ‘â€šÃ‘â€¹: index.html, style.css, app.js.
/// Форма входа: токен уходит в query, middleware ставит cookie.
fn login_page() -> String {
    r#"<!DOCTYPE html>
<html lang="ru">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>fw — вход</title>
<style>
html,body{height:100%}
body{margin:0;display:flex;align-items:center;justify-content:center;
background:#0d1014;color:#d7dde5;font:15px/1.4 ui-sans-serif,system-ui,"Segoe UI",sans-serif}
form{background:#151a21;border:1px solid #232b36;border-radius:10px;padding:24px;width:320px}
h1{font-size:16px;margin:0 0 4px}
p{color:#7d8794;font-size:13px;margin:0 0 16px}
input{width:100%;box-sizing:border-box;padding:9px 10px;border-radius:6px;
border:1px solid #2b3442;background:#0f1319;color:#e6ebf2;font:inherit}
button{width:100%;margin-top:12px;padding:9px 10px;border:0;border-radius:6px;
background:#2f6fd0;color:#fff;font:inherit;cursor:pointer}
</style>
</head>
<body>
<form method="get" action="/panel">
  <h1>fw · хантер ключей</h1>
  <p>Введите ADMIN_TOKEN из .env</p>
  <input name="token" type="password" autofocus autocomplete="current-password">
  <button type="submit">Войти</button>
</form>
</body>
</html>"#
        .to_string()
}

async fn serve_panel_asset(path: &str) -> Response {
    let (mime, body) = match path {
        "" | "/" | "/panel" | "index.html" | "/index.html" => (
            "text/html; charset=utf-8",
            include_str!("../../ui/index.html").to_string(),
        ),
        "style.css" | "/style.css" => (
            "text/css; charset=utf-8",
            include_str!("../../ui/style.css").to_string(),
        ),
        "app.js" | "/app.js" => (
            "application/javascript; charset=utf-8",
            include_str!("../../ui/app.js").to_string(),
        ),
        _ => {
            return (
                StatusCode::NOT_FOUND,
                "ÃÂ½ÃÂµÃ‘â€š Ã‘â€šÃÂ°ÃÂºÃÂ¾ÃÂ³ÃÂ¾ Ã‘â€žÃÂ°ÃÂ¹ÃÂ»ÃÂ°",
            )
                .into_response()
        }
    };
    (StatusCode::OK, [(header::CONTENT_TYPE, mime)], body).into_response()
}

async fn panel_index() -> Response {
    serve_panel_asset("").await
}

async fn panel_style() -> Response {
    serve_panel_asset("style.css").await
}

async fn panel_app_js() -> Response {
    serve_panel_asset("app.js").await
}

async fn admin_status(State(state): State<WebState>) -> Response {
    let running = state.running.load(std::sync::atomic::Ordering::Relaxed);
    let (alive, rich, free, empty, captchas) = {
        let conn = state.db.lock().expect("соединение с базой отравлено");
        let row = conn.query_row(
            "SELECT coalesce(sum(status='ok'),0), \
             coalesce(sum(tier='rich' AND status='ok'),0), \
             coalesce(sum(tier='free' AND status='ok'),0), \
             coalesce(sum(tier='empty'),0) FROM keys",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        );
        let c: i64 = conn
            .query_row(
                "SELECT coalesce(sum(captcha_count),0) FROM sources",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        match row {
            Ok((a, r, f, e)) => (a, r, f, e, c),
            Err(_) => (0, 0, 0, 0, c),
        }
    };
    let gb_day = state
        .db
        .lock()
        .ok()
        .and_then(|conn| {
            conn.query_row(
                "SELECT bytes FROM traffic WHERE day = date('now')",
                [],
                |r| r.get::<_, i64>(0),
            )
            .ok()
        })
        .map(|b| b as f64 / 1024.0 / 1024.0 / 1024.0)
        .unwrap_or(0.0);
    // Ãâ€”ÃÂ°ÃÂ³ÃÂ»Ã‘Æ’Ã‘Ë†ÃÂºÃÂ° ÃÂ½ÃÂ° A0: ÃÂ½Ã‘Æ’ÃÂ»ÃÂµÃÂ²Ã‘â€¹ÃÂµ Ã‘ÂÃ‘â€¡Ã‘â€˜Ã‘â€šÃ‘â€¡ÃÂ¸ÃÂºÃÂ¸. Ãâ€“ÃÂ¸ÃÂ²Ã‘â€¹ÃÂµ ÃÂ´ÃÂ°ÃÂ½ÃÂ½Ã‘â€¹ÃÂµ Ã¢â‚¬â€ ÃÂ½ÃÂ° A1+.
    (
        StatusCode::OK,
        axum::Json(serde_json::json!({
            "mode": if running { "RUNNING" } else { "STOPPED" },
            "running": running,
            "alive": alive, "rich": rich, "free": free, "empty": empty,
            "gb_day": gb_day, "captchas_hour": captchas
        })),
    )
        .into_response()
}

async fn admin_action(State(_state): State<WebState>) -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        "Ã‘Æ’ÃÂ¿Ã‘â‚¬ÃÂ°ÃÂ²ÃÂ»ÃÂµÃÂ½ÃÂ¸ÃÂµ ÃÂ¿ÃÂ¾Ã‘ÂÃÂ²ÃÂ¸Ã‘â€šÃ‘ÂÃ‘Â ÃÂ½ÃÂ° Ã‘ÂÃÂ»ÃÂµÃÂ´Ã‘Æ’Ã‘Å½Ã‘â€°ÃÂ¸Ã‘â€¦ Ã‘Ë†ÃÂ°ÃÂ³ÃÂ°Ã‘â€¦",
    )
        .into_response()
}

/// ÃÂ¡ÃÂ¿ÃÂ¸Ã‘ÂÃÂ¾ÃÂº ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂºÃÂ¾ÃÂ² ÃÂ´ÃÂ»Ã‘Â ÃÂ¿ÃÂ°ÃÂ½ÃÂµÃÂ»ÃÂ¸.
async fn admin_sources(State(state): State<WebState>) -> Response {
    let conn = state
        .db
        .lock()
        .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
    let rows = db::sources::list(&conn);
    (StatusCode::OK, Json(rows)).into_response()
}

/// Ãâ€™ÃÂºÃÂ»/ÃÂ²Ã‘â€¹ÃÂºÃÂ» ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂºÃÂ°.
async fn admin_source_toggle(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let conn = state
        .db
        .lock()
        .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
    match conn.execute(
        "UPDATE sources SET enabled = 1 - enabled WHERE id=?1",
        [&id],
    ) {
        Ok(0) => (
            StatusCode::NOT_FOUND,
            format!("ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº {id} ÃÂ½ÃÂµ ÃÂ½ÃÂ°ÃÂ¹ÃÂ´ÃÂµÃÂ½"),
        )
            .into_response(),
        Ok(_) => (StatusCode::OK, Json(json!({"id": id}))).into_response(),
        Err(e) => AppError::Internal(e.into()).into_response(),
    }
}

/// ÃÂÃÂµÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂµÃ‘â‚¬ÃÂµÃÂ½ÃÂ½Ã‘â€¹ÃÂµ ÃÂºÃÂ°ÃÂ½ÃÂ´ÃÂ¸ÃÂ´ÃÂ°Ã‘â€šÃ‘â€¹ ÃÂ´ÃÂ»Ã‘Â ÃÂ¿ÃÂ°ÃÂ½ÃÂµÃÂ»ÃÂ¸ (Ã‘â€šÃÂ¾ÃÂ»Ã‘Å’ÃÂºÃÂ¾ ÃÂ¼ÃÂ°Ã‘ÂÃÂºÃÂ¸).
async fn admin_candidates(State(state): State<WebState>) -> Response {
    let conn = state
        .db
        .lock()
        .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
    let rows = db::keys::list_pending(&conn);
    (StatusCode::OK, Json(rows)).into_response()
}

/// Ãâ€™Ã‘ÂÃÂµ ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ÃÂ¸ ÃÂ´ÃÂ»Ã‘Â ÃÂ²ÃÂºÃÂ»ÃÂ°ÃÂ´ÃÂºÃÂ¸ Ã‚Â«ÃÅ¡ÃÂ»Ã‘Å½Ã‘â€¡ÃÂ¸Ã‚Â»: ÃÂ¼ÃÂ°Ã‘ÂÃÂºÃÂ¸, Ã‘â€šÃÂ¸Ã‘â‚¬, Ã‘ÂÃ‘â€šÃÂ°Ã‘â€šÃ‘Æ’Ã‘Â, ÃÂ¿Ã‘â‚¬ÃÂ¸Ã‘â€¡ÃÂ¸ÃÂ½ÃÂ° ÃÂ¾Ã‘â€šÃÂºÃÂ°ÃÂ·ÃÂ°.
async fn admin_keys_view(State(state): State<WebState>) -> Response {
    let conn = state
        .db
        .lock()
        .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
    let rows = db::keys::list_view(&conn, 100);
    (StatusCode::OK, Json(rows)).into_response()
}

pub(crate) static FETCHER: Lazy<crate::fetch::Fetcher> = Lazy::new(crate::fetch::Fetcher::new);
const EXTRACT_BATCH: u32 = 25;

/// ÃÂ ÃÂµÃÂ°ÃÂ»Ã‘Å’ÃÂ½Ã‘â€¹ÃÂ¹ ÃÂºÃÂ»ÃÂ¸ÃÂµÃÂ½Ã‘â€š ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ±: connect 1.2 c, ÃÂ¾ÃÂ±Ã‘â€°ÃÂ¸ÃÂ¹ ÃÂ¾Ã‘â€šÃÂ²ÃÂµÃ‘â€š 4 Ã‘Â.
/// Реальный клиент проб: connect 1.2 c, общий ответ 4 с.
pub(crate) fn probe_client() -> anyhow::Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_millis(1200))
        .timeout(std::time::Duration::from_secs(4))
        .build()
        .map_err(Into::into)
}

#[derive(serde::Deserialize)]
struct ProbeBody {
    ids: Option<Vec<String>>,
    all_pending: Option<bool>,
}

#[derive(serde::Deserialize)]
struct RunBody {
    dork: Option<String>,
}

/// ÃÂ Ã‘Æ’Ã‘â€¡ÃÂ½ÃÂ¾ÃÂ¹ ÃÂ·ÃÂ°ÃÂ¿Ã‘Æ’Ã‘ÂÃÂº ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂºÃÂ°: POST /admin/run/:id {"dork": "..."}.
/// Ãâ€˜ÃÂµÃÂ· dork Ã¢â‚¬â€ Ã‘ÂÃÂ»ÃÂµÃÂ´Ã‘Æ’Ã‘Å½Ã‘â€°ÃÂ¸ÃÂ¹ ÃÂ¿ÃÂ¾ ÃÂºÃ‘â‚¬Ã‘Æ’ÃÂ³Ã‘Æ’ ÃÂ¸ÃÂ· DORKS (Ã‘â‚¬ÃÂ¾Ã‘â€šÃÂ°Ã‘â€ ÃÂ¸Ã‘Â ÃÂ²Ã‘ÂÃÂµÃ‘â€¦ ÃÂ²ÃÂ¾Ã‘ÂÃ‘Å’ÃÂ¼ÃÂ¸).
async fn admin_run(
    State(state): State<WebState>,
    Path(id): Path<String>,
    body: Option<Json<RunBody>>,
) -> Response {
    let Some(collector) = state.registry.get(id.as_str()) else {
        return (
            StatusCode::NOT_FOUND,
            format!("ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº {id} ÃÂ½ÃÂµ ÃÂ·ÃÂ°Ã‘â‚¬ÃÂµÃÂ³ÃÂ¸Ã‘ÂÃ‘â€šÃ‘â‚¬ÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂ°ÃÂ½"),
        )
            .into_response();
    };
    if !source_enabled(&state.db, &id) {
        return (
            StatusCode::CONFLICT,
            "ÃÂ¸Ã‘ÂÃ‘â€šÃÂ¾Ã‘â€¡ÃÂ½ÃÂ¸ÃÂº ÃÂ²Ã‘â€¹ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ÃÂµÃÂ½ Ã¢â‚¬â€ ÃÂ²ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ÃÂ¸Ã‘â€šÃÂµ Ã‘â€¡ÃÂµÃ‘â‚¬ÃÂµÃÂ· ÃÂ¿ÃÂ°ÃÂ½ÃÂµÃÂ»Ã‘Å’",
        )
            .into_response();
    }

    let http = reqwest::Client::new();
    let explicit = body.and_then(|Json(b)| b.dork);
    let dork = match id.as_str() {
        "grepapp" => match explicit {
            Some(d) if crate::sources::grepapp::MODES.iter().any(|m| m.query == d) => d,
            _ => {
                let i = next_grep_mode();
                crate::sources::grepapp::MODES[i % crate::sources::grepapp::MODES.len()]
                    .query
                    .to_string()
            }
        },
        "github" | "gitee" => explicit.unwrap_or_else(|| {
            let known: &[&str] = if id == "github" {
                &crate::sources::github::DORKS
            } else {
                &crate::sources::gitee::QUERIES
            };
            let i = DORK_IDX.fetch_add(1, Ordering::Relaxed);
            known[i % known.len()].to_string()
        }),
        _ => match explicit {
            Some(d) => d,
            None => {
                // Ротация: i-й вызов без явного дорка берёт DORKS[i % len].
                let i = DORK_IDX.fetch_add(1, Ordering::Relaxed);
                crate::sources::DORKS[i % crate::sources::DORKS.len()].to_string()
            }
        },
    };
    tracing::info!("run {id}: дорк {dork:?}");
    let ctx = SourceCtx {
        http,
        dork: dork.clone(),
        max_pages: 2,
        db: Arc::clone(&state.db),
        github_token: state.cfg.github_token.clone(),
        gitee_token: state.cfg.gitee_token.clone(),
    };

    let fetched = match collector.run_once(&ctx).await {
        Ok(hits) => hits,
        Err(e @ AppError::Budget(_)) => {
            update_source_error(&state.db, &id, &e.to_string());
            return (StatusCode::TOO_MANY_REQUESTS, e.to_string()).into_response();
        }
        Err(AppError::Internal(e)) => {
            let msg = format!("{e:#}");
            update_source_error(&state.db, &id, &msg);
            return (StatusCode::BAD_GATEWAY, msg).into_response();
        }
        Err(e) => return AppError::Internal(anyhow::anyhow!("{e}")).into_response(),
    };

    let inserted =
        crate::sources::store_hits(&state.db, &id, &dork, &fetched, state.cfg.key_ttl_hours);
    crate::sources::update_source_state(&state.db, &id, inserted, None);

    tracing::info!("run {id}: fetched={} inserted={inserted}", fetched.len());
    (
        StatusCode::OK,
        Json(json!({
            "source": id,
            "dork": dork,
            "fetched": fetched.len(),
            "inserted": inserted
        })),
    )
        .into_response()
}

pub(crate) fn source_enabled(db: &Db, id: &str) -> bool {
    let conn = db
        .lock()
        .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
    conn.query_row("SELECT enabled FROM sources WHERE id=?1", [id], |r| {
        r.get::<_, i64>(0)
    })
    .map(|v| v != 0)
    .unwrap_or(false)
}

pub(crate) fn update_source_error(db: &Db, id: &str, error: &str) {
    let now_ms = crate::time::now_ms() as i64;
    let conn = db
        .lock()
        .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
    let _ = conn.execute(
        "UPDATE sources SET last_run_at=?1, last_error=?2 WHERE id=?3",
        rusqlite::params![now_ms, error, id],
    );
}

/// ÃÅ¾Ã‘â‚¬ÃÂºÃÂµÃ‘ÂÃ‘â€šÃ‘â‚¬ÃÂ°Ã‘â€ ÃÂ¸Ã‘Â ÃÂ¸ÃÂ·ÃÂ²ÃÂ»ÃÂµÃ‘â€¡ÃÂµÃÂ½ÃÂ¸Ã‘Â: ÃÂ´ÃÂ¾ 25 Ã‘ÂÃÂ²ÃÂµÃÂ¶ÃÂ¸Ã‘â€¦ raw-hits Ã¢â€ â€™ Ã‘ÂÃÂºÃÂ°Ã‘â€¡ÃÂ°Ã‘â€šÃ‘Å’ Ã¢â€ â€™ Ã‘â€šÃÂµÃÂºÃ‘ÂÃ‘â€š Ã¢â€ â€™ ÃÂºÃÂ°ÃÂ½ÃÂ´ÃÂ¸ÃÂ´ÃÂ°Ã‘â€šÃ‘â€¹.
/// Ãâ€ÃÂ¾ÃÂ¿ÃÂ¾ÃÂ»ÃÂ½ÃÂ¸Ã‘â€šÃÂµÃÂ»Ã‘Å’ÃÂ½ÃÂ¾: extract ÃÂ¿ÃÂ¾ snippet Ã‘Æ’ÃÂ¶ÃÂµ Ã‘ÂÃÂ¾Ã‘â€¦Ã‘â‚¬ÃÂ°ÃÂ½Ã‘â€˜ÃÂ½ÃÂ½Ã‘â€¹Ã‘â€¦ raw-hits (ÃÂ±ÃÂµÃÂ· Ã‘ÂÃÂºÃÂ°Ã‘â€¡ÃÂ¸ÃÂ²ÃÂ°ÃÂ½ÃÂ¸Ã‘Â).
async fn admin_extract(State(state): State<WebState>) -> Response {
    let ttl_hours = state.cfg.key_ttl_hours;
    let raw_batch = {
        let conn = state
            .db
            .lock()
            .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
        crate::db::hits::list_raw(&conn, EXTRACT_BATCH)
    };

    // ÃÂ¡ÃÂ½ÃÂ¸ÃÂ¿ÃÂ¿ÃÂµÃ‘â€šÃ‘â€¹ CSDN Ã‘â€¡ÃÂ°Ã‘ÂÃ‘â€šÃÂ¾ Ã‘ÂÃÂ¾ÃÂ´ÃÂµÃ‘â‚¬ÃÂ¶ÃÂ°Ã‘â€š ÃÂºÃÂ¾ÃÂ´ Ã¢â‚¬â€ extract ÃÂ±ÃÂµÃÂ· Ã‘ÂÃÂºÃÂ°Ã‘â€¡ÃÂ¸ÃÂ²ÃÂ°ÃÂ½ÃÂ¸Ã‘Â Ã‘ÂÃ‘â€šÃ‘â‚¬ÃÂ°ÃÂ½ÃÂ¸Ã‘â€ .
    let snippets = {
        let conn = state
            .db
            .lock()
            .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
        crate::db::hits::raw_snippets(&conn, EXTRACT_BATCH)
    };
    let mut snippet_candidates = 0usize;
    {
        let now_ms = crate::time::now_ms() as i64;
        let expires = now_ms + ttl_hours * 3600 * 1000;
        let conn = state
            .db
            .lock()
            .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
        for (_id, url, snippet) in &snippets {
            for c in crate::extract::extract(snippet) {
                snippet_candidates +=
                    db::keys::insert_candidate(&conn, &c, now_ms, expires, "csdn", url);
            }
        }
    }
    if snippet_candidates > 0 {
        tracing::info!("extract: Ã‘ÂÃÂ½ÃÂ¸ÃÂ¿ÃÂ¿ÃÂµÃ‘â€šÃ‘â€¹ ÃÂ´ÃÂ°ÃÂ»ÃÂ¸ {snippet_candidates} ÃÂ½ÃÂ¾ÃÂ²Ã‘â€¹Ã‘â€¦ ÃÂºÃÂ°ÃÂ½ÃÂ´ÃÂ¸ÃÂ´ÃÂ°Ã‘â€šÃÂ°(ÃÂ¾ÃÂ²)");
    }

    if raw_batch.is_empty() {
        return (
            StatusCode::OK,
            Json(json!({"pages":0,"hits_with_candidates":0,"candidates":0})),
        )
            .into_response();
    }

    let mut pages = 0usize;
    let mut with_cand = 0usize;
    let mut total_new = 0usize;

    for (hit_id, url) in &raw_batch {
        let text = match FETCHER.get_text(&state.db, url).await {
            Ok(t) => t,
            Err(e @ crate::error::AppError::Budget(_)) => {
                return (StatusCode::TOO_MANY_REQUESTS, e.to_string()).into_response();
            }
            Err(crate::error::AppError::Internal(e)) => {
                // ÃÅ¾ÃÂ´ÃÂ½ÃÂ° ÃÂ±ÃÂ¸Ã‘â€šÃÂ°Ã‘Â Ã‘ÂÃ‘â€šÃ‘â‚¬ÃÂ°ÃÂ½ÃÂ¸Ã‘â€ ÃÂ° ÃÂ½ÃÂµ ÃÂ¾Ã‘ÂÃ‘â€šÃÂ°ÃÂ½ÃÂ°ÃÂ²ÃÂ»ÃÂ¸ÃÂ²ÃÂ°ÃÂµÃ‘â€š ÃÂ±ÃÂ°Ã‘â€šÃ‘â€¡.
                tracing::warn!("extract: ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ¿Ã‘Æ’Ã‘ÂÃÂº {url}: {e:#}");
                {
                    let conn = state
                        .db
                        .lock()
                        .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
                    crate::db::hits::set_stage(&conn, hit_id, "skipped");
                }
                continue;
            }
            Err(e) => {
                tracing::warn!("extract: ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ¿Ã‘Æ’Ã‘ÂÃÂº {url}: {e}");
                continue;
            }
        };
        pages += 1;

        let candidates = crate::extract::extract(&text);
        let found = candidates.len();

        if !candidates.is_empty() {
            let now_ms = crate::time::now_ms() as i64;
            let expires = now_ms + ttl_hours * 3600 * 1000;
            let conn = state
                .db
                .lock()
                .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
            for c in &candidates {
                total_new +=
                    crate::db::keys::insert_candidate(&conn, c, now_ms, expires, "csdn", url);
            }
        }

        let stage = if candidates.is_empty() {
            "skipped"
        } else {
            "extracted"
        };
        {
            let conn = state
                .db
                .lock()
                .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
            crate::db::hits::set_stage(&conn, hit_id, stage);
        }
        if !candidates.is_empty() {
            with_cand += 1;
        }
        tracing::info!(
            "doc {hit_id}: ÃÂ½ÃÂ°ÃÂ¹ÃÂ´ÃÂµÃÂ½ÃÂ¾ {found} Ã¢â€ â€™ ÃÂ¸ÃÂ·ÃÂ²ÃÂ»ÃÂµÃ‘â€¡ÃÂµÃÂ½ÃÂ¾ {found} ({stage})"
        );
    }

    (
        StatusCode::OK,
        Json(json!({
            "pages": pages,
            "hits_with_candidates": with_cand,
            "candidates": total_new,
            "snippet_candidates": snippet_candidates
        })),
    )
        .into_response()
}

/// ÃÂ¡Ã‘â€¡Ã‘â€˜Ã‘â€šÃ‘â€¡ÃÂ¸ÃÂºÃÂ¸ ÃÂ¸Ã‘ÂÃ‘â€¦ÃÂ¾ÃÂ´ÃÂ¾ÃÂ² ÃÂ¿ÃÂ¾Ã‘ÂÃÂ»ÃÂµÃÂ´ÃÂ½ÃÂµÃÂ³ÃÂ¾ ÃÂ±ÃÂ°Ã‘â€šÃ‘â€¡ÃÂ° ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ±.
static PROBE_OK: AtomicUsize = AtomicUsize::new(0);
static PROBE_DEAD: AtomicUsize = AtomicUsize::new(0);
static PROBE_LIM: AtomicUsize = AtomicUsize::new(0);

/// ÃÅ¸Ã‘â‚¬ÃÂ¾ÃÂ±ÃÂ° ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ÃÂµÃÂ¹: POST /admin/probe {"ids":[...]} | {"all_pending":true}, ÃÂ»ÃÂ¸ÃÂ¼ÃÂ¸Ã‘â€š 200.
async fn admin_probe(State(state): State<WebState>, body: Json<ProbeBody>) -> Response {
    let ids: Vec<String> = if let Some(list) = body.ids.clone() {
        list
    } else if body.all_pending == Some(true) {
        let conn = state
            .db
            .lock()
            .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
        db::keys::probeable_ids(&conn, 200)
    } else {
        return (
            StatusCode::BAD_REQUEST,
            "ÃÂ½Ã‘Æ’ÃÂ¶ÃÂµÃÂ½ ids ÃÂ¸ÃÂ»ÃÂ¸ all_pending",
        )
            .into_response();
    };
    let ids: Vec<_> = ids.into_iter().take(200).collect();

    let client = match probe_client() {
        Ok(c) => c,
        Err(e) => return AppError::Internal(e).into_response(),
    };
    let concurrency = state.cfg.probe_concurrency.clamp(1, 8);

    let jobs: Vec<(String, String, String)> = {
        let conn = state
            .db
            .lock()
            .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
        ids.iter()
            .filter_map(|id| db::keys::get_for_probe(&conn, id))
            .collect()
    };
    let jobs_total = jobs.len();

    PROBE_OK.store(0, Ordering::Relaxed);
    PROBE_DEAD.store(0, Ordering::Relaxed);
    PROBE_LIM.store(0, Ordering::Relaxed);

    // ÃÅ¸ÃÂ°Ã‘â‚¬ÃÂ°ÃÂ»ÃÂ»ÃÂµÃÂ»Ã‘Å’ÃÂ½ÃÂ¾Ã‘ÂÃ‘â€šÃ‘Å’ 8 (SPEC Ã‚Â§7): ÃÂ¾ÃÂºÃÂ½ÃÂ¾ ÃÂ·ÃÂ°ÃÂ´ÃÂ°Ã‘â€¡ Ã‘â€¡ÃÂµÃ‘â‚¬ÃÂµÃÂ· JoinSet.
    let mut set = tokio::task::JoinSet::new();
    for chunk in jobs.chunks(concurrency.max(1)) {
        for (id, provider, secret) in chunk {
            let id = id.clone();
            let provider = provider.clone();
            let secret = secret.clone();
            let st = state.clone();
            let cl = client.clone();
            set.spawn(async move { run_one_probe(&cl, &st, &id, &provider, &secret).await });
        }
        // ÃÅ¾ÃÂºÃÂ½ÃÂ¾ ÃÂ¸ÃÂ· 8: ÃÂ¶ÃÂ´Ã‘â€˜ÃÂ¼ ÃÂ·ÃÂ°ÃÂ²ÃÂµÃ‘â‚¬Ã‘Ë†ÃÂµÃÂ½ÃÂ¸Ã‘Â Ã‘â€šÃÂµÃÂºÃ‘Æ’Ã‘â€°ÃÂµÃÂ³ÃÂ¾ Ã‘â€¡ÃÂ°ÃÂ½ÃÂºÃÂ° ÃÂ¿ÃÂµÃ‘â‚¬ÃÂµÃÂ´ Ã‘ÂÃÂ»ÃÂµÃÂ´Ã‘Æ’Ã‘Å½Ã‘â€°ÃÂ¸ÃÂ¼.
        while set.join_next().await.is_some() {}
    }

    (
        StatusCode::OK,
        Json(json!({
            "probed": jobs_total,
            "ok": PROBE_OK.load(Ordering::Relaxed),
            "dead": PROBE_DEAD.load(Ordering::Relaxed),
            "limited": PROBE_LIM.load(Ordering::Relaxed),
        })),
    )
        .into_response()
}

/// ÃÅ¾ÃÂ´ÃÂ½ÃÂ° ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ±ÃÂ° + ÃÂ·ÃÂ°ÃÂ¿ÃÂ¸Ã‘ÂÃ‘Å’ Ã‘â‚¬ÃÂµÃÂ·Ã‘Æ’ÃÂ»Ã‘Å’Ã‘â€šÃÂ°Ã‘â€šÃÂ° ÃÂ² Ãâ€˜Ãâ€.
/// Одна проба + запись результата в БД.
pub(crate) async fn run_one_probe(
    client: &reqwest::Client,
    state: &WebState,
    id: &str,
    provider: &str,
    secret: &str,
) {
    let result = match provider {
        "deepseek" => {
            crate::probe::deepseek::probe(client, "https://api.deepseek.com", secret).await
        }
        "zai" => {
            crate::probe::zai::probe(
                client,
                &["https://api.z.ai", "https://open.bigmodel.cn"],
                secret,
            )
            .await
        }
        other => {
            tracing::warn!("probe {id}: ÃÂ½ÃÂµÃÂ¸ÃÂ·ÃÂ²ÃÂµÃ‘ÂÃ‘â€šÃÂ½Ã‘â€¹ÃÂ¹ ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂ°ÃÂ¹ÃÂ´ÃÂµÃ‘â‚¬ {other}");
            return;
        }
    };
    match result {
        Ok(r) => {
            let prev_tier = {
                let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
                db::keys::tier_source(&conn, id).0
            };
            let source_url = {
                let conn = state.db.lock().unwrap_or_else(|e| e.into_inner());
                db::keys::tier_source(&conn, id).1
            };
            let mask = db::keys::mask_of(&state.db, id);
            tracing::info!(
                "probe {id} {provider} {mask}: tier={} status={} err={:?}",
                r.tier,
                r.status,
                r.last_error
                    .as_deref()
                    .map(|s| s.chars().take(80).collect::<String>())
            );
            match r.status {
                "ok" => PROBE_OK.fetch_add(1, Ordering::Relaxed),
                "dead" => PROBE_DEAD.fetch_add(1, Ordering::Relaxed),
                "limited" => PROBE_LIM.fetch_add(1, Ordering::Relaxed),
                _ => 0,
            };
            let conn = state
                .db
                .lock()
                .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
            db::keys::record_probe(
                &conn,
                id,
                r.tier,
                r.status,
                r.last_error.as_deref(),
                r.balance_json.as_deref(),
                r.fail,
            );
            // Живой ключ с балансом (rich) или рабочий free: уведомляем один раз,
            // при первом переходе в этот тир. Ключ сразу в пуле шлюза.
            let money = r.status == "ok" && matches!(r.tier, "rich" | "free");
            if money && prev_tier != r.tier {
                let evidence = r
                    .balance_json
                    .as_deref()
                    .or(r.last_error.as_deref())
                    .unwrap_or("HTTP 200");
                crate::notify::fire(
                    &state.cfg,
                    crate::notify::key_message(provider, r.tier, secret, evidence, &source_url),
                );
                crate::journal::event(
                    "живой_ключ",
                    &[
                        ("provider", provider.to_string()),
                        ("tier", r.tier.to_string()),
                    ],
                );
            }
        }
        Err(e) => {
            // ÃÂ¡ÃÂµÃ‘â€šÃÂµÃÂ²ÃÂ°Ã‘Â ÃÂ¾Ã‘Ë†ÃÂ¸ÃÂ±ÃÂºÃÂ° ÃÂ¿Ã‘â‚¬ÃÂ¾ÃÂ±Ã‘â€¹: ÃÂºÃ‘Æ’ÃÂ»ÃÂ´ÃÂ°Ã‘Æ’ÃÂ½, ÃÂºÃÂ»Ã‘Å½Ã‘â€¡ ÃÂ¶ÃÂ¸ÃÂ².
            let conn = state
                .db
                .lock()
                .expect("ÃÂ±ÃÂ»ÃÂ¾ÃÂºÃÂ¸Ã‘â‚¬ÃÂ¾ÃÂ²ÃÂºÃÂ° Ãâ€˜Ãâ€");
            db::keys::record_probe(
                &conn,
                id,
                "unknown",
                "cooling",
                Some(&format!("{e:#}")),
                None,
                true,
            );
        }
    }
}

#[allow(clippy::too_many_lines)]
pub fn router(state: WebState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/", get(panel_index))
        .route("/panel", get(panel_index))
        .route("/ui/style.css", get(panel_style))
        .route("/ui/app.js", get(panel_app_js))
        .route("/admin/status", get(admin_status))
        .route("/admin/action", post(admin_action))
        .route("/admin/sources", get(admin_sources))
        .route("/admin/source/:id/toggle", post(admin_source_toggle))
        .route("/admin/run/:id", post(admin_run))
        .route("/admin/extract", post(admin_extract))
        .route("/admin/candidates", get(admin_candidates))
        .route("/admin/probe", post(admin_probe))
        .route("/admin/keys", get(admin_keys_view))
        .merge(cycle::routes())
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ))
        .with_state(state)
}
