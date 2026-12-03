//! Классификация ответа пробы (только код и тело, без сети).
//!
//! `200` — ключ рабочий. `1113`/`402` — работает, но денег нет (`Empty`),
//! и это не то же самое, что `Dead`. Перегрузка и лимиты (`1302`/`1305`/`1309`)
//! — `Limited`: вердикт не выносится, ключ жив.
//!
//! Тело важнее статуса: платформа умеет отдавать `429` вместе с `1113`,
//! и это именно «нет денег», а не «притормози».

#![allow(dead_code)]

/// Итог одной пробы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeVerdict {
    Ok,
    Dead,
    Limited,
    Empty,
}

const NO_MONEY_MARKERS: [&str; 3] = ["1113", "Insufficient balance", "no resource package"];
const BUSY_MARKERS: [&str; 4] = ["1302", "1305", "1309", "overloaded"];

fn no_money(body: &str) -> bool {
    NO_MONEY_MARKERS.iter().any(|m| body.contains(m))
}

fn busy(body: &str) -> bool {
    BUSY_MARKERS.iter().any(|m| body.contains(m))
}

/// Превратить HTTP-ответ и тело в вердикт.
pub fn classify(status: u16, body: &str) -> ProbeVerdict {
    if status == 401 || status == 403 {
        return ProbeVerdict::Dead;
    }
    if status == 402 || no_money(body) {
        return ProbeVerdict::Empty;
    }
    if status == 429 || busy(body) {
        return ProbeVerdict::Limited;
    }
    if status == 200 {
        return ProbeVerdict::Ok;
    }
    ProbeVerdict::Dead
}
