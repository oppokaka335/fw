//! Регексы паттернов, компилируются один раз через OnceLock.
//! Провайдер определяется ТОЛЬКО по форме ключа.

use once_cell::sync::Lazy;
use regex::Regex;

/// DeepSeek: sk- + 32 hex.
pub static DEEPSEEK_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\bsk-[0-9a-f]{32}\b").unwrap());

/// Z.ai / bigmodel: 32 hex точка 16..32 букв-цифр.
pub static ZAI_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\b[0-9a-f]{32}\.[A-Za-z0-9]{16,32}\b").unwrap());

/// Найти все ключи в тексте: возвращает (секрет, провайдер).
/// Форма ключа — единственный критерий провайдера.
pub fn find_keys(text: &str) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for m in DEEPSEEK_RE.find_iter(text) {
        out.push((m.as_str().to_string(), "deepseek"));
    }
    for m in ZAI_RE.find_iter(text) {
        out.push((m.as_str().to_string(), "zai"));
    }
    out
}

/// Предфильтр выдачи (A8): есть ли в теле вообще форма ключа
/// (`sk-<32hex>` для deepseek либо `<32hex>.` для zai).
/// Шаблоны вида `DEEPSEEK_API_KEY=""` и короткие тела отсекаются до записи hit'а.
pub fn has_key_shape(text: &str) -> bool {
    if text.len() < 40 {
        return false;
    }
    DEEPSEEK_RE.is_match(text) || ZAI_RE.is_match(text)
}

/// Хост пробы по провайдеру (SPEC §4).
pub fn host_of(provider: &str) -> &'static str {
    match provider {
        "zai" => "api.z.ai",
        _ => "api.deepseek.com",
    }
}
