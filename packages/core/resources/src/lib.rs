//! Zero-copy external-frame lease/hub primitives ([`external_frame`]), unified OS memory-pressure
//! hub ([`memory_pressure`]), pluggable [`AssetSource`] / [`ResourceDecoder`] seams ([`asset`],
//! [`decoder`]), generalized async resource pipeline ([`pipeline`]), and [`next_nonzero_u64`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod asset;
mod chain;
pub mod decoder;
pub mod external_frame;
pub mod font;
pub mod memory_pressure;
pub mod pipeline;

#[cfg(not(target_arch = "wasm32"))]
pub use asset::{read_bounded_file, read_contained_file, FileAssetSource};
pub use asset::{
    decode_relative_asset_path, is_uri_ascii_space, is_windows_device_name, percent_decode_path,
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
