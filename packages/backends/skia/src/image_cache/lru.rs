//! Thread-safe bounded LRU image cache backed by [`crate::slab_lru::SlabLru`] with `O(1)`
//! zero-allocation touch and eviction under strict entry and byte budgets.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::data_uri::decode_image_uri;
use super::png::decode_png;
use super::{
    DecodedImage, ImageDecodeError, ImageSlotHandle, DEFAULT_MAX_CACHE_BYTES,
    DEFAULT_MAX_CACHE_ENTRIES,
};
use crate::slab_lru::SlabLru;

/// Thread-safe bounded LRU cache for decoded PNG and raw RGBA images.
#[derive(Debug)]
pub struct ImageCache {
    inner: Mutex<SlabLru<Arc<str>, Arc<DecodedImage>>>,
    mutation_epoch: AtomicU64,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_CACHE_ENTRIES, DEFAULT_MAX_CACHE_BYTES)
    }
}

impl ImageCache {
    /// Returns the process-wide shared [`ImageCache`].
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<ImageCache>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::default())))
    }

    /// Creates a new [`ImageCache`] bounded by both `max_entries` and `max_bytes`.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let inner = Mutex::new(SlabLru::with_initial_capacity(
            max_entries,
            max_bytes,
            max_entries.min(64),
        ));
        // Eagerly prime OS mutex storage so steady-state lookups incur zero heap allocations.
        drop(inner.lock());
        Self {
            inner,
            mutation_epoch: AtomicU64::new(1),
        }
    }

    /// Monotonic epoch bumped on every cache insert, replacement, or clear (never on hits).
    #[inline]
    pub fn epoch(&self) -> u64 {
        self.mutation_epoch.load(Ordering::Acquire)
    }

    /// Returns a cached image by key, updating its LRU recency in `O(1)` with zero heap allocations.
    pub fn get(&self, key: &str) -> Option<Arc<DecodedImage>> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.get_mut(key).map(|img| Arc::clone(img))
    }

    /// Inserts a validated raw RGBA8888 buffer under `key` and returns its cached handle.
    pub fn insert_raw_rgba(
        &self,
        key: impl Into<String>,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<Arc<DecodedImage>, ImageDecodeError> {
        let decoded = Arc::new(DecodedImage::from_rgba(width, height, rgba)?);
        let bytes = decoded.byte_len();
        let arc_key: Arc<str> = Arc::from(key.into());
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let _ = guard.insert_with_slot(arc_key, Arc::clone(&decoded), bytes);
        self.mutation_epoch.fetch_add(1, Ordering::Release);
        Ok(decoded)
    }

    /// Decodes raw PNG bytes and caches the resulting image under `key`.
    pub fn get_or_decode_png_bytes(
        &self,
        key: &str,
        png_bytes: &[u8],
    ) -> Result<Arc<DecodedImage>, ImageDecodeError> {
        if let Some(hit) = self.get(key) {
            return Ok(hit);
        }
        let decoded = Arc::new(decode_png(png_bytes)?);
        let bytes = decoded.byte_len();
        let arc_key: Arc<str> = Arc::from(key);
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let _ = guard.insert_with_slot(arc_key, Arc::clone(&decoded), bytes);
        self.mutation_epoch.fetch_add(1, Ordering::Release);
        Ok(decoded)
    }

    /// Resolves `src` from the cache or decodes it on demand, returning `(slot, Arc<DecodedImage>)`
    /// plus the cache epoch so callers can cache a `Copy` [`ImageSlotHandle`] with zero `Arc`
    /// pinning and zero per-frame URI hashing.
    pub fn get_or_decode_with_slot(
        &self,
        src: &str,
    ) -> Result<(u32, Arc<DecodedImage>, u64), ImageDecodeError> {
        if src.is_empty() {
            return Err(ImageDecodeError::InvalidDataUri);
        }
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((slot, img)) = guard.get_slot_and_value_mut(src) {
                return Ok((slot, Arc::clone(img), self.epoch()));
            }
        }
        let decoded = Arc::new(decode_image_uri(src)?);
        let bytes = decoded.byte_len();
        let arc_key: Arc<str> = Arc::from(src);
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (slot_opt, _) = guard.insert_with_slot(arc_key, Arc::clone(&decoded), bytes);
        let next_epoch = self.mutation_epoch.fetch_add(1, Ordering::Release) + 1;
        let slot = slot_opt.unwrap_or(u32::MAX);
        Ok((slot, decoded, next_epoch))
    }

    /// Resolves `src` once at display-list build time into a compact `Copy` [`ImageSlotHandle`]
    /// without pinning `Arc<DecodedImage>`. Returns `None` if `src` is invalid or oversized.
    pub fn resolve_handle(&self, src: &str) -> Option<ImageSlotHandle> {
        let (slot, decoded, cache_epoch) = self.get_or_decode_with_slot(src).ok()?;
        if slot == u32::MAX {
            return None;
        }
        Some(ImageSlotHandle {
            slot,
            decoded_id: decoded.id(),
            cache_epoch,
        })
    }

    /// Resolves `src` from the cache or decodes it on demand (`data:image/png;base64,...`,
    /// `data:image/rgba;width=W;height=H;base64,...`, or `file://...`).
    pub fn get_or_decode(&self, src: &str) -> Result<Arc<DecodedImage>, ImageDecodeError> {
        self.get_or_decode_with_slot(src).map(|(_, img, _)| img)
    }

    /// Registers raw PNG bytes under a deterministic content-addressed cache key and returns the key.
    pub fn register_png_bytes(&self, png_bytes: &[u8]) -> Result<String, ImageDecodeError> {
        let key = format!("nve-mem://png/{:016x}-{}", nve_abi::xxh64(png_bytes, 0), png_bytes.len());
        let _ = self.get_or_decode_png_bytes(&key, png_bytes)?;
        Ok(key)
    }

    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total_bytes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .live_bytes()
    }

    pub fn clear(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
        self.mutation_epoch.fetch_add(1, Ordering::Release);
    }
}
