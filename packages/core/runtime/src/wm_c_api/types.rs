//! POD C-ABI types, discriminants, layout locks, and conversion helpers for `nve_wm_*`.

use core::mem::{align_of, offset_of, size_of};

use nve_abi::SurfaceId;
use nve_interop::{
    DismissPolicy, FlyoutAnchor, FlyoutChrome, FlyoutEdge, FlyoutSizing, SurfaceMaterial,
    SurfacePresentation, WindowDescriptor, WindowError, WindowFlags, WindowLifecycleEvent,
    WindowRect, WindowState,
};

/// Status codes returned by `nve_wm_*` entry points.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NveWmStatus {
    Ok = 0,
    NotFound = 1,
    AlreadyExists = 2,
    ParentNotFound = 3,
    InvalidArg = 4,
    BlockedByModal = 5,
    NotClosePending = 6,
    AlreadyClosed = 7,
    Panic = 8,
}

impl NveWmStatus {
    #[inline]
    pub(crate) const fn as_i32(self) -> i32 {
        self as i32
    }

    pub(crate) fn from_error(err: &WindowError) -> Self {
        match err {
            WindowError::WindowNotFound(_) => Self::NotFound,
            WindowError::SurfaceAlreadyHasWindow(_) => Self::AlreadyExists,
            WindowError::ParentSurfaceNotWindow(_) => Self::ParentNotFound,
            WindowError::InvalidDescriptor(_) => Self::InvalidArg,
            WindowError::BlockedByModalChild { .. } => Self::BlockedByModal,
            WindowError::NotClosePending(_) => Self::NotClosePending,
            WindowError::WindowAlreadyClosed(_) => Self::AlreadyClosed,
        }
    }
}

/// 16-byte POD logical rectangle matching `NveWmRect` in `window_manager_abi.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NveWmRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl From<NveWmRect> for WindowRect {
    #[inline]
    fn from(r: NveWmRect) -> Self {
        Self::new(r.x, r.y, r.width, r.height)
    }
}

impl From<WindowRect> for NveWmRect {
    #[inline]
    fn from(r: WindowRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

/// `NveWmOpenDesc::presentation_kind` discriminants.
pub const NVE_WM_PRES_HEADLESS: u8 = 1;
pub const NVE_WM_PRES_PRIMARY: u8 = 2;
pub const NVE_WM_PRES_SECONDARY: u8 = 3;
pub const NVE_WM_PRES_FLOATING_PANEL: u8 = 4;
pub const NVE_WM_PRES_PIP: u8 = 5;
pub const NVE_WM_PRES_SHEET: u8 = 6;
pub const NVE_WM_PRES_ANCHORED_FLYOUT: u8 = 7;

/// `NveWmOpenDesc::anchor_kind` discriminants (match `app_scene.nve.rs::FlyoutAnchorKind`).
pub const NVE_WM_ANCHOR_NONE: u8 = 0;
pub const NVE_WM_ANCHOR_STATUS_ITEM: u8 = 1;
pub const NVE_WM_ANCHOR_SURFACE_RECT: u8 = 2;
pub const NVE_WM_ANCHOR_SCREEN_RECT: u8 = 3;

/// `NveWmEvent::kind` discriminants.
pub const NVE_WM_EVENT_OPENED: u8 = 1;
pub const NVE_WM_EVENT_CLOSE_REQUESTED: u8 = 2;
pub const NVE_WM_EVENT_CLOSED: u8 = 3;
pub const NVE_WM_EVENT_FOCUSED: u8 = 4;
pub const NVE_WM_EVENT_MOVED: u8 = 5;
pub const NVE_WM_EVENT_RESIZED: u8 = 6;
pub const NVE_WM_EVENT_STATE_CHANGED: u8 = 7;
pub const NVE_WM_EVENT_SCENE_STATE_CHANGED: u8 = 8;

/// 60-byte fixed-layout POD descriptor passed to [`super::nve_wm_open_window`].
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NveWmOpenDesc {
    pub presentation_kind: u8,
    pub modal: u8,
    pub always_on_top: u8,
    pub follow_active_space: u8,
    pub parent_surface_id: u32,
    pub flags: u32,
    pub state: u8,
    pub anchor_kind: u8,
    pub preferred_edge: u8,
    pub chrome: u8,
    pub sizing: u8,
    pub dismiss: u8,
    pub material: u8,
    pub has_anchor_rect: u8,
    pub anchor_id: u32,
    pub bounds: NveWmRect,
    pub anchor_rect: NveWmRect,
    pub _reserved: u32,
}

/// 28-byte fixed-layout POD lifecycle event drained by [`super::nve_wm_drain_events`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NveWmEvent {
    pub kind: u8,
    pub state: u8,
    pub _reserved: [u8; 2],
    pub surface_id: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale_factor: f32,
}

/// 40-byte fixed-layout POD debounce state matching `NveWmToggleDebounce` in `window_manager_abi.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NveWmToggleDebounce {
    pub last_dismissed_ns: u64,
    pub window_ns: u64,
    pub anchor_rect: NveWmRect,
    pub has_dismissal: u8,
    pub has_anchor_rect: u8,
    pub _reserved: [u8; 6],
}

const _: () = {
    assert!(size_of::<NveWmRect>() == 16);
    assert!(align_of::<NveWmRect>() == 4);
    assert!(size_of::<NveWmOpenDesc>() == 60);
    assert!(align_of::<NveWmOpenDesc>() == 4);
    assert!(offset_of!(NveWmOpenDesc, parent_surface_id) == 4);
    assert!(offset_of!(NveWmOpenDesc, flags) == 8);
    assert!(offset_of!(NveWmOpenDesc, bounds) == 24);
    assert!(offset_of!(NveWmOpenDesc, anchor_rect) == 40);
    assert!(size_of::<NveWmEvent>() == 28);
    assert!(align_of::<NveWmEvent>() == 4);
    assert!(offset_of!(NveWmEvent, surface_id) == 4);
    assert!(offset_of!(NveWmEvent, x) == 8);
    assert!(offset_of!(NveWmEvent, scale_factor) == 24);
    assert!(size_of::<NveWmToggleDebounce>() == 40);
    assert!(align_of::<NveWmToggleDebounce>() == align_of::<u64>());
    assert!(offset_of!(NveWmToggleDebounce, window_ns) == 8);
    assert!(offset_of!(NveWmToggleDebounce, anchor_rect) == 16);
    assert!(offset_of!(NveWmToggleDebounce, has_dismissal) == 32);
};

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
        bounds: WindowRect::from(desc.bounds),
        min_size: None,
        max_size: None,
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
                        .then(|| WindowRect::from(desc.anchor_rect)),
                },
                NVE_WM_ANCHOR_SURFACE_RECT => {
                    let parent_id = parent.ok_or(NveWmStatus::InvalidArg)?;
                    FlyoutAnchor::SurfaceRect {
                        surface_id: parent_id,
                        rect: WindowRect::from(desc.anchor_rect),
                    }
                }
                NVE_WM_ANCHOR_SCREEN_RECT => {
                    FlyoutAnchor::ScreenRect(WindowRect::from(desc.anchor_rect))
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
