//! Состояние источников: seed при миграции, чтение для панели.

use serde_json::{json, Value};

/// Seed записей источников при старте (`state='ok'`). Идемпотентно.
pub fn seed(conn: &rusqlite::Connection) {
    for id in [
        "csdn",
        "sov2ex",
        "pojie",
        "segmentfault",
        "grepapp",
        "github",
        "gitee",
    ] {
        let _ = conn.execute(
            "INSERT OR IGNORE INTO sources(id, enabled, state) VALUES(?1, 1, 'ok')",
            [id],
        );
    }
}

/// Все источники для панели.
pub fn list(conn: &rusqlite::Connection) -> Value {
    let mut stmt = match conn.prepare(
        "SELECT id, enabled, state, pause_until, ok_count, captcha_count, \
         raw_found, valid_found, last_run_at, last_error FROM sources ORDER BY id",
    ) {
        Ok(s) => s,
        Err(e) => return json!({"error": e.to_string()}),
    };
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "enabled": r.get::<_, i64>(1)? != 0,
                "state": r.get::<_, String>(2)?,
                "pause_until": r.get::<_, i64>(3)?,
                "ok_count": r.get::<_, i64>(4)?,
                "captcha_count": r.get::<_, i64>(5)?,
                "raw_found": r.get::<_, i64>(6)?,
                "valid_found": r.get::<_, i64>(7)?,
                "last_run_at": r.get::<_, Option<i64>>(8)?,
                "last_error": r.get::<_, Option<String>>(9)?,
            }))
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>());
    match rows {
        Ok(v) => Value::Array(v),
        Err(e) => json!({"error": e.to_string()}),
    }
}
