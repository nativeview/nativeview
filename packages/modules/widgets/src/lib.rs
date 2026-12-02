//! Pure-spec, Dioxus-free core crate for NVE cross-platform widgets (`packages/modules/widgets`).
//!
//! Exposes:
//! - [`spec`]: App-side Direct-FFI `WidgetsHost` (`interface_id = 0x001A`) + Live Activity
//!   `MAX_LIVE_ACTIVITY_STATE_BYTES = 2400` enforcement.
//! - [`tables`]: `WidgetStyle` (`nve.widget.style`, 1 word), `WidgetAction` (`nve.widget.action`,
//!   8 words), and canonical length-prefixed `WidgetActionPayload` (`FlatResource`).
//! - [`producer`]: Framework-agnostic `WidgetProducer` (`Send + Sync`) and thread-confined
//!   `WidgetBatchSession`.
//! - [`publisher`]: Zero-Taffy exhaustive `WidgetScenePublisher` publishing standard
//!   `NveSceneView` frames with non-destructive `nve.toggle` pruning and budget enforcement.
//! - [`domain`], [`router`], [`store`]: `WidgetDomain`, sorted-slice `WidgetActionRouter`, and
//!   crash-safe monotonic HLC outbox persistence.
//! - [`ffi`]: 10 stateless provider & scoped `NveWidgetBatch` `extern "C"` functions matching
//!   `include/nve_widgets_scene.h`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub use nve_codec as codec;
pub use nve_rpc as rpc;
pub use nve_widgets_macros::{widget_action, widget_rpc};

pub mod domain;
pub mod ffi;
pub mod producer;
pub mod publisher;
pub mod router;
pub mod spec;
pub mod store;
pub mod tables;

pub use domain::{
    action_id, rpc_schema_hash, IntoRpcIntent, RpcWidgetIntent, WidgetActionBinding,
    WidgetActionCall, WidgetActionDescriptor, WidgetActionSpec, WidgetDomain, WidgetRpcCall,
    WidgetRpcDescriptor, WidgetToggleActionCall, WidgetToggleRpcCall,
};
pub use ffi::{
    nve_widget_batch_begin, nve_widget_batch_end, nve_widget_batch_render,
    nve_widget_batch_resource_payload, nve_widget_complete_http_action,
    nve_widget_configure_container, nve_widget_dispatch_action, nve_widget_free_buffer,
    nve_widget_get_timeline, nve_widget_list_config_options, NveWidgetBatch, WidgetRuntime,
};
pub use producer::{
    BudgetKind, WidgetBatchSession, WidgetConfigOption, WidgetEntryInput, WidgetError,
    WidgetFamily, WidgetProducer, WidgetReloadPolicy, WidgetTimelineEntry, WidgetTimelineMeta,
};
pub use publisher::{
    fallback_system_color_for_node, match_stock_light_theme_rgba, WidgetScenePublisher,
    MAX_SVG_OP_BYTES, MAX_WIDGET_DEPTH, MAX_WIDGET_NODES, SVG_PICTURE_RESOURCE_KIND,
    TOGGLE_TABLE_KEY,
};
pub use router::{
    DispatchError, HttpActionCompletion, HttpCompletionErrorKind, WidgetActionRequest,
    WidgetActionResult, WidgetActionRouter, WidgetActionRouterBuilder,
};
/// Maximum raw Live Activity domain state payload in bytes (`2,400 B`).
///
/// Base64 expands `2,400 B` by 4/3x to `3,200 B`, leaving ~896 B for APNs `aps`/`attributes`/
/// `alert` JSON inside Apple's hard `4,096 B` remote-update payload limit.
pub const MAX_LIVE_ACTIVITY_STATE_BYTES: usize = 2_400;

/// Validates that a Live Activity state payload fits within [`MAX_LIVE_ACTIVITY_STATE_BYTES`].
#[inline]
pub const fn validate_live_activity_state_bytes(
    state_bytes: &[u8],
) -> Result<(), nve_abi::NveModStatus> {
    if state_bytes.len() > MAX_LIVE_ACTIVITY_STATE_BYTES {
        Err(nve_abi::NveModStatus::InvalidArg)
    } else {
        Ok(())
    }
}

pub use spec::{
    ActiveWidgetInfo, DirectWidgetsHostClient, LiveActivityDismissalPolicy,
    LiveActivityEndRequest, LiveActivityStartRequest, LiveActivityUpdateRequest,
    NveModWidgetsHostHostOps, NVE_MOD_WIDGETS_HOST_SCHEMA_HASH, NVE_MOD_WIDGETS_HOST_SERVICE_ID,
};
pub use store::{
    current_wall_ns, decode_op_envelope, encode_op_envelope, next_writer_nonce,
    FoldedWidgetState, OpId, OutboxError, OutboxOpEnvelope, OutboxOpKind, ScannedOutboxOp,
    WidgetOutboxStore, WidgetStateSnapshot, DEFAULT_PENDING_OP_TTL_NS, IOS_F_SETPROTECTIONCLASS,
    IOS_PROTECTION_CLASS_C, MAX_APPLIED_OP_IDS, MAX_OP_BYTES, MAX_PENDING_OPS,
    OUTBOX_OP_HEADER_SIZE, OUTBOX_OP_MAGIC, WIDGET_OP_EXTENSION, WIDGET_OUTBOX_DIRNAME,
    WIDGET_STATE_FILENAME, WIDGET_STATE_SCHEMA_VERSION,
};
pub use tables::{
    register_widget_tables, ImageAccentMode, WidgetAction, WidgetActionCodec, WidgetActionPayload,
    WidgetActionRow, WidgetStyle, WidgetStyleRow, MAX_ACTION_PAYLOAD_BYTES,
    WIDGET_ACTION_CODEC_NVE_CODEC, WIDGET_ACTION_CODEC_RPC_CBOR, WIDGET_ACTION_OPENS_APP,
    WIDGET_ACTION_TAKES_TOGGLE_BOOL, WIDGET_STYLE_ACCENTABLE,
    WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, WIDGET_STYLE_PRIVACY_SENSITIVE,
};
