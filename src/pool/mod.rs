//! Пул ключей в памяти (DashMap), лизинги, FIFO, TTL.

pub mod policy;

use dashmap::DashMap;

/// Состояние одного ключа в памяти.
#[derive(Debug, Clone)]
pub struct KeyState {
    pub id: String,
    pub provider: String,
    pub tier: String,
    pub status: String,
    pub found_at: u64,
    pub expires_at: u64,
    pub cool_until: u64,
    pub fails: u32,
    /// Откуда ключ: `farm` — собственный резерв, остальное — утёкшие.
    pub source: Option<String>,
}

impl KeyState {
    pub fn is_farm(&self) -> bool {
        self.source.as_deref() == Some("farm")
    }
}

/// Пул: очередь FIFO внутри тира, TTL на выдаче.
pub struct Pool {
    map: DashMap<String, KeyState>,
}

impl Pool {
    pub fn new() -> Self {
        Self {
            map: DashMap::new(),
        }
    }

    pub fn upsert(&self, st: KeyState) {
        self.map.insert(st.id.clone(), st);
    }

    /// Забрать очередь id-шников заданного тира и статуса ok, отсортировать по found_at.
    pub fn fifo(&self, tier: &str) -> Vec<String> {
        let mut v: Vec<(u64, String)> = self
            .map
            .iter()
            .filter(|kv| kv.tier == tier && kv.status == "ok")
            .map(|kv| (kv.found_at, kv.id.clone()))
            .collect();
        v.sort();
        v.into_iter().map(|(_, id)| id).collect()
    }

    /// Статистика для шлюза: (живые, ближайший cool_until) среди `ok|cooling`
    /// с неистёкшим TTL. Живых 0 → 503; живые есть, но pick пуст → 429.
    pub fn gateway_stats(&self, now_ms: u64) -> (usize, u64) {
        let mut alive = 0usize;
        let mut min_cool = u64::MAX;
        for kv in self.map.iter() {
            if kv.expires_at <= now_ms || !(kv.status == "ok" || kv.status == "cooling") {
                continue;
            }
            alive += 1;
            if kv.status == "cooling" && kv.cool_until > now_ms {
                min_cool = min_cool.min(kv.cool_until);
            }
        }
        if min_cool == u64::MAX {
            min_cool = 0;
        }
        (alive, min_cool)
    }

    /// Обновить состояние ключа в памяти (после фейловера/успеха/оживления).
    pub fn apply(&self, id: &str, status: &str, tier: Option<&str>, cool_until: u64) {
        if let Some(mut kv) = self.map.get_mut(id) {
            kv.status = status.to_string();
            if let Some(t) = tier {
                kv.tier = t.to_string();
            }
            kv.cool_until = cool_until;
        }
    }

    /// Убрать ключ из пула (перевод в dead при свипе).
    pub fn remove(&self, id: &str) {
        self.map.remove(id);
    }

    /// Полная перезагрузка пула (на старте и после импорта ключей).
    pub fn reload(&self, states: impl IntoIterator<Item = KeyState>) {
        self.map.clear();
        for st in states {
            self.map.insert(st.id.clone(), st);
        }
    }

    /// Число записей в памяти.
    pub fn len_memory(&self) -> usize {
        self.map.len()
    }
}

impl Default for Pool {
    fn default() -> Self {
        Self::new()
    }
}
