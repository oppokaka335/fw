//! Политика выбора: сначала утёкшие ключи, потом собственные (farm).
//!
//! Утёкшие тратятся первыми, свои лежат в резерве нижнего тира и включаются
//! только когда живых утёкших не осталось. Остывание и срок жизни проверяются
//! для обоих классов одинаково.

use super::{KeyState, Pool};

/// Найти первый живой ключ из указанных тиров.
fn find(
    pool: &Pool,
    tiers: &[&str],
    provider: Option<&str>,
    farm: bool,
    now: i64,
    exclude: &[&str],
) -> Option<KeyState> {
    for tier in tiers {
        let mut each: Vec<(u64, KeyState)> = pool
            .map
            .iter()
            .filter(|kv| {
                kv.status == "ok"
                    && kv.tier == **tier
                    && kv.is_farm() == farm
                    && kv.expires_at as i64 > now
                    && kv.cool_until as i64 <= now
                    && !exclude.contains(&kv.id.as_str())
                    && provider.is_none_or(|p| kv.provider == p)
            })
            .map(|kv| (kv.found_at, kv.clone()))
            .collect();
        each.sort_by_key(|(found_at, _)| *found_at);
        if let Some((_, kv)) = each.into_iter().next() {
            return Some(kv);
        }
    }
    None
}

/// Вернуть лучший ключ под запрос: для deepseek/reasoner — только rich DeepSeek,
/// иначе любой живой free, затем rich. Внутри класса — FIFO по found_at.
pub fn pick(pool: &Pool, want_deepseek: bool) -> Option<KeyState> {
    pick_excluding(pool, want_deepseek, &[])
}

/// То же, но с исключением уже попробованных id (фейловер шлюза).
pub fn pick_excluding(pool: &Pool, want_deepseek: bool, exclude: &[&str]) -> Option<KeyState> {
    let now = crate::time::now_ms() as i64;
    if want_deepseek {
        if let Some(kv) = find(pool, &["rich"], Some("deepseek"), false, now, exclude) {
            return Some(kv);
        }
    }
    // Утёкшие: free важнее rich, чтобы не жечь платные аккаунты зря.
    if let Some(kv) = find(pool, &["free", "rich"], None, false, now, exclude) {
        return Some(kv);
    }
    // Резерв: свои ключи, тот же порядок тиров.
    if want_deepseek {
        if let Some(kv) = find(pool, &["rich"], Some("deepseek"), true, now, exclude) {
            return Some(kv);
        }
    }
    find(pool, &["free", "rich"], None, true, now, exclude)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(id: &str, tier: &str, source: Option<&str>, found_at: u64, now: i64) -> KeyState {
        KeyState {
            id: id.into(),
            provider: "zai".into(),
            tier: tier.into(),
            status: "ok".into(),
            found_at,
            expires_at: now as u64 + 60_000,
            cool_until: 0,
            fails: 0,
            source: source.map(str::to_string),
        }
    }

    fn now() -> i64 {
        crate::time::now_ms() as i64
    }

    #[test]
    fn leaked_key_goes_before_farm() {
        let pool = Pool::new();
        pool.upsert(st("farm", "free", Some("farm"), 10, now()));
        pool.upsert(st("leak", "free", Some("csdn"), 20, now()));
        assert_eq!(pick(&pool, false).unwrap().id, "leak");
    }

    #[test]
    fn farm_used_only_as_fallback() {
        let pool = Pool::new();
        pool.upsert(st("farm", "free", Some("farm"), 10, now()));
        assert_eq!(pick(&pool, false).unwrap().id, "farm");
    }

    #[test]
    fn leaked_rich_before_farm_free_is_not_required() {
        let pool = Pool::new();
        pool.upsert(st("leak_rich", "rich", Some("grepapp"), 5, now()));
        pool.upsert(st("farm_free", "free", Some("farm"), 1, now()));
        assert_eq!(pick(&pool, false).unwrap().id, "leak_rich");
    }

    #[test]
    fn expired_farm_is_skipped() {
        let pool = Pool::new();
        let mut k = st("farm", "free", Some("farm"), 1, now());
        k.expires_at = 1;
        pool.upsert(k);
        assert!(pick(&pool, false).is_none());
    }

    #[test]
    fn deepseek_prefers_rich_deepseek_over_other_farm() {
        let pool = Pool::new();
        let mut rich = st("ds", "rich", Some("farm"), 1, now());
        rich.provider = "deepseek".into();
        pool.upsert(rich);
        pool.upsert(st("zai_free", "free", Some("farm"), 1, now()));
        assert_eq!(pick(&pool, true).unwrap().id, "ds");
    }

    #[test]
    fn deepseek_falls_back_to_any_leaked_key() {
        let pool = Pool::new();
        let mut rich = st("ds", "rich", Some("farm"), 1, now());
        rich.provider = "deepseek".into();
        pool.upsert(rich);
        pool.upsert(st("zai_free", "free", Some("csdn"), 1, now()));
        assert_eq!(pick(&pool, true).unwrap().id, "zai_free");
    }

    #[test]
    fn excluded_ids_are_skipped() {
        let pool = Pool::new();
        pool.upsert(st("a", "free", None, 1, now()));
        pool.upsert(st("b", "free", None, 2, now()));
        assert_eq!(pick_excluding(&pool, false, &["a"]).unwrap().id, "b");
        assert!(pick_excluding(&pool, false, &["a", "b"]).is_none());
    }
}
