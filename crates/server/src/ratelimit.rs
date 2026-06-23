//! Einfacher In-Memory-Rate-Limiter (Sliding Window) für sensible Endpunkte
//! wie Login. Für M1 ausreichend; produktiv kann zusätzlich ein IP-basierter
//! Tower-Layer (z. B. `tower_governor`) davorgeschaltet werden.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct RateLimiter {
    inner: Mutex<HashMap<String, Vec<Instant>>>,
    max: usize,
    window: Duration,
}

impl RateLimiter {
    #[must_use]
    pub fn new(max: usize, window: Duration) -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            max,
            window,
        }
    }

    /// Registriert einen Versuch für `key` und gibt `true` zurück, wenn er
    /// innerhalb des Limits liegt.
    pub fn check(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut map = self.inner.lock().expect("rate-limiter poisoned");

        // Gelegentliches Aufräumen, um unbegrenztes Wachstum zu vermeiden.
        if map.len() > 10_000 {
            map.retain(|_, hits| hits.iter().any(|t| now.duration_since(*t) < self.window));
        }

        let hits = map.entry(key.to_string()).or_default();
        hits.retain(|t| now.duration_since(*t) < self.window);
        if hits.len() >= self.max {
            false
        } else {
            hits.push(now);
            true
        }
    }
}
