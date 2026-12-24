//! Pure-Rust web popover stack layout, viewport clamping, and dismiss-revision tracking shared between native unit tests and `wasm32` live popovers.

use nativeview_context_menu::policy::{CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX, menu_viewport_margin};
use nativeview_context_menu::{
    AccessoryEdge, AccessoryLocation, AccessoryPlacementInput, AccessoryTransition,
    DEFAULT_ACCESSORY_SIZE, DEFAULT_ACCESSORY_STACK_GAP, DEFAULT_MENU_SIZE,
    DEFAULT_STACK_GAP, MenuAccessory, MenuStackInput, MenuStackLayout, PreviewConfig, PreviewSize,
    StackRect, compute_menu_stack,
};
use crate::icons::unpack_rgba_css;
use crate::menu::CachedMenuSpec;

/// Measured logical `(width, height)` sizes of the live menu panel, optional preview slot, and
/// hoisted accessory slots on Web.
#[derive(Debug, Clone, Default)]
pub struct WebStackSizes {
    /// Measured `(width, height)` of the rendered menu panel.
    pub menu: (f32, f32),
    /// Measured `(width, height)` of the hoisted preview element, when mounted.
    pub preview: Option<(f32, f32)>,
    /// Measured `(accessory_index, (width, height))` for each hoisted accessory element.
    pub accessories: Vec<(usize, (f32, f32))>,
}

/// What the menu stack is placed against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StackAnchor {
    /// Pointer position in viewport coordinates.
    Point(f32, f32),
    /// Bounds of the trigger element in viewport coordinates.
    Trigger(StackRect),
}

/// Resolves the corner radius in logical px for a lifted [`PreviewConfig`].
#[inline]
#[must_use]
pub fn preview_border_radius(preview: &PreviewConfig) -> f32 {
    if preview.border_radius.is_finite() && preview.border_radius >= 0.0 {
        preview.border_radius
    } else {
        f32::from(CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX)
    }
}

/// Returns `true` when `dismiss_revision` changed from a previously observed revision `prev`.
#[inline]
#[must_use]
pub const fn dismiss_revision_changed(prev: Option<u32>, next: u32) -> bool {
    match prev {
        Some(p) => p != next,
        None => false,
    }
}

/// Returns the CSS `rgba(r, g, b, a)` background string for [`PreviewConfig::background_color`],
/// if present.
#[inline]
#[must_use]
pub fn preview_background_css(preview: &PreviewConfig) -> Option<String> {
    preview.background_color.map(unpack_rgba_css)
}

/// Resolves the effective attachment [`AccessoryEdge`] of `acc` (converting `Auto` to `Top` or
/// `Bottom` based on its placed `acc_rect` relative to its anchor target).
#[inline]
#[must_use]
pub fn resolved_accessory_edge(
    acc: &MenuAccessory,
    acc_rect: StackRect,
    layout: &MenuStackLayout,
) -> AccessoryEdge {
    if acc.edge != AccessoryEdge::Auto {
        return acc.edge;
    }
    let target = match (acc.location, layout.preview) {
        (AccessoryLocation::Preview, Some(pv)) => pv,
        _ => layout.menu,
    };
    let acc_cy = acc_rect.y + acc_rect.h * 0.5;
    let target_cy = target.y + target.h * 0.5;
    if acc_cy <= target_cy {
        AccessoryEdge::Top
    } else {
        AccessoryEdge::Bottom
    }
}

/// Builds the CSS `animation` shorthand value for a [`MenuAccessory`] entrance transition, or
/// `None` for [`AccessoryTransition::None`].
#[must_use]
pub fn accessory_transition_css(
    transition: AccessoryTransition,
    resolved_edge: AccessoryEdge,
    delay_ms: u16,
    is_rtl: bool,
) -> Option<String> {
    let delay = delay_ms.min(1000);
    match transition {
        AccessoryTransition::None => None,
        AccessoryTransition::FadeScale => {
            Some(format!("nv-cm-grow 180ms cubic-bezier(.2,.8,.2,1) {delay}ms both"))
        }
        AccessoryTransition::Fade => Some(format!("nv-cm-fade 160ms ease-out {delay}ms both")),
        AccessoryTransition::Slide => {
            let kf = match resolved_edge {
                AccessoryEdge::Top | AccessoryEdge::Auto => "nv-cm-slide-top",
                AccessoryEdge::Bottom => "nv-cm-slide-bottom",
                AccessoryEdge::Leading if !is_rtl => "nv-cm-slide-left",
                AccessoryEdge::Leading => "nv-cm-slide-right",
                AccessoryEdge::Trailing if !is_rtl => "nv-cm-slide-right",
                AccessoryEdge::Trailing => "nv-cm-slide-left",
            };
            Some(format!("{kf} 200ms cubic-bezier(.2,.8,.2,1) {delay}ms both"))
        }
    }
}

/// Computes non-overlapping, viewport-clamped rectangles for the Web context menu panel, optional
/// live lifted `Preview`, and all attached [`nativeview_context_menu::MenuAccessory`] overlays.
#[must_use]
pub fn layout_web_stack(
    spec: &CachedMenuSpec,
    anchor: StackAnchor,
    viewport: (f32, f32),
    sizes: &WebStackSizes,
    is_rtl: bool,
) -> MenuStackLayout {
    let margin = menu_viewport_margin();
    let preview_size = sizes.preview.map(|measured| {
        let pv = spec.preview.unwrap_or_default();
        let w = if pv.width.is_finite() && pv.width > 0.0 {
            pv.width
        } else if pv.size_mode == PreviewSize::Stretch {
            let menu_w = if sizes.menu.0.is_finite() && sizes.menu.0 > 0.0 {
                sizes.menu.0
            } else {
                DEFAULT_MENU_SIZE.0
            };
            let avail_vw = (viewport.0 - 2.0 * margin).max(0.0);
            if avail_vw > 0.0 {
                menu_w.max(measured.0).min(avail_vw)
            } else {
                menu_w.max(measured.0)
            }
        } else {
            measured.0
        };
        let h = if pv.height.is_finite() && pv.height > 0.0 {
            pv.height
        } else {
            measured.1
        };
        (w, h)
    });

    let acc_inputs: Vec<AccessoryPlacementInput> = spec
        .accessories
        .iter()
        .enumerate()
        .map(|(idx, acc)| {
            let sz = sizes
                .accessories
                .iter()
                .find(|(k, _)| *k == idx)
                .map_or(DEFAULT_ACCESSORY_SIZE, |(_, s)| *s);
            AccessoryPlacementInput {
                key: idx,
                location: acc.location,
                edge: acc.edge,
                alignment: acc.alignment,
                offset_x: acc.offset_x,
                offset_y: acc.offset_y,
                size: sz,
            }
        })
        .collect();

    let (anchor_point, trigger_rect) = match anchor {
        StackAnchor::Point(x, y) => (Some((x, y)), None),
        StackAnchor::Trigger(rect) => (None, Some(rect)),
    };
    compute_menu_stack(&MenuStackInput {
        anchor_point,
        trigger_rect,
        viewport: Some(viewport),
        viewport_margin: menu_viewport_margin(),
        stack_gap: DEFAULT_STACK_GAP,
        accessory_stack_gap: DEFAULT_ACCESSORY_STACK_GAP,
        menu_size: sizes.menu,
        preview_size,
        accessories: &acc_inputs,
        is_rtl,
    })
}
