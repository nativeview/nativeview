//! Standalone image capability module for **Native View Engine**.
//!
//! `nativeview-image` brings together the `nv.image` scene table ([`Image`]), the zero-copy
//! `nv.res.image_src` flat resource ([`ImageSrc`] / [`ImageSrcView`]), quantized decode policy
//! ([`IMAGE_CACHE_POLICY`]), a thread-safe bounded LRU [`ImageCache`] with a pure-Rust streaming
//! downscaling PNG decoder and `data:`/`file://` loaders, pluggable
//! [`nativeview_resources::AssetSource`] and [`nativeview_resources::ResourceDecoder`] chains, and
//! the `nv_image_cache_*` C ABI ([`c_api`]) shared with Apple, GTK, Qt, Windows, Android, and
//! Flutter hosts.
//!
//! ![Native View Engine Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Encode or decode a PNG and store it in an [`ImageCache`]:
//!
//! ```rust
//! use nativeview_image::{encode_rgba_png, ImageCache};
//!
//! // Encode a 2x2 opaque blue RGBA image into a PNG byte stream.
//! let rgba = [0x22u8, 0x66, 0xEE, 0xFF].repeat(4);
//! let png = encode_rgba_png(2, 2, &rgba).unwrap();
//!
//! let cache = ImageCache::new(32, 8 * 1024 * 1024);
//! let key = cache.register_png_bytes(&png).unwrap();
//! let decoded = cache.get(&key).expect("cached image");
//! assert_eq!((decoded.width(), decoded.height()), (2, 2));
//! assert_eq!(decoded.pixel_clamped(0, 0).b, 0xEE);
//! ```
//!
//! Store image metadata directly in a [`nativeview_store::NodeStore`] using the 7-word [`Image`]
//! table and read back [`ImageSrc`] with zero allocations:
//!
//! ```rust
//! use nativeview_image::{read_image_src, Image, ImageFit, ImageSrc, ImageSrcView};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! let node = {
//!     let mut tx = store.tx();
//!     let n = tx.create();
//!     tx.set_children(NodeId::ROOT, &[n]);
//!     let src = ImageSrc::from("https://nativeview.org/assets/docs/logo.svg");
//!     tx.edit::<Image>(n)
//!         .src(Some(&src))
//!         .alt("Native View logo")
//!         .fit(ImageFit::Contain)
//!         .intrinsic_width(Some(128))
//!         .intrinsic_height(Some(128));
//!     tx.commit_into(&mut changes);
//!     n
//! };
//!
//! let row = store.try_row::<Image>(node).unwrap();
//! assert_eq!(row.alt(), "Native View logo");
//! assert_eq!(
//!     read_image_src(&store, row.src()),
//!     Some(ImageSrcView::Url("https://nativeview.org/assets/docs/logo.svg")),
//! );
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `c-api` | No | Exports `#[unsafe(no_mangle)]` `nv_image_cache_*` C ABI symbols in [`c_api`] for native C++/Swift/Java/Dart hosts. Leave disabled in app dylibs. |
//! | `layout` | No | Enables `layout_hooks::ImageMeasureHook` for intrinsic replaced-element sizing in `nativeview-layout`. |
//!
//! ## Key Types & Modules
//!
//! - [`table`] — [`Image`] (`nv.image`) word table, [`ImageSrc`] / [`ImageSrcView`] flat resource,
//!   and [`read_image_src`].
//! - [`cache`] — [`ImageCache`], [`DecodedImage`], [`ImageSlotHandle`], [`ImageLookup`],
//!   [`DecodeMode`], pure-Rust streaming PNG encoder/decoder, and `data:`/`file://` URI decoding.
//! - [`loader`] — Pluggable [`image_decoders`] chain, [`PngResourceDecoder`],
//!   [`DataUriAssetSource`], and [`RegisteredBytesAssetSource`].
//! - [`policy`] — Shared [`IMAGE_CACHE_POLICY`], quantized [`IMAGE_DECODE_BUCKETS`], and bucket
//!   selection math.
//! - [`c_api`] — Inbound `nv_image_cache_*` C ABI policy engine ([`c_api::NvImageCache`]) for
//!   native platform hosts.
//! - [`drag`] — [`ImageDragContributor`] for dragging URL-backed or `alt`-text image nodes.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Inbound `nv_image_cache_*` C ABI exposing the shared LRU image cache policy to native hosts.
pub mod c_api;
/// Thread-safe bounded LRU [`ImageCache`], streaming PNG codec, and `data:`/`file://` loaders.
pub mod cache;
/// Bounded, atomic, off-UI disk cache for encoded image bytes (`DiskImageCache`, `CachingAssetSource`).
#[cfg(not(target_arch = "wasm32"))]
pub mod disk_cache;
/// Drag-and-drop payload contributor for [`Image`] (`nv.image`) nodes.
pub mod drag;
/// Synchronous off-UI `http://`/`https://` [`nativeview_resources::AssetSource`] (`HttpImageAssetSource`).
#[cfg(not(target_arch = "wasm32"))]
pub mod http_source;
/// Opt-in intrinsic replaced-element measure hook (`ImageMeasureHook`) for `nativeview-layout`.
#[cfg(feature = "layout")]
pub mod layout_hooks;
/// Pluggable image asset-source and decoder chains built on `nativeview-resources`.
pub mod loader;
/// Shared quantization buckets, retry backoff, and cache policy constants.
pub mod policy;
/// `nv.image` sparse word table and `nv.res.image_src` zero-copy flat resource.
pub mod table;

#[cfg(not(target_arch = "wasm32"))]
pub use disk_cache::{CachingAssetSource, DiskImageCache, DiskImageCacheStats};
pub use drag::{register_image_drag_contributor, ImageDragContributor};
#[cfg(not(target_arch = "wasm32"))]
pub use http_source::{HttpImageAssetSource, HttpImageTransport, StdHttpTransport};
#[cfg(feature = "layout")]
pub use layout_hooks::ImageMeasureHook;

pub use cache::{
    decode_base64, decode_encoded_bytes_scaled, decode_image_uri, decode_image_uri_scaled,
    decode_png, decode_png_scaled, encode_rgb_png, encode_rgba_png, format_encoded_bytes_key,
    image_key_hash, image_key_hash_from_src_hash, image_src_hash, lock_shared_image_cache,
    peek_image_dimensions, peek_png_dimensions, DecodeMode, DecodedImage,
    ImageCache, ImageDecodeError, ImageKeyHash, ImageLookup, ImageSlot, ImageSlotHandle,
    DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_CACHE_ENTRIES,
    IMAGE_HANDLE_FLAG_NATURAL_SIZE, MAX_DECODED_IMAGE_BYTES, MAX_IMAGE_CACHE_SLOTS,
    MAX_IMAGE_DIMENSION,
};
pub use loader::{
    image_decoders, DataUriAssetSource, ImageDecodeParams, ImageDecoder, ImageDecoderChain, PngResourceDecoder,
    RegisteredBytesAssetSource,
};
pub use nativeview_abi::MemoryPressureLevel;
pub use nativeview_media_fit::{
    compute_matrix_sampling_flags, compute_placement, compute_placement_scaled,
    compute_scaled_dimensions, resolve_sampling_mode, unclipped_image_dest_rect, ImageFit,
    ImagePlacement, ImageSampling, ResolvedSampling,
};
pub use policy::{
    bucket_bit_index, bucket_from_bit_index, clamp_decode_bucket_to_budget,
    clamp_resize_multiplier, compute_decode_bucket, compute_decode_bucket_scaled,
    quantize_decode_bucket, DEFAULT_DISK_CACHE_MAX_BYTES, DEFAULT_DISK_CACHE_MAX_ENTRIES,
    FAILED_DECODE_RETRY_MS, HTTP_CONNECT_TIMEOUT_MS, HTTP_READ_TIMEOUT_MS, IMAGE_CACHE_POLICY,
    IMAGE_DECODE_BUCKETS, MAX_HTTP_REDIRECTS, MAX_PENDING_DECODE_JOBS, MAX_RESIZE_MULTIPLIER_X100,
    MIN_RESIZE_MULTIPLIER_X100, SMALL_ICON_NATURAL_THRESHOLD_PX, SYNC_INLINE_DECODE_MAX_BYTES,
};
pub use table::{read_image_src, Image, ImageValue, ImageSrc, ImageSrcView, MAX_IMAGE_BYTES};
