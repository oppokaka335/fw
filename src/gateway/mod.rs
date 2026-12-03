//! Публичный шлюз (A9): /v1/chat/completions, /v1/messages, /v1/models,
//! POST /admin/import. Авторизация Bearer GATEWAY_TOKEN; импорт — X-Sync-Token.
//!
//! Эталоны логики: `../../src/relay.js` (фейловер, учёт токенов), SPEC §8–9.

pub mod anthropic;
pub mod openai;

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_core::Stream;

use crate::config::Config;
use crate::db;
use crate::pool::{policy, KeyState, Pool};

/// Максимальное число попыток апстрима на один запрос (SPEC: максимум 5).
pub const MAX_ATTEMPTS: usize = 5;
/// Кулдаун после 429 — 5 минут (SPEC §8).
const COOL_429_MS: i64 = 5 * 60 * 1000;
/// Кулдаун при сетевой ошибке — 60 с.
const COOL_NET_MS: i64 = 60 * 1000;
/// Лимит импорта за раз.
pub const IMPORT_LIMIT: usize = 200;

type Db = Arc<Mutex<rusqlite::Connection>>;

#[derive(Clone)]
pub struct GatewayState {
    pub cfg: Arc<Config>,
    pub db: Db,
    pub pool: Arc<Pool>,
    pub http: reqwest::Client,
}

// ─── ответы-ошибки ──────────────────────────────────────────────────────────

fn err_json(status: StatusCode, kind: &str) -> Response {
    (status, Json(serde_json::json!({"error": {"type": kind}}))).into_response()
}

pub fn no_keys_response() -> Response {
    err_json(StatusCode::SERVICE_UNAVAILABLE, "no_keys")
}

fn unauthorized() -> Response {
    err_json(StatusCode::UNAUTHORIZED, "unauthorized")
}

fn bad_request(kind: &str) -> Response {
    err_json(StatusCode::BAD_REQUEST, kind)
}

// ─── auth ───────────────────────────────────────────────────────────────────

async fn gw_auth(State(state): State<GatewayState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    // /health публичен, /admin/import проверяет X-Sync-Token сам.
    if path == "/health" || path == "/admin/import" {
        return next.run(req).await;
    }
    let ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t == state.cfg.gateway_token)
        .unwrap_or(false);
    if ok {
        next.run(req).await
    } else {
        unauthorized()
    }
}

// ─── роутер ─────────────────────────────────────────────────────────────────

pub fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/chat/completions", post(chat_completions))
        .route("/v1/messages", post(messages))
        .route("/v1/models", get(models))
        .route("/admin/import", post(admin_import))
        .layer(middleware::from_fn_with_state(state.clone(), gw_auth))
        .with_state(state)
}

async fn health() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        r#"{"ok":true}"#,
    )
        .into_response()
}

async fn models() -> Response {
    let data: Vec<_> = openai::ALIASES
        .iter()
        .map(|id| serde_json::json!({"id": id, "object": "model", "owned_by": "fw"}))
        .collect();
    (
        StatusCode::OK,
        Json(serde_json::json!({"object": "list", "data": data})),
    )
        .into_response()
}

// ─── dispatch с фейловером (эталон relay.js) ────────────────────────────────

struct UpstreamOutcome {
    resp: reqwest::Response,
    key_id: String,
    key_provider: String,
}

enum DispatchError {
    /// Нет живых ключей вообще.
    NoKeys,
    /// Ключи есть, но все в кулдауне/исчерпаны.
    AllCooling { retry_after: u64 },
}

/// Прогнать запрос по пулу с фейловером до MAX_ATTEMPTS попыток.
async fn dispatch(
    state: &GatewayState,
    body: &serde_json::Value,
    want_deepseek: bool,
) -> Result<UpstreamOutcome, DispatchError> {
    let mut tried: Vec<String> = Vec::new();

    for _ in 0..MAX_ATTEMPTS {
        let exclude: Vec<&str> = tried.iter().map(String::as_str).collect();
        let Some(kv) = policy::pick_excluding(&state.pool, want_deepseek, &exclude) else {
            break;
        };
        let id = kv.id.clone();
        tried.push(id.clone());

        let info = {
            let conn = state.db.lock().expect("БД");
            db::gateway::upstream_info(&conn, &id)
        };
        let Some((provider, host, secret)) = info else {
            continue;
        };
        let mask = crate::extract::mask(&secret);
        let alias_model = body.get("model").and_then(|m| m.as_str()).unwrap_or("");

        let url = openai::chat_url(&provider, &host);
        let attempt_body = {
            let mut b = body.clone();
            b["model"] = serde_json::json!(
                openai::route(alias_model).map_or("", |r| r.upstream_model(&provider))
            );
            b
        };

        tracing::info!(
            "шлюз → {} {} ключ {}",
            provider,
            attempt_body["model"],
            mask
        );
        let send = state
            .http
            .post(&url)
            .bearer_auth(&secret)
            .json(&attempt_body)
            .send()
            .await;

        match send {
            Err(e) => {
                tracing::warn!("апстрим {provider}: сеть: {e}");
                cool_key(
                    state,
                    &id,
                    "cooling",
                    None,
                    Some(COOL_NET_MS),
                    &e.to_string(),
                    true,
                );
                continue;
            }
            Ok(resp) => {
                let status = resp.status().as_u16();
                match status {
                    200..=299 => {
                        return Ok(UpstreamOutcome {
                            resp,
                            key_id: id,
                            key_provider: provider,
                        });
                    }
                    429 => {
                        tracing::warn!("апстрим {provider}: 429, ключ в cooling");
                        cool_key(
                            state,
                            &id,
                            "cooling",
                            None,
                            Some(COOL_429_MS),
                            "HTTP 429",
                            true,
                        );
                        continue;
                    }
                    402 => {
                        // Пустой баланс: tier=empty, ключ остаётся живым.
                        tracing::warn!("апстрим {provider}: 402 → tier=empty");
                        cool_key(state, &id, "ok", Some("empty"), None, "HTTP 402", true);
                        continue;
                    }
                    401 | 403 => {
                        tracing::warn!("апстрим {provider}: {status} → dead");
                        cool_key(
                            state,
                            &id,
                            "dead",
                            None,
                            None,
                            &format!("HTTP {status}"),
                            true,
                        );
                        continue;
                    }
                    _ => {
                        let text = resp.text().await.unwrap_or_default();
                        tracing::warn!("апстрим {provider}: HTTP {status}");
                        cool_key(
                            state,
                            &id,
                            "cooling",
                            None,
                            None,
                            &format!(
                                "HTTP {status}: {}",
                                text.chars().take(300).collect::<String>()
                            ),
                            true,
                        );
                        continue;
                    }
                }
            }
        }
    }

    // Итог исчерпания попыток: различаем пустой пул и сплошной кулдаун.
    let now = crate::time::now_ms();
    let (alive, min_cool) = state.pool.gateway_stats(now);
    if alive == 0 {
        return Err(DispatchError::NoKeys);
    }
    let retry_after = if min_cool > now {
        (min_cool - now).div_ceil(1000)
    } else {
        60
    };
    Err(DispatchError::AllCooling { retry_after })
}

/// Обновить статус ключа в БД и в пуле. При cooling считается фейл; третий
/// фейл подряд переводит ключ в dead в БД (SPEC §8), тогда и в памяти dead.
fn cool_key(
    state: &GatewayState,
    id: &str,
    status: &str,
    tier: Option<&str>,
    cool_ms: Option<i64>,
    err: &str,
    count_fail: bool,
) {
    let cool_until = cool_ms.map(|ms| crate::time::now_ms() as i64 + ms);
    let final_status = if count_fail {
        let conn = state.db.lock().expect("БД");
        db::gateway::record_failure(&conn, id, status, tier, cool_until, err);
        if status == "cooling" && row_is_dead(&conn, id) {
            "dead"
        } else {
            status
        }
    } else {
        let conn = state.db.lock().expect("БД");
        let _ = conn.execute(
            "UPDATE keys SET tier=coalesce(?2,tier), last_error=?3 WHERE id=?1",
            rusqlite::params![id, tier, crate::probe::truncate(err, 1024)],
        );
        status
    };
    state.pool.apply(
        id,
        final_status,
        tier,
        cool_until.map(|c| c as u64).unwrap_or(0),
    );
}

fn row_is_dead(conn: &rusqlite::Connection, id: &str) -> bool {
    conn.query_row("SELECT status='dead' FROM keys WHERE id=?1", [id], |r| {
        r.get::<_, i64>(0)
    })
    .map(|v| v != 0)
    .unwrap_or(false)
}

// ─── POST /v1/chat/completions ──────────────────────────────────────────────

async fn chat_completions(
    State(state): State<GatewayState>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let started = std::time::Instant::now();
    let alias = body.get("model").and_then(|m| m.as_str()).unwrap_or("");
    let Some(route) = openai::route(alias) else {
        return bad_request("bad_model");
    };

    let outcome = match dispatch(&state, &body, route.want_deepseek).await {
        Ok(o) => o,
        Err(DispatchError::NoKeys) => return no_keys_response(),
        Err(DispatchError::AllCooling { retry_after }) => {
            return rate_limited(retry_after);
        }
    };

    let stream = body
        .get("stream")
        .and_then(|s| s.as_bool())
        .unwrap_or(false);
    if stream {
        return stream_openai(state, outcome, started);
    }

    let text = match outcome.resp.text().await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("апстрим: чтение ответа не удалось: {e}");
            return bad_gateway();
        }
    };
    let mut v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                "апстрим отдал не JSON: {e}; {}",
                text.chars().take(200).collect::<String>()
            );
            return bad_gateway();
        }
    };
    let tokens = v
        .pointer("/usage/total_tokens")
        .and_then(|t| t.as_i64())
        .unwrap_or(0);
    account_success(&state, &outcome.key_id, tokens);
    v["_route"] = serde_json::json!({
        "provider": outcome.key_provider,
        "key_id": outcome.key_id,
        "ms": started.elapsed().as_millis() as u64,
    });
    (StatusCode::OK, Json(v)).into_response()
}

fn rate_limited(retry_after: u64) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        Json(serde_json::json!({
            "error": {"type": "rate_limited"},
            "retry_after": retry_after.max(1),
        })),
    )
        .into_response()
}

fn bad_gateway() -> Response {
    err_json(StatusCode::BAD_GATEWAY, "upstream_bad_response")
}

/// Учёт успеха: requests+1, +токены, last_ok_at, fails=0, статус остаётся.
fn account_success(state: &GatewayState, key_id: &str, tokens: i64) {
    let conn = state.db.lock().expect("БД");
    db::gateway::record_success(&conn, key_id, tokens);
}

// ─── стриминг (сквозной, без полной буферизации) ────────────────────────────

/// Поток из mpsc-канала для axum Body.
struct RecvStream {
    rx: tokio::sync::mpsc::Receiver<Result<axum::body::Bytes, std::io::Error>>,
}

impl Stream for RecvStream {
    type Item = Result<axum::body::Bytes, std::io::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.rx).poll_recv(cx)
    }
}

/// Вытащить usage.total_tokens из SSE-строки, если он там есть.
fn extract_usage(line: &str) -> Option<i64> {
    let raw = line.strip_prefix("data:")?.trim();
    if raw.is_empty() || raw == "[DONE]" {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()?
        .pointer("/usage/total_tokens")?
        .as_i64()
}

/// Сквозной SSE-поток OpenAI c учётом токенов по финальному чанку usage.
fn stream_openai(
    state: GatewayState,
    up: UpstreamOutcome,
    started: std::time::Instant,
) -> Response {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(32);
    let conn = Arc::clone(&state.db);
    let key_id = up.key_id.clone();

    tokio::spawn(async move {
        let mut tokens = 0i64;
        let mut buf = String::new();
        let mut resp = up.resp;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    // Разбираем строки только ради учёта usage; клиенту летит как есть.
                    if let Ok(s) = std::str::from_utf8(&chunk) {
                        buf.push_str(s);
                        while let Some(pos) = buf.find('\n') {
                            let line: String = buf.drain(..=pos).collect();
                            if line.starts_with("data:") {
                                if let Some(t) = extract_usage(&line) {
                                    tokens = t;
                                }
                            }
                        }
                        if buf.len() > 64 * 1024 {
                            buf.clear();
                        }
                    }
                    if tx.send(Ok(chunk)).await.is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!("стрим: ошибка чтения апстрима: {e}");
                    break;
                }
            }
        }
        let ms = started.elapsed().as_millis() as u64;
        tracing::info!(
            "стрим завершён: ключ {}, токены {}, {} мс",
            key_id,
            tokens,
            ms
        );
        {
            let conn = conn.lock().expect("БД");
            db::gateway::record_success(&conn, &key_id, tokens);
        }
    });

    let body = Body::from_stream(RecvStream { rx });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(body)
        .unwrap_or_else(|_| no_keys_response())
}

// ─── POST /v1/messages (Anthropic ⇄ OpenAI) ────────────────────────────────

async fn messages(
    State(state): State<GatewayState>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let started = std::time::Instant::now();
    let alias = body
        .get("model")
        .and_then(|m| m.as_str())
        .unwrap_or("smart")
        .to_string();
    let Some(route) = openai::route(&alias) else {
        return bad_request("bad_model");
    };
    let conv = anthropic::anthropic_to_openai(&body);

    let outcome = match dispatch(&state, &conv, route.want_deepseek).await {
        Ok(o) => o,
        Err(DispatchError::NoKeys) => return no_keys_response(),
        Err(DispatchError::AllCooling { retry_after }) => {
            return rate_limited(retry_after);
        }
    };

    let stream = conv
        .get("stream")
        .and_then(|s| s.as_bool())
        .unwrap_or(false);
    if !stream {
        let text = match outcome.resp.text().await {
            Ok(t) => t,
            Err(_) => return bad_gateway(),
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return bad_gateway();
        };
        let tokens = v
            .pointer("/usage/total_tokens")
            .and_then(|t| t.as_i64())
            .unwrap_or(0);
        account_success(&state, &outcome.key_id, tokens);
        let mut msg = anthropic::openai_to_anthropic(&v, &alias);
        msg["_route"] = serde_json::json!({
            "provider": outcome.key_provider,
            "key_id": outcome.key_id,
            "ms": started.elapsed().as_millis() as u64,
        });
        return (StatusCode::OK, Json(msg)).into_response();
    }

    // Стриминг: OpenAI SSE → Anthropic SSE на лету (message_start /
    // content_block_delta / message_stop из чанков апстрима).
    let estimate: i64 = conv
        .get("messages")
        .and_then(|m| m.as_array())
        .map(|msgs| {
            msgs.iter()
                .filter_map(|m| m.get("content").and_then(|c| c.as_str()))
                .map(|c| c.len())
                .sum::<usize>()
        })
        .map(|chars| ((chars as f64) / 3.5).ceil() as i64)
        .unwrap_or(0);

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(32);
    let conn = Arc::clone(&state.db);
    let key_id = outcome.key_id.clone();
    tokio::spawn(async move {
        let mut cs = anthropic::AnthropicStream::new(&alias, estimate);
        let mut tokens_out = 0i64;
        let mut completion_len = 0usize;
        let mut buf = String::new();
        let mut resp = outcome.resp;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    let Ok(s) = std::str::from_utf8(&chunk) else {
                        continue;
                    };
                    buf.push_str(s);
                    let mut out: Vec<u8> = Vec::new();
                    while let Some(pos) = buf.find('\n') {
                        let line: String = buf.drain(..=pos).collect();
                        out.extend_from_slice(&cs.feed(&line));
                        if line.starts_with("data:") {
                            if let Some(t) = extract_usage(&line) {
                                tokens_out = t;
                            } else if let Some(delta) = line
                                .strip_prefix("data:")
                                .and_then(|r| {
                                    serde_json::from_str::<serde_json::Value>(r.trim()).ok()
                                })
                                .and_then(|v| v.pointer("/choices/0/delta/content").cloned())
                                .and_then(|d| d.as_str().map(str::to_string))
                            {
                                completion_len += delta.len();
                            }
                        }
                    }
                    if !out.is_empty() && tx.send(Ok(out.into())).await.is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!("anthropic-стрим: апстрим оборвался: {e}");
                    break;
                }
            }
        }
        let est_out = ((completion_len as f64) / 3.5).ceil() as i64;
        let tail = cs.finish(est_out);
        let _ = tx.send(Ok(tail.into())).await;
        {
            let conn = conn.lock().expect("БД");
            db::gateway::record_success(&conn, &key_id, tokens_out.max(est_out));
        }
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(RecvStream { rx }))
        .unwrap_or_else(|_| no_keys_response())
}

// ─── POST /admin/import ─────────────────────────────────────────────────────

#[derive(serde::Deserialize)]
struct ImportBody {
    keys: Vec<db::gateway::ImportKey>,
}

async fn admin_import(
    State(state): State<GatewayState>,
    headers: axum::http::HeaderMap,
    body: Result<Json<ImportBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let provided = headers
        .get("x-sync-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if state.cfg.sync_token.is_empty() || provided != state.cfg.sync_token {
        return unauthorized();
    }
    let Json(body) = match body {
        Ok(b) => b,
        Err(_) => return bad_request("bad_json"),
    };
    if body.keys.is_empty() {
        return bad_request("empty_batch");
    }
    if body.keys.len() > IMPORT_LIMIT {
        return bad_request("too_many_keys");
    }

    let result = {
        let conn = state.db.lock().expect("БД");
        db::gateway::import_batch(&conn, &body.keys)
    };
    reload_pool(&state);
    tracing::info!(
        "импорт ключей: вставлено {}, обновлено {}, пропущено {}",
        result.0,
        result.1,
        result.2
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "inserted": result.0,
            "updated": result.1,
            "skipped": result.2,
        })),
    )
        .into_response()
}

// ─── пул: загрузка и свип ───────────────────────────────────────────────────

/// Поднять пул из БД (статусы ok|cooling, не истёкшие).
pub fn reload_pool(state: &GatewayState) {
    let now = crate::time::now_ms() as i64;
    let rows = {
        let conn = state.db.lock().expect("БД");
        db::gateway::load_pool_rows(&conn, now)
    };
    let states = rows.into_iter().map(pool_row_to_state);
    state.pool.reload(states);
    tracing::debug!("пул перечитан: {} записей", state.pool.len_memory());
}

fn pool_row_to_state(r: db::gateway::PoolRow) -> KeyState {
    KeyState {
        id: r.id,
        provider: r.provider,
        tier: r.tier,
        status: r.status,
        found_at: r.found_at.max(0) as u64,
        expires_at: r.expires_at.max(0) as u64,
        cool_until: r.cool_until.max(0) as u64,
        fails: r.fails.max(0) as u32,
        source: r.source,
    }
}

/// Фоновый свип каждые 15 с (только в режимах gateway/all): снимает мёртвые,
/// возвращает ожившие и перечитывает пул — новые ключи доступны шлюзу сразу.
pub async fn sweep_loop(state: GatewayState, stop: Arc<AtomicBool>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(15));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    while !stop.load(Ordering::Relaxed) {
        ticker.tick().await;
        let now = crate::time::now_ms() as i64;
        let (dead, revived) = {
            let conn = state.db.lock().expect("БД");
            db::gateway::sweep(&conn, now)
        };
        for id in &dead {
            state.pool.remove(id);
        }
        for id in &revived {
            state.pool.apply(id, "ok", None, 0);
        }
        if !dead.is_empty() || !revived.is_empty() {
            tracing::info!("свип пула: dead={}, оживших={}", dead.len(), revived.len());
        }
        reload_pool(&state);
    }
}
