//! Сборка markdown-отчёта по ключам и воронке: `data/reports/YYYYMMDD-HHMMSS.md`
//! + перезаписываемая копия `data/reports/latest.md`.
//!
//! Ключи в отчёте ПОЛНЫЕ — файл лежит только в `data/` (в `.gitignore`), наружу не отдаётся.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::time;

/// Директория отчётов по умолчанию.
pub const REPORTS_DIR: &str = "data/reports";

#[derive(Debug, Clone)]
struct KeyRow {
    provider: String,
    secret: String,
    tier: String,
    status: String,
    source: Option<String>,
    source_url: Option<String>,
    balance_json: Option<String>,
    fails: i64,
    found_at: i64,
    last_probe_at: Option<i64>,
}

/// Ячейка таблицы: экранировать трубы и переводы строк.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn fmt_when(ms: Option<i64>) -> String {
    match ms {
        Some(v) if v > 0 => time::fmt_ts(v as u64),
        _ => "-".to_string(),
    }
}

fn load_keys(conn: &rusqlite::Connection, where_clause: &str) -> Vec<KeyRow> {
    let sql = format!(
        "SELECT provider, secret, tier, status, source, source_url, \
         balance_json, fails, found_at, last_probe_at FROM keys WHERE {where_clause} \
         ORDER BY (source='farm'), provider, found_at"
    );
    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("report: запрос ключей ({where_clause}): {e}");
            return Vec::new();
        }
    };
    stmt.query_map([], |r| {
        Ok(KeyRow {
            provider: r.get(0)?,
            secret: r.get(1)?,
            tier: r.get(2)?,
            status: r.get(3)?,
            source: r.get(4)?,
            source_url: r.get(5)?,
            balance_json: r.get(6)?,
            fails: r.get(7)?,
            found_at: r.get::<_, Option<i64>>(8)?.unwrap_or(0),
            last_probe_at: r.get(9)?,
        })
    })
    .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
    .unwrap_or_default()
}

/// Для deepseek: число `total_balance` из JSON пробы (рекурсивно).
fn find_total_balance(v: &Value) -> Option<String> {
    match v {
        Value::Object(m) => {
            if let Some(t) = m.get("total_balance") {
                if let Some(n) = t.as_f64() {
                    return Some(format!("{n}"));
                }
                if let Some(s) = t.as_str() {
                    if !s.trim().is_empty() {
                        return Some(s.trim().to_string());
                    }
                }
            }
            m.values().find_map(find_total_balance)
        }
        Value::Array(a) => a.iter().find_map(find_total_balance),
        _ => None,
    }
}

/// Доказательство баланса для rich-ключа.
fn rich_evidence(k: &KeyRow) -> String {
    let body = k.balance_json.clone().unwrap_or_default();
    if k.provider == "deepseek" {
        let parsed = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| find_total_balance(&v));
        return parsed
            .unwrap_or_else(|| format!("тело: {}", crate::probe::truncate(body.trim(), 200)));
    }
    // zai: сырой хвост тела пробы до 200 символов.
    crate::probe::truncate(body.trim(), 200)
}

/// Одна строка таблицы ключей.
fn key_table_row(k: &KeyRow, evidence: &str, farm_mark: bool) -> String {
    let mark = if farm_mark {
        " **(свой резерв)**"
    } else {
        ""
    };
    let url = k
        .source_url
        .clone()
        .map(|u| cell(u.trim()))
        .unwrap_or_else(|| "-".into());
    format!(
        "| {} | `{}` | {}{} | {} | {} | {} | {} |\n",
        cell(&k.provider),
        cell(&k.secret),
        cell(&k.tier),
        mark,
        cell(evidence),
        fmt_when(Some(k.found_at)),
        url,
        fmt_when(k.last_probe_at)
    )
}

/// Воронка по одному источнику (pub(crate) для теста).
#[derive(Debug, Default, PartialEq)]
pub struct FunnelRow {
    pub source: String,
    pub raw_hits: i64,
    pub candidates: i64,
    pub probed: i64,
    pub ok: i64,
    pub dead: i64,
    pub empty: i64,
    pub limited: i64,
}

/// Воронка: hits → кандидаты → пробы на источник. Источники из `sources` тоже включаются.
pub fn funnel_rows(conn: &rusqlite::Connection) -> Vec<FunnelRow> {
    let mut map = std::collections::BTreeMap::new();

    fn push_default(
        map: &mut std::collections::BTreeMap<String, FunnelRow>,
        src: String,
    ) -> &mut FunnelRow {
        let row = map.entry(src.clone()).or_default();
        if row.source.is_empty() {
            row.source = src;
        }
        row
    }

    // raw hits
    if let Ok(mut st) = conn.prepare("SELECT source, count(*) FROM hits GROUP BY source") {
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?.unwrap_or_else(|| "?".into()),
                r.get::<_, i64>(1)?,
            ))
        });
        for (src, n) in rows.into_iter().flatten().flatten() {
            push_default(&mut map, src).raw_hits = n;
        }
    }

    // кандидаты и исходы проб: пробы = все, кроме ещё не тронутых (pending)
    let sql = "SELECT source, count(*), \
               sum(CASE WHEN status='ok' THEN 1 ELSE 0 END), \
               sum(CASE WHEN status='dead' THEN 1 ELSE 0 END), \
               sum(CASE WHEN tier='empty' THEN 1 ELSE 0 END), \
               sum(CASE WHEN status='limited' THEN 1 ELSE 0 END), \
               sum(CASE WHEN status='pending' THEN 1 ELSE 0 END) \
               FROM keys GROUP BY source";
    if let Ok(mut st2) = conn.prepare(sql) {
        if let Ok(rows) = st2.query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?.unwrap_or_else(|| "?".into()),
                r.get::<_, i64>(1)?,
                r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                r.get::<_, Option<i64>>(6)?.unwrap_or(0),
            ))
        }) {
            for (src, candidates, ok, dead, empty_tier, limited, pending) in rows.flatten() {
                let row = push_default(&mut map, src);
                row.candidates = candidates;
                row.ok = ok;
                row.dead = dead;
                row.empty = empty_tier;
                row.limited = limited;
                row.probed = candidates - pending.min(candidates);
            }
        }
    }

    // источники без находок — чтобы состояние было видно в отчёте
    if let Ok(mut st3) = conn.prepare("SELECT id FROM sources") {
        if let Ok(rows) = st3.query_map([], |r| r.get::<_, String>(0)) {
            for id in rows.flatten() {
                push_default(&mut map, id);
            }
        }
    }

    map.into_values().collect()
}

struct SourceState {
    state: String,
    pause_until: i64,
    last_error: Option<String>,
    enabled: i64,
}

fn load_source_states(
    conn: &rusqlite::Connection,
) -> std::collections::BTreeMap<String, SourceState> {
    conn.prepare("SELECT id, state, pause_until, last_error, enabled FROM sources")
        .and_then(|mut st| {
            st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    SourceState {
                        state: r.get(1)?,
                        pause_until: r.get(2)?,
                        last_error: r.get(3)?,
                        enabled: r.get(4)?,
                    },
                ))
            })
            .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
        })
        .map(|rows| rows.into_iter().collect())
        .unwrap_or_default()
}

/// Раздел «ЧТО УЛУЧШАТЬ»: текстовые рекомендации по данным, ничего не выдумывая.
fn improvement_notes(
    funnel: &[FunnelRow],
    states: &std::collections::BTreeMap<String, SourceState>,
    all_keys: &[KeyRow],
) -> Vec<String> {
    let mut notes = Vec::new();

    for f in funnel {
        let disabled = states
            .get(&f.source)
            .map(|s| s.enabled == 0)
            .unwrap_or(false);
        if disabled {
            notes.push(format!(
                "источник **{}** выключен —(raw_find не учитывается), включить для масштаба",
                f.source
            ));
        }
    }

    // Хорошие сырые страницы, но ноль кандидатов (кроме пустых источников вообще).
    for f in funnel {
        if f.raw_hits >= 5 && f.candidates == 0 {
            notes.push(format!(
                "**{}**: raw-страниц много ({}), а кандидатов 0 — искать источник ключей глубже (дорки/страницы/сегменты)",
                f.source, f.raw_hits
            ));
        }
    }

    // Ошибки источников.
    for (id, s) in states {
        if let Some(err) = &s.last_error {
            notes.push(format!(
                "**{id}**: последняя ошибка «{}» — проверить доступность/капчу",
                crate::probe::truncate(cell(err.trim()).as_str(), 120)
            ));
        }
    }

    // Ключи с частыми фейлами.
    for k in all_keys
        .iter()
        .filter(|k| k.fails >= 3 && k.status != "dead")
    {
        notes.push(format!(
            "ключ {} ({}) — {} фейлов подряд, статус {}: перепробовать или выбросить",
            crate::extract::mask(&k.secret),
            k.provider,
            k.fails,
            k.status
        ));
    }

    // Самый результативный источник по живым ключам (farm — резерв, не источник для роста).
    let best = funnel
        .iter()
        .filter(|f| f.source != "farm")
        .max_by_key(|f| f.ok);
    if let Some(b) = best {
        if b.ok > 0 {
            notes.push(format!(
                "самый результативный источник сейчас — **{}**: живых ключей {} — наращивать его в первую очередь",
                b.source, b.ok
            ));
        }
    }

    if notes.is_empty() {
        notes.push("заметных проблем нет".to_string());
    }
    notes
}

const SOURCES_CAPS: [(&str, &str); 5] = [
    ("csdn", "800"),
    ("sov2ex", "800"),
    ("pojie", "400"),
    ("segmentfault", "400"),
    ("grepapp", "300+600"),
];

/// Собрать отчёт и записать `latest.md` + датированный файл. Возвращает путь датированного файла.
pub fn write_report(conn: &rusqlite::Connection) -> anyhow::Result<PathBuf> {
    write_report_to(conn, Path::new(REPORTS_DIR))
}

pub fn write_report_to(conn: &rusqlite::Connection, dir: &Path) -> anyhow::Result<PathBuf> {
    let now_ms = time::now_ms() as i64;
    let today = time::utc_day(now_ms as u64);

    // Суточный трафик.
    let traffic = conn
        .query_row(
            "SELECT requests, bytes FROM traffic WHERE day=?1",
            [&today],
            |r| {
                Ok((
                    r.get::<_, i64>(0).unwrap_or(0),
                    r.get::<_, i64>(1).unwrap_or(0),
                ))
            },
        )
        .unwrap_or((0, 0));

    // Счётчики по тирам и статусам.
    let counts = |col: &str| -> Vec<(String, i64)> {
        let sql = format!("SELECT {col}, count(*) FROM keys GROUP BY {col} ORDER BY 2 DESC");
        conn.prepare(&sql)
            .and_then(|mut st| {
                st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                    .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
            })
            .unwrap_or_default()
    };
    let tiers = counts("tier");
    let statuses = counts("status");

    // Свои ключи не считаются добычей: они живут отдельным разделом-резервом.
    let rich_keys = load_keys(
        conn,
        "tier='rich' AND status='ok' AND coalesce(source,'')<>'farm'",
    );
    let free_keys = load_keys(conn, "tier='free' AND coalesce(source,'')<>'farm'");
    let empty_keys = load_keys(conn, "tier='empty' AND coalesce(source,'')<>'farm'");
    let farm_keys = load_keys(conn, "source='farm' AND status='ok'");
    let all_keys = load_keys(conn, "coalesce(source,'')<>'farm'");

    let funnel = funnel_rows(conn);
    let states = load_source_states(conn);

    let total = all_keys.len();
    let alive = all_keys.iter().filter(|k| k.status == "ok").count();
    let caught_rich = rich_keys.len();
    let caught_free = free_keys.len();

    let mut out = String::with_capacity(8 * 1024);
    out.push_str("# Отчёт хантера\n\n");
    out.push_str(&format!("- время: {}\n", time::fmt_ts(now_ms as u64)));
    out.push_str("- режим: локальный цикл (автомат)\n");
    out.push_str(&format!(
        "- поймано с балансом: {caught_rich} · бесплатных: {caught_free} · свой резерв: {} (не в счёт)\n",
        farm_keys.len()
    ));
    out.push_str(&format!(
        "- суточный трафик: {} запросов, {:.3} МБ\n",
        traffic.0,
        traffic.1 as f64 / 1024.0 / 1024.0
    ));
    let tiers_s = tiers
        .iter()
        .map(|(t, n)| format!("{t}={n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let statuses_s = statuses
        .iter()
        .map(|(t, n)| format!("{t}={n}"))
        .collect::<Vec<_>>()
        .join(", ");
    out.push_str(&format!("- счётчики по тирам: {tiers_s}\n"));
    out.push_str(&format!(
        "- счётчики по статусам: {statuses_s}; всего ключей {total}, живых {alive}\n\n"
    ));

    // РАБОЧИЕ С БАЛАНСОМ (только пойманные)
    out.push_str("## ПОЙМАННЫЕ С БАЛАНСОМ\n\n");
    if rich_keys.is_empty() {
        out.push_str("_пусто_\n\n");
    } else {
        out.push_str("| провайдер | ключ | тир | баланс/доказательство | найден | источник URL | проверен |\n");
        out.push_str("|---|---|---|---|---|---|---|\n");
        for k in &rich_keys {
            let farm = false;
            out.push_str(&key_table_row(k, &rich_evidence(k), farm));
        }
        out.push('\n');
    }

    // БЕСПЛАТНЫЕ
    out.push_str("## БЕСПЛАТНЫЕ (без баланса)\n\n");
    if free_keys.is_empty() {
        out.push_str("_пусто_\n\n");
    } else {
        out.push_str(
            "| провайдер | ключ | тир | доказательство | найден | источник URL | проверен |\n",
        );
        out.push_str("|---|---|---|---|---|---|---|\n");
        for k in &free_keys {
            let ev = format!(
                "{} (источник: {})",
                crate::probe::truncate(
                    cell(k.balance_json.as_deref().unwrap_or("-").trim()).as_str(),
                    80
                ),
                k.source.clone().unwrap_or_else(|| "-".into())
            );
            out.push_str(&key_table_row(k, &ev, false));
        }
        out.push('\n');
    }

    // СВОЙ РЕЗЕРВ
    out.push_str("## СВОЙ РЕЗЕРВ (не в счёт)\n\n");
    if farm_keys.is_empty() {
        out.push_str("_пусто_\n\n");
    } else {
        out.push_str("| провайдер | ключ | тир | заметка |\n");
        out.push_str("|---|---|---|---|\n");
        for k in &farm_keys {
            out.push_str(&format!(
                "| {} | `{}` | {} | {}\n",
                cell(&k.provider),
                cell(&k.secret),
                cell(&k.tier),
                cell(&crate::probe::truncate(
                    k.balance_json.as_deref().unwrap_or("-"),
                    120
                ))
            ));
        }
        out.push('\n');
    }

    // ПУСТЫЕ
    out.push_str("## ПУСТЫЕ\n\n");
    if empty_keys.is_empty() {
        out.push_str("_пусто_\n\n");
    } else {
        out.push_str("| провайдер | маска | тир | источник URL |\n");
        out.push_str("|---|---|---|---|\n");
        for k in &empty_keys {
            let url = k
                .source_url
                .clone()
                .map(|u| cell(u.trim()))
                .unwrap_or_else(|| "-".into());
            out.push_str(&format!(
                "| {} | `{}` | empty | {} |\n",
                cell(&k.provider),
                cell(crate::extract::mask(&k.secret).as_str()),
                url
            ));
        }
        out.push('\n');
    }

    // ВОРОНКА ПО ИСТОЧНИКАМ
    out.push_str("## ВОРОНКА ПО ИСТОЧНИКАМ\n\n");
    out.push_str("| источник | raw hits | кандидаты | пробы | ok | dead | empty | limited | кап/сутки | состояние |\n");
    out.push_str("|---|---|---|---|---|---|---|---|---|---|\n");
    for f in &funnel {
        let cap = SOURCES_CAPS
            .iter()
            .find(|c| c.0 == f.source)
            .map(|c| c.1)
            .unwrap_or("-");
        let s = states.get(&f.source);
        let state = match s {
            None => "-".to_string(),
            Some(st) => {
                let mut parts = vec![st.state.clone()];
                if st.enabled == 0 {
                    parts.push("выключен".to_string());
                }
                if st.pause_until > now_ms {
                    parts.push("пауза".to_string());
                }
                parts.join(", ")
            }
        };
        let err = s
            .and_then(|st| st.last_error.clone())
            .map(|e| {
                format!(
                    " · err: {}",
                    crate::probe::truncate(cell(e.trim()).as_str(), 80)
                )
            })
            .unwrap_or_default();
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {}{err} |\n",
            cell(&f.source),
            f.raw_hits,
            f.candidates,
            f.probed,
            f.ok,
            f.dead,
            f.empty,
            f.limited,
            cap,
            state
        ));
    }
    out.push('\n');

    // ЧТО УЛУЧШАТЬ
    out.push_str("## ЧТО УЛУЧШАТЬ\n\n");
    for note in improvement_notes(&funnel, &states, &all_keys) {
        out.push_str(&format!("- {note}\n"));
    }
    out.push('\n');

    // Запись: датированный + latest.
    std::fs::create_dir_all(dir)?;
    let stamp = time::fmt_ts(now_ms as u64);
    let stamp = stamp.replace(['-', ' ', ':'], "");
    let path = dir.join(format!("{stamp}.md"));
    std::fs::write(&path, &out)?;
    std::fs::write(dir.join("latest.md"), &out)?;
    tracing::info!("отчёт записан: {}", path.display());
    Ok(path)
}
