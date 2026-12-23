//! Pure-Rust web popover stack layout, viewport clamping, dismiss-revision tracking, and
//! stylesheet generation shared between native unit tests and `wasm32` live popovers.

use nativeview_context_menu::policy::{
    CONTEXT_MENU_CORNER_RADIUS_PX, CONTEXT_MENU_ITEM_HEIGHT_PX, CONTEXT_MENU_MAX_WIDTH_PX,
    CONTEXT_MENU_MIN_WIDTH_PX, CONTEXT_MENU_PADDING_X_PX, CONTEXT_MENU_PADDING_Y_PX,
    CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX, menu_bg_color, menu_border_color,
    menu_destructive_color, menu_disabled_alpha, menu_hover_bg_color, menu_separator_color,
    menu_subtitle_color, menu_text_color, menu_viewport_margin,
};
use nativeview_context_menu::{
    AccessoryEdge, AccessoryLocation, AccessoryPlacementInput, AccessoryTransition,
    DEFAULT_ACCESSORY_SIZE, DEFAULT_ACCESSORY_STACK_GAP, DEFAULT_MENU_SIZE, DEFAULT_PREVIEW_SIZE,
    DEFAULT_STACK_GAP, MenuAccessory, MenuStackInput, MenuStackLayout, PreviewConfig, PreviewSize,
    StackRect, compute_menu_stack,
};
use nativeview_store::Rgba;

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
            Some(format!("nv-cm-acc-fade-scale 180ms cubic-bezier(.2,.8,.2,1) {delay}ms both"))
        }
        AccessoryTransition::Fade => Some(format!("nv-cm-acc-fade 160ms ease-out {delay}ms both")),
        AccessoryTransition::Slide => {
            let kf = match resolved_edge {
                AccessoryEdge::Top | AccessoryEdge::Auto => "nv-cm-acc-slide-top",
                AccessoryEdge::Bottom => "nv-cm-acc-slide-bottom",
                AccessoryEdge::Leading if !is_rtl => "nv-cm-acc-slide-left",
                AccessoryEdge::Leading => "nv-cm-acc-slide-right",
                AccessoryEdge::Trailing if !is_rtl => "nv-cm-acc-slide-right",
                AccessoryEdge::Trailing => "nv-cm-acc-slide-left",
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
    anchor_x: f32,
    anchor_y: f32,
    viewport: (f32, f32),
    sizes: &WebStackSizes,
    is_rtl: bool,
) -> MenuStackLayout {
    let margin = menu_viewport_margin();
    let preview_size = spec.preview.and_then(|pv| {
        pv.custom_node_id.or(pv.target_node_id)?;
        let measured = sizes.preview.unwrap_or(DEFAULT_PREVIEW_SIZE);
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
        Some((w, h))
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

    compute_menu_stack(&MenuStackInput {
        anchor_point: Some((anchor_x, anchor_y)),
        trigger_rect: None,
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

fn rgba_hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Builds the top-layer Popover stylesheet directly from single-source `CONTEXT_MENU_POLICY`,
/// including rules for hoisted live `Preview` and `MenuAccessory` slots.
#[must_use]
pub fn build_popover_css() -> String {
    let min_w = CONTEXT_MENU_MIN_WIDTH_PX;
    let max_w = CONTEXT_MENU_MAX_WIDTH_PX;
    let item_h = CONTEXT_MENU_ITEM_HEIGHT_PX;
    let radius = CONTEXT_MENU_CORNER_RADIUS_PX;
    let pad_y = CONTEXT_MENU_PADDING_Y_PX;
    let pad_x = CONTEXT_MENU_PADDING_X_PX;
    let item_pad_x = pad_x.saturating_sub(4);
    let disabled_alpha = menu_disabled_alpha();

    let bg_l = rgba_hex(menu_bg_color(false));
    let border_l = rgba_hex(menu_border_color(false));
    let text_l = rgba_hex(menu_text_color(false));
    let sub_l = rgba_hex(menu_subtitle_color(false));
    let hover_l = rgba_hex(menu_hover_bg_color(false));
    let destr_l = rgba_hex(menu_destructive_color(false));
    let sep_l = rgba_hex(menu_separator_color(false));

    let bg_d = rgba_hex(menu_bg_color(true));
    let border_d = rgba_hex(menu_border_color(true));
    let text_d = rgba_hex(menu_text_color(true));
    let sub_d = rgba_hex(menu_subtitle_color(true));
    let hover_d = rgba_hex(menu_hover_bg_color(true));
    let destr_d = rgba_hex(menu_destructive_color(true));
    let sep_d = rgba_hex(menu_separator_color(true));

    format!(
        "[data-nv-cm-stack]{{position:fixed;inset:0;width:0;height:0;margin:0;padding:0;border:0;\
         background:transparent;overflow:visible;pointer-events:none;z-index:2147483647;}}\
         [data-nv-cm-popover][role='menu']{{position:fixed;inset:auto;margin:0;padding:{pad_y}px 0;\
         min-width:{min_w}px;max-width:{max_w}px;border-radius:{radius}px;border:1px solid {border_l};\
         background:{bg_l};color:{text_l};box-shadow:0 12px 32px rgba(15,23,42,.18);\
         font-family:system-ui,-apple-system,sans-serif;font-size:14px;pointer-events:auto;z-index:2147483647;}}\
         .nv-cm-preview-slot{{position:fixed;inset:auto;margin:0;padding:0;display:flex;flex-direction:column;\
         overflow:hidden;cursor:pointer;pointer-events:auto;box-shadow:0 12px 32px rgba(15,23,42,.22);}}\
         .nv-cm-preview-slot > *{{position:relative !important;left:auto !important;top:auto !important;\
         right:auto !important;bottom:auto !important;inset:auto !important;flex:1 1 auto !important;\
         width:100% !important;box-sizing:border-box !important;border-radius:inherit !important;\
         opacity:1 !important;visibility:visible !important;pointer-events:auto !important;}}\
         .nv-cm-accessory-slot{{position:fixed;inset:auto;margin:0;padding:0;}}\
         .nv-cm-accessory-slot[data-interactive='true']{{pointer-events:auto;}}\
         .nv-cm-accessory-slot > *{{position:relative !important;left:auto !important;top:auto !important;\
         right:auto !important;bottom:auto !important;inset:auto !important;opacity:1 !important;\
         visibility:visible !important;}}\
         .nv-cm-accessory-slot[data-interactive='true'] > *{{pointer-events:auto !important;}}\
         .nv-cm-accessory-slot[data-interactive='false'],.nv-cm-accessory-slot[data-interactive='false'] *{{pointer-events:none !important;}}\
         .nv-cm-accessory-slot[data-stretched='horizontal'] > *{{width:100% !important;box-sizing:border-box !important;}}\
         .nv-cm-accessory-slot[data-stretched='vertical'] > *{{height:100% !important;box-sizing:border-box !important;}}\
         @keyframes nv-cm-acc-fade-scale{{from{{opacity:0;transform:scale(.92);}}to{{opacity:1;transform:scale(1);}}}}\
         @keyframes nv-cm-acc-fade{{from{{opacity:0;}}to{{opacity:1;}}}}\
         @keyframes nv-cm-acc-slide-top{{from{{opacity:0;transform:translateY(8px);}}to{{opacity:1;transform:translateY(0);}}}}\
         @keyframes nv-cm-acc-slide-bottom{{from{{opacity:0;transform:translateY(-8px);}}to{{opacity:1;transform:translateY(0);}}}}\
         @keyframes nv-cm-acc-slide-left{{from{{opacity:0;transform:translateX(8px);}}to{{opacity:1;transform:translateX(0);}}}}\
         @keyframes nv-cm-acc-slide-right{{from{{opacity:0;transform:translateX(-8px);}}to{{opacity:1;transform:translateX(0);}}}}\
         @media(prefers-reduced-motion:reduce){{.nv-cm-accessory-slot{{animation:none !important;}}}}\
         .nv-cm-title{{padding:4px {pad_x}px 6px;font-size:12px;font-weight:600;color:{sub_l};}}\
         .nv-cm-sec{{padding:4px {pad_x}px 2px;font-size:11px;font-weight:600;text-transform:uppercase;color:{sub_l};}}\
         .nv-cm-sep{{height:1px;margin:4px 0;background:{sep_l};}}\
         .nv-cm-grid-small{{display:grid;grid-auto-flow:column;grid-auto-columns:minmax(0,1fr);gap:4px;padding:4px;}}\
         .nv-cm-grid-medium{{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:4px;padding:4px;}}\
         .nv-cm-item,.nv-cm-back{{display:flex;align-items:center;gap:8px;width:calc(100% - 8px);margin:0 4px;\
         min-height:{item_h}px;padding:4px {item_pad_x}px;border:0;border-radius:6px;background:transparent;\
         color:inherit;text-align:left;cursor:pointer;font:inherit;box-sizing:border-box;}}\
         .nv-cm-item-compact{{flex-direction:column;justify-content:center;gap:4px;position:relative;width:100%;\
         margin:0;min-height:48px;padding:8px 4px;border-radius:8px;text-align:center;font-size:12px;font-weight:500;}}\
         .nv-cm-item-compact .nv-cm-icon{{width:24px;height:24px;border-radius:6px;}}\
         .nv-cm-item-compact .nv-cm-check-badge{{position:absolute;top:4px;right:6px;font-size:10px;line-height:1;opacity:.8;}}\
         .nv-cm-icon{{width:20px;height:20px;border-radius:5px;display:inline-flex;align-items:center;justify-content:center;flex:none;}}\
         .nv-cm-icon svg{{width:15px;height:15px;display:block;}}\
         .nv-cm-item:hover,.nv-cm-item:focus,.nv-cm-item:focus-visible,.nv-cm-back:hover,.nv-cm-back:focus,.nv-cm-back:focus-visible{{background:{hover_l};outline:none;}}\
         .nv-cm-item[data-destructive='true']{{color:{destr_l};}}\
         .nv-cm-item[aria-disabled='true']{{opacity:{disabled_alpha};cursor:not-allowed;}}\
         .nv-cm-check{{width:14px;text-align:center;flex:none;}}\
         .nv-cm-body{{display:flex;flex-direction:column;flex:1;min-width:0;}}\
         .nv-cm-sub{{font-size:12px;color:{sub_l};}}\
         .nv-cm-chev{{margin-left:auto;opacity:.65;}}\
         @media(prefers-color-scheme:dark){{\
         [data-nv-cm-popover][role='menu']{{border-color:{border_d};background:{bg_d};color:{text_d};}}\
         .nv-cm-sep{{background:{sep_d};}}\
         .nv-cm-title,.nv-cm-sec,.nv-cm-sub{{color:{sub_d};}}\
         .nv-cm-item:hover,.nv-cm-item:focus,.nv-cm-item:focus-visible,.nv-cm-back:hover,.nv-cm-back:focus,.nv-cm-back:focus-visible{{background:{hover_d};}}\
         .nv-cm-item[data-destructive='true']{{color:{destr_d};}}}}"
    )
}
