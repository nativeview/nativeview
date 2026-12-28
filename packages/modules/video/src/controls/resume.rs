use std::collections::HashMap;
use std::sync::Mutex;

/// Pluggable persistence hook for per-media resume timestamps (e.g. `nativeview-storage`,
/// `localStorage`, SQLite, or server API).
pub trait ResumePositionStore: Send + Sync {
    /// Loads a previously saved resume timestamp in milliseconds for `media_key`.
    fn load(&self, media_key: &str) -> Option<u64>;
    /// Persists `position_ms` for `media_key`.
    fn save(&self, media_key: &str, position_ms: u64);
    /// Clears any saved resume timestamp for `media_key` (e.g. when playback completes).
    fn clear(&self, media_key: &str);
}

/// Thread-safe in-memory [`ResumePositionStore`] for tests and ephemeral sessions.
///
/// Updates existing keys in-place without reallocating a new `String` on steady-state progress ticks.
#[derive(Debug, Default)]
pub struct MemoryResumeStore {
    entries: Mutex<HashMap<String, u64>>,
}

impl MemoryResumeStore {
    /// Creates an empty in-memory resume store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl ResumePositionStore for MemoryResumeStore {
    fn load(&self, media_key: &str) -> Option<u64> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(media_key)
            .copied()
    }

    fn save(&self, media_key: &str, position_ms: u64) {
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = map.get_mut(media_key) {
            *slot = position_ms;
        } else {
            map.insert(media_key.to_owned(), position_ms);
        }
    }

    fn clear(&self, media_key: &str) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(media_key);
    }
}

/// Closure-backed [`ResumePositionStore`] adapter for wiring arbitrary app persistence.
pub struct FnResumeStore<L, S, C> {
    load_fn: L,
    save_fn: S,
    clear_fn: C,
}

impl<L, S, C> FnResumeStore<L, S, C>
where
    L: Fn(&str) -> Option<u64> + Send + Sync,
    S: Fn(&str, u64) + Send + Sync,
    C: Fn(&str) + Send + Sync,
{
    /// Constructs a closure-backed resume store.
    pub const fn new(load_fn: L, save_fn: S, clear_fn: C) -> Self {
        Self {
            load_fn,
            save_fn,
            clear_fn,
        }
    }
}

impl<L, S, C> ResumePositionStore for FnResumeStore<L, S, C>
where
    L: Fn(&str) -> Option<u64> + Send + Sync,
    S: Fn(&str, u64) + Send + Sync,
    C: Fn(&str) + Send + Sync,
{
    fn load(&self, media_key: &str) -> Option<u64> {
        (self.load_fn)(media_key)
    }
    fn save(&self, media_key: &str, position_ms: u64) {
        (self.save_fn)(media_key, position_ms);
    }
    fn clear(&self, media_key: &str) {
        (self.clear_fn)(media_key);
    }
}
