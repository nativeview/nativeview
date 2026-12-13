//! Safe Rust binding to the single-source C11 macOS Hyper-Fast Launch core
//! (`packages/core/host-cxx/apple/fast_launch.m`).

use std::path::Path;

#[cfg(target_os = "macos")]
use nativeview_abi::ColorScheme;
use nativeview_backend_skia::PixelBuffer;
#[cfg(target_os = "macos")]
use nativeview_interop::AppPresence;
use winit::window::{Window, WindowAttributes};

use crate::DesktopPreviewOptions;

/// High-resolution `CLOCK_UPTIME_RAW` timestamp in nanoseconds (`0` on non-macOS).
#[cfg(target_os = "macos")]
pub fn now_ns() -> u64 {
    // SAFETY: pure monotonic clock query in `fast_launch.m`.
    unsafe { ffi::nv_macos_fast_launch_now_ns() }
}

/// High-resolution monotonic timestamp stub on non-macOS targets.
#[cfg(not(target_os = "macos"))]
pub fn now_ns() -> u64 {
    0
}

#[cfg(target_os = "macos")]
mod ffi {
    use core::ffi::{c_char, c_void};

    pub const PIXELS_NONE: u8 = 0;
    pub const PIXELS_RGBA8_PREMUL: u8 = 2;
    pub const THEME_SYSTEM: u8 = 0;
    pub const THEME_LIGHT: u8 = 1;
    pub const THEME_DARK: u8 = 2;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct NvMacosFastLaunchRect {
        pub content_x: f64,
        pub content_y: f64,
        pub content_w: f64,
        pub content_h: f64,
        pub frame_x: f64,
        pub frame_y: f64,
        pub frame_w: f64,
        pub frame_h: f64,
        pub skylight_x: f64,
        pub skylight_y: f64,
        pub titlebar_h: f64,
        pub display_scale: f64,
        pub valid: u8,
        pub skylight_active: u8,
        pub snapshot_hit: u8,
        pub dark_mode: u8,
    }

    #[repr(C)]
    pub struct NvMacosFastLaunchConfig {
        pub content_width: i32,
        pub content_height: i32,
        pub disable_fast_launch: u8,
        pub headless: u8,
        pub theme: u8,
        pub initial_pixel_format: u8,
        pub frame0_path: *const c_char,
        pub app_build_id: u64,
        pub env_hash: u64,
        pub initial_pixels: *const u8,
        pub initial_pixels_w: u32,
        pub initial_pixels_h: u32,
        pub initial_pixels_bpr: u32,
        pub process_start_ns: u64,
    }

    unsafe extern "C" {
        pub fn nv_macos_fast_launch_now_ns() -> u64;
        pub fn nv_macos_fast_launch_begin(config: *const NvMacosFastLaunchConfig) -> *mut c_void;
        pub fn nv_macos_fast_launch_is_enabled(handle: *mut c_void) -> bool;
        pub fn nv_macos_fast_launch_planned_rect(handle: *mut c_void) -> NvMacosFastLaunchRect;
        pub fn nv_macos_fast_launch_prepare_window(handle: *mut c_void, ns_window: *mut c_void);
        pub fn nv_macos_fast_launch_handoff(handle: *mut c_void, ns_window: *mut c_void, activate: bool);
        pub fn nv_macos_fast_launch_complete_deferred_init(handle: *mut c_void);
        pub fn nv_macos_fast_launch_save_snapshot(
            frame0_path: *const c_char,
            pixels: *const u8,
            px_w: u32,
            px_h: u32,
            bytes_per_row: u32,
            pixel_format: u8,
            content_w_dips: i32,
            content_h_dips: i32,
            scale: f32,
            titlebar_h: f32,
            app_build_id: u64,
            env_hash: u64,
            dark_mode: bool,
            ns_window: *mut c_void,
        ) -> bool;
        pub fn nv_macos_fast_launch_trace(handle: *mut c_void, label: *const c_char);
        pub fn nv_macos_fast_launch_destroy(handle: *mut c_void);
    }
}

#[cfg(target_os = "macos")]
fn ns_window_obj(window: &Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    use objc2_app_kit::NSView;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return None };
    // SAFETY: `ns_view` is a live `NSView` owned by `window` on the main thread.
    let ns_view = unsafe { &*appkit.ns_view.as_ptr().cast::<NSView>() };
    ns_view.window()
}

#[cfg(target_os = "macos")]
fn ns_window_ptr(window: &Window) -> *mut core::ffi::c_void {
    use objc2::rc::Retained;
    ns_window_obj(window).map_or(core::ptr::null_mut(), |w| Retained::as_ptr(&w) as *mut core::ffi::c_void)
}

std::thread_local! {
    static EARLY_FAST_LAUNCH: core::cell::RefCell<Option<MacosFastLaunch>> = const { core::cell::RefCell::new(None) };
}

/// RAII guard for an early-started fast-launch session prior to host service initialization.
/// Cleans up any SkyLight window if the caller exits before [`crate::DesktopWindowHost`] adopts it.
pub struct FastLaunchGuard(());

impl Drop for FastLaunchGuard {
    fn drop(&mut self) {
        EARLY_FAST_LAUNCH.with(|slot| {
            let _ = slot.borrow_mut().take();
        });
    }
}

/// Starts the macOS Hyper-Fast Launch pipeline early (before heavy host-service or dylib init).
/// The returned guard ensures cleanup if windowed execution never starts.
pub fn prestart_fast_launch(options: &DesktopPreviewOptions) -> FastLaunchGuard {
    let fl = MacosFastLaunch::begin(options, None);
    EARLY_FAST_LAUNCH.with(|slot| {
        *slot.borrow_mut() = Some(fl);
    });
    FastLaunchGuard(())
}

/// RAII handle to the shared macOS Hyper-Fast Launch session (no-op on non-macOS).
pub(crate) struct MacosFastLaunch {
    #[cfg(target_os = "macos")]
    handle: *mut core::ffi::c_void,
    #[cfg(target_os = "macos")]
    handed_off: core::cell::Cell<bool>,
}

impl MacosFastLaunch {
    /// Starts Phases 0-2 before `EventLoop::with_user_event().build()`.
    pub(crate) fn begin(options: &DesktopPreviewOptions, prewarmed: Option<&PixelBuffer>) -> Self {
        #[cfg(target_os = "macos")]
        {
            use std::ffi::CString;

            let c_frame0 = options
                .frame0_path
                .as_ref()
                .and_then(|p| p.to_str())
                .and_then(|s| CString::new(s).ok());
            let rgba_owned = prewarmed
                .filter(|b| b.width() > 0 && b.height() > 0)
                .map(|b| (b.to_rgba8(), b.width(), b.height()));
            let (pix_ptr, pix_w, pix_h, pix_bpr, pix_fmt) = match &rgba_owned {
                Some((buf, w, h)) => (buf.as_ptr(), *w, *h, *w * 4, ffi::PIXELS_RGBA8_PREMUL),
                None => (core::ptr::null(), 0, 0, 0, ffi::PIXELS_NONE),
            };
            let theme = match options.initial_color_scheme {
                Some(ColorScheme::Light) => ffi::THEME_LIGHT,
                Some(ColorScheme::Dark) => ffi::THEME_DARK,
                None => ffi::THEME_SYSTEM,
            };
            let cfg = ffi::NvMacosFastLaunchConfig {
                content_width: options.width.round().max(1.0) as i32,
                content_height: options.height.round().max(1.0) as i32,
                disable_fast_launch: u8::from(options.disable_fast_launch),
                headless: u8::from(options.presence != AppPresence::Standard),
                theme,
                initial_pixel_format: pix_fmt,
                frame0_path: c_frame0.as_ref().map_or(core::ptr::null(), |s| s.as_ptr()),
                app_build_id: 0,
                env_hash: 0,
                initial_pixels: pix_ptr,
                initial_pixels_w: pix_w,
                initial_pixels_h: pix_h,
                initial_pixels_bpr: pix_bpr,
                process_start_ns: options.fast_launch_start_ns,
            };
            // SAFETY: `cfg` and its borrowed slices stay alive across the synchronous C call.
            let handle = unsafe { ffi::nv_macos_fast_launch_begin(&cfg) };
            Self { handle, handed_off: core::cell::Cell::new(false) }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (options, prewarmed);
            Self {}
        }
    }

    /// Adopts an early-started session from [`prestart_fast_launch`] or begins a new one.
    pub(crate) fn take_or_begin(options: &DesktopPreviewOptions, prewarmed: Option<&PixelBuffer>) -> Self {
        if let Some(existing) = EARLY_FAST_LAUNCH.with(|slot| slot.borrow_mut().take()) {
            return existing;
        }
        Self::begin(options, prewarmed)
    }

    pub(crate) fn is_awaiting_handoff(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            // SAFETY: `self.handle` is owned by `Self` until `Drop`.
            !self.handed_off.get()
                && !self.handle.is_null()
                && unsafe { ffi::nv_macos_fast_launch_is_enabled(self.handle) }
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub(crate) fn apply_planned_position(&self, attrs: WindowAttributes) -> WindowAttributes {
        #[cfg(target_os = "macos")]
        {
            if !self.handle.is_null() {
                // SAFETY: `self.handle` is valid for the lifetime of `Self`.
                let rect = unsafe { ffi::nv_macos_fast_launch_planned_rect(self.handle) };
                if rect.valid != 0 {
                    return attrs.with_position(winit::dpi::LogicalPosition::new(
                        rect.skylight_x,
                        rect.skylight_y + rect.titlebar_h,
                    ));
                }
            }
        }
        attrs
    }

    pub(crate) fn prepare_window(&self, window: &Window, align_to_planned: bool) {
        #[cfg(target_os = "macos")]
        {
            if !self.handle.is_null() {
                if let Some(ns_win) = ns_window_obj(window) {
                    if align_to_planned {
                        // SAFETY: `self.handle` is valid for the lifetime of `Self`.
                        let rect = unsafe { ffi::nv_macos_fast_launch_planned_rect(self.handle) };
                        if rect.valid != 0 {
                            ns_win.setFrameOrigin(objc2_foundation::NSPoint::new(
                                rect.frame_x,
                                rect.frame_y,
                            ));
                        }
                    }
                    let ptr = objc2::rc::Retained::as_ptr(&ns_win) as *mut core::ffi::c_void;
                    // SAFETY: `ptr` is a live `NSWindow*` on the main thread.
                    unsafe { ffi::nv_macos_fast_launch_prepare_window(self.handle, ptr) };
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, align_to_planned);
        }
    }

    pub(crate) fn handoff(&self, window: &Window, activate: bool) {
        #[cfg(target_os = "macos")]
        {
            self.handed_off.set(true);
            if !self.handle.is_null() {
                let ns_win = ns_window_ptr(window);
                // SAFETY: `ns_win` is a live `NSWindow*` on the main thread.
                unsafe {
                    ffi::nv_macos_fast_launch_handoff(self.handle, ns_win, activate);
                    ffi::nv_macos_fast_launch_complete_deferred_init(self.handle);
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, activate);
        }
    }

    pub(crate) fn complete_deferred_init(&self) {
        #[cfg(target_os = "macos")]
        {
            self.handed_off.set(true);
            if !self.handle.is_null() {
                // SAFETY: idempotent main-thread completion call.
                unsafe { ffi::nv_macos_fast_launch_complete_deferred_init(self.handle) };
            }
        }
    }

    pub(crate) fn trace(&self, label: &core::ffi::CStr) {
        #[cfg(target_os = "macos")]
        if !self.handle.is_null() {
            // SAFETY: `label` is a valid NUL-terminated C string.
            unsafe { ffi::nv_macos_fast_launch_trace(self.handle, label.as_ptr()) };
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = label;
        }
    }
}

impl Drop for MacosFastLaunch {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if !self.handle.is_null() {
            let h = core::mem::replace(&mut self.handle, core::ptr::null_mut());
            // SAFETY: `h` was allocated by `nv_macos_fast_launch_begin` and is destroyed once.
            unsafe { ffi::nv_macos_fast_launch_destroy(h) };
        }
    }
}

/// Atomically persists `<frame0_path>.snap` alongside `frame0.nv02` on macOS.
pub(crate) fn save_frame0_snapshot(
    frame0_path: &Path,
    buf: &PixelBuffer,
    content_w_dips: f32,
    content_h_dips: f32,
    scale: f32,
    dark_mode: bool,
    window: Option<&Window>,
) {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;

        let (px_w, px_h) = (buf.width(), buf.height());
        if px_w == 0 || px_h == 0 {
            return;
        }
        let Some(c_path) = frame0_path.to_str().and_then(|s| CString::new(s).ok()) else {
            return;
        };
        let rgba = buf.to_rgba8();
        let ns_win = window.map_or(core::ptr::null_mut(), ns_window_ptr);
        // SAFETY: `rgba` and `c_path` stay alive for the duration of the C call.
        unsafe {
            let _ = ffi::nv_macos_fast_launch_save_snapshot(
                c_path.as_ptr(),
                rgba.as_ptr(),
                px_w,
                px_h,
                px_w * 4,
                ffi::PIXELS_RGBA8_PREMUL,
                content_w_dips.round().max(1.0) as i32,
                content_h_dips.round().max(1.0) as i32,
                scale,
                0.0,
                0,
                0,
                dark_mode,
                ns_win,
            );
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (frame0_path, buf, content_w_dips, content_h_dips, scale, dark_mode, window);
    }
}
