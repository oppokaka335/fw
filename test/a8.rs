//! Тесты шага A8: дорки под значения с pushed:, предфильтр выдачи,
//! извлечение из .env-строк (кавычки/экспорт/пробелы), фильтр путей gitee.

use fw::extract::extract;
use fw::extract::patterns::has_key_shape;
use fw::sources::gitee::is_config_path;
use fw::sources::github::DORKS;

const DS_KEY: &str = "sk-a3f19c8e27b64d05f9e1c30a8d74b625";
const ZAI_KEY: &str = "b29d41f7c58a3e6091db47f0a2c86e35.AbCd1234EfGh5678";

// ---------------------------------------------------------------- дорки

#[test]
fn github_dorks_target_values_without_pushed() {
    assert!(!DORKS.is_empty());
    for d in DORKS {
        // pushed: убран полностью — legacy code search молча отдаёт на него 0.
        assert!(!d.contains("pushed:"), "дорк с pushed: (молча 0): {d}");
        // Пустые шаблонные запросы запрещены.
        assert!(!d.contains("=\"\""), "дорк на пустое значение: {d}");
    }
    // Ни один дорк не ищет по положительному .env.example / template.
    let positive_example = DORKS
        .iter()
        .filter(|d| d.contains("filename:.env.example") && !d.contains("-filename:.env.example"))
        .count();
    assert_eq!(
        positive_example, 0,
        ".env.example не должен искаться позитивно"
    );
    // Исключение шаблонов присутствует ровно в одном дорке.
    assert_eq!(
        DORKS
            .iter()
            .filter(|d| d.contains("-filename:.env.example"))
            .count(),
        1
    );
}

// ---------------------------------------------------------------- предфильтр

#[test]
fn prefilter_passes_body_with_key() {
    let body = format!("APP_ENV=prod\nDEEPSEEK_API_KEY={DS_KEY}\nDB_HOST=localhost\n");
    assert!(has_key_shape(&body));
}

#[test]
fn prefilter_passes_zai_body() {
    let body = format!("ZHIPU_API_KEY='{ZAI_KEY}'\n");
    assert!(has_key_shape(&body));
}

#[test]
fn prefilter_drops_empty_template() {
    // Шаблон из выдачи босса: имя переменной есть, значения нет.
    let body = "# DeepSeek\nDEEPSEEK_API_KEY=\"\"\nZHIPU_API_KEY=\n";
    assert!(
        !has_key_shape(body),
        "тело без формы ключа обязано быть dropped"
    );
}

#[test]
fn prefilter_drops_short_body() {
    let body = DS_KEY.to_string(); // 35 байт < 40
    assert!(body.len() < 40);
    assert!(!has_key_shape(&body), "короткое тело (<40 байт) — dropped");
}

// ---------------------------------------------------------------- extract (.env)

#[test]
fn extract_env_no_quotes_value() {
    let text = format!("APP=1\nDEEPSEEK_API_KEY={DS_KEY}\n");
    let cands = extract(&text);
    assert_eq!(cands.len(), 1, "ключ без кавычек обязан извлекаться");
    assert_eq!(cands[0].provider, "deepseek");
    assert_eq!(cands[0].secret, DS_KEY);
}

#[test]
fn extract_env_export_double_quotes_spaces_around_eq() {
    let text = format!("export DEEPSEEK_API_KEY = \"{DS_KEY}\"");
    let cands = extract(&text);
    assert_eq!(
        cands.len(),
        1,
        "export + кавычки + пробелы вокруг = обязаны работать"
    );
    assert_eq!(cands[0].secret, DS_KEY);
}

#[test]
fn extract_env_single_quotes_zai() {
    let text = format!("export ZHIPU_API_KEY='{ZAI_KEY}'");
    let cands = extract(&text);
    assert_eq!(cands.len(), 1);
    assert_eq!(cands[0].provider, "zai");
    assert_eq!(cands[0].secret, ZAI_KEY);
}

#[test]
fn extract_comment_stubbed_key_is_not_candidate() {
    // Заглушка с точками вместо полного ключа: под форму sk-<32hex> не подходит,
    // поэтому кандидата нет — это документируемое поведение (не ложный отказ,
    // а отсутствие ключа нужной формы в тексте).
    let text = "# DEEPSEEK_API_KEY=sk-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx (заполните меня)\n";
    let cands = extract(text);
    assert!(cands.is_empty(), "заглушка не должна давать кандидата");
}

#[test]
fn extract_real_key_after_comment_marker_still_found_if_form_complete() {
    // Полный ключ в закомментированной строке проходит по форме — как сейчас по правилам.
    let text = format!("# DEEPSEEK_API_KEY={DS_KEY}\n");
    let cands = extract(&text);
    assert_eq!(cands.len(), 1);
    assert_eq!(cands[0].secret, DS_KEY);
}

// ---------------------------------------------------------------- gitee пути

#[test]
fn gitee_path_filter_includes_new_config_names() {
    for p in [
        ".env.local",
        ".env.production",
        ".env.development",
        "config/settings.json",
        "settings.json",
        "src/main/resources/application.properties",
        "application.properties",
    ] {
        assert!(is_config_path(p), "{p} должен проходить фильтр путей gitee");
    }
}
