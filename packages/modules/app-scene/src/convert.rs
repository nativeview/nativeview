//! Conversions and compile-time discriminant parity locks between `app_scene.nve.rs` wire types
//! and `nve-interop` single-source types.

use nve_abi::SurfaceId;
use nve_host_services::ServiceError;
use nve_interop::{
    AppPresence as InteropPresence, DismissPolicy as InteropDismiss, FlyoutAnchor,
    FlyoutChrome as InteropChrome, FlyoutEdge as InteropEdge, FlyoutSizing as InteropSizing,
    SceneState as InteropSceneState, SurfaceMaterial as InteropMaterial, SurfacePresentation,
    WindowDescriptor, WindowError, WindowFlags, WindowRect, WindowState,
};

use crate::generated::{
    AppPresence, DismissPolicy, FlyoutAnchorKind, FlyoutChrome, FlyoutEdge, FlyoutReanchorSpec,
    FlyoutSizing, SceneState, ScreenRect, SurfaceMaterial, SurfaceOpenSpec, SurfaceRole,
};

// Compile-time discriminant parity locks between `nve-interop` and `app_scene.nve.rs`.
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

pub(crate) fn map_wm_error(err: WindowError) -> ServiceError {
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
pub(crate) fn rect_to_interop(r: ScreenRect) -> WindowRect {
    WindowRect::new(r.x, r.y, r.width, r.height)
}

#[inline]
pub(crate) fn presence_to_interop(p: AppPresence) -> InteropPresence {
    match p {
        AppPresence::Standard => InteropPresence::Standard,
        AppPresence::Accessory => InteropPresence::Accessory,
        AppPresence::Adaptive => InteropPresence::Adaptive,
    }
}

#[inline]
pub(crate) fn presence_from_interop(p: InteropPresence) -> AppPresence {
    match p {
        InteropPresence::Standard => AppPresence::Standard,
        InteropPresence::Accessory => AppPresence::Accessory,
        InteropPresence::Adaptive => AppPresence::Adaptive,
    }
}

#[inline]
pub(crate) fn scene_state_to_interop(s: SceneState) -> InteropSceneState {
    match s {
        SceneState::Normal => InteropSceneState::Normal,
        SceneState::Minimized => InteropSceneState::Minimized,
        SceneState::Maximized => InteropSceneState::Maximized,
        SceneState::Fullscreen => InteropSceneState::Fullscreen,
        SceneState::Hibernated => InteropSceneState::Hibernated,
    }
}

#[inline]
pub(crate) fn edge_to_interop(e: FlyoutEdge) -> InteropEdge {
    match e {
        FlyoutEdge::Auto => InteropEdge::Auto,
        FlyoutEdge::Top => InteropEdge::Top,
        FlyoutEdge::Bottom => InteropEdge::Bottom,
        FlyoutEdge::Left => InteropEdge::Left,
        FlyoutEdge::Right => InteropEdge::Right,
    }
}

pub(crate) fn reanchor_to_interop(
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

pub(crate) fn spec_to_presentation(
    spec: &SurfaceOpenSpec,
) -> Result<SurfacePresentation, ServiceError> {
    let descriptor = WindowDescriptor {
        title: spec.title.clone(),
        bounds: rect_to_interop(spec.initial_bounds),
        min_size: spec.min_size.map(|s| (s.width, s.height)),
        max_size: spec.max_size.map(|s| (s.width, s.height)),
        state: WindowState::Normal,
        flags: WindowFlags::from_bits_truncate(spec.flags),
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
