//! Canonical native OS `app-scene` primitives compiled via `build.rs` (`[INV:os-module-single-source]`).
//!
//! - **macOS / iOS**: delegates directly to the single canonical ARC Objective-C core
//!   (`apple/Sources/NativeViewAppSceneAppleCore/nv_app_scene_apple_core.m`, symbols namespaced under
//!   `NV_APP_SCENE_APPLE_RUST_BUILD=1`).
//! - **Other targets**: honest portable fallback until their Slice 3/4/5 OS cores land.

use nativeview_abi::{NvDirectEventSink, SurfaceToken};

use crate::AppSceneCapabilities;

const NULL_DIRECT_EVENT_SINK: NvDirectEventSink = NvDirectEventSink {
    sink_ctx: core::ptr::null_mut(),
    emit_fn: None,
};

/// OS-level `app-scene` platform driver (presence, Dock/app badge, displays, flyout window polish).
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use std::ffi::c_void;
    use std::sync::Mutex;

    use nativeview_abi::{NvDirectEventSink, SurfaceToken};
    use nativeview_host_services::ServiceError;

    use crate::{
        emit_app_scene_displays_changed, AppPresence, AppSceneCapabilities, DisplayInfo,
        SurfaceMaterial,
    };

    #[repr(C)]
    #[derive(Default)]
    struct RawCapabilities {
        supports_multi_surface: u8,
        supports_accessory_mode: u8,
        supports_anchored_flyout: u8,
        supports_status_item_anchor: u8,
        supports_global_positioning: u8,
        supports_sheet: u8,
        supports_pip: u8,
        supports_backdrop_material: u8,
        supports_app_badge: u8,
        reserved0: u8,
        reserved1: u8,
        reserved2: u8,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RawDisplayInfo {
        display_id: u32,
        bounds_x: f32,
        bounds_y: f32,
        bounds_width: f32,
        bounds_height: f32,
        work_x: f32,
        work_y: f32,
        work_width: f32,
        work_height: f32,
        scale_factor: f32,
        is_primary: u8,
        reserved0: u8,
        reserved1: u8,
        reserved2: u8,
    }

    impl RawDisplayInfo {
        fn into_display_info(self) -> DisplayInfo {
            DisplayInfo {
                display_id: self.display_id,
                bounds_x: self.bounds_x,
                bounds_y: self.bounds_y,
                bounds_width: self.bounds_width,
                bounds_height: self.bounds_height,
                work_x: self.work_x,
                work_y: self.work_y,
                work_width: self.work_width,
                work_height: self.work_height,
                scale_factor: self.scale_factor,
                is_primary: self.is_primary != 0,
                reserved0: 0,
                reserved1: 0,
                reserved2: 0,
            }
        }
    }

    #[repr(C)]
    struct RawCallbacks {
        ctx: *mut c_void,
        on_displays_changed:
            Option<unsafe extern "C" fn(*mut c_void, *const RawDisplayInfo, usize)>,
        on_flyout_dismissed: Option<unsafe extern "C" fn(*mut c_void, u32, u8, f32, f32)>,
    }

    unsafe extern "C" {
        fn nv_as_apple_rs_capabilities(out: *mut RawCapabilities);
        fn nv_as_apple_rs_core_create(callbacks: RawCallbacks) -> *mut c_void;
        fn nv_as_apple_rs_core_set_callbacks(core: *mut c_void, callbacks: RawCallbacks);
        fn nv_as_apple_rs_core_destroy(core: *mut c_void);
        fn nv_as_apple_rs_set_presence(
            core: *mut c_void,
            presence: u8,
            has_promoting_window: u8,
        ) -> i32;
        fn nv_as_apple_rs_activation_policy() -> u8;
        fn nv_as_apple_rs_set_badge(
            core: *mut c_void,
            has_label: u8,
            label: *const u8,
            label_len: usize,
        ) -> i32;
        fn nv_as_apple_rs_get_badge(
            cb: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>,
            ctx: *mut c_void,
        ) -> u8;
        fn nv_as_apple_rs_list_displays(out_buf: *mut RawDisplayInfo, cap: usize) -> usize;
        fn nv_as_apple_rs_configure_nswindow_for_flyout(
            ns_window: *mut c_void,
            material: u8,
            follow_active_space: u8,
            is_floating_panel: u8,
        );
        fn nv_as_apple_rs_set_nswindow_position_top_left(
            ns_window: *mut c_void,
            x: f32,
            y: f32,
            width: f32,
            height: f32,
        );
        fn nv_as_apple_rs_nswindow_from_nsview(ns_view: *mut c_void) -> *mut c_void;
    }

    struct SinkBox {
        mu: Mutex<(bool, NvDirectEventSink)>,
    }

    impl SinkBox {
        fn new(sink: NvDirectEventSink) -> Box<Self> {
            Box::new(Self {
                mu: Mutex::new((true, sink)),
            })
        }

        fn set(&self, next: NvDirectEventSink) {
            let mut g = self.mu.lock().unwrap_or_else(|e| e.into_inner());
            if g.0 {
                g.1 = next;
            }
        }

        fn invalidate(&self) {
            let mut g = self.mu.lock().unwrap_or_else(|e| e.into_inner());
            g.0 = false;
            g.1 = super::NULL_DIRECT_EVENT_SINK;
        }

        fn snapshot(&self) -> Option<NvDirectEventSink> {
            let g = self.mu.lock().unwrap_or_else(|e| e.into_inner());
            (g.0 && g.1.emit_fn.is_some()).then_some(g.1)
        }
    }

    unsafe extern "C" fn on_displays_changed(
        ctx: *mut c_void,
        displays: *const RawDisplayInfo,
        count: usize,
    ) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is a live `SinkBox` until `nv_as_apple_rs_core_destroy` finishes.
        let sink_box = unsafe { &*(ctx as *const SinkBox) };
        let Some(sink) = sink_box.snapshot() else {
            return;
        };
        let list = if !displays.is_null() && count > 0 {
            // SAFETY: Core guarantees `displays` is valid for `count` elements during callback.
            unsafe { core::slice::from_raw_parts(displays, count) }
                .iter()
                .map(|r| r.into_display_info())
                .collect()
        } else {
            Vec::new()
        };
        let _ = emit_app_scene_displays_changed(sink, SurfaceToken::NULL, list);
    }

    fn make_callbacks(ctx: *mut c_void) -> RawCallbacks {
        RawCallbacks {
            ctx,
            on_displays_changed: Some(on_displays_changed),
            on_flyout_dismissed: None,
        }
    }

    fn status_to_result(rc: i32) -> Result<(), ServiceError> {
        match rc {
            0 => Ok(()),
            -2 => Err(ServiceError::Unsupported),
            -4 => Err(ServiceError::InvalidArg("invalid app-scene argument".into())),
            _ => Err(ServiceError::InternalError(format!("apple app-scene error {rc}"))),
        }
    }

    pub struct NativeAppScenePlatform {
        core: *mut c_void,
        sink_box: Box<SinkBox>,
    }

    // SAFETY: Canonical Apple core marshals AppKit mutations to the main thread and locks callbacks.
    unsafe impl Send for NativeAppScenePlatform {}
    // SAFETY: All entry points synchronize internally.
    unsafe impl Sync for NativeAppScenePlatform {}

    impl std::fmt::Debug for NativeAppScenePlatform {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("NativeAppScenePlatform").finish()
        }
    }

    impl Drop for NativeAppScenePlatform {
        fn drop(&mut self) {
            self.sink_box.invalidate();
            if !self.core.is_null() {
                // SAFETY: Stops observers and clears callbacks before `sink_box` drops.
                unsafe { nv_as_apple_rs_core_destroy(self.core) };
                self.core = core::ptr::null_mut();
            }
        }
    }

    impl NativeAppScenePlatform {
        pub fn new(event_sink: NvDirectEventSink) -> Self {
            let sink_box = SinkBox::new(event_sink);
            let ctx = (&*sink_box as *const SinkBox).cast::<c_void>().cast_mut();
            // SAFETY: `ctx` points to heap-allocated `sink_box` kept alive until after destroy.
            let core = unsafe { nv_as_apple_rs_core_create(make_callbacks(ctx)) };
            Self { core, sink_box }
        }

        pub fn set_event_sink(&self, sink: NvDirectEventSink) {
            self.sink_box.set(sink);
            if !self.core.is_null() {
                let ctx = (&*self.sink_box as *const SinkBox).cast::<c_void>().cast_mut();
                // SAFETY: `self.core` and `self.sink_box` are live.
                unsafe { nv_as_apple_rs_core_set_callbacks(self.core, make_callbacks(ctx)) };
            }
        }

        pub fn capabilities(&self) -> AppSceneCapabilities {
            let mut raw = RawCapabilities::default();
            // SAFETY: Valid mutable pointer to POD struct.
            unsafe { nv_as_apple_rs_capabilities(&mut raw) };
            AppSceneCapabilities {
                supports_multi_surface: raw.supports_multi_surface != 0,
                supports_accessory_mode: raw.supports_accessory_mode != 0,
                supports_anchored_flyout: raw.supports_anchored_flyout != 0,
                supports_status_item_anchor: raw.supports_status_item_anchor != 0,
                supports_global_positioning: raw.supports_global_positioning != 0,
                supports_sheet: raw.supports_sheet != 0,
                supports_pip: raw.supports_pip != 0,
                supports_backdrop_material: raw.supports_backdrop_material != 0,
                supports_app_badge: raw.supports_app_badge != 0,
                reserved0: 0,
                reserved1: 0,
                reserved2: 0,
            }
        }

        pub fn set_app_presence(
            &self,
            presence: AppPresence,
            has_promoting_window: bool,
        ) -> Result<(), ServiceError> {
            // SAFETY: `self.core` is valid (or null-safe in core).
            let rc = unsafe {
                nv_as_apple_rs_set_presence(
                    self.core,
                    presence as u8,
                    u8::from(has_promoting_window),
                )
            };
            status_to_result(rc)
        }

        pub fn activation_policy(&self) -> u8 {
            // SAFETY: Queries `NSApp.activationPolicy` on main thread.
            unsafe { nv_as_apple_rs_activation_policy() }
        }

        pub fn set_app_badge(&self, label: Option<&str>) -> Result<(), ServiceError> {
            let (has, ptr, len) = match label {
                Some(s) => (1u8, s.as_ptr(), s.len()),
                None => (0u8, core::ptr::null(), 0usize),
            };
            // SAFETY: `ptr` is valid for `len` bytes for the synchronous call.
            let rc = unsafe { nv_as_apple_rs_set_badge(self.core, has, ptr, len) };
            status_to_result(rc)
        }

        pub fn get_app_badge(&self) -> Option<String> {
            unsafe extern "C" fn collect(ctx: *mut c_void, ptr: *const u8, len: usize) {
                if ctx.is_null() || ptr.is_null() || len == 0 {
                    return;
                }
                // SAFETY: `ctx` is a valid `&mut String` for the synchronous callback.
                let out = unsafe { &mut *(ctx as *mut String) };
                // SAFETY: `ptr` is valid UTF-8 for `len` bytes.
                let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
                out.push_str(&String::from_utf8_lossy(bytes));
            }
            let mut buf = String::new();
            // SAFETY: Synchronous callback writing into `buf`.
            let present = unsafe {
                nv_as_apple_rs_get_badge(Some(collect), (&mut buf as *mut String).cast())
            };
            (present != 0 && !buf.is_empty()).then_some(buf)
        }

        pub fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> {
            let mut buf = [RawDisplayInfo::default(); 16];
            // SAFETY: Valid writable buffer of 16 elements.
            let total = unsafe { nv_as_apple_rs_list_displays(buf.as_mut_ptr(), buf.len()) };
            if total == 0 {
                return Ok(Vec::new());
            }
            if total <= buf.len() {
                return Ok(buf[..total].iter().map(|r| r.into_display_info()).collect());
            }
            let mut heap = vec![RawDisplayInfo::default(); total];
            // SAFETY: Valid writable heap buffer of `total` elements.
            let n = unsafe { nv_as_apple_rs_list_displays(heap.as_mut_ptr(), heap.len()) };
            let count = n.min(heap.len());
            Ok(heap[..count].iter().map(|r| r.into_display_info()).collect())
        }

        /// Configures a live `NSWindow*` (e.g. `winit` window) for flyout/floating-panel use.
        ///
        /// # Safety
        /// `ns_window` must be null or a live Objective-C `NSWindow*` pointer.
        pub unsafe fn configure_nswindow_for_flyout(
            &self,
            ns_window: *mut c_void,
            material: SurfaceMaterial,
            follow_active_space: bool,
            is_floating_panel: bool,
        ) {
            if ns_window.is_null() {
                return;
            }
            // SAFETY: Caller guarantees `ns_window` is a valid `NSWindow*`.
            unsafe {
                nv_as_apple_rs_configure_nswindow_for_flyout(
                    ns_window,
                    material as u8,
                    u8::from(follow_active_space),
                    u8::from(is_floating_panel),
                );
            }
        }

        /// Moves and resizes a live `NSWindow*` using NV top-left logical screen coordinates.
        ///
        /// # Safety
        /// `ns_window` must be null or a live Objective-C `NSWindow*` pointer.
        pub unsafe fn set_nswindow_position_top_left(
            &self,
            ns_window: *mut c_void,
            x: f32,
            y: f32,
            width: f32,
            height: f32,
        ) {
            if ns_window.is_null() {
                return;
            }
            // SAFETY: Caller guarantees `ns_window` is a valid `NSWindow*`.
            unsafe {
                nv_as_apple_rs_set_nswindow_position_top_left(ns_window, x, y, width, height);
            }
        }

        /// Resolves the owning `NSWindow*` for a live `NSView*` (e.g. `AppKitWindowHandle`).
        ///
        /// # Safety
        /// `ns_view` must be null or a live Objective-C `NSView*` pointer.
        pub unsafe fn nswindow_from_nsview(&self, ns_view: *mut c_void) -> *mut c_void {
            if ns_view.is_null() {
                return core::ptr::null_mut();
            }
            // SAFETY: Caller guarantees `ns_view` is a valid `NSView*`.
            unsafe { nv_as_apple_rs_nswindow_from_nsview(ns_view) }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
mod platform {
    use std::ffi::c_void;

    use nativeview_abi::NvDirectEventSink;
    use nativeview_host_services::ServiceError;

    use crate::{AppPresence, AppSceneCapabilities, DisplayInfo, SurfaceMaterial};

    #[derive(Debug)]
    pub struct NativeAppScenePlatform;

    impl NativeAppScenePlatform {
        pub fn new(_event_sink: NvDirectEventSink) -> Self {
            Self
        }

        pub fn set_event_sink(&self, _sink: NvDirectEventSink) {}

        pub fn capabilities(&self) -> AppSceneCapabilities {
            AppSceneCapabilities {
                supports_multi_surface: true,
                supports_accessory_mode: false,
                supports_anchored_flyout: true,
                supports_status_item_anchor: false,
                supports_global_positioning: true,
                supports_sheet: false,
                supports_pip: true,
                supports_backdrop_material: false,
                supports_app_badge: false,
                reserved0: 0,
                reserved1: 0,
                reserved2: 0,
            }
        }

        pub fn set_app_presence(
            &self,
            _presence: AppPresence,
            _has_promoting_window: bool,
        ) -> Result<(), ServiceError> {
            Ok(())
        }

        pub fn activation_policy(&self) -> u8 {
            255
        }

        pub fn set_app_badge(&self, _label: Option<&str>) -> Result<(), ServiceError> {
            Err(ServiceError::Unsupported)
        }

        pub fn get_app_badge(&self) -> Option<String> {
            None
        }

        pub fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> {
            Ok(Vec::new())
        }

        /// # Safety
        /// No-op on non-Apple targets.
        pub unsafe fn configure_nswindow_for_flyout(
            &self,
            _ns_window: *mut c_void,
            _material: SurfaceMaterial,
            _follow_active_space: bool,
            _is_floating_panel: bool,
        ) {
        }

        /// # Safety
        /// No-op on non-Apple targets.
        pub unsafe fn set_nswindow_position_top_left(
            &self,
            _ns_window: *mut c_void,
            _x: f32,
            _y: f32,
            _width: f32,
            _height: f32,
        ) {
        }

        /// # Safety
        /// Always returns null on non-Apple targets.
        pub unsafe fn nswindow_from_nsview(&self, _ns_view: *mut c_void) -> *mut c_void {
            core::ptr::null_mut()
        }
    }
}

pub use platform::NativeAppScenePlatform;

/// Convenience constructor for [`NativeAppScenePlatform`] with a null event sink.
impl Default for NativeAppScenePlatform {
    fn default() -> Self {
        Self::new(NULL_DIRECT_EVENT_SINK)
    }
}

/// Checks if `NativeAppScenePlatform` supports Apple macOS presence & badges on this target.
#[inline]
pub fn native_capabilities() -> AppSceneCapabilities {
    let p = NativeAppScenePlatform::new(NULL_DIRECT_EVENT_SINK);
    p.capabilities()
}

/// Helper converting an `AppPresence` + optional badge/display queries directly (tests/hosts).
pub fn default_presence_token() -> SurfaceToken {
    SurfaceToken::NULL
}
