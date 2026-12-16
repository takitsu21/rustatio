use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

const RETRY_BASE_SECS: u64 = 5;
const RETRY_MAX_SECS: u64 = 300;
const RETRY_MAX_SHIFT: u32 = 6;

/// Delay before retrying a failed workflow file deletion.
pub fn retry_delay(attempt: u32) -> Duration {
    Duration::from_secs((RETRY_BASE_SECS << attempt.min(RETRY_MAX_SHIFT)).min(RETRY_MAX_SECS))
}

/// Log the first failure and every sixth failure, keeping permanent errors quiet.
pub const fn should_log_retry_failure(attempt: u32) -> bool {
    attempt == 0 || attempt.is_multiple_of(6)
}

#[derive(Debug, Clone, Copy)]
struct RetryEntry {
    attempts: u32,
    next: Instant,
}

#[derive(Default)]
pub struct RetryQueue<K> {
    entries: HashMap<K, RetryEntry>,
}

impl<K: Eq + Hash> RetryQueue<K> {
    pub fn waiting(&self, key: &K, now: Instant) -> bool {
        self.entries.get(key).is_some_and(|entry| now < entry.next)
    }

    pub fn clear(&mut self, key: &K) {
        self.entries.remove(key);
    }

    /// Record a failed attempt and return its zero-based attempt number.
    pub fn record(&mut self, key: K, now: Instant) -> u32 {
        let attempts = self.entries.get(&key).map_or(0, |entry| entry.attempts);
        self.entries
            .insert(key, RetryEntry { attempts: attempts + 1, next: now + retry_delay(attempts) });
        attempts
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
        self.entries.retain(|key, _| keep(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_backs_off_and_caps() {
        assert_eq!(retry_delay(0), Duration::from_secs(5));
        assert_eq!(retry_delay(1), Duration::from_secs(10));
        assert_eq!(retry_delay(6), Duration::from_secs(300));
        assert_eq!(retry_delay(20), Duration::from_secs(300));
        assert!(should_log_retry_failure(0));
        assert!(!should_log_retry_failure(1));
        assert!(should_log_retry_failure(6));
    }

    #[test]
    fn queue_tracks_waiting_clear_and_retention() {
        let now = Instant::now();
        let mut queue = RetryQueue::default();
        assert_eq!(queue.record("one", now), 0);
        assert!(queue.waiting(&"one", now + Duration::from_secs(4)));
        assert!(!queue.waiting(&"one", now + Duration::from_secs(5)));
        assert_eq!(queue.record("one", now + Duration::from_secs(5)), 1);
        assert!(queue.waiting(&"one", now + Duration::from_secs(14)));
        assert!(!queue.waiting(&"one", now + Duration::from_secs(15)));
        queue.record("two", now);
        queue.retain(|key| *key == "one");
        assert!(!queue.waiting(&"two", now));
        queue.clear(&"one");
        assert!(!queue.waiting(&"one", now));
    }
}
