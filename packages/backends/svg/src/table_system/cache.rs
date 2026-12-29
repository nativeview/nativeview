//! Bounded storage for expensive, document-independent SVG fragments.
use nativeview_store::lru::SlabLru;
use std::hash::Hash;
use std::sync::{Arc, Mutex};

type CachedFragment<M> = Option<Arc<(String, M)>>;

/// Caches encoded content and its optional placement metadata across exports.
/// The key must include every input to the fragment. Never cache scoped IDs.
pub struct FragmentCache<K, M = ()>(Mutex<SlabLru<K, CachedFragment<M>>>);

impl<K: Eq + Hash + Clone, M> Default for FragmentCache<K, M> {
    fn default() -> Self {
        Self(Mutex::new(SlabLru::new(128, 16 * 1024 * 1024)))
    }
}

impl<K: Eq + Hash + Clone, M> FragmentCache<K, M> {
    /// Builds missing content outside the lock and remembers rejected inputs.
    /// Oversized fragments are returned uncached.
    pub fn get_or_build(
        &self,
        key: K,
        build: impl FnOnce() -> Option<(String, M)>,
    ) -> Option<Arc<(String, M)>> {
        if let Some(hit) = self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return hit.clone();
        }
        let item = build().map(Arc::new);
        let bytes = item.as_ref().map_or(0, |fragment| fragment.0.capacity());
        let mut cache = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if bytes <= cache.max_bytes() {
            cache.insert(key, item.clone(), bytes);
        }
        item
    }

    /// Discards all retained content on backend reset.
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}
