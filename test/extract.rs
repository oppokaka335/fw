//! Тесты извлечения (A2): паттерны + фильтры SPEC §5 на фикстурах 10/10.

use fw::extract::extract;
use fw::extract::patterns::{find_keys, DEEPSEEK_RE, ZAI_RE};

/// Ключи собираются на этапе теста: в файлах-фикстурах литеральных секретов нет,
/// чтобы push protection GitHub не блокировал публичный репозиторий.
fn ds(n: usize) -> String {
    let hex = [
        "c1a4f70b3e9d58262f4b7a0c19d3e856",
        "7d2b90e4c6a81f5370d92b4c8e1a63f7",
        "3e8c15d97b40a2f68c3d17e05b92a4c8",
        "b64d02f918a35c7e40b81d96f2c7a530",
        "0f5a83c1e6b947d270c15a3f8b6e04d9",
        "52e9b07d4a1c38f6e05d92b7a4c130fe",
        "a70c3f51d92e8b46c0791e35d4f8a26b",
    ];
    format!("sk-{}", hex[n % hex.len()])
}

fn render_fixture(body: &str) -> String {
    let mut out = body.to_string();
    for n in 0..7 {
        out = out.replace(&format!("@@DS{}@@", n + 1), &ds(n));
    }
    out
}

#[test]
fn deepseek_pattern_matches() {
    let text = "key is sk-abcdef0123456789abcdef0123456789 ok";
    let m = DEEPSEEK_RE.find(text).expect("должен найтись sk-ключ");
    assert_eq!(m.as_str(), "sk-abcdef0123456789abcdef0123456789");
}

#[test]
fn zai_pattern_matches() {
    let text = "zai: abcdef0123456789abcdef0123456789.AbCdEf0123456789 done";
    let m = ZAI_RE.find(text).expect("должен найтись zai-ключ");
    assert!(m.as_str().contains('.'));
}

#[test]
fn pattern_rejects_placeholder() {
    assert!(DEEPSEEK_RE.find("sk-xxxx").is_none());
}

#[test]
fn provider_is_decided_by_shape_only() {
    // Окружение «zai», но форма — sk-hex32 → deepseek, и наоборот.
    let ks = find_keys("api.z.ai вернул sk-7d2b90e4c6a81f5370d92b4c8e1a63f7");
    assert_eq!(ks[0].1, "deepseek");
    let ks = find_keys(
        "переменная DEEPSEEK_API_KEY=5f2e8a19c4d37b60e9512ca7b84df036.Pq7Wk3nYtR9mXz2JvB",
    );
    assert_eq!(ks[0].1, "zai");
}

/// Позитивная фикстура: каждая строка даёт ровно одного кандидата.
#[test]
fn positive_fixture_ten_hits() {
    let body = render_fixture(include_str!("fixtures/extract_positive.txt"));
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        lines.len(),
        10,
        "в позитивной фикстуре должно быть 10 строк"
    );

    let mut total = 0usize;
    for line in &lines {
        let cands = extract(line);
        total += cands.len();
        for c in &cands {
            assert!(c.score >= -1);
        }
    }
    assert_eq!(
        total, 10,
        "ожидается по кандидату на строку, получено {total}"
    );
}

/// Негативная фикстура: ни одна строка не должна дать кандидата.
#[test]
fn negative_fixture_zero_hits() {
    let body = include_str!("fixtures/extract_negative.txt")
        .replace("@@DS0@@", &format!("sk-{}", "0".repeat(32)));
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        lines.len(),
        10,
        "в негативной фикстуре должно быть 10 строк"
    );

    for line in &lines {
        let cands = extract(line);
        assert!(
            cands.is_empty(),
            "строка {line:?} неожиданно дала {} кандидата(ов)",
            cands.len()
        );
    }
}

/// Дедуп внутри документа: один секрет дважды → один кандидат.
#[test]
fn dedup_within_document() {
    let doc = "первый sk-abcd1234abcd1234abcd1234abcd1234\n\
               повторный sk-abcd1234abcd1234abcd1234abcd1234";
    let cands = extract(doc);
    assert_eq!(cands.len(), 1);
}
