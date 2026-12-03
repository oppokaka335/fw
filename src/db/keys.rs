//! CRUD ключей. На A2 — вставка кандидатов (status='pending', tier='unknown')
//! и выдача непроверенных кандидатов для панели.

use serde_json::{json, Value};

use crate::dedupe::fnv1a64;
use crate::extract::patterns::host_of;
use crate::extract::Candidate;
use crate::ids::new_id;

/// secret_sha = hex fnv1a64(provider + "\0" + secret); UNIQUE → дедуп между документами.
pub fn secret_sha(provider: &str, secret: &str) -> String {
    let mut buf = Vec::with_capacity(provider.len() + 1 + secret.len());
    buf.extend_from_slice(provider.as_bytes());
    buf.push(0);
    buf.extend_from_slice(secret.as_bytes());
    format!("{:016x}", fnv1a64(&buf))
}

/// Вставить кандидата в keys. Возвращает 1, если вставлен (не дубль), иначе 0.
pub fn insert_candidate(
    conn: &rusqlite::Connection,
    cand: &Candidate,
    found_at_ms: i64,
    expires_at_ms: i64,
    source: &str,
    source_url: &str,
) -> usize {
    // Секреты не логировать целиком — только маску.
    tracing::info!(
        "кандидат {} {} score={} из {}",
        cand.provider,
        crate::extract::mask(&cand.secret),
        cand.score,
        source_url
    );
    let n = conn.execute(
        "INSERT OR IGNORE INTO keys \
         (id, provider, host, secret, secret_sha, tier, status, rpm, concurrency, \
          found_at, expires_at, source, source_url) \
         VALUES (?1, ?2, ?3, ?4, ?5, 'unknown', 'pending', 1, 1, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            new_id(),
            cand.provider,
            host_of(cand.provider),
            cand.secret,
            secret_sha(cand.provider, &cand.secret),
            found_at_ms,
            expires_at_ms,
            source,
            source_url
        ],
    );
    match n {
        Ok(k) => k,
        Err(e) => {
            tracing::error!("keys insert_candidate: {e}");
            0
        }
    }
}

/// Непроверенные кандидаты для панели: только маски, лимит 100.
pub fn list_pending(conn: &rusqlite::Connection) -> Value {
    let mut stmt = match conn.prepare(
        "SELECT id, provider, secret, tier, status, source_url, found_at \
         FROM keys WHERE status='pending' ORDER BY found_at DESC LIMIT 100",
    ) {
        Ok(s) => s,
        Err(e) => return json!({"error": e.to_string()}),
    };
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, String>(0)?,
            "provider": r.get::<_, String>(1)?,
            // Полный секрет наружу не отдаём — только маска.
            "mask": crate::extract::mask(&r.get::<_, String>(2)?),
            "tier": r.get::<_, String>(3)?,
            "status": r.get::<_, String>(4)?,
            "source_url": r.get::<_, Option<String>>(5)?,
            "found_at": r.get::<_, Option<i64>>(6)?,
        }))
    });
    match rows.and_then(|rows| rows.collect::<Result<Vec<_>, _>>()) {
        Ok(v) => Value::Array(v),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Строка ключа к пробе: (id, provider, secret).
pub fn get_for_probe(conn: &rusqlite::Connection, id: &str) -> Option<(String, String, String)> {
    conn.query_row(
        "SELECT id, provider, secret FROM keys WHERE id=?1",
        [id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        },
    )
    .ok()
}

/// До `limit` id кандидатов на пробу (pending или cooling).
pub fn probeable_ids(conn: &rusqlite::Connection, limit: u32) -> Vec<String> {
    let mut stmt = match conn.prepare(
        "SELECT id FROM keys WHERE status IN ('pending','cooling') ORDER BY found_at LIMIT ?1",
    ) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    stmt.query_map([limit], |r| r.get::<_, String>(0))
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
        .unwrap_or_default()
}

/// Текущий тир и URL источника — чтобы понять, новый ли это ключ (не спамить).
pub fn tier_source(conn: &rusqlite::Connection, id: &str) -> (String, String) {
    conn.query_row(
        "SELECT tier, coalesce(source_url,'') FROM keys WHERE id=?1",
        [id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )
    .unwrap_or_else(|_| ("unknown".into(), String::new()))
}

/// Маска ключа по id (для логов).
pub fn mask_of(db: &Db, id: &str) -> String {
    let conn = db.lock().expect("блокировка БД");
    match conn.query_row("SELECT secret FROM keys WHERE id=?1", [id], |r| {
        r.get::<_, String>(0)
    }) {
        Ok(s) => crate::extract::mask(&s),
        Err(_) => "???".into(),
    }
}

use crate::sources::Db;

/// Строки ключей для панели: маски, тир, статус, причина отказа.
pub fn list_view(conn: &rusqlite::Connection, limit: u32) -> Value {
    let mut stmt = match conn.prepare(
        "SELECT id, provider, secret, tier, status, source_url, found_at, last_error \
         FROM keys ORDER BY found_at DESC LIMIT ?1",
    ) {
        Ok(s) => s,
        Err(e) => return json!({"error": e.to_string()}),
    };
    let rows = stmt.query_map([limit], |r| {
        Ok(json!({
            "id": r.get::<_, String>(0)?,
            "provider": r.get::<_, String>(1)?,
            "mask": crate::extract::mask(&r.get::<_, String>(2)?),
            "tier": r.get::<_, String>(3)?,
            "status": r.get::<_, String>(4)?,
            "source_url": r.get::<_, Option<String>>(5)?,
            "found_at": r.get::<_, Option<i64>>(6)?,
            "last_error": r.get::<_, Option<String>>(7)?
                .map(|e| e.chars().take(160).collect::<String>()),
        }))
    });
    match rows.and_then(|rows| rows.collect::<Result<Vec<_>, _>>()) {
        Ok(v) => Value::Array(v),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Записать результат пробы. Ключ НИКОГДА не удаляется; expires_at не трогаем.
pub fn record_probe(
    conn: &rusqlite::Connection,
    id: &str,
    tier: &str,
    status: &str,
    last_error: Option<&str>,
    balance_json: Option<&str>,
    fail: bool,
) -> bool {
    let now_ms = crate::time::now_ms() as i64;
    let sql = if fail {
        "UPDATE keys SET tier=?2, status=?3, last_error=?4, balance_json=?5, \
         last_probe_at=?6, fails=fails+1 WHERE id=?1"
    } else {
        "UPDATE keys SET tier=?2, status=?3, last_error=?4, balance_json=?5, \
         last_probe_at=?6, fails=0, last_ok_at=?6 WHERE id=?1"
    };
    match conn.execute(
        sql,
        rusqlite::params![id, tier, status, last_error, balance_json, now_ms],
    ) {
        Ok(n) => n > 0,
        Err(e) => {
            tracing::error!("record_probe {id}: {e}");
            false
        }
    }
}
