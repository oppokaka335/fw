//! Тесты парсеров новых источников A4 на реальных фикстурах.

use fw::sources::gitee::{is_config_path, parse_repos, parse_tree_paths};
use fw::sources::github::{parse_items, raw_from_html};
use fw::sources::pojie::extract_thread_ids;
use fw::sources::segmentfault::extract_article_ids;
use fw::sources::sov2ex::parse_sov2ex;

#[test]
fn sov2ex_fixture_parses_with_text() {
    let body = include_str!("fixtures/sov2ex_search.json");
    let v: serde_json::Value = serde_json::from_str(body).unwrap();
    let hits = parse_sov2ex(&v);
    assert_eq!(hits.len(), 14, "в живом ответе было 14 постов");
    for h in &hits {
        assert!(
            h.url.starts_with("https://www.v2ex.com/t/"),
            "URL: {}",
            h.url
        );
        // Главный контракт sov2ex: контент отдаётся сразу, скачивание не нужно.
        assert!(h.text.is_some(), "text должен быть заполнен для {}", h.url);
    }
}

#[test]
fn sov2ex_missing_hits_is_empty() {
    let v = serde_json::json!({"total": 0});
    assert!(parse_sov2ex(&v).is_empty());
}

#[test]
fn pojie_thread_regex() {
    // Синтетический Discuz-выдача.
    let html = r#"<a href="forum.php?mod=viewthread&tid=1">x</a>
    <a href="thread-423915-1-1.html" target="_blank">тема один</a>
    <a href="thread-423999-1-2.html">тема два</a>
    <a href="thread-423915-1-3.html">дубль той же темы — не должен задублироваться</a>"#;
    let ids = extract_thread_ids(html, 5);
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, vec![423_915, 423_999], "дедуп по tid");
}

#[test]
fn pojie_fixture_redirect_has_no_threads() {
    // Реальный ответ источника сейчас: 302 → Bing, thread-ссылок нет.
    let html = include_str!("fixtures/pojie_search_redirect.html");
    assert!(extract_thread_ids(html, 5).is_empty());
}

#[test]
fn segmentfault_fixture_extracts_articles() {
    let html = include_str!("fixtures/segmentfault_search.html");
    let ids = extract_article_ids(html, 3);
    assert_eq!(ids.len(), 3);
    for id in &ids {
        assert!(id.starts_with("1190000"), "формат id segmentfault: {id}");
    }
}

#[test]
fn segmentfault_max_limit() {
    let html = (0..10)
        .map(|i| format!(r#"<a href="/a/11900000477745{i}">x</a>"#))
        .collect::<String>();
    assert_eq!(extract_article_ids(&html, 3).len(), 3);
}

// ---------------------------------------------------------------- A7 github

#[test]
fn github_fixture_extracts_raw_urls_and_drops_no_html() {
    let v: serde_json::Value =
        serde_json::from_str(&include_str!("fixtures/github_search.json").replace(
            "@@DS1@@",
            &format!("sk-{}", "9b4e71c0a52d83f6e14b90c7d25a38ef"),
        ))
        .unwrap();
    let items = parse_items(&v);
    // Item без html_url отбрасывается.
    assert_eq!(items.len(), 1, "должен остаться только item с html_url");
    let it = &items[0];
    assert_eq!(it.repo, "example/proj");
    assert_eq!(it.path, ".env");
    // blob → raw замена.
    let raw = raw_from_html(&it.html_url).unwrap();
    assert_eq!(
        raw,
        "https://raw.githubusercontent.com/example/proj/main/.env"
    );
    // Сниппет-фрагмент сохранён для hit'а.
    assert!(it
        .fragment
        .as_deref()
        .unwrap_or_default()
        .contains("sk-9b4e71c0a52d83f6e14b90c7d25a38ef"));
}

#[test]
fn github_empty_result_is_empty_not_error() {
    let v = serde_json::json!({"total_count": 0, "items": []});
    assert!(parse_items(&v).is_empty());
    let v2 = serde_json::json!({"message": "Validation Failed"});
    assert!(parse_items(&v2).is_empty());
}

#[test]
fn github_raw_from_html_none_for_foreign_url() {
    assert!(raw_from_html("https://example.com/not/blob/x").is_none());
}

// ---------------------------------------------------------------- A7 gitee

#[test]
fn gitee_fixture_three_unique_repos_dedup_and_filters() {
    let html = include_str!("fixtures/gitee_search.html");
    let repos = parse_repos(html, 3);
    // Дубли схлопываются; oschina и зеркала отброшены; не-карточки игнорируются.
    assert_eq!(
        repos,
        vec![
            "dev/demo-app".to_string(),
            "beta/beta-app".to_string(),
            "gamma/gamma-app".to_string(),
        ]
    );
}

#[test]
fn gitee_empty_dom_is_empty_not_error() {
    assert!(parse_repos("<div>ничего нет</div>", 3).is_empty());
}

#[test]
fn gitee_config_path_filter() {
    // Проходят.
    for p in [
        ".env",
        ".env.local",
        "env.example",
        "config/application.yml",
        "application-prod.yaml",
        "src/config.json",
        "config.py",
        "settings/config.ts",
        "docker-compose.yml",
        "Dockerfile",
        "app/deploy/config/database.py",
    ] {
        assert!(is_config_path(p), "{p} должен проходить фильтр");
    }
    // Не проходят: бинарное, исходники без признака конфига.
    for p in ["logo.png", "main.rs", "assets/banner.jpg", "readme.md"] {
        assert!(!is_config_path(p), "{p} не должен проходить фильтр");
    }
}

#[test]
fn gitee_tree_parse_blobs_only() {
    let v = serde_json::json!({
        "sha": "x",
        "tree": [
            {"path": "src", "type": "tree"},
            {"path": ".env", "type": "blob"},
            {"path": "README.md", "type": "blob"}
        ],
        "truncated": false
    });
    let paths = parse_tree_paths(&v);
    assert_eq!(paths, vec![".env".to_string(), "README.md".to_string()]);
}
