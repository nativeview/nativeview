//! Image rendering, decoding, and bounded LRU caching for **Native View Engine**.
//!
//! `nativeview-image` provides the `nv.image` scene table ([`Image`]), the zero-copy
//! `nv.res.image_src` flat resource ([`ImageSrc`] / [`ImageSrcView`]), fit and sampling placement
//! helpers, quantized half-octave decode policy ([`IMAGE_CACHE_POLICY`]), a thread-safe bounded
//! LRU [`ImageCache`] with pure-Rust streaming PNG decoding, pluggable
//! [`nativeview_resources::AssetSource`] / [`nativeview_resources::ResourceDecoder`] chains,
//! off-UI HTTP and atomic disk caching (non-`wasm32`), and the `nv_image_cache_*` C ABI
//! ([`c_api`]).
//!
//! Full app-developer guides live in `packages/modules/image/docs/` (`index.mdx`,
//! `getting-started.mdx`, `decoding-and-caching.mdx`, and `testing-and-platforms.mdx`).
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_image::{
//!     encode_rgba_png, read_image_src, Image, ImageCache, ImageFit, ImageSrc, ImageSrcView,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let rgba = [34u8, 102, 238, 255].repeat(4);
//!     let png = encode_rgba_png(2, 2, &rgba)?;
//!
//!     let cache = ImageCache::new(32, 8 * 1024 * 1024);
//!     let key = cache.register_png_bytes(&png)?;
//!     let decoded = cache.get(&key).expect("cached image");
//!     assert_eq!((decoded.width(), decoded.height()), (2, 2));
//!
//!     let mut store = NodeStore::new();
//!     let mut changes = ChangeSet::default();
//!     let node = {
//!         let mut tx = store.tx();
//!         let n = tx.create();
//!         tx.set_children(NodeId::ROOT, &[n]);
//!         let src = ImageSrc::from("asset://images/hero.png");
//!         tx.edit::<Image>(n)
//!             .src(Some(&src))
//!             .alt("Hero banner")
//!             .fit(ImageFit::Contain)
//!             .intrinsic_width(Some(128))
//!             .intrinsic_height(Some(128));
//!         tx.commit_into(&mut changes);
//!         n
//!     };
//!
//!     let row = store.try_row::<Image>(node).expect("image row");
//!     assert_eq!(
//!         read_image_src(&store, row.src()),
//!         Some(ImageSrcView::Url("asset://images/hero.png")),
//!     );
//!     Ok(())
//! }
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `https` | No | Enables synchronous `rustls` TLS for `https://` in [`StdHttpTransport`] (non-`wasm32`). |
//! | `layout` | No | Enables `layout_hooks::ImageMeasureHook` for intrinsic replaced-element sizing in `nativeview-layout`. |
//! | `c-api` | No | Exports `#[unsafe(no_mangle)]` `nv_image_cache_*` C ABI symbols in [`c_api`] for native C++/Swift/Java/Dart hosts. Leave disabled in app dylibs. |
//!
//! ## Platform Summary
//!
//! - **Web (`nativeview-image-web`)**: Void `<img>` with sanitized `src`, `alt`, CSS `object-fit`, and `image-rendering: pixelated`; browser decodes (`disk_cache`/`http_source` excluded on `wasm32`).
//! - **Skia (`nativeview-image-skia`)**: Pure-Rust PNG + `skia_safe::Codec` (JPEG, WebP, GIF, BMP, ICO) with per-presenter `SlabLru` `SkImage` cache.
//! - **Apple / SwiftUI (`nv::image_apple`, `NativeViewImageSwiftUI`)**: ImageIO `CGImageSource`, CoreGraphics, `NSURLSession` + `NSURLCache`.
//! - **Android / Compose (`io.github.nativeview.modules.image`)**: `ImageDecoder` / `BitmapFactory`, `HttpURLConnection`, `NvDiskImageCache`.
//! - **Windows / GTK4 / Qt / Flutter**: Native WIC/Direct2D, `GdkTexture`/`GtkPicture`, `QImage`/`QPainter`, and `dart:ui` codecs (`asset://`, `data:`, local `file://`, inline bytes).
//! - **Headless / Tests**: [`ImageCache`] in [`DecodeMode::Sync`] with pure-Rust PNG and `data:image/rgba` decoding.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Inbound `nv_image_cache_*` C ABI exposing the shared LRU image cache policy to native hosts.
pub mod c_api;
/// Thread-safe bounded LRU [`ImageCache`], streaming PNG codec, and `data:`/`file://` loaders.
pub mod cache;
/// Cross-platform visual capture primitives ([`ViewportSnapshot`], [`SubtreeCapture`], [`CaptureBackend`]).
pub mod capture;
/// Opt-in runtime `nv.image` DevTools plugin and cache/decode telemetry recorder (`devtools` feature).
#[cfg(feature = "devtools")]
pub mod devtools;
/// Bounded, atomic, off-UI disk cache for encoded image bytes (`DiskImageCache`, `CachingAssetSource`).
#[cfg(not(target_arch = "wasm32"))]
pub mod disk_cache;
/// Dominant-color extraction and WCAG AA contrast-safe cover wash palettes (`CoverWashPalette`).
pub mod dominant_color;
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
/// Client raster operations: crop, circular mask, resize, EXIF (`1..=8`), and bounded PNG/JPEG/WebP encoding.
pub mod raster;
/// Responsive `srcset` / `sizes`, AVIF/WebP negotiation, and progressive reveal flags.
pub mod responsive;
/// `nv.image` sparse word table and `nv.res.image_src` zero-copy flat resource.
pub mod table;

#[cfg(feature = "devtools")]
pub use devtools::{
    image_devtools_plugin, inspect_image_node, inspect_image_nodes, ImageDevToolsPlugin,
    ImageDevToolsRecorder, ImageLoadFailure, ImageNodeInfo, ImageTelemetrySnapshot,
    IMAGE_FAILURE_LOG_CAPACITY, IMAGE_PLUGIN_ID,
};
#[cfg(not(target_arch = "wasm32"))]
pub use disk_cache::{CachingAssetSource, DiskImageCache, DiskImageCacheStats};
pub use drag::{register_image_drag_contributor, ImageDragContributor};
#[cfg(not(target_arch = "wasm32"))]
pub use http_source::{HttpImageAssetSource, HttpImageTransport, SsrfPolicy, StdHttpTransport};
#[cfg(feature = "layout")]
pub use layout_hooks::ImageMeasureHook;

pub use cache::{
    decode_base64, decode_encoded_bytes_scaled, decode_image_uri, decode_image_uri_scaled,
    decode_png, decode_png_scaled, encode_rgb_png, encode_rgba_png, format_encoded_bytes_key,
    image_key_hash, image_key_hash_from_src_hash, image_src_hash, lock_shared_image_cache,
    peek_image_dimensions, peek_png_dimensions, sniff_image_mime, DecodeMode, DecodedImage,
    ImageCache, ImageDecodeError, ImageKeyHash, ImageLookup, ImageSlot, ImageSlotHandle,
    InlineImageBytes, DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_CACHE_ENTRIES,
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
    compute_scaled_dimensions, resolve_sampling_mode, Framing, ImageFit, ImagePlacement,
    ImageSampling, ObjectPosition, ResolvedSampling, ViewBox,
};
pub use policy::{
    bucket_bit_index, bucket_from_bit_index, clamp_decode_bucket_to_budget,
    clamp_resize_multiplier, compute_decode_bucket, compute_decode_bucket_scaled,
    quantize_decode_bucket, DEFAULT_DISK_CACHE_MAX_BYTES, DEFAULT_DISK_CACHE_MAX_ENTRIES,
    FAILED_DECODE_RETRY_MS, HTTP_CONNECT_TIMEOUT_MS, HTTP_READ_TIMEOUT_MS, IMAGE_CACHE_POLICY,
    IMAGE_DECODE_BUCKETS, MAX_HTTP_REDIRECTS, MAX_PENDING_DECODE_JOBS, MAX_RESIZE_MULTIPLIER_X100,
    MIN_RESIZE_MULTIPLIER_X100, SMALL_ICON_NATURAL_THRESHOLD_PX, SYNC_INLINE_DECODE_MAX_BYTES,
};
pub use responsive::{
    evaluate_sizes, format_srcset, is_safe_image_uri, parse_srcset,
    resolve_validated_image_source, sanitize_srcset_with, select_responsive_candidate,
    validate_placeholder_uri, validate_sizes, ImageCandidate, ImageDescriptor, ImageFlags,
    ImageFormat, ImageRevealPhase, ImageRevealState, ParsedSrcsetCandidate, PreparedSrcset,
    SrcsetError, MAX_IMAGE_SIZES_BYTES, MAX_IMAGE_SRCSET_BYTES,
};
pub use table::{
    read_image_src, read_image_src_shared, Image, ImageSrc, ImageSrcView, ImageValue,
    MAX_IMAGE_BYTES,
};
pub use capture::{
    encode_captured_rgba, CaptureBackend, CaptureError, CaptureOptions, CaptureResult,
    CaptureTarget, SubtreeCapture, ViewportSnapshot,
};
pub use dominant_color::{
    cover_wash_from_color, extract_cover_wash_from_image, extract_cover_wash_palette,
    extract_dominant_color, extract_dominant_color_from_image, try_extract_dominant_color,
    CoverWashPalette, PixelFormat, PolarityWash, ALPHA_THRESHOLD, DEFAULT_NEUTRAL_DOMINANT,
    WCAG_AA_MIN_CONTRAST,
};
pub use raster::{
    apply_exif_orientation, crop_image, encode_image_bounded, encode_rgba, encode_rgba_jpeg,
    encode_rgba_webp, fit_within, parse_exif_orientation, parse_tiff_orientation,
    process_decoded_image, process_image_pipeline, register_image_encoder, resize_image, CropRect,
    EncodedImage, ExifOrientation, ImageEncodeFormat, ImageEncodeOptions, ImageEncoder,
    ImagePipelineOptions, ImageRasterError, NormalizedCrop, ResizeFilter,
};

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;
    #[doc = include_str!("../docs/decoding-and-caching.mdx")]
    pub struct DecodingAndCachingMdx;
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    pub struct TestingAndPlatformsMdx;
}
