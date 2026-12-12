//! Opt-in runtime `nv.image` DevTools plugin, live [`Image`] node inspection, and
//! cache/decode telemetry recorder (`devtools` feature).

mod plugin;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use nativeview_engine::devtools::PluginValue;
use nativeview_media_fit::{ImageFit, ImageSampling};
use nativeview_store::{NodeId, NodeStore, Rgba};

use crate::{read_image_src, Image, ImageCache, ImageSrcView};

pub use plugin::{image_devtools_plugin, ImageDevToolsPlugin};

/// Stable DevTools plugin identifier for the image diagnostics panel.
pub const IMAGE_PLUGIN_ID: &str = "nv.image";

/// Maximum number of failed image loads retained by [`ImageDevToolsRecorder`].
pub const IMAGE_FAILURE_LOG_CAPACITY: usize = 128;

/// One recorded failed image load diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageLoadFailure {
    /// Optional `Image` node ID associated with the failure.
    pub node_id: Option<u32>,
    /// URL or source descriptor that failed to load/decode.
    pub source: String,
    /// Human-readable error or decode failure reason.
    pub reason: String,
}

impl ImageLoadFailure {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            (
                "node_id",
                self.node_id
                    .map_or(PluginValue::Null, |id| PluginValue::Int(i64::from(id))),
            ),
            ("source", PluginValue::str(self.source.clone())),
            ("reason", PluginValue::str(self.reason.clone())),
        ])
    }
}

/// Aggregated cache hit/miss, decode, memory, and failure telemetry snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImageTelemetrySnapshot {
    /// Cumulative image cache hits.
    pub cache_hits: u64,
    /// Cumulative image cache misses.
    pub cache_misses: u64,
    /// Cumulative successful image decodes.
    pub decode_count: u64,
    /// Cumulative failed image loads/decodes.
    pub decode_failures: u64,
    /// Resident decoded image entry count (from bound [`ImageCache`] or manual update).
    pub resident_entries: usize,
    /// Resident decoded RGBA memory footprint in bytes.
    pub resident_bytes: usize,
    /// Bounded recent failed-load log (oldest to newest).
    pub failed_loads: Vec<ImageLoadFailure>,
}

impl ImageTelemetrySnapshot {
    /// Cache hit rate percentage in `0.0..=100.0` (`0.0` when no lookups recorded).
    #[must_use]
    pub fn hit_rate_pct(&self) -> f64 {
        let total = self.cache_hits.saturating_add(self.cache_misses);
        if total == 0 {
            0.0
        } else {
            (self.cache_hits as f64 / total as f64) * 100.0
        }
    }

    /// Resident decoded cache footprint in KiB.
    #[must_use]
    pub fn resident_kib(&self) -> f64 {
        self.resident_bytes as f64 / 1024.0
    }
}

#[derive(Debug, Default)]
struct RecorderState {
    cache_hits: u64,
    cache_misses: u64,
    decode_count: u64,
    decode_failures: u64,
    manual_resident_entries: usize,
    manual_resident_bytes: usize,
    failed_loads: VecDeque<ImageLoadFailure>,
    revision: u64,
}

/// Thread-safe, cloneable recorder collecting image cache hit/miss, decode, memory, and load
/// failure telemetry for [`image_devtools_plugin`].
#[derive(Debug, Clone, Default)]
pub struct ImageDevToolsRecorder {
    inner: Arc<Mutex<RecorderState>>,
    cache: Option<Arc<ImageCache>>,
}

impl ImageDevToolsRecorder {
    /// Creates an unbound telemetry recorder (use [`Self::set_cache_usage`] or [`Self::with_cache`]
    /// to report resident cache footprint).
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(RecorderState::default())),
            cache: None,
        }
    }

    /// Creates a telemetry recorder bound to a live [`ImageCache`] so resident entry count and
    /// RGBA memory footprint are read live on every snapshot/poll.
    #[must_use]
    pub fn with_cache(cache: Arc<ImageCache>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(RecorderState::default())),
            cache: Some(cache),
        }
    }

    /// Increments the cache hit counter.
    pub fn record_cache_hit(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.cache_hits = guard.cache_hits.saturating_add(1);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Increments the cache miss counter.
    pub fn record_cache_miss(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.cache_misses = guard.cache_misses.saturating_add(1);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Records a completed image decode (and updates manual resident usage when no [`ImageCache`]
    /// is bound).
    pub fn record_decode(&self, _width: u32, _height: u32, decoded_bytes: usize) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.decode_count = guard.decode_count.saturating_add(1);
        if self.cache.is_none() {
            guard.manual_resident_entries = guard.manual_resident_entries.saturating_add(1);
            guard.manual_resident_bytes = guard.manual_resident_bytes.saturating_add(decoded_bytes);
        }
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Sets the reported resident cache entry count and RGBA byte footprint explicitly (useful on
    /// hosts that own a native platform image cache instead of [`ImageCache`]).
    pub fn set_cache_usage(&self, resident_entries: usize, resident_bytes: usize) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.manual_resident_entries = resident_entries;
        guard.manual_resident_bytes = resident_bytes;
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Appends a failed image load diagnostic into the bounded ring buffer.
    pub fn record_failure(
        &self,
        node_id: Option<NodeId>,
        source: impl Into<String>,
        reason: impl Into<String>,
    ) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.decode_failures = guard.decode_failures.saturating_add(1);
        if guard.failed_loads.len() >= IMAGE_FAILURE_LOG_CAPACITY {
            guard.failed_loads.pop_front();
        }
        guard.failed_loads.push_back(ImageLoadFailure {
            node_id: node_id.map(NodeId::raw),
            source: source.into(),
            reason: reason.into(),
        });
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Clears the failed-load diagnostic log.
    pub fn clear_log(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.failed_loads.clear();
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Returns a point-in-time [`ImageTelemetrySnapshot`].
    #[must_use]
    pub fn snapshot(&self) -> ImageTelemetrySnapshot {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (resident_entries, resident_bytes) = match &self.cache {
            Some(c) => (c.len(), c.total_bytes()),
            None => (guard.manual_resident_entries, guard.manual_resident_bytes),
        };
        ImageTelemetrySnapshot {
            cache_hits: guard.cache_hits,
            cache_misses: guard.cache_misses,
            decode_count: guard.decode_count,
            decode_failures: guard.decode_failures,
            resident_entries,
            resident_bytes,
            failed_loads: guard.failed_loads.iter().cloned().collect(),
        }
    }

    /// Monotonic revision counter bumped whenever telemetry changes.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).revision
    }
}

/// Decoded snapshot of one live [`Image`] node in a [`NodeStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageNodeInfo {
    /// Raw [`NodeId`] value.
    pub node_id: u32,
    /// Source kind (`"url"`, `"encoded-bytes"`, or `"none"`).
    pub source_kind: &'static str,
    /// URL string or concise inline-bytes summary.
    pub source_label: String,
    /// Byte length of inline encoded bytes (`0` for URL or empty sources).
    pub inline_bytes: usize,
    /// Accessible alt text.
    pub alt: String,
    /// Object-fit placement mode.
    pub fit: ImageFit,
    /// Resampling filter mode.
    pub sampling: ImageSampling,
    /// Optional tint color.
    pub tint: Option<Rgba>,
    /// Optional intrinsic width hint in px.
    pub intrinsic_width: Option<u16>,
    /// Optional intrinsic height hint in px.
    pub intrinsic_height: Option<u16>,
    /// Estimated RGBA byte footprint (`w * h * 4` when intrinsic dimensions exist, else `inline_bytes`).
    pub estimated_bytes: usize,
}

impl ImageNodeInfo {
    /// Formats intrinsic dimensions as `"WxH"` or `"auto"`.
    #[must_use]
    pub fn dimensions_label(&self) -> String {
        match (self.intrinsic_width, self.intrinsic_height) {
            (Some(w), Some(h)) => format!("{w}x{h}"),
            (Some(w), None) => format!("{w}x?"),
            (None, Some(h)) => format!("?x{h}"),
            (None, None) => "auto".to_owned(),
        }
    }

    /// Estimated memory footprint in KiB.
    #[must_use]
    pub fn estimated_kib(&self) -> f64 {
        self.estimated_bytes as f64 / 1024.0
    }

    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("node_id", PluginValue::Int(i64::from(self.node_id))),
            ("source_kind", PluginValue::str(self.source_kind)),
            ("source", PluginValue::str(self.source_label.clone())),
            ("inline_bytes", PluginValue::Int(self.inline_bytes as i64)),
            ("alt", PluginValue::str(self.alt.clone())),
            ("fit", PluginValue::str(format!("{:?}", self.fit))),
            ("sampling", PluginValue::str(format!("{:?}", self.sampling))),
            (
                "tint",
                self.tint.map_or(PluginValue::Null, |c| {
                    PluginValue::str(format!(
                        "#{:02x}{:02x}{:02x}{:02x}",
                        c.r(),
                        c.g(),
                        c.b(),
                        c.a()
                    ))
                }),
            ),
            (
                "intrinsic_width",
                self.intrinsic_width
                    .map_or(PluginValue::Null, |w| PluginValue::Int(i64::from(w))),
            ),
            (
                "intrinsic_height",
                self.intrinsic_height
                    .map_or(PluginValue::Null, |h| PluginValue::Int(i64::from(h))),
            ),
            ("estimated_kib", PluginValue::Float(self.estimated_kib())),
        ])
    }
}

/// Inspects a single [`Image`] node directly from `store`, returning `None` if `id` has no
/// [`Image`] row.
#[must_use]
pub fn inspect_image_node(store: &NodeStore, id: NodeId) -> Option<ImageNodeInfo> {
    let row = store.try_row::<Image>(id)?;
    let (source_kind, source_label, inline_bytes) = match read_image_src(store, row.src()) {
        Some(ImageSrcView::Url(url)) => ("url", url.to_owned(), 0usize),
        Some(ImageSrcView::EncodedBytes(bytes)) => (
            "encoded-bytes",
            format!("inline ({} B)", bytes.len()),
            bytes.len(),
        ),
        None => ("none", "<none>".to_owned(), 0usize),
    };
    let intrinsic_width = row.intrinsic_width();
    let intrinsic_height = row.intrinsic_height();
    let estimated_bytes = match (intrinsic_width, intrinsic_height) {
        (Some(w), Some(h)) => usize::from(w) * usize::from(h) * 4,
        _ => inline_bytes,
    };
    Some(ImageNodeInfo {
        node_id: id.raw(),
        source_kind,
        source_label,
        inline_bytes,
        alt: row.alt().to_owned(),
        fit: row.fit(),
        sampling: row.sampling(),
        tint: row.tint(),
        intrinsic_width,
        intrinsic_height,
        estimated_bytes,
    })
}

/// Inspects every live [`Image`] node in `store` in node-list order.
#[must_use]
pub fn inspect_image_nodes(store: &NodeStore) -> Vec<ImageNodeInfo> {
    store
        .live_nodes()
        .filter_map(|id| inspect_image_node(store, id))
        .collect()
}
