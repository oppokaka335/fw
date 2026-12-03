//! Отчёт: раскладка по разделам, свой резерв отдельно и не в счёт, маски пустых,
//! воронка по источникам. Сеть не нужна.

use rusqlite::Connection;

fn conn() -> Connection {
    let c = Connection::open_in_memory().expect("in-memory sqlite");
    c.execute_batch(fw::db::SCHEMA_SQL).unwrap();
    c
}

#[allow(clippy::too_many_arguments)]
fn insert_key(
    c: &Connection,
    n: &str,
    provider: &str,
    secret: &str,
    tier: &str,
    status: &str,
    source: Option<&str>,
    balance_json: Option<&str>,
) {
    let now = 1_700_000_000_000i64;
    c.execute(
        "INSERT INTO keys(id, provider, host, secret, secret_sha, tier, status, \
         rpm, concurrency, found_at, expires_at, source, source_url, balance_json) \
         VALUES(?1,?2,?3,?4,?5,?6,?7,1,1,?8,?9,?10,?11,?12)",
        rusqlite::params![
            format!("key-{n}"),
            provider,
            if provider == "deepseek" {
                "api.deepseek.com"
            } else {
                "api.z.ai"
            },
            secret,
            format!("sha-{n}"),
            tier,
            status,
            now,
            now + 72 * 3600 * 1000,
            source,
            format!("https://example.com/{n}"),
            balance_json,
        ],
    )
    .unwrap();
}

fn tmp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("fw-report-{tag}-{}", fw::time::now_ms()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn section<'a>(text: &'a str, title: &str, next: &str) -> &'a str {
    let i = text
        .find(title)
        .unwrap_or_else(|| panic!("нет раздела {title}"));
    let j = text[i..].find(next).map(|j| i + j).unwrap_or(text.len());
    &text[i..j]
}

#[test]
fn report_splits_caught_and_reserve() {
    let c = conn();
    insert_key(
        &c,
        "farm",
        "deepseek",
        "sk-a111111111111111111111111111111f",
        "rich",
        "ok",
        Some("farm"),
        Some(r#"{"is_available":true,"total_balance":12.5}"#),
    );
    insert_key(
        &c,
        "leak",
        "zai",
        "b2222222222222222222222222222222.zzzzzzzzzzzz",
        "rich",
        "ok",
        Some("grepapp"),
        Some("glm-5.1: HTTP 200 paid ok body"),
    );
    insert_key(
        &c,
        "free",
        "zai",
        "c3333333333333333333333333333333.ffffffffffff",
        "free",
        "ok",
        Some("github"),
        None,
    );
    insert_key(
        &c,
        "empty",
        "deepseek",
        "sk-d444444444444444444444444444444",
        "empty",
        "ok",
        Some("csdn"),
        None,
    );

    let dir = tmp_dir("split");
    let path = fw::report::write_report_to(&c, &dir).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();

    let caught = section(&text, "## ПОЙМАННЫЕ С БАЛАНСОМ", "## БЕСПЛАТНЫЕ");
    let free = section(&text, "## БЕСПЛАТНЫЕ", "## СВОЙ РЕЗЕРВ");
    let reserve = section(&text, "## СВОЙ РЕЗЕРВ", "## ПУСТЫЕ");
    let empty = section(&text, "## ПУСТЫЕ", "## ВОРОНКА");

    // Пойманный ключ в своём разделе, свой — в резерве и НЕ в счёте.
    assert!(caught.contains("b2222222222222222222222222222222.zzzzzzzzzzzz"));
    assert!(!caught.contains("sk-a111111111111111111111111111111f"));
    assert!(reserve.contains("sk-a111111111111111111111111111111f"));
    assert!(reserve.contains("12.5"));
    assert!(text.contains("свой резерв: 1 (не в счёт)"));
    assert!(free.contains("c3333333333333333333333333333333.ffffffffffff"));

    // Пустые — только маской.
    let mask = fw::extract::mask("sk-d444444444444444444444444444444");
    assert!(empty.contains(&mask));
    assert!(!empty.contains("sk-d444444444444444444444444444444"));

    // Порядок разделов и наличие служебных блоков.
    let order = [
        "## ПОЙМАННЫЕ С БАЛАНСОМ",
        "## БЕСПЛАТНЫЕ",
        "## СВОЙ РЕЗЕРВ",
        "## ПУСТЫЕ",
        "## ВОРОНКА ПО ИСТОЧНИКАМ",
        "## ЧТО УЛУЧШАТЬ",
    ];
    let mut last = 0;
    for t in order {
        let i = text.find(t).unwrap_or_else(|| panic!("нет {t}"));
        assert!(i >= last, "раздел {t} не по порядку");
        last = i;
    }

    assert_eq!(
        std::fs::read_to_string(dir.join("latest.md")).unwrap(),
        text
    );
}

#[test]
fn farm_is_not_best_source() {
    let c = conn();
    insert_key(
        &c,
        "farm",
        "zai",
        "a1111111111111111111111111111111.aaaaaaaaaaaa",
        "rich",
        "ok",
        Some("farm"),
        None,
    );
    insert_key(
        &c,
        "leak",
        "zai",
        "a2222222222222222222222222222222.bbbbbbbbbbbb",
        "free",
        "ok",
        Some("grepapp"),
        None,
    );
    let dir = tmp_dir("best");
    let p = fw::report::write_report_to(&c, &dir).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    let improve = &text[text.find("## ЧТО УЛУЧШАТЬ").unwrap()..];
    assert!(improve.contains("**grepapp**"));
    assert!(!improve.contains("**farm**"));
}

#[test]
fn funnel_counts_by_source() {
    let c = conn();
    insert_key(
        &c,
        "k1",
        "deepseek",
        "sk-e555555555555555555555555555555",
        "rich",
        "ok",
        Some("csdn"),
        None,
    );
    insert_key(
        &c,
        "k2",
        "zai",
        "a6666666666666666666666666666666.xxxxxxxxxxxx",
        "empty",
        "ok",
        Some("csdn"),
        None,
    );
    insert_key(
        &c,
        "k3",
        "zai",
        "a7777777777777777777777777777777.yyyyyyyyyyyy",
        "free",
        "dead",
        Some("grepapp"),
        None,
    );
    c.execute(
        "INSERT INTO keys(id, provider, host, secret, secret_sha, tier, status, rpm, concurrency, found_at, expires_at, source) \
         VALUES('key-p','zai','api.z.ai','a8888888888888888888888888888888.pppppppppppp','sha-p','unknown','pending',1,1,0,0,'csdn')",
        [],
    )
    .unwrap();

    let rows = fw::report::funnel_rows(&c);
    let csdn = rows.iter().find(|r| r.source == "csdn").unwrap();
    assert_eq!(csdn.candidates, 3);
    assert_eq!(csdn.probed, 2, "pending не считается пробой");
    assert_eq!(csdn.ok, 2);
    assert_eq!(csdn.empty, 1);
    let grepapp = rows.iter().find(|r| r.source == "grepapp").unwrap();
    assert_eq!(grepapp.dead, 1);
}

#[test]
fn empty_db_gives_valid_report() {
    let c = conn();
    let dir = tmp_dir("empty");
    let path = fw::report::write_report_to(&c, &dir).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("## ПОЙМАННЫЕ С БАЛАНСОМ"));
    assert!(text.contains("_пусто_"));
    assert!(text.contains("заметных проблем нет") || text.contains("## ЧТО УЛУЧШАТЬ"));
}

#[test]
fn journal_writes_and_reads_back() {
    let dir = tmp_dir("journal");
    let msg = format!("probe event at {}", fw::time::now_ms());
    let path = fw::journal::write_to(
        &dir,
        "проба",
        &[
            ("source", "grepapp".into()),
            ("dork", "ZHIPU".into()),
            ("err", msg.clone()),
        ],
    )
    .unwrap();

    let expected_name = format!("{}.log", fw::time::utc_day(fw::time::now_ms()));
    assert_eq!(path.file_name().unwrap(), expected_name.as_str());

    let content = std::fs::read_to_string(&path).unwrap();
    let line = content.lines().last().unwrap();
    assert!(
        line.ends_with(&format!(" проба source=grepapp dork=ZHIPU err=\"{msg}\"")),
        "line: {line}"
    );
    assert_eq!(&line[..10], fw::time::utc_day(fw::time::now_ms()).as_str());
}
