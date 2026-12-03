//! Сырые находки (hits): вставка с дедупликацией, обход и смена stage.

use crate::dedupe::raw_hash;
use crate::ids::new_id;
use crate::sources::RawHit;

/// Вставить находки источника. `INSERT OR IGNORE` по UNIQUE raw_hash.
/// Возвращает число реально вставленных строк.
pub fn insert_raw(
    conn: &rusqlite::Connection,
    source: &str,
    dork: &str,
    hits: &[RawHit],
    now_ms: u64,
) -> usize {
    let mut inserted = 0usize;
    let mut stmt = match conn.prepare_cached(
        "INSERT OR IGNORE INTO hits \
         (id, source, dork, url, title, snippet, found_at, raw_hash, stage) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'raw')",
    ) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("hits insert prepare: {e}");
            return 0;
        }
    };
    for h in hits {
        let hash = raw_hash(source, &h.url);
        match stmt.execute(rusqlite::params![
            new_id(),
            source,
            dork,
            h.url,
            h.title,
            h.snippet,
            now_ms as i64,
            hash
        ]) {
            Ok(n) if n > 0 => inserted += 1,
            Ok(_) => {} // дубликат — пропущен СУБД
            Err(e) => tracing::error!("hits insert {}: {e}", h.url),
        }
    }
    inserted
}

/// До `limit` самых свежих hits в stage='raw': (id, url).
pub fn list_raw(conn: &rusqlite::Connection, limit: u32) -> Vec<(String, String)> {
    let mut stmt = match conn
        .prepare("SELECT id, url FROM hits WHERE stage='raw' ORDER BY found_at DESC LIMIT ?1")
    {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("hits list_raw: {e}");
            return Vec::new();
        }
    };
    stmt.query_map([limit], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })
    .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
    .unwrap_or_default()
}

/// Перевести hit на следующий stage: extracted|skipped|probing|done.
pub fn set_stage(conn: &rusqlite::Connection, id: &str, stage: &str) {
    if let Err(e) = conn.execute("UPDATE hits SET stage=?1 WHERE id=?2", [stage, id]) {
        tracing::error!("hits set_stage {id}: {e}");
    }
}

/// Есть ли уже hit с таким URL (дедуп-подсчёт).
pub fn count_by_url(conn: &rusqlite::Connection, url: &str) -> i64 {
    conn.query_row("SELECT count(*) FROM hits WHERE url=?1", [url], |r| {
        r.get(0)
    })
    .unwrap_or(0)
}

/// Сниппеты свежих raw-hits: (id, url, snippet) — extract без скачивания страниц.
pub fn raw_snippets(conn: &rusqlite::Connection, limit: u32) -> Vec<(String, String, String)> {
    let mut stmt = match conn.prepare(
        "SELECT id, url, snippet FROM hits \
         WHERE stage='raw' AND snippet IS NOT NULL AND length(snippet)>0 \
         ORDER BY found_at DESC LIMIT ?1",
    ) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    stmt.query_map([limit], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })
    .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
    .unwrap_or_default()
}
