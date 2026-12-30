//! Modular zero-cost C ABI (`nv_get_interface`) shared between Rust (`nativeview-engine`),
//! `libnv_runtime` (which attaches app modules to its surfaces), ObjC++ (`hosts/apple-common`),
//! Kotlin/JNI (`hosts/android-shell`, `packages/backends/{android,compose}`), Dart FFI (`packages/backends/flutter`),
//! Swift (`hosts/swiftui-kit`), and Tier-2 hot-swappable app `cdylib`s.
//!
//! Instead of a monolithic vtable that grows on every feature, each NV module exports ONE
//! entry point `nv_get_interface(uint32_t interface_id) -> *const c_void`. Hosts query the
//! small 2–4 function `const` interface tables they need once at load time and call them directly
//! in CPU registers (~1–2 ns overhead for scalar ops like `measure`/`hit_test`, and single-slice
//! batched `CommandBuffer` / `EventRing` transfers for bulk per-frame tree mutations).

use std::ffi::c_void;

use nativeview_abi_macros::{NvAbi, ReprEnum};

use crate::event::NvEventBatch;
use crate::id::{FrameId, InterfaceId, NodeId, SurfaceId};
use crate::sink::NvBytesSink;
use crate::value::{NvMapEntry, NvValueTag};

/// Compile-time XXH64 schema fingerprint for NV's Core C ABI, derived directly from
/// `crate::schema::core_abi_descriptor()` (zero hardcoded hex literals).
pub const NV_CORE_ABI_SCHEMA_HASH: u64 = crate::schema::compute_core_abi_schema_hash();

nativeview_abi_macros::abi_consts! {
    pub(crate) const FFI_ABI_CONSTS;

    /// Release pending pointer capture.
    pub const NV_CAPTURE_RELEASE: u8 = 0;
    /// Acquire pointer capture while handling the press. The hold remains eligible for a menu.
    pub const NV_CAPTURE_PRESS: u8 = 1;
    /// Acquire or reaffirm pointer capture for a gesture that has won the contact.
    pub const NV_CAPTURE_CLAIM: u8 = 2;

    /// Wire magic bytes (`"NV02"` little-endian).
    #[nativeview_abi(hex)]
    pub const NV_ABI_MAGIC: u32 = u32::from_le_bytes(*b"NV02");
    /// Binary `NV02` wire protocol version.
    pub const NV_ABI_VERSION: u32 = 1;
    /// `NvSurfaceApi::dispatch_events` result bit: app state changed; render a new frame.
    pub const NV_DISPATCH_RESULT_DIRTY: u32 = 1 << 0;
    /// `NvSurfaceApi::dispatch_events` result bit: the batch carried a close request (an
    /// `Escape` / `GoBack` key down no listener consumed); the runtime routes it to the topmost
    /// open overlay that owns close requests.
    pub const NV_DISPATCH_RESULT_CLOSE_REQUEST: u32 = 1 << 1;
    /// `NvSurfaceApi::dispatch_events` result bit: the batch carried a `KeyDown` no app listener
    /// consumed, making it eligible for post-dispatch runtime `DefaultAction`s.
    pub const NV_DISPATCH_RESULT_UNCONSUMED_KEY: u32 = 1 << 2;
    /// `NvSurfaceApi::dispatch_events` result bit: an app `KeyDown` listener called
    /// `prevent_default()` on the batch's last key down; the host suppresses the key's platform
    /// default action (browser focus move / text edit / shortcut, engine focus traversal).
    pub const NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED: u32 = 1 << 3;
    /// `NvSurfaceApi::dispatch_events` result bit: an app listener called `prevent_default()` on
    /// another event of the batch, a paste or the wheel; the host does not paste or scroll.
    pub const NV_DISPATCH_RESULT_DEFAULT_PREVENTED: u32 = 1 << 4;
}

crate::define_bitflags! {
    /// Typed `NvSurfaceApi::dispatch_events` result (`NV_DISPATCH_RESULT_*` bits).
    #[derive(Default)]
    pub struct DispatchResult(u32) {
        /// App state changed; render a new frame.
        const DIRTY = NV_DISPATCH_RESULT_DIRTY;
        /// Unconsumed close request ([INV:close-request-single-path]).
        const CLOSE_REQUEST = NV_DISPATCH_RESULT_CLOSE_REQUEST;
        /// Unconsumed `KeyDown` eligible for post-dispatch `DefaultAction`s.
        const UNCONSUMED_KEY = NV_DISPATCH_RESULT_UNCONSUMED_KEY;
        /// An app `KeyDown` listener called `prevent_default()`.
        const KEY_DEFAULT_PREVENTED = NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED;
        /// An app listener called `prevent_default()` on a paste or the wheel.
        const DEFAULT_PREVENTED = NV_DISPATCH_RESULT_DEFAULT_PREVENTED;
    }
}

/// How the app handled the last `KeyDown` of one dispatched batch (W3C `keydown` outcome).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeyOutcome {
    /// A listener consumed it (`stop_propagation()` on the bubbling key) without
    /// `prevent_default()`, or the batch carried no key down: the platform default still runs.
    #[default]
    Consumed,
    /// No listener consumed it: runtime `DefaultAction`s and close requests may claim it.
    Unconsumed,
    /// A listener called `prevent_default()`: consumed, and the platform default action (browser
    /// focus move, text edit or shortcut; engine focus traversal or text edit) must not run.
    DefaultPrevented,
}

impl KeyOutcome {
    /// Returns `true` for [`Self::Unconsumed`].
    #[inline]
    pub const fn is_unconsumed(self) -> bool {
        matches!(self, Self::Unconsumed)
    }

    /// Returns `true` for [`Self::DefaultPrevented`].
    #[inline]
    pub const fn prevents_default(self) -> bool {
        matches!(self, Self::DefaultPrevented)
    }

    /// Whether a built-in key-down default (the `ContextMenu` / `Shift+F10` context-menu key)
    /// may claim the key: never after `prevent_default()`; otherwise when no listener consumed
    /// it, or the dispatch left app state clean (`!dirty`, for apps that report no outcome).
    #[inline]
    pub const fn unclaimed(self, dirty: bool) -> bool {
        match self {
            Self::DefaultPrevented => false,
            Self::Unconsumed => true,
            Self::Consumed => !dirty,
        }
    }
}

impl DispatchResult {
    /// Encodes one `NvApp` / `RuntimeApp` dispatch outcome (`dirty`, `close_request`).
    #[inline]
    pub const fn new(dirty: bool, close_request: bool) -> Self {
        Self::from_parts(dirty, close_request, KeyOutcome::Consumed)
    }

    /// Encodes one `NvApp` / `RuntimeApp` dispatch outcome including its [`KeyOutcome`].
    #[inline]
    pub const fn from_parts(dirty: bool, close_request: bool, key: KeyOutcome) -> Self {
        Self(
            ((dirty as u32) * NV_DISPATCH_RESULT_DIRTY)
                | ((close_request as u32) * NV_DISPATCH_RESULT_CLOSE_REQUEST)
                | ((key.is_unconsumed() as u32) * NV_DISPATCH_RESULT_UNCONSUMED_KEY)
                | ((key.prevents_default() as u32) * NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED),
        )
    }

    /// Adds whether an app listener called `prevent_default()` on a paste or the wheel.
    #[inline]
    #[must_use]
    pub const fn with_default_prevented(self, is_prevented: bool) -> Self {
        Self(self.0 | ((is_prevented as u32) * NV_DISPATCH_RESULT_DEFAULT_PREVENTED))
    }

    /// Returns `true` when [`Self::DIRTY`] is set.
    #[inline]
    pub const fn is_dirty(self) -> bool {
        self.contains(Self::DIRTY)
    }

    /// Returns `true` when [`Self::CLOSE_REQUEST`] is set.
    #[inline]
    pub const fn is_close_request(self) -> bool {
        self.contains(Self::CLOSE_REQUEST)
    }

    /// The [`KeyOutcome`] the bits encode ([`Self::KEY_DEFAULT_PREVENTED`] wins).
    #[inline]
    pub const fn key_outcome(self) -> KeyOutcome {
        if self.contains(Self::KEY_DEFAULT_PREVENTED) {
            KeyOutcome::DefaultPrevented
        } else if self.contains(Self::UNCONSUMED_KEY) {
            KeyOutcome::Unconsumed
        } else {
            KeyOutcome::Consumed
        }
    }

    /// Clears `bits` and returns those that were set: whoever latches a result answers once.
    #[inline]
    fn take(&mut self, bits: Self) -> Self {
        let taken = Self(self.0 & bits.0);
        self.0 &= !bits.0;
        taken
    }

    /// Takes [`Self::CLOSE_REQUEST`].
    #[inline]
    pub fn take_close_request(&mut self) -> bool {
        self.take(Self::CLOSE_REQUEST).is_close_request()
    }

    /// Takes the [`KeyOutcome`], which leaves [`KeyOutcome::Consumed`].
    #[inline]
    pub fn take_key_outcome(&mut self) -> KeyOutcome {
        self.take(Self::UNCONSUMED_KEY | Self::KEY_DEFAULT_PREVENTED).key_outcome()
    }

    /// Takes [`Self::DEFAULT_PREVENTED`].
    #[inline]
    pub fn take_default_prevented(&mut self) -> bool {
        !self.take(Self::DEFAULT_PREVENTED).is_empty()
    }
}

/// Required core surface interface (`NV_IFACE_SURFACE = 8`; ID `1` is retired after the 4-slot v1
/// table grew to include `poll_work` / `set_wake_callback` so stale v1 dylibs return NULL instead
/// of triggering an out-of-bounds read).
pub const NV_IFACE_SURFACE: InterfaceId = InterfaceId(8);
/// Optional layout & gesture interface ID ([`NvLayoutApi`]).
pub const NV_IFACE_LAYOUT: InterfaceId = InterfaceId(2);
/// Optional embedded component props & outbound event interface ID ([`NvComponentApi`]).
pub const NV_IFACE_COMPONENT: InterfaceId = InterfaceId(3);
/// Optional dev / hot-reload interface ID ([`NvDevApi`]).
pub const NV_IFACE_DEV: InterfaceId = InterfaceId(4);
/// Optional host services interface ID ([`crate::host::NvHostApi`]).
pub const NV_IFACE_HOST: InterfaceId = InterfaceId(5);
/// Optional pointer interface ([`NvPointerApi`]; `6` is `NV_IFACE_DIRECT_HOST`).
pub const NV_IFACE_POINTER: InterfaceId = InterfaceId(7);
/// Optional frame-clock interface ([`NvFrameApi`]).
pub const NV_IFACE_FRAME: InterfaceId = InterfaceId(9);
/// Optional app tick-hook interface ID ([`crate::NvTickHooksApi`]).
pub const NV_IFACE_TICK_HOOKS: InterfaceId = InterfaceId(10);
/// Optional developer-tool query interface ([`NvInspectApi`]).
pub const NV_IFACE_INSPECT: InterfaceId = InterfaceId(11);

/// Copies the modular C-ABI vtable `T` returned by `get_iface(id)`, or returns `None` when the
/// module returns NULL, an unaligned pointer, or leaves any of the first `required_slots` pointer
/// slots NULL. Trailing optional slots (`Option<unsafe extern "C" fn(...)>`) past `required_slots`
/// may be NULL (`None`).
///
/// # Safety
/// `get_iface` must conform to the NV modular C ABI: a non-null result points to a static `T`
/// composed solely of function pointers (non-nullable for the first `required_slots`, optional
/// after).
pub unsafe fn query_interface_prefix<T: Copy>(
    get_iface: NvGetInterfaceFn,
    id: InterfaceId,
    required_slots: usize,
) -> Option<T> {
    const PTR: usize = core::mem::size_of::<*const ()>();
    const { assert!(core::mem::size_of::<T>().is_multiple_of(PTR)) };
    debug_assert!(required_slots <= core::mem::size_of::<T>() / PTR);
    // SAFETY: Caller guarantees the `nv_get_interface` contract for `id`.
    let ptr = unsafe { get_iface(id) };
    if ptr.is_null() || !ptr.cast::<T>().is_aligned() {
        return None;
    }
    let slots = ptr.cast::<*const ()>();
    for i in 0..required_slots {
        // SAFETY: `ptr` points to a readable `T` made of `size_of::<T>() / PTR` pointer slots.
        if unsafe { slots.add(i).read() }.is_null() {
            return None;
        }
    }
    // SAFETY: Non-null aligned `ptr` points to a valid static `T` whose required slots are non-null.
    Some(unsafe { *ptr.cast::<T>() })
}

/// Copies the modular C-ABI vtable `T` returned by `get_iface(id)` when every slot is non-null.
///
/// # Safety
/// Same contract as [`query_interface_prefix`], with every slot non-nullable.
pub unsafe fn query_interface<T: Copy>(get_iface: NvGetInterfaceFn, id: InterfaceId) -> Option<T> {
    let total = core::mem::size_of::<T>() / core::mem::size_of::<*const ()>();
    // SAFETY: Caller guarantees the `nv_get_interface` contract for `id`.
    unsafe { query_interface_prefix(get_iface, id, total) }
}

/// Pointer of a borrowed slab published across the C ABI: NULL when empty (every zero-count slab
/// is published as NULL, never as a dangling non-null pointer).
#[inline]
pub fn slab_ptr<T>(slab: &[T]) -> *const T {
    if slab.is_empty() {
        core::ptr::null()
    } else {
        slab.as_ptr()
    }
}

/// Borrowed immutable byte slice across the C ABI.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 16)]
pub struct NvBufferSlice {
    /// Pointer to the first byte (null when `len == 0`).
    pub ptr: *const u8,
    /// Number of valid bytes starting at `ptr`.
    pub len: usize,
}

impl NvBufferSlice {
    /// Empty borrowed byte slice (`ptr = null`, `len = 0`).
    pub const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };

    /// Borrows `s`; empty slices are `EMPTY` (NULL pointer, never a dangling one).
    pub fn from_slice(s: &[u8]) -> Self {
        if s.is_empty() {
            return Self::EMPTY;
        }
        Self {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    /// Validated raw-slice view returning `None` on a null pointer with `len > 0` or on
    /// `len > isize::MAX`.
    ///
    /// # Safety
    /// Caller must ensure `ptr` is valid for `len` bytes for the returned lifetime when `len > 0`.
    #[inline]
    pub unsafe fn try_as_slice<'a>(self) -> Option<&'a [u8]> {
        // SAFETY: Caller guarantees `self.ptr` is valid for `self.len` bytes for `'a`.
        unsafe { crate::value::guarded_slice(self.ptr, self.len) }
    }

    /// [`Self::try_as_slice`], with an invalid slice read as empty.
    ///
    /// # Safety
    /// Caller must ensure `ptr` is valid for `len` bytes for the returned lifetime.
    #[inline]
    pub unsafe fn as_slice<'a>(self) -> &'a [u8] {
        // SAFETY: Forwarded caller contract.
        unsafe { self.try_as_slice() }.unwrap_or(&[])
    }
}

/// Box layout constraints passed to `NvLayoutApi::measure`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvSizeConstraints {
    /// Minimum allowed width in logical pixels (`>= 0`).
    #[nativeview_abi(offset = 0)]
    pub min_w: f32,
    /// Minimum allowed height in logical pixels (`>= 0`).
    #[nativeview_abi(offset = 4)]
    pub min_h: f32,
    /// Maximum allowed width in logical pixels (`>= min_w`, may be `f32::INFINITY`).
    #[nativeview_abi(offset = 8)]
    pub max_w: f32,
    /// Maximum allowed height in logical pixels (`>= min_h`, may be `f32::INFINITY`).
    #[nativeview_abi(offset = 12)]
    pub max_h: f32,
}

impl NvSizeConstraints {
    /// Creates loose constraints with `min_w = min_h = 0.0` and upper bounds `(max_w, max_h)`.
    pub const fn loose(max_w: f32, max_h: f32) -> Self {
        Self {
            min_w: 0.0,
            min_h: 0.0,
            max_w,
            max_h,
        }
    }

    /// Returns `true` when minimums are finite and non-negative, maximums are non-NaN, and
    /// `max >= min` on both axes.
    #[inline]
    pub fn is_finite_valid(self) -> bool {
        self.min_w.is_finite()
            && self.min_w >= 0.0
            && self.min_h.is_finite()
            && self.min_h >= 0.0
            && !self.max_w.is_nan()
            && self.max_w >= self.min_w
            && !self.max_h.is_nan()
            && self.max_h >= self.min_h
    }
}

/// Measured intrinsic dimensions returned by `NvLayoutApi::measure`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, NvAbi)]
#[nativeview_abi(size = 8)]
pub struct NvIntrinsicSize {
    /// Measured intrinsic width in logical pixels.
    #[nativeview_abi(offset = 0)]
    pub width: f32,
    /// Measured intrinsic height in logical pixels.
    #[nativeview_abi(offset = 4)]
    pub height: f32,
}


/// Gesture arbitration disposition returned by `NvLayoutApi::hit_test`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_GESTURE_", dart_fallback = "PassThrough")]
#[repr_enum(fallback = PassThrough)]
pub enum NvGestureDisposition {
    /// Surface claims the pointer gesture exclusively.
    Claim = 1,
    /// Surface passes the hit through to underlying host views.
    PassThrough = 2,
    /// Surface defers gesture arbitration to its parent container.
    DeferToParent = 3,
}

/// Validation / decoding errors shared across zero-copy FFI views and binary wire codecs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// Input buffer ended before the expected value or header completed.
    Truncated,
    /// Frame header magic did not match the expected protocol constant.
    InvalidMagic(u32),
    /// Wire protocol version is not supported by this decoder.
    UnsupportedVersion(u16),
    /// Encountered an unrecognized command or record opcode.
    UnknownOpcode(u8),
    /// Discriminant for the named enum was outside its valid range.
    InvalidEnum(&'static str, u32),
    /// String payload contained invalid UTF-8 bytes.
    InvalidUtf8,
    /// Extra unread bytes remained after decoding a self-delimited frame.
    TrailingBytes(usize),
    /// Nested container depth exceeded [`crate::value::NV_BIN_VALUE_MAX_DEPTH`].
    MaxDepthExceeded,
    /// A value's wire tag differs from the tag its declared type requires (`found` is the raw tag).
    UnexpectedTag {
        /// Expected [`NvValueTag`].
        expected: NvValueTag,
        /// Raw wire tag byte encountered.
        found: u32,
    },
    /// An integer does not fit the named declared type.
    OutOfRange(&'static str),
    /// A required struct field is absent.
    MissingField(&'static str),
    /// A string, byte run, container payload, or element count exceeds the wire format's `u32`.
    TooLarge,
    /// Embedded event record failed ingress validation.
    InvalidEvent(crate::event::EventValidationError),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for DecodeError {}

nativeview_abi_macros::abi_aliases! {
    pub(crate) const FFI_ABI_ALIASES;

    /// Opaque handle to an instantiated NV app/component.
    pub type NvAppHandle = *mut c_void;
}

nativeview_abi_macros::abi_callbacks! {
    pub(crate) const FFI_ABI_CALLBACKS;

    /// Single exported entry point per NV module (`nv_get_interface`).
    pub type NvGetInterfaceFn = unsafe extern "C" fn(interface_id: InterfaceId) -> *const c_void;
    /// Host wake callback installed via [`NvSurfaceApi::set_wake_callback`]; may fire on any thread.
    pub type NvSurfaceWakeFn = unsafe extern "C" fn(ctx: *mut c_void);
}

/// Required core surface interface (`NV_IFACE_SURFACE = 8`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_SURFACE)]
pub struct NvSurfaceApi {
    /// Instantiates a new app/surface instance bound to `surface_id`.
    pub create: unsafe extern "C" fn(surface_id: SurfaceId) -> NvAppHandle,
    /// Destroys a previously created app handle and releases its resources.
    pub destroy: unsafe extern "C" fn(handle: NvAppHandle),
    /// Renders `frame_id` and returns a borrowed `NV02` command slice valid until the next call.
    pub render: unsafe extern "C" fn(handle: NvAppHandle, frame_id: FrameId) -> NvBufferSlice,
    /// Dispatches a validated event batch into the app and returns [`DispatchResult`] flags.
    pub dispatch_events: unsafe extern "C" fn(handle: NvAppHandle, batch: NvEventBatch) -> u32,
    /// Optional async-work poll entry: polls the app's async tasks (timers, fetches) against the
    /// wake callback installed by [`Self::set_wake_callback`]. Returns non-zero when work became
    /// ready and a render must follow.
    pub poll_work: Option<unsafe extern "C" fn(handle: NvAppHandle) -> u32>,
    /// Optional host wake callback installer. Passing `cb = None` clears any previously installed
    /// callback and blocks until any in-flight invocation returns so the host may free `ctx`.
    pub set_wake_callback:
        Option<unsafe extern "C" fn(handle: NvAppHandle, cb: Option<NvSurfaceWakeFn>, ctx: *mut c_void)>,
}

impl NvSurfaceApi {
    /// Leading non-nullable function-pointer slots (`create`, `destroy`, `render`, `dispatch_events`).
    pub const REQUIRED_SLOTS: usize = 4;
}

/// Optional layout & gesture interface (`NV_IFACE_LAYOUT = 2`). Zero-serialization register calls.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_LAYOUT)]
pub struct NvLayoutApi {
    /// Measures intrinsic dimensions of the root surface under `constraints`.
    pub measure:
        unsafe extern "C" fn(handle: NvAppHandle, constraints: NvSizeConstraints) -> NvIntrinsicSize,
    /// Hit-tests `(x, y)` for the given pointer phase and returns a raw [`NvGestureDisposition`].
    pub hit_test: unsafe extern "C" fn(
        handle: NvAppHandle,
        x: f32,
        y: f32,
        pointer_phase: u8,
    ) -> u8,
}

/// Optional embedded component props & outbound event interface (`NV_IFACE_COMPONENT = 3`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_COMPONENT)]
pub struct NvComponentApi {
    /// Applies a borrowed array of host-supplied component props; returns non-zero when dirty.
    pub set_props:
        unsafe extern "C" fn(handle: NvAppHandle, entries: *const NvMapEntry, count: u32) -> u32,
    /// Drains outbound custom events emitted by the component since the last drain.
    pub drain_emitted_events: unsafe extern "C" fn(handle: NvAppHandle) -> NvEventBatch,
}

/// Optional dev / 2-tier hot-reload interface (`NV_IFACE_DEV = 4`, may be NULL in release builds).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_DEV)]
pub struct NvDevApi {
    /// Applies one binary `NV_HOT_PATCH` `HotPatchMsg` frame exactly as broadcast by `nv dev`
    /// (returns 1 when the app changed; 0 for non-template or malformed frames).
    pub apply_hot_patch:
        unsafe extern "C" fn(handle: NvAppHandle, patch: NvBufferSlice) -> u32,
    /// Serializes live app state for Tier-2 dylib hot-swap preservation.
    pub snapshot_state: unsafe extern "C" fn(handle: NvAppHandle) -> NvBufferSlice,
    /// Restores a state snapshot captured by [`Self::snapshot_state`] before reload.
    pub restore_state: unsafe extern "C" fn(handle: NvAppHandle, state: NvBufferSlice),
}

/// Optional developer-tool query interface (`NV_IFACE_INSPECT = 11`).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_INSPECT)]
pub struct NvInspectApi {
    /// Answers a question that only the app can answer: where a node was written, how its signals
    /// are connected (`nativeview_engine::devtools::answer_app_query`). Reads the app and hands the
    /// reply to `sink` at most once, before it returns; it is empty when the app was built without
    /// DevTools.
    pub inspect: unsafe extern "C" fn(
        handle: NvAppHandle,
        query: NvBufferSlice,
        sink: NvBytesSink,
        ctx: *mut c_void,
    ),
}

/// One W3C `setPointerCapture` / `releasePointerCapture` call
/// of an app listener: pointer `(kind: NV_POINTER_TYPE_*, id)` to / from `node`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, NvAbi)]
#[nativeview_abi(size = 12)]
pub struct NvPointerCaptureRequest {
    /// Target node requesting or releasing pointer capture.
    #[nativeview_abi(offset = 0)]
    pub node: NodeId,
    /// Pointer identifier (`NV_POINTER_ID_ALL` or specific contact ID).
    #[nativeview_abi(offset = 4)]
    pub id: u32,
    /// Pointer device type (`NV_POINTER_TYPE_*`).
    #[nativeview_abi(offset = 8)]
    pub kind: u8,
    /// `NV_CAPTURE_RELEASE`, `NV_CAPTURE_PRESS` or `NV_CAPTURE_CLAIM`.
    #[nativeview_abi(offset = 9)]
    pub capture: u8,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset = 10)]
    pub _pad: u16,
}

/// Optional pointer interface (`NV_IFACE_POINTER = 7`): carries app pointer-capture requests
/// out of a `cdylib` app.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_POINTER)]
pub struct NvPointerApi {
    /// Moves up to `cap` capture requests of the last `dispatch_events` into `out` (oldest
    /// first) and returns how many it wrote; the rest are dropped.
    pub drain_capture_requests:
        unsafe extern "C" fn(handle: NvAppHandle, out: *mut NvPointerCaptureRequest, cap: u32) -> u32,
}

/// Optional frame-clock interface (`NV_IFACE_FRAME = 9`): an app that schedules its own work
/// (a surface-local gesture engine's long-press and double-tap deadlines) runs it on the host's
/// frame clock. The runtime asks for `demand` after every dispatched batch and calls `tick` only
/// on the frame it asked for.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(interface = NV_IFACE_FRAME)]
pub struct NvFrameApi {
    /// Runs what is due at frame-clock `now_ms` (milliseconds, the clock of
    /// `NvRuntimeApi::tick_ex`); returns non-zero when a render must follow.
    pub tick: unsafe extern "C" fn(handle: NvAppHandle, now_ms: u64) -> u32,
    /// The frame the app needs next at frame-clock `now_ms` (`NV_TICK_DEMAND_*`), writing the
    /// delay of `NV_TICK_DEMAND_AFTER_MS` into `out_next_ms`; runs nothing.
    pub demand: unsafe extern "C" fn(handle: NvAppHandle, now_ms: u64, out_next_ms: *mut u32) -> u32,
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn core_c_header_matches_compile_time_schema_hash_when_present() {
        assert_ne!(NV_CORE_ABI_SCHEMA_HASH, 0);
        let header_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../host-cxx/include/nv/generated/nv_abi.generated.h");
        if !header_path.is_file() {
            return;
        }
        let content = std::fs::read_to_string(&header_path)
            .expect("read generated host-cxx nv_abi.generated.h");
        let expected_macro = format!("0x{NV_CORE_ABI_SCHEMA_HASH:016X}ULL");
        assert!(
            content.contains(&expected_macro),
            "nv_abi.generated.h schema hash drift! Expected {expected_macro} in {}",
            header_path.display()
        );
    }
}
