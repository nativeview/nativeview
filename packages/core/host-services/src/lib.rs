//! Binary `NV_IFACE_HOST = 5` host-service transport, FFI client, binary codec, lock-free
//! [`ServiceSlots`], and composable [`HostServiceRegistry`].
//!
//! `nativeview-host-services` decouples Native View Engine's core runtime from every platform
//! capability module (`packages/modules/*`). Each capability implements [`HostServiceHandler`] for
//! its own service ID and registers onto [`HostServiceRegistry`], [`MemoryHostServices`], or a
//! lock-free [`ServiceSlots`] snapshot without introducing core-to-module dependencies. Most
//! applications access these APIs through the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate (`nativeview::host_services`).
//!
//! ![Native View Engine Platform Host Services](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Register a custom [`HostServiceHandler`] on [`HostServiceRegistry`] and dispatch binary calls
//! synchronously (or asynchronously via [`CompletionSink`]):
//!
//! ```rust
//! use nativeview_host_services::{
//!     CompletionSink, HandlerReply, HostServiceHandler, HostServiceProvider,
//!     HostServiceRegistry, InvokeResult, ServiceError,
//! };
//!
//! struct EchoHandler;
//!
//! impl HostServiceHandler for EchoHandler {
//!     fn service_id(&self) -> u32 {
//!         100
//!     }
//!
//!     fn handle(
//!         &self,
//!         _method_id: u32,
//!         _request_id: u64,
//!         request: &[u8],
//!         _done: &CompletionSink,
//!     ) -> Result<HandlerReply, ServiceError> {
//!         Ok(HandlerReply::ready(request.to_vec()))
//!     }
//! }
//!
//! let registry = HostServiceRegistry::new().with_handler(EchoHandler);
//! let reply = registry.invoke_raw(100, 1, b"ping").expect("invoke");
//! match reply {
//!     InvokeResult::Ready(buf) => assert_eq!(buf.as_slice(), b"ping"),
//!     InvokeResult::Pending { .. } => unreachable!(),
//! }
//! ```
//!
//! Or publish lock-free in-process typed services with [`ServiceSlots`]:
//!
//! ```rust
//! use std::sync::Arc;
//! use nativeview_host_services::{ServiceSlot, ServiceSlotId, ServiceSlots, SLOT_USER_BASE};
//!
//! struct Greeter(&'static str);
//! impl ServiceSlot for Greeter {
//!     const SLOT: ServiceSlotId = ServiceSlotId::from_const::<SLOT_USER_BASE>();
//! }
//!
//! let slots = ServiceSlots::builder().set_value(Greeter("hello")).build();
//! assert_eq!(slots.get::<Greeter>().map(|g| g.0), Some("hello"));
//! ```
//!
//! ## Key Types & Modules
//!
//! - [`HostServiceRegistry`] & [`MemoryHostServices`] — composable handler dispatch and deterministic in-memory test harness.
//! - [`HostServiceProvider`] & [`HostServiceHandler`] — transport-agnostic sync/async capability traits.
//! - [`FfiHostServices`] & [`HostCallbackBridge`] — C ABI `NV_IFACE_HOST = 5` client and host callback vtable bridge.
//! - [`CompletionSink`] & [`HandlerReply`] — bounded async completion queue and `NvHostEventBatch` drainage.
//! - [`ServiceSlots`], [`ServiceSlotsBuilder`], & [`ServiceHandle`] — lock-free typed in-process service container.
//! - [`TypedEventBus`] & [`TypedAsyncTable`] — zero-serialization in-process typed events and completions.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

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
pub use completion::{
    CompletionSink, DirectBorrowedCompleteFn, DirectCompleteFn, HandlerReply,
    DEFAULT_COMPLETION_QUEUE_CAP,
};
pub use error::ServiceError;
pub use nativeview_codec::{ByteReader, ByteWriter, CodecError, NvCodec, NvDecode, NvEncode};
pub use events::{
    TypedAsyncTable, TypedEventBus, TypedEventSubscription, TypedHostEvent,
    DEFAULT_TYPED_EVENT_QUEUE_CAP,
};
pub use ffi_client::{
    BatchIngestStats, FfiHostServices, RequestTable, SyncPushHandler, FFI_MAX_RESPONSE_BYTES,
    FFI_STACK_BUF_SIZE,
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
    MAX_SERVICE_SLOTS, SLOT_AI, SLOT_APP_SCENE, SLOT_CAMERA, SLOT_CLIPBOARD, SLOT_DESKTOP_MENU,
    SLOT_FILESYSTEM, SLOT_HAPTICS, SLOT_LINKING, SLOT_MEDIA_PICKER, SLOT_NOTIFICATIONS,
    SLOT_SECURE_STORE, SLOT_SHARE, SLOT_SPLASH, SLOT_SYSTEM_ENV, SLOT_USER_BASE, SLOT_VIDEO,
    SLOT_WEBVIEW,
    SLOT_WEB_AUTH,
};
