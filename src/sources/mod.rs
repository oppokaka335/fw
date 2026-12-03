//! Источники: контракт Collector, SourceCtx, реестр.

pub mod csdn;
pub mod gitee;
pub mod github;
pub mod grepapp;
pub mod pacing;
pub mod pojie;
pub mod segmentfault;
pub mod sov2ex;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use crate::error::AppError;
use crate::time;

/// Блокирующее соединение БД за коротким мьютексом.
pub type Db = Arc<Mutex<rusqlite::Connection>>;

/// BoxFuture без внешних крейтов.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Находка источника до извлечения ключей.
#[derive(Debug, Clone)]
pub struct RawHit {
    pub url: String,
    pub title: Option<String>,
    pub snippet: Option<String>,
    /// Готовый текст документа (sov2ex отдаёт контент сразу) — скачивание не нужно.
    pub text: Option<String>,
}

impl RawHit {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: None,
            snippet: None,
            text: None,
        }
    }
}

/// Контекст одного запуска коллектора.
#[derive(Clone)]
pub struct SourceCtx {
    /// HTTP-клиент с браузерными заголовками по умолчанию.
    pub http: reqwest::Client,
    /// Текущий дорк (уже URL-кодировать не нужно — это делает запрос).
    pub dork: String,
    /// Лимит страниц поиска на дорк.
    pub max_pages: u32,
    /// Доступ к БД для учёта трафика/вставки находок.
    pub db: Db,
    /// Токен GitHub из конфига (может быть пустым — источник тогда в паузе).
    pub github_token: String,
    /// Токен Gitee из конфига.
    pub gitee_token: String,
}

/// Общий интерфейс сборщика источника.
pub trait Collector: Send + Sync {
    fn id(&self) -> &'static str;
    fn run_once<'a>(&'a self, ctx: &'a SourceCtx) -> BoxFuture<'a, Result<Vec<RawHit>, AppError>>;
}

/// Реестр источников: id → коллектор.
pub fn registry() -> HashMap<&'static str, Arc<dyn Collector>> {
    let mut m: HashMap<&'static str, Arc<dyn Collector>> = HashMap::new();
    m.insert("csdn", Arc::new(csdn::Csdn::new()));
    m.insert("sov2ex", Arc::new(sov2ex::Sov2ex::new()));
    m.insert("pojie", Arc::new(pojie::Pojie::new()));
    m.insert("segmentfault", Arc::new(segmentfault::SegmentFault::new()));
    m.insert("grepapp", Arc::new(grepapp::Grepapp::new()));
    m.insert("github", Arc::new(github::Github::new()));
    m.insert("gitee", Arc::new(gitee::Gitee::new()));
    m
}

/// Поставить источник на паузу до `until_ms` с текстом причины. Используется
/// источниками сами (rate limit / отсутствие токена), цикл читает pause_until.
pub fn pause_source(db: &Db, id: &str, msg: &str, until_ms: i64) {
    let now_ms = time::now_ms() as i64;
    let until = until_ms.max(now_ms);
    let conn = db.lock().expect("блокировка БД");
    let _ = conn.execute(
        "UPDATE sources SET state='pause', pause_until=?1, last_error=?2 WHERE id=?3",
        rusqlite::params![until, msg, id],
    );
    tracing::warn!("источник {id}: пауза до {until}: {msg}");
}

/// Дорки этапа A4: шесть общих для всех источников. Ротация по кругу.
pub const DORKS: [&str; 6] = [
    "sk-",
    "api.deepseek.com",
    "DEEPSEEK_API_KEY",
    "ZHIPU_API_KEY",
    "glm apikey",
    "bigmodel",
];

/// Записать находки в hits c дедупликацией; вернуть сколько реально вставлено.
/// Для hits с готовым `text` — сразу extract и вставка кандидатов (без скачивания),
/// stage ставится extracted/skipped; остальные идут в 'raw'.
/// `ttl_hours` — из конфига, для expires_at кандидатов.
pub fn store_hits(db: &Db, source: &str, dork: &str, hits: &[RawHit], ttl_hours: i64) -> usize {
    let now_ms = time::now_ms();
    let expires = now_ms as i64 + ttl_hours * 3600 * 1000;
    let mut inserted = 0usize;
    let conn = db.lock().expect("блокировка БД");
    for h in hits {
        let before = crate::db::hits::count_by_url(&conn, &h.url);
        crate::db::hits::insert_raw(&conn, source, dork, std::slice::from_ref(h), now_ms);
        if crate::db::hits::count_by_url(&conn, &h.url) > before {
            inserted += 1;
        }
        if let Some(text) = &h.text {
            // Готовый текст: извлекаем немедленно, скачивание не нужно.
            let cands = crate::extract::extract(text);
            let stage = if cands.is_empty() {
                "skipped"
            } else {
                "extracted"
            };
            for c in &cands {
                crate::db::keys::insert_candidate(&conn, c, now_ms as i64, expires, source, &h.url);
            }
            if let Ok((hit_id, _)) = conn.query_row(
                "SELECT id, url FROM hits WHERE source=?1 AND url=?2 ORDER BY found_at DESC LIMIT 1",
                rusqlite::params![source, h.url],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            ) {
                crate::db::hits::set_stage(&conn, &hit_id, stage);
                tracing::info!("doc {hit_id} ({source}): найдено {} → извлечено {} ({stage})", cands.len(), cands.len());
            }
        }
    }
    inserted
}

/// Обновить состояние источника после прогона.
pub fn update_source_state(db: &Db, source: &str, inserted: usize, error: Option<&str>) {
    let now_ms = time::now_ms() as i64;
    let conn = db.lock().expect("блокировка БД");
    match error {
        None => {
            let _ = conn.execute(
                "UPDATE sources SET last_run_at=?1, raw_found=raw_found+?2, \
                 ok_count=ok_count+1, last_error=NULL WHERE id=?3",
                rusqlite::params![now_ms, inserted as i64, source],
            );
        }
        Some(e) => {
            let _ = conn.execute(
                "UPDATE sources SET last_run_at=?1, last_error=?2 WHERE id=?3",
                rusqlite::params![now_ms, e, source],
            );
        }
    }
}
