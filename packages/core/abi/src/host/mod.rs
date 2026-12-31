//! Binary host-capability C ABI (`NV_IFACE_HOST = 5`), reserved service IDs,
//! `NvHostStatus`, `NvHostCallbacks`, and `NvHostApi`.

use std::ffi::c_void;
use std::fmt;

use nativeview_abi_macros::{NvAbi, ReprEnum};
use nativeview_codec::NvCodec;

use crate::ffi::{NvAppHandle, NvBufferSlice};
use crate::table::TableKey;
use crate::{InterfaceId, Key64};

/// Typed host capability service identifier (`SERVICE_CHANNEL`, `SERVICE_WINDOW`, or direct spec `interface_id`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvHostServiceId")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct HostServiceId(pub u32);

impl HostServiceId {
    /// Returns the raw `u32` host service identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl fmt::Display for HostServiceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Typed asynchronous host capability request identifier (`NV_HOST_PENDING` correlation handle).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvHostRequestId")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct HostRequestId(pub u64);

impl HostRequestId {
    /// Returns the raw `u64` request correlation identifier.
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for HostRequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub mod batch;
pub mod owned_buf;
#[cfg(test)]
mod tests;

pub(crate) use owned_buf::OWNED_BUF_ABI_CALLBACKS;
pub use owned_buf::{NvBufReleaseFn, NvOwnedBuf, NvSharedBytes, OwnedBufGuard};
pub mod window_state;

pub use window_state::{LatchIntercept, WindowStateLatch};

pub use batch::{
    align8_payload_len, encode_single_push_into, host_batch_padded_record_len,
    single_record_batch_len, NvHostBatchError, NvHostEventBatchBuilder, NvHostEventBatchHeader,
    NvHostEventBatchIter, NvHostEventBatchRef, NvHostEventKind, NvHostEventRecord,
    NvHostEventRecordHeader, NV_HOST_BATCH_ALIGN, NV_HOST_BATCH_HEADER_LEN,
    NV_HOST_BATCH_MAGIC, NV_HOST_BATCH_MAX_BYTES, NV_HOST_BATCH_MAX_PAYLOAD,
    NV_HOST_BATCH_VERSION, NV_HOST_RECORD_FLAG_RETAIN, NV_HOST_RECORD_HEADER_LEN,
};

/// Modular interface ID for the optional host-capability & channel-bus interface (`const NvHostApi*`).
pub const NV_IFACE_HOST: InterfaceId = InterfaceId(5);

nativeview_abi_macros::abi_consts! {
    pub(crate) const HOST_ABI_CONSTS;

    /// Flag bit on `channel_publish` / `ChannelMessage` indicating retained state on `NvChannelBus`.
    pub const NV_CHANNEL_FLAG_RETAIN: u32 = 1 << 0;
    /// Built-in host service ID for window geometry, keyboard/safe-area insets, and frame requests.
    #[nativeview_abi(hex)]
    pub const NV_SERVICE_WINDOW: u32 = 0x0002;
    /// Reserved host-router method ID (`0`) used by generated clients to verify `(service_id,
    /// schema_hash, service_name)` against registered runtime services before invoking methods.
    ///
    /// Request payload: 8-byte little-endian `u64` client `schema_hash` followed by UTF-8
    /// `service_name` bytes. Returns `NV_HOST_OK` on match, `NV_HOST_UNSUPPORTED` when the
    /// service is not registered in `DirectHostRegistry`, or `NV_HOST_SCHEMA_MISMATCH` (`-9`)
    /// with a UTF-8 diagnostic message written into `out_buf` naming the service and both hashes.
    pub const NV_HOST_METHOD_VERIFY_SCHEMA: u32 = 0;
    /// `NV_SERVICE_WINDOW` push event carrying an 8-byte little-endian `KeyboardInsets` payload
    /// (`height: f32`, `animation_duration_ms: u16`, `flags: u16`).
    pub const NV_EVENT_WINDOW_KEYBOARD_INSETS: u32 = 1;
    /// `NV_SERVICE_WINDOW` push event carrying a 16-byte little-endian `SafeAreaInsets` payload
    /// (`top: f32`, `right: f32`, `bottom: f32`, `left: f32`).
    pub const NV_EVENT_WINDOW_SAFE_AREA_INSETS: u32 = 2;
    /// Exact byte length of an `NV_EVENT_WINDOW_KEYBOARD_INSETS` payload (`f32 + u16 + u16`).
    pub const NV_WINDOW_KEYBOARD_INSETS_BYTES: u32 = 8;
    /// Exact byte length of an `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload (`4 × f32`).
    pub const NV_WINDOW_SAFE_AREA_INSETS_BYTES: u32 = 16;
    /// `KeyboardInsets` flag: soft keyboard is currently visible or interactively presenting.
    pub const NV_KEYBOARD_INSET_FLAG_VISIBLE: u32 = 1 << 0;
    /// `KeyboardInsets` flag: host supports interactive drag-to-dismiss tracking (e.g. iOS scroll).
    pub const NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS: u32 = 1 << 1;
    /// `KeyboardInsets` flag: OS already shrinks the window above the keyboard (`adjustResize`).
    pub const NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE: u32 = 1 << 2;
    /// Gap (logical px/dp) kept between a revealed focused field and the keyboard's top edge.
    pub const NV_KEYBOARD_REVEAL_MARGIN_PX: u32 = 8;
    /// Minimum keyboard width share (percent, 90 = 0.90) treated as a docked bottom band.
    pub const NV_KEYBOARD_DOCK_MIN_WIDTH_PCT: u32 = 90;
    /// `NV_SERVICE_WINDOW` push event describing what the host renders with: an
    /// `NV_HOST_ENVIRONMENT_HEADER_BYTES` little-endian header (`host_toolkit: u32` =
    /// `NV_HOST_TOOLKIT_*`, `table_count: u32`) followed by `table_count` little-endian `u64` keys
    /// (`NV_TABLE_*_KEY`) of the node tables the host realizes, plus the `NV_HOST_CAP_*` keys of
    /// the presenters it implements. The runtime keeps the latest one and replays it to every app
    /// that attaches.
    pub const NV_EVENT_WINDOW_HOST_ENVIRONMENT: u32 = 3;
    /// Byte length of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` header (`u32 + u32`).
    pub const NV_HOST_ENVIRONMENT_HEADER_BYTES: u32 = 8;
    /// Most table keys one `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload may carry.
    pub const NV_HOST_ENVIRONMENT_MAX_TABLES: u32 = 128;
    /// `NV_SERVICE_WINDOW` push event carrying the OS reduced-motion preference: a 4-byte
    /// little-endian `u32` (`1` = reduce motion, `0` = full motion). The runtime pushes it from
    /// `set_reduced_motion`, latches the latest value and replays it to every app that attaches,
    /// which exposes it as the `ReducedMotion` trait.
    pub const NV_EVENT_WINDOW_REDUCED_MOTION: u32 = 4;
    /// Exact byte length of an `NV_EVENT_WINDOW_REDUCED_MOTION` payload (`u32`).
    pub const NV_WINDOW_REDUCED_MOTION_BYTES: u32 = 4;
    /// `NV_SERVICE_WINDOW` push event carrying exact hardware display cutout geometry: a
    /// 20-byte little-endian header (`safe_top/right/bottom/left: f32`, `kind: u8`,
    /// `rect_count: u8`, `flags: u16`) followed by `rect_count` (`0..=4`) 24-byte
    /// `NvDisplayCutoutRect` records in window-local logical points.
    pub const NV_EVENT_WINDOW_DISPLAY_CUTOUT: u32 = 5;
    /// `NV_SERVICE_WINDOW` push event from a host to the runtime carrying one
    /// `NvDisplayCutoutReport`: the OS values cutout geometry is derived from. The runtime derives
    /// it and passes the result to the app as `NV_EVENT_WINDOW_DISPLAY_CUTOUT`.
    pub const NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT: u32 = 7;
    /// `NV_SERVICE_WINDOW` push event carrying a 20-byte little-endian `DisplayCornerRadii`
    /// payload (`top_left, top_right, bottom_right, bottom_left: f32`, `continuous: u32` in `0..=1`).
    pub const NV_EVENT_WINDOW_DISPLAY_CORNERS: u32 = 8;
    /// Exact byte length of an `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload (`4 × f32 + u32`).
    pub const NV_WINDOW_DISPLAY_CORNERS_BYTES: u32 = 20;
    /// `NV_SERVICE_WINDOW` push event carrying the host's [`ColorScheme`]: a 4-byte little-endian
    /// `u32` (`1` = `Light`, `2` = `Dark`).
    pub const NV_EVENT_WINDOW_COLOR_SCHEME: u32 = 9;
    /// Exact byte length of an `NV_EVENT_WINDOW_COLOR_SCHEME` payload (`u32`).
    pub const NV_WINDOW_COLOR_SCHEME_BYTES: u32 = 4;
    /// `NV_SERVICE_WINDOW` push event carrying the host's high-contrast preference: a 4-byte
    /// little-endian `u32` (`1` = high contrast, `0` = normal contrast).
    pub const NV_EVENT_WINDOW_HIGH_CONTRAST: u32 = 10;
    /// Exact byte length of an `NV_EVENT_WINDOW_HIGH_CONTRAST` payload (`u32`).
    pub const NV_WINDOW_HIGH_CONTRAST_BYTES: u32 = 4;
    /// `NV_SERVICE_WINDOW` push event carrying whether the host is rendering for print: a 4-byte
    /// little-endian `u32` (`1` = printing, `0` = screen).
    pub const NV_EVENT_WINDOW_PRINTING: u32 = 11;
    /// Exact byte length of an `NV_EVENT_WINDOW_PRINTING` payload (`u32`).
    pub const NV_WINDOW_PRINTING_BYTES: u32 = 4;
    /// `NV_SERVICE_WINDOW` push event carrying the host OS dynamic text scale factor: a 4-byte
    /// little-endian `f32` (`1.0` = default, sanitized into `[0.5, 3.5]`).
    pub const NV_EVENT_WINDOW_TEXT_SCALE: u32 = 12;
    /// Exact byte length of an `NV_EVENT_WINDOW_TEXT_SCALE` payload (`f32`).
    pub const NV_WINDOW_TEXT_SCALE_BYTES: u32 = 4;
    /// Exact byte length of an `NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT` payload.
    pub const NV_DISPLAY_CUTOUT_REPORT_BYTES: u32 = 144;
    /// Byte length of the `NV_EVENT_WINDOW_DISPLAY_CUTOUT` header (`4 × f32 + u8 + u8 + u16`).
    pub const NV_DISPLAY_CUTOUT_HEADER_BYTES: u32 = 20;
    /// Byte length of one `NvDisplayCutoutRect` record (`5 × f32 + u8 + u8 + u16`).
    pub const NV_DISPLAY_CUTOUT_RECT_BYTES: u32 = 24;
    /// `NV_SERVICE_WINDOW` push event carrying the kind of the primary pointing device: a 4-byte
    /// little-endian `u32` with a `PointerKind` value. Hosts push it when the kind differs from
    /// the platform default or changes (a mouse connected to a tablet); it is latched and replayed
    /// like `NV_EVENT_WINDOW_REDUCED_MOTION`.
    pub const NV_EVENT_WINDOW_POINTER_KIND: u32 = 6;
    /// Exact byte length of an `NV_EVENT_WINDOW_POINTER_KIND` payload (`u32`).
    pub const NV_WINDOW_POINTER_KIND_BYTES: u32 = 4;
    /// Maximum cutout bounding rectangles carried in one `NV_EVENT_WINDOW_DISPLAY_CUTOUT` payload.
    pub const NV_DISPLAY_CUTOUT_MAX_RECTS: u32 = 4;
    /// Maximum byte length of an `NV_EVENT_WINDOW_DISPLAY_CUTOUT` payload (`20 + 4 × 24 = 116`).
    pub const NV_DISPLAY_CUTOUT_MAX_BYTES: u32 = 116;
    /// `DisplayCutout` flag: display has curved waterfall edge insets.
    pub const NV_DISPLAY_CUTOUT_FLAG_WATERFALL: u32 = 1 << 0;
    /// `DisplayCutout` flag: geometry is simulated / preview-overridden.
    pub const NV_DISPLAY_CUTOUT_FLAG_SIMULATED: u32 = 1 << 1;
    /// Key a host lists in `NV_EVENT_WINDOW_HOST_ENVIRONMENT` when it presents overlays flagged
    /// `NvOverlayFlags::NATIVE` (`OverlayPresentation::Native`) in an OS popover window (`NSPopover`,
    /// `UIPopoverPresentationController`) that draws the popover's background and border. Popovers
    /// request native presentation, and drop their own chrome, only from a host that lists it.
    #[nativeview_abi(hex)]
    pub const NV_HOST_CAP_NATIVE_OVERLAY: TableKey = Key64::of("nv.overlay.native");
    /// Key a host lists in `NV_EVENT_WINDOW_HOST_ENVIRONMENT` when it presents `nv.shared_transition`
    /// zoom destinations natively (iOS 18+ UIKit `preferredTransition = .zoom`, iOS 18+ SwiftUI
    /// `.matchedTransitionSource` / `.navigationTransition(.zoom)`, Android Views shared-element +
    /// predictive back, Android Compose `SharedTransitionLayout` + `PredictiveBackHandler`).
    /// `Hero` uses native transitions by default on hosts that advertise this key and falls back to
    /// the cross-platform spring `FlipFlight4D` solver elsewhere.
    #[nativeview_abi(hex)]
    pub const NV_HOST_CAP_NATIVE_ZOOM_TRANSITION: TableKey = Key64::of("nv.transition.zoom.native");
    /// Key a host lists in `NV_EVENT_WINDOW_HOST_ENVIRONMENT` when it presents `nv.shared_transition`
    /// docked sheet destinations (`SharedTransitionRole::SheetDestination`) in a native OS sheet
    /// controller with source-frame morphing (iOS UIKit/SwiftUI `UISheetPresentationController` +
    /// runtime-probed `_UISheetAnimationController`). `Sheet` uses native docked-sheet transitions
    /// by default when this key is advertised and falls back to the cross-platform spring morph
    /// solver everywhere else (including macOS, non-Apple platforms, and public-API-only iOS builds).
    #[nativeview_abi(hex)]
    pub const NV_HOST_CAP_NATIVE_DOCKED_SHEET: TableKey = Key64::of("nv.transition.docked_sheet.native");
    /// Host toolkit: NV's GPU Skia renderer.
    pub const NV_HOST_TOOLKIT_SKIA: u32 = 0;
    /// Host toolkit: macOS AppKit.
    pub const NV_HOST_TOOLKIT_APPKIT: u32 = 1;
    /// Host toolkit: iOS / iPadOS / tvOS UIKit.
    pub const NV_HOST_TOOLKIT_UIKIT: u32 = 2;
    /// Host toolkit: Windows Win32.
    pub const NV_HOST_TOOLKIT_WIN32: u32 = 3;
    /// Host toolkit: Windows WinUI / Fabric.
    pub const NV_HOST_TOOLKIT_WINUI_FABRIC: u32 = 4;
    /// Host toolkit: Android Jetpack Compose.
    pub const NV_HOST_TOOLKIT_ANDROID_COMPOSE: u32 = 5;
    /// Host toolkit: Android classic View system.
    pub const NV_HOST_TOOLKIT_ANDROID_VIEWS: u32 = 6;
    /// Host toolkit: Qt.
    pub const NV_HOST_TOOLKIT_QT: u32 = 7;
    /// Host toolkit: GTK4.
    pub const NV_HOST_TOOLKIT_GTK: u32 = 8;
    /// Host toolkit: Apple SwiftUI.
    pub const NV_HOST_TOOLKIT_SWIFTUI: u32 = 9;
    /// Host toolkit: Flutter.
    pub const NV_HOST_TOOLKIT_FLUTTER: u32 = 10;
    /// Host toolkit: browser DOM.
    pub const NV_HOST_TOOLKIT_WEB_DOM: u32 = 11;
    /// Host toolkit: headless / offscreen (also the value before any host reported one).
    pub const NV_HOST_TOOLKIT_HEADLESS: u32 = 12;
}

/// Encodes an `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload into `out` (cleared first). Keys past
/// `NV_HOST_ENVIRONMENT_MAX_TABLES` are dropped.
pub fn encode_host_environment(host_toolkit: u32, table_keys: &[u64], out: &mut Vec<u8>) {
    let keys = &table_keys[..table_keys.len().min(NV_HOST_ENVIRONMENT_MAX_TABLES as usize)];
    out.clear();
    out.reserve(NV_HOST_ENVIRONMENT_HEADER_BYTES as usize + keys.len() * 8);
    out.extend_from_slice(&host_toolkit.to_le_bytes());
    out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    for key in keys {
        out.extend_from_slice(&key.to_le_bytes());
    }
}

/// The `NvHostEventBatch` carrying one `SERVICE_WINDOW` `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push:
/// what an in-process host hands to an app's `dispatch_host_events` (a host driving a
/// `SurfaceRuntime` pushes the bare [`encode_host_environment`] payload instead).
pub fn host_environment_batch(host_toolkit: u32, table_keys: &[u64]) -> Vec<u8> {
    let mut payload = Vec::new();
    encode_host_environment(host_toolkit, table_keys, &mut payload);
    let mut batch = NvHostEventBatchBuilder::with_capacity(payload.len() + 64);
    // At most `NV_HOST_ENVIRONMENT_MAX_TABLES` keys: far below `NV_HOST_BATCH_MAX_PAYLOAD`.
    batch
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, &payload)
        .expect("host environment payload fits one host-event record");
    batch.into_bytes()
}

/// A validated `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostEnvironmentRef<'a> {
    /// `NV_HOST_TOOLKIT_*` value as sent (unknown values are the reader's to reject).
    pub host_toolkit: u32,
    keys: &'a [u8],
}

impl<'a> HostEnvironmentRef<'a> {
    /// Validates `payload`: exact length for its `table_count`, at most
    /// `NV_HOST_ENVIRONMENT_MAX_TABLES` keys.
    pub fn parse(payload: &'a [u8]) -> Option<Self> {
        let header = NV_HOST_ENVIRONMENT_HEADER_BYTES as usize;
        let head = payload.get(..header)?;
        let host_toolkit = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let count = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        if count > NV_HOST_ENVIRONMENT_MAX_TABLES || payload.len() != header + count as usize * 8 {
            return None;
        }
        Some(Self { host_toolkit, keys: &payload[header..] })
    }

    /// The realized table keys in payload order.
    pub fn table_keys(&self) -> impl ExactSizeIterator<Item = u64> + 'a {
        self.keys.as_chunks::<8>().0.iter().copied().map(u64::from_le_bytes)
    }
}

/// Core runtime control service ID for the `NvChannelBus` pub/sub channel service (`0x0001`).
///
/// Built-in OS capability interface IDs (`0x0010..=0x00FF`) are owned exclusively by Direct-First
/// `src/spec.rs` specs (`NV_IFACE_DIRECT_HOST = 6`) and never routed through `NV_IFACE_HOST = 5`.
pub const SERVICE_CHANNEL: u32 = 0x0001;
/// Core runtime control service ID for window geometry, insets, and frame redraws (`0x0002`).
pub const SERVICE_WINDOW: u32 = NV_SERVICE_WINDOW;
/// `SERVICE_WINDOW` method requesting an asynchronous frame redraw from a background task or
/// `cdylib` app without mutating the 24-byte `NvHostCallbacks` C ABI struct.
pub const METHOD_WINDOW_REQUEST_FRAME: u32 = 1;
/// `SERVICE_WINDOW` method configuring or toggling the live Visual Layout Inspector overlay.
///
/// Request payload: either empty (toggle `InspectorFlags::ALL` / `NONE`) or a 1-byte
/// `InspectorFlags` bitmask.
pub const METHOD_WINDOW_SET_INSPECTOR: u32 = 2;

/// Signed status codes returned by `NvHostCallbacks::invoke` and `channel_publish`.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvAbi, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_HOST_")]
#[repr_enum(fallback = InternalError)]
pub enum NvHostStatus {
    /// Synchronous completion succeeded (`0`).
    Ok = 0,
    /// Asynchronous operation accepted; completion arrives later via `NvHostEventKind::Response` (`1`).
    Pending = 1,
    /// Caller-provided output buffer was too small for the reply (`-1`).
    BufferTooSmall = -1,
    /// Requested service or method is not supported on this host (`-2`).
    Unsupported = -2,
    /// OS or user denied the required capability permission (`-3`).
    PermissionDenied = -3,
    /// Request payload or parameters failed validation (`-4`).
    InvalidArg = -4,
    /// Target resource, channel, or entry was not found (`-5`).
    NotFound = -5,
    /// Operation was cancelled before completion (`-6`).
    Cancelled = -6,
    /// Underlying platform I/O failure (`-7`).
    IoError = -7,
    /// Unclassified internal host error (`-8`).
    InternalError = -8,
    /// Client/runtime service-ID or schema-hash mismatch (`-9`; locked to `NvModStatus::SchemaMismatch`).
    SchemaMismatch = -9,
}

impl NvHostStatus {
    /// Returns `true` when status is [`NvHostStatus::Ok`].
    pub const fn is_ok(self) -> bool {
        matches!(self, Self::Ok)
    }

    /// Returns `true` when status is [`NvHostStatus::Pending`].
    pub const fn is_pending(self) -> bool {
        matches!(self, Self::Pending)
    }
}

impl fmt::Display for NvHostStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Ok => "ok",
            Self::Pending => "pending",
            Self::BufferTooSmall => "buffer_too_small",
            Self::Unsupported => "unsupported",
            Self::PermissionDenied => "permission_denied",
            Self::InvalidArg => "invalid_arg",
            Self::NotFound => "not_found",
            Self::Cancelled => "cancelled",
            Self::IoError => "io_error",
            Self::InternalError => "internal_error",
            Self::SchemaMismatch => "schema_mismatch",
        };
        f.write_str(label)
    }
}

impl std::error::Error for NvHostStatus {}

nativeview_abi_macros::abi_callbacks! {
    pub(crate) const HOST_ABI_CALLBACKS;

    /// Synchronous or asynchronous host capability invocation callback (`NvHostCallbacks::invoke`).
    pub type NvHostInvokeFn = unsafe extern "C" fn(
        host_ctx: *mut c_void,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: NvBufferSlice,
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
    ) -> i32;

    /// Publishes a binary message onto the host's `NvChannelBus` (`NvHostCallbacks::channel_publish`).
    pub type NvHostChannelPublishFn = unsafe extern "C" fn(
        host_ctx: *mut c_void,
        channel_id: u32,
        flags: u32,
        payload: NvBufferSlice,
    ) -> i32;
}

/// Host-provided binary callback table bound via `NvHostApi::bind_host`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 24)]
pub struct NvHostCallbacks {
    /// Opaque host context pointer forwarded to `invoke` and `channel_publish`.
    #[nativeview_abi(offset64 = 0)]
    pub host_ctx: *mut c_void,
    /// Optional host capability invocation callback.
    #[nativeview_abi(offset64 = 8)]
    pub invoke: Option<NvHostInvokeFn>,
    /// Optional `NvChannelBus` publish callback.
    #[nativeview_abi(offset64 = 16)]
    pub channel_publish: Option<NvHostChannelPublishFn>,
}

// SAFETY: `NvHostCallbacks` is a plain C function-pointer + opaque host context table;
// the host guarantees thread-safe invocation or single-threaded host-loop confinement.
unsafe impl Send for NvHostCallbacks {}
// SAFETY: `NvHostCallbacks` is a plain C function-pointer + opaque host context table;
// the host guarantees synchronized shared invocation across threads.
unsafe impl Sync for NvHostCallbacks {}

impl NvHostCallbacks {
    /// Empty callback table with null context and no installed callbacks.
    pub const EMPTY: Self = Self {
        host_ctx: std::ptr::null_mut(),
        invoke: None,
        channel_publish: None,
    };
}

/// Optional binary host-capability & channel-bus interface (`NV_IFACE_HOST = 5`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_HOST)]
pub struct NvHostApi {
    /// Binds host capability callbacks to `handle` (null clears bindings).
    pub bind_host:
        unsafe extern "C" fn(handle: NvAppHandle, callbacks: *const NvHostCallbacks),
    /// Dispatches a canonical `NvHostEventBatch` byte slice into `handle`; returns dirty bitmask.
    pub dispatch_host_events:
        unsafe extern "C" fn(handle: NvAppHandle, batch: NvBufferSlice) -> u32,
}
