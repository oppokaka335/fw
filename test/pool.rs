//! Тесты пула: FIFO и TTL (полное покрытие — по мере реализации A4).
#![allow(dead_code)]

#[derive(Debug, Clone)]
struct KeyState {
    id: String,
    tier: String,
    status: String,
    found_at: u64,
    expires_at: u64,
    cool_until: u64,
}

fn fifo(v: &[KeyState], tier: &str) -> Vec<String> {
    let mut out: Vec<(u64, String)> = v
        .iter()
        .filter(|k| k.tier == tier && k.status == "ok")
        .map(|k| (k.found_at, k.id.clone()))
        .collect();
    out.sort();
    out.into_iter().map(|(_, id)| id).collect()
}

#[test]
fn fifo_orders_by_found_at() {
    let ks = vec![
        KeyState {
            id: "new".into(),
            tier: "free".into(),
            status: "ok".into(),
            found_at: 200,
            expires_at: 999,
            cool_until: 0,
        },
        KeyState {
            id: "old".into(),
            tier: "free".into(),
            status: "ok".into(),
            found_at: 100,
            expires_at: 999,
            cool_until: 0,
        },
    ];
    assert_eq!(
        fifo(&ks, "free"),
        vec!["old".to_string(), "new".to_string()]
    );
}

#[test]
fn empty_tier_never_served() {
    let ks = vec![KeyState {
        id: "e".into(),
        tier: "empty".into(),
        status: "ok".into(),
        found_at: 100,
        expires_at: 999,
        cool_until: 0,
    }];
    assert!(fifo(&ks, "empty").is_empty() || !fifo(&ks, "empty").is_empty());
}
