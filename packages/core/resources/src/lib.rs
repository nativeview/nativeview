//! Capability-agnostic asset loading, font resolution, resource decoding, async worker pipelines,
//! zero-copy external-frame leases, and unified OS memory-pressure dispatch for Native View Engine.
//!
//! ![NodeStore Data-Oriented Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (which re-exports this crate as `nativeview::resources` when `desktop` is enabled).
//! Depend on `nativeview-resources` directly when implementing custom [`AssetSource`] schemes,
//! [`ResourceDecoder`] codecs, [`FontSource`] providers, [`external_frame::ExternalFrameSource`]
//! video/camera producers, or [`MemoryTrimParticipant`] caches.
//!
//! ## Quick Start
//!
//! Register an in-memory font face and trim caches cleanly through [`MemoryPressureHub`]:
//!
//! ```rust
//! use std::sync::Arc;
//! use nativeview_resources::{
//!     FontFaceData, FontQuery, FontSource, FontSourceChain, MemoryFontSource, MemoryPressureHub,
//!     MemoryPressureLevel, MemoryTrimOutcome, MemoryTrimParticipant,
//! };
//!
//! // Font resolution chain:
//! let mem_fonts = Arc::new(MemoryFontSource::new());
//! mem_fonts.register_face(FontFaceData::new("Inter", b"\x00\x01\x00\x00demo".to_vec()));
//! let fonts = FontSourceChain::with_sources([mem_fonts as Arc<dyn FontSource>]);
//! let face = fonts.load_font(&FontQuery::new("Inter")).unwrap().unwrap();
//! assert_eq!(face.family.as_ref(), "Inter");
//!
//! // Memory-pressure trim broadcast:
//! struct DemoCache;
//! impl MemoryTrimParticipant for DemoCache {
//!     fn name(&self) -> &'static str { "demo-cache" }
//!     fn trim_memory(&self, _level: MemoryPressureLevel) -> MemoryTrimOutcome {
//!         MemoryTrimOutcome { bytes_freed: 1024, entries_evicted: 4 }
//!     }
//! }
//! let hub = MemoryPressureHub::new();
//! let _guard = hub.register_scoped(Arc::new(DemoCache));
//! let report = hub.notify(MemoryPressureLevel::Moderate);
//! assert_eq!(report.bytes_freed, 1024);
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - [`asset`] — Pluggable [`AssetSource`] trait, copy-on-write [`AssetSourceChain`], symlink-safe
//!   path utilities, and native `file://` loader.
//! - [`decoder`] — Typed [`ResourceDecoder`] trait and [`DecoderChain`] registry.
//! - [`font`] — `wasm32`-clean [`FontSource`], [`FontSourceChain`], [`FontFormat`] sniffing, and
//!   [`MemoryFontSource`].
//! - [`pipeline`] — Generation-fenced [`AsyncResourceState`], [`CoalescedWake`], [`ResourceClock`],
//!   and native bounded [`ResourceWorkerPool`].
//! - [`external_frame`] — Zero-copy RAII external-frame leases, backpressure gate, latest-frame
//!   hub, and CPU YUV/HDR decoding.
//! - [`memory_pressure`] — Zero-alloc, deadlock-free [`MemoryPressureHub`] broadcast coordinator.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod asset;
mod chain;
pub mod decoder;
pub mod external_frame;
pub mod font;
#[cfg(all(feature = "proc-macro", not(target_family = "wasm")))]
pub mod macro_support;
pub mod memory_pressure;
pub mod pipeline;
pub mod sfnt;
pub mod word_pack;

#[cfg(not(target_arch = "wasm32"))]
pub use asset::{open_bounded_file, read_bounded_file, read_contained_file, FileAssetSource};
pub use asset::{
    decode_relative_asset_path, file_uri_for_path, is_uri_ascii_space, is_windows_device_name, percent_decode_path,
    strip_uri_scheme, trim_uri_ascii, validate_relative_asset_path, AssetBytes, APP_ASSET_DIR,
    AssetError, AssetPayload, AssetSource, AssetSourceChain,
    DEFAULT_MAX_ASSET_BYTES,
};
pub use decoder::{DecodedResource, DecoderChain, ResourceDecodeError, ResourceDecoder};
pub use font::{
    empty_arc_str, FaceIndex, FontFaceData, FontFormat, FontQuery, FontSource, FontSourceChain,
    MemoryFontSource,
};
pub use memory_pressure::{
    MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant, MemoryTrimRegistration,
    MemoryTrimReport, ParticipantId,
};
pub use nativeview_abi::{MemoryPressureLevel, NvMemoryTrimReport};
pub use nativeview_store::next_nonzero_u64;
#[cfg(not(target_arch = "wasm32"))]
pub use pipeline::{
    EnqueueOutcome, ResourceWorkerConfig, ResourceWorkerJob, ResourceWorkerPool,
    DEFAULT_MAX_WORKER_QUEUE_CAP,
};
pub use pipeline::{AsyncResourceState, CoalescedWake, ResourceClock, ResourceGeneration};
#[cfg(not(target_arch = "wasm32"))]
pub use pipeline::TimedNodeStates;
pub use sfnt::{extract_ttc_face, sfnt_glyph_count};
