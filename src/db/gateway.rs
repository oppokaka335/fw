//! A9: операции БД для шлюза — пул, учёт, свип, импорт ключей.

use serde::{Deserialize, Serialize};

/// Строка ключа для пула шлюза: только живые статусы (ok|cooling).
#[derive(Debug, Clone)]
pub struct PoolRow {
    pub id: String,
    pub provider: String,
    pub host: String,
    pub secret: String,
    pub tier: String,
    pub status: String,
    pub found_at: i64,
    pub expires_at: i64,
    pub cool_until: i64,
    pub fails: i64,
    pub source: Option<String>,
}

/// Живые ключи из БД для поднятия пула на старте (`ok` и `cooling`, не истёкшие).
pub fn load_pool_rows(conn: &rusqlite::Connection, now_ms: i64) -> Vec<PoolRow> {
    let mut stmt = match conn.prepare(
        "SELECT id, provider, host, secret, tier, status, found_at, expires_at, \
         cool_until, fails, source FROM keys \
         WHERE status IN ('ok','cooling') AND expires_at > ?1",
    ) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("load_pool_rows: {e}");
            return Vec::new();
        }
    };
    stmt.query_map([now_ms], |r| {
        Ok(PoolRow {
            id: r.get(0)?,
            provider: r.get(1)?,
            host: r.get(2)?,
            secret: r.get(3)?,
            tier: r.get(4)?,
            status: r.get(5)?,
            found_at: r.get::<_, u64>(6)? as i64,
            expires_at: r.get(7)?,
            cool_until: r.get(8)?,
            fails: r.get::<_, u64>(9)? as i64,
            source: r.get(10)?,
        })
    })
    .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
    .unwrap_or_else(|e| {
        tracing::error!("load_pool_rows map: {e}");
        Vec::new()
    })
}

/// Всё нужное для upstream-вызова: (provider, host, secret).
pub fn upstream_info(conn: &rusqlite::Connection, id: &str) -> Option<(String, String, String)> {
    conn.query_row(
        "SELECT provider, host, secret FROM keys WHERE id=?1",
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

/// Успешный запрос через шлюз: +1 запрос, +токены, last_ok_at, сброс фейлов.
pub fn record_success(conn: &rusqlite::Connection, id: &str, tokens: i64) {
    let now = crate::time::now_ms() as i64;
    if let Err(e) = conn.execute(
        "UPDATE keys SET requests=requests+1, tokens=tokens+?2, last_ok_at=?3, \
         fails=0, last_error=NULL WHERE id=?1",
        rusqlite::params![id, tokens.max(0), now],
    ) {
        tracing::error!("record_success {id}: {e}");
    }
}

/// Результат неудачного upstream-вызова шлюза: статус/тир/кулдаун/ошибка.
/// Третий фейл подряд убивает ключ в cooling (SPEC §8) — правило живёт в SQL.
pub fn record_failure(
    conn: &rusqlite::Connection,
    id: &str,
    status: &str,
    tier: Option<&str>,
    cool_until: Option<i64>,
    last_error: &str,
) -> bool {
    let now = crate::time::now_ms() as i64;
    let err = crate::probe::truncate(last_error, 1024);
    let res = conn.execute(
        "UPDATE keys SET \
         status = CASE WHEN ?2='cooling' AND fails+1 >= 3 THEN 'dead' ELSE ?2 END, \
         tier = coalesce(?3, tier), \
         cool_until = coalesce(?4, cool_until), \
         fails = fails + 1, last_error = ?5, last_probe_at = ?6 WHERE id = ?1",
        rusqlite::params![id, status, tier, cool_until, err, now],
    );
    match res {
        Ok(n) => n > 0,
        Err(e) => {
            tracing::error!("record_failure {id}: {e}");
            false
        }
    }
}

/// Свип пула: истёкшие по TTL → dead; истёкшие кулдауны → ok.
/// Возвращает (id переведённых в dead, id возвращённых из кулдауна).
pub fn sweep(conn: &rusqlite::Connection, now_ms: i64) -> (Vec<String>, Vec<String>) {
    let mut dead_ids = Vec::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT id FROM keys WHERE expires_at <= ?1 AND status IN ('ok','cooling')")
    {
        if let Ok(rows) = stmt.query_map([now_ms], |r| r.get::<_, String>(0)) {
            for r in rows.flatten() {
                dead_ids.push(r);
            }
        }
    }
    for id in &dead_ids {
        let _ = conn.execute("UPDATE keys SET status='dead' WHERE id=?1", [id]);
    }

    let mut revived_ids = Vec::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT id FROM keys WHERE status='cooling' AND cool_until <= ?1")
    {
        if let Ok(rows) = stmt.query_map([now_ms], |r| r.get::<_, String>(0)) {
            for r in rows.flatten() {
                revived_ids.push(r);
            }
        }
    }
    for id in &revived_ids {
        let _ = conn.execute(
            "UPDATE keys SET status='ok', cool_until=0 WHERE id=?1",
            rusqlite::params![id],
        );
    }
    (dead_ids, revived_ids)
}

/// Элемент импорта ключей (POST /admin/import).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportKey {
    pub provider: String,
    pub secret: String,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub models_json: Option<String>,
    #[serde(default)]
    pub balance_json: Option<String>,
    #[serde(default)]
    pub found_at: Option<i64>,
    #[serde(default)]
    pub expires_at: Option<i64>,
    /// `farm` — свой резерв (тратится последним), иначе `sync` (чужой, тратится первым).
    #[serde(default)]
    pub source: Option<String>,
}

/// Импорт батча ключей (до 200): апсерт по secret_sha. Присланный found_at
/// учитывается, только если он свежее существующего. Секреты не логируются.
/// Возвращает (inserted, updated, skipped).
#[allow(clippy::too_many_lines)]
pub fn import_batch(conn: &rusqlite::Connection, keys: &[ImportKey]) -> (usize, usize, usize) {
    use crate::extract::mask;
    use crate::extract::patterns::host_of;

    let now = crate::time::now_ms() as i64;
    let default_expires = now + 72 * 3600 * 1000;
    let mut inserted = 0usize;
    let mut updated = 0usize;
    let mut skipped = 0usize;

    for k in keys.iter().take(crate::gateway::IMPORT_LIMIT) {
        let secret = k.secret.trim();
        if secret.is_empty() || k.provider.trim().is_empty() {
            skipped += 1;
            continue;
        }
        let provider = k.provider.trim().to_string();
        let sha = crate::db::keys::secret_sha(&provider, secret);
        let host = k
            .host
            .clone()
            .filter(|h| !h.trim().is_empty())
            .unwrap_or_else(|| host_of(&provider).to_string());
        let tier = k.tier.clone().unwrap_or_else(|| "unknown".into());
        let status = k.status.clone().unwrap_or_else(|| "pending".into());
        let found_at = k.found_at.filter(|f| *f > 0).unwrap_or(now);
        let expires_at = k.expires_at.filter(|e| *e > 0).unwrap_or(default_expires);
        let source = k
            .source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("sync")
            .to_string();

        let existing: Option<(String, i64)> = conn
            .query_row(
                "SELECT id, found_at FROM keys WHERE secret_sha=?1",
                [&sha],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .ok();

        match existing {
            None => {
                let res = conn.execute(
                    "INSERT INTO keys (id, provider, host, secret, secret_sha, tier, status, \
                     rpm, concurrency, models_json, balance_json, found_at, expires_at, source) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,1,1,?8,?9,?10,?11,?12)",
                    rusqlite::params![
                        crate::ids::new_id(),
                        provider,
                        host,
                        secret,
                        sha,
                        tier,
                        status,
                        k.models_json,
                        k.balance_json,
                        found_at,
                        expires_at,
                        source
                    ],
                );
                match res {
                    Ok(_) => inserted += 1,
                    Err(e) => {
                        tracing::error!("import {}: {e}", mask(secret));
                        skipped += 1;
                    }
                }
            }
            Some((id, _old_found)) => {
                // Баланс/статус/срок обновляем всегда; found_at — только если свежее.
                let res = conn.execute(
                    "UPDATE keys SET tier=?2, status=?3, balance_json=?4, expires_at=?5, \
                     models_json=coalesce(?6, models_json), \
                     found_at=CASE WHEN ?7 > found_at THEN ?7 ELSE found_at END \
                     WHERE id=?1",
                    rusqlite::params![
                        id,
                        tier,
                        status,
                        k.balance_json,
                        expires_at,
                        k.models_json,
                        found_at
                    ],
                );
                match res {
                    Ok(_) => updated += 1,
                    Err(e) => {
                        tracing::error!("import update {}: {e}", mask(secret));
                        skipped += 1;
                    }
                }
            }
        }
    }
    (inserted, updated, skipped)
}
