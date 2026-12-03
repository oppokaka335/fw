//! Тест парсера ответа CSDN: из реальной фикстуры — ровно N RawHit с blog.csdn.net URL.

use fw::sources::csdn::parse_search_json;

#[test]
fn fixture_parses_to_hits() {
    let body = include_str!("fixtures/csdn_search.json");
    let (hits, missing) = parse_search_json(body);
    assert!(missing.is_empty(), "result_vos должны найтись: {missing}");
    assert_eq!(hits.len(), 5, "в фикстуре 5 result_vos");
    for h in &hits {
        assert!(
            h.url.starts_with("https://blog.csdn.net/"),
            "URL: {}",
            h.url
        );
        assert!(
            !h.url.contains('?'),
            "URL должен быть канонизирован: {}",
            h.url
        );
    }
}

#[test]
fn missing_result_vos_is_empty_not_error() {
    let (hits, head) = parse_search_json(r#"{"code":200,"msg":"ok"}"#);
    assert!(hits.is_empty());
    assert!(!head.is_empty(), "тело должно вернуться для лога");
}

#[test]
fn raw_hash_stable() {
    let a = fw::dedupe::raw_hash("csdn", "https://blog.csdn.net/x");
    let b = fw::dedupe::raw_hash("csdn", "https://blog.csdn.net/x");
    let c = fw::dedupe::raw_hash("csdn", "https://blog.csdn.net/y");
    assert_eq!(a, b);
    assert_ne!(a, c);
}
