//! Bounded memory + entry-count LRU cache with intrinsic-width memoization for
//! [`super::transform::ImageTransformService`].

use std::collections::{HashMap, VecDeque};

use bytes::Bytes;

use super::NegotiatedImageFormat;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct CacheKey {
    pub(super) path: String,
    pub(super) target_w: u32,
    pub(super) format: NegotiatedImageFormat,
}

#[derive(Clone)]
pub(super) struct CachedVariant {
    pub(super) bytes: Bytes,
    pub(super) etag: String,
    pub(super) format: NegotiatedImageFormat,
}

#[derive(Default)]
pub(super) struct BoundedLruCache {
    pub(super) map: HashMap<CacheKey, CachedVariant>,
    pub(super) order: VecDeque<CacheKey>,
    pub(super) total_bytes: usize,
    /// Bounded map of logical source path -> intrinsic pixel width so widths `> intrinsic_width`
    /// resolve to the exact same post-clamp `CacheKey` without cache amplification.
    pub(super) known_widths: HashMap<String, u32>,
}

impl BoundedLruCache {
    pub(super) fn get(&mut self, key: &CacheKey) -> Option<CachedVariant> {
        let entry = self.map.get(key)?.clone();
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.clone());
        Some(entry)
    }

    pub(super) fn record_intrinsic_width(&mut self, path: &str, width: u32, max_entries: usize) {
        let limit = max_entries.saturating_mul(4).max(64);
        if self.known_widths.len() >= limit && !self.known_widths.contains_key(path) {
            self.known_widths.clear();
        }
        self.known_widths.insert(path.to_owned(), width);
    }

    pub(super) fn invalidate_path(&mut self, clean_path: &str) {
        self.known_widths.remove(clean_path);
        let mut evicted_bytes = 0usize;
        self.map.retain(|k, v| {
            if k.path == clean_path {
                evicted_bytes = evicted_bytes.saturating_add(v.bytes.len());
                false
            } else {
                true
            }
        });
        self.total_bytes = self.total_bytes.saturating_sub(evicted_bytes);
        self.order.retain(|k| k.path != clean_path);
    }

    pub(super) fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.known_widths.clear();
        self.total_bytes = 0;
    }

    pub(super) fn put(
        &mut self,
        key: CacheKey,
        val: CachedVariant,
        max_entries: usize,
        max_bytes: usize,
    ) {
        if max_entries == 0 || max_bytes == 0 || val.bytes.len() > max_bytes {
            return;
        }
        if let Some(prev) = self.map.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.bytes.len());
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
        }
        while (self.map.len() >= max_entries
            || self.total_bytes.saturating_add(val.bytes.len()) > max_bytes)
            && let Some(oldest) = self.order.pop_front()
        {
            if let Some(removed) = self.map.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes.len());
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(val.bytes.len());
        self.order.push_back(key.clone());
        self.map.insert(key, val);
    }
}
