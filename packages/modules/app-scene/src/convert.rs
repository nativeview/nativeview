//! Conversions and compile-time discriminant parity locks between `app_scene.nv.rs` wire types
//! and `nativeview-interop` single-source types.

use nativeview_abi::SurfaceId;
use nativeview_host_services::ServiceError;
use nativeview_interop::{
    compute_flyout_rect, AppPresence as InteropPresence, BarEdge, DismissPolicy as InteropDismiss,
    FlyoutAnchor, FlyoutChrome as InteropChrome, FlyoutEdge as InteropEdge,
    FlyoutSizing as InteropSizing, SceneState as InteropSceneState,
    SurfaceMaterial as InteropMaterial, SurfacePresentation, ToggleDebounce, WindowDescriptor,
    WindowError, WindowFlags, WindowManager, WindowRect, WindowState,
    DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
};

use crate::spec::{
    AppPresence, DismissPolicy, FlyoutAnchorKind, FlyoutChrome, FlyoutEdge, FlyoutReanchorSpec,
    FlyoutSizing, SceneState, ScreenRect, SurfaceMaterial, SurfaceOpenSpec, SurfaceRole,
};

// Compile-time discriminant parity locks between `nativeview-interop` and `app_scene.nv.rs`.
const _: () = {
    assert!(AppPresence::Standard as u8 == InteropPresence::Standard as u8);
    assert!(AppPresence::Accessory as u8 == InteropPresence::Accessory as u8);
    assert!(AppPresence::Adaptive as u8 == InteropPresence::Adaptive as u8);

    assert!(SceneState::Normal as u8 == InteropSceneState::Normal as u8);
    assert!(SceneState::Minimized as u8 == InteropSceneState::Minimized as u8);
    assert!(SceneState::Maximized as u8 == InteropSceneState::Maximized as u8);
    assert!(SceneState::Fullscreen as u8 == InteropSceneState::Fullscreen as u8);
    assert!(SceneState::Hibernated as u8 == InteropSceneState::Hibernated as u8);

    assert!(FlyoutEdge::Auto as u8 == InteropEdge::Auto as u8);
    assert!(FlyoutEdge::Top as u8 == InteropEdge::Top as u8);
    assert!(FlyoutEdge::Bottom as u8 == InteropEdge::Bottom as u8);
    assert!(FlyoutEdge::Left as u8 == InteropEdge::Left as u8);
    assert!(FlyoutEdge::Right as u8 == InteropEdge::Right as u8);

    assert!(FlyoutChrome::FloatingPanel as u8 == InteropChrome::FloatingPanel as u8);
    assert!(FlyoutChrome::AttachedPopover as u8 == InteropChrome::AttachedPopover as u8);

    assert!(FlyoutSizing::Fixed as u8 == InteropSizing::Fixed as u8);
    assert!(FlyoutSizing::Intrinsic as u8 == InteropSizing::Intrinsic as u8);

    assert!(DismissPolicy::Manual as u8 == InteropDismiss::Manual as u8);
    assert!(DismissPolicy::Transient as u8 == InteropDismiss::Transient as u8);

    assert!(SurfaceMaterial::Opaque as u8 == InteropMaterial::Opaque as u8);
    assert!(SurfaceMaterial::Transparent as u8 == InteropMaterial::Transparent as u8);
    assert!(SurfaceMaterial::PopoverVibrancy as u8 == InteropMaterial::PopoverVibrancy as u8);
    assert!(SurfaceMaterial::WindowBackdrop as u8 == InteropMaterial::WindowBackdrop as u8);
};

pub fn map_wm_error(err: WindowError) -> ServiceError {
    match err {
        WindowError::WindowNotFound(sid) => {
            ServiceError::InvalidArg(format!("surface {} not found", sid.raw()))
        }
        WindowError::SurfaceAlreadyHasWindow(sid) => {
            ServiceError::InvalidArg(format!("surface {} already open", sid.raw()))
        }
        WindowError::ParentSurfaceNotWindow(sid) => {
            ServiceError::InvalidArg(format!("parent surface {} not found", sid.raw()))
        }
        WindowError::InvalidDescriptor(msg) => ServiceError::InvalidArg(msg),
        WindowError::BlockedByModalChild {
            target,
            modal_child,
        } => ServiceError::InternalError(format!(
            "surface {} blocked by modal child {}",
            target.raw(),
            modal_child.raw()
        )),
        WindowError::NotClosePending(sid) => {
            ServiceError::InvalidArg(format!("surface {} is not close-pending", sid.raw()))
        }
        WindowError::WindowAlreadyClosed(sid) => {
            ServiceError::InvalidArg(format!("surface {} already closed", sid.raw()))
        }
    }
}

#[inline]
pub fn rect_to_interop(r: ScreenRect) -> WindowRect {
    WindowRect::new(r.x, r.y, r.width, r.height)
}

#[inline]
pub fn presence_to_interop(p: AppPresence) -> InteropPresence {
    match p {
        AppPresence::Standard => InteropPresence::Standard,
        AppPresence::Accessory => InteropPresence::Accessory,
        AppPresence::Adaptive => InteropPresence::Adaptive,
    }
}

#[inline]
pub fn presence_from_interop(p: InteropPresence) -> AppPresence {
    match p {
        InteropPresence::Standard => AppPresence::Standard,
        InteropPresence::Accessory => AppPresence::Accessory,
        InteropPresence::Adaptive => AppPresence::Adaptive,
    }
}

#[inline]
pub fn scene_state_to_interop(s: SceneState) -> InteropSceneState {
    match s {
        SceneState::Normal => InteropSceneState::Normal,
        SceneState::Minimized => InteropSceneState::Minimized,
        SceneState::Maximized => InteropSceneState::Maximized,
        SceneState::Fullscreen => InteropSceneState::Fullscreen,
        SceneState::Hibernated => InteropSceneState::Hibernated,
    }
}

const EDGES: [(FlyoutEdge, InteropEdge); 5] = [
    (FlyoutEdge::Auto, InteropEdge::Auto),
    (FlyoutEdge::Top, InteropEdge::Top),
    (FlyoutEdge::Bottom, InteropEdge::Bottom),
    (FlyoutEdge::Left, InteropEdge::Left),
    (FlyoutEdge::Right, InteropEdge::Right),
];

#[inline]
pub fn edge_to_interop(edge: FlyoutEdge) -> InteropEdge {
    EDGES.into_iter().find(|(own, _)| *own == edge).map_or_else(InteropEdge::default, |(_, other)| other)
}

#[inline]
pub(crate) fn edge_from_interop(edge: InteropEdge) -> FlyoutEdge {
    EDGES.into_iter().find(|(_, other)| *other == edge).map_or(FlyoutEdge::Auto, |(own, _)| own)
}

pub fn reanchor_to_interop(
    spec: &FlyoutReanchorSpec,
) -> Result<(FlyoutAnchor, InteropEdge), ServiceError> {
    let anchor = match spec.anchor_kind {
        FlyoutAnchorKind::StatusItem => FlyoutAnchor::StatusItem {
            item_id: spec.anchor_id,
            fallback_rect: spec.anchor_rect.map(rect_to_interop),
        },
        FlyoutAnchorKind::SurfaceRect => {
            let target_sid = SurfaceId::from_raw(spec.anchor_id).ok_or_else(|| {
                ServiceError::InvalidArg("SurfaceRect reanchor requires anchor_id".to_owned())
            })?;
            let rect = spec.anchor_rect.ok_or_else(|| {
                ServiceError::InvalidArg("SurfaceRect reanchor requires anchor_rect".to_owned())
            })?;
            FlyoutAnchor::SurfaceRect {
                surface_id: target_sid,
                rect: rect_to_interop(rect),
            }
        }
        FlyoutAnchorKind::ScreenRect => {
            let rect = spec.anchor_rect.ok_or_else(|| {
                ServiceError::InvalidArg("ScreenRect reanchor requires anchor_rect".to_owned())
            })?;
            FlyoutAnchor::ScreenRect(rect_to_interop(rect))
        }
        FlyoutAnchorKind::None => {
            return Err(ServiceError::InvalidArg(
                "reanchor_flyout requires a non-None anchor_kind".to_owned(),
            ));
        }
    };
    Ok((anchor, edge_to_interop(spec.preferred_edge)))
}

pub fn spec_to_presentation(
    spec: &SurfaceOpenSpec,
) -> Result<SurfacePresentation, ServiceError> {
    let mut flags = WindowFlags::from_bits_truncate(spec.flags);
    if spec.material != SurfaceMaterial::Opaque {
        flags.insert(WindowFlags::TRANSPARENT);
    }
    let descriptor = WindowDescriptor {
        title: spec.title.clone(),
        bounds: rect_to_interop(spec.initial_bounds),
        min_size: spec.min_size.map(|s| (s.width, s.height)),
        max_size: spec.max_size.map(|s| (s.width, s.height)),
        state: WindowState::Normal,
        flags,
    };
    let parent = SurfaceId::from_raw(spec.parent_surface_id);
    match spec.role {
        SurfaceRole::Primary => Ok(SurfacePresentation::PrimaryWindow(descriptor)),
        SurfaceRole::Secondary => Ok(SurfacePresentation::SecondaryWindow {
            parent,
            modal: descriptor.flags.contains(WindowFlags::MODAL),
            descriptor,
        }),
        SurfaceRole::FloatingPanel => Ok(SurfacePresentation::FloatingPanel {
            parent,
            always_on_top: descriptor.flags.contains(WindowFlags::ALWAYS_ON_TOP),
            follow_active_space: spec.follow_active_space,
            descriptor,
        }),
        SurfaceRole::PictureInPicture => Ok(SurfacePresentation::PictureInPicture {
            parent,
            descriptor,
        }),
        SurfaceRole::Sheet => {
            let parent_id = parent.ok_or_else(|| {
                ServiceError::InvalidArg("Sheet role requires parent_surface_id".to_owned())
            })?;
            Ok(SurfacePresentation::Sheet {
                parent: parent_id,
                descriptor,
            })
        }
        SurfaceRole::AnchoredFlyout => {
            let anchor = match spec.anchor_kind {
                FlyoutAnchorKind::StatusItem => FlyoutAnchor::StatusItem {
                    item_id: spec.anchor_id,
                    fallback_rect: spec.anchor_rect.map(rect_to_interop),
                },
                FlyoutAnchorKind::SurfaceRect => {
                    let parent_id = parent.ok_or_else(|| {
                        ServiceError::InvalidArg("SurfaceRect requires parent_surface_id".to_owned())
                    })?;
                    let rect = spec.anchor_rect.ok_or_else(|| {
                        ServiceError::InvalidArg("SurfaceRect requires anchor_rect".to_owned())
                    })?;
                    FlyoutAnchor::SurfaceRect {
                        surface_id: parent_id,
                        rect: rect_to_interop(rect),
                    }
                }
                FlyoutAnchorKind::ScreenRect => {
                    let rect = spec.anchor_rect.ok_or_else(|| {
                        ServiceError::InvalidArg("ScreenRect requires anchor_rect".to_owned())
                    })?;
                    FlyoutAnchor::ScreenRect(rect_to_interop(rect))
                }
                FlyoutAnchorKind::None => {
                    return Err(ServiceError::InvalidArg(
                        "AnchoredFlyout requires a non-None anchor_kind".to_owned(),
                    ));
                }
            };
            let chrome = match spec.chrome {
                FlyoutChrome::FloatingPanel => InteropChrome::FloatingPanel,
                FlyoutChrome::AttachedPopover => InteropChrome::AttachedPopover,
            };
            let sizing = match spec.sizing {
                FlyoutSizing::Fixed => InteropSizing::Fixed,
                FlyoutSizing::Intrinsic => InteropSizing::Intrinsic,
            };
            let dismiss = match spec.dismiss {
                DismissPolicy::Manual => InteropDismiss::Manual,
                DismissPolicy::Transient => InteropDismiss::Transient,
            };
            let material = match spec.material {
                SurfaceMaterial::Opaque => InteropMaterial::Opaque,
                SurfaceMaterial::Transparent => InteropMaterial::Transparent,
                SurfaceMaterial::PopoverVibrancy => InteropMaterial::PopoverVibrancy,
                SurfaceMaterial::WindowBackdrop => InteropMaterial::WindowBackdrop,
            };
            Ok(SurfacePresentation::AnchoredFlyout {
                anchor,
                sizing,
                preferred_edge: edge_to_interop(spec.preferred_edge),
                chrome,
                dismiss,
                material,
                descriptor,
            })
        }
    }
}

/// Allocates the next non-zero unused [`SurfaceId`] against `wm`.
pub fn alloc_surface_id_in(
    wm: &WindowManager,
    next_surface_raw: &mut u32,
) -> Result<SurfaceId, ServiceError> {
    loop {
        let raw = *next_surface_raw;
        *next_surface_raw = next_surface_raw
            .checked_add(1)
            .ok_or_else(|| ServiceError::InternalError("surface_id space exhausted".to_owned()))?;
        if let Some(sid) = SurfaceId::from_raw(raw)
            && !wm.contains(sid)
        {
            return Ok(sid);
        }
    }
}

/// Records an outside-click flyout dismissal in `debounce` at `now_ns`.
#[inline]
pub fn record_flyout_dismissal_in(
    debounce: &mut ToggleDebounce,
    now_ns: u64,
    anchor_rect: Option<ScreenRect>,
) {
    debounce.record_dismissal(now_ns, anchor_rect.map(rect_to_interop));
}

/// Returns the current [`ScreenRect`] bounds of `sid` in `wm`, if open.
#[inline]
pub fn surface_bounds_in(wm: &WindowManager, sid: SurfaceId) -> Option<ScreenRect> {
    wm.get(sid).map(|w| {
        let b = w.descriptor.bounds;
        ScreenRect::new(b.x, b.y, b.width, b.height)
    })
}

/// Reanchors flyout `sid` inside `wm` and computes its clamped bounds within `work`.
pub fn compute_reanchored_flyout_bounds(
    wm: &mut WindowManager,
    sid: SurfaceId,
    anchor: FlyoutAnchor,
    edge: InteropEdge,
    work: WindowRect,
) -> Result<WindowRect, ServiceError> {
    if let FlyoutAnchor::SurfaceRect { surface_id: pid, .. } = anchor
        && !wm.contains(pid)
    {
        return Err(ServiceError::InvalidArg(format!(
            "parent surface {} not found",
            pid.raw()
        )));
    }
    wm.reanchor_flyout(sid, anchor, edge).map_err(map_wm_error)?;
    let current_bounds = wm.get(sid).map(|w| w.descriptor.bounds).unwrap_or_default();
    let anchor_screen_rect = match anchor {
        FlyoutAnchor::StatusItem { fallback_rect, .. } => fallback_rect,
        FlyoutAnchor::ScreenRect(r) => Some(r),
        FlyoutAnchor::SurfaceRect {
            surface_id: pid,
            rect,
        } => wm.get(pid).map(|p| {
            WindowRect::new(
                p.descriptor.bounds.x + rect.x,
                p.descriptor.bounds.y + rect.y,
                rect.width,
                rect.height,
            )
        }),
    };
    let next_bounds = if let Some(anchor_rect) = anchor_screen_rect {
        compute_flyout_rect(
            anchor_rect,
            current_bounds.width,
            current_bounds.height,
            work,
            edge,
            BarEdge::Unknown,
            DEFAULT_FLYOUT_ANCHOR_GAP_PX,
            DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
        )
    } else {
        current_bounds
    };
    wm.set_bounds(sid, next_bounds).map_err(map_wm_error)?;
    let _ = wm.drain_events();
    Ok(wm.get(sid).map(|w| w.descriptor.bounds).unwrap_or(next_bounds))
}
