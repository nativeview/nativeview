//! Conversion helpers bridging single-source `nve-abi` `NveWm*` POD types (`packages/core/abi/src/runtime/wm.rs`)
//! and `nve-interop` domain types.

pub use nve_abi::{
    NveWmEvent, NveWmOpenDesc, NveWmRect, NveWmStatus, NveWmToggleDebounce, NVE_WM_ANCHOR_NONE,
    NVE_WM_ANCHOR_SCREEN_RECT, NVE_WM_ANCHOR_STATUS_ITEM, NVE_WM_ANCHOR_SURFACE_RECT,
    NVE_WM_EVENT_CLOSED, NVE_WM_EVENT_CLOSE_REQUESTED, NVE_WM_EVENT_FOCUSED, NVE_WM_EVENT_MOVED,
    NVE_WM_EVENT_OPENED, NVE_WM_EVENT_RESIZED, NVE_WM_EVENT_SCENE_STATE_CHANGED,
    NVE_WM_EVENT_STATE_CHANGED, NVE_WM_PRES_ANCHORED_FLYOUT, NVE_WM_PRES_FLOATING_PANEL,
    NVE_WM_PRES_HEADLESS, NVE_WM_PRES_PIP, NVE_WM_PRES_PRIMARY, NVE_WM_PRES_SECONDARY,
    NVE_WM_PRES_SHEET,
};
use nve_abi::SurfaceId;
use nve_interop::{
    DismissPolicy, FlyoutAnchor, FlyoutChrome, FlyoutEdge, FlyoutSizing, SurfaceMaterial,
    SurfacePresentation, WindowDescriptor, WindowError, WindowFlags, WindowLifecycleEvent,
    WindowRect, WindowState,
};

#[inline]
pub(crate) fn status_from_error(err: &WindowError) -> NveWmStatus {
    match err {
        WindowError::WindowNotFound(_) => NveWmStatus::NotFound,
        WindowError::SurfaceAlreadyHasWindow(_) => NveWmStatus::AlreadyExists,
        WindowError::ParentSurfaceNotWindow(_) => NveWmStatus::ParentNotFound,
        WindowError::InvalidDescriptor(_) => NveWmStatus::InvalidArg,
        WindowError::BlockedByModalChild { .. } => NveWmStatus::BlockedByModal,
        WindowError::NotClosePending(_) => NveWmStatus::NotClosePending,
        WindowError::WindowAlreadyClosed(_) => NveWmStatus::AlreadyClosed,
    }
}

#[inline]
pub(crate) fn wm_rect_to_interop(r: NveWmRect) -> WindowRect {
    WindowRect::new(r.x, r.y, r.width, r.height)
}

#[inline]
pub(crate) fn interop_rect_to_wm(r: WindowRect) -> NveWmRect {
    NveWmRect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

pub(crate) fn event_to_abi(ev: WindowLifecycleEvent) -> NveWmEvent {
    match ev {
        WindowLifecycleEvent::Opened {
            surface_id,
            bounds,
            state,
        } => NveWmEvent {
            kind: NVE_WM_EVENT_OPENED,
            state: state as u8,
            _reserved: [0; 2],
            surface_id: surface_id.raw(),
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            scale_factor: 1.0,
        },
        WindowLifecycleEvent::CloseRequested { surface_id } => NveWmEvent {
            kind: NVE_WM_EVENT_CLOSE_REQUESTED,
            surface_id: surface_id.raw(),
            ..NveWmEvent::default()
        },
        WindowLifecycleEvent::Closed { surface_id } => NveWmEvent {
            kind: NVE_WM_EVENT_CLOSED,
            surface_id: surface_id.raw(),
            ..NveWmEvent::default()
        },
        WindowLifecycleEvent::Focused {
            surface_id,
            focused,
        } => NveWmEvent {
            kind: NVE_WM_EVENT_FOCUSED,
            state: u8::from(focused),
            surface_id: surface_id.raw(),
            ..NveWmEvent::default()
        },
        WindowLifecycleEvent::Moved { surface_id, x, y } => NveWmEvent {
            kind: NVE_WM_EVENT_MOVED,
            surface_id: surface_id.raw(),
            x,
            y,
            ..NveWmEvent::default()
        },
        WindowLifecycleEvent::Resized {
            surface_id,
            width,
            height,
            scale_factor,
        } => NveWmEvent {
            kind: NVE_WM_EVENT_RESIZED,
            surface_id: surface_id.raw(),
            width,
            height,
            scale_factor,
            ..NveWmEvent::default()
        },
        WindowLifecycleEvent::StateChanged { surface_id, state } => NveWmEvent {
            kind: NVE_WM_EVENT_STATE_CHANGED,
            state: state as u8,
            surface_id: surface_id.raw(),
            ..NveWmEvent::default()
        },
        WindowLifecycleEvent::SceneStateChanged { surface_id, state } => NveWmEvent {
            kind: NVE_WM_EVENT_SCENE_STATE_CHANGED,
            state: state as u8,
            surface_id: surface_id.raw(),
            ..NveWmEvent::default()
        },
    }
}

pub(crate) unsafe fn str_from_raw<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    if len == 0 {
        return Some("");
    }
    if ptr.is_null() || len > isize::MAX as usize {
        return None;
    }
    // SAFETY: Caller guarantees `ptr..ptr + len` is readable for `'a`.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).ok()
}

pub(crate) fn build_presentation(
    desc: &NveWmOpenDesc,
    title: &str,
) -> Result<SurfacePresentation, NveWmStatus> {
    if desc.presentation_kind == NVE_WM_PRES_HEADLESS {
        return Ok(SurfacePresentation::Headless);
    }
    let state = WindowState::try_from_u8(desc.state).ok_or(NveWmStatus::InvalidArg)?;
    let win_desc = WindowDescriptor {
        title: title.to_owned(),
        bounds: wm_rect_to_interop(desc.bounds),
        min_size: (desc.has_min_size != 0).then_some((desc.min_width, desc.min_height)),
        max_size: (desc.has_max_size != 0).then_some((desc.max_width, desc.max_height)),
        state,
        flags: WindowFlags::from_bits_truncate(desc.flags),
    };
    let parent = SurfaceId::from_raw(desc.parent_surface_id);
    match desc.presentation_kind {
        NVE_WM_PRES_PRIMARY => Ok(SurfacePresentation::PrimaryWindow(win_desc)),
        NVE_WM_PRES_SECONDARY => Ok(SurfacePresentation::SecondaryWindow {
            parent,
            modal: desc.modal != 0,
            descriptor: win_desc,
        }),
        NVE_WM_PRES_FLOATING_PANEL => Ok(SurfacePresentation::FloatingPanel {
            parent,
            always_on_top: desc.always_on_top != 0,
            follow_active_space: desc.follow_active_space != 0,
            descriptor: win_desc,
        }),
        NVE_WM_PRES_PIP => Ok(SurfacePresentation::PictureInPicture {
            parent,
            descriptor: win_desc,
        }),
        NVE_WM_PRES_ANCHORED_FLYOUT => {
            let anchor = match desc.anchor_kind {
                NVE_WM_ANCHOR_STATUS_ITEM => FlyoutAnchor::StatusItem {
                    item_id: desc.anchor_id,
                    fallback_rect: (desc.has_anchor_rect != 0)
                        .then(|| wm_rect_to_interop(desc.anchor_rect)),
                },
                NVE_WM_ANCHOR_SURFACE_RECT => {
                    let parent_id = parent.ok_or(NveWmStatus::InvalidArg)?;
                    FlyoutAnchor::SurfaceRect {
                        surface_id: parent_id,
                        rect: wm_rect_to_interop(desc.anchor_rect),
                    }
                }
                NVE_WM_ANCHOR_SCREEN_RECT => {
                    FlyoutAnchor::ScreenRect(wm_rect_to_interop(desc.anchor_rect))
                }
                _ => return Err(NveWmStatus::InvalidArg),
            };
            let preferred_edge =
                FlyoutEdge::try_from_u8(desc.preferred_edge).ok_or(NveWmStatus::InvalidArg)?;
            let chrome = FlyoutChrome::try_from_u8(desc.chrome).ok_or(NveWmStatus::InvalidArg)?;
            let sizing = FlyoutSizing::try_from_u8(desc.sizing).ok_or(NveWmStatus::InvalidArg)?;
            let dismiss =
                DismissPolicy::try_from_u8(desc.dismiss).ok_or(NveWmStatus::InvalidArg)?;
            let material =
                SurfaceMaterial::try_from_u8(desc.material).ok_or(NveWmStatus::InvalidArg)?;
            Ok(SurfacePresentation::AnchoredFlyout {
                anchor,
                sizing,
                preferred_edge,
                chrome,
                dismiss,
                material,
                descriptor: win_desc,
            })
        }
        NVE_WM_PRES_SHEET => {
            let parent_id = parent.ok_or(NveWmStatus::InvalidArg)?;
            Ok(SurfacePresentation::Sheet {
                parent: parent_id,
                descriptor: win_desc,
            })
        }
        _ => Err(NveWmStatus::InvalidArg),
    }
}

pub(crate) fn write_closed_ids(
    closed: &[SurfaceId],
    out_ids: *mut u32,
    cap: usize,
    out_count: *mut usize,
) {
    if !out_count.is_null() {
        // SAFETY: Caller guarantees writable `out_count`.
        unsafe { *out_count = closed.len() };
    }
    if !out_ids.is_null() && cap > 0 {
        let n = closed.len().min(cap);
        for (i, sid) in closed[..n].iter().enumerate() {
            // SAFETY: `i < cap` and caller guarantees `out_ids` has `cap` slots.
            unsafe { *out_ids.add(i) = sid.raw() };
        }
    }
}
