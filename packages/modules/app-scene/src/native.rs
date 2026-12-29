//! Canonical native OS `app-scene` primitives compiled via `build.rs` (`[INV:os-module-single-source]`).
//!
//! - **macOS / iOS**: delegates directly to the single canonical ARC Objective-C core
//!   (`apple/Sources/NativeViewAppSceneAppleCore/core.m`, symbols namespaced under
//!   `NV_APP_SCENE_APPLE_RUST_BUILD=1`).
//! - **Windows and Linux**: use the same taskbar and launcher cores as the C++ hosts.

use nativeview_abi::NvDirectEventSink;

use crate::AppSceneCapabilities;

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", nv_linux_gio))]
struct Progress {
    visible: u8,
    #[cfg(not(nv_linux_gio))]
    busy: u8,
    failed: u8,
    #[cfg(not(nv_linux_gio))]
    paused: u8,
    percent: u8,
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", nv_linux_gio))]
impl From<crate::AppProgress> for Progress {
    fn from(progress: crate::AppProgress) -> Self {
        use crate::AppProgress::{Clear, Error, Indeterminate, Normal, Warning};
        Self {
            visible: u8::from(progress != Clear),
            #[cfg(not(nv_linux_gio))]
            busy: u8::from(progress == Indeterminate),
            failed: u8::from(matches!(progress, Error(_))),
            #[cfg(not(nv_linux_gio))]
            paused: u8::from(matches!(progress, Warning(_))),
            percent: match progress.clamped() {
                Normal(n) | Warning(n) | Error(n) => n,
                Clear | Indeterminate => 0,
            },
        }
    }
}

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
        supports_multi_surface: u8, supports_accessory_mode: u8, supports_anchored_flyout: u8,
        supports_status_item_anchor: u8, supports_global_positioning: u8, supports_sheet: u8,
        supports_pip: u8, supports_backdrop_material: u8, supports_app_badge: u8,
        reserved0: u8, reserved1: u8, reserved2: u8,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RawDisplayInfo {
        display_id: u32,
        bounds_x: f32, bounds_y: f32, bounds_width: f32, bounds_height: f32,
        work_x: f32, work_y: f32, work_width: f32, work_height: f32,
        scale_factor: f32, is_primary: u8, reserved0: u8, reserved1: u8, reserved2: u8,
    }

    impl RawDisplayInfo {
        fn into_display_info(self) -> DisplayInfo {
            DisplayInfo {
                display_id: self.display_id, bounds_x: self.bounds_x, bounds_y: self.bounds_y,
                bounds_width: self.bounds_width, bounds_height: self.bounds_height,
                work_x: self.work_x, work_y: self.work_y, work_width: self.work_width, work_height: self.work_height,
                scale_factor: self.scale_factor, is_primary: self.is_primary != 0,
                reserved0: 0, reserved1: 0, reserved2: 0,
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
        fn nv_as_apple_rs_set_presence(core: *mut c_void, presence: u8, has_promoting_window: u8) -> i32;
        fn nv_as_apple_rs_activation_policy() -> u8;
        fn nv_as_apple_rs_set_progress(core: *mut c_void, visible: u8, busy: u8, failed: u8, paused: u8, percent: u8);
        fn nv_as_apple_rs_set_badge(core: *mut c_void, has_label: u8, label: *const u8, label_len: usize) -> i32;
        fn nv_as_apple_rs_get_badge(cb: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>, ctx: *mut c_void) -> u8;
        fn nv_as_apple_rs_list_displays(out_buf: *mut RawDisplayInfo, cap: usize) -> usize;
        fn nv_as_apple_rs_configure_nswindow_for_flyout(ns_window: *mut c_void, material: u8, follow_active_space: u8, is_floating_panel: u8);
        fn nv_as_apple_rs_set_nswindow_position_top_left(ns_window: *mut c_void, x: f32, y: f32, width: f32, height: f32);
        fn nv_as_apple_rs_apply_nswindow_morph(ns_window: *mut c_void, x: f32, y: f32, width: f32, height: f32, corner_radius: f32, vibrancy_alpha: f32);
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
                supports_multi_surface: raw.supports_multi_surface != 0, supports_accessory_mode: raw.supports_accessory_mode != 0,
                supports_anchored_flyout: raw.supports_anchored_flyout != 0, supports_status_item_anchor: raw.supports_status_item_anchor != 0,
                supports_global_positioning: raw.supports_global_positioning != 0, supports_sheet: raw.supports_sheet != 0,
                supports_pip: raw.supports_pip != 0, supports_backdrop_material: raw.supports_backdrop_material != 0,
                supports_app_badge: raw.supports_app_badge != 0, reserved0: 0, reserved1: 0, reserved2: 0,
            }
        }

        pub fn set_app_presence(&self, presence: AppPresence, has_promoting_window: bool) -> Result<(), ServiceError> {
            // SAFETY: `self.core` is valid (or null-safe in core).
            status_to_result(unsafe { nv_as_apple_rs_set_presence(self.core, presence as u8, u8::from(has_promoting_window)) })
        }

        pub fn activation_policy(&self) -> u8 {
            // SAFETY: Queries `NSApp.activationPolicy` on main thread.
            unsafe { nv_as_apple_rs_activation_policy() }
        }

        pub fn set_app_progress(&self, progress: crate::AppProgress) {
            let p = super::Progress::from(progress);
            // SAFETY: The core retains its state until the queued main-thread update completes.
            unsafe { nv_as_apple_rs_set_progress(self.core, p.visible, p.busy, p.failed, p.paused, p.percent) };
        }

        pub fn set_app_badge(&self, label: Option<&str>) -> Result<(), ServiceError> {
            let (has, ptr, len) = match label { Some(s) => (1u8, s.as_ptr(), s.len()), None => (0u8, core::ptr::null(), 0usize) };
            // SAFETY: `ptr` is valid for `len` bytes for the synchronous call.
            status_to_result(unsafe { nv_as_apple_rs_set_badge(self.core, has, ptr, len) })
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
        pub unsafe fn configure_nswindow_for_flyout(&self, ns_window: *mut c_void, material: SurfaceMaterial, follow_active_space: bool, is_floating_panel: bool) {
            if !ns_window.is_null() {
                // SAFETY: Caller guarantees `ns_window` is a valid `NSWindow*`.
                unsafe { nv_as_apple_rs_configure_nswindow_for_flyout(ns_window, material as u8, u8::from(follow_active_space), u8::from(is_floating_panel)); }
            }
        }

        /// Applies one morph frame (bounds, continuous corner radius, vibrancy alpha) to an `NSWindow*`.
        ///
        /// # Safety
        /// `ns_window` must be null or a live Objective-C `NSWindow*` pointer.
        pub unsafe fn apply_flyout_morph(&self, ns_window: *mut c_void, frame: crate::MorphFrame) {
            if !ns_window.is_null() {
                // SAFETY: Caller guarantees `ns_window` is a valid `NSWindow*`.
                unsafe { nv_as_apple_rs_apply_nswindow_morph(ns_window, frame.bounds.x, frame.bounds.y, frame.bounds.width, frame.bounds.height, frame.corner_radius, frame.vibrancy_alpha); }
            }
        }

        /// Moves and resizes a live `NSWindow*` using NV top-left logical screen coordinates.
        ///
        /// # Safety
        /// `ns_window` must be null or a live Objective-C `NSWindow*` pointer.
        pub unsafe fn set_nswindow_position_top_left(&self, ns_window: *mut c_void, x: f32, y: f32, width: f32, height: f32) {
            if !ns_window.is_null() {
                // SAFETY: Caller guarantees `ns_window` is a valid `NSWindow*`.
                unsafe { nv_as_apple_rs_set_nswindow_position_top_left(ns_window, x, y, width, height); }
            }
        }

        /// Resolves the owning `NSWindow*` for a live `NSView*` (e.g. `AppKitWindowHandle`).
        ///
        /// # Safety
        /// `ns_view` must be null or a live Objective-C `NSView*` pointer.
        pub unsafe fn nswindow_from_nsview(&self, ns_view: *mut c_void) -> *mut c_void {
            // SAFETY: Caller guarantees `ns_view` is null or a valid `NSView*`.
            if ns_view.is_null() { core::ptr::null_mut() } else { unsafe { nv_as_apple_rs_nswindow_from_nsview(ns_view) } }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
mod platform {
    use std::ffi::c_void;

    use nativeview_abi::NvDirectEventSink;
    use nativeview_host_services::ServiceError;

    use crate::{AppPresence, AppSceneCapabilities, DisplayInfo, SurfaceMaterial};

    #[cfg(target_os = "windows")]
    unsafe extern "C" {
        fn nv_as_win_rs_core_create() -> *mut c_void;
        fn nv_as_win_rs_core_destroy(core: *mut c_void);
        fn nv_as_win_rs_set_owner_hwnd(core: *mut c_void, hwnd: *mut c_void);
        fn nv_as_win_rs_set_progress(
            core: *mut c_void, visible: u8, busy: u8, failed: u8, paused: u8, percent: u8,
        );
        fn nv_as_win_rs_apply_flyout_morph(
            hwnd: *mut c_void, lx: f32, ly: f32, lw: f32, lh: f32, corner_radius: f32, vibrancy_alpha: f32,
        ) -> i32;
    }

    #[cfg(nv_linux_gio)]
    unsafe extern "C" {
        fn nv_as_linux_rs_set_progress(uri: *const std::ffi::c_char, visible: u8, failed: u8, percent: u8);
    }

    #[derive(Debug)]
    pub struct NativeAppScenePlatform {
        #[cfg(target_os = "windows")]
        core: *mut c_void,
        #[cfg(nv_linux_gio)]
        active: std::sync::atomic::AtomicBool,
    }

    #[cfg(target_os = "windows")]
    // SAFETY: The core synchronizes updates and posts work to its owning UI thread.
    unsafe impl Send for NativeAppScenePlatform {}
    #[cfg(target_os = "windows")]
    // SAFETY: The core protects shared state with a critical section.
    unsafe impl Sync for NativeAppScenePlatform {}

    #[cfg(any(target_os = "windows", nv_linux_gio))]
    impl Drop for NativeAppScenePlatform {
        fn drop(&mut self) {
            #[cfg(target_os = "windows")]
            // SAFETY: Last owner. UI-thread teardown clears progress before releasing COM.
            unsafe { nv_as_win_rs_core_destroy(self.core) };
            #[cfg(nv_linux_gio)]
            if *self.active.get_mut() {
                self.set_app_progress(crate::AppProgress::Clear);
            }
        }
    }

    impl NativeAppScenePlatform {
        pub fn new(_event_sink: NvDirectEventSink) -> Self {
            Self {
                #[cfg(target_os = "windows")]
                // SAFETY: The returned core is exclusively owned until Drop.
                core: unsafe { nv_as_win_rs_core_create() },
                #[cfg(nv_linux_gio)]
                active: std::sync::atomic::AtomicBool::new(false),
            }
        }

        #[cfg(target_os = "windows")]
        pub fn set_owner_hwnd(&self, hwnd: isize) {
            // SAFETY: The core treats HWND as an opaque OS handle and checks it before use.
            unsafe { nv_as_win_rs_set_owner_hwnd(self.core, hwnd as *mut c_void) };
        }

        pub fn set_app_progress(&self, progress: crate::AppProgress) {
            #[cfg(target_os = "windows")]
            {
                let p = super::Progress::from(progress);
                // SAFETY: The core snapshots all values before returning.
                unsafe { nv_as_win_rs_set_progress(self.core, p.visible, p.busy, p.failed, p.paused, p.percent) };
            }
            #[cfg(nv_linux_gio)]
            {
                let p = super::Progress::from(progress);
                self.active.store(p.visible != 0, std::sync::atomic::Ordering::Release);
                // SAFETY: A null URI selects the desktop entry of the launching application.
                unsafe { nv_as_linux_rs_set_progress(std::ptr::null(), p.visible, p.failed, p.percent) };
            }
            #[cfg(not(any(target_os = "windows", nv_linux_gio)))]
            let _ = progress;
        }
        pub fn set_event_sink(&self, _sink: NvDirectEventSink) {}
        pub fn capabilities(&self) -> AppSceneCapabilities {
            AppSceneCapabilities {
                supports_multi_surface: true, supports_accessory_mode: false, supports_anchored_flyout: true,
                supports_status_item_anchor: false, supports_global_positioning: true, supports_sheet: false,
                supports_pip: true, supports_backdrop_material: false, supports_app_badge: false,
                reserved0: 0, reserved1: 0, reserved2: 0,
            }
        }
        pub fn set_app_presence(&self, _: AppPresence, _: bool) -> Result<(), ServiceError> { Ok(()) }
        pub fn activation_policy(&self) -> u8 { 255 }
        pub fn set_app_badge(&self, _: Option<&str>) -> Result<(), ServiceError> { Err(ServiceError::Unsupported) }
        pub fn get_app_badge(&self) -> Option<String> { None }
        pub fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> { Ok(Vec::new()) }
        /// # Safety
        /// No-op on non-Apple targets.
        pub unsafe fn configure_nswindow_for_flyout(&self, _: *mut c_void, _: SurfaceMaterial, _: bool, _: bool) {}
        /// # Safety
        /// `window_handle` must be null or a live native `HWND` on Windows.
        pub unsafe fn apply_flyout_morph(&self, window_handle: *mut c_void, frame: crate::MorphFrame) {
            #[cfg(target_os = "windows")]
            if !window_handle.is_null() {
                // SAFETY: Caller guarantees `window_handle` is a valid `HWND`.
                unsafe { let _ = nv_as_win_rs_apply_flyout_morph(window_handle, frame.bounds.x, frame.bounds.y, frame.bounds.width, frame.bounds.height, frame.corner_radius, frame.vibrancy_alpha); }
            }
            #[cfg(not(target_os = "windows"))]
            let _ = (window_handle, frame);
        }
        /// # Safety
        /// No-op on non-Apple targets.
        pub unsafe fn set_nswindow_position_top_left(&self, _: *mut c_void, _: f32, _: f32, _: f32, _: f32) {}
        /// # Safety
        /// Always returns null on non-Apple targets.
        pub unsafe fn nswindow_from_nsview(&self, _: *mut c_void) -> *mut c_void { core::ptr::null_mut() }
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

/// Maps a WinRT `InputPane.OccludedRect` (client-relative DIPs) against client `(width, height)`
/// DIPs into canonical [`nativeview_abi::KeyboardInsets`]. Only bottom-docked bands covering at
/// least [`nativeview_abi::keyboard::KEYBOARD_DOCK_MIN_WIDTH_RATIO`] of client width report visible
/// occlusion, always leaving [`nativeview_abi::KeyboardInsetFlags::OS_ADJUSTS_RESIZE`] clear.
#[must_use]
pub fn input_pane_occluded_to_insets(
    occluded_x: f32,
    occluded_y: f32,
    occluded_w: f32,
    occluded_h: f32,
    client_w_dips: f32,
    client_h_dips: f32,
) -> nativeview_abi::KeyboardInsets {
    use nativeview_abi::keyboard::{KeyboardInsetFlags, KeyboardInsets, KEYBOARD_DOCK_MIN_WIDTH_RATIO};

    if !client_w_dips.is_finite()
        || !client_h_dips.is_finite()
        || client_w_dips <= 0.0
        || client_h_dips <= 0.0
        || !occluded_x.is_finite()
        || !occluded_y.is_finite()
        || !occluded_w.is_finite()
        || !occluded_h.is_finite()
        || occluded_w <= 0.0
        || occluded_h <= 0.0
    {
        return KeyboardInsets::HIDDEN;
    }
    let x0 = occluded_x.max(0.0);
    let x1 = (occluded_x + occluded_w).min(client_w_dips);
    if x1 - x0 < client_w_dips * KEYBOARD_DOCK_MIN_WIDTH_RATIO {
        return KeyboardInsets::HIDDEN;
    }
    let y0 = occluded_y.max(0.0);
    let y1 = (occluded_y + occluded_h).min(client_h_dips);
    if y1 - y0 <= 0.5 || occluded_y + occluded_h < client_h_dips - 2.0 {
        return KeyboardInsets::HIDDEN;
    }
    let bottom_inset = (client_h_dips - y0).clamp(0.0, client_h_dips);
    if bottom_inset <= 0.5 {
        return KeyboardInsets::HIDDEN;
    }
    KeyboardInsets::new(bottom_inset, 0, KeyboardInsetFlags::VISIBLE)
}

/// RAII Win32 touch-keyboard (`IInputPaneInterop::GetForWindow`) observer delegating to the
/// single-sourced C11 core (`windows/input_pane.c`) shared with the D2D Win32 host.
/// Intentionally `!Send` so destruction always executes on the HWND's STA owner thread.
#[cfg(target_os = "windows")]
mod win_input_pane {
    use core::ffi::c_void;
    use core::marker::PhantomData;

    use nativeview_abi::KeyboardInsets;

    type CallbackBox = Box<dyn Fn(KeyboardInsets) + Send + Sync>;

    unsafe extern "C" {
        fn nv_as_win_input_pane_create(
            hwnd: *mut c_void,
            cb: extern "C" fn(*mut c_void, KeyboardInsets),
            ctx: *mut c_void,
            release_ctx: extern "C" fn(*mut c_void),
        ) -> *mut c_void;
        fn nv_as_win_input_pane_destroy(pane: *mut c_void);
    }

    extern "C" fn trampoline(ctx: *mut c_void, insets: KeyboardInsets) {
        if ctx.is_null() {
            return;
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: `nv_as_win_input_pane_create` holds a refcount on `ctx` across `trampoline`
            // and only calls `release_box` once all in-flight callbacks and the observer exit.
            let cb = unsafe { &*(ctx as *const CallbackBox) };
            cb(insets);
        }));
    }

    extern "C" fn release_box(ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: allocated by `Box::into_raw` in `attach` and released once by refcount 0.
            drop(unsafe { Box::from_raw(ctx as *mut CallbackBox) });
        }));
    }

    pub struct WinInputPaneObserver {
        raw: *mut c_void,
        _not_send: PhantomData<*const ()>,
    }

    impl WinInputPaneObserver {
        /// # Safety
        /// `hwnd` must be a live Win32 `HWND` owned by the current thread until this observer drops.
        pub unsafe fn attach<F: Fn(KeyboardInsets) + Send + Sync + 'static>(
            hwnd: *mut c_void,
            on_insets: F,
        ) -> Option<Self> {
            if hwnd.is_null() {
                return None;
            }
            let boxed: Box<CallbackBox> = Box::new(Box::new(on_insets));
            let ctx = Box::into_raw(boxed).cast::<c_void>();
            let raw = unsafe { nv_as_win_input_pane_create(hwnd, trampoline, ctx, release_box) };
            if raw.is_null() {
                return None;
            }
            Some(Self { raw, _not_send: PhantomData })
        }
    }

    impl Drop for WinInputPaneObserver {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                unsafe { nv_as_win_input_pane_destroy(self.raw) };
                self.raw = core::ptr::null_mut();
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use win_input_pane::WinInputPaneObserver;

/// Portable no-op stub for [`WinInputPaneObserver`] on non-Windows targets.
#[cfg(not(target_os = "windows"))]
pub struct WinInputPaneObserver(core::marker::PhantomData<*const ()>);

#[cfg(not(target_os = "windows"))]
impl WinInputPaneObserver {
    /// # Safety
    /// Always returns `None` on non-Windows targets.
    pub unsafe fn attach<F>(_hwnd: *mut core::ffi::c_void, _on_insets: F) -> Option<Self>
    where
        F: Fn(nativeview_abi::KeyboardInsets) + Send + Sync + 'static,
    {
        None
    }
}
