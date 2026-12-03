//! Тесты grep.app БЕЗ Chrome: парсеры на реальных фикстурах DOM-дампов.

use fw::sources::grepapp::{convert_blob_url, parse_api_body};

#[test]
fn regexp_fixture_parser_and_filter() {
    let dom = include_str!("fixtures/grepapp_regexp.json.html").replace(
        "sk-@@GA@@",
        concat!("sk-", "b50565736830422684b28ae570a53a9e"),
    );
    let (hits, empty) = parse_api_body(&dom).expect("JSON должен разбираться");
    assert!(!empty);
    assert_eq!(hits.len(), 1);
    let h = &hits[0];
    assert_eq!(h.repo, "highlight/highlight");
    // <mark> снят, совпадение склеено в цельную строку:
    let text = fw::sources::grepapp::strip_tags_pub(&h.snippet);
    assert!(
        text.contains(concat!("sk-", "b50565736830422684b28ae570a53a9e")),
        "сниппет должен содержать совпадение, текст: {text}"
    );
    // Строгий экстрактор ДОЛЖЕН отклонить этот фрагмент: он сидит внутри слова
    // "task-…" в URL Notion (нет \b перед sk-) — мусор, не API-ключ.
    // Это подтверждает работу фильтра на живом примере grep.app.
    let keys = fw::extract::patterns::find_keys(&text);
    assert!(
        keys.is_empty(),
        "task-id не должен проходить как ключ: {keys:?}"
    );
}

#[test]
fn plain_fixture_blobs_convert_to_raw() {
    let dom = include_str!("fixtures/grepapp_plain.json.html");
    let (hits, empty) = parse_api_body(dom).unwrap();
    assert!(!empty);
    assert!(hits.len() >= 10, "выдача-заглушка: 10 файлов на страницу");
    for h in hits.iter().take(3) {
        assert!(!h.repo.is_empty());
        assert!(!h.path.is_empty());
        let raw = blob_to_raw_check(h);
        assert!(
            raw.starts_with("https://raw.githubusercontent.com/"),
            "raw: {raw}"
        );
        assert!(!raw.contains("/blob/"), "в raw-URL не должно быть /blob/");
    }
}

fn blob_to_raw_check(h: &fw::sources::grepapp::ApiHit) -> String {
    fw::sources::grepapp::blob_to_raw_url(&h.repo, &h.branch, &h.path)
}

#[test]
fn blob_url_converter_keeps_path() {
    let raw = convert_blob_url("https://github.com/foo/bar-baz/blob/main/deep/nested/config.env")
        .unwrap();
    assert_eq!(
        raw,
        "https://raw.githubusercontent.com/foo/bar-baz/main/deep/nested/config.env"
    );
}

#[test]
fn empty_page_is_empty_not_error() {
    // Пустая выдача API: hits пуст → empty=true, ошибки нет.
    let dom = r#"<html><body><pre>{"hits":{"total":0,"hits":[]}}</pre></body></html>"#;
    let (hits, empty) = parse_api_body(dom).unwrap();
    assert!(empty);
    assert!(hits.is_empty());
}
