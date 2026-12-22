//! Bounded O(1) Clock-evicted [`ThemeStyleCache`] mapping `(expr_id, theme.epoch, env_hash) -> Arc<PackedStyle>`.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::sync::Arc;

use nativeview_abi::hash::HashMap;

use super::PackedStyle;
use crate::tokens::{StyleEnv, ThemeValues};
use crate::TypedStyle;

/// Composite cache key `(expr_id, theme_epoch, env_hash)` for [`ThemeStyleCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ThemeCacheKey {
    expr_id: u64,
    theme_epoch: u64,
    env_hash: u64,
}

#[derive(Default)]
struct ThemeCacheInner {
    map: HashMap<ThemeCacheKey, (Arc<PackedStyle>, Cell<bool>)>,
    clock: Vec<ThemeCacheKey>,
    hand: usize,
}

/// Bounded O(1) cache mapping `(expr_id, theme.epoch, env.env_hash()) -> Arc<PackedStyle>`.
///
/// Cache hits perform zero heap allocations (`RefCell::borrow` + `HashMap::get` + `Arc::clone`).
/// When full, bounded O(1)-amortized Clock (second-chance) eviction replaces one cold entry
/// in-place so dual-theme split-screens and `max_entries + 1` working sets never thrash.
pub struct ThemeStyleCache {
    max_entries: usize,
    inner: RefCell<ThemeCacheInner>,
}

impl fmt::Debug for ThemeStyleCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThemeStyleCache")
            .field("max_entries", &self.max_entries)
            .field("len", &self.len())
            .finish()
    }
}

impl Default for ThemeStyleCache {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeStyleCache {
    /// Default maximum number of cached [`PackedStyle`] entries per scope.
    pub const DEFAULT_MAX_ENTRIES: usize = 1024;

    /// Creates a [`ThemeStyleCache`] with [`Self::DEFAULT_MAX_ENTRIES`].
    #[inline]
    pub fn new() -> Self {
        Self::with_capacity(Self::DEFAULT_MAX_ENTRIES)
    }

    /// Creates a [`ThemeStyleCache`] bounded to at most `max_entries` (minimum `1`).
    #[inline]
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            inner: RefCell::new(ThemeCacheInner::default()),
        }
    }

    /// Returns the number of cached entries currently held.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.borrow().map.len()
    }

    /// Returns `true` when the cache is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.borrow().map.is_empty()
    }

    /// Returns the maximum capacity bound of this cache.
    #[inline]
    pub const fn max_entries(&self) -> usize {
        self.max_entries
    }

    /// Removes all cached entries while retaining backing capacity.
    #[inline]
    pub fn clear(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.map.clear();
        inner.clock.clear();
        inner.hand = 0;
    }

    /// Looks up `(id, theme.epoch, env.env_hash())` in O(1) (0 heap allocations on hit), or
    /// resolves via `resolve`, packs, inserts, and returns the cached `Arc<PackedStyle>`.
    #[inline]
    pub fn get_or_resolve(
        &self,
        id: u64,
        theme: &ThemeValues,
        env: &StyleEnv,
        resolve: fn(&ThemeValues, &StyleEnv) -> TypedStyle,
    ) -> Arc<PackedStyle> {
        self.get_or_resolve_with(id, theme, env, resolve)
    }

    /// Generic closure counterpart to [`Self::get_or_resolve`].
    pub fn get_or_resolve_with(
        &self,
        id: u64,
        theme: &ThemeValues,
        env: &StyleEnv,
        resolve: impl FnOnce(&ThemeValues, &StyleEnv) -> TypedStyle,
    ) -> Arc<PackedStyle> {
        let key = ThemeCacheKey {
            expr_id: id,
            theme_epoch: theme.epoch,
            env_hash: env.env_hash(),
        };
        if let Some((hit, used)) = self.inner.borrow().map.get(&key) {
            used.set(true);
            return Arc::clone(hit);
        }
        let packed = PackedStyle::new_arc(resolve(theme, env));
        let mut inner = self.inner.borrow_mut();
        if let Some((existing, used)) = inner.map.get(&key) {
            used.set(true);
            return Arc::clone(existing);
        }
        if inner.map.len() >= self.max_entries {
            let len = inner.clock.len();
            if len == 0 {
                inner.map.clear();
                inner.hand = 0;
            } else {
                let mut hand = inner.hand % len;
                for _ in 0..(len * 2 + 1) {
                    let candidate = inner.clock[hand];
                    let evict = match inner.map.get(&candidate) {
                        Some((_, used)) if used.get() => {
                            used.set(false);
                            false
                        }
                        _ => true,
                    };
                    if evict {
                        inner.map.remove(&candidate);
                        inner.clock[hand] = key;
                        inner.hand = (hand + 1) % len;
                        inner.map.insert(key, (Arc::clone(&packed), Cell::new(false)));
                        return packed;
                    }
                    hand = (hand + 1) % len;
                }
                let victim = inner.clock[hand];
                inner.map.remove(&victim);
                inner.clock[hand] = key;
                inner.hand = (hand + 1) % len;
                inner.map.insert(key, (Arc::clone(&packed), Cell::new(false)));
                return packed;
            }
        }
        inner.clock.push(key);
        inner.map.insert(key, (Arc::clone(&packed), Cell::new(false)));
        packed
    }
}

thread_local! {
    static THREAD_STYLE_CACHE: ThemeStyleCache = ThemeStyleCache::new();
}

/// Runs `f` with access to the current thread's bounded [`ThemeStyleCache`].
#[inline]
pub fn with_thread_style_cache<R>(f: impl FnOnce(&ThemeStyleCache) -> R) -> R {
    THREAD_STYLE_CACHE.with(f)
}
