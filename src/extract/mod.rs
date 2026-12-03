//! Извлечение кандидатов: регексы, фильтры мусора (SPEC §5), энтропия.

pub mod patterns;

use std::collections::HashSet;

/// Кандидат-ключ, извлечённый из документа.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// deepseek | zai — только по форме секрета.
    pub provider: &'static str,
    pub secret: String,
    /// Штраф за подозрительный контекст (.env.example/readme/docs), не отказ.
    pub score: i32,
}

/// Маркеры мусора в окне ±40 символов.
const NOISE_MARKERS: [&str; 11] = [
    "your",
    "xxx",
    "changeme",
    "example",
    "placeholder",
    "****",
    "<",
    "${",
    "TODO",
    "填入",
    "你的",
];

/// Штрафные слова (сохранять, не отбрасывать).
const PENALTY_MARKERS: [&str; 3] = [".env.example", "readme", "docs"];

/// Энтропия Шеннона по алфавиту строки.
pub fn shannon_entropy(s: &str) -> f64 {
    let bytes = s.as_bytes();
    let n = bytes.len();
    if n == 0 {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for b in bytes {
        counts[*b as usize] += 1;
    }
    counts
        .iter()
        .filter(|c| **c > 0)
        .map(|c| {
            let p = f64::from(*c) / n as f64;
            -p * p.log2()
        })
        .sum()
}

/// Окно ±40 символов вокруг диапазона позиции (границы по char, без паник).
fn window(text: &str, start: usize, end: usize) -> String {
    let mut before: Vec<char> = text[..start].chars().rev().take(40).collect();
    before.reverse();
    let after: String = text[end.min(text.len())..].chars().take(40).collect();
    let mut out = String::with_capacity(before.len() + (end.min(text.len()) - start) + 40);
    out.extend(before.iter());
    out.push_str(&text[start..end.min(text.len())]);
    out.push_str(&after);
    out
}

/// Монотонный ряд или один символ.
fn is_monotone(s: &str) -> bool {
    let chars: Vec<u8> = s.bytes().collect();
    if chars.len() <= 1 {
        return true;
    }
    let same = chars.windows(2).all(|w| w[0] == w[1]);
    let asc = chars.windows(2).all(|w| w[1] == w[0] + 1);
    same || asc
}

/// Маска ключа для логов/API: первые 5 и последние 4 символа (`sk-abcd…wxyz`).
pub fn mask(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 9 {
        return "*".repeat(chars.len());
    }
    let head: String = chars.iter().take(5).collect();
    let tail: String = chars.iter().skip(chars.len() - 4).collect();
    format!("{head}…{tail}")
}

/// Извлечь кандидатов из текста по SPEC §5.
/// Все обязательные фильтры: энтропия ≥ 3.2, окно ±40 без маркеров мусора,
/// не монотонный ряд, дедуп внутри документа. Отрицательный score сохраняется.
pub fn extract(text: &str) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for (secret, provider) in patterns::find_keys(text) {
        // Дедуп внутри документа по секрету.
        if !seen.insert(secret.clone()) {
            continue;
        }
        // Энтропия Шеннона < 3.2 → отбросить.
        if shannon_entropy(&secret) < 3.2 {
            continue;
        }
        // Монотонный ряд или один символ → отбросить.
        if is_monotone(&secret) {
            continue;
        }
        // Окно ±40 вокруг находки: есть маркер мусора → отбросить.
        let Some(pos) = text.find(&secret) else {
            continue;
        };
        let w = window(text, pos, pos + secret.len()).to_lowercase();
        if NOISE_MARKERS.iter().any(|m| w.contains(m)) {
            continue;
        }
        // Штраф, а не отказ: сохраняем с score=-1.
        let mut score = 0;
        if PENALTY_MARKERS.iter().any(|m| w.contains(m)) {
            score -= 1;
        }
        out.push(Candidate {
            provider,
            secret,
            score,
        });
    }
    out
}
