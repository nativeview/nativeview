//! Strict ingress DAG, depth, cardinality, and RGBA buffer validator for `nve-desktop-menu`.
//!
//! Seals every structural invariant once at ingress before any OS API is touched:
//! - `items.len() <= MAX_MENU_ITEMS` (`2048`)
//! - `item.id != 0` and unique across the table
//! - `parent_id == 0` (root) or refers to an *earlier* `MenuItemKind::Submenu` entry (preventing
//!   dangling references, forward-only references, self-loops, and multi-node cycles in a single
//!   linear pass)
//! - Nesting depth `<= MAX_MENU_DEPTH` (`16`)
//! - `TrayIconSpec::icon_frames.len() <= MAX_TRAY_ICON_FRAMES` (`4`)
//! - Every `TrayIconFrame::rgba` matches `width * height * 4` with checked arithmetic
//!   and `1..=MAX_TRAY_ICON_DIM` (`256x256`)

use std::collections::HashMap;

use nve_abi::NveModStatus;

use crate::{
    ContextMenuRequest, MenuItemKind, MenuItemPatch, MenuItemSpec, TrayIconPatch, TrayIconSpec,
};

/// Hard cap on items in a single menu tree.
pub const MAX_MENU_ITEMS: usize = 2048;

/// Hard cap on submenu nesting depth (top-level items are depth `1`).
pub const MAX_MENU_DEPTH: usize = 16;

/// Hard cap on system tray icon width and height in pixels (`256x256` RGBA8 = 256 KiB).
pub const MAX_TRAY_ICON_DIM: u32 = 256;

/// Hard cap on multi-DPI icon frames per status item.
pub const MAX_TRAY_ICON_FRAMES: usize = 4;

/// Allowed non-zero `scale_x100` range (`0` means default/unspecified 1x; non-zero must be `0.5x..=10.0x`).
pub const MIN_TRAY_ICON_SCALE_X100: u16 = 50;
pub const MAX_TRAY_ICON_SCALE_X100: u16 = 1000;

/// Validates a flat parent-indexed menu item slice in O(N) time before touching any OS API.
pub fn validate_menu_items(items: &[MenuItemSpec]) -> Result<(), NveModStatus> {
    if items.len() > MAX_MENU_ITEMS {
        return Err(NveModStatus::InvalidArg);
    }
    if items.is_empty() {
        return Ok(());
    }

    // Maps `item.id -> (depth, is_submenu)` for every already-visited item.
    // Requiring parents to precede children enforces a strict topological DAG order,
    // ruling out dangling parent IDs, forward references, and cycles in one pass.
    let mut seen: HashMap<u32, (u8, bool)> = HashMap::with_capacity(items.len());
    for item in items {
        if item.id == 0
            || item.label.as_bytes().contains(&0)
            || item.accelerator.as_bytes().contains(&0)
        {
            return Err(NveModStatus::InvalidArg);
        }
        let depth: u8 = if item.parent_id == 0 {
            1
        } else {
            let Some(&(parent_depth, parent_is_submenu)) = seen.get(&item.parent_id) else {
                return Err(NveModStatus::InvalidArg);
            };
            if !parent_is_submenu {
                return Err(NveModStatus::InvalidArg);
            }
            let next = parent_depth.saturating_add(1);
            if usize::from(next) > MAX_MENU_DEPTH {
                return Err(NveModStatus::InvalidArg);
            }
            next
        };
        if seen
            .insert(item.id, (depth, item.kind == MenuItemKind::Submenu))
            .is_some()
        {
            return Err(NveModStatus::InvalidArg);
        }
    }
    Ok(())
}

/// Validates an incremental [`MenuItemPatch`].
#[inline]
pub fn validate_menu_item_patch(patch: &MenuItemPatch) -> Result<(), NveModStatus> {
    if patch.item_id == 0 {
        return Err(NveModStatus::InvalidArg);
    }
    if let Some(ref label) = patch.label
        && label.as_bytes().contains(&0)
    {
        return Err(NveModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a [`ContextMenuRequest`] (non-zero request id, finite coordinates, valid DAG).
pub fn validate_context_menu_request(req: &ContextMenuRequest) -> Result<(), NveModStatus> {
    if req.request_id == 0 || !req.x.is_finite() || !req.y.is_finite() {
        return Err(NveModStatus::InvalidArg);
    }
    validate_menu_items(&req.items)
}

/// Validates a [`TrayIconSpec`] (non-zero tray id, NUL-free strings, `<= 4` checked RGBA frames
/// with dimensions `1..=256`, and valid menu DAG).
pub fn validate_tray_icon_spec(spec: &TrayIconSpec) -> Result<(), NveModStatus> {
    if spec.tray_id == 0
        || spec.title.as_bytes().contains(&0)
        || spec.tooltip.as_bytes().contains(&0)
        || spec.accessible_label.as_bytes().contains(&0)
        || spec.icon_frames.len() > MAX_TRAY_ICON_FRAMES
    {
        return Err(NveModStatus::InvalidArg);
    }
    for frame in &spec.icon_frames {
        if frame.width == 0
            || frame.height == 0
            || frame.width > MAX_TRAY_ICON_DIM
            || frame.height > MAX_TRAY_ICON_DIM
            || (frame.scale_x100 != 0
                && !(MIN_TRAY_ICON_SCALE_X100..=MAX_TRAY_ICON_SCALE_X100)
                    .contains(&frame.scale_x100))
        {
            return Err(NveModStatus::InvalidArg);
        }
        let expected_u32 = frame
            .width
            .checked_mul(frame.height)
            .and_then(|px| px.checked_mul(4))
            .ok_or(NveModStatus::InvalidArg)?;
        let expected = usize::try_from(expected_u32).map_err(|_| NveModStatus::InvalidArg)?;
        if frame.rgba.len() != expected {
            return Err(NveModStatus::InvalidArg);
        }
    }
    validate_menu_items(&spec.menu_items)
}

/// Validates an incremental [`TrayIconPatch`].
#[inline]
pub fn validate_tray_icon_patch(patch: &TrayIconPatch) -> Result<(), NveModStatus> {
    if patch.tray_id == 0 {
        return Err(NveModStatus::InvalidArg);
    }
    if let Some(ref title) = patch.title
        && title.as_bytes().contains(&0)
    {
        return Err(NveModStatus::InvalidArg);
    }
    if let Some(ref tooltip) = patch.tooltip
        && tooltip.as_bytes().contains(&0)
    {
        return Err(NveModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a tray identifier (`remove_tray_icon` / `get_tray_anchor_rect`).
#[inline]
pub const fn validate_tray_id(tray_id: u32) -> Result<(), NveModStatus> {
    if tray_id == 0 {
        return Err(NveModStatus::InvalidArg);
    }
    Ok(())
}
