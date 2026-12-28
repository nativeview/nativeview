//! Cross-platform home-screen widgets, lock-screen accessories, and Live Activities core for
//! Native View Engine. Define a [`WidgetDomain`] and interactive `#[widget_action]` /
//! `#[widget_rpc]` handlers once in Rust, share state lock-free between your main app and
//! widget extensions through [`WidgetOutboxStore`], and publish budget-checked widget scenes via
//! [`WidgetProducer`] and [`WidgetScenePublisher`].
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_codec::NvCodec;
//! use nativeview_widgets::{
//!     widget_action, WidgetActionBinding, WidgetActionRequest, WidgetActionRouter, WidgetDomain,
//!     WidgetOutboxStore,
//! };
//!
//! #[derive(Debug, Clone, Default, PartialEq, Eq, NvCodec)]
//! struct CounterDomain {
//!     count: u32,
//! }
//!
//! #[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
//! enum CounterOp {
//!     Add(u32),
//! }
//!
//! impl WidgetDomain for CounterDomain {
//!     type Op = CounterOp;
//!     fn apply(&mut self, op: &Self::Op) {
//!         match op {
//!             CounterOp::Add(n) => self.count += n,
//!         }
//!     }
//! }
//!
//! #[widget_action(name = "crate_doc.v1.add", reload = "counter")]
//! fn add(n: u32) -> CounterOp {
//!     CounterOp::Add(n)
//! }
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let dir = std::env::temp_dir().join(format!("nv-widgets-libdoc-{}", std::process::id()));
//!     let _ = std::fs::remove_dir_all(&dir);
//!     let router = WidgetActionRouter::builder()
//!         .action::<CounterDomain>(add::descriptor())
//!         .build()?;
//!     let call = add(2);
//!     let spec = call.spec();
//!     router.dispatch(
//!         &dir,
//!         &WidgetActionRequest {
//!             action_id: spec.action_id,
//!             schema_hash: spec.schema_hash,
//!             payload: call.payload_bytes().to_vec(),
//!             toggle_value: None,
//!             now_ns: 1_700_000_000_000_000_000,
//!         },
//!     )?;
//!     let folded = WidgetOutboxStore::new(&dir).fold_state::<CounterDomain>(1_700_000_000_000_000_000)?;
//!     assert_eq!(folded.domain.count, 2);
//!     let _ = std::fs::remove_dir_all(&dir);
//!     Ok(())
//! }
//! ```
//!
//! ## Platform Support
//!
//! Supported on iOS (WidgetKit + ActivityKit), macOS (WidgetKit), Android (`AppWidgetProvider` +
//! Android 16+ Live Updates), Windows 11 (MSIX `IWidgetProvider` + Adaptive Cards 1.5), Web
//! preview (`nativeview-widgets-web`), Dart/Flutter (`nativeview_widgets_dart`), and headless
//! `cargo test`.
//!
//! See the guides in `docs/` (`index.mdx`, `domain-and-outbox.mdx`, `actions-and-rpc.mdx`,
//! `producers-and-timelines.mdx`, `live-activities.mdx`, `testing-and-ffi.mdx`) for full recipes.

pub use nativeview_codec as codec;
pub use nativeview_hash as hash;
pub use nativeview_rpc as rpc;
pub use nativeview_widgets_macros::{widget_action, widget_rpc};

pub mod domain;
pub mod ffi;
pub mod frame;
pub mod producer;
pub mod publisher;
pub mod router;
pub mod spec;
pub mod store;
pub mod tables;
#[cfg(feature = "devtools")]
pub mod devtools;
#[cfg(not(target_arch = "wasm32"))]
pub mod worker;

pub use domain::{
    action_id, rpc_schema_hash, IntoRpcIntent, RpcWidgetIntent, WidgetActionBinding,
    WidgetActionCall, WidgetActionDescriptor, WidgetActionId, WidgetActionSpec, WidgetDomain,
    WidgetRpcCall, WidgetRpcDescriptor, WidgetToggleActionCall, WidgetToggleRpcCall,
};
pub use ffi::{
    nv_widget_batch_begin, nv_widget_batch_end, nv_widget_batch_render,
    nv_widget_batch_resource_payload, nv_widget_complete_http_action,
    nv_widget_configure_container, nv_widget_dispatch_action, nv_widget_free_buffer,
    nv_widget_get_timeline, nv_widget_list_config_options, NvWidgetBatch, WidgetRuntime,
};
pub use frame::OwnedWidgetFrame;
pub use producer::{
    BudgetKind, RegisteredWidgetEntry, WidgetBatchSession, WidgetConfigOption,
    WidgetConfigOptionsFn, WidgetEntryInput, WidgetEntryState, WidgetError, WidgetFamily,
    WidgetProducer, WidgetRegistry, WidgetRegistryBuilder, WidgetReloadPolicy,
    WidgetSurfaceInitFn, WidgetTimelineEntry, WidgetTimelineFn, WidgetTimelineMeta,
};
#[cfg(not(target_arch = "wasm32"))]
pub use worker::{WidgetLocalWorker, WidgetWorkerConfig, WidgetWorkerStats};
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

/// Maximum interactive action buttons rendered on one Live Activity / Live Update notification.
pub const MAX_LIVE_ACTIVITY_ACTIONS: usize = 3;

/// Maximum milestone points rendered on one Live Activity progress track.
pub const MAX_LIVE_ACTIVITY_POINTS: usize = 16;

/// Validates that a Live Activity state payload fits within [`MAX_LIVE_ACTIVITY_STATE_BYTES`].
#[inline]
pub const fn validate_live_activity_state_bytes(
    state_bytes: &[u8],
) -> Result<(), nativeview_abi::NvModStatus> {
    if state_bytes.len() > MAX_LIVE_ACTIVITY_STATE_BYTES {
        Err(nativeview_abi::NvModStatus::InvalidArg)
    } else {
        Ok(())
    }
}

pub use spec::{
    ActiveLiveActivityInfo, ActiveWidgetInfo, DirectWidgetsHostClient, LiveActivityAction,
    LiveActivityCapabilities, LiveActivityDismissalPolicy, LiveActivityEndRequest,
    LiveActivityPoint, LiveActivitySegment, LiveActivityStartRequest, LiveActivitySummary,
    LiveActivityTimer, LiveActivityUpdateRequest, NvModWidgetsHostHostOps,
    NV_MOD_WIDGETS_HOST_SCHEMA_HASH, NV_MOD_WIDGETS_HOST_SERVICE_ID,
};

impl LiveActivitySummary {
    /// Creates a minimal [`LiveActivitySummary`] with only `title` populated.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            short_critical_text: None,
            progress: None,
            accent_rgba: None,
            segments: Vec::new(),
            points: Vec::new(),
            styled_by_progress: None,
            tracker_icon_uri: None,
            start_icon_uri: None,
            end_icon_uri: None,
            timer: None,
            url: None,
            actions: Vec::new(),
        }
    }
}
pub use store::{
    current_wall_ns, decode_op_envelope, encode_op_envelope, next_writer_nonce,
    FoldedWidgetState, OpId, OutboxError, OutboxOpEnvelope, OutboxOpKind, ScannedOutboxOp,
    WidgetOutboxStore, WidgetStateSnapshot, DEFAULT_PENDING_OP_TTL_NS, IOS_F_SETPROTECTIONCLASS,
    IOS_PROTECTION_CLASS_C, MAX_APPLIED_OP_IDS, MAX_OP_BYTES, MAX_PENDING_OPS,
    MAX_PENDING_SUFFIX_OPS, OUTBOX_OP_HEADER_SIZE, OUTBOX_OP_MAGIC, WIDGET_OP_EXTENSION,
    WIDGET_OUTBOX_DIRNAME, WIDGET_STATE_FILENAME, WIDGET_STATE_SCHEMA_VERSION,
};
pub use tables::{
    register_widget_tables, ImageAccentMode, WidgetAction, WidgetActionCodec, WidgetActionFlags,
    WidgetActionPayload, WidgetActionRow, WidgetAnimCurve, WidgetAnimDurationMs,
    WidgetContentTransition, WidgetPresenceTransition, WidgetStyle, WidgetStyleFlags,
    WidgetStyleValue, MAX_ACTION_PAYLOAD_BYTES, MAX_WIDGET_ANIM_DURATION_MS,
    WIDGET_ACTION_CODEC_NV_CODEC, WIDGET_ACTION_CODEC_RPC_CBOR, WIDGET_ACTION_OPENS_APP,
    WIDGET_ACTION_TAKES_TOGGLE_BOOL, WIDGET_STYLE_ACCENTABLE,
    WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, WIDGET_STYLE_MONOSPACED_DIGIT,
    WIDGET_STYLE_PRIVACY_SENSITIVE,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    WIDGETS_PLUGIN_ID, WidgetTimelineSnapshot, WidgetsDevToolsState, register_widgets_devtools,
    widgets_devtools_plugin,
};

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/domain-and-outbox.mdx")]
    mod domain_and_outbox {}
    #[doc = include_str!("../docs/actions-and-rpc.mdx")]
    mod actions_and_rpc {}
    #[doc = include_str!("../docs/producers-and-timelines.mdx")]
    mod producers_and_timelines {}
    #[doc = include_str!("../docs/live-activities.mdx")]
    mod live_activities {}
    #[doc = include_str!("../docs/testing-and-ffi.mdx")]
    mod testing_and_ffi {}
}
