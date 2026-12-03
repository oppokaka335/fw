//! Ветки классификатора ответов пробы (без сети; подключается к настоящему модулю).

use fw::probe::classify::{classify, ProbeVerdict};

#[test]
fn live_key_is_ok() {
    assert_eq!(classify(200, "{}"), ProbeVerdict::Ok);
    assert_eq!(classify(200, r#"{"choices":[]}"#), ProbeVerdict::Ok);
}

#[test]
fn auth_errors_are_dead() {
    assert_eq!(classify(401, "Authentication Fails"), ProbeVerdict::Dead);
    assert_eq!(classify(403, ""), ProbeVerdict::Dead);
}

#[test]
fn zero_balance_is_empty_not_dead() {
    assert_eq!(classify(402, ""), ProbeVerdict::Empty);
    assert_eq!(
        classify(429, r#"{"error":{"code":"1113"}}"#),
        ProbeVerdict::Empty
    );
    assert_eq!(
        classify(413, r#"{"error":{"code":"1113"}}"#),
        ProbeVerdict::Empty
    );
    assert_eq!(
        classify(400, "Insufficient balance or no resource package"),
        ProbeVerdict::Empty
    );
    assert_eq!(classify(400, "no resource package"), ProbeVerdict::Empty);
}

#[test]
fn overload_is_limited() {
    assert_eq!(classify(429, ""), ProbeVerdict::Limited);
    assert_eq!(
        classify(200, r#"{"error":{"code":"1305"}}"#),
        ProbeVerdict::Limited
    );
    assert_eq!(
        classify(500, r#"{"error":{"code":"1302"}}"#),
        ProbeVerdict::Limited
    );
    assert_eq!(
        classify(400, r#"{"error":{"code":"1309"}}"#),
        ProbeVerdict::Limited
    );
    assert_eq!(
        classify(503, "The service may be temporarily overloaded"),
        ProbeVerdict::Limited
    );
}

#[test]
fn unknown_bodies_are_dead() {
    assert_eq!(classify(500, "Internal"), ProbeVerdict::Dead);
    assert_eq!(classify(404, ""), ProbeVerdict::Dead);
}
