//! Файловый журнал действий: `data/journal/YYYY-MM-DD.log`.
//! Имя файла — сутки в UTC от `crate::time::now_ms` (огрубление делением,
//! локальное смещение не изобретается — главное стабильность имени).
//! Падение журнала никогда не роняет вызывающий цикл.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::time;

/// Директория журнала по умолчанию (относительно рабочего каталога).
pub const JOURNAL_DIR: &str = "data/journal";

/// Значение поля: с пробелами — в кавычках, внутренние двойные кавычки заменяются.
fn quote_value(v: &str) -> String {
    let needs_quotes = v.is_empty() || v.chars().any(char::is_whitespace) || v.contains('"');
    if needs_quotes {
        format!("\"{}\"", v.replace('"', "'"))
    } else {
        v.to_string()
    }
}

/// Событие в журнал за сегодня (`data/journal/<день UTC>.log`).
/// Ошибки записи только логируются через tracing — падение журнала не роняет цикл.
pub fn event(kind: &str, fields: &[(&str, String)]) {
    if let Err(e) = write_to(Path::new(JOURNAL_DIR), kind, fields) {
        tracing::warn!("журнал: запись не удалась: {e}");
    }
}

/// Запись события в заданную директорию (для тестов).
pub fn write_to(dir: &Path, kind: &str, fields: &[(&str, String)]) -> std::io::Result<PathBuf> {
    let now_ms = time::now_ms();
    let day = time::utc_day(now_ms);
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{day}.log"));
    let ts = time::fmt_ts(now_ms).replacen(' ', "T", 1);
    let mut line = format!("{ts}Z {kind}");
    for (k, v) in fields {
        line.push(' ');
        line.push_str(k);
        line.push('=');
        line.push_str(&quote_value(v));
    }
    line.push('\n');
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    f.write_all(line.as_bytes())?;
    Ok(path)
}

/// Последние до `n` строк журнала: сегодняшний файл, при нехватке — вчерашний.
pub fn tail(n: usize) -> Vec<String> {
    let now_ms = time::now_ms();
    let mut out: Vec<String> = Vec::new();
    for offset_days in [0u64, 86_400_000] {
        let day = time::utc_day(now_ms.saturating_sub(offset_days));
        let path = Path::new(JOURNAL_DIR).join(format!("{day}.log"));
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        // Раньше — раньше в файле; берём хвост.
        let lines: Vec<&str> = content.lines().collect();
        let take = n.saturating_sub(out.len());
        let start = lines.len().saturating_sub(take);
        out.extend(lines[start..].iter().map(|s| s.to_string()));
        if out.len() >= n {
            break;
        }
    }
    out
}
