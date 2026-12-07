//! Standalone NV image capability module: `nv.image` table, `nv.res.image_src` flat resource,
//! `IMAGE_CACHE_POLICY`, pure-Rust bounded LRU image cache + PNG/data-URI decoders, pluggable
//! [`nativeview_resources::ResourceDecoder`] / [`nativeview_resources::AssetSource`] chains, and
//! `nv_image_cache_*` C ABI.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod c_api;
pub mod cache;
pub mod drag;
#[cfg(feature = "layout")]
pub mod layout_hooks;
pub mod loader;
pub mod policy;
pub mod table;

pub use drag::{register_image_drag_contributor, ImageDragContributor};
#[cfg(feature = "layout")]
pub use layout_hooks::{ImageHitTestHook, ImageMeasureHook};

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
    bucket_bit_index, bucket_from_bit_index, clamp_decode_bucket_to_budget, compute_decode_bucket,
    quantize_decode_bucket, FAILED_DECODE_RETRY_MS, IMAGE_CACHE_POLICY, IMAGE_DECODE_BUCKETS,
    MAX_PENDING_DECODE_JOBS, SMALL_ICON_NATURAL_THRESHOLD_PX, SYNC_INLINE_DECODE_MAX_BYTES,
};
pub use table::{read_image_src, Image, ImageValue, ImageSrc, ImageSrcView, MAX_IMAGE_BYTES};
