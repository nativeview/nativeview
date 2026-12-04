//! Minimal binary `NV_IFACE_HOST = 5` host-service transport, FFI client, binary codec,
//! and composable handler registry (`nativeview-host-services`).
//!
//! This crate intentionally has **zero** dependencies on any `packages/modules/*` capability
//! crate. Each standalone capability module implements [`HostServiceHandler`] for its own
//! `service_id` and registers cleanly onto [`HostServiceRegistry`] or [`MemoryHostServices`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod bridge;
pub mod codec;
pub mod completion;
pub mod error;
pub mod events;
pub mod ffi_client;
pub mod memory;
pub mod provider;
pub mod reentrant_slab;
pub mod registry;
pub mod request_table;
pub mod response_buf;
pub mod slots;

pub use bridge::{dispatch_ffi_channel_publish, dispatch_ffi_invoke, HostCallbackBridge};
pub use codec::{MAX_PAYLOAD_BYTES, MAX_SEQ_ITEMS};
pub use completion::{CompletionSink, HandlerReply, DEFAULT_COMPLETION_QUEUE_CAP};
pub use error::ServiceError;
pub use nativeview_codec::{ByteReader, ByteWriter, CodecError, NvCodec, NvDecode, NvEncode};
pub use events::{
    TypedAsyncTable, TypedEventBus, TypedEventSubscription, TypedHostEvent,
    DEFAULT_TYPED_EVENT_QUEUE_CAP,
};
pub use ffi_client::{
    BatchIngestStats, FfiHostServices, RequestTable, FFI_MAX_RESPONSE_BYTES, FFI_STACK_BUF_SIZE,
};
pub use memory::MemoryHostServices;
pub use provider::{
    next_host_request_id, pack_typed, resolve_typed, HostChannelEvent, HostChannelId, HostEvent,
    HostEventId, HostPushEvent, HostServiceHandler, HostServiceProvider, InvokeResult,
    PermissionStatus, ResponseBuf,
};
pub use reentrant_slab::ReentrantSlotSlab;
pub use registry::HostServiceRegistry;
pub use slots::{
    ServiceHandle, ServiceSlot, ServiceSlotId, ServiceSlots, ServiceSlotsBuilder,
    MAX_SERVICE_SLOTS, SLOT_APP_SCENE, SLOT_CAMERA, SLOT_CLIPBOARD, SLOT_DESKTOP_MENU,
    SLOT_FILESYSTEM, SLOT_HAPTICS, SLOT_LINKING, SLOT_NOTIFICATIONS, SLOT_SECURE_STORE,
    SLOT_SYSTEM_ENV, SLOT_USER_BASE, SLOT_VIDEO, SLOT_WEBVIEW,
};
