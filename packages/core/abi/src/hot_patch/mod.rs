//! Single-source binary v2 `NV_HOT_PATCH` 2-tier hot-reload & DevTools wire protocol.
//!
//! Declared once via [`nativeview_codec::define_wire_protocol!`]: the Rust [`HotPatchMsg`] enum,
//! framing constants, binary codec (`to_bytes` / `from_bytes`), and [`HOT_PATCH_PROTOCOL_DESC`]
//! descriptor are emitted from the exact same definition. `nativeview-codegen` consumes
//! [`HOT_PATCH_PROTOCOL_DESC`] to generate `packages/core/host-cxx/include/nv/generated/nv_hot_patch.generated.hpp`
//! and golden cross-language wire vectors, so C++ and Rust can never drift.

use std::fmt;

use nativeview_codec::CodecError;

#[cfg(test)]
mod tests;

/// Error returned when decoding a binary `NV_HOT_PATCH` [`HotPatchMsg`] frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotPatchDecodeError {
    /// Input ended before a complete frame could be read.
    Truncated,
    /// Leading magic bytes did not match [`HOT_PATCH_WIRE_MAGIC`].
    InvalidMagic,
    /// Protocol version byte did not match [`HOT_PATCH_VERSION`].
    UnsupportedVersion(u8),
    /// Unknown message variant discriminant byte.
    UnknownVariant(u8),
    /// Boolean tag byte was neither `0` nor `1`.
    InvalidBool(u8),
    /// A string field contained invalid UTF-8.
    InvalidUtf8,
    /// A vector or byte/string length exceeded the safety bound.
    LimitExceeded,
    /// Unconsumed trailing bytes remained after decoding the message.
    TrailingBytes(usize),
}

impl From<CodecError> for HotPatchDecodeError {
    #[inline]
    fn from(err: CodecError) -> Self {
        match err {
            CodecError::Truncated { .. } => Self::Truncated,
            CodecError::BadMagic => Self::InvalidMagic,
            CodecError::BadVersion(v) => Self::UnsupportedVersion(v as u8),
            CodecError::BadEnum { raw, .. } => Self::UnknownVariant(raw as u8),
            CodecError::BadBool(b) => Self::InvalidBool(b),
            CodecError::InvalidUtf8 => Self::InvalidUtf8,
            CodecError::LenOverflow { .. } => Self::LimitExceeded,
            CodecError::TrailingBytes(n) => Self::TrailingBytes(n),
            CodecError::NonZeroReserved(_) => Self::InvalidMagic,
            CodecError::DepthExceeded { .. } => Self::LimitExceeded,
        }
    }
}

impl fmt::Display for HotPatchDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("truncated NV_HOT_PATCH buffer"),
            Self::InvalidMagic => f.write_str("invalid NV_HOT_PATCH magic"),
            Self::UnsupportedVersion(v) => write!(
                f,
                "unsupported hot-patch wire version {v} (expected {HOT_PATCH_VERSION})"
            ),
            Self::UnknownVariant(v) => write!(f, "unknown NV_HOT_PATCH variant tag {v}"),
            Self::InvalidBool(v) => write!(f, "invalid NV_HOT_PATCH boolean tag {v}"),
            Self::InvalidUtf8 => f.write_str("invalid UTF-8 in NV_HOT_PATCH string"),
            Self::LimitExceeded => f.write_str("NV_HOT_PATCH collection limit exceeded"),
            Self::TrailingBytes(n) => write!(f, "trailing {n} byte(s) in NV_HOT_PATCH buffer"),
        }
    }
}

impl std::error::Error for HotPatchDecodeError {}

nativeview_codec::define_wire_protocol! {
    /// Unified 2-tier hot-reload protocol broadcast by `nv dev` over WebSocket (binary v2
    /// frames, see [`HotPatchMsg::to_bytes`]) to Desktop Skia, iOS Simulator/Device, Android
    /// Emulator/Device, native C++ shells, and Web clients, and handed to apps through
    /// `NvDevApi::apply_hot_patch`. There is no JSON form and no CSS attribute string payload.
    pub enum HotPatchMsg {
        stem: "HotPatch",
        desc: HOT_PATCH_PROTOCOL_DESC,
        magic_const: HOT_PATCH_WIRE_MAGIC = *b"NV_HOT_PATCH\0\0\0\0",
        version_const: HOT_PATCH_VERSION = 2,
        variants: {
            /// Tier 1 (<10ms, zero recompile, works on physical iOS devices & browsers):
            /// Applies a binary `nativeview_store::RowPatch` and/or targeted text update directly onto
            /// matching `NodeStore` nodes identified by `(template_key, node_path)` or `target_test_id`.
            1 => TemplatePatch {
                /// Monotonic hot-reload generation counter.
                generation: u64,
                /// Collision-free `xxh64` template identity (`view!` `AnchorKey`); `0` if unkeyed.
                template_key: u64,
                /// Structural child-index path inside the template tree (from template root).
                node_path: Vec<u16>,
                /// Optional `test_id` / `data-testid` / `testID` fallback targeting a specific element.
                target_test_id: Option<String>,
                /// Flat `u32` words encoded by `nativeview_store::RowPatch::write_words` (validated via
                /// `RowPatchView::from_words` and applied directly via `Transaction::apply_row_patch`).
                row_patch_words: Vec<u32>,
                /// Positional `(text_index, new_text)` updates.
                text_updates: Vec<(u32, String)>,
                /// Exact `(old_text, new_text)` static text replacements scoped to the target.
                text_replacements: Vec<(String, String)>,
            },
            /// Tier 2 (150-400ms, desktop + iOS Simulator + Android):
            /// Instructs the host shell to hot-swap the compiled Rust app cdylib while preserving state.
            2 => DylibReload {
                /// Monotonic hot-reload generation counter.
                generation: u64,
                /// Filesystem path to the newly compiled `cdylib`.
                dylib_path: String,
                /// Compiler build duration in milliseconds.
                build_ms: u64,
            },
            /// Heartbeat / diagnostic banner sent to the live on-screen HUD.
            3 => DevStatus {
                /// Human-readable status text for the dev overlay.
                message: String,
                /// Measured patch or build latency in milliseconds.
                latency_ms: u64,
            },
            /// Client -> daemon acknowledgement emitted after a `TemplatePatch` or `DylibReload`
            /// has been applied (and presented, when a visible surface exists) or failed.
            4 => ReloadAck {
                /// Generation counter of the acknowledged patch or reload.
                generation: u64,
                /// Whether handling succeeded without error.
                ok: bool,
                /// Whether a visual or state change was actually applied.
                applied: bool,
                /// End-to-end client apply duration in milliseconds.
                applied_ms: u64,
                /// Optional diagnostic detail or error message.
                detail: String,
            },
            /// Client -> daemon greeting sent immediately on WebSocket open (including after a Web
            /// Tier-2 `location.reload()`) so `nv dev` knows the host type and booted bundle hash.
            5 => ClientHello {
                /// Host platform or client identifier (e.g. `"desktop"`, `"web"`, `"ios"`).
                client_kind: String,
                /// Content hash of the currently loaded bundle.
                bundle_hash: String,
                /// Generation number active after the most recent reload (`0` on cold boot).
                reloaded_generation: u64,
            },
            /// Multiplexed DevTools request frame routed from `nv dev` / detached DevTools to a live host.
            6 => DebugRequest {
                /// Correlation identifier echoed in the matching [`Self::DebugResponse`].
                req_id: u64,
                /// Binary `NV_DEVTOOLS` encoded request payload.
                payload: Vec<u8>,
            },
            /// Multiplexed DevTools response frame returned by a live host to `nv dev` / detached DevTools.
            7 => DebugResponse {
                /// Correlation identifier matching the originating [`Self::DebugRequest`].
                req_id: u64,
                /// Binary `NV_DEVTOOLS` encoded response payload.
                payload: Vec<u8>,
            },
        }
    }
}

impl HotPatchMsg {
    /// Decodes a compact binary v2 hot-patch frame.
    #[inline]
    pub fn from_bytes(raw: &[u8]) -> Result<Self, HotPatchDecodeError> {
        Self::decode_raw(raw).map_err(HotPatchDecodeError::from)
    }
}
