use crate::slots::MINUTE_MS;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiter {
    pub holder: String,
    pub wants: Vec<String>,
    pub priority: i32,
    pub minutes: u32,
    pub asked_at_ms: i64,
}

impl Waiter {
    /// One level up for each twice-the-asked-time waited, so a low priority still gets its turn.
    pub(crate) fn priority_at(&self, now_ms: i64) -> i64 {
        let waited = now_ms.saturating_sub(self.asked_at_ms).max(0);
        i64::from(self.priority) + waited / (2 * i64::from(self.minutes.max(1)) * MINUTE_MS)
    }
}
