//! Контроль: пайплайн HTML→текст→extract на сохранённой реальной странице CSDN.

use fw::fetch::html_to_text;

#[test]
fn real_page_pipeline_runs() {
    let html = include_str!("fixtures/pages/csdn_article_170537273.html");
    let text = html_to_text(html);
    assert!(text.len() > 1000, "текст страницы должен быть существенным");
    // В тексте не должно остаться тегов.
    assert!(!text.contains("<div"), "теги должны быть сняты");
    // Ключей на этой конкретной странице может не быть — главное, пайплайн не падает
    // и extract отрабатывает на реальном объёме.
    let _ = fw::extract::extract(&text);
}

#[test]
fn pipeline_extracts_key_from_html() {
    // Синтетическая страница с ключом внутри <code> и подсветкой-тегами.
    let html = r#"<html><body><pre><code>export DEEPSEEK_API_KEY=<span class="k">sk-</span><span>c1a4f70b3e9d58262f4b7a0c19d3e856</span></code></pre></body></html>"#;
    let text = html_to_text(html);
    let cands = fw::extract::extract(&text);
    assert_eq!(
        cands.len(),
        1,
        "ключ должен извлекаться сквозь снятые теги; текст: {text}"
    );
    assert_eq!(cands[0].provider, "deepseek");
}
