//! Ð¢Ð¾ÐºÐµÐ½-Ð±Ð°ÐºÐµÑ‚ Ð¿ÐµÐ¹ÑÐ¸Ð½Ð³Ð° Ð½Ð° Ð¸ÑÑ‚Ð¾Ñ‡Ð½Ð¸Ðº + Ð´Ð½ÐµÐ²Ð½Ð¾Ð¹ Ð±ÑŽÐ´Ð¶ÐµÑ‚ Ð² Ñ‚Ð°Ð±Ð»Ð¸Ñ†Ðµ traffic.

use std::sync::Mutex;
use std::time::Duration;

use crate::error::AppError;
use crate::time;

struct Inner {
    last: Option<std::time::Instant>,
    day: String,
    requests_today: u64,
}

/// ÐžÐ³Ñ€Ð°Ð½Ð¸Ñ‡Ð¸Ñ‚ÐµÐ»ÑŒ: Ð½Ðµ Ñ‡Ð°Ñ‰Ðµ `min_interval`, Ð´Ð½ÐµÐ²Ð½Ð¾Ð¹ Ð¿Ð¾Ñ‚Ð¾Ð»Ð¾Ðº `daily_cap` Ð·Ð°Ð¿Ñ€Ð¾ÑÐ¾Ð²
/// Ð½Ð° Ð¸ÑÑ‚Ð¾Ñ‡Ð½Ð¸Ðº. Ð£Ñ‡Ñ‘Ñ‚ Ñ‚Ñ€Ð°Ñ„Ð¸ÐºÐ° Ð´ÑƒÐ±Ð»Ð¸Ñ€ÑƒÐµÑ‚ÑÑ ÑÑ‚Ñ€Ð¾ÐºÐ¾Ð¹ Ñ‚ÐµÐºÑƒÑ‰ÐµÐ³Ð¾ Ð´Ð½Ñ Ð² `traffic`.
pub struct Pacing {
    min_interval: Duration,
    daily_cap: u64,
    inner: Mutex<Inner>,
}

impl Pacing {
    pub fn new(min_interval: Duration, daily_cap: u64) -> Self {
        Self {
            min_interval,
            daily_cap,
            inner: Mutex::new(Inner {
                last: None,
                day: time::utc_day(time::now_ms()),
                requests_today: 0,
            }),
        }
    }

    /// Ð”Ð¾Ð¶Ð´Ð°Ñ‚ÑŒÑÑ Ñ€Ð°Ð·Ñ€ÐµÑˆÐµÐ½Ð¸Ñ Ð½Ð° ÑÐ»ÐµÐ´ÑƒÑŽÑ‰Ð¸Ð¹ Ð·Ð°Ð¿Ñ€Ð¾Ñ; Ð¸Ð½ÐºÑ€ÐµÐ¼ÐµÐ½Ñ‚ Ð´Ð½ÐµÐ²Ð½Ð¾Ð³Ð¾ ÑÑ‡Ñ‘Ñ‚Ñ‡Ð¸ÐºÐ°.
    /// Ð˜ÑÑ‡ÐµÑ€Ð¿Ð°Ð½ Ð¿Ð¾Ñ‚Ð¾Ð»Ð¾Ðº â€” Err(AppError::Budget).
    pub async fn acquire(&self) -> Result<(), AppError> {
        // 1) Ð¡Ð¸Ð½Ñ…Ñ€Ð¾Ð½Ð½Ð¾ Ñ€ÐµÑˆÐ¸Ñ‚ÑŒ, ÑÐºÐ¾Ð»ÑŒÐºÐ¾ Ð¶Ð´Ð°Ñ‚ÑŒ (guard Ð½Ðµ Ð¿ÐµÑ€ÐµÑÐµÐºÐ°ÐµÑ‚ await).
        let wait = {
            let mut g = self
                .inner
                .lock()
                .expect("Ð±Ð»Ð¾ÐºÐ¸Ñ€Ð¾Ð²ÐºÐ° Ð¿ÐµÐ¹ÑÐ¸Ð½Ð³Ð°");
            let today = time::utc_day(time::now_ms());
            if g.day != today {
                // ÐÐ¾Ð²Ñ‹Ð¹ Ð´ÐµÐ½ÑŒ UTC: ÑÐ±Ñ€Ð¾Ñ ÑÑ‡Ñ‘Ñ‚Ñ‡Ð¸ÐºÐ°, ÑÑ‚Ñ€Ð¾ÐºÐ° traffic Ð½Ð°Ñ‡Ð½Ñ‘Ñ‚ÑÑ Ð·Ð°Ð½Ð¾Ð²Ð¾.
                g.day = today;
                g.requests_today = 0;
            }
            if g.requests_today >= self.daily_cap {
                return Err(AppError::Budget(format!(
                    "Ð´Ð½ÐµÐ²Ð½Ð¾Ð¹ Ð¿Ð¾Ñ‚Ð¾Ð»Ð¾Ðº Ð¸ÑÑ‚Ð¾Ñ‡Ð½Ð¸ÐºÐ° Ð¸ÑÑ‡ÐµÑ€Ð¿Ð°Ð½ ({}/{})",
                    g.requests_today, self.daily_cap
                )));
            }
            match g.last.map(|l| l.elapsed()) {
                Some(elapsed) if elapsed < self.min_interval => Some(self.min_interval - elapsed),
                _ => None,
            }
        };

        // 2) ÐŸÐ°ÑƒÐ·Ð° Ð±ÐµÐ· ÑƒÐ´ÐµÑ€Ð¶Ð°Ð½Ð¸Ñ Ð±Ð»Ð¾ÐºÐ¸Ñ€Ð¾Ð²ÐºÐ¸.
        if let Some(w) = wait {
            tokio::time::sleep(w).await;
        }

        // 3) ÐžÑ‚Ð¼ÐµÑ‚Ð¸Ñ‚ÑŒ Ð·Ð°Ð¿Ñ€Ð¾Ñ.
        let mut g = self
            .inner
            .lock()
            .expect("Ð±Ð»Ð¾ÐºÐ¸Ñ€Ð¾Ð²ÐºÐ° Ð¿ÐµÐ¹ÑÐ¸Ð½Ð³Ð°");
        g.last = Some(std::time::Instant::now());
        g.requests_today += 1;
        Ok(())
    }

    /// Ð¡ÐºÐ¾Ð»ÑŒÐºÐ¾ Ð´ÐµÑ€Ð¶Ð°Ð»Ð¸ Ð¿Ð°ÑƒÐ·Ñƒ Ð¿ÐµÑ€ÐµÐ´ ÑÑ‚Ð¸Ð¼ Ð·Ð°Ð¿Ñ€Ð¾ÑÐ¾Ð¼ (Ð´Ð»Ñ ÑÑ‚Ñ€Ð¾ÐºÐ¸ Ð»Ð¾Ð³Ð°).
    pub fn interval_ms(&self) -> u64 {
        self.min_interval.as_millis() as u64
    }
}

/// Ð£Ñ‡ÐµÑÑ‚ÑŒ Ð·Ð°Ð¿Ñ€Ð¾Ñ/Ñ‚Ñ€Ð°Ñ„Ð¸Ðº Ð¸ÑÑ‚Ð¾Ñ‡Ð½Ð¸ÐºÐ° Ð² Ñ‚Ð°Ð±Ð»Ð¸Ñ†Ðµ traffic (ÑÑ‚Ñ€Ð¾ÐºÐ° Ñ‚ÐµÐºÑƒÑ‰ÐµÐ³Ð¾ Ð´Ð½Ñ).
pub fn record_traffic(conn: &rusqlite::Connection, bytes: u64) {
    let day = time::utc_day(time::now_ms());
    let _ = conn.execute(
        "INSERT INTO traffic(day, requests, bytes) VALUES(?1, 1, ?2)
         ON CONFLICT(day) DO UPDATE SET requests=requests+1, bytes=bytes+?2",
        rusqlite::params![day, bytes as i64],
    );
}
