//! Native macOS zero-copy `IOSurface` CPU presenter (`CALayer.contents = ioSurface`) for
//! `hosts/skia-shell`.
//!
//! Uses a triple-buffered `IOSurface` ring (growing to 4 on WindowServer contention,
//! `kCVPixelFormatType_32BGRA`, sRGB, 64-byte aligned row stride) bound directly to a `CALayer`
//! hosted on the window's `NSView`. Skia rasterizes into an unused back `IOSurface` in one pass
//! via `render_scene_into_bgra8888_bytes`, unlocks, and commits `[layer setContents:surface]`
//! inside an action-disabled `CATransaction` so WindowServer composites straight from unified
//! memory with zero pixel copy and zero `CGImage` allocation.

use std::ffi::c_void;
use std::ptr;
use std::time::Instant;

use nve_abi::ColorRgba;
use nve_host_services::apple_objc::{cls, msg_id0, objc_msgSend, sel, with_autorelease_pool, Id, Sel};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

type CFAllocatorRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFNumberRef = *const c_void;
type CFStringRef = *const c_void;
type IOSurfaceRef = *mut c_void;

/// `kCFNumberSInt32Type` from `<CoreFoundation/CFNumber.h>`.
const K_CF_NUMBER_SINT32_TYPE: isize = 3;
/// `'BGRA'` (`kCVPixelFormatType_32BGRA`), matching Skia `ColorType::BGRA8888` on little-endian.
const PIXEL_FORMAT_BGRA8888: i32 = 0x4247_5241;
/// Cache-line / DMA row-stride alignment for Apple Silicon `IOSurface` buffers.
const ROW_STRIDE_ALIGN: usize = 64;
/// Standard triple-buffered slot count and hard cap under WindowServer contention.
const RING_BASE_SLOTS: usize = 3;
const RING_MAX_SLOTS: usize = 4;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFNumberCreate(alloc: CFAllocatorRef, ty: isize, val: *const c_void) -> CFNumberRef;
    fn CFDictionaryCreate(
        alloc: CFAllocatorRef, keys: *const *const c_void, vals: *const *const c_void,
        n: isize, k_cb: *const c_void, v_cb: *const c_void,
    ) -> CFDictionaryRef;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: CFStringRef;
}

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    static kIOSurfaceWidth: CFStringRef;
    static kIOSurfaceHeight: CFStringRef;
    static kIOSurfaceBytesPerElement: CFStringRef;
    static kIOSurfaceBytesPerRow: CFStringRef;
    static kIOSurfaceAllocSize: CFStringRef;
    static kIOSurfacePixelFormat: CFStringRef;
    static kIOSurfaceColorSpace: CFStringRef;
    fn IOSurfaceCreate(properties: CFDictionaryRef) -> IOSurfaceRef;
    fn IOSurfaceSetValue(buffer: IOSurfaceRef, key: CFStringRef, value: *const c_void);
    fn IOSurfaceLock(buffer: IOSurfaceRef, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceUnlock(buffer: IOSurfaceRef, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceGetBaseAddress(buffer: IOSurfaceRef) -> *mut c_void;
    fn IOSurfaceGetBytesPerRow(buffer: IOSurfaceRef) -> usize;
    fn IOSurfaceGetAllocSize(buffer: IOSurfaceRef) -> usize;
    fn IOSurfaceIsInUse(buffer: IOSurfaceRef) -> u8;
}

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    static kCAGravityTopLeft: Id;
}

#[inline]
unsafe fn send_void(obj: Id, s: Sel) {
    // SAFETY: Caller guarantees `obj` and `s` match a `void ()` Objective-C selector.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s);
    }
}

#[inline]
unsafe fn send_bool(obj: Id, s: Sel, v: bool) {
    // SAFETY: Caller guarantees `obj` and `s` match a `void (BOOL)` Objective-C selector.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, i8) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, i8::from(v));
    }
}

#[inline]
unsafe fn send_id(obj: Id, s: Sel, a1: Id) {
    // SAFETY: Caller guarantees `obj` and `s` match a `void (id)` Objective-C selector.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, a1);
    }
}

#[inline]
unsafe fn send_f64(obj: Id, s: Sel, v: f64) {
    // SAFETY: Caller guarantees `obj` and `s` match a `void (CGFloat)` Objective-C selector.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, f64) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, v);
    }
}

#[inline]
fn is_main_thread() -> bool {
    // SAFETY: `[NSThread isMainThread]` returns `BOOL` (`i8`).
    unsafe {
        let ns_thread = cls(b"NSThread\0");
        if ns_thread.is_null() {
            return false;
        }
        let f: unsafe extern "C" fn(Id, Sel) -> i8 = std::mem::transmute(objc_msgSend as *const ());
        f(ns_thread, sel(b"isMainThread\0")) != 0
    }
}

#[inline]
fn sanitize_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale >= 1.0 { scale } else { 1.0 }
}

#[inline]
fn aligned_row_bytes(width: u32) -> Option<usize> {
    let raw = (width as usize).checked_mul(4)?;
    raw.checked_add(ROW_STRIDE_ALIGN - 1)
        .map(|n| n & !(ROW_STRIDE_ALIGN - 1))
}

struct IoSurfaceUnlockGuard(IOSurfaceRef);

impl Drop for IoSurfaceUnlockGuard {
    fn drop(&mut self) {
        // SAFETY: `self.0` was successfully locked by `IOSurfaceLock` with options `0`.
        unsafe {
            let _ = IOSurfaceUnlock(self.0, 0, ptr::null_mut());
        }
    }
}

/// Owned macOS `IOSurfaceRef` backing a single BGRA8888 frame buffer.
struct IoSurfaceBuffer {
    raw: IOSurfaceRef,
    bytes_per_row: usize,
    alloc_size: usize,
}

impl IoSurfaceBuffer {
    fn new(width: u32, height: u32) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err(format!("invalid IOSurface dimensions {width}x{height}"));
        }
        let requested_bpr = aligned_row_bytes(width)
            .ok_or_else(|| format!("IOSurface row stride overflow for width {width}"))?;
        let requested_alloc = requested_bpr
            .checked_mul(height as usize)
            .ok_or_else(|| format!("IOSurface alloc size overflow for {width}x{height}"))?;

        let raw_values = [
            i32::try_from(width).map_err(|_| format!("IOSurface width {width} exceeds i32::MAX"))?,
            i32::try_from(height).map_err(|_| format!("IOSurface height {height} exceeds i32::MAX"))?,
            4i32,
            i32::try_from(requested_bpr).map_err(|_| format!("IOSurface bpr {requested_bpr} exceeds i32::MAX"))?,
            i32::try_from(requested_alloc).map_err(|_| format!("IOSurface alloc {requested_alloc} exceeds i32::MAX"))?,
            PIXEL_FORMAT_BGRA8888,
        ];

        // SAFETY: All `kIOSurface*` keys are CoreFoundation constants, `CFNumberCreate` values are
        // released after `CFDictionaryCreate` retains them, and `dict` is released after create.
        unsafe {
            let keys: [*const c_void; 6] = [
                kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement,
                kIOSurfaceBytesPerRow, kIOSurfaceAllocSize, kIOSurfacePixelFormat,
            ];
            let mut cf_nums: [CFNumberRef; 6] = [ptr::null(); 6];
            for (slot, val) in cf_nums.iter_mut().zip(raw_values.iter()) {
                let n = CFNumberCreate(ptr::null(), K_CF_NUMBER_SINT32_TYPE, ptr::from_ref(val).cast());
                if n.is_null() {
                    for created in cf_nums.iter().copied().filter(|p| !p.is_null()) { CFRelease(created); }
                    return Err("CFNumberCreate returned null".to_string());
                }
                *slot = n;
            }
            let dict = CFDictionaryCreate(
                ptr::null(), keys.as_ptr(), cf_nums.as_ptr(), keys.len() as isize,
                &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks,
            );
            for n in cf_nums { CFRelease(n); }
            if dict.is_null() { return Err("CFDictionaryCreate returned null".to_string()); }
            let surface = IOSurfaceCreate(dict);
            CFRelease(dict);
            if surface.is_null() {
                return Err(format!("IOSurfaceCreate returned null for {width}x{height}"));
            }
            let bytes_per_row = IOSurfaceGetBytesPerRow(surface);
            let alloc_size = IOSurfaceGetAllocSize(surface);
            if bytes_per_row < (width as usize) * 4 || alloc_size < bytes_per_row.saturating_mul(height as usize) {
                CFRelease(surface.cast());
                return Err(format!("IOSurface undersized layout (bpr={bytes_per_row}, alloc={alloc_size}) for {width}x{height}"));
            }
            if !kIOSurfaceColorSpace.is_null() && !kCGColorSpaceSRGB.is_null() {
                IOSurfaceSetValue(surface, kIOSurfaceColorSpace, kCGColorSpaceSRGB);
            }
            Ok(Self { raw: surface, bytes_per_row, alloc_size })
        }
    }

    #[inline]
    fn is_in_use(&self) -> bool {
        // SAFETY: `self.raw` is a live retained `IOSurfaceRef`.
        unsafe { IOSurfaceIsInUse(self.raw) != 0 }
    }

    #[inline]
    fn as_raw(&self) -> IOSurfaceRef {
        self.raw
    }

    fn with_locked_bytes<R>(
        &mut self,
        f: impl FnOnce(&mut [u8], usize) -> R,
    ) -> Result<R, String> {
        // SAFETY: `self.raw` is a valid `IOSurfaceRef`; `IoSurfaceUnlockGuard` guarantees a
        // matching `IOSurfaceUnlock` before returning or unwinding.
        unsafe {
            let kr = IOSurfaceLock(self.raw, 0, ptr::null_mut());
            if kr != 0 {
                return Err(format!("IOSurfaceLock failed with kern_return_t={kr}"));
            }
            let _guard = IoSurfaceUnlockGuard(self.raw);
            let base = IOSurfaceGetBaseAddress(self.raw);
            if base.is_null() {
                return Err("IOSurfaceGetBaseAddress returned null".to_string());
            }
            let bytes = std::slice::from_raw_parts_mut(base.cast::<u8>(), self.alloc_size);
            Ok(f(bytes, self.bytes_per_row))
        }
    }
}

impl Drop for IoSurfaceBuffer {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` is owned by this `IoSurfaceBuffer`.
            unsafe { CFRelease(self.raw.cast()) };
            self.raw = ptr::null_mut();
        }
    }
}

/// Triple-buffered `IOSurface` ring (growing to [`RING_MAX_SLOTS`] under contention) that never
/// overwrites `last_presented` (avoiding `CALayer.setContents:` pointer-equality no-ops & tearing).
struct IoSurfaceRing {
    slots: Vec<IoSurfaceBuffer>,
    last_presented: Option<usize>,
    width: u32,
    height: u32,
}

impl IoSurfaceRing {
    fn new() -> Self {
        Self {
            slots: Vec::with_capacity(RING_MAX_SLOTS),
            last_presented: None,
            width: 0,
            height: 0,
        }
    }

    fn ensure_size(&mut self, width: u32, height: u32) -> Result<(), String> {
        if self.width == width && self.height == height && self.slots.len() >= RING_BASE_SLOTS {
            return Ok(());
        }
        self.slots.clear();
        self.last_presented = None;
        self.width = 0;
        self.height = 0;
        for _ in 0..RING_BASE_SLOTS {
            self.slots.push(IoSurfaceBuffer::new(width, height)?);
        }
        self.width = width;
        self.height = height;
        Ok(())
    }

    fn pick_back_slot(&mut self) -> Result<usize, String> {
        let len = self.slots.len();
        if len < 2 {
            return Err("IOSurfaceRing uninitialized".to_string());
        }
        let start = self.last_presented.map_or(0, |last| (last + 1) % len);
        for offset in 0..len {
            let idx = (start + offset) % len;
            if self.last_presented != Some(idx) && !self.slots[idx].is_in_use() {
                return Ok(idx);
            }
        }
        if len < RING_MAX_SLOTS {
            self.slots.push(IoSurfaceBuffer::new(self.width, self.height)?);
            return Ok(len);
        }
        // All non-front slots are in-use at the 4-slot cap; pick the oldest non-front slot so
        // `last_presented` is never overwritten in place.
        Ok(start)
    }

    fn mark_presented(&mut self, slot: usize) {
        self.last_presented = Some(slot);
    }
}

/// Native macOS `CALayer` + triple-buffered `IOSurface` CPU presenter.
pub(crate) struct IoSurfacePresenter {
    ns_view: Id,
    layer: Id,
    ring: IoSurfaceRing,
    last_scale: f64,
    last_opaque: bool,
}

impl IoSurfacePresenter {
    pub(crate) fn new(window: &Window) -> Result<Self, String> {
        if !is_main_thread() {
            return Err("IoSurfacePresenter::new must be called on the macOS main thread".to_string());
        }
        let handle = window
            .window_handle()
            .map_err(|e| format!("window_handle: {e}"))?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return Err("expected AppKit RawWindowHandle on macOS".to_string());
        };
        let ns_view: Id = appkit.ns_view.as_ptr();
        if ns_view.is_null() {
            return Err("AppKit ns_view pointer is null".to_string());
        }
        let scale = sanitize_scale(window.scale_factor());

        with_autorelease_pool(|| {
            // SAFETY: `ns_view` is a live AppKit `NSView` on the main thread. We retain both
            // `ns_view` and the newly created `CALayer` and release them symmetrically in `Drop`.
            unsafe {
                let ca_layer_cls = cls(b"CALayer\0");
                if ca_layer_cls.is_null() {
                    return Err("CALayer class unavailable".to_string());
                }
                let layer = msg_id0(ca_layer_cls, sel(b"layer\0"));
                if layer.is_null() {
                    return Err("[CALayer layer] returned null".to_string());
                }
                let _ = msg_id0(layer, sel(b"retain\0"));
                let _ = msg_id0(ns_view, sel(b"retain\0"));

                send_f64(layer, sel(b"setContentsScale:\0"), scale);
                send_bool(layer, sel(b"setOpaque:\0"), true);
                if !kCAGravityTopLeft.is_null() {
                    send_id(layer, sel(b"setContentsGravity:\0"), kCAGravityTopLeft);
                }
                // AppKit layer-hosting contract: `setLayer:` MUST precede `setWantsLayer:YES`.
                send_id(ns_view, sel(b"setLayer:\0"), layer);
                send_bool(ns_view, sel(b"setWantsLayer:\0"), true);

                Ok(Self {
                    ns_view,
                    layer,
                    ring: IoSurfaceRing::new(),
                    last_scale: scale,
                    last_opaque: true,
                })
            }
        })
    }

    /// Locks an unused back `IOSurface` for `width x height`, invokes `render(bytes, row_bytes)`,
    /// unlocks, and on `Ok(val)` commits `[CALayer setContents:surface]` inside an action-disabled
    /// `CATransaction`. Returns `Ok(Ok((val, present_us)))` on success.
    pub(crate) fn present_with<R, E>(
        &mut self,
        width: u32,
        height: u32,
        scale_factor: f64,
        clear_color: ColorRgba,
        render: impl FnOnce(&mut [u8], usize) -> Result<R, E>,
    ) -> Result<Result<(R, u64), E>, String> {
        self.ring.ensure_size(width, height)?;
        let slot_idx = self.ring.pick_back_slot()?;
        let slot = &mut self.ring.slots[slot_idx];
        let rendered = slot.with_locked_bytes(render)?;
        let value = match rendered {
            Ok(v) => v,
            Err(err) => return Ok(Err(err)),
        };
        let surface_raw = slot.as_raw();
        let scale = sanitize_scale(scale_factor);
        let opaque = clear_color.a == 255;
        let t_present = Instant::now();
        with_autorelease_pool(|| {
            // SAFETY: `self.layer` is a retained `CALayer` and `surface_raw` is a live
            // `IOSurfaceRef` toll-free bridged to `id` for `CALayer.contents`.
            unsafe {
                let ca_tx = cls(b"CATransaction\0");
                if !ca_tx.is_null() {
                    send_void(ca_tx, sel(b"begin\0"));
                    send_bool(ca_tx, sel(b"setDisableActions:\0"), true);
                }
                if (self.last_scale - scale).abs() > f64::EPSILON {
                    send_f64(self.layer, sel(b"setContentsScale:\0"), scale);
                    self.last_scale = scale;
                }
                if self.last_opaque != opaque {
                    send_bool(self.layer, sel(b"setOpaque:\0"), opaque);
                    self.last_opaque = opaque;
                }
                send_id(self.layer, sel(b"setContents:\0"), surface_raw);
                if !ca_tx.is_null() {
                    send_void(ca_tx, sel(b"commit\0"));
                }
            }
        });
        let present_us = t_present.elapsed().as_micros() as u64;
        self.ring.mark_presented(slot_idx);
        Ok(Ok((value, present_us)))
    }
}

impl Drop for IoSurfacePresenter {
    fn drop(&mut self) {
        with_autorelease_pool(|| {
            // SAFETY: Clears `CALayer.contents`, detaches our layer from `ns_view` ONLY when it is
            // still the active layer (mirroring `MetalNativeSwapchain::drop`), then releases both
            // ObjC objects before `self.ring` calls `CFRelease` on its `IOSurfaceRef`s.
            unsafe {
                if !self.layer.is_null() {
                    let ca_tx = cls(b"CATransaction\0");
                    if !ca_tx.is_null() {
                        send_void(ca_tx, sel(b"begin\0"));
                        send_bool(ca_tx, sel(b"setDisableActions:\0"), true);
                    }
                    send_id(self.layer, sel(b"setContents:\0"), ptr::null_mut());
                    if !ca_tx.is_null() {
                        send_void(ca_tx, sel(b"commit\0"));
                    }
                }
                if !self.ns_view.is_null() && !self.layer.is_null() && is_main_thread() {
                    let cur = msg_id0(self.ns_view, sel(b"layer\0"));
                    if cur == self.layer {
                        send_id(self.ns_view, sel(b"setLayer:\0"), ptr::null_mut());
                        send_bool(self.ns_view, sel(b"setWantsLayer:\0"), false);
                    }
                }
                if !self.layer.is_null() {
                    send_void(self.layer, sel(b"release\0"));
                    self.layer = ptr::null_mut();
                }
                if !self.ns_view.is_null() {
                    send_void(self.ns_view, sel(b"release\0"));
                    self.ns_view = ptr::null_mut();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_abi::ColorRgba;
    use nve_backend_skia::gpu::SkiaCanvasRenderer;
    use nve_backend_skia::retained::CompositorScene;
    use nve_backend_skia::FramePaintLayers;

    #[test]
    fn iosurface_odd_width_stride_render_resize_and_drop() {
        let mut ring = IoSurfaceRing::new();
        // Odd width (137 * 4 = 548 bytes) exercises 64-byte row stride alignment (576 bytes).
        ring.ensure_size(137, 41)
            .expect("IOSurfaceRing::ensure_size(137, 41) must succeed");

        let slot_idx = ring.pick_back_slot().expect("pick_back_slot must succeed");
        let slot = &mut ring.slots[slot_idx];
        assert!(
            slot.bytes_per_row >= 137 * 4,
            "bytes_per_row ({}) must be >= width * 4",
            slot.bytes_per_row
        );
        assert_eq!(
            slot.bytes_per_row % ROW_STRIDE_ALIGN,
            0,
            "bytes_per_row ({}) must be 64-byte aligned",
            slot.bytes_per_row
        );

        let renderer = SkiaCanvasRenderer::new();
        let scene = CompositorScene::default();
        let clear = ColorRgba::rgba(0x12, 0x34, 0x56, 0xFF);

        slot.with_locked_bytes(|bytes, row_bytes| {
            renderer
                .render_scene_into_bgra8888_bytes(
                    bytes,
                    137,
                    41,
                    row_bytes,
                    &scene,
                    1.0,
                    clear,
                    FramePaintLayers::default(),
                    None,
                )
                .expect("render_scene_into_bgra8888_bytes must succeed");

            // Verify first pixel, last pixel of row 0, and last pixel of last row in BGRA order.
            for (x, y) in [(0usize, 0usize), (136, 0), (0, 40), (136, 40)] {
                let off = y * row_bytes + x * 4;
                assert_eq!(
                    &bytes[off..off + 4],
                    &[0x56, 0x34, 0x12, 0xFF],
                    "expected BGRA pixel at ({x}, {y})"
                );
            }
        })
        .expect("IOSurface lock/unlock must succeed");

        ring.mark_presented(slot_idx);
        assert_ne!(ring.pick_back_slot().unwrap(), slot_idx);

        // Resize to a different odd dimension and verify clean reallocation + rendering.
        ring.ensure_size(211, 73)
            .expect("IOSurfaceRing::ensure_size(211, 73) must succeed");
        let slot2 = &mut ring.slots[0];
        assert!(slot2.bytes_per_row >= 211 * 4);
        assert_eq!(slot2.bytes_per_row % ROW_STRIDE_ALIGN, 0);
        slot2
            .with_locked_bytes(|bytes, row_bytes| {
                renderer
                    .render_scene_into_bgra8888_bytes(
                        bytes,
                        211,
                        73,
                        row_bytes,
                        &scene,
                        2.0,
                        ColorRgba::rgba(0xAA, 0xBB, 0xCC, 0xFF),
                        FramePaintLayers::default(),
                        None,
                    )
                    .expect("resized render_scene_into_bgra8888_bytes must succeed");
                let off = 72 * row_bytes + 210 * 4;
                assert_eq!(&bytes[off..off + 4], &[0xCC, 0xBB, 0xAA, 0xFF]);
            })
            .expect("resized IOSurface lock/unlock must succeed");

        drop(ring);
    }

    #[link(name = "IOSurface", kind = "framework")]
    unsafe extern "C" {
        fn IOSurfaceIncrementUseCount(buffer: IOSurfaceRef);
        fn IOSurfaceDecrementUseCount(buffer: IOSurfaceRef);
    }

    struct UseCountGuard(Vec<IOSurfaceRef>);
    impl Drop for UseCountGuard {
        fn drop(&mut self) {
            for raw in &self.0 {
                // SAFETY: Matches every `IOSurfaceIncrementUseCount` pushed to `self.0`.
                unsafe { IOSurfaceDecrementUseCount(*raw) };
            }
        }
    }

    #[test]
    fn iosurface_ring_contention_never_overwrites_last_presented_and_grows_spare() {
        assert_eq!(sanitize_scale(f64::NAN), 1.0);
        assert_eq!(sanitize_scale(f64::INFINITY), 1.0);
        assert_eq!(sanitize_scale(0.0), 1.0);
        assert_eq!(sanitize_scale(2.0), 2.0);

        let mut ring = IoSurfaceRing::new();
        ring.ensure_size(64, 32).unwrap();
        assert_eq!(ring.slots.len(), RING_BASE_SLOTS);

        let s0 = ring.pick_back_slot().unwrap();
        ring.mark_presented(s0);

        // Hold slots 1 & 2 in-use -> must allocate 4th spare slot (index 3) and skip `s0`.
        let mut guard = UseCountGuard(Vec::new());
        for idx in [1, 2] {
            let raw = ring.slots[idx].as_raw();
            // SAFETY: `raw` is a live `IOSurfaceRef` owned by `ring`; `guard` decrements on drop.
            unsafe { IOSurfaceIncrementUseCount(raw) };
            guard.0.push(raw);
        }
        let s_spare = ring.pick_back_slot().unwrap();
        assert_eq!((s_spare, ring.slots.len()), (3, RING_MAX_SLOTS));
        assert_ne!(s_spare, s0);

        // Hold all 3 non-front slots in-use at the cap -> must cap at 4 and still skip `s0`.
        let raw3 = ring.slots[3].as_raw();
        // SAFETY: `raw3` is a live `IOSurfaceRef` owned by `ring`; `guard` decrements on drop.
        unsafe { IOSurfaceIncrementUseCount(raw3) };
        guard.0.push(raw3);
        let s_capped = ring.pick_back_slot().unwrap();
        assert_eq!(ring.slots.len(), RING_MAX_SLOTS);
        assert_ne!(s_capped, s0);

        // Release slot 2 -> must select unused slot 2 (not `s0`).
        // SAFETY: Matches the earlier `IOSurfaceIncrementUseCount` on slot 2.
        unsafe { IOSurfaceDecrementUseCount(ring.slots[2].as_raw()) };
        guard.0.retain(|&p| p != ring.slots[2].as_raw());
        assert_eq!(ring.pick_back_slot().unwrap(), 2);

        drop(guard);
    }
}
