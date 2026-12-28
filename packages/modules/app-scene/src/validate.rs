//! Strict ingress validation for `app-scene` requests using [`crate::policy`] caps.

use nativeview_abi::SurfaceId;
use nativeview_host_services::ServiceError;
use nativeview_interop::WindowFlags;

use crate::spec::{
    FlyoutAnchorKind, FlyoutReanchorSpec, ScreenRect, Size2f, SurfaceOpenSpec, SurfaceRole,
};
pub use crate::policy::{MAX_APP_BADGE_BYTES, MAX_INITIAL_PROPS_BYTES};
use crate::policy::{MAX_SURFACE_KEY_BYTES, MAX_WINDOW_TITLE_BYTES};

#[inline]
fn invalid(msg: impl Into<String>) -> ServiceError {
    ServiceError::InvalidArg(msg.into())
}

/// Validates a non-zero `SurfaceId` arriving from FFI or spec payloads.
#[inline]
pub fn validate_surface_id(raw: u32) -> Result<SurfaceId, ServiceError> {
    SurfaceId::from_raw(raw).ok_or_else(|| invalid("surface_id must be non-zero"))
}

/// Validates a logical `surface_key` (non-empty, bounded by [`MAX_SURFACE_KEY_BYTES`], no NUL/control bytes).
pub fn validate_surface_key(key: &str) -> Result<(), ServiceError> {
    if key.is_empty() {
        return Err(invalid("surface_key must not be empty"));
    }
    if key.len() > MAX_SURFACE_KEY_BYTES {
        return Err(invalid(format!(
            "surface_key length {} exceeds {MAX_SURFACE_KEY_BYTES} bytes",
            key.len()
        )));
    }
    if key.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(invalid("surface_key must not contain ASCII control characters"));
    }
    Ok(())
}

/// Validates a surface/window title against [`MAX_WINDOW_TITLE_BYTES`] and control-char hygiene.
pub fn validate_title(title: &str) -> Result<(), ServiceError> {
    if title.len() > MAX_WINDOW_TITLE_BYTES {
        return Err(invalid(format!(
            "surface title length {} exceeds {MAX_WINDOW_TITLE_BYTES} bytes",
            title.len()
        )));
    }
    if title.bytes().any(|b| b == 0) {
        return Err(invalid("surface title must not contain NUL bytes"));
    }
    Ok(())
}

/// Validates an optional platform app badge label.
pub fn validate_badge(label: Option<&str>) -> Result<(), ServiceError> {
    if let Some(text) = label {
        if text.len() > MAX_APP_BADGE_BYTES {
            return Err(invalid(format!(
                "app badge length {} exceeds {MAX_APP_BADGE_BYTES} bytes",
                text.len()
            )));
        }
        if text.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err(invalid("app badge must not contain ASCII control characters"));
        }
    }
    Ok(())
}

/// Validates a [`Size2f`] (finite, strictly positive dimensions).
pub fn validate_size2f(size: Size2f, label: &str) -> Result<(), ServiceError> {
    if !size.width.is_finite() || !size.height.is_finite() {
        return Err(invalid(format!("{label} must have finite dimensions")));
    }
    if size.width <= 0.0 || size.height <= 0.0 {
        return Err(invalid(format!("{label} dimensions must be > 0")));
    }
    Ok(())
}

/// Validates a [`ScreenRect`] (finite origin and dimensions; optionally allows zero size for anchors).
pub fn validate_screen_rect(
    rect: ScreenRect,
    require_positive_size: bool,
    label: &str,
) -> Result<(), ServiceError> {
    if !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
    {
        return Err(invalid(format!("{label} must have finite coordinates")));
    }
    if require_positive_size {
        if rect.width < f32::EPSILON || rect.height < f32::EPSILON {
            return Err(invalid(format!(
                "{label} width and height must be >= f32::EPSILON"
            )));
        }
    } else if rect.width < 0.0 || rect.height < 0.0 {
        return Err(invalid(format!("{label} width and height must be >= 0")));
    }
    Ok(())
}

/// Validates a [`SurfaceOpenSpec`] at ingress before mutating `WindowManager` or OS state.
pub fn validate_surface_open_spec(spec: &SurfaceOpenSpec) -> Result<(), ServiceError> {
    validate_surface_key(&spec.surface_key)?;
    validate_title(&spec.title)?;
    if WindowFlags::from_bits_truncate(spec.flags).bits() != spec.flags {
        return Err(invalid(format!("unknown window flags bits: 0x{:08x}", spec.flags)));
    }
    if spec.initial_props.len() > MAX_INITIAL_PROPS_BYTES {
        return Err(invalid(format!(
            "initial_props length {} exceeds {MAX_INITIAL_PROPS_BYTES} bytes",
            spec.initial_props.len()
        )));
    }
    validate_screen_rect(spec.initial_bounds, true, "initial_bounds")?;
    if let Some(min) = spec.min_size {
        validate_size2f(min, "min_size")?;
    }
    if let Some(max) = spec.max_size {
        validate_size2f(max, "max_size")?;
    }
    if let (Some(min), Some(max)) = (spec.min_size, spec.max_size)
        && (min.width > max.width || min.height > max.height)
    {
        return Err(invalid("min_size must not exceed max_size"));
    }
    if let Some(anchor_rect) = spec.anchor_rect {
        validate_screen_rect(anchor_rect, false, "anchor_rect")?;
    }

    match spec.role {
        SurfaceRole::Sheet => {
            if spec.parent_surface_id == 0 {
                return Err(invalid("Sheet role requires a non-zero parent_surface_id"));
            }
        }
        SurfaceRole::AnchoredFlyout => {
            validate_flyout_anchor(
                spec.anchor_kind,
                spec.anchor_id,
                spec.parent_surface_id,
                spec.anchor_rect,
            )?;
        }
        SurfaceRole::Primary
        | SurfaceRole::Secondary
        | SurfaceRole::FloatingPanel
        | SurfaceRole::PictureInPicture => {}
    }
    Ok(())
}

fn validate_flyout_anchor(
    kind: FlyoutAnchorKind,
    anchor_id: u32,
    parent_surface_id: u32,
    anchor_rect: Option<ScreenRect>,
) -> Result<(), ServiceError> {
    match kind {
        FlyoutAnchorKind::None => {
            Err(invalid("AnchoredFlyout requires a non-None anchor_kind"))
        }
        FlyoutAnchorKind::StatusItem => {
            if anchor_id == 0 {
                return Err(invalid("StatusItem anchor requires a non-zero anchor_id (tray_id)"));
            }
            Ok(())
        }
        FlyoutAnchorKind::SurfaceRect => {
            if parent_surface_id == 0 {
                return Err(invalid("SurfaceRect anchor requires a non-zero parent_surface_id"));
            }
            let rect = anchor_rect
                .ok_or_else(|| invalid("SurfaceRect anchor requires anchor_rect"))?;
            validate_screen_rect(rect, false, "anchor_rect")
        }
        FlyoutAnchorKind::ScreenRect => {
            let rect = anchor_rect
                .ok_or_else(|| invalid("ScreenRect anchor requires anchor_rect"))?;
            validate_screen_rect(rect, false, "anchor_rect")
        }
    }
}

/// Validates a [`FlyoutReanchorSpec`] at ingress.
pub fn validate_flyout_reanchor_spec(spec: &FlyoutReanchorSpec) -> Result<SurfaceId, ServiceError> {
    let sid = validate_surface_id(spec.surface_id)?;
    match spec.anchor_kind {
        FlyoutAnchorKind::None => {
            return Err(invalid("reanchor_flyout requires a non-None anchor_kind"));
        }
        FlyoutAnchorKind::StatusItem => {
            if spec.anchor_id == 0 {
                return Err(invalid("StatusItem reanchor requires a non-zero anchor_id"));
            }
            if let Some(rect) = spec.anchor_rect {
                validate_screen_rect(rect, false, "anchor_rect")?;
            }
        }
        FlyoutAnchorKind::SurfaceRect => {
            if spec.anchor_id == 0 {
                return Err(invalid(
                    "SurfaceRect reanchor requires a non-zero anchor_id (target surface_id)",
                ));
            }
            let rect = spec
                .anchor_rect
                .ok_or_else(|| invalid("SurfaceRect reanchor requires anchor_rect"))?;
            validate_screen_rect(rect, false, "anchor_rect")?;
        }
        FlyoutAnchorKind::ScreenRect => {
            let rect = spec
                .anchor_rect
                .ok_or_else(|| invalid("reanchor_flyout requires anchor_rect"))?;
            validate_screen_rect(rect, false, "anchor_rect")?;
        }
    }
    Ok(sid)
}

/// AppScene's spec contract (`contract = "crate::AppSceneRules"`): enforces shared ingress
/// validation once in Rust across every platform leaf and every in-process caller.
#[derive(Debug, Clone, Copy, Default)]
pub struct AppSceneRules;

impl crate::spec::AppSceneContract for AppSceneRules {
    fn set_app_progress(
        progress: crate::AppProgress,
        mut next: impl FnMut(crate::AppProgress) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        next(progress.clamped())
    }

    fn set_app_badge(
        label: Option<String>,
        mut next: impl FnMut(Option<String>) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_badge(label.as_deref())?;
        next(label)
    }

    fn open_surface(
        spec: SurfaceOpenSpec,
        mut next: impl FnMut(SurfaceOpenSpec) -> Result<u32, nativeview_abi::NvModStatus>,
    ) -> Result<u32, nativeview_abi::NvModStatus> {
        validate_surface_open_spec(&spec)?;
        next(spec)
    }

    fn toggle_surface(
        spec: SurfaceOpenSpec,
        mut next: impl FnMut(SurfaceOpenSpec) -> Result<Option<u32>, nativeview_abi::NvModStatus>,
    ) -> Result<Option<u32>, nativeview_abi::NvModStatus> {
        validate_surface_open_spec(&spec)?;
        next(spec)
    }

    fn close_surface(
        surface_id: u32,
        force: bool,
        mut next: impl FnMut(u32, bool) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_surface_id(surface_id)?;
        next(surface_id, force)
    }

    fn focus_surface(
        surface_id: u32,
        mut next: impl FnMut(u32) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_surface_id(surface_id)?;
        next(surface_id)
    }

    fn set_surface_title(
        surface_id: u32,
        title: &str,
        mut next: impl FnMut(u32, &str) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_surface_id(surface_id)?;
        validate_title(title)?;
        next(surface_id, title)
    }

    fn set_surface_bounds(
        surface_id: u32,
        bounds: ScreenRect,
        mut next: impl FnMut(u32, ScreenRect) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_surface_id(surface_id)?;
        validate_screen_rect(bounds, true, "bounds")?;
        next(surface_id, bounds)
    }

    fn set_surface_state(
        surface_id: u32,
        state: crate::SceneState,
        mut next: impl FnMut(u32, crate::SceneState) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_surface_id(surface_id)?;
        next(surface_id, state)
    }

    fn reanchor_flyout(
        spec: FlyoutReanchorSpec,
        mut next: impl FnMut(FlyoutReanchorSpec) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_flyout_reanchor_spec(&spec)?;
        next(spec)
    }

    fn respond_close_request(
        surface_id: u32,
        allow: bool,
        mut next: impl FnMut(u32, bool) -> Result<(), nativeview_abi::NvModStatus>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_surface_id(surface_id)?;
        next(surface_id, allow)
    }
}
