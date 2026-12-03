//! Продуктовый слой A6: бесконечный цикл (источники → extract → пробы → отчёт),
//! файловый журнал и ручки ПУСК/СТОП/ПРОГОН/ОТЧЁТ/журнал. Один исполнитель
//! одновременно (`busy`), флаг желания работать — `running`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use once_cell::sync::Lazy;
use serde_json::json;

use super::WebState;
use crate::error::AppError;
use crate::sources::SourceCtx;

/// Порядок обхода источников в круге.
pub(crate) const SOURCE_ORDER: [&str; 7] = [
    "csdn",
    "sov2ex",
    "pojie",
    "segmentfault",
    "grepapp",
    "github",
    "gitee",
];

/// Ротация дорков общего списка для цикла.
static CYCLE_DORK_IDX: AtomicUsize = AtomicUsize::new(0);
/// Ротация режимов grepapp для цикла.
static CYCLE_GREP_IDX: AtomicUsize = AtomicUsize::new(0);

static EXTRACT_FETCHER: Lazy<crate::fetch::Fetcher> = Lazy::new(crate::fetch::Fetcher::new);
const EXTRACT_BATCH: u32 = 25;

// ---------------------------------------------------------------- источник

fn next_common_dork() -> String {
    let i = CYCLE_DORK_IDX.fetch_add(1, Ordering::Relaxed);
    crate::sources::DORKS[i % crate::sources::DORKS.len()].to_string()
}

fn next_grep_dork() -> String {
    let i = CYCLE_GREP_IDX.fetch_add(1, Ordering::Relaxed);
    crate::sources::grepapp::MODES[i % crate::sources::grepapp::MODES.len()]
        .query
        .to_string()
}

/// Дорк для источника: у grepapp/github/gitee свои списки запросов.
fn next_dork_for(id: &str) -> String {
    match id {
        "grepapp" => next_grep_dork(),
        "github" => crate::sources::github::next_dork().to_string(),
        "gitee" => crate::sources::gitee::next_dork().to_string(),
        _ => next_common_dork(),
    }
}

struct SourceRun {
    dork: String,
    fetched: usize,
    inserted: usize,
}

/// Один прогон источника с ротацией дорка и записью находок. Логику источников не трогаем.
async fn run_source_once(state: &WebState, id: &str) -> Result<SourceRun, AppError> {
    let collector = state
        .registry
        .get(id)
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("источник {id} не зарегистрирован")))?;
    let dork = next_dork_for(id);
    let ctx = SourceCtx {
        http: reqwest::Client::new(),
        dork: dork.clone(),
        max_pages: 2,
        db: Arc::clone(&state.db),
        github_token: state.cfg.github_token.clone(),
        gitee_token: state.cfg.gitee_token.clone(),
    };
    let fetched = collector.run_once(&ctx).await?;
    let inserted =
        crate::sources::store_hits(&state.db, id, &dork, &fetched, state.cfg.key_ttl_hours);
    crate::sources::update_source_state(&state.db, id, inserted, None);
    Ok(SourceRun {
        dork,
        fetched: fetched.len(),
        inserted,
    })
}

// ---------------------------------------------------------------- extract

struct ExtractTotals {
    pages: usize,
    with_candidates: usize,
    candidates: usize,
    snippet_candidates: usize,
}

/// Батч извлечения по свежим raw-hits + snippet-extract. Логика та же, что в /admin/extract.
async fn extract_batch(state: &WebState) -> Result<ExtractTotals, AppError> {
    let ttl_hours = state.cfg.key_ttl_hours;
    let raw_batch = {
        let conn = state.db.lock().expect("блокировка БД");
        crate::db::hits::list_raw(&conn, EXTRACT_BATCH)
    };
    let snippets = {
        let conn = state.db.lock().expect("блокировка БД");
        crate::db::hits::raw_snippets(&conn, EXTRACT_BATCH)
    };

    let mut totals = ExtractTotals {
        pages: 0,
        with_candidates: 0,
        candidates: 0,
        snippet_candidates: 0,
    };

    // Snippet-извлечение без скачивания.
    {
        let now_ms = crate::time::now_ms() as i64;
        let expires = now_ms + ttl_hours * 3600 * 1000;
        let conn = state.db.lock().expect("блокировка БД");
        for (_id, url, snippet) in &snippets {
            for c in crate::extract::extract(snippet) {
                totals.snippet_candidates +=
                    crate::db::keys::insert_candidate(&conn, &c, now_ms, expires, "csdn", url);
            }
        }
    }

    for (hit_id, url) in &raw_batch {
        let text = match EXTRACT_FETCHER.get_text(&state.db, url).await {
            Ok(t) => t,
            Err(e @ AppError::Budget(_)) => return Err(e),
            Err(AppError::Internal(e)) => {
                tracing::warn!("extract: пропуск {url}: {e:#}");
                let conn = state.db.lock().expect("блокировка БД");
                crate::db::hits::set_stage(&conn, hit_id, "skipped");
                continue;
            }
            Err(e) => {
                tracing::warn!("extract: пропуск {url}: {e}");
                continue;
            }
        };
        totals.pages += 1;
        let candidates = crate::extract::extract(&text);
        if !candidates.is_empty() {
            let now_ms = crate::time::now_ms() as i64;
            let expires = now_ms + ttl_hours * 3600 * 1000;
            let conn = state.db.lock().expect("блокировка БД");
            for c in &candidates {
                totals.candidates +=
                    crate::db::keys::insert_candidate(&conn, c, now_ms, expires, "csdn", url);
            }
        }
        let stage = if candidates.is_empty() {
            "skipped"
        } else {
            "extracted"
        };
        {
            let conn = state.db.lock().expect("блокировка БД");
            crate::db::hits::set_stage(&conn, hit_id, stage);
        }
        if !candidates.is_empty() {
            totals.with_candidates += 1;
        }
    }
    Ok(totals)
}

// ---------------------------------------------------------------- пробы

#[derive(Default)]
struct ProbeTotals {
    probed: usize,
    ok: usize,
    dead: usize,
    limited: usize,
}

/// Проба всех pending-ключей (лимит 200), окно параллельности из конфига.
async fn probe_pending(state: &WebState) -> Result<ProbeTotals, AppError> {
    let ids: Vec<String> = {
        let conn = state.db.lock().expect("блокировка БД");
        crate::db::keys::probeable_ids(&conn, 200)
    };
    if ids.is_empty() {
        return Ok(ProbeTotals::default());
    }

    let client = super::probe_client()?;
    let concurrency = state.cfg.probe_concurrency.clamp(1, 8);

    let jobs: Vec<(String, String, String)> = {
        let conn = state.db.lock().expect("блокировка БД");
        ids.iter()
            .filter_map(|id| crate::db::keys::get_for_probe(&conn, id))
            .collect()
    };
    let mut totals = ProbeTotals {
        probed: jobs.len(),
        ..ProbeTotals::default()
    };

    static OK: AtomicUsize = AtomicUsize::new(0);
    static DEAD: AtomicUsize = AtomicUsize::new(0);
    static LIM: AtomicUsize = AtomicUsize::new(0);
    OK.store(0, Ordering::Relaxed);
    DEAD.store(0, Ordering::Relaxed);
    LIM.store(0, Ordering::Relaxed);

    let mut set = tokio::task::JoinSet::new();
    for chunk in jobs.chunks(concurrency.max(1)) {
        for (id, provider, secret) in chunk {
            let id = id.clone();
            let provider = provider.clone();
            let secret = secret.clone();
            let st = state.clone();
            let cl = client.clone();
            set.spawn(async move { super::run_one_probe(&cl, &st, &id, &provider, &secret).await });
        }
        while set.join_next().await.is_some() {}
    }

    totals.ok = OK.load(Ordering::Relaxed);
    totals.dead = DEAD.load(Ordering::Relaxed);
    totals.limited = LIM.load(Ordering::Relaxed);
    Ok(totals)
}

// ---------------------------------------------------------------- полный круг

/// Полный круг: все включённые источники → extract → пробы pending → отчёт.
/// При `respect_stop` каждый шаг проверяет флаг СТОП (не рвёт текущий шаг).
pub async fn run_full_cycle(state: &WebState, respect_stop: bool) -> Option<std::path::PathBuf> {
    journal_cycle_start(state);

    let enabled_ids: Vec<(String, bool, i64)> = {
        let conn = state.db.lock().expect("блокировка БД");
        SOURCE_ORDER
            .iter()
            .filter_map(|id| {
                conn.query_row(
                    "SELECT id, enabled, pause_until FROM sources WHERE id=?1",
                    [id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, i64>(1)? != 0,
                            r.get::<_, i64>(2)?,
                        ))
                    },
                )
                .ok()
            })
            .collect()
    };

    let now_ms = crate::time::now_ms() as i64;
    for (id, enabled, pause_until) in &enabled_ids {
        if respect_stop && !state.running.load(Ordering::Relaxed) {
            break;
        }
        if !enabled {
            crate::journal::event("источник_пропущен", &[("source", id.clone())]);
            continue;
        }
        if *pause_until > now_ms {
            crate::journal::event(
                "источник_пауза",
                &[("source", id.clone()), ("until", pause_until.to_string())],
            );
            continue;
        }
        crate::journal::event(
            "источник_старт",
            &[("source", id.clone()), ("dork_hint", "ротация".into())],
        );
        match run_source_once(state, id).await {
            Ok(run) => {
                tracing::info!(
                    "цикл {id}: fetched={} inserted={} dork={:?}",
                    run.fetched,
                    run.inserted,
                    run.dork
                );
                crate::journal::event(
                    "источник",
                    &[
                        ("source", id.clone()),
                        ("dork", run.dork),
                        ("raw", run.fetched.to_string()),
                        ("inserted", run.inserted.to_string()),
                    ],
                );
            }
            Err(AppError::Budget(m)) => {
                update_source_error(&state.db, id, &m);
                source_error_event(id, &format!("бюджет: {m}"));
            }
            Err(AppError::Internal(e)) => {
                let msg = format!("{e:#}");
                update_source_error(&state.db, id, &msg);
                source_error_event(id, &msg);
            }
            Err(AppError::Unauthorized(m)) => {
                update_source_error(&state.db, id, &m);
                source_error_event(id, &m);
            }
        }
    }

    if !respect_stop || state.running.load(Ordering::Relaxed) {
        match extract_batch(state).await {
            Ok(t) => {
                crate::journal::event(
                    "extract",
                    &[
                        ("pages", t.pages.to_string()),
                        ("with_cand", t.with_candidates.to_string()),
                        ("candidates", t.candidates.to_string()),
                        ("snippet", t.snippet_candidates.to_string()),
                    ],
                );
            }
            Err(AppError::Budget(m)) => {
                crate::journal::event("ошибка_extract", &[("err", m)]);
            }
            Err(e) => {
                crate::journal::event("ошибка_extract", &[("err", e.to_string())]);
            }
        }

        match probe_pending(state).await {
            Ok(t) => {
                crate::journal::event(
                    "пробы",
                    &[
                        ("probed", t.probed.to_string()),
                        ("ok", t.ok.to_string()),
                        ("dead", t.dead.to_string()),
                        ("limited", t.limited.to_string()),
                    ],
                );
            }
            Err(e) => {
                crate::journal::event("ошибка_проб", &[("err", e.to_string())]);
            }
        }
    }

    // Отчёт по завершении круга всегда.
    let report_path = {
        let conn = state.db.lock().expect("блокировка БД");
        crate::report::write_report(&conn)
    };
    let report_path = match report_path {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::error!("отчёт не собран: {e:#}");
            crate::journal::event("ошибка_отчёта", &[("err", e.to_string())]);
            None
        }
    };
    crate::journal::event(
        "отчёт",
        &[(
            "path",
            report_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "-".into()),
        )],
    );

    report_path
}

fn source_error_event(id: &str, msg: &str) {
    tracing::warn!("цикл {id}: ошибка источника: {msg}");
    crate::journal::event(
        "ошибка_источника",
        &[("source", id.into()), ("err", msg.into())],
    );
}

fn update_source_error(db: &crate::sources::Db, id: &str, msg: &str) {
    super::update_source_error(db, id, msg);
}

fn journal_cycle_start(state: &WebState) {
    let loop_mode = if state.running.load(Ordering::Relaxed) {
        "непрерывный"
    } else {
        "один круг"
    };
    crate::journal::event("цикл", &[("режим", loop_mode.into())]);
}

// ---------------------------------------------------------------- HTTP

/// Автостарт цикла при загрузке сервера (AUTO_START=1) — то же, что POST /admin/start.
pub fn start_loop(state: &WebState) {
    if state.running.load(Ordering::Relaxed) {
        return;
    }
    state.running.store(true, Ordering::Relaxed);
    if state.busy.swap(true, Ordering::Relaxed) {
        return;
    }
    crate::journal::event("старт_цикла", &[] as &[(&str, String)]);
    tracing::info!("AUTO_START: непрерывный цикл запущен при старте");
    run_loop(state.clone());
}

/// POST /admin/start — непрерывный цикл (повторный вызов ничего не ломает).
pub async fn admin_start(State(state): State<WebState>) -> Response {
    if state.running.load(Ordering::Relaxed) {
        return (StatusCode::OK, Json(json!({"running": true}))).into_response();
    }
    state.running.store(true, Ordering::Relaxed);
    if state.busy.swap(true, Ordering::Relaxed) {
        // Исполнитель занят ручным кругом — после его завершения подхватится цикл.
        return (
            StatusCode::OK,
            Json(json!({"queued": true, "note": "исполнитель занят, цикл начнётся после круга"})),
        )
            .into_response();
    }
    crate::journal::event("старт_цикла", &[] as &[(&str, String)]);
    tracing::info!("админ: ПУСК непрерывного цикла");
    run_loop(state);

    (StatusCode::OK, Json(json!({"started": true}))).into_response()
}

/// Непрерывный исполнитель: требует busy=true. По выходе снимает running и busy.
fn run_loop(state: WebState) {
    tokio::spawn(async move {
        loop {
            let path = run_full_cycle(&state, true).await;
            if let Ok(mut slot) = state.last_report.lock() {
                *slot = path;
            }
            if !state.running.load(Ordering::Relaxed) {
                break;
            }
            // Пауза между кругами тиками, чтобы СТОП сработал быстро.
            let pause = state.cfg.cycle_pause_secs.max(1);
            let mut waited = 0u64;
            while waited < pause && state.running.load(Ordering::Relaxed) {
                let tick = std::time::Duration::from_secs(5u64.min(pause - waited));
                tokio::time::sleep(tick).await;
                waited += tick.as_secs();
            }
        }
        state.running.store(false, Ordering::Relaxed);
        state.busy.store(false, Ordering::Relaxed);
        crate::journal::event("стоп_цикла", &[] as &[(&str, String)]);
        tracing::info!("админ: цикл остановлен");
    });
}

/// POST /admin/stop — снять флаг, текущий шаг завершится сам.
pub async fn admin_stop(State(state): State<WebState>) -> Response {
    let was = state.running.swap(false, Ordering::Relaxed);
    crate::journal::event("стоп", &[("был_цикл", was.to_string())]);
    tracing::info!("админ: СТОП");
    (StatusCode::OK, Json(json!({"stopping": true}))).into_response()
}

/// POST /admin/cycle — один полный круг прямо сейчас.
pub async fn admin_cycle(State(state): State<WebState>) -> Response {
    if state.busy.swap(true, Ordering::Relaxed) {
        return (
            StatusCode::CONFLICT,
            Json(json!({"running": true, "note": "исполнитель уже работает"})),
        )
            .into_response();
    }
    crate::journal::event("прогон_сейчас", &[] as &[(&str, String)]);
    tokio::spawn(async move {
        let path = run_full_cycle(&state, false).await;
        if let Ok(mut slot) = state.last_report.lock() {
            *slot = path;
        }
        // Если во время ручного круга нажали ПУСК — продолжаем непрерывно.
        if state.running.load(Ordering::Relaxed) {
            run_loop(state);
        } else {
            state.busy.store(false, Ordering::Relaxed);
        }
    });
    (StatusCode::OK, Json(json!({"started": true}))).into_response()
}

/// POST /admin/report — собрать отчёт немедленно.
pub async fn admin_report(State(state): State<WebState>) -> Response {
    let path = {
        let conn = state.db.lock().expect("блокировка БД");
        crate::report::write_report(&conn)
    };
    match path {
        Ok(p) => {
            if let Ok(mut slot) = state.last_report.lock() {
                *slot = Some(p.clone());
            }
            crate::journal::event("отчёт_ручной", &[("path", p.display().to_string())]);
            (
                StatusCode::OK,
                Json(json!({"path": p.display().to_string()})),
            )
                .into_response()
        }
        Err(e) => AppError::Internal(e).into_response(),
    }
}

/// GET /admin/report/latest — содержимое latest.md.
pub async fn admin_report_latest(State(_state): State<WebState>) -> Response {
    let body =
        std::fs::read_to_string(std::path::Path::new(crate::report::REPORTS_DIR).join("latest.md"));
    match body {
        Ok(text) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
            text,
        )
            .into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            "отчёт ещё не собран — нажмите ОТЧЁТ или запустите цикл",
        )
            .into_response(),
    }
}

/// GET /admin/journal?tail=N — последние N строк журнала.
pub async fn admin_journal(
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let n = params
        .get("tail")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(200)
        .clamp(1, 2000);
    let lines = crate::journal::tail(n);
    let text = lines.join("\n");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        text,
    )
        .into_response()
}

/// Маршруты продуктовой части.
pub fn routes() -> Router<WebState> {
    Router::new()
        .route("/admin/start", axum::routing::post(admin_start))
        .route("/admin/stop", axum::routing::post(admin_stop))
        .route("/admin/cycle", axum::routing::post(admin_cycle))
        .route("/admin/report", axum::routing::post(admin_report))
        .route(
            "/admin/report/latest",
            axum::routing::get(admin_report_latest),
        )
        .route("/admin/journal", axum::routing::get(admin_journal))
}
