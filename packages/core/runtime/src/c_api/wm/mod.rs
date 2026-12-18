//! Single-source C ABI (`nv_wm_*`) exposing [`nativeview_interop::WindowManager`], zero-alloc
//! [`nativeview_interop::compute_flyout_placement`], and [`nativeview_interop::ToggleDebounce`] from
//! `libnv_runtime` (`[INV:window-manager-single-source]`, `[INV:popover-dismiss-deterministic]`).
//!
//! Native desktop hosts (`macos-shell`, `windows-shell`, `gtk-shell`, `qt-shell`) consume this
//! through the thin C++20 RAII wrapper in `packages/core/host-cxx/include/nv/host/window_manager.hpp`
//! instead of maintaining duplicated per-host window state machines.

mod flyout;
mod types;

use core::mem::{align_of, size_of};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};

use nativeview_abi::SurfaceId;
use nativeview_interop::{AppPresence, SceneState, WindowError, WindowManager};

pub use flyout::{
    nv_wm_compute_flyout_rect, nv_wm_snap_rect_to_scale, nv_wm_toggle_debounce_clear,
    nv_wm_toggle_debounce_init, nv_wm_toggle_debounce_record,
    nv_wm_toggle_debounce_should_suppress,
};
pub use types::{
    NvWmEvent, NvWmOpenDesc, NvWmRect, NvWmStatus, NvWmToggleDebounce, NV_WM_ANCHOR_NONE,
    NV_WM_ANCHOR_SCREEN_RECT, NV_WM_ANCHOR_STATUS_ITEM, NV_WM_ANCHOR_SURFACE_RECT,
    NV_WM_EVENT_CLOSED, NV_WM_EVENT_CLOSE_REQUESTED, NV_WM_EVENT_FOCUSED, NV_WM_EVENT_MOVED,
    NV_WM_EVENT_OPENED, NV_WM_EVENT_RESIZED, NV_WM_EVENT_SCENE_STATE_CHANGED,
    NV_WM_EVENT_STATE_CHANGED, NV_WM_PRES_ANCHORED_FLYOUT, NV_WM_PRES_FLOATING_PANEL,
    NV_WM_PRES_HEADLESS, NV_WM_PRES_PIP, NV_WM_PRES_PRIMARY, NV_WM_PRES_SECONDARY,
    NV_WM_PRES_SHEET,
};

use types::{
    build_presentation, event_to_abi, status_from_error, str_from_raw, wm_rect_to_interop,
    write_closed_ids,
};

// `SurfaceId` (`#[repr(transparent)]` over `u32`, `SurfaceId::NULL == 0`) has exact `u32` C ABI.
const _: () = {
    assert!(size_of::<SurfaceId>() == size_of::<u32>());
    assert!(align_of::<SurfaceId>() == align_of::<u32>());
};

/// Opaque thread-safe handle wrapping [`WindowManager`] for C / C++ / Swift hosts.
pub struct NvWindowManager {
    inner: Mutex<WindowManager>,
}

impl NvWindowManager {
    /// Creates a new thread-safe [`NvWindowManager`] handle.
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(WindowManager::new()),
        }
    }
}

impl Default for NvWindowManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Allocates a new heap-boxed [`NvWindowManager`] for native hosts (free with [`nv_wm_destroy`]).
#[unsafe(no_mangle)]
pub extern "C" fn nv_wm_create() -> *mut NvWindowManager {
    catch_unwind(AssertUnwindSafe(|| {
        Box::into_raw(Box::new(NvWindowManager::new()))
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `wm` must be null or a pointer returned by [`nv_wm_create`] not yet destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_destroy(wm: *mut NvWindowManager) {
    // SAFETY: Owned by caller since `nv_wm_create`.
    unsafe { crate::destroy_boxed_handle(wm) };
}

/// # Safety
/// `wm` must be a valid [`NvWindowManager`] pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_set_presence(wm: *mut NvWindowManager, presence: u8) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let Some(presence) = AppPresence::try_from_u8(presence) else {
            return NvWmStatus::InvalidArg.as_i32();
        };
        // SAFETY: Valid handle checked non-null above.
        unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_presence(presence);
        NvWmStatus::Ok.as_i32()
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be null or a valid [`NvWindowManager`] pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_effective_presence(wm: *const NvWindowManager) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return AppPresence::Standard as u8;
        }
        // SAFETY: Valid handle checked non-null above.
        unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .effective_presence() as u8
    }))
    .unwrap_or(AppPresence::Standard as u8)
}

/// # Safety
/// `wm` must be null or a valid [`NvWindowManager`] pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_should_exit_on_last_window_closed(
    wm: *const NvWindowManager,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return 1;
        }
        // SAFETY: Valid handle checked non-null above.
        u8::from(
            unsafe { &*wm }
                .inner
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .should_exit_on_last_window_closed(),
        )
    }))
    .unwrap_or(1)
}

/// # Safety
/// `wm` and `desc` must be valid pointers; `title_ptr` must be valid for `title_len` UTF-8 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_open_window(
    wm: *mut NvWindowManager,
    surface_id: SurfaceId,
    desc: *const NvWmOpenDesc,
    title_ptr: *const u8,
    title_len: usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() || desc.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        if surface_id.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let sid = surface_id;
        // SAFETY: Caller guarantees `title_ptr` is readable for `title_len` bytes.
        let Some(title) = (unsafe { str_from_raw(title_ptr, title_len) }) else {
            return NvWmStatus::InvalidArg.as_i32();
        };
        // SAFETY: `desc` checked non-null above.
        let pres = match build_presentation(unsafe { &*desc }, title) {
            Ok(p) => p,
            Err(status) => return status.as_i32(),
        };
        // SAFETY: `wm` checked non-null above.
        let mut guard = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match guard.open_window(sid, pres) {
            Ok(_) => NvWmStatus::Ok.as_i32(),
            Err(err) => status_from_error(&err).as_i32(),
        }
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be valid; non-null `out_closed_ids` must hold `cap` entries; non-null `out_count` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_close_window(
    wm: *mut NvWindowManager,
    surface_id: SurfaceId,
    out_closed_ids: *mut u32,
    cap: usize,
    out_count: *mut usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        write_closed_ids(&[], out_closed_ids, 0, out_count);
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        if surface_id.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let sid = surface_id;
        // SAFETY: `wm` checked non-null above.
        let mut guard = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match guard.close_window(sid) {
            Ok(closed) => {
                write_closed_ids(&closed, out_closed_ids, cap, out_count);
                NvWmStatus::Ok.as_i32()
            }
            Err(err) => status_from_error(&err).as_i32(),
        }
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be valid; non-null `out_emitted` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_request_close(
    wm: *mut NvWindowManager,
    surface_id: SurfaceId,
    out_emitted: *mut u8,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if !out_emitted.is_null() {
            // SAFETY: Caller guarantees writable.
            unsafe { *out_emitted = 0 };
        }
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        if surface_id.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let sid = surface_id;
        // SAFETY: `wm` checked non-null above.
        let mut guard = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match guard.request_close(sid) {
            Ok(emitted) => {
                if !out_emitted.is_null() {
                    // SAFETY: Caller guarantees writable.
                    unsafe { *out_emitted = u8::from(emitted) };
                }
                NvWmStatus::Ok.as_i32()
            }
            Err(err) => status_from_error(&err).as_i32(),
        }
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be valid; non-null `out_closed_ids` must hold `cap` entries; non-null `out_count` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_respond_close_request(
    wm: *mut NvWindowManager,
    surface_id: SurfaceId,
    allow: u8,
    out_closed_ids: *mut u32,
    cap: usize,
    out_count: *mut usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        write_closed_ids(&[], out_closed_ids, 0, out_count);
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        if surface_id.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let sid = surface_id;
        // SAFETY: `wm` checked non-null above.
        let mut guard = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match guard.respond_close_request(sid, allow != 0) {
            Ok(closed) => {
                write_closed_ids(&closed, out_closed_ids, cap, out_count);
                NvWmStatus::Ok.as_i32()
            }
            Err(err) => status_from_error(&err).as_i32(),
        }
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be valid; non-null `out_modal_blocker` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_focus_window(
    wm: *mut NvWindowManager,
    surface_id: SurfaceId,
    out_modal_blocker: *mut u32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if !out_modal_blocker.is_null() {
            // SAFETY: Caller guarantees writable.
            unsafe { *out_modal_blocker = 0 };
        }
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        if surface_id.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let sid = surface_id;
        // SAFETY: `wm` checked non-null above.
        let mut guard = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match guard.focus_window(sid) {
            Ok(()) => NvWmStatus::Ok.as_i32(),
            Err(WindowError::BlockedByModalChild { modal_child, .. }) => {
                if !out_modal_blocker.is_null() {
                    // SAFETY: Caller guarantees writable.
                    unsafe { *out_modal_blocker = modal_child.raw() };
                }
                NvWmStatus::BlockedByModal.as_i32()
            }
            Err(err) => status_from_error(&err).as_i32(),
        }
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be null or a valid [`NvWindowManager`] pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_active_modal_blocker(
    wm: *const NvWindowManager,
    surface_id: SurfaceId,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return 0;
        }
        if surface_id.is_null() {
            return 0;
        }
        let sid = surface_id;
        // SAFETY: `wm` checked non-null above.
        unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .active_modal_blocker(sid)
            .map_or(0, SurfaceId::raw)
    }))
    .unwrap_or(0)
}

/// # Safety
/// `wm` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_set_bounds(
    wm: *mut NvWindowManager,
    surface_id: SurfaceId,
    rect: NvWmRect,
    scale: f32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        if surface_id.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let sid = surface_id;
        // SAFETY: `wm` checked non-null above.
        let mut guard = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match guard.set_bounds_with_scale(sid, wm_rect_to_interop(rect), scale) {
            Ok(()) => NvWmStatus::Ok.as_i32(),
            Err(err) => status_from_error(&err).as_i32(),
        }
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be valid; `title_ptr` must be valid for `title_len` UTF-8 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_set_title(
    wm: *mut NvWindowManager,
    surface_id: SurfaceId,
    title_ptr: *const u8,
    title_len: usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        if surface_id.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let sid = surface_id;
        // SAFETY: Caller guarantees `title_ptr` is readable for `title_len` bytes.
        let Some(title) = (unsafe { str_from_raw(title_ptr, title_len) }) else {
            return NvWmStatus::InvalidArg.as_i32();
        };
        // SAFETY: `wm` checked non-null above.
        let mut guard = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match guard.set_title(sid, title.to_owned()) {
            Ok(()) => NvWmStatus::Ok.as_i32(),
            Err(err) => status_from_error(&err).as_i32(),
        }
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_set_scene_state(
    wm: *mut NvWindowManager,
    surface_id: SurfaceId,
    state: u8,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        if surface_id.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        let sid = surface_id;
        let Some(scene_state) = SceneState::try_from_u8(state) else {
            return NvWmStatus::InvalidArg.as_i32();
        };
        // SAFETY: `wm` checked non-null above.
        let mut guard = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match guard.set_scene_state(sid, scene_state) {
            Ok(()) => NvWmStatus::Ok.as_i32(),
            Err(err) => status_from_error(&err).as_i32(),
        }
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}

/// # Safety
/// `wm` must be null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_focused_window(wm: *const NvWindowManager) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return 0;
        }
        // SAFETY: `wm` checked non-null above.
        unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .focused_window()
            .map_or(0, SurfaceId::raw)
    }))
    .unwrap_or(0)
}

/// # Safety
/// `wm` must be null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_primary_window(wm: *const NvWindowManager) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return 0;
        }
        // SAFETY: `wm` checked non-null above.
        unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .primary_window()
            .map_or(0, SurfaceId::raw)
    }))
    .unwrap_or(0)
}

/// # Safety
/// `wm` must be null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_open_count(wm: *const NvWindowManager) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return 0;
        }
        // SAFETY: `wm` checked non-null above.
        unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .open_window_count()
    }))
    .unwrap_or(0)
}

/// # Safety
/// `wm` must be null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_visible_count(wm: *const NvWindowManager) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        if wm.is_null() {
            return 0;
        }
        // SAFETY: `wm` checked non-null above.
        unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .visible_window_count()
    }))
    .unwrap_or(0)
}

/// Drains at most `cap` queued lifecycle events into `out_events`, leaving any excess events
/// queued for subsequent calls. Passing `(NULL, 0)` queries the pending event count without
/// draining.
///
/// # Safety
/// `wm` must be valid; non-null `out_events` must hold `cap` elements; non-null `out_count` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_wm_drain_events(
    wm: *mut NvWindowManager,
    out_events: *mut NvWmEvent,
    cap: usize,
    out_count: *mut usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if !out_count.is_null() {
            // SAFETY: Caller guarantees writable.
            unsafe { *out_count = 0 };
        }
        if wm.is_null() {
            return NvWmStatus::InvalidArg.as_i32();
        }
        // SAFETY: `wm` checked non-null above.
        let mut mgr = unsafe { &*wm }
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if out_events.is_null() || cap == 0 {
            if !out_count.is_null() {
                // SAFETY: Caller guarantees writable.
                unsafe { *out_count = mgr.pending_event_count() };
            }
            return NvWmStatus::Ok.as_i32();
        }
        let events = mgr.drain_events_up_to(cap);
        let written = events.len();
        if !out_count.is_null() {
            // SAFETY: Caller guarantees writable.
            unsafe { *out_count = written };
        }
        for (i, ev) in events.into_iter().enumerate() {
            // SAFETY: `i < written <= cap` and caller guarantees `out_events` has `cap` slots.
            unsafe { out_events.add(i).write(event_to_abi(ev)) };
        }
        NvWmStatus::Ok.as_i32()
    }))
    .unwrap_or_else(|_| NvWmStatus::Panic.as_i32())
}
