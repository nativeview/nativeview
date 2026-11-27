//! Thread-safe bounded LRU image cache backed by [`crate::slab_lru::SlabLru`] with `O(1)`
//! zero-allocation touch and eviction under strict entry and byte budgets.

use std::sync::{Arc, Mutex, OnceLock};

use super::data_uri::decode_image_uri;
use super::png::decode_png;
use super::{
    DecodedImage, ImageDecodeError, DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_CACHE_ENTRIES,
};
use crate::slab_lru::SlabLru;

/// Thread-safe bounded LRU cache for decoded PNG and raw RGBA images.
#[derive(Debug)]
pub struct ImageCache {
    inner: Mutex<SlabLru<Arc<str>, Arc<DecodedImage>>>,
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
        Self { inner }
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
        guard.insert(arc_key, Arc::clone(&decoded), bytes);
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
        guard.insert(arc_key, Arc::clone(&decoded), bytes);
        Ok(decoded)
    }

    /// Resolves `src` from the cache or decodes it on demand (`data:image/png;base64,...`,
    /// `data:image/rgba;width=W;height=H;base64,...`, or `file://...`).
    pub fn get_or_decode(&self, src: &str) -> Result<Arc<DecodedImage>, ImageDecodeError> {
        if src.is_empty() {
            return Err(ImageDecodeError::InvalidDataUri);
        }
        if let Some(hit) = self.get(src) {
            return Ok(hit);
        }
        let decoded = Arc::new(decode_image_uri(src)?);
        let bytes = decoded.byte_len();
        let arc_key: Arc<str> = Arc::from(src);
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(arc_key, Arc::clone(&decoded), bytes);
        Ok(decoded)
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
    }
}
